// Test mode (`?screen=<id>`): the app in the state of each mockup of docs/mockups/library-2026-12-28
// (L01 to L12) and of the error screens, with no command line behind it, so every screen can be
// drawn and compared with its mockup. Every name, serial, drive and date here is invented.

import { makeApp } from './app.ts';
import { type Chosen, type Ev, newRun, reduceEvent, type Run, type Release } from './model.ts';
import { historyRows, parseIdentify, parseList } from './library.ts';
import type { App, DiskRow } from './state.ts';

/** 28 December 2026, 22:00 UTC. */
const NOW = Date.UTC(2026, 11, 28, 22, 0, 0);
const iso = (d: number, h: number, m: number): string => new Date(Date.UTC(2026, 11, d, h, m)).toISOString();
const LIB = '/Volumes/Astro Backups/SkyCtl Library';

const BOXES = [
  { id: 'asiair-plus-rk3568', name: 'ASIAIR Plus (RK3568)', supported: true },
  { id: 'asiair-plus-cm4', name: 'ASIAIR Plus (CM4)', supported: true },
  { id: 'raspberry-pi', name: 'Raspberry Pi 4 / 5', supported: true },
  { id: 'touptek-stellavita-cm4', name: 'ToupTek StellaVita (CM4)', supported: true, untested: true },
  { id: 'asiair-pro', name: 'ASIAIR Pro', supported: false },
];

const KEY = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExampleQk2f astro@laptop';

const KEYS = { pier: 'cm4:serial:00000000e2a691d2', garden: 'cm4:serial:00000000e2a64a07', shed: 'rk3568:gpt:5c1e7a90c3f0', e815: 'cm4:serial:00000000e2a6e815' };

const RELEASES: Release[] = [
  { id: 'skyctl-os/v1.0.0', system: 'skyctl-os', title: 'SkyCtl OS', version: '1.0', size: 1.4e9 },
  { id: 'nightbase/v2027.01', system: 'nightbase', title: 'Nightbase', version: '2027.01', size: 1.3e9 },
];

function run(argv: string[], events: [number, Ev][], t0 = NOW - 600_000): Run {
  const r = newRun(argv, t0);
  for (const [t, e] of events) reduceEvent(r, e, t0 + t * 1000);
  return r;
}

const stockBackup = (id: string, day: number): Record<string, unknown> => ({ id, kind: 'stock', made_utc: iso(day, 20, 15), uncompressed_size: 31.3e9, stored_bytes: 12e9, last_checked_utc: iso(28, 21, 40), checks: 'pass', origin: 'made' });

const identifyEv = (o: Record<string, unknown>): Ev => ({
  event: 'result', command: 'identify', box: 'asiair-plus-cm4', strength: 'hardware', unidentified: false, library: true, plan: { backup: 'auto', firmware: 'library', way_back: true }, ...o,
} as Ev);

function listEv(): Ev {
  return {
    event: 'result', command: 'library_list', path: LIB, library_id: 'lib-3b9e1a', space_used_bytes: 94.1e9, space_saved_bytes: 412e6, space_logical_bytes: 94.5e9, space_linked_files: 6,
    filesystem: { kind: 'apfs', hard_links: true },
    boards: [
      { board_key: KEYS.pier, last4: '91d2', name: 'Pier box', nickname: 'Pier box', box: 'asiair-plus-cm4', strength: 'hardware', first_seen_utc: iso(12, 20, 10), last_seen_utc: iso(28, 21, 55), stock_backup: '2026-12-12T20-15-stock', on_disk_now: { class: 'ours', system: 'skyctl-os/v1.0.0', since_utc: iso(28, 21, 55) }, backups: [stockBackup('2026-12-12T20-15-stock', 12)], firmware: [{ seed_name: 'renesas_usb_fw.mem', size: 13012, from_backup: '2026-12-12T20-15-stock' }] },
      { board_key: KEYS.garden, last4: '4a07', name: 'Garden box', nickname: 'Garden box', box: 'asiair-plus-cm4', strength: 'hardware', first_seen_utc: iso(20, 18, 0), last_seen_utc: iso(26, 19, 0), stock_backup: '2026-12-20T18-30-stock', on_disk_now: { class: 'ours', system: 'nightbase/v2026.12', since_utc: iso(26, 19, 0) }, backups: [stockBackup('2026-12-20T18-30-stock', 20)], firmware: [{ seed_name: 'renesas_usb_fw.mem', size: 13012, from_backup: '2026-12-20T18-30-stock' }] },
      { board_key: KEYS.shed, last4: 'c3f0', name: 'Shed box', nickname: 'Shed box', box: 'asiair-plus-rk3568', strength: 'interim', first_seen_utc: iso(3, 9, 0), last_seen_utc: iso(3, 9, 0), stock_backup: '2026-12-03T09-30-stock', on_disk_now: null, backups: [{ ...stockBackup('2026-12-03T09-30-stock', 3), origin: 'imported' }], firmware: [] },
    ],
    not_linked: [{ name: 'documents-backup', kind: 'stock', box: 'asiair-plus-cm4' }],
  } as Ev;
}

