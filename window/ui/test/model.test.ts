import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  type Chosen, type Release, type Settings, etaText, failureOf, newRun, passwordMismatches, reduceEvent, releaseChoices, rememberable, rememberedCountry, suggestedCountry, runScreen, settingsFile, speed, suggestName, systemKind, systemName, notFoundAdvice, hotspotNameFor, followBox, validateSettings, validHostname,
} from '../src/model.ts';

const settings = (o: Partial<Settings> = {}): Settings => ({
  hostname: 'asiair-cm4-7f3a', hostnameSuggested: true, hotspotNameSuggested: false, timezone: 'Europe/Madrid', password: 'hunter2hunter2', sshKeys: [{ key: 'ssh-ed25519 AAAA me@x', label: '', on: true }],
  hotspotOn: true, hotspotName: 'Field', hotspotPassword: 'wifi-pass-1', passwordAgain: 'hunter2hunter2', hotspotPasswordAgain: 'wifi-pass-1', homeOn: false, homeName: '', homePassword: '', againSeen: { password: false, hotspotPassword: false }, country: 'ES', countryChosen: true, band: 'a', channel: null, antenna: 'external', formatData: false, remember: true, ...o,
});

test('suggested names are the box type plus four hex letters and never repeat the last one', () => {
  assert.match(suggestName('asiair-plus-cm4'), /^asiair-cm4-[0-9a-f]{4}$/);
  assert.match(suggestName('asiair-plus-rk3568'), /^asiair-rk-[0-9a-f]{4}$/);
  assert.match(suggestName('raspberry-pi'), /^pi-[0-9a-f]{4}$/);
  const seq = [0, 0, 0, 0, 0.5, 0.5, 0.5, 0.5];
  let i = 0;
  const n = suggestName('raspberry-pi', () => seq[i++ % seq.length], ['pi-0000']);
  assert.equal(n, 'pi-8888');
  assert.ok(validHostname(n));
});

test('hostnames are labels', () => {
  for (const ok of ['a', 'asiair-cm4-7f3a', 'x1']) assert.ok(validHostname(ok), ok);
  for (const bad of ['', '-a', 'a-', 'A', 'a.b', 'a b', 'x'.repeat(64)]) assert.ok(!validHostname(bad), bad);
});

test('settings are checked like the command line checks them, with the tab to show', () => {
  assert.deepEqual(validateSettings(settings(), 'skyctl', false), []);
  const p = validateSettings(settings({ hostname: 'Bad Name', hotspotPassword: 'short', country: '' }), 'skyctl', false);
  assert.deepEqual(p.map((x) => [x.field, x.tab]), [['hostname', 'General'], ['hotspotPassword', 'Wi-Fi hotspot'], ['country', 'Wi-Fi hotspot']]);
  // Nightbase only needs a password or a key: SSH is on.
  const none = validateSettings(settings({ password: '', sshKeys: [] }), 'base', false);
  assert.equal(none[0].field, 'password');
  assert.deepEqual(validateSettings(settings({ password: '' }), 'base', false), []);
  assert.equal(validateSettings(settings({ password: 'short' }), 'skyctl', false)[0].field, 'password');
});

test('the settings file has the hash, never the password, and the box-specific keys', () => {
  const f = settingsFile(settings(), 'skyctl', '$6$abc$def', 'asiair-plus-cm4');
  const text = JSON.stringify(f);
  assert.ok(!text.includes('hunter2hunter2'), 'the login password must not be written');
  assert.equal(f.password_hash, '$6$abc$def');
  assert.equal(f.antenna, 'external');
  assert.equal(f.system, 'skyctl');
  assert.equal(f.channel, undefined, 'the channel is left out unless chosen');
  const pi = settingsFile(settings({ channel: 36 }), 'base', '', 'raspberry-pi');
  assert.equal(pi.antenna, undefined);
  assert.equal(pi.channel, 36);
  assert.equal(pi.user_name, 'astro');
});

test('only what D10 allows is remembered: never a password, a hash or the hotspot password', () => {
  const r = rememberable(settings());
  const text = JSON.stringify(r);
  for (const secret of ['hunter2hunter2', 'wifi-pass-1', 'password']) assert.ok(!text.includes(secret), secret);
  assert.deepEqual(Object.keys(r).sort(), ['antenna', 'band', 'country', 'country_chosen', 'home_wifi_name', 'home_wifi_on', 'hostname', 'hotspot_name', 'hotspot_on', 'ssh_keys', 'timezone']);
});

