// The controller: what each click does. It turns choices into command lines (commands.ts), runs
// them (bridge.ts) and folds the events into the state (model.ts). It never touches a disk.

import * as C from './commands.ts';
import * as B from './bridge.ts';
import {
  type Action, type Chosen, type Ev, type Release, type Settings, crashedError, flowOf, gb, needBackupBytes, newRun, reduceEvent, rememberable, settingsFile, suggestName, systemKind, validateSettings,
} from './model.ts';
import type { App, BoxInfo, DiskRow, FolderRow, HomeInfo, ScreenId, SettingsTab } from './state.ts';

export const TABS: SettingsTab[] = ['General', 'Login', 'Wi-Fi hotspot', 'Advanced'];

export function defaultSettings(): Settings {
  let tz = 'UTC';
  try {
    tz = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    /* keep UTC */
  }
  const region = (navigator.language.split('-')[1] ?? 'US').toUpperCase();
  return {
    hostname: '', hostnameSuggested: true, timezone: tz, password: '', sshKeys: [], hotspotOn: true, hotspotName: 'Nightbase-Field', hotspotPassword: '',
    country: /^[A-Z]{2}$/.test(region) ? region : 'US', band: 'a', channel: null, antenna: 'external', formatData: false, remember: true,
  };
}

export function makeApp(): App {
  return {
    screen: 'box', hist: [], boxes: [], releases: { state: 'idle', list: [], errors: [] }, showAllReleases: false, settings: defaultSettings(), tab: 'General', tabsSeen: [],
    showProblems: false, acks: {}, typed: '', disks: { state: 'idle', list: [] }, backups: [], fingerprints: [], override: { open: false, ticks: [], code: '' }, cm4: { backupMode: 'new' },
    done: { lookup: 'idle' }, tries: 0, showCmd: false, chrome: false, now: Date.now(), frozen: false,
  };
}

export class Controller {
  app: App;
  render: () => void;
  private timers: number[] = [];

  constructor(app: App, render: () => void) {
    this.app = app;
    this.render = render;
  }

