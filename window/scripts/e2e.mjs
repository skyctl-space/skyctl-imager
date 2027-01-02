// Drives the built page in Chromium with a stand-in for the Tauri shell that runs the fake command
// line (test-support/fake-cli.mjs). Checks the flows end to end: what is shown, which command lines
// are run, what goes into the settings file.  node scripts/e2e.mjs   (needs `npm run build` first)
// Every screen of docs/mockups/library-2026-12-28 (L01 to L12) and the error screens is walked here.
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const cli = join(root, 'test-support/fake-cli.mjs');
const work = mkdtempSync(join(process.env.TMPDIR || tmpdir(), 'imager-e2e-'));
const log = join(work, 'cli.log');
const KEY = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExample me@laptop';
const libdir = join(work, 'Astro Backups', 'SkyCtl Library');
const shell = { scenario: 'happy', box: 'asiair-plus-cm4', pickFile: '', lookups: 0, found: 2, opened: [], remembered: null, noReleases: false, runs: {}, free: 1e12, fs: 'apfs', library: null, boardNames: {}, oldHome: null };

const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {});

async function newPage() {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 730 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => { throw e; });
  await page.exposeFunction('__shim', async (cmd, argsJson) => JSON.stringify(((await handle(page, cmd, JSON.parse(argsJson))) ?? null)));
  await page.addInitScript(() => {
    const l = {};
    window.__emit = (n, p) => (l[n] || []).forEach((cb) => cb({ payload: p }));
    window.__TAURI__ = {
      core: { invoke: async (c, a) => JSON.parse(await window.__shim(c, JSON.stringify(a || {}))) },
      event: { listen: async (n, cb) => { (l[n] = l[n] || []).push(cb); return () => {}; } },
    };
  });
  await page.goto(pathToFileURL(join(root, 'ui/dist/index.html')).href);
  return page;
}

async function handle(page, cmd, a) {
  switch (cmd) {
    case 'home_info':
      return { app_home: join(work, 'home'), backups: join(work, 'home/Backups'), fingerprints: join(work, 'home/Fingerprints'), releases: join(work, 'home/Releases'),
        ssh_keys: [{ file: '~/.ssh/id_ed25519.pub', key: KEY }], cli_path: cli, cli_version: '0.1.0', cli_error: null, window_version: '0.1.0', os: 'macos', sim_args: null, remembered: shell.remembered ?? {},
        library: shell.library, board_names: shell.boardNames, board_hostnames: shell.boardHostnames ?? {}, old_home: shell.oldHome ?? { path: join(work, 'home'), backups: 0, fingerprints: 0, releases: 0 } };
    case 'set_library': shell.library = { library: a.path, library_id: a.libraryId }; return;
    case 'clear_library': shell.library = null; return;
    case 'save_board_hostname': shell.boardHostnames = { ...(shell.boardHostnames ?? {}), [a.key]: a.name }; return null;
    case 'save_board_name': shell.boardNames = { ...shell.boardNames, [a.key]: a.name }; return shell.boardNames;
    case 'folder_facts': return { path: a.path, exists: existsSync(a.path), is_library: existsSync(join(a.path, 'library.json')), free: shell.free, fs: shell.fs };
    case 'save_remembered': shell.remembered = a.value; return;
    case 'write_settings': { const d = mkdtempSync(join(work, 'skyctl-imager-settings-')); const f = join(d, 'settings.json'); writeFileSync(f, JSON.stringify(a.value)); return f; }
    case 'remove_settings': rmSync(dirname(a.path), { recursive: true, force: true }); return;
    case 'cli_start': {
      const p = spawn(process.execPath, [cli, ...a.args], { env: { ...process.env, FAKE_SCENARIO: shell.scenario, FAKE_BOX: shell.box, FAKE_LOG: log, FAKE_NO_RELEASES: shell.noReleases ? '1' : '' }, stdio: ['pipe', 'pipe', 'pipe'] });
      shell.runs[a.id] = p;
      let buf = ''; let err = '';
      p.stdout.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const line = buf.slice(0, i); buf = buf.slice(i + 1); page.evaluate(([id, line]) => window.__emit('cli-line', { id, line }), [a.id, line]).catch(() => {}); } });
      p.stderr.on('data', (d) => (err += d));
      p.on('close', (code) => page.evaluate(([id, code, e]) => window.__emit('cli-exit', { id, code, stderr: e }), [a.id, code, err]).catch(() => {}));
      return;
    }
    case 'cli_stdin': { const p = shell.runs[a.id]; if (p && p.stdin.writable) { p.stdin.write(a.text); if (a.close) p.stdin.end(); } return; }
    case 'cli_kill': shell.runs[a.id]?.kill(); return;
    case 'pick_file': case 'pick_folder': return shell.pickFile;
    case 'pick_key_file': return null;
    case 'list_folders': return [];
    case 'reveal': case 'ui_ready': return;
    case 'free_space': return shell.free;
    case 'open_logs': shell.opened.push('logs'); return '/x/logs';
    case 'open_url': shell.opened.push(a.url); return;
    case 'open_privacy_pane': shell.opened.push('pane:' + a.which); return;
    case 'resolve_local': shell.lookups += 1; return shell.lookups >= shell.found ? '192.168.1.23' : null;
    case 'save_report': { const f = join(work, 'report.jsonl'); writeFileSync(f, a.text); return f; }
    default: throw new Error('shim: ' + cmd);
  }
}

