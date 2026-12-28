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