const histLines = (): Ev[] => [
  { event: 'seen', utc: iso(12, 20, 10), class: 'stock' },
  { event: 'backup', utc: iso(12, 20, 40), kind: 'stock', checks: 'pass' },
  { event: 'write', utc: iso(12, 20, 52), system: 'nightbase/v2026.12', before: { class: 'stock' }, verified: true, backup: { made: true }, firmware: [{ seed_name: 'renesas_usb_fw.mem' }] },
  { event: 'write', utc: iso(28, 21, 55), system: 'skyctl-os/v1.0.0', before: { class: 'ours', system: 'nightbase/v2026.12' }, verified: true, backup: { skipped: 'ours' } },
] as Ev[];

export function fixture(a: App, id: string): void {
  const f = makeApp();
  Object.assign(a, f, { chrome: a.chrome, theme: a.theme, showCmd: a.showCmd, frozen: true });
  const k = /^[LE]\d\d[a-d]?/.exec(id)?.[0] ?? 'L01';
  a.boxes = BOXES;
  a.now = NOW;
  a.info = { app_home: '/Users/astro/Documents/SkyCtl Imager', backups: '', fingerprints: '', releases: '', ssh_keys: [], cli_path: '', cli_version: '0.1.0', cli_error: null, window_version: '0.1.0', os: 'macos', sim_args: null, remembered: {} };
  a.settings = { ...a.settings, hostname: 'asiair-cm4-7f3a', hostnameSuggested: true, hotspotNameSuggested: false, timezone: 'Europe/Lisbon', password: 'correct horse', passwordAgain: 'correct horse', sshKeys: [{ key: KEY, label: 'found in ~/.ssh/id_ed25519.pub', on: true }], hotspotOn: false, hotspotName: 'Nightbase-Field', hotspotPassword: '', country: 'PT', countryChosen: true, band: 'a', antenna: 'external' };
  const chosen: Chosen = { source: 'release', state: 'ready', title: 'SkyCtl OS', version: '1.0', kind: 'skyctl', imageBytes: 6.5e9, path: `${LIB}/releases/skyctl-os-1.0.tar`, release: RELEASES[0] };
  const list = parseList(listEv());
  const lib = (state: 'ok' | 'missing' = 'ok'): void => {
    a.library = { path: LIB, id: 'lib-3b9e1a', volume: 'Astro Backups', free: 1.2e12, state, fs: { kind: 'apfs', hard_links: true }, list, selected: KEYS.pier, history: historyRows(histLines(), 'Europe/Lisbon'), lastOpened: NOW - 20 * 60_000 };
  };
  const known = (extra: Record<string, unknown> = {}): void => {
    a.box = 'asiair-plus-cm4';
    a.ident = parseIdentify(identifyEv({ board_key: KEYS.pier, last4: '91d2', known: true, nickname: 'Pier box', stock_backup: { id: '2026-12-12T20-15-stock', made_utc: iso(12, 20, 15), last_checked_utc: iso(28, 21, 40), origin: 'made' }, on_disk_now: { class: 'ours', system: 'skyctl-os/v1.0.0', since_utc: iso(28, 21, 55) }, last_seen_utc: iso(28, 21, 55), token: 'id-5e1b', token_valid_secs: 1800, ...extra }));
    a.boardNames = { [KEYS.pier]: 'Pier box' };
  };
  a.releases = { state: 'ready', list: RELEASES, errors: [] };
  switch (k) {
    case 'L01':
      a.screen = 'libsetup';
      a.libSetup = { path: LIB, facts: { path: LIB, exists: true, isLibrary: false, free: 1.2e12, fs: 'apfs' }, adopt: true, busy: false };
      a.old = { path: '/Users/astro/Documents/SkyCtl Imager', backups: 1, fingerprints: 1, releases: 3 };
      break;
    case 'L02':
      lib();
      a.screen = 'connect';
      a.listen = { state: 'listening', cmd: `skyctl-imager --json --box asiair-plus-cm4 --real-usb --real-disks --wait --library "${LIB}" identify` };
      break;
    case 'L03a':
      lib();
      known();
      a.screen = 'identified';
      break;
    case 'L03b':
      lib();
      a.box = 'asiair-plus-cm4';
      a.ident = parseIdentify(identifyEv({ board_key: KEYS.garden, last4: '4a07', known: false, token: 'id-0c77' }));
      a.nick = 'Garden box';
      a.screen = 'identified';
      break;
    case 'L04':
      lib();
      known();
      a.settings.hostname = 'asiair-cm4-7f3a';
      a.chosen = chosen;
      a.screen = 'system';
      break;
    case 'L05':
    case 'L08':
      lib();
      known();
      a.chosen = chosen;
      a.screen = 'namepw';
      a.advancedOpen = k === 'L08';
      break;
    case 'E09':
      // The long settings screen (hotspot, home Wi-Fi, advanced) in a small window: the page scrolls, the buttons stay.
      lib();
      known();
      a.chosen = chosen;
      a.screen = 'namepw';
      a.advancedOpen = true;
      a.settings = { ...a.settings, hostname: 'skybox', hotspotOn: true, hotspotName: 'Skybox-Hotspot', hotspotPassword: 'made-up-pass', hotspotPasswordAgain: 'made-up-pass', homeOn: true, homeName: 'Home-Net', homePassword: 'made-up-pass' };
      break;
    case 'L06a':
      lib();
      known();
      a.chosen = chosen;
      a.screen = 'go';
      a.acks = { erase: true };
      break;
    case 'E10':
    case 'E11':
      // The owner's beta.7 on the CM4: the bundle title is the raw asset id plus the version; the sidebar and the Go step say it once, in words. E11: the drive check.
      lib();
      known();
      a.chosen = { ...chosen, title: 'skyctl-os-rpi-asiair-plus-cm4-0.1.0 (0.1.0)', version: '0.1.0', path: '/Volumes/Astro Backups/SkyCtl Library/releases/skyctl-os-rpi-asiair-plus-cm4-0.1.0.tar', release: { ...RELEASES[0], tag: 'v0.1.0-beta.7', title: 'skyctl-os-rpi-asiair-plus-cm4-0.1.0', version: '0.1.0' } };
      a.acks = { erase: true };
      if (k === 'E11') {
        a.screen = 'access';
        a.access = { state: 'checking', paths: [a.chosen.path ?? '', '/Volumes/Astro Backups/SkyCtl Library'] };
      } else a.screen = 'go';
      break;
    case 'L06b':
      lib();
      a.box = 'asiair-plus-cm4';
      a.ident = parseIdentify(identifyEv({ board_key: KEYS.garden, last4: '4a07', known: false, token: 'id-0c77' }));
      a.nick = 'Garden box';
      a.settings.hostname = 'asiair-cm4-b2d9';
      a.chosen = chosen;
      a.screen = 'go';
      a.acks = { erase: true };
      break;
    case 'L07a': {
      lib();
      known();
      a.showCmd = true;
      a.chosen = chosen;
      a.screen = 'run';
      a.run = run(['--json', '--box', 'asiair-plus-cm4', '--library', LIB, 'flash', 'skyctl-os/v1.0.0', '--identified', 'id-5e1b', '--backup', 'auto'], [
        [2, { event: 'info', code: 'disk_class', class: 'other', message: 'A partition table with 3 partitions; a Linux root file system; no Nightbase release file' }],
        [3, { event: 'prompt', code: 'other_disk_backup', message: 'This box holds something we do not know.', seconds: 10 }],
        [5, { event: 'gate_tick', remaining: 8 }],
      ], NOW - 5000);
      break;
    }
    case 'L07b':
      lib();
      a.box = 'asiair-plus-cm4';
      a.ident = parseIdentify(identifyEv({ board_key: KEYS.e815, last4: 'e815', known: true, stock_backup: null, on_disk_now: { class: 'ours', system: 'nightbase/v2026.12', since_utc: iso(20, 10, 0) }, token: 'id-91aa' }));
      a.chosen = chosen;
      a.screen = 'go';
      a.acks = { no_way: true };
      break;
    case 'L09':
      lib();
      known();
      a.action = 'factory';
      a.intent = 'factory';
      a.screen = 'factory';
      a.acks = { erase: true };
      break;
    case 'L10a':
      lib();
      a.screen = 'library';
      break;
    case 'L10b':
      lib('missing');
      a.screen = 'libmissing';
      break;
    case 'L11d': {
      // "Which card or drive?" on a Mac with many disks: the one usable card reader is the last of the list.
      a.sd = true;
      a.box = 'raspberry-pi';
      a.action = 'install';
      a.chosen = chosen;
      const no = (id: string, model: string, size: number, bus: string, reasons: { code: string; message: string }[]): DiskRow => ({ id, model, size_bytes: size, bus, eligible: false, reasons: reasons.map((r) => r.message), volumes: [], codes: reasons.map((r) => r.code) } as DiskRow);
      const own = [
        { code: 'system_disk', message: 'this disk holds the running system' },
        { code: 'internal', message: 'the system calls this an internal disk' },
        { code: 'not_removable', message: 'the system does not report it as removable or external' },
      ];
      const big = [{ code: 'too_large', message: '4000787030016 bytes is over this box\'s maximum of 2200000000000' }];
      const image = [
        { code: 'bus', message: 'it is on the virtual bus; this box takes only usb or sd' },
        { code: 'read_only', message: 'the disk is read only (a locked SD card?)' },
      ];
      a.disks = {
        state: 'ready', min: 8e9, max: 2.2e12,
        list: [
          no('/dev/disk0', 'APPLE SSD AP2048Z', 2e12, 'nvme', own),
          no('/dev/disk1', 'AppleAPFSMedia', 1.9e12, 'virtual', own),
          no('/dev/disk2', 'Disk Image', 1.9e12, 'virtual', image),
          no('/dev/disk3', 'Disk Image', 0.4e9, 'virtual', image),
          no('/dev/disk5', 'Extreme Pro', 4e12, 'usb', big),
          no('/dev/disk6', 'Backup Plus', 4e12, 'usb', big),
          no('/dev/disk7', 'Mac OS Install', 13e9, 'virtual', image),
          no('/dev/disk8', 'Generic reader (empty)', 0, 'usb', [{ code: 'too_small', message: '0 bytes is under this box\'s minimum of 8000000000' }]),
          { id: '/dev/disk9', model: 'Built-in SD card reader', size_bytes: 31.9e9, bus: 'sd', eligible: true, reasons: [], volumes: [], codes: [], builtin_slot: true },
          { id: '/dev/disk4', model: 'SD card in a USB reader', size_bytes: 63.9e9, bus: 'usb', eligible: true, reasons: [], volumes: ['bootfs'], codes: [] },
        ] as DiskRow[],
      };
      a.disksFold = id.endsWith('-open');
      a.screen = 'disks';
      break;
    }
    case 'L11b':
      // The card holds something and a library is set: the backup row is on.
      lib();
      a.sd = true;
      a.box = 'raspberry-pi';
      a.action = 'install';
      a.chosen = chosen;
      a.settings.hostname = 'pi-3c8e';
      a.disks = { state: 'ready', list: [{ id: '/dev/disk4', model: 'SD card in a USB reader', size_bytes: 63.9e9, bus: 'usb', eligible: true, reasons: [], volumes: ['bootfs'] }] };
      a.disk = '/dev/disk4';
      a.screen = 'sdcard';
      break;
    case 'L11':
      a.sd = true;
      a.box = 'raspberry-pi';
      a.action = 'install';
      a.chosen = chosen;
      a.settings.hostname = 'pi-3c8e';
      a.disks = { state: 'ready', list: [{ id: '/dev/disk4', model: 'SD card in a USB reader', size_bytes: 63.9e9, bus: 'usb', eligible: true, reasons: [], volumes: [] }] };
      a.disk = '/dev/disk4';
      a.screen = 'sdcard';
      break;
    case 'L12':
    case 'E05': {
      lib();
      a.box = 'asiair-plus-rk3568';
      a.action = 'import';
      a.ident = parseIdentify(identifyEv({ box: 'asiair-plus-rk3568', board_key: KEYS.shed, last4: 'c3f0', known: true, nickname: 'Shed box', stock_backup: null }));
      a.boardNames = { [KEYS.shed]: 'Shed box' };
      a.import = { source: '/Volumes/Astro Backups/shed-box-full.img.zst', box: 'asiair-plus-rk3568', boardKey: KEYS.shed, boardLabel: 'Shed box' };
      a.showCmd = true;
      a.screen = 'import';
      const r = run(['--json', '--box', 'asiair-plus-rk3568', '--library', LIB, 'library', 'import', a.import.source ?? '', '--board', KEYS.shed], [
        [1, { event: 'progress', phase: 'import', done_bytes: 12.8e9, total_bytes: 31.3e9, bytes_per_sec: 90e6 }],
      ], NOW - 4000);
      if (k === 'E05') {
        reduceEvent(r, { event: 'progress', phase: 'import', done_bytes: 31.3e9, total_bytes: 31.3e9, bytes_per_sec: 90e6 }, NOW);
        reduceEvent(r, { event: 'result', command: 'library_import', imported: true, report: { board_key: KEYS.shed, backup: '2026-12-28T22-00-stock', checks: [
          { id: 'size', ok: true, detail: "Exactly the size of this board's storage (31,268,536,320 bytes)." },
          { id: 'layout', ok: true, detail: "A GPT with the factory system's partitions where this box keeps them." },
          { id: 'stock', ok: true, detail: 'It is the factory system, not one of ours' },
          { id: 'fingerprint', ok: true, detail: 'Its first 32 MiB match the fingerprint kept on 3 Dec.' },
        ] } } as Ev, NOW);
      }
      a.run = r;
      break;
    }
    // The error screens that have no mockup.
    case 'E01': {
      lib();
      a.screen = 'connect';
      a.listen = { state: 'idle', error: { event: 'error', code: 'two_boxes', message: 'Two boxes answered at once: a case-open kind and a closed kind.' } as Ev };
      break;
    }
    case 'E02': {
      lib();
      a.screen = 'connect';
      a.listen = { state: 'idle', error: { event: 'error', code: 'boot_files_missing', message: 'The boot files are missing and could not be fetched.' } as Ev };
      break;
    }
    case 'E03':
      lib();
      known();
      a.chosen = chosen;
      a.action = 'factory';
      a.screen = 'run';
      a.run = run(['--json', '--library', LIB, 'restore', '--board', KEYS.pier, '--stock'], [[1, { event: 'error', code: 'wrong_board', message: 'This backup belongs to board 4a07, not to the one connected (91d2).' }]]);
      break;
    case 'E04':
      lib();
      known();
      a.chosen = chosen;
      a.screen = 'run';
      a.run = run(['--json', '--library', LIB, 'flash', 'skyctl-os/v1.0.0'], [[1, { event: 'error', code: 'library_lost', message: 'The library went away during the run.' }]]);
      break;
    // The last screen of a write to a Raspberry Pi SD card, with home Wi-Fi seeded: the box answered (E06), did not answer (E07); with Ethernet only, did not answer (E08).
    case 'E06':
    case 'E07':
    case 'E08': {
      a.sd = true;
      a.box = 'raspberry-pi';
      a.action = 'install';
      a.chosen = { ...chosen, title: 'skyctl-os-rpi-raspberry-pi-0.1.0 (0.1.0)', version: '0.1.0', release: { ...RELEASES[0], tag: 'v0.1.0-beta.7', title: 'skyctl-os-rpi-raspberry-pi-0.1.0', version: '0.1.0' } };
      a.settings = { ...a.settings, hostname: 'skybox', hotspotOn: true, hotspotName: 'Skybox-Hotspot', homeOn: k !== 'E08', homeName: 'Home-Net' };
      a.disk = '/dev/disk4';
      a.screen = 'run';
      a.run = run(['--json', 'flash', 'skyctl-os/v0.1.0-beta.7'], [
        [1, { event: 'next_steps', code: 'flash_next', message: 'Done. Written and checked. What to do now:', steps: ['Take the card or drive out, put it in the Raspberry Pi and power it on.', 'Wait 2-3 minutes for the first start, then from this computer: ssh astro@skybox.local'] } as Ev],
        [2, { event: 'result', command: 'flash', bytes_written: 6.5e9, read_back_bytes: 6.5e9, written_sha256: 'ab12'.repeat(16), seed_bytes: 4096 } as Ev],
      ]);
      a.done = k === 'E06' ? { lookup: 'found', name: 'skybox', ip: '192.0.2.10', seconds: 158 } : { lookup: 'notfound', name: 'skybox' };
      break;
    }
    default:
      a.screen = 'libsetup';
  }
}