const runs = () => (existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((x) => x.argv) : []);
const stdinLines = () => (existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((x) => x.stdin).map((x) => x.stdin) : []);
const text = (page, t, timeout = 15000) => page.getByText(t, { exact: false }).first().waitFor({ timeout });
const click = (page, name, o = {}) => page.getByRole('button', { name, ...o }).first().click();
const SERIALS = ['00000000e2a691d2', '00000000e2a64a07', '5c1e7a90c3f0'];
const noSerial = async (page) => {
  const t = await page.locator('body').innerText();
  for (const s of SERIALS) assert.ok(!t.includes(s), `a whole board id is on the screen: ${s}`);
};
let failures = 0;
function makeLibrary() {
  mkdirSync(libdir, { recursive: true });
  writeFileSync(join(libdir, 'library.json'), JSON.stringify({ library_id: 'lib-test1' }));
}
async function test(name, fn, o = {}) {
  if (process.env.E2E_ONLY && !name.includes(process.env.E2E_ONLY)) return;
  rmSync(log, { force: true });
  rmSync(join(work, 'Astro Backups'), { recursive: true, force: true });
  Object.assign(shell, { scenario: 'happy', box: 'asiair-plus-cm4', lookups: 0, found: 2, opened: [], remembered: null, pickFile: '', noReleases: false, free: 1.2e12, fs: 'apfs', boardNames: {}, boardHostnames: {}, oldHome: null, library: null, ...(o.shell ?? {}) });
  if (o.library !== false) { makeLibrary(); shell.library = { library: libdir, library_id: 'lib-test1' }; }
  const page = await newPage();
  try { await fn(page); console.log('ok   ', name); } catch (e) { failures++; console.log('FAIL ', name, '\n', e.message); await page.screenshot({ path: join(work, `fail-${failures}.png`) }); console.log('      screenshot', join(work, `fail-${failures}.png`)); }
  await page.context().close();
}

// ---- the main path, as helpers
async function connected(page, what) { await text(page, what); }
async function toSystem(page) { await click(page, 'Next'); await text(page, 'Which system?'); await text(page, 'Ready'); }
async function fillNamePassword(page, pw = 'correct horse') {
  await click(page, 'Next'); await text(page, 'Name and password');
  await page.fill('#f-password', pw);
}
async function toGo(page) { await click(page, 'Next'); await text(page, /Ready to write/); }
const tick = async (page) => page.locator('.acklist .chk').first().click();

// ---------------------------------------------------------------- L01
await test('L01 first launch: a folder, its file system, the library is made, remembered, and Connect follows', async (page) => {
  await text(page, "Where should SkyCtl Imager keep your boxes' data?");
  assert.equal(await page.getByRole('button', { name: 'Use this folder' }).isDisabled(), true);
  shell.pickFile = libdir;
  await click(page, 'Choose a folder');
  await text(page, 'Identical files are kept once');
  await text(page, 'about 38 boxes');
  await click(page, 'Use this folder');
  await text(page, 'Connect your box');
  assert.equal(shell.library.library, libdir);
  assert.equal(shell.library.library_id, 'lib-test1');
  assert.ok(runs().some((x) => x.argv.includes('init') && x.argv.includes(libdir)));
  assert.ok(!runs().some((x) => x.argv.includes('adopt')), 'nothing is adopted when nothing was found');
}, { library: false });

await test('L01 the old Documents folder is offered, and only taken when ticked', async (page) => {
  await text(page, 'Found in Documents/SkyCtl Imager');
  shell.pickFile = libdir;
  await click(page, 'Choose a folder');
  await text(page, 'Room for backups');
  await text(page, '1 backup, 1 fingerprint, 3 downloaded releases');
  await text(page, 'backups of our own systems are left where they are');
  await click(page, 'Use this folder');
  await text(page, 'Known board');
  const ad = runs().find((x) => x.argv.includes('adopt'));
  assert.ok(ad, 'adopt ran');
  assert.ok(ad.argv.includes('--library') && ad.argv.includes(libdir));
}, { library: false, shell: { oldHome: { path: '/old/home', backups: 1, fingerprints: 1, releases: 3 } } });

