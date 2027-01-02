// The window's state and the pure functions that turn the command line's events into it.
// Nothing here touches the page, the disk or the network: it is what the unit tests cover.
// Decisions use the events' `code`s only; `message` and `next` are shown, never parsed.

import { ZONE_COUNTRY } from './zonecountry.ts';

export interface Ev {
  event: string;
  [k: string]: unknown;
}

export type BoxId = 'asiair-plus-rk3568' | 'asiair-plus-cm4' | 'raspberry-pi' | string;
/**
 * The left column's step list. `usb` is the main path (docs/design/library.md 1.1); `usbnew` adds
 * the one-time backup of the factory system; `zwo` is "Back to the factory system"; `sd` is the
 * Raspberry Pi path (1.2); `lib` is the library view and an import; `more` is the rare actions.
 */
export type Steps = 'first' | 'usb' | 'usbnew' | 'zwo' | 'sd' | 'lib' | 'more' | 'rescue';
export type Action = 'install' | 'factory' | 'backup' | 'fingerprint' | 'rescue' | 'verify' | 'import' | 'putback';

/** The boxes written through rpiboot after a full backup (a Raspberry Pi CM4 with its eMMC): the ASIAIR Plus and the StellaVita. */
export const isCm4 = (box: BoxId | undefined): boolean => box === 'asiair-plus-cm4' || box === 'touptek-stellavita-cm4';

export type Flow = 'cm4' | 'rk' | 'pi' | 'rescue' | 'none';
export function flowOf(box: BoxId | undefined, action: Action | undefined): Flow {
  if (!box) return 'none';
  if (action === 'rescue') return 'rescue';
  if (isCm4(box)) return 'cm4';
  if (box === 'asiair-plus-rk3568') return 'rk';
  if (box === 'raspberry-pi') return 'pi';
  return 'none';
}

export type BoxKind = 'cm4' | 'rk' | 'pi' | 'none';
export function boxKind(box: BoxId | undefined): BoxKind {
  return isCm4(box) ? 'cm4' : box === 'asiair-plus-rk3568' ? 'rk' : box === 'raspberry-pi' ? 'pi' : 'none';
}

export const FLOWS: Record<Steps, string[]> = {
  first: ['Library folder', 'Connect', '...'],
  usb: ['Connect', 'Identified', 'System', 'Name and password', 'Go', 'Write', 'First start'],
  usbnew: ['Connect', 'Identified', 'System', 'Name and password', 'Go', 'Back up the factory system', 'Write', 'First start'],
  zwo: ['Connect', 'Identified', 'Back to the factory system', 'Erase and put back', 'Done'],
  sd: ['System, card, name', 'Erase and write', 'First start'],
  lib: ['Library'],
  more: ['Connect', 'Identified', 'Run', 'Done'],
  rescue: ['Connect', 'Fingerprint', 'Maskrom', 'Write back', 'Then: install'],
};

// ------------------------------------------------------------------ releases

export interface Release {
  id: string;
  system: 'nightbase' | 'skyctl-os' | string;
  repo?: string;
  tag?: string;
  title: string;
  version: string;
  published?: string;
  asset?: string;
  size?: number;
  sha256?: string;
  url?: string;
  prerelease?: boolean;
  /** Already in the library, checked (the CLI's `releases` says so; works offline). */
  downloaded?: boolean;
  path?: string | null;
  /** GitHub did not list it: the library has it. */
  local_only?: boolean;
}

/** Newest first; a stable order the screen can rely on. */
export function sortReleases(rs: Release[]): Release[] {
  return [...rs].sort((a, b) => (b.published ?? '').localeCompare(a.published ?? '') || b.version.localeCompare(a.version));
}

/** The shown choices: SkyCtl OS first, then Nightbase only; the latest of each unless `all`. */
export function releaseChoices(rs: Release[], all: boolean): Release[] {
  const sorted = sortReleases(rs);
  const sys = (s: string) => sorted.filter((r) => r.system === s);
  const order = ['skyctl-os', 'nightbase'];
  const out: Release[] = [];
  for (const s of order) out.push(...(all ? sys(s) : sys(s).slice(0, 1)));
  for (const r of sorted) if (!order.includes(r.system) && (all || !out.some((o) => o.system === r.system))) out.push(r);
  return out;
}

export interface ReleaseGroup {
  system: string;
  title: string;
  /** Newest first. */
  releases: Release[];
}

/** The releases grouped by system: SkyCtl OS, Nightbase, then Other (a system we do not know); empty groups left out. */
export function groupReleases(rs: Release[]): ReleaseGroup[] {
  const sorted = sortReleases(rs);
  const known: [string, string][] = [['skyctl-os', 'SkyCtl OS'], ['nightbase', 'Nightbase']];
  const out: ReleaseGroup[] = known.map(([system, title]) => ({ system, title, releases: sorted.filter((r) => r.system === system) }));
  out.push({ system: 'other', title: 'Other', releases: sorted.filter((r) => !known.some(([s]) => s === r.system)) });
  return out.filter((g) => g.releases.length > 0);
}

