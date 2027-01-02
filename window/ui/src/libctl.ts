// What the library screens do: choose and open the library, listen for a box and identify it, the
// Go cases, "back to the factory system", the library view, the import, and the SD-card hub. It
// turns clicks into command lines (commands.ts) and folds what the command line says into the
// state. It never touches a disk and never decides from a message: only from a code.

import * as C from './commands.ts';
import * as B from './bridge.ts';
import type { Controller } from './app.ts';
import type { Ev } from './model.ts';
import { newRun, reduceEvent, suggestName, validHostname } from './model.ts';
import type { FolderFacts, Identity } from './library.ts';
import { fsVerdict, historyRows, last4Of, parseIdentify, parseList, volumeName } from './library.ts';
import type { ScreenId } from './state.ts';

const BOXES = ['asiair-plus-cm4', 'asiair-plus-rk3568'] as const;
/** What a listening run says when nothing is there yet: look again, do not show an error. */
const QUIET = ['no_box', 'no_disk', 'timeout', 'cancelled'];

/** What a run that failed without an error event says: the program's own last words, short. */
export function exitMessage(code: number | null, stderr: string): string {
  const line = stderr.split('\n').map((l) => l.trim()).filter(Boolean).find((l) => /^error\b/i.test(l)) ?? stderr.split('\n').map((l) => l.trim()).filter(Boolean).pop();
  return line ? `The command line stopped (exit ${code}): ${line.slice(0, 300)}` : `The command line stopped (exit ${code}) without saying why.`;
}

interface Facts {
  path: string;
  exists: boolean;
  is_library: boolean;
  free: number | null;
  fs: string | null;
}

export class LibCtl {
  private ids: string[] = [];
  private gen = 0;

  private readonly c: Controller;

  constructor(c: Controller) {
    this.c = c;
  }

  private get a() {
    return this.c.app;
  }

  // ------------------------------------------------------------ the library

  /** At the start: where the library is, and whether it is there. */
  async open(): Promise<void> {
    const a = this.a;
    const p = a.info?.library;
    if (a.sd) return; // the person took the SD-card path before the check ended
    if (!p) {
      a.screen = 'libsetup';
      return;
    }
    a.library = { path: p.library, id: p.library_id, volume: volumeName(p.library), free: null, state: 'checking' };
    await this.recheck();
  }

  /** `library where` at the saved place: the same library (by its id), another one, or none. */
  async recheck(): Promise<void> {
    const a = this.a;
    const l = a.library;
    if (!l) return;
    l.state = 'checking';
    this.c.render();
    const r = await B.runToEnd(C.libraryWhereArgs(l.path)).catch(() => undefined);
    if (!r) return;
    if (r.result && r.result.library_id === l.id) {
      l.state = 'ok';
      const where = typeof r.result.path === 'string' ? r.result.path : '';
      if (where && where !== l.path) {
        const moved = await B.invoke<Facts>('folder_facts', { path: where }).catch(() => undefined);
        if (moved?.exists && moved.is_library && !(await rememberLibrary(where, l.id))) {
          l.path = where;
          l.volume = volumeName(where);
        }
      }
      l.fs = r.result.filesystem as { kind: string; hard_links: boolean } | undefined;
      const f = await B.invoke<Facts>('folder_facts', { path: l.path }).catch(() => undefined);
      l.free = f?.free ?? null;
      await this.loadList();
      if (a.screen === 'libmissing' || a.screen === 'libsetup' || a.hist.length === 0) {
        a.screen = 'connect';
        a.hist = [];
        this.render();
        void this.startListen();
        return;
      }
    } else if (r.result) {
      l.state = 'other';
      a.screen = 'libmissing';
    } else {
      l.state = 'missing';
      a.screen = 'libmissing';
      this.stopListen();
    }
    this.render();
  }

  render(): void {
    this.c.render();
  }

