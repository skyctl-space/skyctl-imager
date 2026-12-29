import { Controller, makeApp } from './app.ts';
import * as B from './bridge.ts';
import { fixture } from './fixtures.ts';
import { boxScreen, actionScreen, systemScreen, settingsScreen, confirmScreen, prepareScreen, dlmodeScreen, nowayScreen, disksScreen, chooseBackupScreen, rescueFpScreen, ackRescueScreen, runFrame, accessScreen, fatalFrame, shell, type Frame } from './views.ts';
import type { App } from './state.ts';

function frameOf(app: App, env: { backups: string; releases: string }): Frame {
  if (app.fatal) return fatalFrame(app);
  switch (app.screen) {
    case 'box': return boxScreen(app);
    case 'action': return actionScreen(app);
    case 'system': return systemScreen(app);
    case 'settings': return settingsScreen(app);
    case 'confirm': return confirmScreen(app, env);
    case 'prepare': return prepareScreen(app);
    case 'dlmode': return app.run && (app.run.error || app.run.result || app.run.phase) ? runFrame(app, env) : dlmodeScreen(app);
    case 'nowayback': return nowayScreen(app);
    case 'disks': return disksScreen(app);
    case 'choose-backup': return chooseBackupScreen(app);
    case 'rescue-fp': return rescueFpScreen(app);
    case 'ack-rescue': return app.run && (app.run.error || app.run.result || app.run.phase) ? runFrame(app, env) : ackRescueScreen(app);
    case 'access': return accessScreen(app);
    case 'run': return runFrame(app, env);
  }
}

const root = document.getElementById('app') as HTMLElement;
const q = new URLSearchParams(location.search);
const app = makeApp();
app.chrome = q.has('chrome');
if (q.get('theme') === 'day' || q.get('theme') === 'night') app.theme = q.get('theme') as 'day' | 'night';
if (app.chrome) document.body.classList.add('fixed');
if (app.theme) document.body.classList.add(app.theme);
if (q.has('cmd')) app.showCmd = true;

let ctl: Controller;
let reported = false;

function render(): void {
  const active = document.activeElement as HTMLInputElement | HTMLSelectElement | null;
  const id = active?.id;
  const sel = active && 'selectionStart' in active ? [active.selectionStart, active.selectionEnd] : null;
  const env = { backups: app.info?.backups ?? 'Backups', releases: app.info?.releases ?? 'Releases' };
  const f = app.run && app.screen === 'run' && app.fatal === undefined ? runFrame(app, env) : frameOf(app, env);
  root.innerHTML = shell(app, f);
  if (B.inShell() && !reported) {
    reported = true;
    void B.invoke('ui_ready', { note: `first screen drawn: ${app.screen}${app.fatal ? ' FATAL ' + app.fatal : ''}` }).catch(() => {});
  }
  if (id) {
    const el = document.getElementById(id) as HTMLInputElement | null;
    if (el) {
      el.focus();
      // WebKit selects the whole value of a password field on focus(): the next key would replace
      // everything typed so far. Put the caret back where it was (the end if it is not known).
      if (el.type === 'password' && el.setSelectionRange && !(sel && sel[0] !== null)) {
        const n = el.value.length;
        el.setSelectionRange(n, n);
      } else if (sel && el.setSelectionRange && sel[0] !== null) {
        try {
          el.setSelectionRange(sel[0], sel[1]);
        } catch {
          /* not a text field */
        }
      }
    }
  }
}

root.addEventListener('click', (ev) => {
  const el = (ev.target as HTMLElement).closest<HTMLElement>('[data-act]');
  if (!el || (el as HTMLButtonElement).disabled) return;
  void ctl.dispatch(el.dataset.act ?? '', el);
});
root.addEventListener('input', (ev) => {
  const el = ev.target as HTMLInputElement;
  const f = el.dataset.f;
  if (!f) return;
  ctl.input(f, el.value);
  // Things that depend on the text (the hostname hint, the override button) are redrawn.
  if (['hostname', 'typed', 'ovcode', 'password', 'hotspotName', 'hotspotPassword', 'timezone'].includes(f)) render();
});
root.addEventListener('change', (ev) => {
  const el = ev.target as HTMLSelectElement;
  if (el.dataset.f === 'country' || el.dataset.f === 'channel') {
    ctl.input(el.dataset.f, el.value);
    render();
  }
});

ctl = new Controller(app, render);
const fx = q.get('screen');
if (fx) {
  fixture(app, fx);
  app.frozen = true;
  render();
} else if (B.inShell()) {
  render();
  void ctl.init().then(() => {
    if (app.info?.test_screen) {
      const info = app.info;
      fixture(app, app.info.test_screen);
      app.info = info;
      app.frozen = true;
      render();
      void B.invoke('ui_ready', { note: `test screen ${app.info.test_screen}: ${app.screen}, ${app.boxes.length} boxes` }).catch(() => {});
    } else void B.invoke('ui_ready', { note: `ready: ${app.boxes.length} boxes from the command line ${app.info?.cli_version}` }).catch(() => {});
  });
} else {
  app.fatal = 'This page runs inside the SkyCtl Imager window.';
  render();
}
