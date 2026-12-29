// The library side of the page, as pure functions: what `identify` and `library list|show` say,
// how a board is named on screen (its name, and the LAST FOUR of its id: never the whole id),
// what the Go screen says it will do, and how a history line reads. Nothing here touches the page,
// the disk or the command line. Design: docs/design/library.md.

import type { Ev } from './model.ts';

// ------------------------------------------------------------------ what the library says

export interface StockBackup {
  id: string;
  made_utc: string;
  last_checked_utc?: string | null;
  origin?: string;
}
export interface OnDisk {
  class: string;
  system?: string | null;
  since_utc?: string;
}
export interface Identity {
  box: string;
  /** The whole key. Passed back to the command line as `--board`, NEVER drawn (design 3.2 rule 6). */
  boardKey: string;
  last4: string;
  strength: string;
  known: boolean;
  unidentified: boolean;
  nickname: string | null;
  stockBackup: StockBackup | null;
  onDisk: OnDisk | null;
  lastSeen?: string;
  /** The 30-minute token for `flash --identified` (CM4). */
  token?: string;
  plan: { backup: string; firmware: string; wayBack: boolean };
  disk?: { id: string; model: string; size_bytes: number };
}

const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null);

/** `result identify` -> Identity. */
export function parseIdentify(ev: Ev): Identity {
  const sb = obj(ev.stock_backup);
  const od = obj(ev.on_disk_now);
  const plan = obj(ev.plan);
  const disk = obj(ev.disk);
  const key = str(ev.board_key);
  return {
    box: str(ev.box),
    boardKey: key,
    last4: str(ev.last4) || last4Of(key),
    strength: str(ev.strength),
    known: ev.known === true,
    unidentified: ev.unidentified === true,
    nickname: typeof ev.nickname === 'string' && ev.nickname ? ev.nickname : null,
    stockBackup: sb ? { id: str(sb.id), made_utc: str(sb.made_utc), last_checked_utc: typeof sb.last_checked_utc === 'string' ? sb.last_checked_utc : null, origin: str(sb.origin) } : null,
    onDisk: od ? { class: str(od.class), system: typeof od.system === 'string' ? od.system : null, since_utc: str(od.since_utc) } : null,
    lastSeen: typeof ev.last_seen_utc === 'string' ? ev.last_seen_utc : undefined,
    token: typeof ev.token === 'string' ? ev.token : undefined,
    plan: { backup: str(plan?.backup), firmware: str(plan?.firmware), wayBack: plan?.way_back === true },
    disk: disk ? { id: str(disk.id), model: str(disk.model), size_bytes: Number(disk.size_bytes ?? 0) } : undefined,
  };
}

/** The last four characters of a board key's id, as the command line's `last4`. */
export function last4Of(key: string): string {
  const id = key.split(':').pop() ?? key;
  const c = id.replace(/[^A-Za-z0-9]/g, '');
  return c.slice(-4);
}

/** "…91d2": how a screen writes the end of an id. */
export const shownId = (last4: string): string => `\u2026${last4}`;

/** Replaces every board key and long hex id in a text by its last four: for the RUNS bar and reports. */
export function redact(text: string): string {
  return text
    .replace(/\b(?:cm4|rk3568|rpi|board):(?:serial|mac|sn|gpt|disk):[0-9A-Za-z:_-]+/g, (m) => shownId(last4Of(m)))
    .replace(/\b[0-9a-f]{12,}\b/gi, (m) => shownId(m.slice(-4)));
}

/** What `redact` does to every string inside an event, for "Save a report". */
export function redactEvent(ev: Ev): Ev {
  const walk = (v: unknown): unknown => {
    if (typeof v === 'string') return redact(v);
    if (Array.isArray(v)) return v.map(walk);
    if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v as Record<string, unknown>).map(([k, x]) => [k, k === 'sha256' || k.endsWith('_sha256') ? x : walk(x)]));
    return v;
  };
  return walk(ev) as Ev;
}

