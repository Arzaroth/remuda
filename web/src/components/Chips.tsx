import { For } from 'solid-js';

export function Chips<T extends string | number | null>(props: {
  label: string;
  value: T;
  options: readonly (readonly [T, string])[];
  onPick: (v: T) => void;
}) {
  return (
    <div class="chips" role="group" aria-label={props.label}>
      <For each={props.options}>
        {([v, text]) => (
          <button type="button" class="chip" aria-pressed={props.value === v} onClick={() => props.onPick(v)}>
            {text}
          </button>
        )}
      </For>
    </div>
  );
}