const rel = (id: string, system: string, pub: string, version = '1'): Release => ({ id, system, title: id, version, published: pub });

test('the system choice offers SkyCtl OS and Nightbase only, from both repositories', () => {
  const rs = [rel('n-old', 'nightbase', '2026-01-01'), rel('s1', 'skyctl-os', '2026-03-01'), rel('n-new', 'nightbase', '2026-02-01'), rel('s0', 'skyctl-os', '2026-02-15')];
  assert.deepEqual(releaseChoices(rs, false).map((r) => r.id), ['s1', 'n-new']);
  assert.deepEqual(releaseChoices(rs, true).map((r) => r.id), ['s1', 's0', 'n-new', 'n-old']);
  assert.deepEqual(releaseChoices([], false), []);
});

test('the kind of a system comes from the bundle, then the release, then the title', () => {
  const c = (o: Partial<Chosen>): Chosen => ({ source: 'file', state: 'ready', ...o });
  assert.equal(systemKind(c({ kind: 'base', title: 'SkyCtl' })), 'base');
  assert.equal(systemKind(c({ kind: 'skyctl' })), 'skyctl');
  assert.equal(systemKind(c({ source: 'release', release: rel('x', 'nightbase', '') })), 'base');
  assert.equal(systemKind(c({ source: 'release', release: rel('x', 'skyctl-os', '') })), 'skyctl');
  assert.equal(systemKind(c({ title: 'Nightbase 2027.01' })), 'base');
  assert.equal(systemKind(c({ title: 'SkyCtl 1.0 on Nightbase' })), 'skyctl');
});

test('events fold into a run: stages, elevation, phases, the pause, the gate', () => {
  const r = newRun(['x'], 0);
  reduceEvent(r, { event: 'info', code: 'rpiboot_rom_seen', message: 'm' }, 4000);
  reduceEvent(r, { event: 'info', code: 'something_new', message: 'm' }, 5000);
  assert.deepEqual(r.stages, { rpiboot_rom_seen: 4 });
  assert.equal(runScreen(r), 'waiting');
  reduceEvent(r, { event: 'elevate', state: 'asking' }, 6000);
  assert.equal(runScreen(r), 'elevation');
  reduceEvent(r, { event: 'elevate', state: 'granted' }, 7000);
  reduceEvent(r, { event: 'progress', phase: 'backup', done_bytes: 10, total_bytes: 100, bytes_per_sec: 5 }, 8000);
  assert.equal(runScreen(r), 'backup');
  reduceEvent(r, { event: 'progress', phase: 'verify_backup', done_bytes: 100, total_bytes: 100 }, 9000);
  assert.ok(r.phases['backup'].endedAt !== undefined);
  reduceEvent(r, { event: 'gate', passed: true, identity8: '7c41e0a9', checks: [{ id: 'a', ok: true, message: 'm' }] }, 10_000);
  reduceEvent(r, { event: 'prompt', code: 'gate_pause', message: '', seconds: 10 }, 10_000);
  assert.equal(runScreen(r), 'gate');
  assert.equal(r.pause, 10);
  reduceEvent(r, { event: 'gate_tick', remaining: 7 }, 13_000);
  assert.equal(r.pause, 7);
  reduceEvent(r, { event: 'info', code: 'gate_passed', message: '' }, 20_000);
  assert.equal(r.pause, undefined);
  assert.equal(runScreen(r), 'gate', 'until the write starts');
  reduceEvent(r, { event: 'progress', phase: 'write', done_bytes: 1, total_bytes: 10 }, 21_000);
  assert.equal(runScreen(r), 'write');
  reduceEvent(r, { event: 'progress', phase: 'read_back', done_bytes: 1, total_bytes: 10 }, 22_000);
  assert.equal(runScreen(r), 'readback');
  reduceEvent(r, { event: 'result', command: 'flash' }, 30_000);
  assert.equal(runScreen(r), 'done');
});

