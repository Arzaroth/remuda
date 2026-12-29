import { createSignal } from 'solid-js';

export function createInspection<T extends string | number = string>() {
  const [selected, setSelected] = createSignal<T | null>(null);
  const [pinned, setPinned] = createSignal<T | null>(null);
  const [pointer, preview] = createSignal<T | null>(null);
  const select = (key: T | null) => {
    if (key === null) setPinned(null);
    setSelected(() => key);
    preview(null);
  };
  const pin = () => {
    const key = pointer();
    if (key === null) return;
    setPinned(() => key);
    setSelected(null);
    preview(null);
  };
  const pointers = (move: (e: PointerEvent) => void) => ({
    onPointerDown: move,
    onPointerMove: move,
    onPointerUp: (e: PointerEvent) => e.pointerType !== 'mouse' && pin(),
    onPointerLeave: () => preview(null),
    onPointerCancel: () => preview(null),
  });
  const retain = (keys: T[] | ((key: T) => boolean)) => {
    const matches = typeof keys === 'function' ? keys : (key: T) => keys.includes(key);
    const visible = (key: T | null) => (key !== null && matches(key) ? key : null);
    setPinned(visible);
    setSelected(visible);
    preview(visible);
  };
  return {
    current: () => pointer() ?? selected() ?? pinned(),
    pin,
    pointers,
    select,
    preview,
    blur: () => setSelected(null),
    retain,
  };
}
