// Drives the built page in Chromium with a stand-in for the Tauri shell that runs the fake command
// line (test-support/fake-cli.mjs). Checks the flows end to end: what is shown, which command lines
// are run, what goes into the settings file.  node scripts/e2e.mjs   (needs `npm run build` first)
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
const shell = { scenario: 'happy', pickFile: '', lookups: 0, found: 2, opened: [], remembered: null, noReleases: false, runs: {}, free: 1e12 };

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
        ssh_keys: [{ file: '~/.ssh/id_ed25519.pub', key: KEY }], cli_path: cli, cli_version: '0.1.0', cli_error: null, window_version: '0.1.0', os: 'macos', sim_args: null, remembered: shell.remembered ?? {} };
    case 'save_remembered': shell.remembered = a.value; return;
    case 'write_settings': { const d = mkdtempSync(join(work, 'skyctl-imager-settings-')); const f = join(d, 'settings.json'); writeFileSync(f, JSON.stringify(a.value)); return f; }
    case 'remove_settings': rmSync(dirname(a.path), { recursive: true, force: true }); return;
    case 'cli_start': {
      const p = spawn(process.execPath, [cli, ...a.args], { env: { ...process.env, FAKE_SCENARIO: shell.scenario, FAKE_LOG: log, FAKE_NO_RELEASES: shell.noReleases ? '1' : '' }, stdio: ['pipe', 'pipe', 'pipe'] });
      shell.runs[a.id] = p;
      let buf = ''; let err = '';
      p.stdout.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { const line = buf.slice(0, i); buf = buf.slice(i + 1); page.evaluate(([id, line]) => window.__emit('cli-line', { id, line }), [a.id, line]).catch(() => {}); } });
      p.stderr.on('data', (d) => (err += d));
      p.on('close', (code) => page.evaluate(([id, code, e]) => window.__emit('cli-exit', { id, code, stderr: e }), [a.id, code, err]).catch(() => {}));
      return;
    }
    case 'cli_stdin': { const p = shell.runs[a.id]; if (p) { p.stdin.write(a.text); if (a.close) p.stdin.end(); } return; }
    case 'cli_kill': shell.runs[a.id]?.kill(); return;
    case 'pick_file': case 'pick_folder': return shell.pickFile;
    case 'pick_key_file': return null;
    case 'list_folders': return [];
    case 'reveal': return;
    case 'free_space': return shell.free;
    case 'open_logs': shell.opened.push('logs'); return '/x/logs';
    case 'open_url': shell.opened.push(a.url); return;
    case 'open_privacy_pane': shell.opened.push('pane:' + a.which); return;
    case 'resolve_local': shell.lookups += 1; return shell.lookups >= shell.found ? '192.168.1.23' : null;
    case 'save_report': return join(work, 'report.jsonl');
    default: throw new Error('shim: ' + cmd);
  }
}

const runs = () => (existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)) : []);
const text = (page, t, timeout = 15000) => page.getByText(t, { exact: false }).first().waitFor({ timeout });
const click = (page, name, o = {}) => page.getByRole('button', { name, ...o }).first().click();
let failures = 0;
async function test(name, fn) {
  rmSync(log, { force: true });
  Object.assign(shell, { scenario: 'happy', lookups: 0, found: 2, opened: [], remembered: null, pickFile: '', noReleases: false, free: 1e12 });
  const page = await newPage();
  try { await fn(page); console.log('ok   ', name); } catch (e) { failures++; console.log('FAIL ', name, '\n', e.message); await page.screenshot({ path: join(work, `fail-${failures}.png`) }); console.log('      screenshot', join(work, `fail-${failures}.png`)); }
  await page.context().close();
}