test('an error always wins, and the gate that failed keeps its checks', () => {
  const r = newRun([], 0);
  reduceEvent(r, { event: 'gate', passed: false, identity8: '7c41e0a9', checks: [{ id: 'stock', ok: false, overridable: true, message: 'x' }] }, 1);
  reduceEvent(r, { event: 'error', code: 'backup_unexpected', message: 'm', next: 'n' }, 2);
  assert.equal(runScreen(r), 'fail');
  const f = failureOf(r.error!, r.gate, 'cm4');
  assert.equal(f.kind, 'gate');
  assert.ok(f.overridable);
});

test('a failed check that is not overridable (checksum, size, identity) never offers the override link', () => {
  const gate = { passed: false, identity8: 'x', checks: [{ id: 'stock', ok: false, overridable: true, message: '' }, { id: 'checksums', ok: false, overridable: false, message: '' }] };
  assert.equal(failureOf({ event: 'error', code: 'backup_unexpected' }, gate, 'cm4').overridable, false);
  assert.equal(failureOf({ event: 'error', code: 'backup_unfit' }, { ...gate, checks: [] }, 'cm4').overridable, false, 'no failed check listed: nothing to override');
});

test('failures are chosen by code, with the right button', () => {
  const k = (code: string, extra = {}) => failureOf({ event: 'error', code, ...extra }, undefined, 'cm4');
  assert.equal(k('no_disk').kind, 'no_box');
  assert.equal(k('no_box').button.label, 'Look again');
  // Windows only: the box is listed but cannot be opened (no WinUSB driver bound to it).
  assert.equal(k('usb_driver_missing').kind, 'usb_driver');
  assert.equal(k('usb_driver_missing').button.label, 'Look again');
  assert.equal(k('refused').kind, 'wrong_disk');
  assert.equal(k('disconnected').button.label, 'Write again');
  assert.equal(k('cancelled').kind, 'cancelled');
  assert.equal(k('elevation_denied').kind, 'elevation');
  assert.equal(k('zwo_needed').kind, 'zwo');
  assert.equal(k('something_new').kind, 'generic');
  assert.equal(failureOf({ event: 'error', code: 'verify' }, undefined, 'cm4', 2).button.label, 'Try another cable or port');
});

test('time left comes from a ten second average, not the last figure', () => {
  const r = newRun([], 0);
  for (let t = 0; t <= 20; t++) reduceEvent(r, { event: 'progress', phase: 'backup', done_bytes: t * (t < 10 ? 1e6 : 10e6), total_bytes: 1e9, bytes_per_sec: 1e6 }, t * 1000);
  const p = r.phases['backup'];
  assert.ok(speed(p, 20_000) > 9e6);
  assert.equal(etaText(600e6, 10e6), 'about 1 min');
  assert.equal(etaText(300e6, 10e6), 'under a minute');
  assert.equal(etaText(0, 10e6), 'nearly done');
  assert.equal(etaText(10, 0), 'working it out');
});

import { needBackupBytes, planStates } from '../src/model.ts';
import { newRun as nr, reduceEvent as re, runScreen as rs, failureOf as fo } from '../src/model.ts';

test('the plan, the steps, the wait countdown and the next steps of a run are kept', () => {
  const r = nr(['flash'], 0);
  re(r, { event: 'run_plan', message: 'This run will:', steps: [{ code: 'verify_bundle', message: 'Check the bundle.' }, { code: 'write', message: 'Write.' }] }, 1);
  re(r, { event: 'phase', code: 'wait_box', state: 'start', message: 'Waiting for the box' }, 2000);
  re(r, { event: 'wait', code: 'wait_box', elapsed_secs: 5, limit_secs: 300 }, 7000);
  assert.deepEqual(r.wait && [r.wait.elapsed, r.wait.limit], [5, 300]);
  re(r, { event: 'phase', code: 'wait_box', state: 'done', elapsed_secs: 9 }, 9000);
  assert.equal(r.wait, undefined);
  assert.equal(r.steps[0].elapsed, 9);
  re(r, { event: 'info', code: 'disk_selected', message: 'x', disk: '/dev/disk6' }, 9500);
  assert.equal(r.disk, '/dev/disk6');
  re(r, { event: 'next_steps', code: 'flash_next', message: 'Done.', steps: ['Unplug it.', 'Power it.'] }, 10000);
  assert.deepEqual(r.nextSteps?.steps, ['Unplug it.', 'Power it.']);
  assert.equal(r.plan?.steps.length, 2);
});