  get env(): C.Env {
    const i = this.app.info;
    return { backups: i?.backups ?? 'Backups', releases: i?.releases ?? 'Releases', simArgs: i?.sim_args ? i.sim_args.split(/\s+/).filter(Boolean) : undefined, bootFiles: this.app.cm4.bootFiles };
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
      const r = await B.runToEnd(C.boxesArgs());
      const list = (r.result?.boxes as { id: string; name: string; supported: boolean; detail?: string }[] | undefined) ?? [];
      a.boxes = list.map((b): BoxInfo => ({ id: b.id, name: b.name, supported: b.supported, detail: b.detail }));
      if (!a.boxes.length) a.fatal = r.error ? String(r.error.message) : 'The command line did not list the boxes.';
    } catch (e) {
      a.fatal = String(e);
    }
    this.render();
    this.timers.push(window.setInterval(() => this.tick(), 1000));
  }

  applyRemembered(info: HomeInfo): void {
    const s = this.app.settings;
    const m = info.remembered as Record<string, unknown>;
    if (typeof m.timezone === 'string' && m.timezone) s.timezone = m.timezone;
    if (typeof m.country === 'string' && /^[A-Z]{2}$/.test(m.country)) s.country = m.country;
    if (typeof m.hotspot_name === 'string' && m.hotspot_name) s.hotspotName = m.hotspot_name;
    if (m.band === 'a' || m.band === 'bg') s.band = m.band;
    if (m.antenna === 'internal' || m.antenna === 'external') s.antenna = m.antenna;
    // A folder path only: the window never reads what is in it.
    if (typeof m.firmware_from === 'string' && m.firmware_from) this.app.cm4.firmwareFrom = m.firmware_from;
    if (typeof m.backup_to === 'string' && m.backup_to) this.app.cm4.backupTo = m.backup_to;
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
    if (a.screen === 'run' && a.run && !a.run.result && !a.run.error) this.render();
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
    if (screen === 'disks') await this.loadDisks();
    if (screen === 'choose-backup') {
      a.backups = await B.invoke<FolderRow[]>('list_folders', { kind: 'backups' }).catch(() => []);
    }
    if (screen === 'rescue-fp') {
      a.fingerprints = await B.invoke<FolderRow[]>('list_folders', { kind: 'fingerprints' }).catch(() => []);
    }
    this.render();
  }

  back(): void {
    const a = this.app;
    const prev = a.hist.pop();
    if (prev) {
      a.screen = prev;
      a.run = undefined;
      a.override.open = false;
      this.render();
      void this.enter(prev);
    }
  }

  reset(keepSystem = false): void {
    const a = this.app;
    const keep = a.settings;
    const box = a.box;
    const chosen = a.chosen;
    const action = a.action;
    Object.assign(a, makeApp(), { boxes: a.boxes, info: a.info, settings: keep, showCmd: a.showCmd, chrome: a.chrome, theme: a.theme });
    if (keepSystem) {
      a.box = box;
      a.chosen = chosen;
      a.action = action;
    }
    this.cleanupSettingsFile();
  }

  // ------------------------------------------------------------ the choice screens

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
      case 'pick-box':
        if (a.box !== id) {
          a.box = id;
          a.action = id === 'raspberry-pi' ? 'install' : undefined;
          a.chosen = undefined;
          a.releases = { state: 'idle', list: [], errors: [] };
          a.settings.hostname = suggestName(id, Math.random);
          a.settings.hostnameSuggested = true;
        }
        break;
      case 'pick-action':
        a.action = id as Action;
        a.chosen = a.action === 'install' ? a.chosen : undefined;
        break;
      case 'next':
        await this.next();
        return;
      case 'back':
        this.back();
        return;
      case 'show-all':
        a.showAllReleases = !a.showAllReleases;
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
      case 'tab':
        a.tab = id as SettingsTab;
        break;
      case 'set': {
        const f = el.dataset.f ?? '';
        const v = el.dataset.v ?? '';
        if (f === 'band') {
          a.settings.band = v as 'a' | 'bg';
          a.settings.channel = null;
        } else if (f === 'antenna') a.settings.antenna = v as 'internal' | 'external';
        break;
      }
      case 'toggle-remember':
        a.settings.remember = !a.settings.remember;
        break;
      case 'toggle-key':
        a.settings.sshKeys[Number(el.dataset.i)].on = !a.settings.sshKeys[Number(el.dataset.i)].on;
        break;
      case 'backup-mode':
        a.cm4.backupMode = id === 'existing' ? 'existing' : 'new';
        a.acks = {};
        break;
      case 'pick-existing-backup': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.cm4.existingBackup ?? a.info?.backups ?? null }).catch(() => null);
        if (p) a.cm4.existingBackup = p;
        break;
      }
      case 'pick-backup-to': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.cm4.backupTo ?? null }).catch(() => null);
        if (p) {
          a.cm4.backupTo = p;
          await this.rememberFirmware();
        }
        break;
      }
      case 'pick-boot-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.cm4.bootFiles ?? null }).catch(() => null);
        if (p) {
          a.cm4.bootFiles = p;
          a.bootOkFor = undefined;
          await this.rememberFirmware();
        }
        break;
      }
      case 'clear-boot':
        a.cm4.bootFiles = undefined;
        a.bootOkFor = undefined;
        await this.rememberFirmware();
        break;
      case 'get-boot-files':
        a.bootOkFor = undefined;
        await this.startRun();
        return;
      case 'open-logs':
        await B.invoke('open_logs').catch(() => {});
        return;
      case 'pick-fw-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.cm4.firmwareFrom ?? a.info?.backups ?? null }).catch(() => null);
        if (p) {
          a.cm4.firmwareFrom = p;
          await this.rememberFirmware();
        }
        break;
      }
      case 'clear-fw':
        a.cm4.firmwareFrom = undefined;
        await this.rememberFirmware();
        break;
      case 'fw-and-retry': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.cm4.firmwareFrom ?? a.info?.backups ?? null }).catch(() => null);
        if (!p) return;
        a.cm4.firmwareFrom = p;
        await this.rememberFirmware();
        await this.writeAgain();
        return;
      }
      case 'verify-now':
        await this.verifyNow();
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
      case 'choose-backup-folder':
      case 'choose-fp-folder': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.info?.app_home ?? null }).catch(() => null);
        if (p) await this.chooseFolder(p);
        return;
      }
      case 'to-prepare':
        this.go('prepare');
        return;
      case 'to-confirm':
        this.go('confirm');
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
      case 'restore-instead':
        a.action = 'restore';
        a.run = undefined;
        a.folder = this.backupFolderOf();
        a.screen = 'confirm';
        a.acks = {};
        break;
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
      case 'override-open':
        a.override = { open: true, ticks: [], code: '' };
        break;
      case 'override-close':
        a.override.open = false;
        break;
      case 'override-tick':
        a.override.ticks[Number(el.dataset.i)] = !a.override.ticks[Number(el.dataset.i)];
        break;
      case 'override-go':
        await this.overrideGo();
        return;
      case 'earlier-backup': {
        const p = await B.invoke<string | null>('pick_folder', { start: a.info?.backups ?? null }).catch(() => null);
        if (p) await this.installWithBackupFolder(p);
        return;
      }
      case 'look-again':
        this.startLookup();
        break;
      case 'open-skyctl':
        await B.invoke('open_url', { url: `http://${a.settings.hostname}.local:8080` }).catch(() => {});
        return;
      case 'reveal':
        await B.invoke('reveal', { path: el.dataset.path ?? '' }).catch(() => {});
        return;
      case 'save-report':
        await this.saveReport();
        return;
      case 'finish':
        this.reset();
        break;
      case 'another': {
        const not = [a.settings.hostname];
        this.cleanupSettingsFile();
        a.run = undefined;
        a.done = { lookup: 'idle' };
        a.acks = {};
        a.typed = '';
        a.hist = ['box', 'action', 'system'];
        a.screen = 'settings';
        a.tab = 'General';
        a.settings.hostname = suggestName(a.box ?? '', Math.random, not);
        a.settings.hostnameSuggested = true;
        a.settings.password = '';
        a.settings.hotspotPassword = '';
        a.tabsSeen = [];
        a.showProblems = false;
        break;
      }
      case 'rescue-then-install':
        this.reset();
        break;
      default:
        break;
    }
    this.render();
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
      case 'hotspotName':
        s.hotspotName = value;
        break;
      case 'hotspotPassword':
        s.hotspotPassword = value;
        break;
      case 'country':
        s.country = value;
        break;
      case 'channel':
        s.channel = value ? Number(value) : null;
        break;
      case 'typed':
        a.typed = value;
        break;
      case 'ovcode':
        a.override.code = value;
        break;
      default:
        break;
    }
  }

  // ------------------------------------------------------------ next

  async next(): Promise<void> {
    const a = this.app;
    const flow = flowOf(a.box, a.action);
    switch (a.screen) {
      case 'box':
        if (!a.box) return;
        this.go('action');
        return;
      case 'action':
        if (!a.action) return;
        a.acks = {};
        if (a.action === 'install' || a.action === 'verify') this.go('system');
        else if (a.action === 'backup') this.go('prepare');
        else if (a.action === 'restore') this.go('choose-backup');
        else if (a.action === 'fingerprint') this.go('dlmode');
        else if (a.action === 'rescue') this.go('rescue-fp');
        return;
      case 'system':
        if (a.chosen?.state !== 'ready') return;
        if (a.settings.hotspotName === '') a.settings.hotspotName = 'Nightbase-Field';
        a.tab = 'General';
        this.go('settings');
        return;
      case 'settings': {
        const i = TABS.indexOf(a.tab);
        if (!a.tabsSeen.includes(a.tab)) a.tabsSeen.push(a.tab);
        if (i < TABS.length - 1) {
          a.tab = TABS[i + 1];
          this.render();
          return;
        }
        const problems = validateSettings(a.settings, systemKind(a.chosen), true);
        if (problems.length) {
          a.showProblems = true;
          a.tab = problems[0].tab;
          this.render();
          return;
        }
        if (a.settings.remember) await B.invoke('save_remembered', { value: rememberable(a.settings, a.cm4.firmwareFrom, a.cm4.backupTo, a.cm4.bootFiles) }).catch(() => {});
        a.acks = {};
        a.typed = '';
        if (a.action === 'verify') {
          this.go(flow === 'cm4' ? 'prepare' : 'disks');
          return;
        }
        if (flow === 'cm4') this.go('confirm');
        else if (flow === 'rk') this.go('dlmode');
        else this.go('disks');
        return;
      }
      case 'disks':
        if (!a.disk) return;
        a.acks = {};
        this.go('confirm');
        return;
      case 'choose-backup':
        if (!a.folderOk?.ok) return;
        this.go('prepare');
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
    const r = await B.runToEnd(C.releasesArgs(a.box));
    const list = ((r.result?.releases as Release[] | undefined) ?? []).filter((x) => x && typeof x.id === 'string');
    const errors = ((r.result?.errors as { system: string; code: string; message: string }[] | undefined) ?? []).slice();
    if (r.error) errors.push({ system: 'nightbase', code: String(r.error.code), message: String(r.error.message) });
    a.releases = { state: 'ready', list, errors };
  }

  async pickRelease(id: string): Promise<void> {
    const a = this.app;
    const r = a.releases.list.find((x) => x.id === id);
    if (!r || !a.box) return;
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
      reasons: ((d.reasons as { message?: string }[] | undefined) ?? []).map((x) => String(x.message ?? x)), volumes: ((d.mounts as string[] | undefined) ?? []).map((m) => m.split('/').pop() ?? m),
    }));
    a.disks = { state: 'ready', list, error: r.error ? String(r.error.message) : undefined };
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
    if (a.action === 'backup') return { argv: C.backupOnly(box, env, a.cm4.backupTo) };
    if (a.action === 'restore') return { argv: C.restoreArgs(box, a.folder ?? '', env) };
    if (a.action === 'fingerprint') return { argv: C.fingerprintArgs(box, env) };
    if (a.action === 'rescue') return { argv: C.rescueArgs(box, a.folder ?? '', env) };
    const s = await this.settingsPath();
    if ('error' in s) return s;
    if (a.action === 'verify') return { argv: C.verifyDiskArgs(box, bundle, box === 'asiair-plus-cm4' ? undefined : a.disk, s.path, env) };
    if (flowOf(box, a.action) === 'cm4') return { argv: C.installCm4(box, bundle, s.path, env, this.cm4Opts()) };
    if (flowOf(box, a.action) === 'rk') return { argv: a.screen === 'dlmode' ? C.planRk(box, bundle, s.path, env) : C.flashRk(box, bundle, s.path, env) };
    return { argv: C.flashPi(box, bundle, a.disk ?? '', s.path, env) };
  }

  cm4Opts(): C.Cm4Opts {
    const c = this.app.cm4;
    return { backup: { mode: c.backupMode, folder: c.existingBackup }, firmwareFrom: c.firmwareFrom, backupTo: c.backupTo };
  }

  async rememberFirmware(): Promise<void> {
    const a = this.app;
    if (a.settings.remember) await B.invoke('save_remembered', { value: rememberable(a.settings, a.cm4.firmwareFrom, a.cm4.backupTo, a.cm4.bootFiles) }).catch(() => {});
  }

  /** A run that makes a new backup needs a folder the person chose, and room in it. */
  needsBackupRoom(): boolean {
    const a = this.app;
    return !this.env.simArgs && flowOf(a.box, a.action) === 'cm4' && (a.action === 'backup' || (a.action === 'install' && a.cm4.backupMode === 'new'));
  }

  /** Free bytes of the volume holding `path`, or null when it cannot be told. */
  async roomIn(path: string): Promise<number | null> {
    return B.invoke<number | null>('free_space', { path }).catch(() => null);
  }

  /** The files a run reads that are on an external drive: the elevated copy may not be allowed to read them. */
  externalInputs(): string[] {
    const a = this.app;
    if (this.env.simArgs) return [];
    const all = [a.chosen?.path, this.needsBackupRoom() ? a.cm4.backupTo : undefined, a.cm4.backupMode === 'existing' && a.action === 'install' ? a.cm4.existingBackup : undefined, a.cm4.firmwareFrom, a.action === 'restore' ? a.folder : undefined];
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

  async startRun(argvIn?: string[]): Promise<void> {
    const a = this.app;
    let argv = argvIn;
    if (!argv && flowOf(a.box, a.action) !== 'rk' && !(a.access?.state === 'ok' && a.access.paths.join('\n') === this.externalInputs().join('\n')) && this.externalInputs().length > 0 && B.inShell()) {
      await this.checkAccess();
      return;
    }
    if (!argv && this.needsBackupRoom() && B.inShell()) {
      const to = a.cm4.backupTo;
      const need = needBackupBytes(a.box ?? '');
      const free = to ? await this.roomIn(to) : null;
      const why = !to ? 'Choose the folder the backup goes into first: it is never put in Documents on its own.' : free !== null && free < need ? `${to} has ${gb(free)} free; a backup of this box needs ${gb(need)} (its ${gb(need / 1.05)} disk and 5% more). Choose a drive with room.` : '';
      if (why) {
        a.run = newRun([], Date.now());
        a.run.error = { event: 'error', code: 'no_room', message: why };
        a.screen = 'run';
        this.render();
        return;
      }
    }
    // The CM4's USB boot step needs Raspberry Pi's boot files: fetch and check them here, never in a terminal.
    if (!argv && flowOf(a.box, a.action) === 'cm4' && !this.env.simArgs && B.inShell() && a.bootOkFor !== (a.cm4.bootFiles ?? '')) {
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
    const isPlan = argv.includes('plan') && a.box === 'asiair-plus-rk3568';
    const isRescue = argv.includes('rescue');
    const target: ScreenId = isPlan ? 'dlmode' : isRescue ? 'ack-rescue' : 'run';
    if (target === 'run' && a.screen !== 'run') a.hist.push(a.screen);
    const run = newRun(argv, Date.now());
    const id = B.newId();
    a.run = run;
    a.runId = id;
    a.screen = target;
    this.render();
    const finished = (code: number | null, stderr: string): void => {
      run.exit = { code, stderr };
      if (!run.result && !run.error) run.error = crashedError(code, stderr);
      this.settleRun(isPlan);
    };
    try {
      await B.startCli(id, argv, { onEvent: (e) => this.onEvent(run, e, isPlan), onExit: finished });
    } catch (e) {
      run.error = { event: 'error', code: 'spawn', message: String(e) };
      this.render();
    }
  }

  onEvent(run: App['run'] & object, e: Ev, isPlan: boolean): void {
    if (this.app.run !== run) return;
    reduceEvent(run, e, Date.now());
    if (typeof e.folder === 'string' && (e.code === 'backup_done' || e.code === 'backup_checked' || e.code === 'backup_started')) this.app.lastBackup = e.folder;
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
    } else if (run?.result && run.result.command !== 'verify_disk' && a.action !== 'verify' && a.action !== 'backup' && a.action !== 'restore' && a.action !== 'fingerprint' && a.action !== 'rescue') this.startLookup();
    this.cleanupSettingsFile();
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

  backupFolderOf(): string | undefined {
    const r = this.app.run;
    if (!r) return this.app.lastBackup;
    for (const e of [...r.log].reverse()) {
      if (typeof e.folder === 'string') return e.folder;
      if (typeof e.backup === 'string') return e.backup;
    }
    return this.app.lastBackup;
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
    await this.startRun(prev.argv);
  }

  async writeAgain(): Promise<void> {
    const a = this.app;
    a.tries += 1;
    const folder = this.backupFolderOf();
    if (flowOf(a.box, a.action) === 'cm4' && folder) {
      const s = await this.settingsPath();
      if ('error' in s) return;
      await this.startRun(C.installWithBackup(a.box ?? '', a.chosen?.path ?? '', folder, s.path, this.env, a.cm4.firmwareFrom));
      return;
    }
    await this.retry();
  }

  async installWithBackupFolder(folder: string): Promise<void> {
    const a = this.app;
    const s = await this.settingsPath();
    if ('error' in s) return;
    a.run = undefined;
    await this.startRun(C.installWithBackup(a.box ?? '', a.chosen?.path ?? '', folder, s.path, this.env, a.cm4.firmwareFrom));
  }

  async overrideGo(): Promise<void> {
    const a = this.app;
    const g = a.run?.gate;
    const folder = this.backupFolderOf();
    if (!g || !folder) return;
    const s = await this.settingsPath();
    if ('error' in s) return;
    const code = a.override.code.trim().toLowerCase();
    a.override.open = false;
    a.run = undefined;
    await this.startRun(C.installOverride(a.box ?? '', a.chosen?.path ?? '', folder, s.path, code, this.env, a.cm4.firmwareFrom));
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
    const text = r.log.map((e) => JSON.stringify(e)).join('\n') + '\n';
    const p = await B.invoke<string>('save_report', { text }).catch(() => '');
    if (p) await B.invoke('reveal', { path: p }).catch(() => {});
  }
}