  async loadList(): Promise<void> {
    const a = this.a;
    const l = a.library;
    if (!l || l.state !== 'ok') return;
    const r = await B.runToEnd(C.libraryListArgs(l.path)).catch(() => undefined);
    if (r?.result) {
      l.list = parseList(r.result);
      if (!l.selected || !l.list.boards.some((b) => b.board_key === l.selected)) l.selected = a.ident?.boardKey && l.list.boards.some((b) => b.board_key === a.ident?.boardKey) ? a.ident.boardKey : l.list.boards[0]?.board_key;
    }
    if (l.selected) await this.loadHistory(l.selected);
  }

  async loadHistory(key: string): Promise<void> {
    const l = this.a.library;
    if (!l) return;
    const r = await B.runToEnd(C.libraryShowArgs(l.path, key)).catch(() => undefined);
    const h = Array.isArray(r?.result?.history) ? (r?.result?.history as Ev[]) : [];
    l.history = historyRows(h, this.a.settings.timezone || undefined);
  }

  // ------------------------------------------------------------ L01: choose the folder

  async choose(): Promise<void> {
    const a = this.a;
    const p = await B.invoke<string | null>('pick_folder', { start: a.libSetup.path ?? null }).catch(() => null);
    if (!p) return;
    await this.setFolder(p);
  }

  /** "Change..." on the library screen: choose a folder, then the same checks as the first time. */
  async change(): Promise<void> {
    const a = this.a;
    const p = await B.invoke<string | null>('pick_folder', { start: a.library?.path ?? null }).catch(() => null);
    if (!p) return;
    a.libSetup = { adopt: false, busy: false };
    a.hist.push('library');
    a.screen = 'libsetup';
    await this.setFolder(p);
  }

  /** "Keep the current folder" on that screen. */
  keep(): void {
    this.a.libSetup = { adopt: false, busy: false };
    this.c.back();
  }

  async setFolder(path: string): Promise<void> {
    const a = this.a;
    a.libSetup.path = path;
    a.libSetup.error = undefined;
    a.libSetup.facts = undefined;
    this.render();
    const f = await B.invoke<Facts>('folder_facts', { path }).catch(() => undefined);
    if (a.libSetup.path !== path) return;
    const facts: FolderFacts | undefined = f ? { path: f.path, exists: f.exists, isLibrary: f.is_library, free: f.free, fs: f.fs } : { path, exists: false, isLibrary: false, free: null, fs: null };
    a.libSetup.facts = facts;
    a.libSetup.existing = facts.isLibrary;
    this.render();
  }

  /** "Use this folder": `library init` tests the file system for real and refuses FAT32 (`library_unfit`). */
  async use(): Promise<void> {
    const a = this.a;
    const s = a.libSetup;
    if (!s.path || s.busy) return;
    const verdict = fsVerdict(s.facts?.fs ?? null);
    if (!verdict.ok) return;
    s.busy = true;
    s.error = undefined;
    this.render();
    const r = await B.runToEnd(C.libraryInitArgs(s.path)).catch((e) => ({ result: undefined, error: { event: 'error', code: 'spawn', message: String(e) } as Ev, events: [], code: null, stderr: '' }) as B.Outcome);
    if (!r.result) {
      s.busy = false;
      s.error = String(r.error?.message ?? 'The folder could not be made into a library.');
      this.render();
      return;
    }
    const id = String(r.result.library_id ?? '');
    const saved = await rememberLibrary(s.path, id);
    if (saved) {
      s.busy = false;
      s.error = `The library was made, but its folder could not be remembered: ${saved}. Press "Use this folder" again.`;
      this.render();
      return;
    }
    const fs = r.result.filesystem as { kind: string; hard_links: boolean } | undefined;
    a.library = { path: s.path, id, volume: volumeName(s.path), free: s.facts?.free ?? null, state: 'ok', fs };
    if (s.adopt && a.old && (a.old.backups > 0 || a.old.fingerprints > 0 || a.old.releases > 0)) {
      a.library.busy = 'adopt';
      const ad = await B.runToEnd(C.libraryAdoptArgs(s.path, a.old.path)).catch(() => undefined);
      a.library.busy = undefined;
      if (ad && !ad.result) s.error = String(ad.error?.message ?? 'The earlier backups could not be brought in.');
    }
    s.busy = false;
    await this.loadList();
    a.hist = [];
    a.screen = 'connect';
    this.render();
    void this.startListen();
  }

