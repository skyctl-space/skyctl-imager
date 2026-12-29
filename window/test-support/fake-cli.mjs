#!/usr/bin/env node
// A stand-in for `skyctl-imager --json ...` that speaks the event contract the window codes against
// (docs/design/window.md section 2). Used by scripts/e2e.mjs; it touches nothing real.
//   FAKE_SCENARIO = happy | refuse | drop   FAKE_LOG = a file that gets one JSON line per run
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const argv = process.argv.slice(2);
const scenario = process.env.FAKE_SCENARIO || 'happy';
const has = (f) => argv.includes(f);
const val = (f) => argv[argv.indexOf(f) + 1];
const cmds = ['boxes', 'releases', 'download', 'plan', 'hash-password', 'flash', 'backup', 'restore', 'disks', 'verify', 'rescue', 'rescue-loader', 'fingerprint', 'check-access', 'boot-files'];
const cmd = argv.find((a) => cmds.includes(a));
const out = (o) => process.stdout.write(JSON.stringify(o) + '\n');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const info = (code, message = '', extra = {}) => out({ event: 'info', code, message, ...extra });

if (argv[0] === '--version') {
  console.log('skyctl-imager 0.1.0');
  process.exit(0);
}

let settings = null;
if (has('--settings')) {
  try { settings = JSON.parse(readFileSync(val('--settings'), 'utf8')); } catch { settings = 'unreadable'; }
}
if (process.env.FAKE_LOG) appendFileSync(process.env.FAKE_LOG, JSON.stringify({ argv, settings }) + '\n');

let cancelled = false;
if (['flash', 'backup', 'restore'].includes(cmd)) {
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', (d) => { if (d.includes('cancel')) cancelled = true; });
}
const stopIfCancelled = () => {
  if (cancelled) {
    out({ event: 'error', code: 'cancelled', message: 'Stopped before anything was written to the box.', next_code: 'none' });
    process.exit(1);
  }
};

const GATE_OK = [
  { id: 'checksums', ok: true, overridable: false, message: 'It reads back and matches its checksums' },
  { id: 'unit', ok: true, overridable: false, message: 'It is of this box, and of this unit' },
  { id: 'stock', ok: true, overridable: true, message: "It looks like ZWO's own system" },
];
const GATE_BAD = [
  GATE_OK[0], GATE_OK[1],
  { id: 'stock', ok: false, overridable: true, message: "It does not look like ZWO's own system." },
];

