import { createSignal } from 'solid-js';

export function createInspection<T extends string | number = string>() {
  const [selected, setSelected] = createSignal<T | null>(null);
  const [pointer, preview] = createSignal<T | null>(null);
  const select = (key: T | null) => {
    setSelected(() => key);
    preview(null);
  };
  const retain = (keys: T[]) => {
    const visible = (key: T | null) => (key !== null && keys.includes(key) ? key : null);
    setSelected(visible);
    preview(visible);
  };
  return {
    current: () => pointer() ?? selected(),
    select,
    preview,
    blur: () => setSelected(null),
    retain,
  };
}