test('the check of an existing backup is shown but never takes the pause screen', () => {
  const r = nr(['flash', '--backup', '/b'], 0);
  re(r, { event: 'gate', passed: true, existing: true, identity8: 'd2585ece', checks: [{ id: 'checksums', ok: true, message: 'ok' }] }, 1);
  assert.equal(r.gate?.existing, true);
  assert.notEqual(rs(r), 'gate');
  const r2 = nr(['flash', '--backup-to', '/b'], 0);
  re(r2, { event: 'gate', passed: true, identity8: 'd2585ece', checks: [] }, 1);
  assert.equal(rs(r2), 'gate');
});

test('a verify run has its own screen and ends on verify_disk', () => {
  const r = nr(['--json', 'verify', '/x', '--disk', '/dev/disk6'], 0);
  assert.equal(rs(r), 'verify');
  re(r, { event: 'result', command: 'verify_disk', ok: true }, 5);
  assert.equal(rs(r), 'done');
});

test('a missing firmware asks for the stock backup; an unchecked write offers the check', () => {
  const missing = fo({ event: 'error', code: 'backup_unexpected' }, { passed: true, identity8: 'x', checks: [{ id: 'a', ok: true, message: 'm' }] }, 'cm4', 0, [{ code: 'firmware_missing' }]);
  assert.equal(missing.kind, 'firmware_needed');
  const other = fo({ event: 'error', code: 'backup_unexpected' }, { passed: false, identity8: 'x', checks: [{ id: 'a', ok: false, overridable: true, message: 'm' }] }, 'cm4', 0, []);
  assert.equal(other.kind, 'gate');
  const un = fo({ event: 'error', code: 'written_not_checked', next_code: 'eject_then_boot_or_verify' }, undefined, 'cm4');
  assert.equal(un.kind, 'unchecked');
  assert.equal(un.button.next, 'eject_then_boot_or_verify');
});

test('a new backup needs the disk plus 5 percent, and its folder is remembered', () => {
  assert.equal(needBackupBytes('asiair-plus-cm4'), Math.ceil(31.3e9 * 1.05));
  assert.equal(rememberable(settings(), undefined, '/Volumes/X/b').backup_to, '/Volumes/X/b');
});

test('missing boot files and an offline download have their own failure, not "This build cannot do that"', () => {
  const missing = fo({ event: 'error', code: 'no_backend', message: 'the boot file bootfiles.bin is missing in /x/usbboot-7def: run skyctl-imager boot-files' }, undefined, 'cm4');
  assert.equal(missing.kind, 'bootfiles');
  assert.equal(missing.button.label, 'Get the boot files');
  const offline = fo({ event: 'error', code: 'no_backend', message: 'download failed: dns error' }, undefined, 'cm4');
  assert.equal(offline.kind, 'bootfiles');
  assert.equal(offline.button.label, 'Try again');
  assert.equal(fo({ event: 'error', code: 'no_backend', message: 'no rpiboot on this build' }, undefined, 'cm4').kind, 'unsupported');
});

test('a boot-files run has its own screen and the folder is remembered as a path', () => {
  assert.equal(rs(nr(['--json', 'boot-files'], 0)), 'bootfiles');
  assert.equal(rememberable(settings(), undefined, undefined, '/Volumes/X/bf').boot_files, '/Volumes/X/bf');
});

