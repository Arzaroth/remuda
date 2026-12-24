import { render } from 'solid-js/web';
import { follow } from './api';
import { App } from './App';
import { loadConfig } from './components/AutoMode';
import { lead } from './lead';
import { load, pulse, reload, tick } from './state';
import './styles.css';

render(() => <App />, document.getElementById('root')!);

const changes = new BroadcastChannel('remuda-changes');
const refresh = (missed: boolean) => {
  pulse(missed);
  reload();
  loadConfig();
};
changes.onmessage = (e) => refresh(e.data === true);
const changed = (missed: boolean) => {
  changes.postMessage(missed);
  refresh(missed);
};

load();
// Browsers allow a handful of connections per host across all tabs, so one
// tab holds the stream and tells the others.
if (navigator.locks) navigator.locks.request('remuda-events', () => follow(changed));
else lead(localStorage, Math.random().toString(36).slice(2), (stop) => follow(changed, stop));
setInterval(() => {
  tick();
  reload();
}, 60000);