/** What the settings need to know of the system: `skyctl` or `base` (Nightbase only). */
export function systemKind(sel: Chosen | undefined): 'skyctl' | 'base' {
  if (!sel) return 'skyctl';
  if (sel.kind === 'skyctl' || sel.kind === 'base') return sel.kind;
  if (sel.release) return sel.release.system === 'nightbase' ? 'base' : 'skyctl';
  return /skyctl/i.test(sel.title ?? '') ? 'skyctl' : 'base';
}

const NICE: Record<string, string> = { 'skyctl-os': 'SkyCtl OS', skyctl: 'SkyCtl OS', nightbase: 'Nightbase', base: 'Nightbase' };
/** A raw asset id ("skyctl-os-rpi-asiair-plus-cm4-0.1.0"): no spaces, words joined by dashes. The bundle's own title adds " (0.1.0)" after it: that is still the raw id. */
const looksRaw = (t: string): boolean => {
  const bare = t.replace(/\s*\([^)]*\)\s*$/, '');
  return !/\s/.test(bare) && /^[A-Za-z0-9._]+(-[A-Za-z0-9._]+)+$/.test(bare);
};

/**
 * What the sidebar and the Go screen call the chosen system: a human name and the version ONCE, such as
 * "SkyCtl OS 0.1.0-beta.1". The name comes from the release's system (or the bundle's kind), the version from
 * the release's tag (it keeps "-beta.1"), then its version; a title written for people is kept without its
 * version repeated; only when nothing else is known is the file name shown.
 */
export function systemName(sel: Chosen | undefined): string {
  if (!sel) return '';
  const nice = NICE[sel.release?.system ?? ''] ?? NICE[sel.kind ?? ''];
  const ver = (sel.release?.tag?.replace(/^v/i, '') || sel.release?.version || sel.version || '').trim();
  const title = (sel.title ?? sel.release?.title ?? '').trim();
  const human = title && !looksRaw(title) ? title : '';
  const base = human || nice || '';
  if (!base) {
    const raw = title || (sel.path ?? '').split(/[\\/]/).pop() || '';
    return raw;
  }
  return ver && !base.includes(ver) ? `${base} ${ver}` : base;
}

export interface Chosen {
  /** release: a published release; file: a bundle picked on this computer. */
  source: 'release' | 'file';
  release?: Release;
  path?: string;
  /** From `plan --offline`. */
  title?: string;
  version?: string;
  kind?: string;
  state: 'downloading' | 'checking' | 'ready' | 'failed';
  progress?: number;
  error?: string;
  imageBytes?: number;
}

// ------------------------------------------------------------------ settings

export interface Settings {
  hostname: string;
  hostnameSuggested: boolean;
  /** The hotspot name still follows the box's name (nobody typed one): two boxes must not broadcast the same name. */
  hotspotNameSuggested: boolean;
  timezone: string;
  password: string;
  sshKeys: { key: string; label: string; on: boolean }[];
  hotspotOn: boolean;
  hotspotName: string;
  hotspotPassword: string;
  /** The confirmations: kept in memory only, never in the settings file, the remembered values or a command line. */
  passwordAgain: string;
  hotspotPasswordAgain: string;
  /** The home Wi-Fi network the box joins at first start (optional). The password is never remembered. */
  homeOn: boolean;
  homeName: string;
  homePassword: string;
  /** Set once the person has typed in, or left, a confirmation field (the "differ" line shows only then). */
  againSeen: { password: boolean; hotspotPassword: boolean };
  country: string;
  /** True only once the person picked the country (or accepted the suggestion) in the field; only then is it remembered. Never set from the language. */
  countryChosen: boolean;
  band: 'a' | 'bg';
  channel: number | null;
  antenna: 'internal' | 'external';
  formatData: boolean;
  remember: boolean;
}

export const BOX_PREFIX: Record<string, string> = { 'asiair-plus-cm4': 'asiair-cm4', 'touptek-stellavita-cm4': 'stella-cm4', 'asiair-plus-rk3568': 'asiair-rk', 'raspberry-pi': 'pi' };

export function suggestName(box: BoxId, rand: () => number = Math.random, not: string[] = []): string {
  const prefix = BOX_PREFIX[box] ?? 'box';
  for (;;) {
    let s = '';
    for (let i = 0; i < 4; i++) s += '0123456789abcdef'[Math.floor(rand() * 16)];
    const n = `${prefix}-${s}`;
    if (!not.includes(n)) return n;
  }
}

export function validHostname(h: string): boolean {
  return /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(h);
}