  /** "I only write SD cards": no library, the SD-card path only. */
  skip(): void {
    const a = this.a;
    a.sd = true;
    a.box = 'raspberry-pi';
    a.action = 'install';
    a.settings.hostname = suggestName('raspberry-pi', Math.random);
    a.settings.hostnameSuggested = true;
    a.hist = [];
    a.screen = 'sdcard';
    this.render();
    void this.c.enter('sdcard');
  }

  // ------------------------------------------------------------ L02: listen, then identify

  stopListen(): void {
    this.gen += 1;
    const ids = this.ids;
    this.ids = [];
    for (const id of ids) void B.killCli(id).catch(() => {});
    if (this.a.listen.state === 'listening') this.a.listen = { state: 'idle' };
  }

  async startListen(): Promise<void> {
    const a = this.a;
    if (a.library?.state !== 'ok' || a.sd) return;
    this.stopListen();
    const g = this.gen;
    a.listen = { state: 'listening', cmd: C.showCommand(C.identifyArgs('asiair-plus-cm4', this.c.env), a.info?.app_home) };
    a.ident = undefined;
    this.render();
    // The case-open kind needs Raspberry Pi's boot files: fetched and checked here, by themselves.
    if (B.inShell() && !this.c.env.simArgs) {
      const r = await B.runToEnd(C.bootFilesArgs(this.c.env)).catch(() => undefined);
      if (g !== this.gen) return;
      if (!r?.result) {
        a.listen = { state: 'idle', error: { ...(r?.error ?? ({ event: 'error', message: 'The boot files could not be fetched.' } as Ev)), code: 'boot_files_missing' } };
        this.render();
        return;
      }
    }
    if (g !== this.gen) return;
    const live = new Set<string>();
    // A box the command line does not list (the RK3568, until a unit has been tested) is not listened for.
    for (const box of BOXES.filter((b) => a.boxes.some((x) => x.id === b))) {
      const id = B.newId();
      this.ids.push(id);
      live.add(id);
      const argv = C.identifyArgs(box, this.c.env);
      const run = newRun(argv, Date.now());
      // The run said something final (a result, or an error event): its own words decide. Otherwise a
      // failing exit is an error of its own, never "listening" again for ever.
      let answered = false;
      const finish = (code: number | null, stderr: string): void => {
        live.delete(id);
        if (g !== this.gen) return;
        if (!answered && code !== null && code !== 0 && this.ids.includes(id)) {
          this.killOthers(id);
          this.gen += 1;
          a.listen = { state: 'idle', error: { event: 'error', code: 'cli_failed', message: exitMessage(code, stderr) } };
          this.render();
          return;
        }
        if (live.size === 0 && a.listen.state === 'listening') {
          // Nothing answered in time: look again, quietly.
          window.setTimeout(() => {
            if (g === this.gen && a.screen === 'connect' && !a.listen.error) void this.startListen();
          }, 1500);
        }
      };
      B.startCli(id, argv, {
        onEvent: (e) => {
          if (g !== this.gen) return;
          reduceEvent(run, e, Date.now());
          if (e.event === 'result' || e.event === 'error') answered = true;
          if (e.event === 'info' && e.code === 'rpiboot_rom_seen') {
            a.listen.seen = box;
            this.killOthers(id);
            this.render();
          } else if (e.event === 'result' && e.command === 'identify') {
            this.killOthers(id);
            this.found(box, e);
          } else if (e.event === 'error' && !QUIET.includes(String(e.code))) {
            this.killOthers(id);
            this.gen += 1;
            a.listen = { state: 'idle', error: e };
            this.render();
          }
        },
        onExit: finish,
      }).catch((e) => {
        live.delete(id);
        if (g === this.gen) {
          a.listen = { state: 'idle', error: { event: 'error', code: 'spawn', message: String(e) } };
          this.render();
        }
      });
    }
  }

