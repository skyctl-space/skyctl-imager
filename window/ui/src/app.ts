// The controller: what each click does. It turns choices into command lines (commands.ts), runs
// them (bridge.ts) and folds the events into the state (model.ts). It never touches a disk.

import * as C from './commands.ts';
import * as B from './bridge.ts';
import { PHONE_APPS } from './links.ts';
import {
  USB_DRIVER_URL, type Chosen, type Ev, type Release, type Settings, boxKind, crashedError, flowOf, isCm4, newRun, reduceEvent, releaseChoices, rememberable, rememberedCountry, settingsFile, passwordMismatches, suggestName, systemKind, validateSettings,
} from './model.ts';
import type { App, BoxInfo, DiskRow, FolderRow, HomeInfo, ScreenId } from './state.ts';
import { LibCtl } from './libctl.ts';
import { sdBackupPlan } from './sdbackup.ts';
import { redactEvent } from './library.ts';

export function defaultSettings(): Settings {
  let tz = 'UTC';
  try {
    tz = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    /* keep UTC */
  }
  // No quiet default: the country is a legal radio setting, and the language says nothing about where the box will be used. The person chooses.
  return {
    hostname: '', hostnameSuggested: true, timezone: tz, password: '', sshKeys: [], hotspotOn: false, hotspotName: 'Nightbase-Field', hotspotNameSuggested: true, hotspotPassword: '', passwordAgain: '', hotspotPasswordAgain: '', againSeen: { password: false, hotspotPassword: false },
    homeOn: false, homeName: '', homePassword: '',
    country: '', countryChosen: false, band: 'a', channel: null, antenna: 'external', formatData: false, remember: true,
  };
}

/** What the run of an SD card passes for its backup: nothing when the person turned it off or there is nowhere to keep it. */
function sdBackupTarget(a: App): C.PiBackup | undefined {
  const p = sdBackupPlan(a);
  if (!p.on) return undefined;
  return p.where === 'library' ? { library: a.library!.path } : { folder: p.folder! };
}

export function makeApp(): App {
  return {
    screen: 'libsetup', hist: [], boxes: [], releases: { state: 'idle', list: [], errors: [] }, olderOpen: [], settings: defaultSettings(),
    showProblems: false, acks: {}, typed: '', disks: { state: 'idle', list: [] }, fingerprints: [], cm4: {},
    done: { lookup: 'idle' }, tries: 0, showCmd: false, chrome: false, now: Date.now(), frozen: false,
    libSetup: { adopt: true, busy: false }, listen: { state: 'idle' }, nick: '', boardNames: {}, boardHostnames: {}, advancedOpen: false, showHomePassword: false, moreOpen: false, noWay: false, linkOpen: false, link: { code: '' }, intent: 'install',
    import: {}, sd: false, sdBackup: {}, disksFold: false,
  };
}

export class Controller {
  app: App;
  render: () => void;
  private timers: number[] = [];
  private starting = false;
  readonly lib: LibCtl;

  constructor(app: App, render: () => void) {
    this.app = app;
    this.render = render;
    this.lib = new LibCtl(this);
  }

  get env(): C.Env {
    const a = this.app;
    const i = a.info;
    const lib = !a.sd && a.library?.state === 'ok' ? a.library.path : undefined;
    return {
      backups: i?.backups ?? 'Backups', releases: lib ? `${lib}/releases` : (i?.releases ?? 'Releases'), simArgs: i?.sim_args ? i.sim_args.split(/\s+/).filter(Boolean) : undefined, bootFiles: a.cm4.bootFiles, library: lib,
    };
  }

  // ------------------------------------------------------------ start

  async init(): Promise<void> {
    const a = this.app;
    try {
      const info = await B.invoke<HomeInfo>('home_info');
      a.info = info;
      if (info.cli_error) {
        a.fatal = info.cli_error;
        this.render();
        return;
      }
      this.applyRemembered(info);
      a.boardNames = info.board_names ?? {};
      a.boardHostnames = info.board_hostnames ?? {};
      a.old = info.old_home && (info.old_home.backups > 0 || info.old_home.fingerprints > 0 || info.old_home.releases > 0) ? info.old_home : undefined;
      const r = await B.runToEnd(C.boxesArgs());
      const list = (r.result?.boxes as { id: string; name: string; supported: boolean; detail?: string; untested?: boolean }[] | undefined) ?? [];
      a.signing = typeof r.result?.signing === 'string' ? r.result.signing : undefined;
      a.boxes = list.map((b): BoxInfo => ({ id: b.id, name: b.name, supported: b.supported, detail: b.detail, untested: b.untested }));
      if (!a.boxes.length) a.fatal = r.error ? String(r.error.message) : 'The command line did not list the boxes.';
    } catch (e) {
      a.fatal = String(e);
    }
    this.render();
    this.timers.push(window.setInterval(() => this.tick(), 1000));
    if (!a.fatal) await this.lib.open();
    this.render();
  }

  applyRemembered(info: HomeInfo): void {
    const s = this.app.settings;
    const m = info.remembered as Record<string, unknown>;
    if (typeof m.timezone === 'string' && m.timezone) s.timezone = m.timezone;
    const rc = rememberedCountry(m);
    if (rc) {
      s.country = rc;
      s.countryChosen = true;
    }
    // The hotspot name is not restored: it follows the box's name (see followBox).
    if (typeof m.home_wifi_name === 'string' && m.home_wifi_name) s.homeName = m.home_wifi_name;
    if (m.home_wifi_on === true && s.homeName) s.homeOn = true;
    if (m.band === 'a' || m.band === 'bg') s.band = m.band;
    if (m.antenna === 'internal' || m.antenna === 'external') s.antenna = m.antenna;
    // A folder path only: the window never reads what is in it.
    if (typeof m.boot_files === 'string' && m.boot_files) this.app.cm4.bootFiles = m.boot_files;
    const found = info.ssh_keys.map((k) => ({ key: k.key, label: `Found in ${k.file} on this computer`, on: false }));
    const remembered = Array.isArray(m.ssh_keys) ? (m.ssh_keys as string[]) : [];
    for (const k of remembered) if (!found.some((f) => f.key === k)) found.push({ key: k, label: 'Remembered from last time', on: true });
    // A found key is offered, ticked only if it was ticked last time or it is the only one.
    for (const f of found) if (remembered.includes(f.key) || (found.length === 1 && !remembered.length)) f.on = true;
    s.sshKeys = found;
  }

