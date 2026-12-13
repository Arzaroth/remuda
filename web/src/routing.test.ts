import { expect, it } from 'vitest';
import { rename, type Rules } from './routing';

const example = (): Rules => ({
  groups: [{ name: 'work', accounts: [] }, { name: '', accounts: [] }],
  policies: [
    { name: 'work', accounts: [], groups: ['work'], useAuto: false, requireQuota: true },
    { name: '', accounts: [], groups: [], useAuto: false, requireQuota: true },
  ],
  projects: [{ kind: 'directory', pattern: '/work', policy: 'work', exception: false }],
  aliases: [{ name: 'ocr', policy: 'work', models: ['claude/test'] }],
  unmatched: 'deny',
});

it('does not retarget grants through a duplicate or partial name', () => {
  const rules = example();
  for (const kind of ['groups', 'policies'] as const) {
    for (const name of ['', '.hidden', 'work', 'work.meta']) expect(rename(rules, kind, 1, name)).toBe(false);
    expect(rename(rules, kind, 1, 'work-new')).toBe(true);
  }
  expect(rules.policies[0].groups).toEqual(['work']);
  expect(rules.projects[0].policy).toBe('work');
  expect(rules.aliases[0].policy).toBe('work');
});

it('renames references only for the selected group or policy', () => {
  const rules = example();
  expect(rename(rules, 'groups', 0, 'team')).toBe(true);
  expect(rename(rules, 'policies', 0, 'company')).toBe(true);
  expect(rules.policies[0].groups).toEqual(['team']);
  expect(rules.projects[0].policy).toBe('company');
  expect(rules.aliases[0].policy).toBe('company');
});