async function toSettings(page, which) {
  await click(page, /ASIAIR Plus, CM4/); await click(page, 'Next');
  await click(page, /Install a system/); await click(page, 'Next');
  await text(page, 'Which system?');
  await text(page, 'Nightbase only');
  await click(page, which); await text(page, 'Downloaded, checked'); await click(page, 'Next');
  await text(page, 'Name on the network');
}
async function fillSettings(page) {
  await click(page, 'Next'); // General -> Login
  await page.fill('#f-password', 'correct horse');
  await click(page, 'Next'); // -> Wi-Fi
  await page.fill('#f-hotspotPassword', 'field-wifi-pw');
  await click(page, 'Next'); await click(page, 'Next'); // -> Advanced -> confirm
  await text(page, 'Back up, check, then erase and write');
}
async function chooseBackupFolder(page) {
  const keep = shell.pickFile;
  shell.pickFile = join(work, 'chosen-backups');
  await click(page, 'Choose a folder');
  await text(page, 'chosen-backups');
  shell.pickFile = keep;
}
async function startInstall(page) {
  await chooseBackupFolder(page);
  await page.getByRole('button', { name: /^Once the backup passes/ }).click();
  await page.getByRole('button', { name: /^I keep the backup/ }).click();
  await click(page, 'Back up, check, erase and write');
  await text(page, 'Open the box and short');
  await click(page, 'Look for the box');
}

await test('CM4 install with SkyCtl OS: one run, the gate pause, done, the box is found, Open SkyCtl', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'Erasing and writing in');
  await text(page, 'Writing the new system');
  await text(page, 'Written and checked');
  await text(page, 'Found at');
  await click(page, 'Open SkyCtl');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.ok(r.argv.includes('--backup-to') && r.argv.includes('--elevate') && r.argv.includes('--real-disks') && r.argv.includes('--i-understand-disk-erased'));
  assert.equal(r.settings.system, 'skyctl');
  assert.match(r.settings.password_hash, /^\$6\$/);
  assert.ok(!JSON.stringify(r.settings).includes('correct horse'), 'the login password reached the settings file');
  assert.equal(r.settings.wifi_password, 'field-wifi-pw');
  assert.equal(r.settings.antenna, 'external');
  assert.equal(r.settings.ssh_key, KEY);
  assert.match(shell.opened[0], /^http:\/\/asiair-cm4-[0-9a-f]{4}\.local:8080$/);
  assert.ok(!JSON.stringify(shell.remembered).includes('field-wifi-pw') && !JSON.stringify(shell.remembered).includes('$6$'), 'a secret was remembered');
  assert.ok(runs().some((x) => x.argv.includes('download')), 'the release was downloaded by the CLI');
});

await test('Nightbase only: kind base, no Open SkyCtl button', async (page) => {
  await toSettings(page, /Nightbase only/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'Found at');
  assert.equal(await page.getByRole('button', { name: 'Open SkyCtl' }).count(), 0);
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.settings.system, 'base');
  assert.equal(r.settings.user_name, 'astro');
});

await test('A local bundle file works, either kind', async (page) => {
  shell.pickFile = join(work, 'my-skyctl-bundle.tar');
  await click(page, /ASIAIR Plus, CM4/); await click(page, 'Next');
  await click(page, /Install a system/); await click(page, 'Next');
  await text(page, 'Use a file');
  await click(page, /Choose a \.tar/);
  await text(page, 'SkyCtl OS (kind: skyctl)');
  await click(page, 'Next');
  await text(page, 'Name on the network');
  assert.ok(runs().some((x) => x.argv.includes('--offline') && x.argv.includes(shell.pickFile)));
});

await test('A bundle that does not check is refused on the system screen', async (page) => {
  shell.pickFile = join(work, 'broken.tar');
  await click(page, /ASIAIR Plus, CM4/); await click(page, 'Next');
  await click(page, /Install a system/); await click(page, 'Next');
  await click(page, /Choose a \.tar/);
  await text(page, 'manifest.json is missing');
  assert.equal(await page.getByRole('button', { name: 'Next' }).isDisabled(), true);
});

