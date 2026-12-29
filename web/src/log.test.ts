import { describe, expect, it } from 'vitest';
import { days, subject } from './log';
import type { LogEvent } from './types';

const at = (iso: string) => new Date(iso).getTime();
const ev = (when: string, provider: string, ok = true, name?: string): LogEvent => ({
  at: at(when),
  kind: 'switch',
  provider,
  name,
  ok,
  message: `${provider} ${when}`,
});

describe('the log', () => {
  const events = [
    ev('2026-10-21T09:00', 'claude', true, 'work'),
    ev('2026-10-21T18:00', 'codex', false),
    ev('2026-10-22T08:00', 'claude', false, 'perso'),
    ev('2026-10-22T09:00', 'codex'),
  ];

  it('shows the newest first, a group per day', () => {
    const shown = days(events, { provider: null, failures: false });
    expect(shown.map((d) => d.events.map((e) => e.message))).toEqual([
      ['codex 2026-10-22T09:00', 'claude 2026-10-22T08:00'],
      ['codex 2026-10-21T18:00', 'claude 2026-10-21T09:00'],
    ]);
  });

  it('combines search with the event type, CLI and outcome before grouping days', () => {
    const sample: LogEvent[] = [...events, { ...events[2], by: 'auto', kind: 'refresh', message: 'Session ended' }];
    const filter = { provider: 'claude', failures: true, kind: 'refresh' } as const;
    for (const query of ['  PERso ', 'by auto mode', 'ended', 'refresh', ' ']) {
      expect(days(sample, { ...filter, query })).toEqual([
        { key: '2026-10-22', at: events[2].at, events: [sample[4]] },
      ]);
    }
    expect(days(sample, { ...filter, query: 'work' })).toEqual([]);
    expect(days(sample, { ...filter, provider: 'codex' })).toEqual([]);
    expect(days(sample, { ...filter, kind: 'proxy' })).toEqual([]);
  });

  it('narrows to a CLI and to failures', () => {
    expect(days(events, { provider: 'claude', failures: false }).flatMap((d) => d.events)).toHaveLength(2);
    const failed = days(events, { provider: null, failures: true }).flatMap((d) => d.events.map(subject));
    expect(failed).toEqual(['claude/perso', 'codex']);
    expect(days(events, { provider: 'grok', failures: false })).toEqual([]);
  });
});
