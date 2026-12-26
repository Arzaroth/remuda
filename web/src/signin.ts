import { date, DAY } from './format';
import type { Credential } from './types';

export function warning(c: Pick<Credential, 'refreshTokenExpiresAt' | 'needsSignIn'>, now: number) {
  const end = c.refreshTokenExpiresAt;
  if (c.needsSignIn || (end != null && end <= now)) return 'needs sign-in';
  if (end != null && end - now <= 7 * DAY) return `sign-in ends ${date(end)}`;
  return null;
}

// An answer a sign-in asks for beside the key (`provider::Field`): one of
// `choices`, the first by default, or free text that may be left out.
export type Field = { name: string; label: string; choices: string[] };

// What a sign-in starts with: every choice on its default, or on the answer
// `stored` gave when it is signed in again; free text, a secret, empty.
export function seeded(fields: Field[], stored: Record<string, unknown> | undefined): Record<string, string> {
  return Object.fromEntries(
    fields.map((f) => {
      const was = stored?.[f.name];
      const kept = typeof was === 'string' && f.choices.includes(was) ? was : undefined;
      return [f.name, kept ?? f.choices[0] ?? ''];
    }),
  );
}

// What `/api/login/finish` is sent: only the fields the sign-in asked for,
// trimmed, a choice left blank back on its default.
export function answers(fields: Field[], typed: Record<string, string>): Record<string, string> {
  return Object.fromEntries(
    fields.map((f) => {
      const value = (typed[f.name] ?? '').trim();
      return [f.name, value || (f.choices[0] ?? '')];
    }),
  );
}

// The words a field is shown under, from a label that reads inside a sentence.
export const heading = (f: Field): string => {
  const words = f.label.replace(/^the /, '').split(',')[0];
  return words.charAt(0).toUpperCase() + words.slice(1);
};

// How a sign-in opens: where remuda says it opens one, else in a tab of the
// page's own browser only for a normal window, since that tab carries the
// session the private window or the login's profile keeps apart.
export type Opening = { by: 'remuda'; place: string } | { by: 'tab' } | { by: 'hand' };

export function opening(opensIn: string | null, window: string | undefined): Opening {
  if (opensIn) return { by: 'remuda', place: opensIn };
  return window === 'normal' ? { by: 'tab' } : { by: 'hand' };
}
