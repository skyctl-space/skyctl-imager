import type { Action, BoxId, Chosen, Ev, Release, Run, Settings } from './model.ts';
import type { FolderFacts, HistRow, Identity, LibList } from './library.ts';

export type ScreenId =
  | 'libsetup' | 'connect' | 'identified' | 'system' | 'namepw' | 'go' | 'factory' | 'library' | 'libmissing' | 'sdcard' | 'import'
  | 'confirm' | 'prepare' | 'run' | 'dlmode' | 'nowayback' | 'disks' | 'rescue-fp' | 'ack-rescue' | 'access';

export interface BoxInfo {
  id: string;
  name: string;
  supported: boolean;
  detail?: string;
  /** Not tried on a real unit: said on screen, never hidden. */
  untested?: boolean;
}

export interface DiskRow {
  id: string;
  model: string;
  size_bytes: number;
  bus: string;
  eligible: boolean;
  reasons: string[];
  /** The stable codes of the reasons (`system_disk`, `too_large`, `bus`...), for the short reason the window shows. */
  codes?: string[];
  volumes: string[];
  /** This computer's own SD card slot (the only internal disk that is offered). */
  builtin_slot?: boolean;
}

export interface FolderRow {
  name: string;
  path: string;
  modified: number;
}

export interface HomeInfo {
  app_home: string;
  backups: string;
  fingerprints: string;
  releases: string;
  ssh_keys: { file: string; key: string }[];
  cli_path: string;
  cli_version: string | null;
  cli_error: string | null;
  window_version: string;
  os: string;
  sim_args: string | null;
  test_screen?: string | null;
  remembered: Record<string, unknown>;
  library?: { library: string; library_id: string } | null;
  board_names?: Record<string, string>;
  /** The name on the network each board was last given (by board key). */
  board_hostnames?: Record<string, string>;
  old_home?: { path: string; backups: number; fingerprints: number; releases: number };
}


/** The library the window uses (the shell keeps only its path and id). */
export interface LibraryState {
  path: string;
  id: string;
  volume: string;
  free: number | null;
  /** Reachable and the same library as before. */
  state: 'ok' | 'missing' | 'other' | 'checking';
  error?: string;
  fs?: { kind: string; hard_links: boolean };
  lastOpened?: number;
  list?: LibList;
  selected?: string;
  /** `library show` of the selected board. */
  history?: HistRow[];
  /** `library check`: how it went. */
  checked?: { ok: boolean; at: number; message?: string };
  busy?: string;
}

/** L01: the folder being chosen. */
export interface LibSetup {
  path?: string;
  facts?: FolderFacts;
  adopt: boolean;
  busy: boolean;
  error?: string;
  /** Another library was found at the path (a library folder is accepted as it is). */
  existing?: boolean;
}

/** L02: the two `identify` runs that listen for a box. */
export interface Listen {
  state: 'idle' | 'listening' | 'found';
  /** The command line of the listening run (for the commands bar). */
  cmd?: string;
  /** Which kind answered first, while its ids are still being read. */
  seen?: string;
  error?: Ev;
}

/** L12: an import of a backup somebody else made. */
export interface ImportState {
  source?: string;
  /** The board it is of (its whole key: never drawn). */
  boardKey?: string;
  box?: string;
  boardLabel?: string;
}

export interface App {
  library?: LibraryState;
  libSetup: LibSetup;
  listen: Listen;
  /** The board `identify` found (CM4: with a 30-minute token). */
  ident?: Identity;
  /** The optional name for a new board (L03b); names given before are in `boardNames`. */
  nick: string;
  boardNames: Record<string, string>;
  /** The name on the network each board was last given: suggested again when the same board is written. */
  boardHostnames: Record<string, string>;
  /** The Advanced sheet (L08) is open. */
  advancedOpen: boolean;
  /** The home Wi-Fi password is shown in the clear (Advanced). */
  showHomePassword: boolean;
  /** The pad photos ("Show me") over the Connect screen. */
  showMe?: 'cm4' | 'rk';
  /** The "More..." menu on the Identified screen. */
  moreOpen: boolean;
  /** The red case was learned from the command line (`no_way_back_to_factory`). */
  noWay: boolean;
  /** "I have a backup of this box made by an earlier version...": the panel and what was typed. */
  linkOpen: boolean;
  link: { backup?: string; code: string; error?: string };
  /** What "Identified" goes on with: install a system or go back to the factory system. */
  intent: 'install' | 'factory';
  /** The board a library "Put back" is for: the connected box must be this one. */
  wantBoard?: string;
  /** "Put back" of a copy that is not the factory system: its folder in the library. */
  putFolder?: string;
  import: ImportState;
  old?: { path: string; backups: number; fingerprints: number; releases: number };
  /** The page is on the Raspberry Pi path (no library). */
  sd: boolean;
  /** The optional backup of the card (Raspberry Pi path): `on` is the person's choice (undefined: the default, on when the card holds something and there is somewhere to keep it); `folder` is where, when there is no library. */
  sdBackup: { on?: boolean; folder?: string };
  screen: ScreenId;
  hist: ScreenId[];
  boxes: BoxInfo[];
  /** `signed` when the command line has a signing key built in, else `unsigned_build` (nothing is signature-checked). */
  signing?: string;
  box?: BoxId;
  action?: Action;
  chosen?: Chosen;
  releases: { state: 'idle' | 'loading' | 'ready'; list: Release[]; errors: { system: string; code: string; message: string }[] };
  /** The systems whose "Older versions" are open on the system screen. */
  olderOpen: string[];
  /** The release the system screen has chosen for the person to download or use; nothing is downloaded until they say so. */
  preselected?: string;
  settings: Settings;
  showProblems: boolean;
  acks: Record<string, boolean>;
  typed: string;
  run?: Run;
  runId?: string;
  settingsFile?: string;
  disks: { state: 'idle' | 'loading' | 'ready'; list: DiskRow[]; error?: string; /** This box's smallest and largest disk, as `disks` says. */ min?: number; max?: number; /** The smallest size as sold ("32 GB"), which `min` sits a little under. */ minLabel?: number };
  /** The fold of the disks that are not offered is open. */
  disksFold: boolean;
  disk?: string;
  fingerprints: FolderRow[];
  folder?: string;
  folderOk?: { ok: boolean; message: string; checking?: boolean };
  /** The boot-files folder the person chose (a path only; the window never reads it). */
  cm4: { bootFiles?: string };
  /** The check that the elevated copy can read the drive the files are on. */
  /** The boot-files folder (or '' for the default one) that was checked in this session: the check is not repeated. */
  bootOkFor?: string;
  access?: { state: 'idle' | 'checking' | 'ok' | 'blocked'; paths: string[]; error?: string; fix?: string; elevated?: boolean };
  done: { lookup: 'idle' | 'searching' | 'found' | 'notfound'; ip?: string; seconds?: number; name?: string };
  tries: number;
  showCmd: boolean;
  info?: HomeInfo;
  fatal?: string;
  /** Test mode: draw the mockup's fake title bar and fix the size. */
  chrome: boolean;
  theme?: 'day' | 'night';
  busy?: string;
  /** What the expert box-identity confirmation says when it is not complete. */
  wbNote?: string;
  /** The last backup folder seen in a run (for 08c). */
  lastBackup?: string;
  now: number;
  /** Test mode: the pause and times are not advanced by the clock. */
  frozen: boolean;
}