test('every item of the run plan ends done, skipped with its reason, or failed: none is left blank', () => {
  const plan = { event: 'run_plan', message: 'This run will:', steps: [{ code: 'verify_bundle', message: 'a' }, { code: 'verify_backup', message: 'b' }, { code: 'wait_box', message: 'c' }, { code: 'write', message: 'd' }, { code: 'eject', message: 'e' }] };
  const evs = (x: object[]) => { const r = nr(['flash'], 0); [plan, ...x].forEach((e, i) => re(r, e as never, i)); return r; };
  const ph = (code: string, state: string, more = {}) => ({ event: 'phase', code, state, message: code, ...more });
  const whole = evs([ph('verify_bundle', 'start'), ph('verify_bundle', 'done', { elapsed_secs: 19 }), ph('verify_backup', 'skipped', { reason: 'already checked at 19:12 (1 h 3 min ago)' }), ph('wait_box', 'start'), ph('wait_box', 'done', { elapsed_secs: 0 }), ph('write', 'start'), ph('write', 'done', { elapsed_secs: 200 }), ph('eject', 'start'), ph('eject', 'done', { elapsed_secs: 1 }), { event: 'result', command: 'flash' }]);
  const states = planStates(whole);
  assert.deepEqual(states.map((s) => s.state), ['done', 'skipped', 'done', 'done', 'done']);
  assert.match(states[1].note ?? '', /already checked at 19:12/);
  // A run that fails mid-way: the running item is failed, the rest are "not run", never blank.
  const failed = evs([ph('verify_bundle', 'start'), ph('verify_bundle', 'done', { elapsed_secs: 1 }), ph('verify_backup', 'start'), { event: 'error', code: 'image_bad', message: 'x' }]);
  assert.deepEqual(planStates(failed).map((s) => s.state), ['done', 'failed', 'notrun', 'notrun', 'notrun']);
  // Not finished yet: only the future is "todo".
  assert.deepEqual(planStates(evs([ph('verify_bundle', 'start')])).map((s) => s.state), ['now', 'todo', 'todo', 'todo', 'todo']);
});

import { exitMessage } from '../src/libctl.ts';
test('a run that fails without an error event is told by the program\'s own last words', () => {
  assert.match(exitMessage(2, 'warning: x\nerror: unexpected argument \'--wait\' found\n\nUsage: ...'), /exit 2\): error: unexpected argument/);
  assert.match(exitMessage(3, ''), /without saying why/);
});

test('a password that differs from its confirmation is a mismatch; a match is not', () => {
  assert.deepEqual(passwordMismatches(settings()), []);
  assert.deepEqual(passwordMismatches(settings({ passwordAgain: 'hunter2hunter3' })), ['password']);
  assert.deepEqual(passwordMismatches(settings({ passwordAgain: '' })), ['password']);
  assert.deepEqual(passwordMismatches(settings({ hotspotPasswordAgain: 'nope' })), ['hotspotPassword']);
  // The hotspot password is not asked for when the hotspot is off.
  assert.deepEqual(passwordMismatches(settings({ hotspotOn: false, hotspotPasswordAgain: 'nope' })), []);
  assert.deepEqual(passwordMismatches(settings({ password: '', passwordAgain: '' })), []);
});

test('the confirmations never reach the settings file or the remembered values', () => {
  const s = settings({ passwordAgain: 'CONFIRM-ONE-xyz', hotspotPasswordAgain: 'CONFIRM-TWO-xyz' });
  for (const text of [JSON.stringify(settingsFile(s, 'base', '$6$h', 'asiair-plus-cm4')), JSON.stringify(rememberable(s))]) {
    assert.ok(!text.includes('CONFIRM-'), text);
  }
});

test('the chosen system is named once, in words: never the asset id, never the version three times', () => {
  const r: Release = { ...rel('skyctl-os-rpi-asiair-plus-cm4-0.1.0', 'skyctl-os', '2026-12-28', '0.1.0'), title: 'skyctl-os-rpi-asiair-plus-cm4-0.1.0', tag: 'v0.1.0-beta.1' };
  const chosen: Chosen = { source: 'release', release: r, state: 'ready', title: r.title, version: '0.1.0' };
  assert.equal(systemName(chosen), 'SkyCtl OS 0.1.0-beta.1');
  assert.equal(systemName({ source: 'release', release: { ...r, tag: undefined }, state: 'ready', title: r.title, version: '0.1.0' }), 'SkyCtl OS 0.1.0');
  assert.equal(systemName({ source: 'file', state: 'ready', title: 'Nightbase 2026.12.1', version: '2026.12.1' }), 'Nightbase 2026.12.1');
  assert.equal(systemName({ source: 'file', state: 'ready', kind: 'base', title: 'nightbase-rpi-2026.12.1', version: '2026.12.1' }), 'Nightbase 2026.12.1');
  assert.equal(systemName({ source: 'file', state: 'ready', path: '/x/y/mystery.tar' }), 'mystery.tar');
});