export const COUNTRIES: [string, string][] = [
  ['AR', 'Argentina'], ['AT', 'Austria'], ['AU', 'Australia'], ['BE', 'Belgium'], ['BG', 'Bulgaria'], ['BO', 'Bolivia'], ['BR', 'Brazil'], ['CA', 'Canada'],
  ['CH', 'Switzerland'], ['CL', 'Chile'], ['CN', 'China'], ['CO', 'Colombia'], ['CR', 'Costa Rica'], ['CU', 'Cuba'], ['CZ', 'Czechia'], ['DE', 'Germany'],
  ['DK', 'Denmark'], ['DO', 'Dominican Republic'], ['EC', 'Ecuador'], ['EE', 'Estonia'], ['ES', 'Spain'], ['FI', 'Finland'], ['FR', 'France'], ['GB', 'United Kingdom'],
  ['GR', 'Greece'], ['GT', 'Guatemala'], ['HK', 'Hong Kong'], ['HN', 'Honduras'], ['HR', 'Croatia'], ['HU', 'Hungary'], ['ID', 'Indonesia'], ['IE', 'Ireland'],
  ['IL', 'Israel'], ['IN', 'India'], ['IS', 'Iceland'], ['IT', 'Italy'], ['JP', 'Japan'], ['KR', 'South Korea'], ['LT', 'Lithuania'], ['LU', 'Luxembourg'],
  ['LV', 'Latvia'], ['MX', 'Mexico'], ['MY', 'Malaysia'], ['NI', 'Nicaragua'], ['NL', 'Netherlands'], ['NO', 'Norway'], ['NZ', 'New Zealand'], ['PA', 'Panama'],
  ['PE', 'Peru'], ['PH', 'Philippines'], ['PL', 'Poland'], ['PR', 'Puerto Rico'], ['PT', 'Portugal'], ['PY', 'Paraguay'], ['RO', 'Romania'], ['SE', 'Sweden'],
  ['SG', 'Singapore'], ['SI', 'Slovenia'], ['SK', 'Slovakia'], ['SV', 'El Salvador'], ['TH', 'Thailand'], ['TR', 'Turkey'], ['TW', 'Taiwan'], ['UA', 'Ukraine'],
  ['US', 'United States'], ['UY', 'Uruguay'], ['VE', 'Venezuela'], ['VN', 'Vietnam'], ['ZA', 'South Africa'],
];

/** Which passwords differ from their confirmation (`password`, `hotspotPassword`); the hotspot one counts only when the hotspot is on. */
export function passwordMismatches(s: Settings): ('password' | 'hotspotPassword')[] {
  const m: ('password' | 'hotspotPassword')[] = [];
  if (s.password !== s.passwordAgain) m.push('password');
  if (s.hotspotOn && s.hotspotPassword !== s.hotspotPasswordAgain) m.push('hotspotPassword');
  return m;
}

export type SettingsProblem = { field: string; tab: 'General' | 'Login' | 'Wi-Fi hotspot' | 'Home Wi-Fi' | 'Advanced'; message: string };

/** The same rules as the command line's `seed::validate`, so the person sees the problem on the right tab. */
export function validateSettings(s: Settings, kind: 'skyctl' | 'base', hasHash: boolean): SettingsProblem[] {
  const p: SettingsProblem[] = [];
  if (!validHostname(s.hostname)) p.push({ field: 'hostname', tab: 'General', message: 'Lower-case letters, digits and "-", 1 to 63 characters, not starting or ending with "-".' });
  if (s.password && s.password.length < 8) p.push({ field: 'password', tab: 'Login', message: 'At least 8 characters, or leave it empty.' });
  const keys = s.sshKeys.filter((k) => k.on);
  if (kind === 'base' && !s.password && !hasHash && keys.length === 0) p.push({ field: 'password', tab: 'Login', message: 'Nightbase needs a password or an SSH key: SSH is on.' });
  if (s.hotspotOn) {
    if (s.hotspotName.length < 1 || s.hotspotName.length > 32) p.push({ field: 'hotspotName', tab: 'Wi-Fi hotspot', message: '1 to 32 characters.' });
    const pw = s.hotspotPassword;
    if (pw.length < 8 || pw.length > 63 || /[^\x20-\x7e]/.test(pw) || pw.includes('\\')) p.push({ field: 'hotspotPassword', tab: 'Wi-Fi hotspot', message: '8 to 63 letters, digits and signs, no backslash.' });
  }
  if (s.homeOn) {
    const n = s.homeName;
    const bytes = new TextEncoder().encode(n).length;
    if (bytes < 1 || bytes > 32 || /[\u0000-\u001f\u007f\\]/.test(n) || n !== n.trim() || (n.includes(';') && /^[0-9;]+$/.test(n))) p.push({ field: 'homeName', tab: 'Home Wi-Fi', message: '1 to 32 characters, no backslash, no space at either end.' });
    const k = s.homePassword;
    const printable = k.length >= 8 && k.length <= 63 && !/[^\x20-\x7e]/.test(k) && !k.includes('\\');
    if (!printable && !/^[0-9a-fA-F]{64}$/.test(k)) p.push({ field: 'homePassword', tab: 'Home Wi-Fi', message: '8 to 63 letters, digits and signs, no backslash. Open networks are not supported.' });
  }
  if ((s.hotspotOn || s.homeOn) && !s.country) p.push({ field: 'country', tab: s.hotspotOn ? 'Wi-Fi hotspot' : 'Home Wi-Fi', message: 'Choose a country.' });
  if (s.country && !COUNTRIES.some(([c]) => c === s.country)) p.push({ field: 'country', tab: 'Wi-Fi hotspot', message: 'Choose a country.' });
  if (!s.timezone || !/^[A-Za-z0-9_+\-/]{1,64}$/.test(s.timezone)) p.push({ field: 'timezone', tab: 'General', message: 'A zone name such as Europe/Madrid.' });
  return p;
}