/** "/Volumes/Astro Backups/SkyCtl Library" -> "Astro Backups / SkyCtl Library". */
export function prettyPath(path: string): string {
  const p = path.replace(/^\/Volumes\//, '').replace(/^\/(?:run\/)?media\/[^/]+\//, '').replace(/^\/mnt\//, '');
  return p.split(/[\\/]/).filter(Boolean).join(' / ');
}

/** "28 Dec 2026, 20:15". */
export function fmtDateTime(utc: string, tz?: string): string {
  const d = fmtDate(utc, tz);
  const w = fmtWhen(utc, tz);
  return d ? `${d}, ${w.slice(-5)}` : '';
}

/** The volume a path is on, as a person calls it: "Astro Backups" for /Volumes/Astro Backups/SkyCtl Library. */
export function volumeName(path: string): string {
  const m = /^\/Volumes\/([^/]+)/.exec(path) ?? /^\/(?:run\/)?media\/[^/]+\/([^/]+)/.exec(path) ?? /^\/mnt\/([^/]+)/.exec(path);
  if (m) return m[1];
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.at(-1) ?? path;
}

/** Display name of a board: what the person called it, else the box and the last four. */
export function boardName(o: { nickname?: string | null; box: string; last4: string }, names: Record<string, string>, key: string, boxName: string): string {
  const own = names[key] || o.nickname;
  return own ? own : `${boxName} \u00b7 ${shownId(o.last4)}`;
}

// ------------------------------------------------------------------ the file system of the library folder

export interface FolderFacts {
  path: string;
  exists: boolean;
  isLibrary: boolean;
  free: number | null;
  fs: string | null;
}

export type FsVerdict = { ok: false; reason: string } | { ok: true; hardLinks: boolean | null; kind: string };

const FAT32 = ['msdos', 'fat32', 'vfat', 'fat'];
const LINKING = ['apfs', 'hfs', 'ext2', 'ext3', 'ext4', 'ntfs', 'btrfs', 'xfs', 'zfs', 'f2fs', 'ufs'];

/** What the library may be on. The command line tests this for real at `library init`: this is the preview. */
export function fsVerdict(fs: string | null): FsVerdict {
  const k = (fs ?? '').toLowerCase();
  if (FAT32.includes(k)) return { ok: false, reason: 'This drive is formatted FAT32, which cannot hold a file of 4 GB or more, and a backup is bigger. Choose a folder on a drive formatted exFAT, APFS, NTFS or ext4.' };
  if (!k) return { ok: true, hardLinks: null, kind: 'unknown' };
  if (k.includes('exfat')) return { ok: true, hardLinks: false, kind: 'exfat' };
  return { ok: true, hardLinks: LINKING.some((x) => k.includes(x)), kind: k };
}

export function fsLabel(kind: string): string {
  const k = kind.toLowerCase();
  return k === 'apfs' ? 'APFS' : k === 'exfat' ? 'exFAT' : k === 'ntfs' ? 'NTFS' : k === 'unknown' ? 'file system not known' : k.startsWith('ext') ? k : k.toUpperCase();
}

/** "1.2 TB free: about 38 boxes" (a backup of the factory system is about 31 GB). */
export function boxesThatFit(free: number | null): number | null {
  return free === null ? null : Math.floor(free / 31.3e9);
}

// ------------------------------------------------------------------ dates

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

function parts(utc: string, tz?: string): { d: number; m: number; y: number; hh: string; mm: string } | null {
  const t = Date.parse(utc);
  if (Number.isNaN(t)) return null;
  const f = new Intl.DateTimeFormat('en-GB', { timeZone: tz, day: 'numeric', month: 'numeric', year: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  const g: Record<string, string> = {};
  for (const p of f.formatToParts(new Date(t))) g[p.type] = p.value;
  return { d: Number(g.day), m: Number(g.month) - 1, y: Number(g.year), hh: g.hour, mm: g.minute };
}
export const fmtDay = (utc: string, tz?: string): string => {
  const p = parts(utc, tz);
  return p ? `${p.d} ${MONTHS[p.m]}` : '';
};
export const fmtDate = (utc: string, tz?: string): string => {
  const p = parts(utc, tz);
  return p ? `${p.d} ${MONTHS[p.m]} ${p.y}` : '';
};
export const fmtWhen = (utc: string, tz?: string): string => {
  const p = parts(utc, tz);
  return p ? `${p.d} ${MONTHS[p.m]} ${p.hh}:${p.mm}` : '';
};
/** "today", "yesterday", "12 Dec": how long ago a check was. */
export function checkedWhen(utc: string | null | undefined, now: number, tz?: string): string {
  if (!utc) return 'not yet';
  const day = (t: number): string => new Intl.DateTimeFormat('en-CA', { timeZone: tz }).format(new Date(t));
  const t = Date.parse(utc);
  if (Number.isNaN(t)) return 'not yet';
  if (day(t) === day(now)) return 'today';
  if (day(t) === day(now - 86_400_000)) return 'yesterday';
  return fmtDay(utc, tz);
}

// ------------------------------------------------------------------ systems, in words

/** "nightbase/v2026.12.1" -> "Nightbase 2026.12.1". */
export function prettySystem(s: string | null | undefined): string {
  if (!s) return '';
  const m = /^([^/]+)\/v?(.+)$/.exec(s);
  const name = m ? m[1] : s;
  const ver = m ? m[2] : '';
  const nice = name === 'skyctl-os' ? 'SkyCtl OS' : name === 'nightbase' ? 'Nightbase' : name;
  return ver ? `${nice} ${ver}` : nice;
}

/** What is on the disk now, in words ("SkyCtl OS 1.0", "the factory system"). */
export function onDiskWords(od: OnDisk | null | undefined): string {
  if (!od) return '';
  switch (od.class) {
    case 'stock': return 'the factory system';
    case 'ours': return od.system ? prettySystem(od.system) : 'one of our systems';
    case 'blank': return 'nothing (a blank disk)';
    default: return 'something we do not know';
  }
}

// ------------------------------------------------------------------ the Go screen

export interface GoItem {
  kind: 'plan' | 'skip' | 'warn';
  n?: number;
  title: string;
  small?: string;
  val?: string;
}

export interface GoInput {
  kind: 'cm4' | 'rk';
  ident: Identity;
  boardLabel: string;
  systemName: string;
  hostname: string;
  hotspotOn: boolean;
  hasPassword: boolean;
  hasKey: boolean;
  /** The command line said `no_way_back_to_factory` (the new board was found not to hold the factory system). */
  noWayLearned: boolean;
  /** The firmware file in this board's own record, when the library list says so. */
  firmware?: { name: string; size: number };
  /** Another board of the same box whose firmware would be used, by its name. */
  otherFirmwareFrom?: string;
  freeText?: string;
  now: number;
  tz?: string;
}

export interface GoView {
  title: string;
  lead: string;
  items: GoItem[];
  red?: { title: string; text: string };
  note?: string;
  ack: { id: string; text: string; small?: string; red?: boolean };
  button: string;
  /** Which step column: the run will make a backup first (`usbnew`) or not (`usb`). */
  flow: 'usb' | 'usbnew';
  /** The case: the one the mockups name. */
  case: 'known_ours' | 'known_stock' | 'new' | 'no_way_back' | 'rk_flash_only' | 'rk_imported';
}

const MIN = { backup: 18, write: 10 };

export function goView(g: GoInput): GoView {
  const i = g.ident;
  const sys = g.systemName;
  const stockKnown = !!i.stockBackup;
  const cls = i.onDisk?.class;
  const login = `${g.hasPassword ? 'your password' : 'no password'}${g.hasKey ? ' and SSH key' : ''}`;
  const settingsLine = `Name ${g.hostname}, ${login}, hotspot ${g.hotspotOn ? 'on' : 'off'}.`;
  const date = i.stockBackup ? fmtDay(i.stockBackup.made_utc, g.tz) : '';
  const checked = i.stockBackup ? checkedWhen(i.stockBackup.last_checked_utc, g.now, g.tz) : '';
  const write: GoItem = { kind: 'plan', title: `Write ${sys} and read it back`, small: settingsLine, val: `about ${MIN.write} min` };

  if (g.kind === 'rk') {
    const base = (extra: GoItem[]): GoItem[] => [{ kind: 'plan', title: "Keep this unit's fingerprint (the first 32 MiB of the box)", small: 'It is not a backup: it can only rebuild the start of this box.' }, { ...write, n: 2 }, ...extra];
    if (stockKnown) {
      return {
        title: `Ready to write ${g.boardLabel}`, lead: 'About 10 minutes. You can leave it: it finishes and checks itself.', flow: 'usb', case: 'rk_imported',
        items: [{ ...write, n: 1 }, { kind: 'skip', title: 'Back up what is on the box: not made by this tool', small: `The factory system backup you imported is in your library (${date}). It is your way back.` }],
        ack: { id: 'erase', text: 'Everything on the box is erased and replaced.', small: 'The box stays in its download mode until the write ends.' },
        button: `Erase the box and write ${sys}`,
      };
    }
    return {
      title: 'Ready to write this box', lead: 'About 10 minutes.', flow: 'usb', case: 'rk_flash_only',
      red: { title: 'There is no way back to the factory system for this box', text: "SkyCtl Imager cannot back this box up, and your library has no backup of it that you imported. Once it is written, only the box's maker may be able to put the factory system back." },
      items: base([]).map((x, k) => ({ ...x, n: k === 0 ? 1 : 2 })),
      ack: { id: 'no_way', text: 'I understand there is no way back to the factory system with this tool.', red: true },
      button: 'Continue',
    };
  }

  // CM4
  const fwItemKnown: GoItem[] = (() => {
    if (g.firmware) return [{ kind: 'plan', n: 2, title: 'USB 3 firmware from your library, into the system', small: `${g.firmware.name}, ${g.firmware.size.toLocaleString('en-US')} bytes.` }];
    if (i.plan.firmware === 'library' || i.plan.firmware === 'from_the_library_backup') return [{ kind: 'plan', n: 2, title: 'USB 3 firmware from your library, into the system' }];
    return [];
  })();
  const hist = (n: number): GoItem => ({ kind: 'plan', n, title: "Recorded in this board's history", small: 'What was on it, what was written, when.' });

  const red = !stockKnown && ((i.known && !!cls && cls !== 'stock') || g.noWayLearned);
  if (red) {
    const holds = cls && cls !== 'stock' ? ` and the box no longer has it: it holds ${onDiskWords(i.onDisk)}${cls === 'ours' ? ' (written before this library existed, or on another computer)' : ''}` : ' and the box no longer has the factory system';
    const items: GoItem[] = [{ ...write, n: 1, small: undefined }];
    if (g.otherFirmwareFrom) {
      items.push({ kind: 'warn', title: `USB 3 firmware: from ${g.otherFirmwareFrom}'s copy in your library`, small: 'Another board of the same model; the file is very likely the same on every unit (not yet compared across two units).' });
    }
    return {
      title: 'Ready to write this box', lead: `About ${MIN.write} minutes.`, flow: 'usb', case: 'no_way_back',
      red: { title: 'There is no way back to the factory system for this box', text: `Your library has no factory system backup for board ${shownId(i.last4)}${holds}. SkyCtl Imager cannot put the factory system back on it. The box's maker may be able to.` },
      items,
      ack: { id: 'no_way', text: 'I understand there is no way back to the factory system with this tool.', red: true },
      button: 'Erase without a way back to the factory system',
    };
  }

  if (stockKnown) {
    const why = cls === 'ours'
      ? `It holds ${onDiskWords(i.onDisk)}, one of our systems: it can be written again from a release. The factory system backup is already in your library (${date}, checked ${checked}).`
      : `The factory system backup is already in your library (${date}, checked ${checked}). If the box holds anything but one of our systems, a copy of it is offered first.`;
    return {
      title: `Ready to write ${g.boardLabel}`, lead: 'About 10 minutes. You can leave it: it finishes and checks itself.', flow: 'usb', case: cls === 'ours' ? 'known_ours' : 'known_stock',
      items: [{ ...write, n: 1 }, { kind: 'skip', title: 'Back up what is on the box: <b>not needed</b>', small: why }, ...fwItemKnown, hist(fwItemKnown.length ? 3 : 2)],
      ack: { id: 'erase', text: 'Everything on the box is erased and replaced.', small: `Pictures and settings made in ${cls === 'ours' ? onDiskWords(i.onDisk) : 'the system'} on the box are lost. The factory system backup stays in your library.` },
      button: `Erase the box and write ${sys}`,
    };
  }

  // A new board (or a known one with no factory system backup whose disk is not known to be changed):
  // the factory system is backed up first.
  return {
    title: `Ready to write ${g.boardLabel}`, lead: `About ${MIN.backup + MIN.write + 2} minutes, most of it the one-time backup of the factory system.`, flow: 'usbnew', case: 'new',
    items: [
      { kind: 'plan', n: 1, title: 'Copy the factory system into your library and check it', small: '31.3 GB read once, kept per partition. If the check fails, nothing is erased.', val: `about ${MIN.backup} min` },
      { kind: 'plan', n: 2, title: 'Take the USB 3 firmware from that copy' },
      { ...write, n: 3 },
    ],
    note: g.freeText,
    ack: { id: 'erase', text: 'After the copy passes its check, everything on the box is erased and replaced.', small: 'The copy in your library is your way back to the factory system.' },
    button: 'Back up, then erase and write',
  };
}

// ------------------------------------------------------------------ history lines

export interface HistRow {
  text: string;
  when: string;
  ok?: boolean;
}

/** `library show` history (oldest first) -> the rows of the board's history, newest first. */
export function historyRows(lines: Ev[], tz?: string): HistRow[] {
  const rows: HistRow[] = [];
  let seen = false;
  const sorted = [...lines].sort((a, b) => str(a.utc).localeCompare(str(b.utc)));
  for (const l of sorted) {
    const when = fmtWhen(str(l.utc), tz);
    const ev = str(l.event);
    if (ev === 'seen') {
      if (seen) continue;
      seen = true;
      const c = str(l.class);
      rows.push({ text: `First seen, ${c === 'stock' ? 'the factory system' : c === 'ours' ? 'one of our systems' : c === 'blank' ? 'a blank disk' : 'something we do not know'} on it`, when });
    } else if (ev === 'backup') {
      const kind = str(l.kind);
      rows.push({ text: kind === 'stock' ? 'Backed up the factory system, checked: every check passed' : 'Backed up what was on it (not the factory system, not ours)', when, ok: str(l.checks) !== 'fail' });
    } else if (ev === 'backup_declined') {
      rows.push({ text: 'Declined the copy of what was on it', when });
    } else if (ev === 'write') {
      const b = obj(l.before);
      const bc = str(b?.class);
      const over = bc === 'stock' ? 'the factory system' : bc === 'ours' ? prettySystem(str(b?.system)) || 'one of our systems' : bc === 'blank' ? 'a blank disk' : 'something we did not know';
      const bk = obj(l.backup);
      const skipped = bk && typeof bk.skipped === 'string';
      const fw = Array.isArray(l.firmware) && l.firmware.length > 0;
      const ok = l.verified === true;
      const bits = [`${ok ? 'Wrote' : 'Tried to write'} ${prettySystem(str(l.system))} over ${over}`];
      if (skipped) bits.push('no backup needed');
      if (l.no_way_back === true) bits.push('no way back to the factory system');
      if (fw && ok) bits.push('firmware from the library');
      bits.push(ok ? 'read back' : 'did not finish');
      rows.push({ text: bits.join(' \u00b7 '), when, ok });
    } else if (ev === 'restore') {
      rows.push({ text: 'Put the factory system back', when, ok: l.verified === true });
    } else if (ev === 'bound_by_person') {
      rows.push({ text: 'A backup was linked to this board by hand', when });
    }
  }
  return rows.reverse();
}

// ------------------------------------------------------------------ the library list

export interface LibBackup {
  id: string;
  kind: string;
  made_utc: string;
  uncompressed_size: number;
  stored_bytes?: number;
  last_checked_utc?: string | null;
  checks: string;
  origin?: string;
  bound_by?: string | null;
}
export interface LibBoard {
  board_key: string;
  last4: string;
  name: string;
  nickname: string | null;
  box: string;
  strength?: string;
  first_seen_utc: string;
  last_seen_utc: string;
  stock_backup: string | null;
  on_disk_now: OnDisk | null;
  backups: LibBackup[];
  firmware: { seed_name: string; size: number; from_backup?: string }[];
}
export interface LibList {
  boards: LibBoard[];
  not_linked: { name: string; kind: string; box: string; adopted_utc?: string }[];
  used: number;
  saved: number;
  logical: number;
  linked_files: number;
  fs: { kind: string; hard_links: boolean };
}

export function parseList(ev: Ev): LibList {
  const arr = <T>(v: unknown): T[] => (Array.isArray(v) ? (v as T[]) : []);
  const fs = obj(ev.filesystem);
  return {
    boards: arr<Record<string, unknown>>(ev.boards).map((b) => ({
      board_key: str(b.board_key), last4: str(b.last4) || last4Of(str(b.board_key)), name: str(b.name), nickname: typeof b.nickname === 'string' ? b.nickname : null, box: str(b.box),
      strength: str(b.strength), first_seen_utc: str(b.first_seen_utc), last_seen_utc: str(b.last_seen_utc), stock_backup: typeof b.stock_backup === 'string' ? b.stock_backup : null,
      on_disk_now: obj(b.on_disk_now) ? (b.on_disk_now as OnDisk) : null, backups: arr<LibBackup>(b.backups), firmware: arr<{ seed_name: string; size: number; from_backup?: string }>(b.firmware),
    })),
    not_linked: arr<{ name: string; kind: string; box: string; adopted_utc?: string }>(ev.not_linked),
    used: Number(ev.space_used_bytes ?? 0), saved: Number(ev.space_saved_bytes ?? 0), logical: Number(ev.space_logical_bytes ?? 0), linked_files: Number(ev.space_linked_files ?? 0),
    fs: { kind: str(fs?.kind) || 'unknown', hard_links: fs?.hard_links === true },
  };
}

/** The best (newest, checked) factory system backup of a board in a list. */
export function stockOf(b: LibBoard): LibBackup | undefined {
  return b.backups.filter((x) => x.kind === 'stock' && x.checks === 'pass').sort((a, c) => c.made_utc.localeCompare(a.made_utc))[0];
}

/** The firmware another board of the same box could give (L5), by that board's name. */
export function otherFirmware(list: LibList | undefined, box: string, selfKey: string): { name: string; firmware: string } | undefined {
  const b = list?.boards.find((x) => x.box === box && x.board_key !== selfKey && x.firmware.length > 0);
  return b ? { name: b.name || `board ${shownId(b.last4)}`, firmware: b.firmware[0].seed_name } : undefined;
}

export function boardBadge(b: LibBoard): { text: string; cls: string } {
  const st = stockOf(b);
  if (!st) return { text: 'No factory copy', cls: 'warn' };
  return st.origin === 'imported' ? { text: 'Imported', cls: 'info' } : { text: 'Factory kept', cls: 'ok' };
}