test('a wrong box is its own failure and the StellaVita is a CM4 flow', () => {
  const f = failureOf({ event: 'error', code: 'wrong_box', message: 'x --confirm-unexpected 7c41e0a9' }, undefined, 'cm4');
  assert.equal(f.kind, 'wrong_box');
  assert.equal(f.overridable, false);
  assert.match(suggestName('touptek-stellavita-cm4'), /^stella-cm4-[0-9a-f]{4}$/);
});

test('Costa Rica is offered and a chosen country reaches the settings file the command line reads', async () => {
  const { COUNTRIES } = await import('../src/model.ts');
  assert.ok(COUNTRIES.some(([c]) => c === 'CR'));
  assert.equal(settingsFile(settings({ country: 'CR' }), 'base', '$y$x', 'asiair-plus-cm4').country, 'CR');
});

test('the country is required with the hotspot, optional without, and always sent when chosen', () => {
  const on = validateSettings(settings({ country: '' }), 'skyctl', false);
  assert.ok(on.some((x) => x.field === 'country'));
  const off = validateSettings(settings({ country: '', hotspotOn: false }), 'skyctl', false);
  assert.ok(!off.some((x) => x.field === 'country'));
  assert.ok(validateSettings(settings({ country: 'XX', hotspotOn: false }), 'skyctl', false).some((x) => x.field === 'country'));
  assert.equal(settingsFile(settings({ country: 'CR', hotspotOn: false }), 'skyctl', '', 'asiair-plus-cm4').country, 'CR');
});

test('a remembered country counts only with the marker that the person chose it', () => {
  assert.equal(rememberedCountry({ country: 'CR', country_chosen: true }), 'CR');
  assert.equal(rememberedCountry({ country: 'US' }), '');
  assert.equal(rememberedCountry({ country: 'US', country_chosen: false }), '');
  assert.equal(rememberedCountry({ country: 'XX', country_chosen: true }), '');
});

test('a country that was never chosen is not remembered', () => {
  const r = rememberable(settings({ country: 'US', countryChosen: false }));
  assert.ok(!('country' in r) && !('country_chosen' in r));
  const c = rememberable(settings({ country: 'CR', countryChosen: true }));
  assert.equal(c.country, 'CR');
  assert.equal(c.country_chosen, true);
});

test('the time zone only suggests a listed country', () => {
  assert.equal(suggestedCountry('America/Costa_Rica'), 'CR');
  assert.equal(suggestedCountry('Europe/Madrid'), 'ES');
  assert.equal(suggestedCountry('UTC'), '');
  assert.equal(suggestedCountry('Antarctica/Troll'), '');
});

test('a new window starts with no country whatever the language, and applies a remembered one only when chosen', async () => {
  Object.defineProperty(globalThis, 'navigator', { value: { language: 'en-US' }, configurable: true });
  const { Controller, defaultSettings, makeApp } = await import('../src/app.ts');
  const d = defaultSettings();
  assert.equal(d.country, '');
  assert.equal(d.countryChosen, false);
  const run = (remembered: Record<string, unknown>) => {
    const app = makeApp();
    new Controller(app, () => {}).applyRemembered({ ssh_keys: [], remembered } as never);
    return app.settings;
  };
  assert.equal(run({ country: 'US' }).country, '');
  const kept = run({ country: 'CR', country_chosen: true });
  assert.equal(kept.country, 'CR');
  assert.equal(kept.countryChosen, true);
});

