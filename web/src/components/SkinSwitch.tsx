import { createSignal } from 'solid-js';
import { LOOKS, type Look } from '../looks';
import { Choice } from './Choice';

const [skin, setSkin] = createSignal<Look>((document.documentElement.dataset.skin as Look) || 'sage');

export function SkinSwitch() {
  const pick = (k: Look) => {
    document.documentElement.dataset.skin = k;
    try {
      localStorage.setItem('remuda-skin', k);
    } catch {}
    setSkin(k);
  };
  return (
    <Choice
      label="Look"
      value={skin()}
      onPick={pick}
      options={LOOKS.map(([look, name]) => [look, name])}
    />
  );
}