  private killOthers(keep: string): void {
    for (const id of this.ids) if (id !== keep) void B.killCli(id).catch(() => {});
    this.ids = this.ids.filter((x) => x === keep);
  }

  /** `identify` answered: the board, what the library knows of it, a token for the run. */
  found(box: string, ev: Ev): void {
    const a = this.a;
    const ident = parseIdentify(ev);
    this.gen += 1;
    this.ids = [];
    if (ident.unidentified || !ident.boardKey) {
      a.listen = { state: 'idle', error: { event: 'error', code: 'unidentified', message: 'This box could not be told apart from others: its id was not readable. Nothing was written.' } };
      this.render();
      return;
    }
    a.ident = { ...ident, box: ident.box || box };
    a.box = a.ident.box;
    // "Put back" from the library view names a board: any other box is refused, with no way round it.
    if (a.wantBoard && a.wantBoard !== ident.boardKey) {
      a.listen = { state: 'idle', error: { event: 'error', code: 'wrong_board', message: `This backup belongs to board ${last4Of(a.wantBoard)}, not to the one connected (${ident.last4}).` } };
      a.ident = undefined;
      this.render();
      return;
    }
    a.listen = { state: 'found', cmd: a.listen.cmd };
    a.nick = '';
    a.noWay = false;
    a.intent = 'install';
    a.action = 'install';
    a.chosen = undefined;
    a.releases = { state: 'idle', list: [], errors: [] };
    // A board written before gets the name it had (still editable); a random suggestion is for a new board.
    const before = a.boardHostnames[ident.boardKey];
    a.settings.hostname = before && validHostname(before) ? before : suggestName(a.box, Math.random);
    a.settings.hostnameSuggested = !(before && validHostname(before));
    a.acks = {};
    a.moreOpen = false;
    a.linkOpen = false;
    a.link = { code: '' };
    a.hist = ['connect'];
    a.screen = 'identified';
    if (a.wantBoard) {
      a.wantBoard = undefined;
      a.intent = 'factory';
      a.action = 'factory';
      a.screen = 'factory';
    }
    this.render();
  }

  // ------------------------------------------------------------ L03: identified

  async identifiedNext(): Promise<void> {
    const a = this.a;
    if (!a.ident) return;
    await this.saveNick();
    a.acks = {};
    if (a.intent === 'factory') {
      a.action = 'factory';
      this.c.go('factory');
      return;
    }
    a.action = 'install';
    this.c.go('system');
  }

  /** The optional name of a new board: kept in the window's own config, by the board's key. */
  async saveNick(): Promise<void> {
    const a = this.a;
    const i = a.ident;
    if (!i || i.known || !a.nick.trim()) return;
    const names = await B.invoke<Record<string, string>>('save_board_name', { key: i.boardKey, name: a.nick.trim() }).catch(() => undefined);
    if (names) a.boardNames = names;
  }

  /** A person with an earlier backup of this box: choose it and its code. */
  async linkPick(): Promise<void> {
    const a = this.a;
    const p = await B.invoke<string | null>('pick_folder', { start: a.library?.path ?? null }).catch(() => null);
    if (!p) return;
    a.link = { backup: p, code: '' };
    this.render();
  }

  async linkGo(): Promise<void> {
    const a = this.a;
    const l = a.library;
    const i = a.ident;
    if (!l || !i || !a.link.backup) return;
    const imp = await B.runToEnd(C.libraryImportArgs(l.path, i.box, a.link.backup, i.boardKey)).catch(() => undefined);
    if (!imp?.result) {
      a.link.error = String(imp?.error?.message ?? 'The backup could not be linked.');
      this.render();
      return;
    }
    a.linkOpen = false;
    await this.refreshIdent();
  }

