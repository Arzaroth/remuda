import { createSignal } from 'solid-js';

export function createInspection<T extends string | number = string>() {
  const [selected, setSelected] = createSignal<T | null>(null);
  const [pinned, setPinned] = createSignal<T | null>(null);
  const [pointer, preview] = createSignal<T | null>(null);
  let contact: number | null = null;
  const select = (key: T | null) => {
    contact = null;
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
  const pointers = (move: (e: PointerEvent) => void) => {
    const owns = (e: PointerEvent) => contact === e.pointerId;
    const hovering = (e: PointerEvent) =>
      contact === null && (e.pointerType === 'mouse' || (e.pointerType === 'pen' && e.buttons === 0));
    const cancel = (e: PointerEvent) => {
      if (!owns(e) && !hovering(e)) return;
      contact = null;
      preview(null);
    };
    return {
      onPointerDown(e: PointerEvent) {
        if (contact !== null || !e.isPrimary) return;
        if (e.pointerType !== 'mouse') {
          (e.currentTarget as Element).setPointerCapture(e.pointerId);
          contact = e.pointerId;
        }
        move(e);
      },
      onPointerMove(e: PointerEvent) {
        if (owns(e) || hovering(e)) move(e);
      },
      onPointerUp(e: PointerEvent) {
        if (!owns(e)) return;
        contact = null;
        pin();
      },
      onPointerLeave: cancel,
      onPointerCancel: cancel,
      onLostPointerCapture: cancel,
    };
  };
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
