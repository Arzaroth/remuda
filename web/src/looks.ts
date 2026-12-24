export const LOOKS = [
  ['sage', 'Sage'],
  ['instrument', 'Instrument'],
  ['slate', 'Slate'],
] as const;

export type Look = (typeof LOOKS)[number][0];