await test('L01 FAT32 is refused with its reason, and nothing is made', async (page) => {
  shell.pickFile = libdir;
  await click(page, 'Choose a folder');
  await text(page, 'This drive cannot be the library');
  await text(page, 'formatted FAT32');
  assert.equal(await page.getByRole('button', { name: 'Use this folder' }).isDisabled(), true);
  assert.ok(!runs().some((x) => x.argv.includes('init')));
}, { library: false, shell: { fs: 'msdos' } });

await test('L01 exFAT gets plain copies and says so', async (page) => {
  shell.pickFile = libdir;
  await click(page, 'Choose a folder');
  await text(page, 'Identical files are kept as plain copies');
  assert.equal(await page.getByRole('button', { name: 'Use this folder' }).isDisabled(), false);
}, { library: false, shell: { fs: 'exfat' } });

await test('L01 the CLI refuses a FAT32 drive the preview did not know (library_unfit): its words are shown', async (page) => {
  shell.scenario = 'fat32';
  shell.pickFile = libdir;
  await click(page, 'Choose a folder');
  await text(page, 'Room for backups');
  await click(page, 'Use this folder');
  await text(page, 'formatted FAT32: a file of 4 GB or more');
  assert.equal(shell.library, null, 'no library was remembered');
}, { library: false, shell: { fs: 'apfs' } });

await test('L01 "I only write SD cards": the SD path, no library at all', async (page) => {
  await click(page, 'I only write SD cards');
  await text(page, 'Write an SD card for a Raspberry Pi');
  await text(page, 'SkyCtl OS');
  assert.equal(shell.library, null);
}, { library: false });

// ---------------------------------------------------------------- L02, L03, L04, L05, L06a: the main path
await test('L02 to L06a: a known board with one of our systems: no backup, the firmware from the library, the serial never shown', async (page) => {
  await text(page, 'Known board');
  await text(page, 'The factory system is in your library');
  await text(page, 'USB 3 firmware is in your library');
  await text(page, 'On it, last time: SkyCtl OS 1.0.0');
  await text(page, '\u202691d2');
  await noSerial(page);
  await toSystem(page);
  await fillNamePassword(page);
  await text(page, 'Hotspot off');
  await toGo(page);
  await text(page, 'Ready to write Pier box');
  await text(page, 'Back up what is on the box: not needed');
  await text(page, 'USB 3 firmware from your library, into the system');
  assert.equal(await page.getByRole('button', { name: /Erase the box and write/ }).isDisabled(), true);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'Written and checked');
  await text(page, 'Found at');
  // The phone apps: Android opens its releases page in the browser; the iPhone one is text, not a link.
  await text(page, 'Control it from your phone');
  await text(page, 'iPhone and iPad: coming soon');
  assert.equal(await page.getByRole('button', { name: /iPhone/ }).count(), 0);
  await click(page, 'Get it for Android');
  assert.deepEqual(shell.opened, ['https://github.com/skyctl-space/skyctl-android/releases']);
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.ok(r.argv.includes('--library') && r.argv.includes(libdir) && r.argv.includes('--identified') && r.argv.includes('id-5e1b'));
  assert.ok(r.argv.includes('--i-understand-disk-erased') && r.argv.includes('--elevate'));
  assert.ok(!r.argv.includes('--backup-to') && !r.argv.includes('--backup') && !r.argv.includes('--i-understand-no-way-back-to-factory'));
  assert.equal(r.settings.no_hotspot, true);
  assert.equal(r.settings.wifi_name, '');
  assert.equal(r.settings.ssh_key, KEY);
  assert.ok(!JSON.stringify(r.settings).includes('correct horse'));
  assert.ok(!runs().some((x) => x.argv.includes('boot-files') && runs().indexOf(x) > runs().indexOf(r)), 'the box is not looked for again');
  assert.ok(runs().some((x) => x.argv.includes('download') && x.argv.includes(join(libdir, 'releases'))), 'the release is kept in the library');
  await noSerial(page);
});

await test('The commands bar and the saved report show the last four of a board id, never the whole', async (page) => {
  await text(page, 'Known board');
  await page.getByText('Show the commands').click();
  await click(page, /Back to the factory system/); await click(page, 'Next');
  await text(page, 'Put the factory system back on Pier box');
  await text(page, '--board');
  const bar = await page.locator('.cmdbar').innerText();
  assert.ok(!bar.includes('00000000e2a691d2'), bar);
  await tick(page);
  await click(page, 'Erase the box and put the factory system back');
  await text(page, 'Backup put back and checked');
  await click(page, 'Save a report');
  const rep = readFileSync(join(work, 'report.jsonl'), 'utf8');
  assert.ok(!rep.includes('00000000e2a691d2') && !rep.includes('e2a691d2'.padStart(16, '0')), 'a whole id is in the report');
});

