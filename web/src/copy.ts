// A page opened over plain http from another machine has no clipboard API, so
// the text is selected and copied the old way. An open dialog makes the rest
// of the page inert, so the selection has to happen inside it.
export async function copyText(text: string): Promise<void> {
  if (navigator.clipboard) return navigator.clipboard.writeText(text);
  const area = document.createElement('textarea');
  area.value = text;
  area.className = 'copying';
  const back = document.activeElement;
  (document.querySelector('dialog[open]') ?? document.body).append(area);
  area.select();
  const copied = document.execCommand('copy');
  area.remove();
  if (back instanceof HTMLElement) back.focus();
  if (!copied) throw new Error('the browser refused to copy');
}
