import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as C from '../src/commands.ts';
import { parseLine } from '../src/bridge.ts';

const env: C.Env = { backups: '/b', releases: '/r' };

test('the CM4 install is one run with the gate inside and asks for rights once', () => {
  const a = C.installCm4('asiair-plus-cm4', '/r/x.tar', '/tmp/skyctl-imager-settings-1/settings.json', env);
  assert.deepEqual(a.slice(0, 7), ['--json', '--box', 'asiair-plus-cm4', '--real-usb', '--real-disks', '--elevate', 'flash']);
  assert.ok(a.includes('--backup-to') && a.includes('--i-understand-disk-erased'));
  assert.ok(!a.includes('--i-understand-backup-unexpected'));
});

test('the RK3568 never gets disk flags or --elevate, and flash carries the no-way-back flag', () => {
  const p = C.planRk('asiair-plus-rk3568', '/x.tar', '/s.json', env);
  assert.deepEqual(p, ['--json', '--box', 'asiair-plus-rk3568', '--real-usb', 'plan', '/x.tar', '--settings', '/s.json']);
  assert.ok(C.flashRk('asiair-plus-rk3568', '/x.tar', '/s.json', env).includes('--i-understand-no-way-back'));
});

test('a Raspberry Pi names its disk exactly and needs no USB flag', () => {
  const a = C.flashPi('raspberry-pi', '/x.tar', '/dev/disk4', '/s.json', env);
  assert.ok(!a.includes('--real-usb'));
  assert.deepEqual(a.slice(a.indexOf('--disk'), a.indexOf('--disk') + 2), ['--disk', '/dev/disk4']);
  assert.ok(!C.disksArgs('raspberry-pi', env).includes('--elevate'), 'listing the disks needs no rights');
});

test('the override passes the backup, both flags and the typed code', () => {
  const a = C.installOverride('asiair-plus-cm4', '/x.tar', '/b/run', '/s.json', '7c41e0a9', env);
  assert.ok(a.includes('--backup') && !a.includes('--backup-to'));
  assert.deepEqual(a.slice(-4), ['--i-understand-disk-erased', '--i-understand-backup-unexpected', '--confirm-unexpected', '7c41e0a9']);
  assert.equal(a[a.indexOf('--confirm-unexpected') + 1], '7c41e0a9');
});

test('test mode replaces the hardware flags with the simulator arguments', () => {
  const a = C.installCm4('asiair-plus-cm4', '/x.tar', '/s.json', { ...env, simArgs: ['--sim-disks', '/d.json'] });
  assert.ok(!a.includes('--real-usb') && !a.includes('--elevate'));
  assert.ok(a.includes('--sim-disks'));
});

test('releases, download and the offline plan use the box and the folders', () => {
  assert.deepEqual(C.releasesArgs('asiair-plus-cm4'), ['--json', '--box', 'asiair-plus-cm4', 'releases']);
  assert.deepEqual(C.downloadArgs('asiair-plus-cm4', 'skyctl-os-1.0', env).slice(-4), ['download', 'skyctl-os-1.0', '--dir', '/r']);
  assert.ok(C.planOfflineArgs('asiair-plus-cm4', '/x.tar').includes('--offline'));
});

test('the RUNS bar hides the private settings path and shortens the home folder', () => {
  const s = C.showCommand(['--settings', '/var/folders/x/skyctl-imager-settings-123-4f/settings.json', '--backup-to', '/Users/me/Documents/SkyCtl Imager/Backups'], '/Users/me/Documents/SkyCtl Imager');
  assert.ok(s.includes('<tmp>/settings.json'));
  assert.ok(s.includes(' ~/Backups'));
  assert.ok(s.startsWith('skyctl-imager '));
});

test('a line that is not an event is shown, never parsed', () => {
  assert.deepEqual(parseLine('{"event":"info","code":"a","message":"m"}'), { event: 'info', code: 'a', message: 'm' });
  const raw = parseLine('Segmentation fault');
  assert.equal(raw.event, 'info');
  assert.equal(raw.code, 'raw');
  assert.equal(parseLine('{"no":"event"}').code, 'raw');
});