await test('L03b L06b: a new board is named, backed up first (gate and pause), then written; the name is kept', async (page) => {
  await text(page, 'A new box');
  await text(page, 'First, a backup of the factory system goes into your library');
  await page.fill('#f-nick', 'Garden box');
  await toSystem(page);
  await fillNamePassword(page);
  await toGo(page);
  await text(page, 'Ready to write Garden box');
  await text(page, 'Copy the factory system into your library and check it');
  await text(page, 'Back up the factory system');
  await tick(page);
  await click(page, 'Back up, then erase and write');
  await text(page, 'Written and checked');
  assert.equal(shell.boardNames['cm4:serial:00000000e2a64a07'], 'Garden box');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.ok(r.argv.includes('id-0c77') && !r.argv.includes('--backup-to'));
}, { shell: { scenario: 'new' } });

// ---------------------------------------------------------------- L07
await test('L07a: the disk is neither factory nor ours: a countdown, Skip sends skip-backup, no copy is made', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'This box holds something we do not know');
  await text(page, /Copying starts in \d+ second/);
  await text(page, 'Nothing has been erased');
  await click(page, 'Skip the copy');
  await text(page, 'Written and checked');
  assert.deepEqual(stdinLines(), ['skip-backup']);
  assert.equal(await page.getByText('Backing up what is on the box').count(), 0);
}, { shell: { scenario: 'other_disk' } });

await test('L07a: not skipped, the copy is made (and called what it is, not the factory system)', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'This box holds something we do not know');
  await text(page, 'Written and checked');
  assert.deepEqual(stdinLines(), []);
}, { shell: { scenario: 'other_disk' } });

await test('L07a: the factory system changed: its own prompt, Stop leaves the box as it is', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'The factory system changed');
  await click(page, 'Stop');
  await text(page, 'Stopped');
}, { shell: { scenario: 'factory_changed' } });

await test('L07b: no factory system backup and not the factory system on the box: the red screen, its tick, and the flag', async (page) => {
  await text(page, 'Known board');
  await text(page, 'No factory system backup in your library');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await text(page, 'There is no way back to the factory system for this box');
  await text(page, 'it holds Nightbase 2026.12');
  const go = page.getByRole('button', { name: 'Erase without a way back to the factory system' });
  assert.equal(await go.isDisabled(), true);
  await page.getByRole('button', { name: /I understand there is no way back/ }).click();
  await go.click();
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.ok(r.argv.includes('--i-understand-no-way-back-to-factory'));
}, { shell: { scenario: 'known_nostock' } });

await test('L07b learned from the command line: no_way_back_to_factory, "Show me", the tick, a second run with the flag', async (page) => {
  await text(page, 'A new box');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, 'Back up, then erase and write');
  await text(page, 'There is no way back to the factory system for this box');
  assert.ok(!runs().find((x) => x.argv.includes('flash')).argv.includes('--i-understand-no-way-back-to-factory'));
  await click(page, 'Show me');
  await text(page, 'I understand there is no way back');
  await page.getByRole('button', { name: /I understand there is no way back/ }).click();
  await click(page, 'Erase without a way back to the factory system');
  await text(page, 'Written and checked', 20000).catch(() => {});
  const f = runs().filter((x) => x.argv.includes('flash'));
  assert.equal(f.length, 2);
  assert.ok(f[1].argv.includes('--i-understand-no-way-back-to-factory'));
}, { shell: { scenario: 'noway' } });

// ---------------------------------------------------------------- L08
await test('L08 Advanced: hotspot off by default, on reveals its fields and goes into the settings; Reset restores the defaults', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page);
  await click(page, 'Advanced');
  await text(page, 'Nothing here needs changing.');
  await text(page, 'USB 3 firmware');
  await text(page, 'In your library');
  await text(page, 'Kept, 12 Dec');
  await page.locator('[data-act="hotspot-switch"]').click();
  await page.fill('#f-hotspotPassword', 'field-wifi-pw');
  await page.fill('#f-hotspotName', 'Night-Field');
  await click(page, 'Done');
  await text(page, 'Hotspot on');
  await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.settings.wifi_name, 'Night-Field');
  assert.equal(r.settings.wifi_password, 'field-wifi-pw');
  assert.ok(!JSON.stringify(shell.remembered).includes('field-wifi-pw'));
});

await test('The name a board was given is suggested again when the same board is written; a new board gets a random one', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page);
  const first = await page.inputValue('#f-hostname');
  assert.match(first, /^asiair-cm4-[0-9a-f]{4}$/);
  await page.fill('#f-hostname', 'pier-cm4');
  await click(page, 'Next'); await text(page, /Ready to write/);
  assert.equal(Object.values(shell.boardHostnames).join(), 'pier-cm4');
  // The same board again (a new start of the window): the name it had, still editable, not marked as a suggestion.
  await page.reload();
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page);
  assert.equal(await page.inputValue('#f-hostname'), 'pier-cm4');
  assert.equal(await page.getByText('Suggested', { exact: true }).count(), 0);
  await page.fill('#f-hostname', 'pier-2');
  assert.equal(await page.inputValue('#f-hostname'), 'pier-2');
});