  tick(): void {
    const a = this.app;
    if (a.frozen) return;
    a.now = Date.now();
    if ((a.screen === 'run' || a.screen === 'import') && a.run && !a.run.result && !a.run.error) this.render();
  }

  // ------------------------------------------------------------ navigation

  go(screen: ScreenId): void {
    this.app.hist.push(this.app.screen);
    this.app.screen = screen;
    this.render();
    void this.enter(screen);
  }

  async enter(screen: ScreenId): Promise<void> {
    const a = this.app;
    if (screen === 'system' && a.box && a.releases.state !== 'ready') await this.loadReleases();
    if (screen === 'system') this.autoPick();
    if (screen === 'disks') await this.loadDisks();
    if (screen === 'sdcard') {
      if (a.releases.state !== 'ready') await this.loadReleases();
      this.autoPick();
      if (a.disks.state === 'idle') await this.loadDisks();
    }
    if (screen === 'rescue-fp') {
      a.fingerprints = await B.invoke<FolderRow[]>('list_folders', { kind: 'fingerprints' }).catch(() => []);
    }
    this.render();
  }

  /** The newest release of the first system is pre-selected, never downloaded: that waits for the person's click on Download (or Use, when it is in the library already). */
  autoPick(): void {
    const a = this.app;
    if (a.chosen || a.releases.state !== 'ready') return;
    if (a.preselected && a.releases.list.some((r) => r.id === a.preselected)) return;
    a.preselected = releaseChoices(a.releases.list, false)[0]?.id;
  }

  back(): void {
    const a = this.app;
    const prev = a.hist.pop();
    if (prev) {
      a.screen = prev;
      a.run = undefined;
      a.advancedOpen = false;
      this.render();
      this.lib.leave(prev);
      void this.enter(prev);
    }
  }

  reset(keepSystem = false): void {
    const a = this.app;
    const keep = a.settings;
    const box = a.box;
    const chosen = a.chosen;
    const action = a.action;
    Object.assign(a, makeApp(), { boxes: a.boxes, signing: a.signing, info: a.info, settings: keep, showCmd: a.showCmd, chrome: a.chrome, theme: a.theme, library: a.library, boardNames: a.boardNames, boardHostnames: a.boardHostnames, old: a.old, screen: 'connect' });
    a.screen = a.library ? (a.library.state === 'ok' ? 'connect' : 'libmissing') : 'libsetup';
    if (keepSystem) {
      a.box = box;
      a.chosen = chosen;
      a.action = action;
    }
    this.cleanupSettingsFile();
  }

  // ------------------------------------------------------------ the choice screens

  async rememberBoot(): Promise<void> {
    const a = this.app;
    if (a.settings.remember) await B.invoke('save_remembered', { value: rememberable(a.settings, undefined, undefined, a.cm4.bootFiles) }).catch(() => {});
  }