  /** The library changed under the identified board (an import, a bind): ask it again. */
  async refreshIdent(): Promise<void> {
    await this.loadList();
    const a = this.a;
    const i = a.ident;
    const lb = a.library?.list?.boards.find((b) => b.board_key === i?.boardKey);
    if (i && lb) {
      const st = lb.backups.filter((x) => x.kind === 'stock' && x.checks === 'pass').sort((x, y) => y.made_utc.localeCompare(x.made_utc))[0];
      if (st) a.ident = { ...i, known: true, stockBackup: { id: st.id, made_utc: st.made_utc, last_checked_utc: st.last_checked_utc, origin: st.origin } };
    }
    this.render();
  }

  // ------------------------------------------------------------ Go

  /** The system is chosen: name and password. */
  toName(): void {
    this.c.go('namepw');
  }

  /** "Next" on Name and password: checked, remembered, and on to Go (or back to the SD hub). */
  async nameNext(): Promise<void> {
    const a = this.a;
    const s = a.settings;
    const p = await this.c.validate();
    if (p) return;
    a.acks = {};
    a.typed = '';
    if (a.sd) {
      a.screen = 'sdcard';
      a.hist = [];
      this.render();
      return;
    }
    void s;
    this.c.go('go');
  }

  /** The red button of Go. */
  async go(): Promise<void> {
    const a = this.a;
    const i = a.ident;
    if (!i) return;
    if (i.box === 'asiair-plus-rk3568') {
      // The RK3568: a dry run first (the box is already in download mode), then the flash.
      a.action = 'install';
      await this.c.startRun(await this.argvOr(() => this.c.rkPlan()));
      return;
    }
    await this.c.startRun();
  }

  private async argvOr(f: () => Promise<{ argv: string[] } | { error: string }>): Promise<string[] | undefined> {
    const r = await f();
    return 'argv' in r ? r.argv : undefined;
  }

  /** "Put the factory system back". */
  async goFactory(): Promise<void> {
    await this.c.startRun();
  }

  /** The command line said the library has no way back to the factory system and the person's tick is needed. */
  learnNoWay(): void {
    const a = this.a;
    a.noWay = true;
    a.acks = {};
    a.run = undefined;
    a.hist = a.hist.filter((s) => s !== 'run');
    a.screen = 'go';
    this.render();
  }

  // ------------------------------------------------------------ L07a: the offer

  async skipBackup(): Promise<void> {
    const a = this.a;
    if (!a.runId || !a.run?.offer) return;
    try {
      await B.sendStdin(a.runId, 'skip-backup\n');
    } catch {
      /* already ended */
    }
    if (a.run?.offer) a.run.offerEnd = 'declined';
  }

  // ------------------------------------------------------------ L10: the library view

  async openLibrary(): Promise<void> {
    const a = this.a;
    if (!a.library) {
      a.screen = 'libsetup';
      this.render();
      return;
    }
    if (a.library.state !== 'ok') {
      await this.recheck();
      return;
    }
    this.stopListen();
    a.hist.push(a.screen === 'library' ? 'connect' : a.screen);
    a.action = undefined;
    a.screen = 'library';
    this.render();
    await this.loadList();
    this.render();
  }

  async select(key: string): Promise<void> {
    const l = this.a.library;
    if (!l) return;
    l.selected = key;
    l.history = [];
    this.render();
    await this.loadHistory(key);
    this.render();
  }

  async check(): Promise<void> {
    const l = this.a.library;
    if (!l || l.busy) return;
    l.busy = 'check';
    this.render();
    const r = await B.runToEnd(C.libraryCheckArgs(l.path)).catch(() => undefined);
    l.busy = undefined;
    l.checked = r?.result ? { ok: r.result.all_ok === true, at: Date.now(), message: r.result.all_ok === true ? undefined : 'A backup does not match its checksums' } : { ok: false, at: Date.now(), message: String(r?.error?.message ?? 'The check did not finish') };
    await this.loadList();
    this.render();
  }