await test('L08 Advanced: home Wi-Fi is optional, needs the country, shows or hides its password, goes into the settings and is never remembered', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page);
  await click(page, 'Advanced');
  await text(page, 'Home Wi-Fi');
  assert.equal(await page.locator('#f-homeName').count(), 0);
  await page.locator('[data-act="home-switch"]').click();
  await page.fill('#f-homeName', 'Casa 5G');
  await page.fill('#f-homePassword', 'home-wifi-key-1');
  assert.equal(await page.locator('#f-homePassword').getAttribute('type'), 'password');
  await page.locator('[data-act="home-show"]').click();
  assert.equal(await page.locator('#f-homePassword').getAttribute('type'), 'text');
  await click(page, 'Done');
  await text(page, 'Home Wi-Fi on');
  await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.settings.home_wifi_name, 'Casa 5G');
  assert.equal(r.settings.home_wifi_password, 'home-wifi-key-1');
  assert.ok(!JSON.stringify(shell.remembered).includes('home-wifi-key-1'));
  assert.equal(shell.remembered.home_wifi_name, 'Casa 5G');
});

await test('L08 Advanced "Reset to defaults" turns the hotspot off again', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page);
  await click(page, 'Advanced');
  await page.locator('[data-act="hotspot-switch"]').click();
  await text(page, 'Hotspot name');
  await click(page, 'Reset to defaults');
  assert.equal(await page.locator('#f-hotspotName').count(), 0);
});

// ---------------------------------------------------------------- L09
await test('L09 back to the factory system: one confirmation, restore --library --board --stock with the token', async (page) => {
  await text(page, 'Known board');
  await click(page, /Back to the factory system/); await click(page, 'Next');
  await text(page, 'Put the factory system back on Pier box');
  await text(page, 'Checked today');
  assert.equal(await page.getByRole('button', { name: 'Erase the box and put the factory system back' }).isDisabled(), true);
  await tick(page);
  await click(page, 'Erase the box and put the factory system back');
  await text(page, 'Backup put back and checked');
  const r = runs().find((x) => x.argv.includes('restore'));
  assert.ok(r.argv.includes('--stock') && r.argv.includes('--board') && r.argv.includes('cm4:serial:00000000e2a691d2'));
  assert.ok(r.argv.includes('--identified') && r.argv.includes('id-5e1b') && r.argv.includes('--library'));
});

await test('A factory system backup is refused on another board: wrong_board, no override offered', async (page) => {
  await text(page, 'Known board');
  await click(page, /Back to the factory system/); await click(page, 'Next');
  await tick(page);
  await click(page, 'Erase the box and put the factory system back');
  await text(page, 'This backup belongs to another box');
  assert.equal(await page.getByText(/use it anyway|override it/i).count(), 0);
  assert.equal(await page.getByRole('button', { name: /^Erase/ }).count(), 0);
}, { shell: { scenario: 'wrong_board' } });

// ---------------------------------------------------------------- L10
await test('L10a the library view: boards, the factory copy, the history, the space; "Put back" asks for the box and refuses another', async (page) => {
  await text(page, 'Known board');
  await click(page, 'Library');
  await text(page, 'Your library');
  await text(page, 'Pier box'); await text(page, 'Shed box'); await text(page, 'Imported');
  await text(page, 'Saved by keeping identical files once');
  await text(page, '412 MB');
  await text(page, 'Wrote SkyCtl OS 1.0.0 over the factory system');
  await text(page, 'Backed up the factory system, checked: every check passed');
  await click(page, 'Check everything');
  await text(page, 'Every check passed');
  await noSerial(page);
  await click(page, /Shed box/);
  await text(page, 'Factory system (imported)');
  await click(page, /Pier box/);
  await click(page, 'Put back');
  await text(page, 'Put the factory system back on Pier box');
});

await test('L10a "Put back" for a board that is not the one connected is refused (wrong_board in the window too)', async (page) => {
  await click(page, 'Library');
  await text(page, 'Your library');
  await click(page, /Shed box/);
  await click(page, 'Put back');
  await text(page, 'This backup belongs to another box');
  await text(page, 'There is no way to override this');
});

await test('L10b the library is not connected: USB flows wait, the SD path is offered; plugging it back and "Look again" goes on', async (page) => {
  await text(page, 'Your library is not connected');
  await text(page, 'cannot be found');
  assert.ok(!runs().some((x) => x.argv.includes('identify')), 'no box was looked for without the library');
  makeLibrary();
  await click(page, 'Look again');
  await text(page, 'Connect your box');
}, { library: false, shell: { library: { library: join(work, 'Astro Backups', 'SkyCtl Library'), library_id: 'lib-test1' } } });

