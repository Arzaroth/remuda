import { Show } from 'solid-js';

export function Find(props: { label: string; value: string; change: (value: string) => void; count: number }) {
  let input!: HTMLInputElement;
  return (
    <div class="find">
      <svg viewBox="0 0 20 20" aria-hidden="true">
        <circle cx="8.5" cy="8.5" r="5.8" />
        <path d="m13 13 4.5 4.5" />
      </svg>
      <input ref={input} type="search" aria-label={props.label} placeholder={props.label} value={props.value}
        onInput={(e) => props.change(e.currentTarget.value)} />
      <span role="status">{props.count} <span class="sr">results</span></span>
      <Show when={props.value}>
        <button type="button" aria-label="Clear search" onClick={() => { props.change(''); input.focus(); }}>×</button>
      </Show>
    </div>
  );
}
