#!/usr/bin/env node
// A stand-in for `skyctl-imager --json ...` that speaks the event contract the window codes against
// (docs/design/window.md section 2). Used by scripts/e2e.mjs; it touches nothing real.
//   FAKE_SCENARIO = happy | refuse | drop | blocked | offline | nofw, and for the library flows:
//   known | new | known_nostock | other_disk | factory_changed | noway | wrong_board | two_boxes | crash | bootmissing | library_lost | fat32
//   FAKE_BOX = the box that is plugged in (asiair-plus-cm4 by default; the other one never answers)
//   FAKE_LOG = a file that gets one JSON line per run
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { spawnSync } from 'node:child_process';

const argv = process.argv.slice(2);
const scenario = process.env.FAKE_SCENARIO || 'happy';
const has = (f) => argv.includes(f);
const val = (f) => argv[argv.indexOf(f) + 1];
const cmds = ['identify', 'library', 'boxes', 'releases', 'download', 'plan', 'hash-password', 'flash', 'backup', 'restore', 'disks', 'verify', 'rescue', 'rescue-loader', 'fingerprint', 'check-access', 'boot-files'];
const cmd = argv.find((a) => cmds.includes(a));
const out = (o) => process.stdout.write(JSON.stringify(o) + '\n');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const info = (code, message = '', extra = {}) => out({ event: 'info', code, message, ...extra });

if (argv[0] === '--version') {
  console.log('skyctl-imager 0.1.0');
  process.exit(0);
}

// The real program refuses a command line it cannot parse (a bare `--wait`, an unknown flag): so does this stand-in.
// With SKYCTL_IMAGER_REAL_CLI (the built program) its own parser decides (`--check-args`); without, a list of the flags.
{
  let bad = null;
  if (process.env.SKYCTL_IMAGER_REAL_CLI) {
    const r = spawnSync(process.env.SKYCTL_IMAGER_REAL_CLI, ['--check-args', ...argv], { encoding: 'utf8' });
    if (r.status !== 0) bad = (r.stderr || String(r.error)).trim();
  } else {
    const WITH_VALUE = ['--box', '--wait', '--sim', '--sim-disk', '--sim-disks', '--boot-files', '--sim-fail-write-after', '--library', '--dir', '--settings', '--backup', '--backup-to', '--out', '--firmware-from', '--disk', '--board', '--identified', '--confirm-unexpected', '--confirm', '--fingerprint', '--offline', '--backup-mode', '--gate-pause'];
    const BARE = ['--backup-card', '--json', '--real-usb', '--real-disks', '--elevate', '--check-args', '--on-disk', '--stock', '--dry-run', '--version', '--i-understand-no-way-back', '--i-understand-disk-erased', '--i-understand-backup-unexpected', '--i-understand-no-way-back-to-factory', '--i-understand-rescue'];
    for (let i = 0; i < argv.length && !bad; i++) {
      const a = argv[i];
      if (!a.startsWith('--')) continue;
      if (WITH_VALUE.includes(a)) {
        const v = argv[i + 1];
        if (v === undefined || (v.startsWith('--') && v.length > 2)) bad = `error: a value is required for '${a}'`;
        else if (a === '--wait' && !/^\d+$/.test(v)) bad = `error: invalid value '${v}' for '--wait <WAIT>'`;
        else i++;
      } else if (!BARE.includes(a)) bad = `error: unexpected argument '${a}' found`;
    }
    if (!bad && argv.filter((a) => a === '--wait').length > 1) bad = "error: the argument '--wait <WAIT>' cannot be used multiple times";
  }
  if (bad) {
    process.stderr.write(bad + '\n');
    process.exit(2);
  }
}

let settings = null;
if (has('--settings')) {
  try { settings = JSON.parse(readFileSync(val('--settings'), 'utf8')); } catch { settings = 'unreadable'; }
}
if (process.env.FAKE_LOG) appendFileSync(process.env.FAKE_LOG, JSON.stringify({ argv, settings }) + '\n');