await test('L10b another library at the same place is not taken for the old one', async (page) => {
  await text(page, 'Your library is not connected');
  await text(page, 'A different library is at that place now.');
}, { shell: { scenario: 'otherlib' } });

await test('L10b "Write an SD card instead" does not need the library', async (page) => {
  await text(page, 'Your library is not connected');
  await click(page, 'Write an SD card instead');
  await text(page, 'Write an SD card for a Raspberry Pi');
}, { library: false, shell: { library: { library: join(work, 'Astro Backups', 'SkyCtl Library'), library_id: 'lib-test1' } } });

// ---------------------------------------------------------------- L11
await test('L11 the SD-card path: three choices, no library, no board, the disk id passed exactly', async (page) => {
  await text(page, 'Listening for a box');
  await click(page, 'Write an SD card');
  await text(page, 'Write an SD card for a Raspberry Pi');
  await text(page, 'SkyCtl OS 0.1.0');
  assert.equal(await page.getByRole('button', { name: 'Erase the card and write' }).isDisabled(), true);
  await page.locator('.pick', { hasText: 'Card or drive' }).getByRole('button', { name: 'Change' }).click();
  await click(page, 'Not offered (1)');
  await text(page, "this computer's own disk");
  await click(page, /SD card in a USB reader/); await click(page, 'Next');
  await click(page, 'Download'); await text(page, 'in your library');
  await text(page, 'Write an SD card for a Raspberry Pi');
  await text(page, '/dev/disk4');
  await page.locator('.pick', { hasText: 'Name and password' }).getByRole('button', { name: 'Change' }).click();
  await page.fill('#f-password', 'correct horse');
  await page.fill('#f-passwordAgain', 'correct horse');
  await click(page, 'Next');
  await text(page, 'Write an SD card for a Raspberry Pi');
  await text(page, 'password set');
  await text(page, 'Everything on SD card in a USB reader');
  await text(page, 'Back up this card first');
  await text(page, 'Read back and checked before anything is erased');
  await click(page, 'Erase the card and write');
  await text(page, 'The card is copied first, then erased');
  await page.getByRole('button', { name: /^Everything on this disk/ }).click();
  await click(page, 'Erase and write');
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.argv[r.argv.indexOf('--disk') + 1], '/dev/disk4');
  assert.ok(!r.argv.includes('--identified'));
  // The library is set, the card holds something: the backup is on by default and goes into the library.
  assert.ok(r.argv.includes('--backup-card') && r.argv[r.argv.indexOf('--library') + 1] === libdir);
  assert.ok(!runs().some((x) => x.argv.includes('library') && !x.argv.includes('where') && !x.argv.includes('list') && !x.argv.includes('show')), 'no library command was needed');
}, { shell: { box: 'none' } });

await test('L11b the backup of the card is a choice: one click turns it off, no library means a folder, a blank card gets no offer', async (page) => {
  await text(page, 'Listening for a box');
  await click(page, 'Write an SD card');
  await page.locator('.pick', { hasText: 'Card or drive' }).getByRole('button', { name: 'Change' }).click();
  await click(page, /SD card in a USB reader/); await click(page, 'Next');
  await click(page, 'Download'); await text(page, 'in your library');
  await text(page, 'Back up this card first');
  await click(page, 'Turn off');
  await text(page, 'Off: nothing is copied');
  await click(page, 'Turn on');
  await text(page, 'Kept in your library');
  await click(page, 'Turn off');
  await page.locator('.pick', { hasText: 'Name and password' }).getByRole('button', { name: 'Change' }).click();
  await page.fill('#f-password', 'correct horse');
  await page.fill('#f-passwordAgain', 'correct horse');
  await click(page, 'Next');
  await text(page, 'Write an SD card for a Raspberry Pi');
  await click(page, 'Erase the card and write');
  await text(page, 'None: the card is erased as it is');
  await page.getByRole('button', { name: /^Everything on this disk/ }).click();
  await click(page, 'Erase and write');
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.ok(!r.argv.includes('--backup-card') && !r.argv.includes('--backup-to') && !r.argv.includes('--library'));
}, { shell: { box: 'none' } });