async function main() {
  switch (cmd) {
    case 'boxes':
      out({ event: 'result', command: 'boxes', boxes: [
        { id: 'asiair-plus-rk3568', name: 'ASIAIR Plus (RK3568)', supported: true }, { id: 'asiair-plus-cm4', name: 'ASIAIR Plus (CM4)', supported: true },
        { id: 'raspberry-pi', name: 'Raspberry Pi 4 / 5', supported: true }, { id: 'touptek-stellavita', name: 'ToupTek StellaVita', supported: false }, { id: 'asiair-pro', name: 'ASIAIR Pro', supported: false }] });
      return 0;
    case 'releases':
      if (process.env.FAKE_NO_RELEASES) { out({ event: 'result', command: 'releases', box: val('--box'), releases: [], errors: [] }); return 0; }
      out({ event: 'result', command: 'releases', box: val('--box'), errors: [], releases: [
        { id: 'skyctl-os-0.1.0', system: 'skyctl-os', repo: 'skyctl-space/skyctl-os', tag: 'v0.1.0', title: 'SkyCtl OS 0.1.0', version: '0.1.0', published: '2027-01-05T10:00:00Z', asset: 'skyctl-os-0.1.0.tar', size: 1400000000, sha256: 'a'.repeat(64), url: 'https://example.invalid/a', prerelease: false },
        { id: 'nightbase-2027.01', system: 'nightbase', repo: 'skyctl-space/nightbase', tag: 'v2027.01', title: 'Nightbase 2027.01', version: '2027.01', published: '2027-01-04T10:00:00Z', asset: 'nightbase-2027.01.tar', size: 1200000000, sha256: 'b'.repeat(64), url: 'https://example.invalid/b', prerelease: false }] });
      return 0;
    case 'download': {
      const id = argv[argv.indexOf('download') + 1];
      const dir = val('--dir');
      mkdirSync(dir, { recursive: true });
      for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'download', done_bytes: i * 25, total_bytes: 100, bytes_per_sec: 1e6 }); await sleep(30); }
      const path = join(dir, `${id}.tar`);
      writeFileSync(path, 'x');
      out({ event: 'result', command: 'download', id, path, sha256: 'a'.repeat(64), size: 1 });
      return 0;
    }
    case 'plan': {
      if (has('--offline')) {
        const path = argv[argv.indexOf('--offline') + 1];
        if (/broken/.test(path)) { out({ event: 'error', code: 'image_bad', message: 'the image does not check: manifest.json is missing', next_code: 'download_again' }); return 1; }
        const sky = /skyctl/.test(path);
        out({ event: 'result', command: 'plan', offline: true, checksums_ok: true, title: sky ? 'SkyCtl OS' : 'Nightbase', version: sky ? '0.1.0' : '2027.01', kind: sky ? 'skyctl' : 'base', image_bytes: 6500000000, needs_backup: true });
        return 0;
      }
      out({ event: 'prompt', code: 'enter_loader_mode', message: 'Unplug...' });
      await sleep(100);
      out({ event: 'result', command: 'plan', offline: false, nothing_written: true });
      return 0;
    }
    case 'hash-password': {
      const line = readFileSync(0, 'utf8').split('\n')[0];
      out({ event: 'result', command: 'hash_password', password_hash: '$6$fakesalt$' + Buffer.from(line).toString('base64').replace(/=/g, '') + 'x'.repeat(20) });
      return 0;
    }
    case 'disks':
      out({ event: 'result', command: 'disks', disks: [
        { id: '/dev/disk4', model: 'SD card in a USB reader', size_bytes: 63.9e9, bus: 'usb', eligible: true, reasons: [], mounts: ['/Volumes/bootfs'] },
        { id: '/dev/disk0', model: 'APPLE SSD', size_bytes: 1e12, bus: 'nvme', eligible: false, reasons: [{ code: 'system', message: 'it holds the running system' }], mounts: [] }] });
      return 0;
    case 'verify':
      if (has('--on-disk') || has('--disk')) {
        out({ event: 'run_plan', message: 'This run will check the disk (it writes nothing):', steps: [{ code: 'verify_bundle', message: 'Check the system bundle.' }, { code: 'read_back', message: 'Read the whole disk and compare it.' }] });
        out({ event: 'phase', code: 'read_back', state: 'start', message: 'Reading the disk back to compare it', expect: 'under 2 min', total_bytes: 1000 });
        for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'read_back', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 36e6 }); await sleep(30); }
        out({ event: 'phase', code: 'read_back', state: 'done', elapsed_secs: 1 });
        out({ event: 'next_steps', code: 'verify_next', message: 'Done. What to do now:', steps: ['Unplug the USB-C cable.'] });
        out({ event: 'result', command: 'verify_disk', ok: true, read_back_bytes: 1000, seed_bytes: 512 });
        return 0;
      }
      out({ event: 'result', command: 'verify', kind: 'backup', ok: true });
      return 0;
    case 'boot-files':
      if (scenario === 'offline') {
        info('boot_files_download', 'Downloading bootfiles.bin from raspberrypi/usbboot at the pinned commit.');
        await sleep(30);
        out({ event: 'error', code: 'no_backend', message: 'download failed: dns error: failed to lookup address information', next: 'Connect to the internet, or choose a folder that has the boot files.' });
        return 3;
      }
      info('boot_files_download', 'Downloading bootfiles.bin from raspberrypi/usbboot at the pinned commit.');
      await sleep(30);
      out({ event: 'result', command: 'boot_files', dir: '/x/usbboot', files: [{ name: 'bootfiles.bin', sha256: 'ab12'.repeat(16), size: 1 }] });
      return 0;
    case 'check-access':
      if (has('--elevate')) { out({ event: 'elevate', state: 'asking' }); await sleep(30); out({ event: 'elevate', state: 'granted' }); }
      if (scenario === 'blocked') {
        out({ event: 'result', command: 'access', ok: false, elevated: true, error: 'x: Operation not permitted (os error 1)', fix: 'Open Full Disk Access.' });
        return 0;
      }
      out({ event: 'result', command: 'access', ok: true, elevated: true });
      return 0;
    case 'rescue-loader':
      out({ event: 'result', command: 'rescue_loader' });
      return 0;
    case 'flash':
    case 'backup': {
      const withBackupTo = has('--backup-to');
      const isOverride = has('--confirm-unexpected');
      if (has('--elevate')) { out({ event: 'elevate', state: 'asking' }); await sleep(80); out({ event: 'elevate', state: 'granted' }); }
      if (withBackupTo || cmd === 'backup') {
        info('rpiboot_rom_seen'); await sleep(40); info('rpiboot_files_served'); await sleep(40); info('rpiboot_disk_seen');
        const folder = join(val('--backup-to') ?? val('--out') ?? '/tmp', 'asiair-plus-cm4-20261228T120000-ab12');
        info('backup_started', 'Making the full backup first.', { folder });
        for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'backup', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 35e6 }); await sleep(40); stopIfCancelled(); }
        out({ event: 'progress', phase: 'verify_backup', done_bytes: 1000, total_bytes: 1000, bytes_per_sec: 150e6 });
        info('backup_done', 'kept', { folder });
        if (cmd === 'backup') { out({ event: 'result', command: 'backup', folder, verified: true }); return 0; }
        const bad = scenario === 'refuse';
        out({ event: 'gate', passed: !bad, identity8: '7c41e0a9', checks: bad ? GATE_BAD : GATE_OK });
        if (scenario === 'nofw' && !has('--firmware-from')) { out({ event: 'warning', code: 'firmware_missing', message: 'Firmware renesas_usb_fw.mem was not taken from the backup' }); out({ event: 'error', code: 'backup_unexpected', message: 'Firmware missing', next_code: 'none' }); return 2; }
        if (bad) { out({ event: 'error', code: 'backup_unexpected', message: 'This backup does not look like the stock system of this box', next: 'Nothing was written.', next_code: 'make_backup' }); return 2; }
        out({ event: 'prompt', code: 'gate_pause', message: 'Writing starts in 3 seconds', seconds: 3 });
        for (let s = 3; s >= 1; s--) { out({ event: 'gate_tick', remaining: s }); await sleep(120); stopIfCancelled(); }
        info('gate_passed');
      } else if (isOverride || has('--backup')) {
        info('rpiboot_rom_seen'); info('rpiboot_disk_seen');
        out({ event: 'gate', passed: true, existing: true, identity8: 'd2585ece', checks: GATE_OK });
        if (scenario === 'nofw') { out({ event: 'warning', code: 'firmware_missing', message: 'Firmware renesas_usb_fw.mem was not taken from the backup' }); if (!has('--firmware-from')) { out({ event: 'error', code: 'backup_unexpected', message: 'firmware missing', next_code: 'none' }); return 2; } }
        if (isOverride) out({ event: 'backup_unexpected_overridden', reasons: ['stock'], backup: val('--backup') });
      }
      for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'write', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 24e6 }); await sleep(40); }
      if (scenario === 'drop') { out({ event: 'error', code: 'disconnected', message: 'The disk went away during the write', next: 'Power the box off and on and write again.', next_code: 'power_cycle_and_retry' }); return 1; }
      for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'read_back', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 36e6 }); await sleep(40); }
      out({ event: 'prompt', code: 'remove_nrpiboot', message: 'Remove the short and power cycle.' });
      out({ event: 'result', command: 'flash', bytes_written: 1000, read_back_bytes: 1000, written_sha256: 'c'.repeat(64) });
      return 0;
    }
    default:
      out({ event: 'error', code: 'unsupported', message: 'fake cli: ' + argv.join(' ') });
      return 1;
  }
}
process.exitCode = await main();