let cancelled = false;
let skipBackup = false;
if (['flash', 'backup', 'restore', 'identify'].includes(cmd)) {
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', (d) => { if (d.includes('cancel')) cancelled = true; if (d.includes('skip-backup')) { skipBackup = true; if (process.env.FAKE_LOG) appendFileSync(process.env.FAKE_LOG, JSON.stringify({ stdin: 'skip-backup' }) + '\n'); } });
  // The window ending the run closes its input: so does a listening run.
  if (cmd === 'identify') process.stdin.on('end', () => process.exit(0));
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


const LIB_ID = 'lib-test1';
const KEY_PIER = 'cm4:serial:00000000e2a691d2';
const KEY_NEW = 'cm4:serial:00000000e2a64a07';
const KEY_RK = 'rk3568:gpt:5c1e7a90c3f0';
const stockEntry = { id: '2026-12-12T20-15-stock', kind: 'stock', made_utc: '2026-12-12T20:15:00Z', uncompressed_size: 31.3e9, stored_bytes: 12e9, last_checked_utc: new Date().toISOString(), checks: 'pass', origin: 'made' };
const boardJson = (key, box, last4, name, stock, onDisk) => ({ board_key: key, last4, name, nickname: name, box, strength: 'hardware', first_seen_utc: '2026-12-12T20:10:00Z', last_seen_utc: '2026-12-28T21:55:00Z', stock_backup: stock ? stock.id : null, on_disk_now: onDisk, backups: stock ? [stock] : [], firmware: box === 'asiair-plus-cm4' && stock ? [{ seed_name: 'renesas_usb_fw.mem', size: 13012, from_backup: stock.id }] : [] });
const libBoards = () => [
  boardJson(KEY_PIER, 'asiair-plus-cm4', '91d2', 'Pier box', stockEntry, { class: 'ours', system: 'skyctl-os/v1.0.0', since_utc: '2026-12-28T21:55:00Z' }),
  boardJson(KEY_RK, 'asiair-plus-rk3568', 'c3f0', 'Shed box', { ...stockEntry, id: '2026-12-03T09-30-stock', origin: 'imported' }, null),
];
const stockSummary = { id: stockEntry.id, made_utc: stockEntry.made_utc, last_checked_utc: stockEntry.last_checked_utc, origin: 'made' };

const libPath = () => val('--library');
const readLib = () => { try { return JSON.parse(readFileSync(join(libPath(), 'library.json'), 'utf8')); } catch { return null; } };
const present = () => (process.env.FAKE_BOX || 'asiair-plus-cm4');

async function libraryCommand() {
  const sub = argv[argv.indexOf('library') + 1];
  const arg = argv[argv.indexOf('library') + 2];
  if (sub === 'init') {
    if (scenario === 'fat32') { out({ event: 'error', code: 'library_unfit', message: 'This drive is formatted FAT32: a file of 4 GB or more cannot be kept on it.', next_code: 'choose_library' }); return 1; }
    mkdirSync(arg, { recursive: true });
    writeFileSync(join(arg, 'library.json'), JSON.stringify({ library_id: LIB_ID }));
    out({ event: 'result', command: 'library_init', path: arg, library_id: LIB_ID, filesystem: { kind: 'apfs', hard_links: true } });
    return 0;
  }
  const lib = readLib();
  if (!lib) { out({ event: 'error', code: 'library_missing', message: 'The library folder is not there.', next_code: 'connect_library' }); return 1; }
  switch (sub) {
    case 'where':
      out({ event: 'result', command: 'library_where', path: libPath(), library_id: scenario === 'otherlib' ? 'lib-other' : lib.library_id, reachable: true, filesystem: { kind: 'apfs', hard_links: true } });
      return 0;
    case 'list':
      out({ event: 'result', command: 'library_list', path: libPath(), library_id: lib.library_id, boards: libBoards(), not_linked: [], space_used_bytes: 94.1e9, space_saved_bytes: 412e6, space_logical_bytes: 94.5e9, space_linked_files: 6, filesystem: { kind: 'apfs', hard_links: true } });
      return 0;
    case 'show': {
      const b = libBoards().find((x) => x.board_key === arg) ?? libBoards()[0];
      out({ event: 'result', command: 'library_show', ...b, history: [
        { event: 'seen', utc: '2026-12-12T20:10:00Z', class: 'stock' },
        { event: 'backup', utc: '2026-12-12T20:40:00Z', kind: 'stock', checks: 'pass' },
        { event: 'write', utc: '2026-12-28T21:55:00Z', system: 'skyctl-os/v1.0.0', before: { class: 'stock' }, verified: true, backup: { made: true } }], ids_seen: [] });
      return 0;
    }
    case 'check':
      await sleep(50);
      out({ event: 'result', command: 'library_check', results: libBoards().map((b) => ({ board_key: b.board_key, backup: b.stock_backup, ok: true, message: '' })), all_ok: true });
      return 0;
    case 'adopt':
      out({ event: 'result', command: 'library_adopt', from: arg ?? '', report: { backups: ['documents-backup'], fingerprints: 1, releases: 3, copied: true, skipped: [] } });
      return 0;
    case 'import': {
      if (scenario === 'import_bad') { out({ event: 'error', code: 'backup_unexpected', message: 'This backup does not look like the stock system of this box.', next_code: 'none' }); return 1; }
      for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'import', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 90e6 }); await sleep(30); }
      out({ event: 'result', command: 'library_import', imported: true, label: 'Imported: not made by SkyCtl Imager', report: { board_key: argv.includes('--board') ? val('--board') : null, backup: '2026-12-28T22-00-stock', checks: [
        { id: 'size', ok: true, detail: "Exactly the size of this board's storage." }, { id: 'layout', ok: true, detail: 'A GPT with the factory system partitions.' }, { id: 'stock', ok: true, detail: 'It is the factory system.' }] } });
      return 0;
    }
    case 'bind':
      out({ event: 'result', command: 'library_bind', board_key: val('--board'), backup: arg, bound_by: 'person' });
      return 0;
    default:
      out({ event: 'error', code: 'unsupported', message: 'fake cli: library ' + sub });
      return 1;
  }
}

