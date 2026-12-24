import { describe, expect, it } from 'vitest';
import page from '../serve.html?raw';
import css from './styles.css?raw';
import { LOOKS } from './looks';

const head = page.match(/<script>([\s\S]*?)<\/script>/)![1];

function lookAfter(stored: string | null, search = '') {
  const kept = new Map(stored === null ? [] : [['remuda-skin', stored]]);
  const document = { documentElement: { dataset: {} as Record<string, string> } };
  const localStorage = {
    getItem: (k: string) => kept.get(k) ?? null,
    setItem: (k: string, v: string) => void kept.set(k, v),
  };
  new Function('document', 'localStorage', 'location', head)(document, localStorage, { search });
  return { shown: document.documentElement.dataset.skin, kept: kept.get('remuda-skin') ?? null };
}

describe('the look before the first draw', () => {
  it.each(LOOKS.map(([look]) => look))('is the stored %s', (look) => {
    expect(lookAfter(look).shown).toBe(look);
    expect(lookAfter(null, `?skin=${look}`)).toEqual({ shown: look, kept: look });
  });

  it.each([null, '', 'slate ', 'constructor'])('is Sage when %j is stored', (stored) => {
    expect(lookAfter(stored).shown).toBe('sage');
  });

  it('keeps the stored look when the address asks for an unknown one', () => {
    expect(lookAfter('slate', '?skin=chrome')).toEqual({ shown: 'slate', kept: 'slate' });
  });
});

type Rgb = [number, number, number];

const tokens = (selector: string) =>
  Object.fromEntries(
    [...css.slice(css.indexOf(`\n${selector} {`)).split('}')[0].matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2]]),
  );

function palette(theme: 'light' | 'dark') {
  const all: Record<string, string> = { ...tokens(':root'), ...tokens(":root[data-skin='slate']") };
  return (name: string): Rgb => {
    let value = all[name];
    for (let m; (m = value.match(/^var\(--([\w-]+)\)$/)); ) value = all[m[1]];
    const pair = value.match(/^light-dark\((#\w{6}), (#\w{6})\)$/);
    const hex = pair ? pair[theme === 'light' ? 1 : 2] : value;
    if (!/^#\w{6}$/.test(hex)) throw new Error(`--${name} is not a plain colour: ${value}`);
    return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
  };
}

const mix = (over: Rgb, under: Rgb, share: number) => over.map((v, i) => v * share + under[i] * (1 - share)) as Rgb;

function luminance(c: Rgb) {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgb, b: Rgb) {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
}

const CONTENT = ['paper', 'panel', 'sunk'];
const SIDE = ['side-bg', 'side-hover', 'side-current', 'side-sunk'];

describe.each(['light', 'dark'] as const)('Slate in the %s theme', (theme) => {
  const colour = palette(theme);
  const pairs: [string, Rgb, Rgb][] = [
    ...CONTENT.flatMap((on) =>
      ['ink', 'muted', 'good', 'warn', 'bad', 'press', 'focus'].map((text): [string, Rgb, Rgb] => [
        `${text} on ${on}`,
        colour(text),
        colour(on),
      ]),
    ),
    ...SIDE.flatMap((on) =>
      ['ink', 'muted'].map((text): [string, Rgb, Rgb] => [`${text} on ${on}`, colour(text), colour(on)]),
    ),
    ...['press', 'ink', 'good', 'bad'].map((fill): [string, Rgb, Rgb] => {
      const text = fill === 'press' ? 'press-ink' : 'panel';
      return [`${text} on ${fill}`, colour(text), colour(fill)];
    }),
    ...['paper', 'panel', 'side-bg', 'side-hover', 'side-current'].map((on): [string, Rgb, Rgb] => [
      `good on its tint over ${on}`,
      colour('good'),
      mix(colour('good'), colour(on), 0.14),
    ]),
    ...['ink', 'muted', 'warn', 'bad'].map((text): [string, Rgb, Rgb] => [
      `${text} on the login in use`,
      colour(text),
      mix(colour('good'), colour('panel'), 0.06),
    ]),
    ...['good', 'bad', 'focus'].map((text): [string, Rgb, Rgb] => [
      `${text} on its tint over the login in use`,
      colour(text),
      mix(colour(text), mix(colour('good'), colour('panel'), 0.06), 0.14),
    ]),
  ];

  it.each(pairs)('keeps %s at 4.5:1 or more', (_, text, surface) => {
    expect(contrast(text, surface)).toBeGreaterThanOrEqual(4.5);
  });

  it('has no tint in its surfaces', () => {
    for (const name of [...CONTENT, ...SIDE, 'rule', 'rule-strong', 'ink', 'muted']) {
      expect(new Set(colour(name)).size, name).toBe(1);
    }
  });
});
