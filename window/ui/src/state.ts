import type { Action, BoxId, Chosen, Release, Run, Settings } from './model.ts';

export type ScreenId = 'box' | 'action' | 'system' | 'settings' | 'confirm' | 'prepare' | 'run' | 'dlmode' | 'nowayback' | 'disks' | 'choose-backup' | 'rescue-fp' | 'ack-rescue' | 'access';

export interface BoxInfo {
  id: string;
  name: string;
  supported: boolean;
  detail?: string;
}

export interface DiskRow {
  id: string;
  model: string;
  size_bytes: number;
  bus: string;
  eligible: boolean;
  reasons: string[];
  volumes: string[];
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
}

export type SettingsTab = 'General' | 'Login' | 'Wi-Fi hotspot' | 'Advanced';

export interface App {
  screen: ScreenId;
  hist: ScreenId[];
  boxes: BoxInfo[];
  box?: BoxId;
  action?: Action;
  chosen?: Chosen;
  releases: { state: 'idle' | 'loading' | 'ready'; list: Release[]; errors: { system: string; code: string; message: string }[] };
  showAllReleases: boolean;
  settings: Settings;
  tab: SettingsTab;
  tabsSeen: SettingsTab[];
  showProblems: boolean;
  acks: Record<string, boolean>;
  typed: string;
  run?: Run;
  runId?: string;
  settingsFile?: string;
  disks: { state: 'idle' | 'loading' | 'ready'; list: DiskRow[]; error?: string };
  disk?: string;
  backups: FolderRow[];
  fingerprints: FolderRow[];
  folder?: string;
  folderOk?: { ok: boolean; message: string; checking?: boolean };
  /** CM4 install choices. `firmwareFrom` is a folder path, remembered; its contents are never read by the window. */
  cm4: { backupMode: 'new' | 'existing'; existingBackup?: string; firmwareFrom?: string; /** Where a new backup goes: chosen by the person, remembered as a path, never defaulted to Documents. */ backupTo?: string; /** A boot-files folder the person chose; remembered as a path. */ bootFiles?: string };
  /** The check that the elevated copy can read the drive the files are on. */
  /** The boot-files folder (or '' for the default one) that was checked in this session: the check is not repeated. */
  bootOkFor?: string;
  access?: { state: 'idle' | 'checking' | 'ok' | 'blocked'; paths: string[]; error?: string; fix?: string; elevated?: boolean };
  override: { open: boolean; ticks: boolean[]; code: string };
  done: { lookup: 'idle' | 'searching' | 'found' | 'notfound'; ip?: string; seconds?: number; name?: string };
  tries: number;
  showCmd: boolean;
  info?: HomeInfo;
  fatal?: string;
  /** Test mode: draw the mockup's fake title bar and fix the size. */
  chrome: boolean;
  theme?: 'day' | 'night';
  busy?: string;
  /** The last backup folder seen in a run (for 08c). */
  lastBackup?: string;
  now: number;
  /** Test mode: the pause and times are not advanced by the clock. */
  frozen: boolean;
}
