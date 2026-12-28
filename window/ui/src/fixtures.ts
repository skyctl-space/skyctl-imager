// Test mode (`?screen=<id>`): the app in the state of each mockup, with no command line behind
// it, so every screen can be drawn and compared with docs/mockups/window-2026-12-28.

import { makeApp } from './app.ts';
import { type Chosen, type Ev, newRun, reduceEvent, type Run } from './model.ts';
import type { App } from './state.ts';

const T0 = 1_800_000_000_000;

const BOXES = [
  { id: 'asiair-plus-rk3568', name: 'ASIAIR Plus (RK3568)', supported: true },
  { id: 'asiair-plus-cm4', name: 'ASIAIR Plus (CM4)', supported: true },
  { id: 'raspberry-pi', name: 'Raspberry Pi 4 / 5', supported: true },
  { id: 'touptek-stellavita', name: 'ToupTek StellaVita', supported: false },
  { id: 'asiair-pro', name: 'ASIAIR Pro', supported: false },
];

const KEY = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExampleQk2f astro@laptop';

function run(argv: string[], events: [number, Ev][], now: number): Run {
  const r = newRun(argv, T0);
  for (const [t, e] of events) reduceEvent(r, e, T0 + t * 1000);
  void now;
  return r;
}

const prog = (phase: string, done: number, total: number, bps: number): Ev => ({ event: 'progress', phase, done_bytes: done, total_bytes: total, bytes_per_sec: bps });