test('a CM4 install can use an existing backup and the firmware of a stock backup folder', () => {
  const a = C.installCm4('asiair-plus-cm4', '/x.tar', '/s.json', env, { backup: { mode: 'existing', folder: '/Volumes/D/nb-before' }, firmwareFrom: '/Volumes/D/backup-stock/asiair-plus-cm4-1' });
  assert.ok(a.includes('--backup') && !a.includes('--backup-to'));
  assert.equal(a[a.indexOf('--backup') + 1], '/Volumes/D/nb-before');
  assert.equal(a[a.indexOf('--firmware-from') + 1], '/Volumes/D/backup-stock/asiair-plus-cm4-1');
  // A new backup in this run keeps the pause (the default) and still takes the firmware from the stock folder.
  const b = C.installCm4('asiair-plus-cm4', '/x.tar', '/s.json', env, { backup: { mode: 'new' }, firmwareFrom: '/f' });
  assert.ok(b.includes('--backup-to') && !b.includes('--gate-pause') && b.includes('--firmware-from'));
  // "existing" with no folder chosen never becomes a bare --backup.
  assert.ok(C.installCm4('asiair-plus-cm4', '/x.tar', '/s.json', env, { backup: { mode: 'existing' } }).includes('--backup-to'));
  // Writing again with the run's own backup keeps the firmware folder.
  assert.ok(C.installWithBackup('asiair-plus-cm4', '/x.tar', '/b/run', '/s.json', env, '/f').includes('--firmware-from'));
  assert.ok(!C.installWithBackup('asiair-plus-cm4', '/x.tar', '/b/run', '/s.json', env).includes('--firmware-from'));
});

test('verify reads the disk only: no erase flag, no backup, the CM4 may leave the disk out', () => {
  const cm4 = C.verifyDiskArgs('asiair-plus-cm4', '/x.tar', undefined, '/s.json', env);
  assert.deepEqual(cm4.slice(cm4.indexOf('verify')), ['verify', '/x.tar', '--on-disk', '--settings', '/s.json']);
  assert.ok(cm4.includes('--elevate') && !cm4.includes('--i-understand-disk-erased'));
  const pi = C.verifyDiskArgs('raspberry-pi', '/x.tar', '/dev/disk4', '/s.json', env);
  assert.deepEqual(pi.slice(pi.indexOf('verify'), pi.indexOf('verify') + 4), ['verify', '/x.tar', '--disk', '/dev/disk4']);
});

test('the access check runs elevated, except against simulators', () => {
  assert.deepEqual(C.checkAccessArgs(['/Volumes/D/a'], env, true), ['--json', '--elevate', 'check-access', '/Volumes/D/a']);
  assert.ok(!C.checkAccessArgs(['/x'], { ...env, simArgs: ['--sim-disks', 'd'] }, true).includes('--elevate'));
});

test('boot files: fetched by their own command, and a chosen folder is passed to the CM4 run and to the fetch', () => {
  assert.deepEqual(C.bootFilesArgs(env), ['--json', 'boot-files']);
  assert.deepEqual(C.bootFilesArgs({ ...env, bootFiles: '/Volumes/D/bf' }), ['--json', 'boot-files', '--dir', '/Volumes/D/bf']);
  assert.ok(C.globals('asiair-plus-cm4', { ...env, bootFiles: '/Volumes/D/bf' }, true).join(' ').includes('--boot-files /Volumes/D/bf'));
  assert.ok(!C.globals('raspberry-pi', { ...env, bootFiles: '/Volumes/D/bf' }, true).includes('--boot-files'));
});

test('identify gives --wait its number of seconds (the CLI refuses a bare --wait)', () => {
  for (const box of ['asiair-plus-cm4', 'asiair-plus-rk3568'] as const) {
    const a = C.identifyArgs(box, { ...env, library: '/lib' });
    const i = a.indexOf('--wait');
    assert.ok(i >= 0 && /^\d+$/.test(a[i + 1] ?? ''), `--wait needs seconds: ${a.join(' ')}`);
    assert.equal(a[a.length - 1], 'identify');
  }
});

test('the expert wrong-box override is its own flag with the code, never the ordinary override', () => {
  const a = C.installWrongBox('touptek-stellavita-cm4', '/x.tar', '/b/run', '/s.json', '7c41e0a9', env);
  assert.ok(a.includes(C.WRONG_BOX_FLAG) && !a.includes('--i-understand-backup-unexpected'));
  assert.equal(C.WRONG_BOX_FLAG, '--i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead');
  assert.equal(a[a.indexOf('--confirm-unexpected') + 1], '7c41e0a9');
  assert.ok(a.includes('--real-usb') && a.includes('--real-disks'), 'the StellaVita is written like the CM4');
});

test('the optional backup of a card: into the library, into a folder, or not at all', () => {
  const none = C.flashPi('raspberry-pi', '/x.tar', '/dev/disk4', '/s.json', env);
  assert.ok(!none.includes('--backup-card') && !none.includes('--backup-to') && !none.includes('--library'));
  const lib = C.flashPi('raspberry-pi', '/x.tar', '/dev/disk4', '/s.json', env, { library: '/lib' });
  assert.deepEqual(lib.slice(lib.indexOf('--library'), lib.indexOf('--library') + 3), ['--library', '/lib', 'flash']);
  assert.equal(lib.at(-1), '--backup-card');
  const dir = C.flashPi('raspberry-pi', '/x.tar', '/dev/disk4', '/s.json', env, { folder: '/b/cards' });
  assert.deepEqual(dir.slice(-2), ['--backup-to', '/b/cards']);
  assert.ok(!dir.includes('--library'));
});