  async dispatch(act: string, el: HTMLElement): Promise<void> {
    const a = this.app;
    const id = el.dataset.id ?? '';
    switch (act) {
      case 'help':
        await B.invoke('open_url', { url: 'https://github.com/skyctl-space/skyctl-imager#readme' }).catch(() => {});
        return;
      case 'toggle-cmd':
        a.showCmd = !a.showCmd;
        break;
      case 'next':
        await this.next();
        return;
      case 'back':
        this.back();
        return;
      case 'show-all':
        a.olderOpen = a.olderOpen.includes(id) ? a.olderOpen.filter((x) => x !== id) : [...a.olderOpen, id];
        break;
      case 'select-release':
        // Choosing a card only marks it; nothing is downloaded.
        if (a.chosen?.state !== 'downloading') {
          a.preselected = id;
          if (a.chosen?.source === 'release' && a.chosen.release?.id !== id) a.chosen = undefined;
        }
        break;
      case 'pick-release':
        await this.pickRelease(id);
        return;
      case 'choose-file': {
        const p = await B.invoke<string | null>('pick_file').catch(() => null);
        if (p) await this.useBundle(p);
        return;
      }
      case 'choose-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: null }).catch(() => null);
        if (p) await this.useBundle(p);
        return;
      }
      case 'set': {
        const f = el.dataset.f ?? '';
        const v = el.dataset.v ?? '';
        if (f === 'band') {
          a.settings.band = v as 'a' | 'bg';
          a.settings.channel = null;
        } else if (f === 'antenna') a.settings.antenna = v as 'internal' | 'external';
        break;
      }
      case 'accept-country':
        a.settings.country = el.dataset.id ?? '';
        a.settings.countryChosen = a.settings.country !== '';
        break;
      case 'toggle-remember':
        a.settings.remember = !a.settings.remember;
        break;
      case 'toggle-key':
        a.settings.sshKeys[Number(el.dataset.i)].on = !a.settings.sshKeys[Number(el.dataset.i)].on;
        break;
      case 'pick-boot-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.cm4.bootFiles ?? null }).catch(() => null);
        if (p) {
          a.cm4.bootFiles = p;
          a.bootOkFor = undefined;
          await this.rememberBoot();
        }
        break;
      }
      case 'clear-boot':
        a.cm4.bootFiles = undefined;
        a.bootOkFor = undefined;
        await this.rememberBoot();
        break;
      case 'get-boot-files':
        a.bootOkFor = undefined;
        await this.startRun();
        return;
      case 'open-logs':
        await B.invoke('open_logs').catch(() => {});
        return;
      case 'verify-now':
        await this.verifyNow();
        return;
      case 'wrongbox-expert':
        // The expert override of the box identity check: a separate, explicit confirmation.
        a.busy = a.busy === 'wrongbox' ? undefined : 'wrongbox';
        a.acks.wrong_box = false;
        a.typed = '';
        break;
      case 'wrongbox-go':
        await this.wrongBoxGo();
        return;
      case 'install-usb-driver': {
        // Raspberry Pi's own installer, fetched and checked by the command line; Windows shows its prompt. Then look again.
        const r = await B.runToEnd(C.installUsbDriverArgs(this.env)).catch(() => undefined);
        // It could not be fetched, started or did not bind WinUSB: say why, with the by-hand steps (on the Connect screen).
        if (!r?.result) {
          a.listen = { state: 'idle', error: { ...(r?.error ?? ({ event: 'error', message: 'The driver installer could not be fetched or started.' } as Ev)), code: 'usb_driver_missing' } };
          if (a.screen !== 'connect') await B.invoke('open_url', { url: USB_DRIVER_URL }).catch(() => {});
          this.render();
        } else if (a.listen.error) {
          // Listening for a box on the Connect screen (no run to repeat): listen again now the driver is installed.
          a.listen = { state: 'idle' };
          void this.lib.startListen();
        } else await this.retry();
        return;
      }
      case 'open-usb-driver':
        await B.invoke('open_url', { url: USB_DRIVER_URL }).catch(() => {});
        return;
      case 'open-pane':
        await B.invoke('open_privacy_pane', { which: id }).catch(() => {});
        return;
      case 'access-again':
        await this.checkAccess();
        return;
      case 'toggle-format':
        a.settings.formatData = !a.settings.formatData;
        break;
      case 'add-key-file': {
        const k = await B.invoke<string | null>('pick_key_file').catch(() => null);
        if (k) this.addKey(k, 'Added from a file');
        return;
      }
      case 'paste-key':
        a.busy = a.busy === 'paste-key' ? undefined : 'paste-key';
        break;
      case 'paste-ok': {
        const v = (document.getElementById('f-paste') as HTMLInputElement | null)?.value.trim() ?? '';
        if (/^(ssh-ed25519|ssh-rsa|ecdsa-sha2-|sk-)/.test(v)) {
          this.addKey(v, 'Pasted');
          a.busy = undefined;
        }
        break;
      }
      case 'ack':
        a.acks[id] = !a.acks[id];
        break;
      case 'pick-disk':
        a.disk = id;
        break;
      case 'refresh-disks':
        await this.loadDisks();
        return;
      case 'pick-folder-row':
        await this.chooseFolder(id);
        return;
      case 'choose-fp-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.info?.app_home ?? null }).catch(() => null);
        if (p) await this.chooseFolder(p);
        return;
      }
      case 'to-prepare':
        this.go('prepare');
        return;
      case 'start-run':
        await this.startRun();
        return;
      case 'stop':
        await this.stop();
        return;
      case 'retry':
        await this.retry();
        return;
      case 'write-again':
        await this.writeAgain();
        return;
      case 'choose-disk-again':
        a.run = undefined;
        a.disk = undefined;
        a.screen = 'disks';
        await this.loadDisks();
        return;
      case 'back-to-step':
        this.back();
        return;
      case 'go-rescue':
        this.reset();
        break;
      case 'look-again':
        this.startLookup();
        break;
      case 'open-skyctl':
        await B.invoke('open_url', { url: `http://${a.settings.hostname}.local` }).catch(() => {});
        return;
      case 'open-phone-android':
        await B.invoke('open_url', { url: PHONE_APPS.android.url }).catch(() => {});
        return;
      case 'open-phone-ios':
        if (PHONE_APPS.ios.url) await B.invoke('open_url', { url: PHONE_APPS.ios.url }).catch(() => {});
        return;
      case 'reveal':
        await B.invoke('reveal', { path: el.dataset.path ?? '' }).catch(() => {});
        return;
      case 'save-report':
        await this.saveReport();
        return;
      case 'finish':
        this.reset();
        if (a.screen === 'connect') void this.lib.startListen();
        break;
      case 'another': {
        // The same box type again: a new name, the same system, back to Connect for the next board.
        const not = [a.settings.hostname];
        this.cleanupSettingsFile();
        const keepSys = a.chosen;
        this.reset();
        a.chosen = keepSys;
        a.settings.hostname = suggestName(a.box ?? 'asiair-plus-cm4', Math.random, not);
        a.settings.hostnameSuggested = true;
        a.settings.password = '';
        a.settings.hotspotPassword = '';
        a.settings.homePassword = '';
        a.settings.passwordAgain = '';
        a.settings.hotspotPasswordAgain = '';
        a.settings.againSeen = { password: false, hotspotPassword: false };
        void this.lib.startListen();
        break;
      }
      case 'rescue-then-install':
        this.reset();
        if (a.screen === 'connect') void this.lib.startListen();
        break;
      default:
        if (await this.libAct(act, id, el)) return;
        break;
    }
    this.render();
  }

  /** The acts of the library screens (libctl.ts, libviews.ts). Returns true when it handled one. */
  async libAct(act: string, id: string, el: HTMLElement): Promise<boolean> {
    const a = this.app;
    const L = this.lib;
    switch (act) {
      case 'lib-choose':
        await L.choose();
        return true;
      case 'lib-change':
        await L.change();
        return true;
      case 'lib-keep':
        L.keep();
        return true;
      case 'lib-use':
        await L.use();
        return true;
      case 'lib-skip':
      case 'goto-sd-first':
        L.skip();
        return true;
      case 'lib-adopt-toggle':
        a.libSetup.adopt = !a.libSetup.adopt;
        this.render();
        return true;
      case 'lib-recheck':
        await L.recheck();
        return true;
      case 'open-library':
        await L.openLibrary();
        return true;
      case 'lib-connect':
        a.hist = [];
        a.wantBoard = undefined;
        a.putFolder = undefined;
        a.ident = undefined;
        a.screen = a.library?.state === 'ok' ? 'connect' : 'libmissing';
        this.render();
        void L.startListen();
        return true;
      case 'lib-select':
        await L.select(id);
        return true;
      case 'lib-check':
        await L.check();
        return true;
      case 'lib-putback':
        await L.putBack(id, el.dataset.kind ?? 'stock');
        return true;
      case 'lib-import':
        L.startImport(a.library?.list?.boards.find((b) => b.board_key === a.library?.selected)?.box ?? 'asiair-plus-cm4');
        return true;
      case 'show-me':
        a.showMe = id as 'cm4' | 'rk';
        break;
      case 'show-me-close':
        a.showMe = undefined;
        break;
      case 'listen-again':
        a.listen = { state: 'idle' };
        void L.startListen();
        break;
      case 'goto-sd':
        L.toSd();
        return true;
      case 'pick-intent':
        a.intent = id === 'factory' ? 'factory' : 'install';
        break;
      case 'more-open':
        a.moreOpen = true;
        break;
      case 'more-close':
        a.moreOpen = false;
        break;
      case 'more-backup':
        a.moreOpen = false;
        a.action = 'backup';
        this.go('prepare');
        return true;
      case 'more-fingerprint':
        a.moreOpen = false;
        a.action = 'fingerprint';
        this.go('dlmode');
        return true;
      case 'more-rescue':
        a.moreOpen = false;
        a.action = 'rescue';
        this.go('rescue-fp');
        return true;
      case 'more-verify':
        a.moreOpen = false;
        a.action = 'verify';
        this.go('system');
        return true;
      case 'more-import':
        a.moreOpen = false;
        L.startImport();
        return true;
      case 'link-open':
        a.linkOpen = !a.linkOpen;
        break;
      case 'link-pick':
        await L.linkPick();
        return true;
      case 'link-go':
        await L.linkGo();
        return true;
      case 'advanced-open':
        a.advancedOpen = true;
        break;
      case 'advanced-close':
        a.advancedOpen = false;
        break;
      case 'advanced-reset': {
        const keep = a.settings;
        const d = defaultSettings();
        Object.assign(keep, { hotspotOn: d.hotspotOn, hotspotName: d.hotspotName, hotspotNameSuggested: true, hotspotPassword: '', hotspotPasswordAgain: '', homeOn: false, homeName: '', homePassword: '', band: d.band, channel: null, antenna: d.antenna, timezone: d.timezone, formatData: false });
        break;
      }
      case 'home-switch':
        a.settings.homeOn = !a.settings.homeOn;
        break;
      case 'home-show':
        a.showHomePassword = !a.showHomePassword;
        break;
      case 'hotspot-switch':
        a.settings.hotspotOn = !a.settings.hotspotOn;
        if (a.settings.hotspotOn && !a.settings.hotspotName) a.settings.hotspotName = 'Nightbase-Field';
        break;
      case 'go':
        await L.go();
        return true;
      case 'go-factory':
        await L.goFactory();
        return true;
      case 'no-way-back':
        L.learnNoWay();
        return true;
      case 'identify-again':
        a.run = undefined;
        a.ident = undefined;
        a.screen = 'connect';
        a.hist = [];
        this.render();
        void L.startListen();
        return true;
      case 'skip-backup':
        await L.skipBackup();
        break;
      case 'import-pick-file':
        await L.importPick('file');
        return true;
      case 'import-pick-folder':
        await L.importPick('folder');
        return true;
      case 'import-go':
        await L.importGo();
        return true;
      case 'import-done':
        a.run = undefined;
        await L.loadList();
        if (a.ident) await L.refreshIdent();
        this.back();
        return true;
      case 'import-from-error':
        a.run = undefined;
        L.startImport();
        return true;
      case 'sd-system':
        a.screen = 'system';
        a.hist = ['sdcard'];
        this.render();
        void this.enter('system');
        return true;
      case 'sd-disk':
        a.screen = 'disks';
        a.hist = ['sdcard'];
        this.render();
        void this.enter('disks');
        return true;
      case 'sd-name':
        a.screen = 'namepw';
        a.hist = ['sdcard'];
        break;
      case 'disks-fold':
        a.disksFold = !a.disksFold;
        break;
      case 'sd-backup-toggle': {
        const p = sdBackupPlan(a);
        a.sdBackup.on = !p.on;
        break;
      }
      case 'sd-backup-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.sdBackup.folder ?? null }).catch(() => null);
        if (p) {
          a.sdBackup.folder = p;
          a.sdBackup.on = true;
        }
        break;
      }
      case 'sd-no-backup-go':
        // "Write without a backup": the run that stopped is made again without it.
        a.sdBackup.on = false;
        a.run = undefined;
        await this.startRun();
        return true;
      case 'sd-go':
        a.acks = {};
        this.go('confirm');
        return true;
      case 'sd-reset':
        L.sdReset();
        return true;
      default:
        return false;
    }
    this.render();
    return true;
  }

  addKey(k: string, label: string): void {
    const ks = this.app.settings.sshKeys;
    const ex = ks.find((x) => x.key === k);
    if (ex) ex.on = true;
    else ks.push({ key: k, label, on: true });
  }

  /** Text fields write straight into the state (no re-render of the field itself). */
  input(field: string, value: string): void {
    const a = this.app;
    const s = a.settings;
    switch (field) {
      case 'hostname':
        s.hostname = value.toLowerCase();
        s.hostnameSuggested = false;
        break;
      case 'timezone':
        s.timezone = value;
        break;
      case 'password':
        s.password = value;
        break;
      case 'passwordAgain':
        s.passwordAgain = value;
        s.againSeen.password = true;
        break;
      case 'hotspotPasswordAgain':
        s.hotspotPasswordAgain = value;
        s.againSeen.hotspotPassword = true;
        break;
      case 'hotspotName':
        s.hotspotName = value;
        s.hotspotNameSuggested = value === '';
        break;
      case 'hotspotPassword':
        s.hotspotPassword = value;
        break;
      case 'homeName':
        s.homeName = value;
        break;
      case 'homePassword':
        s.homePassword = value;
        break;
      case 'country':
        s.country = value;
        s.countryChosen = value !== '';
        break;
      case 'channel':
        s.channel = value ? Number(value) : null;
        break;
      case 'typed':
        a.typed = value;
        break;
      case 'nick':
        a.nick = value;
        break;
      case 'linkcode':
        a.link.code = value;
        break;
      default:
        break;
    }
  }

  // ------------------------------------------------------------ next

  /** The settings are checked: the first problem is shown (Advanced opens when it is there). Returns it, or undefined. */
  async validate(): Promise<string | undefined> {
    const a = this.app;
    const mism = passwordMismatches(a.settings);
    if (mism.length) {
      a.settings.againSeen = { password: true, hotspotPassword: true };
      a.advancedOpen = !mism.includes('password');
      this.render();
      return 'The two passwords differ.';
    }
    const problems = validateSettings(a.settings, systemKind(a.chosen), true);
    if (problems.length) {
      a.showProblems = true;
      a.advancedOpen = !['hostname', 'password'].includes(problems[0].field);
      this.render();
      return problems[0].message;
    }
    // The name the box was given is kept by its board, so the next write of this board suggests the same one.
    const key = a.ident?.boardKey;
    if (key && !a.sd) {
      a.boardHostnames = { ...a.boardHostnames, [key]: a.settings.hostname };
      await B.invoke('save_board_hostname', { key, name: a.settings.hostname }).catch(() => {});
    }
    if (a.settings.remember) await B.invoke('save_remembered', { value: rememberable(a.settings, undefined, undefined, a.cm4.bootFiles) }).catch(() => {});
    return undefined;
  }

  async next(): Promise<void> {
    const a = this.app;
    switch (a.screen) {
      case 'identified':
        await this.lib.identifiedNext();
        return;
      case 'system':
        if (a.chosen?.state !== 'ready') return;
        a.acks = {};
        if (a.sd) {
          a.screen = 'sdcard';
          a.hist = [];
          this.render();
          return;
        }
        if (a.action === 'verify') {
          this.go(boxKind(a.box) === 'cm4' ? 'prepare' : 'disks');
          return;
        }
        this.go('namepw');
        return;
      case 'namepw':
        await this.lib.nameNext();
        return;
      case 'disks':
        if (!a.disk) return;
        a.acks = {};
        if (a.sd) {
          a.screen = 'sdcard';
          a.hist = [];
          this.render();
          return;
        }
        this.go('confirm');
        return;
      case 'rescue-fp':
        if (!a.folderOk?.ok) return;
        a.acks = {};
        this.go('ack-rescue');
        return;
      default:
        return;
    }
  }

  // ------------------------------------------------------------ releases and bundles

  async loadReleases(): Promise<void> {
    const a = this.app;
    if (!a.box) return;
    a.releases.state = 'loading';
    this.render();
    const r = await B.runToEnd(C.releasesArgs(a.box, this.env));
    const list = ((r.result?.releases as Release[] | undefined) ?? []).filter((x) => x && typeof x.id === 'string');
    const errors = ((r.result?.errors as { system: string; code: string; message: string }[] | undefined) ?? []).slice();
    if (r.error) errors.push({ system: 'nightbase', code: String(r.error.code), message: String(r.error.message) });
    a.releases = { state: 'ready', list, errors };
  }

  async pickRelease(id: string): Promise<void> {
    const a = this.app;
    const r = a.releases.list.find((x) => x.id === id);
    if (!r || !a.box) return;
    a.preselected = r.id;
    if (r.downloaded && r.path) {
      // Already in the library and checked: used as it is, no download (works offline).
      const have: Chosen = { source: 'release', release: r, path: r.path, state: 'checking', title: r.title, version: r.version };
      a.chosen = have;
      this.render();
      await this.checkBundle(have);
      return;
    }
    const chosen: Chosen = { source: 'release', release: r, state: 'downloading', progress: 0, title: r.title, version: r.version };
    a.chosen = chosen;
    this.render();
    const out = await B.runToEnd(C.downloadArgs(a.box, r.id, this.env), {
      onEvent: (e) => {
        if (e.event === 'progress' && e.phase === 'download' && Number(e.total_bytes) > 0) {
          chosen.progress = Number(e.done_bytes) / Number(e.total_bytes);
          this.render();
        }
      },
    }).catch((e) => ({ result: undefined, error: { event: 'error', code: 'spawn', message: String(e) } as Ev, events: [], code: null, stderr: '' }));
    if (a.chosen !== chosen) return; // the person chose something else meanwhile
    if (out.error || !out.result?.path) {
      chosen.state = 'failed';
      chosen.error = String(out.error?.message ?? 'The download did not finish.');
      this.render();
      return;
    }
    chosen.path = String(out.result.path);
    await this.checkBundle(chosen);
  }

  async useBundle(path: string): Promise<void> {
    const chosen: Chosen = { source: 'file', path, state: 'checking' };
    this.app.chosen = chosen;
    this.render();
    await this.checkBundle(chosen);
  }

  /** `plan --offline`: checksums, the title, the kind. */
  async checkBundle(chosen: Chosen): Promise<void> {
    const a = this.app;
    if (!a.box || !chosen.path) return;
    chosen.state = 'checking';
    this.render();
    const out = await B.runToEnd(C.planOfflineArgs(a.box, chosen.path)).catch((e) => ({ result: undefined, error: { event: 'error', code: 'spawn', message: String(e) } as Ev, events: [], code: null, stderr: '' }));
    if (a.chosen !== chosen) return;
    if (out.error || !out.result) {
      chosen.state = 'failed';
      chosen.error = String(out.error?.message ?? 'The bundle did not check.');
    } else {
      const r = out.result;
      chosen.title = typeof r.title === 'string' ? r.title : chosen.title;
      chosen.version = typeof r.version === 'string' ? r.version : chosen.version;
      chosen.kind = typeof r.kind === 'string' ? r.kind : chosen.kind;
      chosen.imageBytes = typeof r.image_bytes === 'number' ? r.image_bytes : Array.isArray(r.parts) ? (r.parts as { bytes: number }[]).reduce((s, p) => s + p.bytes, 0) : undefined;
      chosen.state = 'ready';
    }
    this.render();
  }

  // ------------------------------------------------------------ disks, folders

  async loadDisks(): Promise<void> {
    const a = this.app;
    if (!a.box) return;
    a.disks = { state: 'loading', list: [] };
    this.render();
    const r = await B.runToEnd(C.disksArgs(a.box, this.env)).catch((e) => ({ result: undefined, error: { event: 'error', code: 'spawn', message: String(e) } as Ev, events: [], code: null, stderr: '' }));
    const raw = (r.result?.disks as Record<string, unknown>[] | undefined) ?? [];
    const list: DiskRow[] = raw.map((d) => ({
      id: String(d.id), model: String(d.model ?? ''), size_bytes: Number(d.size_bytes ?? 0), bus: String(d.bus ?? ''), eligible: d.eligible === true,
      reasons: ((d.reasons as { message?: string }[] | undefined) ?? []).map((x) => String(x.message ?? x)), codes: ((d.reasons as { code?: string }[] | undefined) ?? []).map((x) => String(x.code ?? '')), volumes: ((d.mounts as string[] | undefined) ?? []).map((m) => m.split('/').pop() ?? m), builtin_slot: d.builtin_slot === true,
    }));
    a.disks = { state: 'ready', list, error: r.error ? String(r.error.message) : undefined, min: typeof r.result?.min_bytes === 'number' ? r.result.min_bytes : undefined, max: typeof r.result?.max_bytes === 'number' ? r.result.max_bytes : undefined };
    if (a.disk && !list.some((d) => d.id === a.disk && d.eligible)) a.disk = undefined;
  }

  async chooseFolder(path: string): Promise<void> {
    const a = this.app;
    if (!a.box) return;
    a.folder = path;
    a.folderOk = { ok: false, message: '', checking: true };
    this.render();
    const r = await B.runToEnd(C.verifyArgs(a.box, path)).catch((e) => ({ result: undefined, error: { event: 'error', code: 'spawn', message: String(e) } as Ev, events: [], code: null, stderr: '' }));
    if (a.folder !== path) return;
    if (r.error || !r.result) a.folderOk = { ok: false, message: String(r.error?.message ?? 'It did not check.') };
    else if (a.action === 'rescue') {
      const l = await B.runToEnd(C.rescueLoaderArgs());
      a.folderOk = l.error ? { ok: false, message: `Rockchip's loader: ${String(l.error.message)}` } : { ok: true, message: "The fingerprint is whole and Rockchip's loader is here and checked." };
    } else a.folderOk = { ok: true, message: 'The backup matches its checksums.' };
    this.render();
  }

  // ------------------------------------------------------------ running

  private async settingsPath(): Promise<{ path: string } | { error: string }> {
    const a = this.app;
    const kind = systemKind(a.chosen);
    let hash = '';
    if (a.settings.password) {
      const h = await B.runToEnd(C.hashArgs(), { stdin: a.settings.password + '\n' });
      if (h.error || !h.result?.password_hash) return { error: String(h.error?.message ?? 'The password could not be hashed.') };
      hash = String(h.result.password_hash);
    }
    const file = settingsFile(a.settings, kind, hash, a.box ?? '');
    if (a.box === 'asiair-plus-rk3568' && a.settings.formatData) file.format_data = true;
    this.cleanupSettingsFile();
    const path = await B.invoke<string>('write_settings', { value: file });
    a.settingsFile = path;
    return { path };
  }

  /** Removes the file that was written and that no run has taken yet. A run's own file is removed by that run's end, never by anything else. */
  cleanupSettingsFile(): void {
    const p = this.app.settingsFile;
    this.app.settingsFile = undefined;
    if (p) void B.invoke('remove_settings', { path: p }).catch(() => {});
  }

  /** The argument list for what the person confirmed. */
  async buildArgv(): Promise<{ argv: string[] } | { error: string }> {
    const a = this.app;
    const box = a.box ?? '';
    const bundle = a.chosen?.path ?? '';
    const env = this.env;
    const token = a.ident?.token;
    if (a.action === 'backup') return { argv: C.backupLibrary(box, env) };
    if (a.action === 'factory') {
      if (a.putFolder) return { argv: C.restoreFolder(box, a.putFolder, env) };
      return { argv: C.restoreStock(box, a.ident?.boardKey ?? '', env, token) };
    }
    if (a.action === 'fingerprint') return { argv: C.fingerprintArgs(box, env) };
    if (a.action === 'rescue') return { argv: C.rescueArgs(box, a.folder ?? '', env) };
    const s = await this.settingsPath();
    if ('error' in s) return s;
    if (a.action === 'verify') return { argv: C.verifyDiskArgs(box, bundle, isCm4(box) ? undefined : a.disk, s.path, env) };
    if (flowOf(box, a.action) === 'cm4') return { argv: C.flashLibrary(box, bundle, s.path, env, { token, noWayBack: a.noWay || !!a.acks.no_way }) };
    if (flowOf(box, a.action) === 'rk') return { argv: a.screen === 'dlmode' ? C.planRk(box, bundle, s.path, env) : C.flashRk(box, bundle, s.path, env) };
    return { argv: C.flashPi(box, bundle, a.disk ?? '', s.path, env, sdBackupTarget(a)) };
  }

  /** The RK3568's dry run, before the flash. */
  async rkPlan(): Promise<{ argv: string[] } | { error: string }> {
    const a = this.app;
    const s = await this.settingsPath();
    if ('error' in s) return s;
    return { argv: C.planRk(a.box ?? '', a.chosen?.path ?? '', s.path, this.env) };
  }

  /** Free bytes of the volume holding `path`, or null when it cannot be told. */
  async roomIn(path: string): Promise<number | null> {
    return B.invoke<number | null>('free_space', { path }).catch(() => null);
  }

  /** The files a run reads that are on an external drive: the elevated copy may not be allowed to read them. */
  externalInputs(): string[] {
    const a = this.app;
    if (this.env.simArgs) return [];
    // On a Mac nothing runs as administrator: the disk is opened through the system's own helper and
    // every file is read by this app itself (macOS asks about a removable volume the usual way), so
    // there is nothing to check first.
    if (a.info?.os === 'macos') return [];
    const bk = a.sd ? sdBackupPlan(a) : undefined;
    const all = [a.chosen?.path, a.sd ? undefined : a.library?.path, a.putFolder, bk?.on ? (bk.where === 'library' ? a.library?.path : bk.folder) : undefined];
    return all.filter((p): p is string => typeof p === 'string' && p.startsWith('/Volumes/'));
  }

  /** The first-run check: can the elevated copy read the drive? One question, answered before a run that would fail an hour in. */
  async checkAccess(): Promise<void> {
    const a = this.app;
    const paths = this.externalInputs();
    a.access = { state: 'checking', paths };
    a.screen = 'access';
    this.render();
    const r = await B.runToEnd(C.checkAccessArgs(paths, this.env, true)).catch((e) => ({ result: undefined, error: { event: 'error', code: 'spawn', message: String(e) } as Ev, events: [], code: null, stderr: '' }));
    if (r.result?.ok === true) {
      a.access = { state: 'ok', paths, elevated: r.result.elevated === true };
      await this.startRun();
      return;
    }
    a.access = { state: 'blocked', paths, error: String(r.result?.error ?? r.error?.message ?? 'The files could not be read.'), fix: String(r.result?.fix ?? r.error?.next ?? ''), elevated: r.result?.elevated === true };
    this.render();
  }

  /** A write that was not checked: compare the disk with the bundle and the settings, reading only. */
  async verifyNow(): Promise<void> {
    const a = this.app;
    const disk = a.run?.disk;
    const s = await this.settingsPath();
    if ('error' in s) return;
    await this.startRun(C.verifyDiskArgs(a.box ?? '', a.chosen?.path ?? '', disk, s.path, this.env));
  }

  /** The expert's way on over a backup that is not of the chosen box: ticked, and the backup's code typed back. */
  async wrongBoxGo(): Promise<void> {
    const a = this.app;
    const code = /--confirm-unexpected ([0-9a-f]{8})/.exec(String(a.run?.error?.message ?? ''))?.[1];
    const folder = a.lastBackup;
    if (!a.acks.wrong_box || !code || a.typed.trim().toLowerCase() !== code || !folder) {
      a.wbNote = 'Tick the box and type the code shown above, exactly.';
      this.render();
      return;
    }
    const s = await this.settingsPath();
    if ('error' in s) return;
    a.wbNote = undefined;
    await this.startRun(C.installWrongBox(a.box ?? '', a.chosen?.path ?? '', folder, s.path, code, this.env));
  }

  async startRun(argvIn?: string[]): Promise<void> {
    // One start at a time: a second click or event while the first is still being set up would write a second settings file and take the first one its file.
    if (this.starting) return;
    this.starting = true;
    try {
      await this.startRunNow(argvIn);
    } finally {
      this.starting = false;
    }
  }

  private async startRunNow(argvIn?: string[]): Promise<void> {
    const a = this.app;
    let argv = argvIn;
    if (!argv && flowOf(a.box, a.action) !== 'rk' && !(a.access?.state === 'ok' && a.access.paths.join('\n') === this.externalInputs().join('\n')) && this.externalInputs().length > 0 && B.inShell()) {
      await this.checkAccess();
      return;
    }
    // The CM4's USB boot step needs Raspberry Pi's boot files: fetch and check them here, never in a terminal.
    if (!argv && flowOf(a.box, a.action) === 'cm4' && !this.env.simArgs && B.inShell() && a.bootOkFor !== (a.cm4.bootFiles ?? '') && !(a.ident?.token && (a.action === 'install' || a.action === 'factory'))) {
      await this.startRun(C.bootFilesArgs(this.env));
      return;
    }
    if (!argv) {
      const b = await this.buildArgv();
      if ('error' in b) {
        a.run = newRun([], Date.now());
        a.run.error = { event: 'error', code: 'settings', message: b.error };
        a.screen = 'run';
        this.render();
        return;
      }
      argv = b.argv;
    }
    const isPlan = argv.includes('plan') && a.box === 'asiair-plus-rk3568' && !argv.includes('--offline');
    const isRescue = argv.includes('rescue');
    const isImport = argv.includes('library') && argv.includes('import');
    const target: ScreenId = isPlan ? 'dlmode' : isRescue ? 'ack-rescue' : isImport ? 'import' : 'run';
    if (target === 'run' && a.screen !== 'run') a.hist.push(a.screen);
    if (this.lib && target === 'run') this.lib.stopListen();
    const run = newRun(argv, Date.now());
    const id = B.newId();
    // The settings file of this run is now the run's: only this run's end removes it.
    const mine = a.settingsFile && argv.includes(a.settingsFile) ? a.settingsFile : undefined;
    if (mine) a.settingsFile = undefined;
    const drop = (): void => {
      if (mine) void B.invoke('remove_settings', { path: mine }).catch(() => {});
    };
    a.run = run;
    a.runId = id;
    a.screen = target;
    this.render();
    const finished = (code: number | null, stderr: string): void => {
      drop();
      // An earlier run that ends late says nothing about the screen of the run that is going.
      if (a.runId !== id) return;
      run.exit = { code, stderr };
      if (!run.result && !run.error) run.error = crashedError(code, stderr);
      this.settleRun(isPlan);
    };
    try {
      await B.startCli(id, argv, { onEvent: (e) => this.onEvent(run, e, isPlan), onExit: finished });
    } catch (e) {
      run.error = { event: 'error', code: 'spawn', message: String(e) };
      drop();
      this.render();
    }
  }

  onEvent(run: App['run'] & object, e: Ev, isPlan: boolean): void {
    if (this.app.run !== run) return;
    reduceEvent(run, e, Date.now());
    if (typeof e.folder === 'string' && (e.code === 'backup_done' || e.code === 'backup_checked' || e.code === 'backup_started')) this.app.lastBackup = e.folder;
    if (e.event === 'result' && e.command === 'library_import' && this.app.import) void this.lib.loadList().then(() => this.render());
    if (e.event === 'result' && isPlan) this.app.run = undefined;
    this.app.now = Date.now();
    if (e.event === 'prompt' && e.code === 'remove_nrpiboot') this.startLookup();
    this.render();
  }

  /** After the process ended: a passed `plan` goes on to the confirmation; a flash that finished starts the lookup. */
  settleRun(isPlan: boolean): void {
    const a = this.app;
    const run = a.run;
    if (run?.argv.includes('boot-files') && run.result && !run.error) {
      // The boot files are in place and checked: the run that was asked for goes on by itself.
      a.bootOkFor = a.cm4.bootFiles ?? '';
      this.render();
      void this.startRun();
      return;
    }
    if (isPlan && (!run || run.result)) {
      a.run = undefined;
      a.screen = 'nowayback';
      a.acks = {};
      a.typed = '';
      // A box that has a factory system backup in the library (an imported one) has a way back: it goes on without the red screen.
      if (a.ident?.stockBackup) {
        a.acks = { no_backup: true, revert_via_zwo: true, pictures_erased: true };
        a.typed = 'I understand';
        void this.startRun();
        return;
      }
    } else if (run?.result && run.result.command !== 'verify_disk' && a.action !== 'verify' && a.action !== 'backup' && a.action !== 'factory' && a.action !== 'fingerprint' && a.action !== 'rescue') this.startLookup();
    this.render();
  }

  async stop(): Promise<void> {
    const a = this.app;
    if (!a.runId) {
      this.back();
      return;
    }
    const id = a.runId;
    try {
      await B.sendStdin(id, 'cancel\n');
    } catch {
      /* already ended */
    }
    // The tool stops at a safe point and says so. If it does not within 20 s, it is ended.
    window.setTimeout(() => {
      if (this.app.run && !this.app.run.error && !this.app.run.result && this.app.runId === id) void B.killCli(id).catch(() => {});
    }, 20_000);
  }

  async retry(): Promise<void> {
    const a = this.app;
    const prev = a.run;
    if (!prev) return;
    const err = prev.error;
    if (err?.code === 'no_box' || err?.code === 'no_disk' || err?.code === 'elevation_denied') {
      // The same command again; a settings file is made fresh.
      const b = await this.buildArgv();
      await this.startRun('argv' in b ? b.argv : prev.argv);
      return;
    }
    // A settings file of the earlier run is gone (removed when it ended): the same command with a fresh one.
    const at = prev.argv.indexOf('--settings');
    if (at >= 0 && at + 1 < prev.argv.length) {
      const s = await this.settingsPath();
      if ('error' in s) return;
      const argv = prev.argv.slice();
      argv[at + 1] = s.path;
      await this.startRun(argv);
      return;
    }
    await this.startRun(prev.argv);
  }

  async writeAgain(): Promise<void> {
    this.app.tries += 1;
    await this.retry();
  }

  // ------------------------------------------------------------ the end: find the box

  startLookup(): void {
    const a = this.app;
    const name = a.settings.hostname;
    const t0 = Date.now();
    a.done = { lookup: 'searching', name };
    const token = t0;
    const poll = async (): Promise<void> => {
      if (a.done.name !== name || a.done.lookup !== 'searching' || a.done.seconds === -1) return;
      const ip = await B.invoke<string | null>('resolve_local', { name }).catch(() => null);
      if (a.done.lookup !== 'searching' || a.done.name !== name) return;
      if (ip) {
        a.done = { lookup: 'found', ip, name, seconds: Math.round((Date.now() - token) / 1000) };
        this.render();
        return;
      }
      if (Date.now() - token > 5 * 60_000) {
        a.done = { lookup: 'notfound', name };
        this.render();
        return;
      }
      window.setTimeout(() => void poll(), 4000);
    };
    void poll();
  }

  async saveReport(): Promise<void> {
    const r = this.app.run;
    if (!r) return;
    // The report never carries a whole board id: only its last four (library.md 3.2).
    const text = r.log.map((e) => JSON.stringify(redactEvent(e))).join('\n') + '\n';
    const p = await B.invoke<string>('save_report', { text }).catch(() => '');
    if (p) await B.invoke('reveal', { path: p }).catch(() => {});
  }
}