async function identifyCommand() {
  const box = val('--box');
  if (box !== present()) { await sleep(20000); out({ event: 'error', code: 'no_box', message: 'no box seen', next_code: 'retry' }); return 1; }
  if (scenario === 'bootmissing') { out({ event: 'error', code: 'boot_files_missing', message: 'The boot files are missing and could not be fetched.', next_code: 'connect_internet' }); return 1; }
  if (scenario === 'crash') { process.stderr.write("error: the program died without an event\n"); return 2; }
  if (scenario === 'two_boxes') { out({ event: 'error', code: 'two_boxes', message: 'Two boxes answered at once.', next_code: 'unplug_one' }); return 1; }
  if (box === 'asiair-plus-cm4') { info('rpiboot_rom_seen'); await sleep(60); info('rpiboot_disk_seen'); }
  const base = { event: 'result', command: 'identify', box, strength: 'hardware', unidentified: false, library: true, plan: { backup: 'auto', firmware: 'library', way_back: true }, token_valid_secs: 1800 };
  if (box === 'asiair-plus-rk3568') {
    const known = scenario === 'known';
    out({ ...base, strength: 'interim', board_key: KEY_RK, last4: 'c3f0', known, nickname: known ? 'Shed box' : null, stock_backup: known ? { ...stockSummary, origin: 'imported' } : null, on_disk_now: null, plan: { backup: 'none: this box is flash only', firmware: 'none', way_back: known } });
    return 0;
  }
  if (scenario === 'new' || scenario === 'noway') { out({ ...base, board_key: KEY_NEW, last4: '4a07', known: false, nickname: null, stock_backup: null, on_disk_now: null, token: 'id-0c77', disk: { id: 'sim0', model: 'CM4 eMMC', size_bytes: 31.3e9 } }); return 0; }
  if (scenario === 'known_nostock') { out({ ...base, board_key: KEY_NEW, last4: '4a07', known: true, nickname: null, stock_backup: null, on_disk_now: { class: 'ours', system: 'nightbase/v2026.12', since_utc: '2026-12-20T10:00:00Z' }, token: 'id-91aa' }); return 0; }
  const od = scenario === 'other_disk' ? { class: 'other', system: null, since_utc: '2026-12-28T10:00:00Z' } : { class: 'ours', system: 'skyctl-os/v1.0.0', since_utc: '2026-12-28T21:55:00Z' };
  out({ ...base, board_key: KEY_PIER, last4: '91d2', known: true, nickname: 'Pier box', stock_backup: stockSummary, on_disk_now: od, last_seen_utc: '2026-12-28T21:55:00Z', token: 'id-5e1b' });
  return 0;
}

