import { createSignal } from 'solid-js';

export function createInspection() {
  const [selected, setSelected] = createSignal<string | null>(null);
  const [pointer, preview] = createSignal<string | null>(null);
  const select = (key: string | null) => {
    setSelected(key);
    preview(null);
  };
  const retain = (keys: string[]) => {
    const visible = (key: string | null) => (key !== null && keys.includes(key) ? key : null);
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
