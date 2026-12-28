import { createSignal, onCleanup, Show } from 'solid-js';
import { signIn } from '../api';

export function SignIn() {
  const [password, setPassword] = createSignal('');
  const [error, setError] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  // The browser's other tabs get the same cookie.
  const signedIn = new BroadcastChannel('remuda-signed-in');
  signedIn.onmessage = () => location.reload();
  onCleanup(() => signedIn.close());

  const submit = async (ev: SubmitEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      await signIn(password());
      signedIn.postMessage(null);
      location.reload();
    } catch (e) {
      setError((e as Error).message);
      setPassword('');
      setBusy(false);
    }
  };

  return (
    <section class="sign-in">
      <img src="/favicon.svg" alt="" width="44" height="44" />
      <h1>Sign in to remuda</h1>
      <p class="signin-host">{location.host}</p>
      <form onSubmit={submit} aria-busy={busy()}>
        <input type="text" name="username" autocomplete="username" value="remuda" hidden />
        <input
          type="password"
          autocomplete="current-password"
          placeholder="Password"
          aria-label="Password"
          required
          autofocus
          ref={(el) => setTimeout(() => el.focus())}
          value={password()}
          onInput={(e) => setPassword(e.currentTarget.value)}
        />
        <button class="btn go" disabled={busy()}>
          {busy() ? 'Signing in…' : 'Sign in'}
        </button>
      </form>
      <Show when={error()}>
        <p class="wrong" role="alert">
          {error()}
        </p>
      </Show>
      <p class="aside">
        On the machine remuda runs on, <code>remuda open</code> opens this page without a password, and{' '}
        <code>remuda remote password</code> sets a new one.
      </p>
    </section>
  );
}