await test('L11c without a library the backup is off until a folder is chosen; a full destination stops before any write and offers to go on without it', async (page) => {
  await text(page, 'Your library is not connected');
  await click(page, 'Write an SD card instead');
  await page.locator('.pick', { hasText: 'Card or drive' }).getByRole('button', { name: 'Change' }).click();
  await click(page, /SD card in a USB reader/); await click(page, 'Next');
  await click(page, 'Download'); await text(page, 'ready');
  await text(page, 'No library or backup folder is chosen');
  shell.pickFile = join(work, 'cards');
  await click(page, 'Choose a folder');
  await text(page, 'Kept in');
  await page.locator('.pick', { hasText: 'Name and password' }).getByRole('button', { name: 'Change' }).click();
  await page.fill('#f-password', 'correct horse');
  await page.fill('#f-passwordAgain', 'correct horse');
  await click(page, 'Next');
  await click(page, 'Erase the card and write');
  await page.getByRole('button', { name: /^Everything on this disk/ }).click();
  await click(page, 'Erase and write');
  await text(page, 'There is not room for the backup of the card');
  await text(page, 'Nothing was written to the card');
  let r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.argv[r.argv.indexOf('--backup-to') + 1], join(work, 'cards'));
  shell.scenario = 'happy';
  await click(page, 'Write without a backup');
  await text(page, 'Written and checked');
  r = runs().filter((x) => x.argv.includes('flash')).at(-1);
  assert.ok(!r.argv.includes('--backup-to') && !r.argv.includes('--backup-card'));
}, { library: false, shell: { scenario: 'nospace', library: { library: join(work, 'Astro Backups', 'SkyCtl Library'), library_id: 'lib-test1' } } });

// ---------------------------------------------------------------- L12
await test('L12 import: the file is chosen, checked and kept; the library lists it', async (page) => {
  await click(page, 'Library');
  await text(page, 'Your library');
  shell.pickFile = join(work, 'shed-box-full.img.zst');
  await click(page, 'Import a backup');
  await text(page, 'Imported: not made by SkyCtl Imager');
  assert.equal(await page.getByRole('button', { name: 'Check and keep it' }).isDisabled(), true);
  await click(page, 'Choose a file');
  await text(page, 'shed-box-full.img.zst');
  await click(page, 'Check and keep it');
  await text(page, 'Size');
  await text(page, 'Partition table and layout');
  const r = runs().find((x) => x.argv.includes('import'));
  assert.ok(r.argv.includes(shell.pickFile) && r.argv.includes('--library') && r.argv.includes('--box'));
  await click(page, 'Done');
  await text(page, 'Your library');
});

await test('L12 an import the checks refuse: the reason is shown and nothing is kept', async (page) => {
  await click(page, 'Library');
  shell.pickFile = join(work, 'other.img');
  await click(page, 'Import a backup');
  await click(page, 'Choose a file');
  await click(page, 'Check and keep it');
  await text(page, 'does not look like the stock system');
}, { shell: { scenario: 'import_bad' } });

await test('The RK3568 is flash only: the identified screen says so, an import is offered, the red Go, the dry run, the three ticks', async (page) => {
  await text(page, 'This box is flash only');
  await click(page, 'More');
  await text(page, 'Import a backup');
  await click(page, 'More');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await text(page, 'There is no way back to the factory system for this box');
  await page.getByRole('button', { name: /I understand there is no way back/ }).click();
  await click(page, 'Continue');
  await text(page, 'There is no way back with this tool');
  await page.getByRole('button', { name: /^No backup of the box/ }).click();
  await page.getByRole('button', { name: /^To go back to the factory system/ }).click();
  await page.getByRole('button', { name: /^The picture partition/ }).click();
  await page.fill('#f-typed', 'I understand');
  await click(page, 'Write, no way back');
  await text(page, 'Written and checked');
  const f = runs().find((x) => x.argv.includes('flash'));
  assert.ok(f.argv.includes('--i-understand-no-way-back'));
  assert.ok(runs().some((x) => x.argv.includes('plan') && x.argv.includes('--settings')));
}, { shell: { box: 'asiair-plus-rk3568' } });

await test('The RK3568 with an imported backup has a way back: no red screen, the dry run goes on to the write', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await text(page, 'Ready to write Shed box');
  assert.equal(await page.getByText('There is no way back to the factory system for this box').count(), 0);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'Written and checked');
}, { shell: { box: 'asiair-plus-rk3568', scenario: 'known' } });

// ---------------------------------------------------------------- the errors that have no mockup
await test('two_boxes: the Connect screen says so and Look again listens again', async (page) => {
  await text(page, 'Two boxes are connected');
  await text(page, 'Unplug one of the two boxes');
  shell.scenario = 'happy';
  await click(page, 'Look again');
  await text(page, 'Known board');
}, { shell: { scenario: 'two_boxes' } });

await test('identify that exits with an error and no event shows the error screen, never "listening" for ever', async (page) => {
  await text(page, 'The box could not be read');
  await text(page, 'the program died without an event');
  shell.scenario = 'happy';
  await click(page, 'Look again');
  await text(page, 'Known board');
}, { shell: { scenario: 'crash' } });

await test('boot_files_missing: its own screen, Try again fetches them', async (page) => {
  await text(page, 'The boot files are missing');
  shell.scenario = 'happy';
  await click(page, 'Try again');
  await text(page, 'Known board');
}, { shell: { scenario: 'bootmissing' } });