async function libFlash() {
  if (has('--elevate')) { out({ event: 'elevate', state: 'asking' }); await sleep(40); out({ event: 'elevate', state: 'granted' }); }
  const mode = scenario;
  if (mode === 'noway' && !has('--i-understand-no-way-back-to-factory')) { out({ event: 'error', code: 'no_way_back_to_factory', message: 'The library has no factory system backup of this board and the box does not hold it.', next_code: 'none' }); return 2; }
  if (mode === 'library_lost') { await sleep(60); out({ event: 'error', code: 'library_lost', message: 'The library went away during the run.', next_code: 'connect_library' }); return 3; }
  const doBackup = async (kind) => {
    const folder = join(libPath(), 'boards', 'x', 'backups', `2026-12-28T22-00-${kind}`);
    info('backup_started', 'Making the backup first.', { folder });
    for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'backup', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 35e6 }); await sleep(30); stopIfCancelled(); }
    out({ event: 'progress', phase: 'verify_backup', done_bytes: 1000, total_bytes: 1000, bytes_per_sec: 150e6 });
    info('backup_done', 'kept', { folder });
  };
  if (mode === 'other_disk' || mode === 'factory_changed') {
    const code = mode === 'other_disk' ? 'other_disk_backup' : 'factory_changed_backup';
    info('disk_class', 'A partition table with 3 partitions; a Linux root file system; no Nightbase release file', { class: 'other' });
    out({ event: 'prompt', code, message: 'This box holds something we do not know.', seconds: 3 });
    for (let s = 3; s >= 1 && !skipBackup; s--) { out({ event: 'gate_tick', remaining: s }); await sleep(600); stopIfCancelled(); }
    if (skipBackup) out({ event: 'phase', code, state: 'done', message: 'declined', elapsed_secs: 0 });
    else await doBackup('other');
  } else if (mode === 'new') {
    info('disk_class', 'The factory system', { class: 'stock' });
    await doBackup('stock');
    out({ event: 'gate', passed: true, identity8: '7c41e0a9', checks: GATE_OK });
    out({ event: 'prompt', code: 'gate_pause', message: 'Writing starts in 2 seconds', seconds: 2 });
    for (let s = 2; s >= 1; s--) { out({ event: 'gate_tick', remaining: s }); await sleep(150); stopIfCancelled(); }
    info('gate_passed');
  } else {
    info('disk_class', 'One of our systems', { class: 'ours', system: 'skyctl-os/v1.0.0' });
    out({ event: 'phase_skipped', code: 'backup', message: 'No backup needed.', reason: 'ours_not_backed_up' });
  }
  if (mode === 'drop') { out({ event: 'error', code: 'disconnected', message: 'The disk went away during the write', next_code: 'power_cycle_and_retry' }); return 1; }
  for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'write', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 24e6 }); await sleep(30); }
  for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'read_back', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 36e6 }); await sleep(30); }
  out({ event: 'prompt', code: 'remove_nrpiboot', message: 'Remove the short and power cycle.' });
  out({ event: 'result', command: 'flash', bytes_written: 1000, read_back_bytes: 1000, written_sha256: 'c'.repeat(64) });
  return 0;
}

