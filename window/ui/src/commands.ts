// The command lines the window runs. Each screen maps to one command (docs/design/window.md, section 3).
// The settings file is a private temporary file; its path is only ever an argument.

import type { BoxId } from './model.ts';
import { redact } from './library.ts';

export interface Env {
  /** `--sim-disks x.json` and the like, for tests: replaces the real-hardware flags. */
  simArgs?: string[];
  backups: string;
  releases: string;
  /** A boot-files folder the person chose (`--boot-files`); empty: where `boot-files` puts them. */
  bootFiles?: string;
  /** The library folder (`--library`). Every USB-box command carries it; the SD-card path never does. */
  library?: string;
}

const NEEDS: Record<string, { usb: boolean; disks: boolean }> = {
  'asiair-plus-cm4': { usb: true, disks: true },
  'touptek-stellavita-cm4': { usb: true, disks: true },
  'asiair-plus-rk3568': { usb: true, disks: false },
  'raspberry-pi': { usb: false, disks: true },
};

/** Global flags for a command that talks to the box. `elevate` only for the ones that open a disk. */
export function globals(box: BoxId, env: Env, elevate: boolean): string[] {
  const g = ['--json', '--box', box];
  if (env.simArgs) return [...g, ...env.simArgs];
  const n = NEEDS[box] ?? { usb: false, disks: false };
  if (n.usb) g.push('--real-usb');
  if ((box === 'asiair-plus-cm4' || box === 'touptek-stellavita-cm4') && env.bootFiles) g.push('--boot-files', env.bootFiles);
  if (n.disks) g.push('--real-disks');
  if (elevate && n.disks) g.push('--elevate');
  return g;
}

/** `install-usb-driver` (Windows): fetches Raspberry Pi's driver installer, checks its SHA-256 and runs it (Windows shows its own prompt). */
export const installUsbDriverArgs = (env: Env): string[] => ['--json', ...libFlag(env), 'install-usb-driver'];

/** `boot-files`: fetches (and checks by SHA-256) what the CM4's USB boot step needs; nothing is downloaded when it is already there. */
export const bootFilesArgs = (env: Env): string[] => ['--json', ...libFlag(env), 'boot-files', ...(env.bootFiles ? ['--dir', env.bootFiles] : [])];
/** With the library's releases folder the list says which are already downloaded, also offline. */
export const releasesArgs = (box: BoxId, env?: Env): string[] => ['--json', '--box', box, 'releases', ...(env ? ['--dir', env.releases] : [])];
export const downloadArgs = (box: BoxId, id: string, env: Env): string[] => ['--json', '--box', box, 'download', id, '--dir', env.releases];
export const planOfflineArgs = (box: BoxId, path: string): string[] => ['--json', '--box', box, 'plan', '--offline', path];
export const hashArgs = (): string[] => ['--json', 'hash-password'];
export const boxesArgs = (): string[] => ['--json', 'boxes'];
export const disksArgs = (box: BoxId, env: Env): string[] => [...globals(box, env, false), 'disks'];
export const verifyArgs = (box: BoxId, path: string): string[] => ['--json', '--box', box, 'verify', path];

/** What the person chose beyond the defaults of a CM4 install. */
export interface Cm4Opts {
  /** `new`: a backup is made in this run (`--backup-to`, with the 10 s pause); `existing`: a folder made earlier (`--backup`). */
  backup?: { mode: 'new' | 'existing'; folder?: string };
  /** A stock backup folder the USB 3 firmware is taken from (`--firmware-from`): its path, never its contents. */
  firmwareFrom?: string;
  /** Where a new backup is made (`--backup-to <folder>`). */
  backupTo?: string;
}

const fwArgs = (firmwareFrom?: string): string[] => (firmwareFrom ? ['--firmware-from', firmwareFrom] : []);

export function installCm4(box: BoxId, bundle: string, settings: string, env: Env, opts: Cm4Opts = {}): string[] {
  const b = opts.backup?.mode === 'existing' && opts.backup.folder ? ['--backup', opts.backup.folder] : ['--backup-to', opts.backupTo ?? env.backups];
  return [...globals(box, env, true), 'flash', bundle, ...b, '--settings', settings, '--i-understand-disk-erased', ...fwArgs(opts.firmwareFrom)];
}