export function fixture(a: App, id: string): void {
  const f = makeApp();
  Object.assign(a, f, { chrome: a.chrome, theme: a.theme, showCmd: a.showCmd, frozen: true });
  const cm4 = !/^(02b|04e|05c|10|15)/.test(id) && !/^(05d|14b)/.test(id);
  a.boxes = BOXES;
  a.box = /^(02b|04e|05c|10|15)/.test(id) ? 'asiair-plus-rk3568' : /^(05d|14b)/.test(id) ? 'raspberry-pi' : id.startsWith('01') ? undefined : 'asiair-plus-cm4';
  if (id.startsWith('01')) a.box = 'asiair-plus-cm4';
  a.action = id.startsWith('01') ? undefined : id.startsWith('16') ? 'restore' : id.startsWith('15') ? 'rescue' : 'install';
  a.now = T0 + 120_000;
  a.info = { app_home: '/Users/astro/Documents/SkyCtl Imager', backups: '/Users/astro/Documents/SkyCtl Imager/Backups', fingerprints: '', releases: '', ssh_keys: [], cli_path: '', cli_version: '0.1.0', cli_error: null, window_version: '0.1.0', os: 'macos', sim_args: null, remembered: {} };
  const chosen: Chosen = { source: 'release', state: 'ready', title: 'SkyCtl 1.0 on Nightbase 2027.01', version: '', kind: 'skyctl', imageBytes: 6.5e9, path: '/Users/astro/Documents/SkyCtl Imager/Releases/skyctl-os-1.0.tar' };
  a.settings = {
    ...a.settings, hostname: a.box === 'raspberry-pi' ? 'pi-7f3a' : a.box === 'asiair-plus-rk3568' ? 'asiair-rk-7f3a' : 'asiair-cm4-7f3a', hostnameSuggested: true, timezone: 'America/Denver', password: 'correct horse', sshKeys: [{ key: KEY, label: 'Found in ~/.ssh/id_ed25519.pub on this computer', on: true }],
    hotspotName: 'Nightbase-Field', hotspotPassword: 'field-wifi-pw', country: 'US', band: 'a', antenna: 'external',
  };
  const m0 = /^\d\d[a-e]?/.exec(id)?.[0] ?? '01';
  const k = /^0[1-4]/.test(m0) ? m0.slice(0, 2) : m0;
  const cmd = '--json --box asiair-plus-cm4 --real-usb --real-disks --elevate flash <release> --backup-to Backups --settings <tmp>/settings.json --i-understand-disk-erased'.split(' ');
  const flashRun = (events: [number, Ev][]): Run => run(cmd, events, 0);
  const common: [number, Ev][] = [
    [4, { event: 'info', code: 'rpiboot_rom_seen', message: '' }],
    [9, { event: 'info', code: 'rpiboot_files_served', message: '' }],
  ];
  switch (k) {
    case '01':
      a.screen = 'box';
      break;
    case '02':
      a.screen = 'action';
      a.action = 'install';
      break;
    case '03': {
      a.screen = 'system';
      const rel = (idn: string, system: string, version: string, size: number, pub: string) => ({ id: idn, system, title: system === 'skyctl-os' ? 'SkyCtl 1.0 on Nightbase 2027.01' : 'Nightbase 2027.01', version, published: pub, size });
      a.releases = { state: 'ready', errors: [], list: [rel('skyctl-os-1.0', 'skyctl-os', '1.0', 1.4e9, '2027-01-05'), rel('nightbase-2027.01', 'nightbase', '2027.01', 1.2e9, '2027-01-04')] };
      a.chosen = { source: 'release', release: a.releases.list[0], state: 'downloading', progress: 0.64, title: 'SkyCtl 1.0 on Nightbase 2027.01', version: '' };
      break;
    }
    case '04': {
      a.screen = 'settings';
      a.chosen = chosen;
      const m = /^04([a-e])/.exec(id)?.[1];
      a.tab = m === 'a' ? 'General' : m === 'b' ? 'Login' : m === 'c' ? 'Wi-Fi hotspot' : 'Advanced';
      a.tabsSeen = m === 'b' ? ['General'] : m === 'c' ? ['General', 'Login'] : m === 'd' || m === 'e' ? ['General', 'Login', 'Wi-Fi hotspot'] : [];
      if (m === 'e') a.settings.formatData = true;
      break;
    }
    case '09':
      a.screen = 'confirm';
      a.chosen = chosen;
      a.acks = { disk_erased: true, keep_backup: true };
      break;
    case '05a':
      a.screen = 'prepare';
      a.chosen = chosen;
      break;
    case '05b':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = flashRun([...common]);
      a.run.elevate = 'none';
      break;
    case '05c':
      a.screen = 'dlmode';
      a.chosen = chosen;
      a.run = run(['--json', '--box', 'asiair-plus-rk3568', '--real-usb', 'plan'], [[1, { event: 'prompt', code: 'enter_loader_mode', message: '' }]], 0);
      break;
    case '05d':
      a.screen = 'disks';
      a.chosen = chosen;
      a.disks = {
        state: 'ready',
        list: [
          { id: '/dev/disk4', model: 'SD card in a USB reader', size_bytes: 63.9e9, bus: 'usb', eligible: true, reasons: [], volumes: ['bootfs'] },
          { id: '/dev/disk6', model: 'USB SSD', size_bytes: 500.1e9, bus: 'usb', eligible: true, reasons: [], volumes: ['Photos'] },
          { id: '/dev/disk0', model: 'APPLE SSD', size_bytes: 1.0e12, bus: 'internal', eligible: false, reasons: ['this disk holds the running system; the system calls this an internal disk'], volumes: [] },
          { id: '/dev/disk3', model: 'Built-in SD reader', size_bytes: 31.9e9, bus: 'internal', eligible: false, reasons: ['it is on the internal bus; this box takes only usb or sd. Use a USB card reader.'], volumes: [] },
        ],
      };
      a.disk = '/dev/disk4';
      break;
    case '06':
      a.screen = 'run';
      a.chosen = chosen;
      a.showCmd = true;
      a.run = flashRun([...common, [21, { event: 'info', code: 'rpiboot_disk_seen', message: '' }], [22, { event: 'elevate', state: 'asking' }]]);
      break;
    case '07':
      a.screen = 'run';
      a.chosen = chosen;
      a.showCmd = true;
      a.run = flashRun([...common, [22, { event: 'elevate', state: 'granted' }], [20, prog('backup', 12.9e9, 31.3e9, 35e6)]]);
      a.run.phases['backup'].samples = [[T0 + 100_000, 11.5e9], [T0 + 120_000, 12.9e9 + 0]];
      a.run.phases['backup'].bps = 35e6;
      a.run.last = prog('backup', 12.9e9, 31.3e9, 35e6);
      break;
    case '08a':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = flashRun([
        [1, prog('backup', 31.3e9, 31.3e9, 35e6)], [2, prog('verify_backup', 31.3e9, 31.3e9, 150e6)],
        [3, { event: 'gate', passed: true, identity8: '7c41e0a9', checks: [
          { id: 'checksums', ok: true, message: 'It reads back and matches its checksums' }, { id: 'unit', ok: true, message: 'It is of this box, and of this unit' },
          { id: 'table', ok: true, message: 'Its partition table can be read' }, { id: 'stock', ok: true, message: "It looks like ZWO's own system" },
          { id: 'firmware', ok: true, message: 'The firmware the new system needs was found in it' }] }],
        [3, { event: 'prompt', code: 'gate_pause', message: '', seconds: 10 }], [5, { event: 'gate_tick', remaining: 8 }],
      ]);
      break;
    case '08b':
    case '08c': {
      a.screen = 'run';
      a.chosen = chosen;
      a.showCmd = true;
      a.run = flashRun([
        [3, { event: 'gate', passed: false, identity8: '7c41e0a9', checks: [
          { id: 'checksums', ok: true, overridable: false, message: 'It reads back and matches its checksums' }, { id: 'unit', ok: true, overridable: false, message: 'It is of this box, and of this unit' },
          { id: 'table', ok: true, overridable: false, message: 'Its partition table can be read' },
          { id: 'stock', ok: false, overridable: true, message: 'It does not look like ZWO\'s own system: the disk already holds Nightbase 2027.01 (partition "seed" found).' },
          { id: 'firmware', ok: false, overridable: true, message: 'The USB 3 firmware was not found in it: the new system would start with the blue USB 3 ports dead until the file is added.' }] }],
        [3, { event: 'error', code: 'backup_unexpected', message: 'This backup does not look like the stock system of this box', next: 'Install with the backup you made before the first install (the oldest folder for this unit). If you have none, ZWO is needed to go back to their system.', next_code: 'make_backup' }],
      ]);
      a.run.argv = cmd;
      if (k === '08c') a.override = { open: true, ticks: [false, true], code: '7c41' };
      break;
    }
    case '11': {
      a.screen = 'run';
      a.chosen = chosen;
      a.showCmd = true;
      a.run = flashRun([[1, prog('backup', 31.3e9, 31.3e9, 35e6)], [2, prog('verify_backup', 31.3e9, 31.3e9, 150e6)], [3, { event: 'gate', passed: true, identity8: '7c41e0a9', checks: [] }], [20, prog('write', 3.8e9, 6.5e9, 24e6)]]);
      a.run.phases['write'].samples = [[T0 + 100_000, 3.32e9], [T0 + 120_000, 3.8e9]];
      break;
    }
    case '12':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = flashRun([[1, prog('backup', 31.3e9, 31.3e9, 35e6)], [3, { event: 'gate', passed: true, identity8: '7c41e0a9', checks: [] }], [20, prog('write', 6.5e9, 6.5e9, 24e6)], [30, prog('read_back', 4.7e9, 6.5e9, 36e6)]]);
      a.run.phases['read_back'].samples = [[T0 + 100_000, 3.98e9], [T0 + 120_000, 4.7e9]];
      break;
    case '13':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = flashRun([[1, prog('write', 6.5e9, 6.5e9, 24e6)], [2, prog('read_back', 6.5e9, 6.5e9, 36e6)], [3, { event: 'result', command: 'flash', bytes_written: 6.5e9, read_back_bytes: 6.5e9, written_sha256: '3f9c0000000000000000000000000000000000000000000000000000a21e', folder: '~/Documents/SkyCtl Imager/Backups/asiair-plus-cm4-20261228T120000-…' }]]);
      a.lastBackup = '~/Documents/SkyCtl Imager/Backups/asiair-plus-cm4-20261228T120000-…';
      a.done = { lookup: 'found', ip: '192.168.1.23', name: a.settings.hostname, seconds: 160 };
      break;
    case '14a':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = flashRun([[120, { event: 'error', code: 'no_disk', message: 'No disk that identifies as the module appeared after the rpiboot step in 120 s', next: 'Run `skyctl-imager disks` to see the disks of this computer and why each is or is not eligible.', next_code: 'show_disks' }]]);
      break;
    case '14b':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = run('--json --box raspberry-pi --real-disks --elevate flash <release> --disk /dev/disk4 --settings <tmp> --i-understand-disk-erased'.split(' '), [[5, { event: 'error', code: 'refused', message: '/dev/disk4 is not the disk that was chosen any more (its size, model or serial changed)', next: '', next_code: 'show_disks' }]], 0);
      a.disk = '/dev/disk4';
      break;
    case '14c':
      a.screen = 'run';
      a.chosen = chosen;
      a.run = flashRun([[1, prog('backup', 31.3e9, 31.3e9, 35e6)], [3, { event: 'gate', passed: true, identity8: '7c41e0a9', checks: [] }], [20, prog('write', 2.1e9, 6.5e9, 24e6)], [21, { event: 'error', code: 'disconnected', message: 'The disk went away during the write', next: 'Write again: power the box off and on (the short stays) and run the same command again with the backup made in this run. Until a write finishes the module does not start a system; your backup can always be put back.', next_code: 'power_cycle_and_retry' }]]);
      break;
    case '15a':
      a.screen = 'rescue-fp';
      a.fingerprints = [{ name: 'asiair-plus-rk3568, taken 2026-12-27 18:02', path: '/fp/1', modified: T0 / 1000 }];
      a.folder = '/fp/1';
      a.folderOk = { ok: true, message: "The fingerprint is whole and Rockchip's loader is here and checked." };
      break;
    case '15b':
      a.screen = 'ack-rescue';
      a.run = run('--json --box asiair-plus-rk3568 --real-usb rescue --fingerprint <folder> --i-understand-rescue'.split(' '), [[3, prog('rescue_write', 8 * 1048576, 12 * 1048576, 1e6)]], 0);
      break;
    case '10':
      a.screen = 'nowayback';
      a.chosen = chosen;
      a.acks = { no_backup: true, revert_via_zwo: true };
      a.typed = '';
      break;
    case '16':
      a.screen = 'confirm';
      a.backups = [{ name: 'asiair-plus-cm4-20261228T120000', path: '/b/1', modified: T0 / 1000 }];
      a.folder = '/b/1';
      a.folderOk = { ok: true, message: '' };
      a.acks = { disk_erased: true };
      break;
    default:
      a.screen = 'box';
  }
  void cm4;
}