await test('No release published yet: the list is empty, "Use a file" still works', async (page) => {
  shell.noReleases = true;
  await click(page, /ASIAIR Plus, CM4/); await click(page, 'Next');
  await click(page, /Install a system/); await click(page, 'Next');
  await text(page, 'No release is published');
  shell.pickFile = join(work, 'x-nightbase.tar');
  await click(page, /Choose a \.tar/);
  await text(page, 'Nightbase only (kind: base)');
});

await test('The gate refuses: the backup is kept, the override needs every tick and the typed code', async (page) => {
  shell.scenario = 'refuse';
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'Stopped before writing');
  await click(page, /Use it anyway/);
  await text(page, 'Erase the box with a backup that failed its checks');
  assert.equal(await page.getByRole('button', { name: 'Erase with this backup' }).isDisabled(), true);
  await page.getByRole('button', { name: /does not look like ZWO/ }).click();
  assert.equal(await page.getByRole('button', { name: 'Erase with this backup' }).isDisabled(), true, 'the code is still missing');
  await page.fill('#f-ovcode', '7c41e0a9');
  shell.scenario = 'happy';
  await click(page, 'Erase with this backup');
  await text(page, 'Written and checked');
  const o = runs().find((x) => x.argv.includes('--confirm-unexpected'));
  assert.equal(o.argv[o.argv.indexOf('--confirm-unexpected') + 1], '7c41e0a9');
  assert.ok(o.argv.includes('--i-understand-backup-unexpected') && o.argv.includes('--backup'));
  assert.match(o.argv[o.argv.indexOf('--backup') + 1], /asiair-plus-cm4-20261228T120000-ab12$/);
});

await test('Stop during the 10 second pause: cancelled, nothing written', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'Erasing and writing in');
  await click(page, 'Stop before writing');
  await text(page, 'Stopped');
  await text(page, 'Nothing was written', 15000).catch(async () => text(page, 'Stopped before anything was written'));
});

await test('The cable drops mid-write: Write again uses the backup of this run, no new backup', async (page) => {
  shell.scenario = 'drop';
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'The box was disconnected while writing');
  shell.scenario = 'happy';
  await click(page, 'Write again');
  await text(page, 'Written and checked');
  const again = runs().filter((x) => x.argv.includes('flash')).at(-1);
  assert.ok(again.argv.includes('--backup') && !again.argv.includes('--backup-to'));
});

await test('Settings are checked on the right tab, and "Remember" keeps no secret', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await page.fill('#f-hostname', 'Bad Name');
  await click(page, 'Next'); await click(page, 'Next'); await click(page, 'Next'); await click(page, 'Next');
  await text(page, 'Lower-case letters, digits');
  await page.fill('#f-hostname', 'my-box');
  await fillSettingsAfterFix(page);
});
async function fillSettingsAfterFix(page) {
  await click(page, 'Login'); await page.fill('#f-password', 'a-long-password');
  await click(page, /Wi-Fi hotspot/); await page.fill('#f-hotspotPassword', 'field-wifi-pw');
  await click(page, 'Advanced'); await click(page, 'Next');
  await text(page, 'Back up, check, then erase and write');
  assert.equal(shell.remembered.hostname, 'my-box');
  assert.ok(!JSON.stringify(shell.remembered).includes('a-long-password'));
}

await test('Write another box suggests a new name', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  const first = await page.inputValue('#f-hostname');
  await fillSettings(page); await startInstall(page);
  await text(page, 'Found at');
  await click(page, 'Write another box');
  await text(page, 'Name on the network');
  assert.notEqual(await page.inputValue('#f-hostname'), first);
});

await test('Show the commands turns the RUNS bar on', async (page) => {
  assert.equal(await page.locator('.cmdbar').count(), 0);
  await page.getByText('Show the commands').click();
  await text(page, 'skyctl-imager --json boxes');
});