/** `verify`: reads the disk back and compares it with the bundle and the seed, then ejects. Writes nothing. A Raspberry Pi names its disk; the CM4 may leave it out (the module's disk after its rpiboot step). */
export function verifyDiskArgs(box: BoxId, bundle: string, disk: string | undefined, settings: string, env: Env): string[] {
  const d = disk ? ['--disk', disk] : ['--on-disk'];
  return [...globals(box, env, true), 'verify', bundle, ...d, '--settings', settings];
}

/** Can the elevated copy read these files and folders? (The first thing to check before a run from an external drive.) */
export const checkAccessArgs = (paths: string[], env: Env, elevate: boolean): string[] => ['--json', ...(elevate && !env.simArgs ? ['--elevate'] : []), 'check-access', ...paths];

/** D14: the very explicit override. The code is the 8 hex digits the person typed. */
export function installOverride(box: BoxId, bundle: string, backup: string, settings: string, code: string, env: Env, firmwareFrom?: string): string[] {
  return [...globals(box, env, true), 'flash', bundle, '--backup', backup, '--settings', settings, '--i-understand-disk-erased', '--i-understand-backup-unexpected', '--confirm-unexpected', code, ...fwArgs(firmwareFrom)];
}

/** The expert override of the box identity check: the long flag and the backup's code. Never combined with the ordinary override. */
export const WRONG_BOX_FLAG = '--i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead';
export function installWrongBox(box: BoxId, bundle: string, backup: string, settings: string, code: string, env: Env, firmwareFrom?: string): string[] {
  return [...globals(box, env, true), 'flash', bundle, '--backup', backup, '--settings', settings, '--i-understand-disk-erased', WRONG_BOX_FLAG, '--confirm-unexpected', code, ...fwArgs(firmwareFrom)];
}

export const backupOnly = (box: BoxId, env: Env, to?: string): string[] => [...globals(box, env, true), 'backup', '--out', to ?? env.backups];
export const restoreArgs = (box: BoxId, folder: string, env: Env): string[] => [...globals(box, env, true), 'restore', folder, '--i-understand-disk-erased'];
export const planRk = (box: BoxId, bundle: string, settings: string, env: Env): string[] => [...globals(box, env, false), 'plan', bundle, '--settings', settings];
export const flashRk = (box: BoxId, bundle: string, settings: string, env: Env): string[] => [...globals(box, env, false), 'flash', bundle, '--settings', settings, '--i-understand-no-way-back'];
/** Where the optional backup of a card goes: the library (`--library` with `--backup-card`) or a folder (`--backup-to`). */
export type PiBackup = { library: string } | { folder: string };
export function flashPi(box: BoxId, bundle: string, disk: string, settings: string, env: Env, backup?: PiBackup): string[] {
  const lib = backup && 'library' in backup ? ['--library', backup.library] : [];
  const bk = !backup ? [] : 'library' in backup ? ['--backup-card'] : ['--backup-to', backup.folder];
  return [...globals(box, env, true), ...lib, 'flash', bundle, '--disk', disk, '--settings', settings, '--i-understand-disk-erased', ...bk];
}
export const fingerprintArgs = (box: BoxId, env: Env): string[] => [...globals(box, env, false), 'fingerprint'];
export const rescueLoaderArgs = (): string[] => ['--json', 'rescue-loader'];
export const rescueArgs = (box: BoxId, folder: string, env: Env): string[] => [...globals(box, env, false), 'rescue', '--fingerprint', folder, '--i-understand-rescue'];

/** How a command is shown in the RUNS bar: the program name, quoted arguments, the settings path abbreviated. */
export function showCommand(argv: string[], home?: string): string {
  const q = (a: string): string => {
    let s = redact(a);
    if (/skyctl-imager-settings-[^/\\]+[/\\]settings\.json$/.test(s)) s = '<tmp>/settings.json';
    else if (home && s.startsWith(home)) s = '~' + s.slice(home.length);
    return /^[\w@%+=:,./~<>-]+$/.test(s) ? s : JSON.stringify(s);
  };
  return ['skyctl-imager', ...argv.map(q)].join(' ');
}