/**
 * The file the command line reads with `--settings` (its `Settings`). The password never goes
 * in: only the hash made by `hash-password`. `format_data` is the RK3568's explicit tick.
 */
export function settingsFile(s: Settings, kind: 'skyctl' | 'base', passwordHash: string, box: BoxId): Record<string, unknown> {
  const keys = s.sshKeys.filter((k) => k.on).map((k) => k.key);
  const f: Record<string, unknown> = {
    system: kind,
    hostname: s.hostname,
    timezone: s.timezone,
    wifi_name: s.hotspotOn ? s.hotspotName : '',
    wifi_password: s.hotspotOn ? s.hotspotPassword : '',
    country: s.country,
    ssh_key: keys.join('\n'),
    password_hash: passwordHash,
  };
  if (kind === 'base') f.user_name = 'astro';
  if (!s.hotspotOn) f.no_hotspot = true;
  if (s.homeOn) {
    f.home_wifi_name = s.homeName;
    f.home_wifi_password = s.homePassword;
  }
  if (s.hotspotOn) {
    f.band = s.band;
    if (s.channel !== null) f.channel = s.channel;
  }
  if (isCm4(box)) f.antenna = s.antenna;
  return f;
}

/** The country the computer's time zone points to, when it is one of the listed countries: a suggestion to show, never a value to fill in. */
export function suggestedCountry(timeZone: string): string {
  return ZONE_COUNTRY[timeZone] ?? '';
}

/** The remembered country, only when the person chose it on an earlier run (`country_chosen`); one saved without the marker by an older version is ignored. */
export function rememberedCountry(m: Record<string, unknown>): string {
  const c = m.country;
  return m.country_chosen === true && typeof c === 'string' && COUNTRIES.some(([code]) => code === c) ? c : '';
}

/** What may be remembered (D10): never a password, a hash, or the hotspot or home Wi-Fi password. */
/** The bytes a backup of the box's whole disk can take, and the margin kept free (5%). */
export const BACKUP_DISK_BYTES: Record<string, number> = { 'asiair-plus-cm4': 31.3e9, 'touptek-stellavita-cm4': 31.3e9 };
export const needBackupBytes = (box: BoxId): number => Math.ceil((BACKUP_DISK_BYTES[box] ?? 32e9) * 1.05);

export function rememberable(s: Settings, firmwareFrom?: string, backupTo?: string, bootFiles?: string): Record<string, unknown> {
  return {
    ...(bootFiles ? { boot_files: bootFiles } : {}),
    ...(firmwareFrom ? { firmware_from: firmwareFrom } : {}),
    ...(backupTo ? { backup_to: backupTo } : {}),
    hostname: s.hostname,
    timezone: s.timezone,
    ...(s.countryChosen && s.country ? { country: s.country, country_chosen: true } : {}),
    hotspot_name: s.hotspotName,
    hotspot_on: s.hotspotOn,
    home_wifi_name: s.homeName,
    home_wifi_on: s.homeOn,
    band: s.band,
    antenna: s.antenna,
    ssh_keys: s.sshKeys.filter((k) => k.on).map((k) => k.key),
  };
}

// ------------------------------------------------------------------ one run of the command line

export interface Check {
  id: string;
  ok: boolean;
  overridable?: boolean;
  message: string;
}
export interface Gate {
  /** A backup that was not made in this run (`--backup`): its result is shown, no pause follows. */
  existing?: boolean;
  passed: boolean;
  identity8: string;
  checks: Check[];
}
export interface PhaseRec {
  done: number;
  total: number;
  bps: number;
  startedAt: number;
  endedAt?: number;
  samples: [number, number][];
}

