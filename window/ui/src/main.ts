import { Controller, makeApp } from './app.ts';
import * as B from './bridge.ts';
import { fixture } from './fixtures.ts';
import { accessScreen, ackRescueScreen, confirmScreen, disksScreen, dlmodeScreen, fatalFrame, nowayScreen, prepareScreen, rescueFpScreen, runFrame, shell, systemScreen, type Frame } from './views.ts';
import { connectScreen, factoryScreen, goScreen, identifiedScreen, importScreen, libMissingScreen, libSetupScreen, libraryScreen, namepwScreen, sdcardScreen } from './libviews.ts';
import type { App } from './state.ts';
import { followBox, passwordMismatches } from './model.ts';

const running = (app: App): boolean => !!app.run && !!(app.run.error || app.run.result || app.run.phase);

function frameOf(app: App, env: { backups: string; releases: string }): Frame {
  if (app.fatal) return fatalFrame(app);
  switch (app.screen) {
    case 'libsetup': return libSetupScreen(app);
    case 'libmissing': return libMissingScreen(app);
    case 'library': return libraryScreen(app);
    case 'connect': return connectScreen(app);
    case 'identified': return identifiedScreen(app);
    case 'system': return systemScreen(app);
    case 'namepw': return namepwScreen(app);
    case 'go': return goScreen(app);
    case 'factory': return factoryScreen(app);
    case 'sdcard': return sdcardScreen(app);
    case 'import': return importScreen(app);
    case 'confirm': return confirmScreen(app);
    case 'prepare': return prepareScreen(app);
    case 'dlmode': return running(app) ? runFrame(app, env) : dlmodeScreen(app);
    case 'nowayback': return nowayScreen(app);
    case 'disks': return disksScreen(app);
    case 'rescue-fp': return rescueFpScreen(app);
    case 'ack-rescue': return running(app) ? runFrame(app, env) : ackRescueScreen(app);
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
  followBox(app.settings);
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
  if (['hostname', 'typed', 'password', 'hotspotName', 'hotspotPassword', 'homeName', 'homePassword', 'passwordAgain', 'hotspotPasswordAgain', 'timezone', 'linkcode'].includes(f)) render();
});
// Leaving a confirmation field shows "The two passwords differ." under it. Only that line is touched: redrawing
// the page on a blur could swallow the click on the button the person is going to.
root.addEventListener('focusout', (ev) => {
  const el = ev.target as HTMLInputElement;
  const of = el.dataset?.againOf as 'password' | 'hotspotPassword' | undefined;
  if (!of) return;
  app.settings.againSeen[of] = true;
  const msg = root.querySelector<HTMLElement>(`[data-again-msg="${of}"]`);
  const differ = passwordMismatches(app.settings).includes(of);
  if (msg) msg.hidden = !differ;
  el.parentElement?.classList.toggle('err', differ);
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
