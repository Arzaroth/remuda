export const LOOKS = [
  ['sage', 'Sage'],
  ['instrument', 'Instrument'],
] as const;

export type Look = (typeof LOOKS)[number][0];