await test('Raspberry Pi: the card list greys what the tool refuses, the disk id is passed exactly', async (page) => {
  await click(page, /Raspberry Pi 4/); await click(page, 'Next');
  await click(page, /Install a system/); await click(page, 'Next');
  await click(page, /SkyCtl OS/); await text(page, 'Downloaded, checked'); await click(page, 'Next');
  await click(page, 'Next'); await page.fill('#f-password', 'correct horse');
  await click(page, 'Next'); await page.fill('#f-hotspotPassword', 'field-wifi-pw');
  await click(page, 'Next'); await click(page, 'Next');
  await text(page, 'Which card or drive?');
  await text(page, 'Not eligible: it holds the running system');
  await click(page, /SD card in a USB reader/); await click(page, 'Next');
  await page.getByRole('button', { name: /^Everything on this disk/ }).click();
  await click(page, 'Erase and write');
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.argv[r.argv.indexOf('--disk') + 1], '/dev/disk4');
});

await test('The unit no longer runs ZWO: the firmware is asked for, then the write goes on with the run\'s own backup', async (page) => {
  shell.scenario = 'nofw';
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'The USB 3 firmware is not in this backup');
  shell.scenario = 'happy';
  shell.pickFile = '/Volumes/D/backup-stock/asiair-plus-cm4-1';
  await click(page, /Choose the stock backup folder/);
  await text(page, 'Written and checked');
  const again = runs().filter((x) => x.argv.includes('flash')).at(-1);
  assert.ok(again.argv.includes('--backup') && !again.argv.includes('--backup-to'));
  assert.equal(again.argv[again.argv.indexOf('--firmware-from') + 1], '/Volumes/D/backup-stock/asiair-plus-cm4-1');
  assert.equal(shell.remembered.firmware_from, '/Volumes/D/backup-stock/asiair-plus-cm4-1');
});

await test('An existing backup is chosen, its check is shown, and the firmware folder is passed', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await page.getByRole('button', { name: /^Use an existing backup/ }).click();
  shell.pickFile = '/Volumes/D/nightbase-before';
  await click(page, /Choose the backup folder/);
  await page.getByRole('button', { name: /^Once the backup passes/ }).click();
  await page.getByRole('button', { name: /^I keep the backup/ }).click();
  await click(page, 'Check the backup, erase and write');
  await text(page, 'Open the box and short');
  await click(page, 'Look for the box');
  await text(page, 'Written and checked');
  const r = runs().find((x) => x.argv.includes('flash'));
  assert.equal(r.argv[r.argv.indexOf('--backup') + 1], '/Volumes/D/nightbase-before');
  assert.ok(!r.argv.includes('--backup-to'));
  await text(page, 'The backup you chose: it passed its checks');
});

await test('macOS keeps the elevated copy out of the drive: the window says what to grant and opens the pane', async (page) => {
  shell.scenario = 'blocked';
  await click(page, /ASIAIR Plus, CM4/); await click(page, 'Next');
  await click(page, /Install a system/); await click(page, 'Next');
  shell.pickFile = '/Volumes/D/skyctl-os.tar';
  await page.locator('[data-act="choose-file"]').click();
  await text(page, 'Checked');
  await click(page, 'Next');
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'macOS does not let the app read your drive');
  await text(page, 'Full Disk Access');
  await click(page, 'Open Full Disk Access');
  assert.deepEqual(shell.opened, ['pane:full_disk']);
  assert.ok(!runs().some((x) => x.argv.includes('flash')), 'nothing was run');
  shell.scenario = 'happy';
  await click(page, 'Check again');
  await text(page, 'Written and checked');
});

await test('Verify: a connected CM4 is compared without erasing anything, and the plan and next steps are shown', async (page) => {
  await click(page, /ASIAIR Plus, CM4/); await click(page, 'Next');
  await click(page, /Check the written disk/); await click(page, 'Next');
  await click(page, /SkyCtl OS/); await text(page, 'Downloaded, checked'); await click(page, 'Next');
  await text(page, 'Name on the network');
  await click(page, 'Next');
  await page.fill('#f-password', 'correct horse');
  await click(page, 'Next');
  await page.fill('#f-hotspotPassword', 'field-wifi-pw');
  await click(page, 'Next'); await click(page, 'Next');
  await text(page, 'Open the box and short');
  await click(page, 'Look for the box');
  await text(page, 'The disk matches');
  await text(page, 'Unplug the USB-C cable.');
  const r = runs().find((x) => x.argv.includes('verify'));
  assert.ok(r.argv.includes('--on-disk') && r.argv.includes('--elevate') && r.argv.includes('--settings'));
  assert.ok(!r.argv.includes('--i-understand-disk-erased') && !r.argv.includes('--backup') && !r.argv.includes('--backup-to'));
});

