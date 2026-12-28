const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

export function jump(target: HTMLElement) {
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'start', behavior: reduced() ? 'instant' : 'smooth' });
}

export function reorder(list: HTMLElement, change: () => void) {
  if (reduced()) return change();
  const before = Array.from(list.children, (el) => ({ el, top: el.getBoundingClientRect().top }));
  change();
  queueMicrotask(() => {
    for (const { el, top } of before) {
      if (!el.isConnected) continue;
      const offset = top - el.getBoundingClientRect().top;
      if (offset) el.animate([{ translate: `0 ${offset}px` }, { translate: '0 0' }], {
        duration: 260, easing: 'cubic-bezier(.22,.7,.25,1)',
      });
    }
  });
}