async function main() {
  switch (cmd) {
    case 'library': return libraryCommand();
    case 'identify': return identifyCommand();
    case 'boxes':
      out({ event: 'result', command: 'boxes', boxes: [
        { id: 'asiair-plus-rk3568', name: 'ASIAIR Plus (RK3568)', supported: true }, { id: 'asiair-plus-cm4', name: 'ASIAIR Plus (CM4)', supported: true },
        { id: 'raspberry-pi', name: 'Raspberry Pi 4 / 5', supported: true }, { id: 'touptek-stellavita', name: 'ToupTek StellaVita', supported: false, untested: true }, { id: 'asiair-pro', name: 'ASIAIR Pro', supported: false }], signing: 'unsigned_build' });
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
        { id: '/dev/disk0', model: 'APPLE SSD', size_bytes: 1e12, bus: 'nvme', eligible: false, reasons: [{ code: 'system_disk', message: 'it holds the running system' }], mounts: [] }], min_bytes: 8e9, max_bytes: 2.2e12 });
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
    case 'restore': {
      if (has('--elevate')) { out({ event: 'elevate', state: 'asking' }); await sleep(30); out({ event: 'elevate', state: 'granted' }); }
      if (scenario === 'wrong_board') { out({ event: 'error', code: 'wrong_board', message: 'This backup belongs to board 4a07, not to the one connected (91d2).', next_code: 'none' }); return 1; }
      if (has('--stock')) info('restore_stock', 'The factory system backup of this board goes back.', { backup: stockEntry.id });
      for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'write', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 24e6 }); await sleep(30); stopIfCancelled(); }
      for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'read_back', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 36e6 }); await sleep(30); }
      out({ event: 'result', command: 'restore', bytes_written: 1000, read_back_bytes: 1000, written_sha256: 'd'.repeat(64) });
      return 0;
    }
    case 'flash':
    case 'backup': {
      if (cmd === 'flash' && has('--disk') && (has('--backup-card') || has('--backup-to'))) {
        // A Raspberry Pi card with the optional backup: the copy first, then the write; no gate, no pause.
        if (has('--elevate')) { out({ event: 'elevate', state: 'asking' }); await sleep(40); out({ event: 'elevate', state: 'granted' }); }
        if (scenario === 'nospace') { out({ event: 'error', code: 'backup_no_space', message: 'The backup needs about 21.0 GB and there is 3.0 GB free where it goes. Nothing was written.', next_code: 'retry_without_backup' }); return 1; }
        const folder = has('--backup-card') ? join(val('--library'), 'boards/card-1a2b3c4d/backups/20261231T120000-card') : join(val('--backup-to'), 'raspberry-pi-20261231T120000-ab12');
        info('backup_estimate', 'Backing up the card first.');
        info('backup_started', 'Reading the whole disk into a backup.', { folder });
        for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'backup', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 35e6 }); await sleep(40); stopIfCancelled(); }
        out({ event: 'progress', phase: 'verify_backup', done_bytes: 1000, total_bytes: 1000, bytes_per_sec: 150e6 });
        info('backup_done', 'kept', { folder });
        for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'write', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 24e6 }); await sleep(40); }
        for (let i = 1; i <= 4; i++) { out({ event: 'progress', phase: 'read_back', done_bytes: i * 250, total_bytes: 1000, bytes_per_sec: 36e6 }); await sleep(40); }
        out({ event: 'result', command: 'flash', bytes_written: 1000, read_back_bytes: 1000, written_sha256: 'c'.repeat(64) });
        return 0;
      }
      if (has('--library') && cmd === 'flash') return libFlash();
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
// Like the real program, end when the command is done even if the window keeps standard input open.
const finalCode = await main();
process.stdout.write('', () => process.exit(finalCode));
