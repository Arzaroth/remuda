import { describe, expect, it } from 'vitest';
import { answers, heading, opening, seeded, warning, type Field } from './signin';

const region: Field = { name: 'region', label: 'the region', choices: ['global', 'cn'] };
const management: Field = {
  name: 'management',
  label: 'the management key, which the account balance needs',
  choices: [],
};

describe('a sign-in asking for more than the key', () => {
  it('starts every choice on its default and every text empty', () => {
    expect(seeded([region, management], undefined)).toEqual({ region: 'global', management: '' });
    expect(seeded([], undefined)).toEqual({});
  });

  it('signs a login in again on the region it was stored with, never on a secret', () => {
    expect(seeded([region, management], { region: 'cn', management: 'mg-1' })).toEqual({
      region: 'cn',
      management: '',
    });
    expect(seeded([region], { region: 'eu' })).toEqual({ region: 'global' });
    expect(seeded([region], { region: null })).toEqual({ region: 'global' });
  });

  it('sends only the fields it asked for, trimmed, a blank choice on its default', () => {
    expect(answers([region, management], { region: 'cn', management: ' mg-1 ', other: 'x' })).toEqual({
      region: 'cn',
      management: 'mg-1',
    });
    expect(answers([region, management], { region: ' ' })).toEqual({ region: 'global', management: '' });
    expect(answers([], { region: 'cn' })).toEqual({});
  });

  it('heads a field with its label, capitalised and without the sentence around it', () => {
    expect(heading(region)).toBe('Region');
    expect(heading(management)).toBe('Management key');
  });
});

describe('where a sign-in opens', () => {
  it('opens where remuda says it does', () => {
    expect(opening('a private window of Brave', 'private')).toEqual({ by: 'remuda', place: 'a private window of Brave' });
  });

  it("opens in the page's own tab only for a normal window", () => {
    expect(opening(null, 'normal')).toEqual({ by: 'tab' });
    expect(opening(null, 'private')).toEqual({ by: 'hand' });
    expect(opening(null, 'profile')).toEqual({ by: 'hand' });
    expect(opening(null, undefined)).toEqual({ by: 'hand' });
  });
});

it('warns for the last week and for a refusal without a known end date', () => {
  const end = 7 * 86400000;
  const c = { refreshTokenExpiresAt: end };
  expect(warning(c, -1)).toBeNull();
  expect(warning(c, 0)).toContain('sign-in ends');
  expect(warning(c, end)).toBe('needs sign-in');
  expect(warning({ refreshTokenExpiresAt: null, needsSignIn: true }, 0)).toBe('needs sign-in');
  expect(warning({ refreshTokenExpiresAt: null }, 0)).toBeNull();
});