test('the home Wi-Fi network: checked like Nightbase checks it, needs the country, sent to the settings file, its password never remembered', () => {
  const home = (o: Partial<Settings> = {}) => settings({ homeOn: true, homeName: 'Casa 5G', homePassword: 'home-wifi-key-1', hotspotOn: false, ...o });
  assert.deepEqual(validateSettings(home(), 'skyctl', false), []);
  const bad = (o: Partial<Settings>) => validateSettings(home(o), 'skyctl', false).map((x) => [x.field, x.tab]);
  assert.deepEqual(bad({ homeName: '' }), [['homeName', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ homeName: 'x'.repeat(33) }), [['homeName', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ homeName: ' Casa' }), [['homeName', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ homeName: 'a\\b' }), [['homeName', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ homeName: '1;2;3' }), [['homeName', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ homePassword: 'short' }), [['homePassword', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ homePassword: 'a'.repeat(64) }), [], '64 hex digits');
  assert.deepEqual(bad({ homePassword: 'z'.repeat(64) }), [['homePassword', 'Home Wi-Fi']]);
  assert.deepEqual(bad({ country: '' }), [['country', 'Home Wi-Fi']], 'the radio needs a country');
  assert.deepEqual(validateSettings(home({ homeName: '', homeOn: false, country: '' }), 'skyctl', false), [], 'off: nothing is asked');
  const f = settingsFile(home(), 'base', '$6$x', 'asiair-plus-cm4');
  assert.equal(f.home_wifi_name, 'Casa 5G');
  assert.equal(f.home_wifi_password, 'home-wifi-key-1');
  assert.equal(settingsFile(settings(), 'base', '$6$x', 'asiair-plus-cm4').home_wifi_name, undefined);
  const r = rememberable(home());
  assert.equal(r.home_wifi_name, 'Casa 5G');
  assert.equal(r.home_wifi_on, true);
  assert.ok(!JSON.stringify(r).includes('home-wifi-key-1'), 'the password is never remembered');
});

import { sdBackupPlan } from '../src/sdbackup.ts';
import { makeApp } from '../src/app.ts';

function sdApp(volumes: string[], library?: string, folder?: string) {
  const a = makeApp();
  a.sd = true;
  a.disk = '/dev/disk4';
  a.disks = { state: 'ready', list: [{ id: '/dev/disk4', model: 'Card', size_bytes: 32e9, bus: 'usb', eligible: true, reasons: [], volumes }] };
  if (library) a.library = { path: library, id: 'lib-1', volume: '', free: null, state: 'ok' };
  a.sdBackup.folder = folder;
  return a;
}

test('the backup of a card is offered only when it holds something, and is on by default', () => {
  assert.deepEqual(sdBackupPlan(sdApp([], '/lib')), { offered: false, on: false, where: 'library', folder: undefined });
  const a = sdApp(['/Volumes/bootfs'], '/lib');
  assert.equal(sdBackupPlan(a).on, true);
  a.sdBackup.on = false;
  assert.equal(sdBackupPlan(a).on, false, 'one click turns it off');
});

test('with no library and no folder the backup is off and says where to choose', () => {
  const a = sdApp(['/Volumes/bootfs']);
  assert.deepEqual([sdBackupPlan(a).offered, sdBackupPlan(a).on, sdBackupPlan(a).where], [true, false, 'none']);
  a.sdBackup.folder = '/b/cards';
  assert.deepEqual([sdBackupPlan(a).on, sdBackupPlan(a).where], [true, 'folder']);
});

test('a backup that fails is its own screen, with the choice to go on without it', () => {
  for (const code of ['backup_no_space', 'card_backup_failed']) {
    assert.equal(failureOf({ event: 'error', code }, undefined, 'pi').kind, 'card_backup');
  }
});

import { splitDisks, whyNot } from '../src/disks.ts';
import type { DiskRow } from '../src/state.ts';

const disk = (o: Partial<DiskRow>): DiskRow => ({ id: '/dev/disk9', model: 'X', size_bytes: 32e9, bus: 'usb', eligible: false, reasons: [], codes: [], volumes: [], ...o });

test('each disk that is not offered gets one short, plain reason, sizes in GB or TB', () => {
  assert.equal(whyNot(disk({ codes: ['system_disk', 'internal', 'not_removable'] })), "this computer's own disk");
  assert.equal(whyNot(disk({ bus: 'virtual', codes: ['bus', 'read_only'] })), 'a disk image');
  assert.equal(whyNot(disk({ size_bytes: 4e12, codes: ['too_large'] }), 8e9, 2.2e12), 'too big for this box (4.0 TB, at most 2.2 TB)');
  assert.equal(whyNot(disk({ size_bytes: 2e9, codes: ['too_small'] }), 8e9, 2.2e12), 'too small (at least 8.0 GB)');
  // A box that names its smallest card as sold says that ("32 GB"), not the byte limit under it.
  assert.equal(whyNot(disk({ size_bytes: 16e9, codes: ['too_small'] }), 30e9, 2.2e12, 32), 'too small (at least 32 GB)');
  // "a locked SD card" is only for a real removable card that is read only, never for a disk image.
  assert.match(whyNot(disk({ codes: ['read_only'] })), /lock switch/);
  assert.ok(!/bytes/.test(whyNot(disk({ codes: ['too_large'], size_bytes: 4000787030016 }), 8e9, 2.2e12)));
});