await test('boot files that cannot be downloaded (offline) are the same screen', async (page) => {
  await text(page, 'The boot files are missing');
}, { shell: { scenario: 'offline' } });

await test('library_lost during a run: its own screen, nothing erased, Look again', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'Your library went away');
  await text(page, 'Nothing was erased');
}, { shell: { scenario: 'library_lost' } });

await test('The cable drops mid-write: Write again runs the same command, the library decides the backup', async (page) => {
  await text(page, 'Known board');
  await toSystem(page); await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'The box was disconnected while writing');
  shell.scenario = 'happy';
  await click(page, 'Write again');
  await text(page, 'Written and checked');
  assert.equal(runs().filter((x) => x.argv.includes('flash')).length, 2);
}, { shell: { scenario: 'drop' } });

// ---------------------------------------------------------------- the rest of the page
await test('Settings are checked, and "Remember" keeps no secret', async (page) => {
  await text(page, 'Known board');
  await toSystem(page);
  await click(page, 'Next');
  await page.fill('#f-hostname', 'Bad Name');
  await click(page, 'Next');
  await text(page, 'Lower-case letters, digits');
  await page.fill('#f-hostname', 'my-box');
  await page.fill('#f-password', 'a-long-password');
  await click(page, 'Next');
  await text(page, /Ready to write/);
  assert.equal(shell.remembered.hostname, 'my-box');
  assert.ok(!JSON.stringify(shell.remembered).includes('a-long-password'));
});

await test('Write another box goes back to Connect with a new name', async (page) => {
  await text(page, 'Known board');
  await toSystem(page);
  await click(page, 'Next');
  const first = await page.inputValue('#f-hostname');
  await page.fill('#f-password', 'correct horse');
  await click(page, 'Next'); await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'Found at');
  await click(page, 'Write another box');
  await text(page, 'Connect your box');
  await text(page, 'Known board');
  await click(page, 'Next'); await click(page, 'Next');
  assert.notEqual(await page.inputValue('#f-hostname'), first);
});

await test('Typing keeps the caret: a password holds every key, a text field keeps its caret in the middle', async (page) => {
  await text(page, 'Known board');
  await toSystem(page);
  await click(page, 'Next');
  await page.fill('#f-hostname', 'abcd');
  await page.evaluate(() => document.getElementById('f-hostname').setSelectionRange(2, 2));
  await page.keyboard.type('xy');
  assert.equal(await page.inputValue('#f-hostname'), 'abxycd');
  await page.click('#f-password');
  await page.keyboard.type('correct horse 123');
  assert.equal(await page.inputValue('#f-password'), 'correct horse 123');
  await page.evaluate(() => document.getElementById('f-password').setSelectionRange(3, 3));
  await page.keyboard.type('-');
  assert.equal(await page.inputValue('#f-password'), 'cor-rect horse 123');
});

await test('A local bundle file works; a bundle that does not check is refused', async (page) => {
  await text(page, 'Known board');
  await click(page, 'Next');
  await text(page, 'Which system?');
  shell.pickFile = join(work, 'my-skyctl-bundle.tar');
  await click(page, /Use a file/);
  await text(page, 'SkyCtl OS (kind: skyctl)');
  assert.ok(runs().some((x) => x.argv.includes('--offline') && x.argv.includes(shell.pickFile)));
  shell.pickFile = join(work, 'broken.tar');
  await click(page, /Use a file/);
  await text(page, 'manifest.json is missing');
  assert.equal(await page.getByRole('button', { name: 'Next' }).isDisabled(), true);
});

await test('macOS keeps the elevated copy out of the drive: the window says what to grant and opens the pane', async (page) => {
  shell.scenario = 'blocked';
  await text(page, 'Known board');
  shell.pickFile = '/Volumes/D/skyctl-os.tar';
  await click(page, 'Next');
  await click(page, /Use a file/);
  await text(page, 'Checked');
  await fillNamePassword(page); await toGo(page);
  await tick(page);
  await click(page, /Erase the box and write/);
  await text(page, 'macOS does not let the app read your drive');
  await click(page, 'Open Full Disk Access');
  assert.deepEqual(shell.opened, ['pane:full_disk']);
  assert.ok(!runs().some((x) => x.argv.includes('flash')), 'nothing was run');
});

await test('Show the commands turns the RUNS bar on', async (page) => {
  await text(page, 'Known board');
  assert.equal(await page.locator('.cmdbar').count(), 0);
  await page.getByText('Show the commands').click();
  await text(page, 'skyctl-imager --json');
});

await test('The wording: the maker is never named on a built screen except the trademark line', async (page) => {
  await text(page, 'Known board');
  const t = await page.locator('main').innerText();
  assert.ok(!/ZWO/i.test(t), t);
});

await browser.close();
console.log(failures ? `${failures} failed` : 'all passed');
process.exit(failures ? 1 : 0);