await test('A new backup needs a folder the person chose, remembered; too little room refuses the run', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await text(page, 'not chosen yet');
  assert.ok(await page.getByRole('button', { name: 'Back up, check, erase and write' }).first().isDisabled());
  await chooseBackupFolder(page);
  assert.equal(shell.remembered.backup_to, join(work, 'chosen-backups'));
  shell.free = 10e9;
  await page.getByRole('button', { name: /^Once the backup passes/ }).click();
  await page.getByRole('button', { name: /^I keep the backup/ }).click();
  await click(page, 'Back up, check, erase and write');
  await text(page, 'Open the box and short');
  await click(page, 'Look for the box');
  await text(page, 'needs 32.');
  assert.ok(!runs().some((x) => x.argv.includes('flash')));
});

await test('Typing keeps the caret: a password holds every key, a text field keeps its caret in the middle', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await page.fill('#f-hostname', 'abcd');
  await page.evaluate(() => document.getElementById('f-hostname').setSelectionRange(2, 2));
  await page.keyboard.type('xy');
  assert.equal(await page.inputValue('#f-hostname'), 'abxycd');
  await click(page, 'Next');
  await page.click('#f-password');
  await page.keyboard.type('correct horse 123');
  assert.equal(await page.inputValue('#f-password'), 'correct horse 123');
  await page.evaluate(() => document.getElementById('f-password').setSelectionRange(3, 3));
  await page.keyboard.type('-');
  assert.equal(await page.inputValue('#f-password'), 'cor-rect horse 123');
  await click(page, 'Next');
  await page.click('#f-hotspotPassword');
  await page.keyboard.type('field-wifi-pw');
  assert.equal(await page.inputValue('#f-hotspotPassword'), 'field-wifi-pw');
});

await test('The boot files are fetched by the window first; offline is its own screen; a chosen folder is passed on', async (page) => {
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'Erasing and writing in');
  const r = runs();
  const bi = r.findIndex((x) => x.argv.includes('boot-files'));
  const fi = r.findIndex((x) => x.argv.includes('flash'));
  assert.ok(bi >= 0 && fi > bi, 'boot-files ran before flash');
  assert.ok(!r[fi].argv.includes('--boot-files'));
});
await test('Boot files offline: its own title, the folder choice, Try again, the logs folder opens', async (page) => {
  shell.scenario = 'offline';
  await toSettings(page, /SkyCtl OS/);
  await fillSettings(page);
  await startInstall(page);
  await text(page, 'The boot files could not be downloaded');
  assert.equal(await page.getByText('This build cannot do that').count(), 0);
  await click(page, 'Open the logs folder');
  await page.waitForFunction(() => true);
  assert.ok(shell.opened.includes('logs'));
  shell.pickFile = join(work, 'my-boot-files');
  await click(page, 'Choose a boot-files folder');
  await text(page, 'my-boot-files');
  assert.equal(shell.remembered.boot_files, join(work, 'my-boot-files'));
  shell.scenario = 'happy';
  await click(page, 'Try again');
  await text(page, 'Erasing and writing in');
  const r = runs();
  assert.ok(r.some((x) => x.argv.includes('boot-files') && x.argv.includes('--dir') && x.argv.includes(join(work, 'my-boot-files'))));
  assert.ok(r.some((x) => x.argv.includes('flash') && x.argv.includes('--boot-files') && x.argv.includes(join(work, 'my-boot-files'))));
});

await browser.close();
console.log(failures ? `${failures} failed` : 'all passed');
process.exit(failures ? 1 : 0);