test("this computer's own SD card slot is named in one plain label, a USB reader by its bus", async () => {
  const { diskKind } = await import('../src/disks.ts');
  assert.equal(diskKind(disk({ bus: 'sd', builtin_slot: true, eligible: true })), "this computer's SD card slot");
  assert.equal(diskKind(disk({ bus: 'usb', eligible: true })), 'USB');
  // an internal SSD is still not offered, with the same plain reason as before
  assert.equal(whyNot(disk({ bus: 'sd', codes: ['internal'] })), "this computer's own disk");
});

test('the disks that can be chosen come first, the rest are kept in order, and nothing is chosen for the person', () => {
  const list = [disk({ id: 'a' }), disk({ id: 'b', eligible: true }), disk({ id: 'c' })];
  const { offered, hidden } = splitDisks(list);
  assert.deepEqual([offered.map((d) => d.id), hidden.map((d) => d.id)], [['b'], ['a', 'c']]);
  const a = makeApp();
  a.disks = { state: 'ready', list: [disk({ id: 'only', eligible: true })] };
  assert.equal(a.disk, undefined);
});

test('the bundle title "<asset id> (<version>)" is still the raw id: the version is shown once', () => {
  const r: Release = { ...rel('skyctl-os-rpi-raspberry-pi-0.1.0', 'skyctl-os', '2027-01-02', '0.1.0'), title: 'skyctl-os-rpi-raspberry-pi-0.1.0', tag: 'v0.1.0-beta.7' };
  const chosen: Chosen = { source: 'release', release: r, state: 'ready', title: 'skyctl-os-rpi-raspberry-pi-0.1.0 (0.1.0)', version: '0.1.0' };
  assert.equal(systemName(chosen), 'SkyCtl OS 0.1.0-beta.7');
});

test('what to try when the box did not answer depends on how it was meant to join the network', () => {
  const base = { homeOn: false, homeName: '', hotspotOn: true, hotspotName: 'Skybox-Hotspot' };
  assert.match(notFoundAdvice(base), /Ethernet cable/);
  const wifi = notFoundAdvice({ ...base, homeOn: true, homeName: 'Home Net' });
  assert.match(wifi, /home Wi-Fi name and password/);
  assert.match(wifi, /join Skybox-Hotspot and open http:\/\/10\.42\.0\.1/);
  assert.doesNotMatch(wifi, /Ethernet/);
  const noHotspot = notFoundAdvice({ ...base, homeOn: true, homeName: 'Home Net', hotspotOn: false });
  assert.doesNotMatch(noHotspot, /10\.42/);
  assert.doesNotMatch(noHotspot, /Ethernet/);
});

test('the hotspot name follows the box name, within 32 bytes and with nothing an SSID chokes on', () => {
  assert.equal(hotspotNameFor('askar-v'), 'askar-v');
  assert.equal(hotspotNameFor('My Box!.local'), 'My-Box-local');
  assert.equal(hotspotNameFor('a'.repeat(40)), 'a'.repeat(32));
  assert.equal(hotspotNameFor('caf\u00e9'), 'cafe');
  assert.equal(hotspotNameFor('!!!'), '');
  const s = settings({ hostname: 'askar-v', hotspotName: 'Astropi', hotspotNameSuggested: true });
  followBox(s);
  assert.equal(s.hotspotName, 'askar-v');
  s.hostname = 'askar-w';
  followBox(s);
  assert.equal(s.hotspotName, 'askar-w');
  // Typed by the person: kept, even when the box is renamed.
  const t = settings({ hostname: 'askar-v', hotspotName: 'Field', hotspotNameSuggested: false });
  followBox(t);
  assert.equal(t.hotspotName, 'Field');
});
