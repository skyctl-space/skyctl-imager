// The contract with the real command line: every command line the window builds must parse with the
// real `skyctl-imager` (its hidden `--check-args`: parse and exit 0, run nothing). A bare `--wait`
// or a flag the program does not know fails here, not on the person's first run.
// Needs the built program: SKYCTL_IMAGER_CLI, else ../target/{debug,release}/skyctl-imager.
// In CI (CI=true) a missing program is a failure; on a laptop the test says it is skipped.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import * as C from '../src/commands.ts';
import type { BoxId } from '../src/model.ts';

const here = new URL('.', import.meta.url).pathname;
const exe = process.platform === 'win32' ? 'skyctl-imager.exe' : 'skyctl-imager';
const cli = [process.env.SKYCTL_IMAGER_CLI, resolve(here, '../../../target/debug', exe), resolve(here, '../../../target/release', exe), resolve(here, '../../../target/cli/debug', exe)]
  .filter((p): p is string => !!p)
  .find((p) => existsSync(p));
const ci = process.env.CI === 'true' || process.env.CI === '1';
const skip = !cli && !ci ? 'the real command line is not built (cargo build -p skyctl-imager-cli, or set SKYCTL_IMAGER_CLI)' : false;

function parses(argv: string[]): { ok: boolean; err: string } {
  assert.ok(cli, 'the real command line must be built in CI: set SKYCTL_IMAGER_CLI');
  const r = spawnSync(cli, ['--check-args', ...argv], { encoding: 'utf8' });
  return { ok: r.status === 0, err: r.stderr || String(r.error ?? '') };
}

const BOXES: BoxId[] = ['asiair-plus-cm4', 'asiair-plus-rk3568', 'raspberry-pi'];
const envs: Record<string, C.Env> = {
  real: { backups: '/b', releases: '/r', library: '/Volumes/Astro Backups/SkyCtl Library' },
  nolib: { backups: '/b', releases: '/r' },
  sim: { backups: '/b', releases: '/r', library: '/lib', simArgs: ['--sim-disks', '/s.json', '--wait', '3'] },
  boot: { backups: '/b', releases: '/r', library: '/lib', bootFiles: '/boot files' },
};
const S = '/tmp/skyctl-imager-settings-1/settings.json';