export interface Run {
  /** the command, for "Show the commands" */
  argv: string[];
  startedAt: number;
  elevate: 'none' | 'asking' | 'granted' | 'denied';
  stages: Record<string, number>; // code -> seconds since start
  phases: Record<string, PhaseRec>;
  phase: string;
  prompts: { code: string; message: string; seconds?: number }[];
  prompt?: string; // the last prompt's code
  pause?: number; // seconds left of the gate's pause
  gatePassed: boolean;
  gate?: Gate;
  warnings: { code: string; message: string }[];
  /** The command's own plan (`run_plan`): what will happen, in order. */
  plan?: { message: string; steps: { code: string; message: string }[] };
  /** Every step the command started (`phase`), in order, with how long it took when it is done. */
  steps: { code: string; message: string; expect?: string; startedAt: number; elapsed?: number; /** Why the step was not run (it counts as finished): "already checked at 19:12". */ skipped?: string }[];
  /** A step that waits for the person or the box (`wait`): the countdown. */
  wait?: { code: string; elapsed: number; limit: number; at: number };
  /** What to do now (`next_steps`). */
  nextSteps?: { message: string; steps: string[] };
  /** The disk the command chose (`disk_selected`). */
  disk?: string;
  /** A backup the run offers, with a countdown and a skip (`prompt other_disk_backup` or `factory_changed_backup`). */
  offer?: { code: string; message: string; seconds: number; left: number };
  /** How an offer ended: taken (the copy was made) or declined (the person skipped it). */
  offerEnd?: 'taken' | 'declined';
  /** What the run found on the disk (`info disk_class`). */
  diskClass?: { class: string; system?: string; message: string };
  log: Ev[];
  result?: Ev;
  error?: Ev;
  exit?: { code: number | null; stderr: string };
  last?: Ev;
}

export function newRun(argv: string[], now: number): Run {
  return { argv, startedAt: now, elevate: 'none', stages: {}, phases: {}, phase: '', prompts: [], gatePassed: false, warnings: [], steps: [], log: [] };
}

export const OFFER_CODES = ['other_disk_backup', 'factory_changed_backup'];

const STAGE_CODES = ['rpiboot_rom_seen', 'rpiboot_files_served', 'rpiboot_disk_seen', 'disk_selected', 'backup_started', 'backup_done', 'backup_checked'];

export function reduceEvent(r: Run, ev: Ev, now: number): Run {
  r.log.push(ev);
  r.last = ev;
  const code = typeof ev.code === 'string' ? ev.code : '';
  switch (ev.event) {
    case 'info':
      if (STAGE_CODES.includes(code) && !(code in r.stages)) r.stages[code] = Math.round((now - r.startedAt) / 1000);
      if (code === 'disk_selected' && typeof ev.disk === 'string') r.disk = ev.disk;
      if (code === 'gate_passed') {
        r.gatePassed = true;
        r.pause = undefined;
      }
      if (code === 'disk_class') r.diskClass = { class: String(ev.class ?? ''), system: typeof ev.system === 'string' ? ev.system : undefined, message: String(ev.message ?? '') };
      break;
    case 'run_plan':
      r.plan = { message: String(ev.message ?? ''), steps: (Array.isArray(ev.steps) ? ev.steps : []).map((x: { code?: string; message?: string }) => ({ code: String(x.code ?? ''), message: String(x.message ?? '') })) };
      break;
    case 'phase':
      if (ev.state === 'start') {
        r.steps.push({ code, message: String(ev.message ?? ''), expect: typeof ev.expect === 'string' ? ev.expect : undefined, startedAt: now });
        if (r.wait && r.wait.code !== code) r.wait = undefined;
      } else if (ev.state === 'skipped') {
        // Never left blank: a step that is not run is finished, with its reason.
        r.steps.push({ code, message: String(ev.message ?? ''), startedAt: now, elapsed: 0, skipped: String(ev.reason ?? 'skipped') });
        if (r.wait?.code === code) r.wait = undefined;
      } else if (ev.state === 'done') {
        const st = [...r.steps].reverse().find((x) => x.code === code && x.elapsed === undefined);
        if (st) st.elapsed = Number(ev.elapsed_secs ?? 0);
        if (r.wait?.code === code) r.wait = undefined;
        if (r.offer?.code === code) {
          r.offerEnd = /declin/i.test(String(ev.message ?? ev.note ?? '')) ? 'declined' : 'taken';
          r.offer = undefined;
        }
      }
      break;
    case 'wait':
      r.wait = { code, elapsed: Number(ev.elapsed_secs ?? 0), limit: Number(ev.limit_secs ?? 0), at: now };
      break;
    case 'next_steps':
      r.nextSteps = { message: String(ev.message ?? ''), steps: (Array.isArray(ev.steps) ? ev.steps : []).map(String) };
      break;
    case 'warning':
      r.warnings.push({ code, message: String(ev.message ?? '') });
      break;
    case 'elevate': {
      const st = ev.state;
      if (st === 'asking' || st === 'granted' || st === 'denied') r.elevate = st;
      break;
    }
    case 'prompt':
      r.prompts.push({ code, message: String(ev.message ?? ''), seconds: typeof ev.seconds === 'number' ? ev.seconds : undefined });
      r.prompt = code;
      if (code === 'gate_pause') r.pause = typeof ev.seconds === 'number' ? ev.seconds : 10;
      if (OFFER_CODES.includes(code)) {
        const secs = typeof ev.seconds === 'number' ? ev.seconds : 10;
        r.offer = { code, message: String(ev.message ?? ''), seconds: secs, left: secs };
      }
      break;
    case 'gate_tick':
      if (typeof ev.remaining === 'number') {
        if (r.offer) r.offer.left = ev.remaining;
        else r.pause = ev.remaining;
      }
      break;
    case 'gate':
      r.gate = { existing: ev.existing === true, passed: ev.passed === true, identity8: String(ev.identity8 ?? ''), checks: (Array.isArray(ev.checks) ? ev.checks : []) as Check[] };
      break;
    case 'progress': {
      const phase = String(ev.phase ?? '');
      if (!phase || phase === 'done') break;
      if (r.phase && r.phase !== phase && r.phases[r.phase] && r.phases[r.phase].endedAt === undefined) r.phases[r.phase].endedAt = now;
      r.phase = phase;
      const p = (r.phases[phase] ??= { done: 0, total: 0, bps: 0, startedAt: now, samples: [] });
      p.done = Number(ev.done_bytes ?? 0);
      p.total = Number(ev.total_bytes ?? 0);
      p.bps = Number(ev.bytes_per_sec ?? 0);
      p.samples.push([now, p.done]);
      if (p.samples.length > 200) p.samples.shift();
      if (p.total > 0 && p.done >= p.total) p.endedAt = now;
      break;
    }
    case 'result':
      r.result = ev;
      for (const p of Object.values(r.phases)) p.endedAt ??= now;
      break;
    case 'error':
      r.error = ev;
      break;
  }
  return r;
}