  /** "Put back" of a copy in the library: the factory system goes through its own screen, any other copy by its folder. */
  async putBack(id: string, kind: string): Promise<void> {
    const a = this.a;
    const l = a.library;
    const b = l?.list?.boards.find((x) => x.board_key === l.selected);
    if (!l || !b) return;
    a.wantBoard = b.board_key;
    a.putFolder = kind === 'stock' ? undefined : C.libBackupFolder(l.path, b.board_key, id);
    a.action = 'factory';
    a.ident = undefined;
    a.hist = ['library'];
    a.screen = 'connect';
    a.intent = 'factory';
    this.render();
    void this.startListen();
  }

  // ------------------------------------------------------------ L12: import

  startImport(box?: string): void {
    const a = this.a;
    a.import = { box: box ?? a.ident?.box, boardKey: a.ident?.boardKey, boardLabel: undefined };
    a.run = undefined;
    a.action = 'import';
    a.hist.push(a.screen);
    a.screen = 'import';
    this.render();
  }

  async importPick(kind: 'file' | 'folder'): Promise<void> {
    const a = this.a;
    const p = await B.invoke<string | null>(kind === 'file' ? 'pick_file' : 'pick_folder', kind === 'file' ? {} : { start: null }).catch(() => null);
    if (!p) return;
    a.import.source = p;
    a.run = undefined;
    this.render();
  }

  async importGo(): Promise<void> {
    const a = this.a;
    const l = a.library;
    const im = a.import;
    const box = im.box ?? a.box;
    if (!l || !im.source || !box) return;
    await this.c.startRun(C.libraryImportArgs(l.path, box, im.source, im.boardKey));
  }

  // ------------------------------------------------------------ L11: the SD-card path

  /** From the Connect screen: "It's a Raspberry Pi". */
  toSd(): void {
    this.stopListen();
    const a = this.a;
    a.sd = true;
    a.box = 'raspberry-pi';
    a.action = 'install';
    a.ident = undefined;
    a.chosen = undefined;
    a.settings.hostname = suggestName('raspberry-pi', Math.random);
    a.settings.hostnameSuggested = true;
    a.hist = a.hist.length ? a.hist : [];
    a.screen = 'sdcard';
    this.render();
    void this.c.enter('sdcard');
  }

  /** "Start over" on the SD hub, and the way back to the library path. */
  sdReset(): void {
    const a = this.a;
    a.sd = false;
    a.sdBackup = {};
    a.chosen = undefined;
    a.disk = undefined;
    a.acks = {};
    a.hist = [];
    a.box = undefined;
    if (a.library && a.library.state === 'ok') {
      a.screen = 'connect';
      this.render();
      void this.startListen();
    } else {
      a.screen = a.library ? 'libmissing' : 'libsetup';
      this.render();
    }
  }

  /** Where a screen goes "back" to is its history; some entries are ours. */
  leave(prev: ScreenId): void {
    if (prev === 'connect') void this.startListen();
  }
}

export type { Identity };

/**
 * Keeps where the library is (the Rust command `set_library` takes `value: { library, library_id }`).
 * Returns the reason when it could not be kept; the failure is also written to the debug log.
 */
export async function rememberLibrary(path: string, id: string, invoke: (cmd: string, args: Record<string, unknown>) => Promise<unknown> = B.invoke): Promise<string | undefined> {
  try {
    await invoke('set_library', { value: { library: path, library_id: id } });
    return undefined;
  } catch (e) {
    const why = String((e as { message?: string })?.message ?? e);
    void Promise.resolve(invoke('ui_ready', { note: `set_library failed: ${why}` })).catch(() => {});
    return why;
  }
}