function lines(): Array<[string, string[]]> {
  const out: Array<[string, string[]]> = [];
  const add = (name: string, argv: string[]) => out.push([name, argv]);
  for (const [en, env] of Object.entries(envs)) {
    for (const box of BOXES) {
      const n = (s: string) => `${s} ${box} ${en}`;
      add(n('identify'), C.identifyArgs(box, env));
      add(n('disks'), C.disksArgs(box, env));
      add(n('fingerprint'), C.fingerprintArgs(box, env));
      add(n('planRk'), C.planRk(box, '/x.tar', S, env));
      add(n('flashRk'), C.flashRk(box, '/x.tar', S, env));
      add(n('flashPi'), C.flashPi(box, '/x.tar', '/dev/disk4', S, env));
      add(n('flashPi backup library'), C.flashPi(box, '/x.tar', '/dev/disk4', S, env, { library: '/lib' }));
      add(n('flashPi backup folder'), C.flashPi(box, '/x.tar', '/dev/disk4', S, env, { folder: '/b/cards' }));
      add(n('rescue'), C.rescueArgs(box, '/fp', env));
      add(n('backupOnly'), C.backupOnly(box, env));
      add(n('backupOnly to'), C.backupOnly(box, env, '/b2'));
      add(n('restore'), C.restoreArgs(box, '/b/folder', env));
      add(n('flashLibrary'), C.flashLibrary(box, '/x.tar', S, env));
      add(n('flashLibrary token'), C.flashLibrary(box, '/x.tar', S, env, { token: 'abcdef0123456789abcdef01' }));
      add(n('flashLibrary noWayBack'), C.flashLibrary(box, '/x.tar', S, env, { token: 'abcdef0123456789abcdef01', noWayBack: true }));
      add(n('restoreStock'), C.restoreStock(box, 'cm4:serial:00000000e2a691d2', env));
      add(n('restoreStock token'), C.restoreStock(box, 'cm4:serial:00000000e2a691d2', env, 'abcdef0123456789abcdef01'));
      add(n('restoreFolder'), C.restoreFolder(box, '/lib/boards/cm4-serial-1/backups/x', env));
      add(n('backupLibrary'), C.backupLibrary(box, env));
      add(n('verifyDisk'), C.verifyDiskArgs(box, '/x.tar', '/dev/disk4', S, env));
      add(n('verifyDisk on-disk'), C.verifyDiskArgs(box, '/x.tar', undefined, S, env));
      add(n('installCm4'), C.installCm4(box, '/x.tar', S, env));
      add(n('installCm4 existing'), C.installCm4(box, '/x.tar', S, env, { backup: { mode: 'existing', folder: '/b/old' }, firmwareFrom: '/b/fw' }));
      add(n('installCm4 new'), C.installCm4(box, '/x.tar', S, env, { backup: { mode: 'new' }, backupTo: '/b/new' }));
      add(n('installOverride'), C.installOverride(box, '/x.tar', '/b/old', S, 'ab12cd34', env, '/b/fw'));
      add(n('installWithBackup'), C.installWithBackup(box, '/x.tar', '/b/old', S, env, '/b/fw'));
      add(n('libraryImport'), C.libraryImportArgs('/lib', box, '/some/backup', 'cm4:serial:00000000e2a691d2'));
      add(n('libraryImport unlinked'), C.libraryImportArgs('/lib', box, '/some/backup'));
      add(n('releases'), C.releasesArgs(box));
      add(n('releases dir'), C.releasesArgs(box, env));
      add(n('download'), C.downloadArgs(box, 'v1.0.0', env));
      add(n('planOffline'), C.planOfflineArgs(box, '/x.tar'));
      add(n('verify'), C.verifyArgs(box, '/x.tar'));
    }
    add(`bootFiles ${en}`, C.bootFilesArgs(env));
    add(`checkAccess ${en}`, C.checkAccessArgs(['/a b', '/c'], env, true));
    add(`checkAccess plain ${en}`, C.checkAccessArgs(['/a'], env, false));
  }
  add('hash', C.hashArgs());
  add('boxes', C.boxesArgs());
  add('rescueLoader', C.rescueLoaderArgs());
  add('libraryInit', C.libraryInitArgs('/lib'));
  add('libraryWhere', C.libraryWhereArgs('/lib'));
  add('libraryList', C.libraryListArgs('/lib'));
  add('libraryShow', C.libraryShowArgs('/lib', 'cm4:serial:00000000e2a691d2'));
  add('libraryCheck', C.libraryCheckArgs('/lib'));
  add('libraryCheck key', C.libraryCheckArgs('/lib', 'cm4:serial:00000000e2a691d2'));
  add('libraryAdopt', C.libraryAdoptArgs('/lib'));
  add('libraryAdopt from', C.libraryAdoptArgs('/lib', '/old/backups'));
  add('libraryBind', C.libraryBindArgs('/lib', '/b/x', 'cm4:serial:00000000e2a691d2', 'ab12cd34'));
  return out;
}

test('every command line the window builds parses with the real command line', { skip }, () => {
  const bad: string[] = [];
  for (const [name, argv] of lines()) {
    const r = parses(argv);
    if (!r.ok) bad.push(`${name}: ${argv.join(' ')}\n    ${r.err.trim().split('\n')[0]}`);
  }
  assert.deepEqual(bad, [], `the real command line refuses:\n${bad.join('\n')}`);
});

test('the check does fail: a bare --wait, an unknown flag, an unknown command', { skip }, () => {
  assert.equal(parses(['--json', '--wait', 'identify']).ok, false, 'a bare --wait takes the next word as its seconds');
  assert.equal(parses(['--json', '--wait']).ok, false);
  assert.equal(parses(['--json', '--no-such-flag', 'identify']).ok, false);
  assert.equal(parses(['--json', 'no-such-command']).ok, false);
  assert.equal(parses(['--json', '--wait', '600', 'identify']).ok, true);
});