/** Speed over the last ten seconds of samples (not the CLI's instantaneous figure). */
export function speed(p: PhaseRec, now: number): number {
  const recent = p.samples.filter(([t]) => now - t <= 10_000);
  if (recent.length >= 2) {
    const [t0, b0] = recent[0];
    const [t1, b1] = recent[recent.length - 1];
    if (t1 > t0) return ((b1 - b0) / (t1 - t0)) * 1000;
  }
  return p.bps;
}

/** "about N min" from the remaining bytes and a speed. */
export function etaText(remaining: number, bps: number): string {
  if (!(bps > 0) || remaining <= 0) return remaining <= 0 ? 'nearly done' : 'working it out';
  const s = remaining / bps;
  if (s < 60) return 'under a minute';
  const m = Math.round(s / 60);
  return `about ${m} min`;
}

export function gb(n: number): string {
  if (n >= 1e12) return `${(n / 1e12).toFixed(1)} TB`;
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(n >= 1e8 ? 0 : 1)} MB`;
  return `${Math.round(n / 1e3)} kB`;
}

export function mmss(sec: number): string {
  return `${Math.floor(sec / 60)}:${String(Math.floor(sec % 60)).padStart(2, '0')}`;
}

// ------------------------------------------------------------------ failures

/** Raspberry Pi's own installer for the compute modules' USB boot driver (WinUSB for 0a5c:2711 and its siblings), from github.com/raspberrypi/usbboot. */
/** Where a box answers on its own hotspot. */
export const HOTSPOT_URL = 'http://10.42.0.1';
export const USB_DRIVER_URL = 'https://github.com/raspberrypi/usbboot/releases/tag/windows-v1.1';

export type NextCode = 'eject_then_boot_or_verify' | 'retry' | 'power_cycle_and_retry' | 'make_backup' | 'show_disks' | 'contact_zwo' | 'download_again' | 'connect_library' | 'choose_library' | 'unplug_one' | 'retry_without_backup' | 'connect_internet' | 'identify_again' | 'grant_access' | 'install_usb_driver' | 'install_usb_rule' | 'none';

export interface Failure {
  /** which failure screen */
  kind: 'unchecked' | 'bootfiles' | 'boot_files_missing' | 'wrong_board' | 'two_boxes' | 'library_lost' | 'library_full' | 'board_changed' | 'no_way_back' | 'conflict' | 'firmware_needed' | 'access' | 'no_box' | 'usb_driver' | 'wrong_disk' | 'usb_drop' | 'gate' | 'wrong_box' | 'maskrom' | 'elevation' | 'cancelled' | 'image_bad' | 'verify' | 'zwo' | 'backup_required' | 'card_backup' | 'unsupported' | 'generic';
  code: string;
  title: string;
  overridable: boolean;
  button: { label: string; next: NextCode };
}

/** Maps an error event's code to the failure screen and its one button. By code only. */
export function failureOf(err: Ev, gate: Gate | undefined, flow: Flow, tries = 0, warnings: { code: string }[] = []): Failure {
  const code = String(err.code ?? 'unknown');
  const next = (typeof err.next_code === 'string' ? err.next_code : 'none') as NextCode;
  const base = { code, overridable: false };
  switch (code) {
    case 'wrong_board':
      return { ...base, kind: 'wrong_board', title: 'This backup belongs to another box', button: { label: 'Back', next: 'none' } };
    case 'two_boxes':
      return { ...base, kind: 'two_boxes', title: 'Two boxes are connected', button: { label: 'Look again', next: 'unplug_one' } };
    case 'library_lost':
    case 'library_missing':
      return { ...base, kind: 'library_lost', title: 'Your library went away', button: { label: 'Look again', next: 'connect_library' } };
    case 'library_full':
      return { ...base, kind: 'library_full', title: 'There is not room for the backup', button: { label: 'Choose another library folder', next: 'choose_library' } };
    case 'boot_files_missing':
      return { ...base, kind: 'boot_files_missing', title: 'The boot files are missing', button: { label: 'Try again', next: 'connect_internet' } };
    case 'board_changed':
    case 'disk_unreadable':
      return { ...base, kind: 'board_changed', title: code === 'disk_unreadable' ? 'The disk could not be read' : 'This is not the box that was identified', button: { label: 'Connect it again', next: 'identify_again' } };
    case 'identity_conflict':
      return { ...base, kind: 'conflict', title: 'Two ids of this box disagree', button: { label: 'Back', next: 'none' } };
    case 'no_way_back_to_factory':
      return { ...base, kind: 'no_way_back', title: 'There is no way back to the factory system for this box', button: { label: 'Show me', next: 'none' } };
    case 'usb_driver_missing':
      return { ...base, kind: 'usb_driver', title: 'Windows needs a USB driver for the box', button: { label: 'Look again', next: 'retry' } };
    case 'no_box':
    case 'no_disk':
      return { ...base, kind: 'no_box', title: 'The box did not appear', button: { label: 'Look again', next: 'retry' } };
    case 'refused':
      return { ...base, kind: 'wrong_disk', title: 'That is not the disk you chose', button: { label: 'Choose the disk again', next: 'show_disks' } };
    case 'written_not_checked':
      return { ...base, kind: 'unchecked', title: 'The whole system was written, but it was not checked', button: { label: 'Check the disk now', next: 'eject_then_boot_or_verify' } };
    case 'missing':
      return { ...base, kind: 'generic', title: 'A file the tool needs was gone', button: { label: 'Try again', next: 'retry' } };
    case 'unreadable':
      return { ...base, kind: 'access', title: 'This computer does not let the tool read your files', button: { label: 'Try again', next: 'retry' } };
    case 'backup_unexpected':
    case 'backup_unfit': {
      // The backup lacks the USB 3 firmware (the unit already runs Nightbase): ask for the stock backup, not an override.
      if (warnings.some((w) => w.code === 'firmware_missing') && (gate?.checks ?? []).every((c) => c.ok)) {
        return { ...base, kind: 'firmware_needed', title: 'The USB 3 firmware is not in this backup', button: { label: 'Choose the stock backup folder', next: 'none' } };
      }
      const failed = (gate?.checks ?? []).filter((c) => !c.ok);
      const overridable = failed.length > 0 && failed.every((c) => c.overridable === true);
      return { ...base, overridable, kind: 'gate', title: 'Stopped before writing: this backup is not what we expected', button: { label: 'Stop', next: 'none' } };
    }
    case 'wrong_box':
      // The backup is of another box (or of none we can name): never the ordinary override. The expert one is a separate, explicit confirmation.
      return { ...base, kind: 'wrong_box', title: 'This is not the box you chose', button: { label: 'Back', next: 'none' } };
    case 'disconnected':
    case 'usb':
      return { ...base, kind: 'usb_drop', title: flow === 'cm4' ? 'The box was disconnected while writing' : 'The connection was lost', button: { label: 'Write again', next: next === 'none' ? 'power_cycle_and_retry' : next } };
    case 'verify':
      return { ...base, kind: 'verify', title: 'What was written does not match', button: { label: tries >= 2 ? 'Try another cable or port' : 'Write again', next: 'retry' } };
    case 'maskrom':
      return { ...base, kind: 'maskrom', title: 'The box is in Maskrom mode', button: { label: 'This box needs the rescue', next: 'none' } };
    case 'elevation_denied':
      return { ...base, kind: 'elevation', title: 'Permission was not given', button: { label: 'Try again', next: 'retry' } };
    case 'cancelled':
      return { ...base, kind: 'cancelled', title: 'Stopped', button: { label: 'Back to the step', next: 'none' } };
    case 'image_bad':
      return { ...base, kind: 'image_bad', title: 'The system image is damaged', button: { label: 'Choose another system', next: 'download_again' } };
    case 'zwo_needed':
    case 'wrong_unit':
    case 'fingerprint_bad':
      return { ...base, kind: 'zwo', title: 'The rescue cannot help here', button: { label: 'Use another copy', next: 'contact_zwo' } };
    case 'backup_no_space':
      return { ...base, kind: 'card_backup', title: 'There is not room for the backup of the card', button: { label: 'Try again', next: 'retry' } };
    case 'card_backup_failed':
      return { ...base, kind: 'card_backup', title: 'The card could not be backed up', button: { label: 'Try again', next: 'retry' } };
    case 'backup_required':
      return { ...base, kind: 'backup_required', title: 'A backup is needed first', button: { label: 'Back to the install', next: 'make_backup' } };
    case 'no_backend':
      // The USB boot step's files (or their download) are missing: its own screen, never "this build cannot do that".
      if (/boot ?files?|download failed/i.test(String(err.message ?? ''))) {
        const offline = /download failed/i.test(String(err.message ?? ''));
        return { ...base, kind: 'bootfiles', title: offline ? "The boot files could not be downloaded" : 'The boot files are missing', button: { label: offline ? 'Try again' : 'Get the boot files', next: 'retry' } };
      }
      return { ...base, kind: 'unsupported', title: 'This build cannot do that', button: { label: 'Back', next: 'none' } };
    case 'unsupported':
      return { ...base, kind: 'unsupported', title: 'This build cannot do that', button: { label: 'Back', next: 'none' } };
    default:
      return { ...base, kind: 'generic', title: String(err.message ?? 'The tool stopped'), button: { label: 'Back', next: next } };
  }
}

/** A run that ended with no last event: the tool crashed. */
export function crashedError(code: number | null, stderr: string): Ev {
  return { event: 'error', code: 'crashed', message: 'The tool stopped without saying why', next: stderr.trim().split('\n').slice(-3).join(' ') || `exit code ${code ?? 'none'}` };
}

export type PlanState = 'done' | 'skipped' | 'now' | 'failed' | 'notrun' | 'todo';

/**
 * Where each item of the command's `run_plan` stands. No item is ever blank: it is done, skipped
 * (with its reason), running now, failed, not run (the run ended before it) or still to come.
 */
export function planStates(r: Run): { code: string; message: string; state: PlanState; note?: string; elapsed?: number }[] {
  const ended = !!r.error || !!r.result;
  const cur = r.steps.at(-1);
  return (r.plan?.steps ?? []).map((st) => {
    const fin = r.steps.find((x) => x.code === st.code && x.elapsed !== undefined);
    const began = r.steps.some((x) => x.code === st.code);
    if (fin?.skipped !== undefined) return { ...st, state: 'skipped' as const, note: fin.skipped };
    if (fin) return { ...st, state: 'done' as const, elapsed: fin.elapsed };
    if (began && cur?.code === st.code) return { ...st, state: r.error ? ('failed' as const) : r.result ? ('done' as const) : ('now' as const) };
    if (began) return { ...st, state: 'done' as const };
    return { ...st, state: ended ? ('notrun' as const) : ('todo' as const) };
  });
}

/** Which screen a running command shows (the run's own screens: 05b, 06, 07, 08a, 11, 12, 13). */
export type RunScreen = 'offer' | 'import' | 'bootfiles' | 'verify' | 'waiting' | 'elevation' | 'backup' | 'gate' | 'write' | 'readback' | 'done' | 'fail' | 'working' | 'rescue';

export function runScreen(r: Run): RunScreen {
  if (r.error) return 'fail';
  if (r.offer && !r.result) return 'offer';
  if (r.argv.includes('library') && r.argv.includes('import')) return 'import';
  if (r.argv.includes('boot-files')) return 'bootfiles';
  if (r.result && (r.result.command === 'verify_disk' || r.result.command === 'flash' || r.result.command === 'restore' || r.result.command === 'backup' || r.result.command === 'rescue' || r.result.command === 'fingerprint')) return 'done';
  if (r.argv.includes('verify') && !r.result) return r.elevate === 'asking' ? 'elevation' : 'verify';
  if (r.phase === 'read_back') return 'readback';
  if (r.phase === 'write' || r.phase === 'rescue_verify') return r.phase === 'write' ? 'write' : 'rescue';
  if (r.phase === 'rescue_write') return 'rescue';
  if (r.gate && r.gate.passed && !r.gate.existing && !r.phases['write']) return 'gate';
  if (r.phase === 'backup' || r.phase === 'verify_backup') return 'backup';
  if (r.elevate === 'asking') return 'elevation';
  if (r.phase || r.argv.includes('--identified')) return 'working';
  return 'waiting';
}

/** What to try when the box did not answer: depends on how it was meant to reach the network (Ethernet, or the home Wi-Fi that was seeded). */
export function notFoundAdvice(s: Pick<Settings, 'homeOn' | 'homeName' | 'hotspotOn' | 'hotspotName'>): string {
  if (s.homeOn && s.homeName) {
    return s.hotspotOn
      ? `Check that the home Wi-Fi name and password were right. If the box could not join, it starts its hotspot: join ${s.hotspotName} and open ${HOTSPOT_URL}`
      : 'Check that the home Wi-Fi name and password were right, and that the box is within reach of your router.';
  }
  return "Check the Ethernet cable and the box's light; your router's list of devices also shows it.";
}

/** The hotspot name a box suggests for itself: its own name, made of what an SSID and a Wi-Fi setup take (letters, digits, dash, underscore), at most 32 bytes. Empty when the name leaves nothing. */
export function hotspotNameFor(hostname: string): string {
  return hostname.normalize('NFKD').replace(/[^A-Za-z0-9_-]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 32).replace(/-+$/, '');
}

/** While nobody typed a hotspot name, it is the box's name (the remembered one is never reused: another box may be broadcasting it). */
export function followBox(s: Settings): void {
  if (!s.hotspotNameSuggested) return;
  const n = hotspotNameFor(s.hostname);
  if (n) s.hotspotName = n;
}