/** Write again after a failed write (gap 8): the backup of this run is used, no new one is made. */
export function installWithBackup(box: BoxId, bundle: string, backup: string, settings: string, env: Env, firmwareFrom?: string): string[] {
  return [...globals(box, env, true), 'flash', bundle, '--backup', backup, '--settings', settings, '--i-understand-disk-erased', ...fwArgs(firmwareFrom)];
}

// ------------------------------------------------------------------ the library (docs/design/library.md 7)

export const libFlag = (env: Env): string[] => (env.library ? ['--library', env.library] : []);

/** `identify`: detect the board first. Reads only; the CM4's run leaves a 30-minute token. */
export const identifyArgs = (box: BoxId, env: Env): string[] => [...globals(box, env, false), ...(env.simArgs?.includes('--wait') ? [] : ['--wait', '600']), ...libFlag(env), 'identify'];

export const libraryInitArgs = (dir: string): string[] => ['--json', 'library', 'init', dir];
export const libraryWhereArgs = (dir: string): string[] => ['--json', '--library', dir, 'library', 'where'];
export const libraryListArgs = (dir: string): string[] => ['--json', '--library', dir, 'library', 'list'];
export const libraryShowArgs = (dir: string, key: string): string[] => ['--json', '--library', dir, 'library', 'show', key];
export const libraryCheckArgs = (dir: string, key?: string): string[] => ['--json', '--library', dir, 'library', 'check', ...(key ? [key] : [])];
export const libraryAdoptArgs = (dir: string, from?: string): string[] => ['--json', '--library', dir, 'library', 'adopt', ...(from ? [from] : [])];
export const libraryBindArgs = (dir: string, backup: string, key: string, code: string): string[] => ['--json', '--library', dir, 'library', 'bind', backup, '--board', key, '--confirm', code];
/** A backup somebody else made. `--board` is the board it is of; without it the import waits under "Not linked yet". */
export const libraryImportArgs = (dir: string, box: BoxId, source: string, key?: string): string[] => ['--json', '--box', box, '--library', dir, 'library', 'import', source, ...(key ? ['--board', key] : [])];

export interface LibFlash {
  /** `--identified`: the CM4's token from `identify`. */
  token?: string;
  /** `--i-understand-no-way-back-to-factory`: the person ticked the red box. */
  noWayBack?: boolean;
}

/** The install of the main path: the library decides the backup and the firmware, the box was identified a moment ago. */
export function flashLibrary(box: BoxId, bundle: string, settings: string, env: Env, o: LibFlash = {}): string[] {
  return [
    ...globals(box, env, true), ...libFlag(env), 'flash', bundle,
    ...(o.token ? ['--identified', o.token] : []),
    '--settings', settings, '--i-understand-disk-erased',
    ...(o.noWayBack ? ['--i-understand-no-way-back-to-factory'] : []),
  ];
}

/** Back to the factory system: the board's newest checked factory system backup, refused on any other board. */
export function restoreStock(box: BoxId, key: string, env: Env, token?: string): string[] {
  return [...globals(box, env, true), ...libFlag(env), 'restore', '--board', key, '--stock', ...(token ? ['--identified', token] : []), '--i-understand-disk-erased'];
}

/** Put any other backup of the library back: by its folder (a board's backups sit under boards/<key with : as ->/backups/<id>). */
export function restoreFolder(box: BoxId, folder: string, env: Env): string[] {
  return [...globals(box, env, true), ...libFlag(env), 'restore', folder, '--i-understand-disk-erased'];
}

export const libBackupFolder = (lib: string, key: string, id: string): string => `${lib.replace(/[\\/]+$/, '')}/boards/${key.replace(/:/g, '-')}/backups/${id}`;

/** "Back up only" with a library: the copy goes into it, per board. */
export const backupLibrary = (box: BoxId, env: Env): string[] => [...globals(box, env, true), ...libFlag(env), 'backup'];
