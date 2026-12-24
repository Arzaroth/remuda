import { createSignal } from 'solid-js';
import { MEASURES, SPLITS, type Measure, type SplitBy } from './insight';
import { remember, remembered } from './storage';

export const RANGES = [
  [7, '7 days'],
  [30, '30 days'],
  [90, '90 days'],
  [365, '12 months'],
] as const;

const kept = remembered<{ measure?: string; split?: string }>('remuda-usage-view');
const known = <T extends string>(options: readonly (readonly [T, string])[], v: string | undefined, or: T): T =>
  options.find(([id]) => id === v)?.[0] ?? or;

export const [days, setDays] = createSignal<number>(30);
const [measure, chooseMeasure] = createSignal<Measure>(known(MEASURES, kept?.measure, 'spend'));
const [splitBy, chooseSplit] = createSignal<SplitBy>(known(SPLITS, kept?.split, 'model'));
export { measure, splitBy };

const keep = () => remember('remuda-usage-view', { measure: measure(), split: splitBy() });

export function setMeasure(m: Measure) {
  chooseMeasure(m);
  keep();
}

export function setSplit(s: SplitBy) {
  chooseSplit(s);
  keep();
}
