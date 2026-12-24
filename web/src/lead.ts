// One tab follows the event stream for all of them. Web Locks pick it, but a
// page opened over plain http from another machine has none, so there the tabs
// share a lease in localStorage instead.
export type Board = Pick<Storage, 'getItem' | 'setItem'>;

const KEY = 'remuda-events-lead';
const HOLD = 6000;
const EVERY = 2000;

export function claim(board: Board, me: string, now: number): boolean {
  const [who, until] = (board.getItem(KEY) ?? '').split(' ');
  const left = Number(until) - now;
  if (who !== me && left > 0 && left <= HOLD) return false;
  board.setItem(KEY, `${me} ${now + HOLD}`);
  return true;
}

// Runs `follow` while this tab holds the lease, and stops it when another tab
// took it over. A `follow` that ends by itself is not started again.
export function lead(board: Board, me: string, follow: (stop: AbortSignal) => Promise<void>): () => void {
  let running: AbortController | null = null;
  const round = () => {
    const ours = claim(board, me, Date.now());
    if (ours && !running) {
      const mine = (running = new AbortController());
      follow(mine.signal).then(() => {
        if (!mine.signal.aborted) clearInterval(timer);
      });
    } else if (!ours && running) {
      running.abort();
      running = null;
    }
  };
  const timer = setInterval(round, EVERY);
  round();
  return () => clearInterval(timer);
}
