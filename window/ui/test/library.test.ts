import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../src/library.ts';
import * as C from '../src/commands.ts';
import { newRun, reduceEvent, failureOf, runScreen } from '../src/model.ts';
import type { Ev } from '../src/model.ts';

const KEY = 'cm4:serial:00000000e2a691d2';
const NOW = Date.parse('2026-12-28T22:00:00Z');
const identEv = (o: Record<string, unknown> = {}): Ev => ({ event: 'result', command: 'identify', box: 'asiair-plus-cm4', board_key: KEY, last4: '91d2', strength: 'hardware', known: true, nickname: 'Pier box',
  stock_backup: { id: 'b1', made_utc: '2026-12-12T20:15:00Z', last_checked_utc: '2026-12-28T20:00:00Z', origin: 'made' }, on_disk_now: { class: 'ours', system: 'skyctl-os/v1.0.0', since_utc: '2026-12-28T21:55:00Z' },
  plan: { backup: 'auto', firmware: 'library', way_back: true }, token: 'id-5e1b', ...o } as Ev);
const input = (ident: L.Identity, o: Partial<L.GoInput> = {}): L.GoInput => ({ kind: ident.box === 'asiair-plus-rk3568' ? 'rk' : 'cm4', ident, boardLabel: 'Pier box', systemName: 'SkyCtl OS 1.0.0', hostname: 'asiair-cm4-ab12', hotspotOn: false, hasPassword: true, hasKey: true, noWayLearned: false, now: NOW, ...o });

test('an identify result is read into a board, by its last four only', () => {
  const i = L.parseIdentify(identEv());
  assert.equal(i.last4, '91d2');
  assert.equal(L.shownId(i.last4), '\u202691d2');
  assert.equal(i.stockBackup?.origin, 'made');
  assert.equal(i.onDisk?.class, 'ours');
  assert.equal(i.token, 'id-5e1b');
});

test('a whole board id never survives redaction, in a command or in an event', () => {
  assert.ok(!L.redact(`flash --board ${KEY} --library /x`).includes('00000000e2a691d2'));
  assert.ok(L.redact(`--board ${KEY}`).includes('91d2'));
  const ev = L.redactEvent({ event: 'result', board_key: KEY, note: `for ${KEY}` } as Ev);
  assert.ok(!JSON.stringify(ev).includes('00000000e2a691d2'));
  const show = C.showCommand(['--json', '--library', '/x', 'restore', '--board', KEY, '--stock'], '/h');
  assert.ok(!show.includes('00000000e2a691d2'), show);
});

test('FAT32 is refused with its reason; exFAT is allowed with plain copies; APFS links', () => {
  for (const k of ['msdos', 'FAT32', 'vfat']) assert.equal(L.fsVerdict(k).ok, false);
  const ex = L.fsVerdict('exfat');
  assert.ok(ex.ok && ex.hardLinks === false);
  const ap = L.fsVerdict('apfs');
  assert.ok(ap.ok && ap.hardLinks === true);
  assert.match((L.fsVerdict('msdos') as { reason: string }).reason, /FAT32/);
});

test('the Go screen has one case per situation', () => {
  const known = L.goView(input(L.parseIdentify(identEv())));
  assert.equal(known.case, 'known_ours');
  assert.equal(known.flow, 'usb');
  const stock = L.goView(input(L.parseIdentify(identEv({ on_disk_now: { class: 'stock', system: null, since_utc: '2026-12-12T20:00:00Z' } }))));
  assert.equal(stock.case, 'known_stock');
  const fresh = L.goView(input(L.parseIdentify(identEv({ known: false, nickname: null, stock_backup: null, on_disk_now: null }))));
  assert.equal(fresh.case, 'new');
  assert.equal(fresh.flow, 'usbnew');
  const noway = L.goView(input(L.parseIdentify(identEv({ stock_backup: null, on_disk_now: { class: 'ours', system: 'nightbase/v2026.12', since_utc: '2026-12-20T10:00:00Z' } }))));
  assert.equal(noway.case, 'no_way_back');
  assert.equal(noway.ack.red, true);
  const rk = L.parseIdentify(identEv({ box: 'asiair-plus-rk3568', board_key: 'rk3568:gpt:5c1e7a90c3f0', last4: 'c3f0', stock_backup: null, on_disk_now: null, token: undefined, known: false }));
  assert.equal(L.goView(input(rk)).case, 'rk_flash_only');
  const rki = L.parseIdentify(identEv({ box: 'asiair-plus-rk3568', board_key: 'rk3568:gpt:5c1e7a90c3f0', last4: 'c3f0', stock_backup: { id: 'i', made_utc: '2026-12-03T09:30:00Z', last_checked_utc: null, origin: 'imported' }, on_disk_now: null, token: undefined }));
  assert.equal(L.goView(input(rki)).case, 'rk_imported');
});

test('no Go screen names the maker', () => {
  const idents = [identEv(), identEv({ known: false, stock_backup: null, on_disk_now: null }), identEv({ stock_backup: null })];
  for (const e of idents) {
    const v = L.goView(input(L.parseIdentify(e)));
    assert.ok(!/zwo/i.test(JSON.stringify(v)), JSON.stringify(v));
  }
});

test('the history is told in words, newest first', () => {
  const rows = L.historyRows([
    { event: 'seen', utc: '2026-12-12T20:10:00Z', class: 'stock' } as Ev,
    { event: 'backup', utc: '2026-12-12T20:40:00Z', kind: 'stock', checks: 'pass' } as Ev,
    { event: 'write', utc: '2026-12-28T21:55:00Z', system: 'skyctl-os/v1.0.0', before: { class: 'stock' }, verified: true } as Ev,
  ], 'UTC');
  assert.ok(rows.length >= 2);
  assert.match(rows[0]!.text, /SkyCtl OS 1\.0\.0/);
  assert.ok(rows.every((r) => !/zwo/i.test(r.text)));
});

test('a path is shown as a person says it', () => {
  assert.equal(L.prettyPath('/Volumes/Astro Backups/SkyCtl Library'), 'Astro Backups / SkyCtl Library');
  assert.equal(L.volumeName('/Volumes/Astro Backups/SkyCtl Library'), 'Astro Backups');
});

test('an offer prompt carries its countdown and ends with a skip or the copy', () => {
  let r = newRun(['--json', 'flash'], NOW);
  r = reduceEvent(r, { event: 'prompt', code: 'other_disk_backup', message: 'x', seconds: 10 } as Ev, NOW);
  r = reduceEvent(r, { event: 'gate_tick', remaining: 7 } as Ev, NOW + 3000);
  assert.equal(runScreen(r), 'offer');
  assert.ok(r.offer);
  r = reduceEvent(r, { event: 'phase', code: 'other_disk_backup', state: 'done', message: 'declined' } as Ev, NOW + 4000);
  assert.notEqual(runScreen(r), 'offer');
  assert.equal(r.offerEnd, 'declined');
});

test('the new failures are chosen by code and none of them can be overridden', () => {
  const kinds: Record<string, string> = { wrong_board: 'wrong_board', two_boxes: 'two_boxes', library_lost: 'library_lost', library_full: 'library_full', boot_files_missing: 'boot_files_missing', board_changed: 'board_changed', identity_conflict: 'conflict', no_way_back_to_factory: 'no_way_back' };
  for (const [code, kind] of Object.entries(kinds)) {
    const f = failureOf({ event: 'error', code, message: 'm' } as Ev, undefined, 'cm4');
    assert.equal(f.kind, kind, code);
    assert.equal(f.overridable, false, code);
  }
});

test('the library flags: flash gets the library and the token, RK flash gets neither; stock restore names the board', () => {
  const env: C.Env = { backups: '/b', releases: '/r', library: '/lib' };
  const f = C.flashLibrary('asiair-plus-cm4', '/r/x.tar', '/s.json', env, { token: 'id-5e1b' });
  assert.ok(f.includes('--library') && f.includes('/lib') && f.includes('--identified') && f.includes('id-5e1b'));
  assert.ok(!f.includes('--i-understand-no-way-back-to-factory'));
  assert.ok(C.flashLibrary('asiair-plus-cm4', '/r/x.tar', '/s.json', env, { token: 'id-5e1b', noWayBack: true }).includes('--i-understand-no-way-back-to-factory'));
  const rk = C.flashRk('asiair-plus-rk3568', '/x.tar', '/s.json', env);
  assert.ok(!rk.includes('--library'));
  const r = C.restoreStock('asiair-plus-cm4', KEY, env, 'id-5e1b');
  assert.ok(r.includes('--stock') && r.includes('--board') && r.includes(KEY));
});

test('Name and password asks twice: Next is disabled and the differ line shows only after the second field was used', async () => {
  const { makeApp } = await import('../src/app.ts');
  const { namepwScreen } = await import('../src/libviews.ts');
  const app = makeApp();
  app.settings.password = 'correct horse';
  let f = namepwScreen(app);
  assert.match(f.body, /Type it again/);
  assert.match(f.foot, /class="btn dis" disabled>Next/);
  assert.match(f.body, /data-again-msg="password" hidden/, 'not shown while the second field is untouched');
  app.settings.againSeen.password = true;
  f = namepwScreen(app);
  assert.match(f.body, /data-again-msg="password" >The two passwords differ\./);
  app.settings.passwordAgain = 'correct horse';
  f = namepwScreen(app);
  assert.match(f.foot, /data-act="next"/);
  assert.doesNotMatch(f.foot, /disabled/);
  assert.match(f.body, /data-again-msg="password" hidden/);
  // The values are inputs, never in a command line.
  assert.ok(!C.hashArgs().join(' ').includes('correct horse'));
});

test('the backup screen lists only the backup steps and says what comes next', async () => {
  const { makeApp } = await import('../src/app.ts');
  const { runFrame } = await import('../src/views.ts');
  const app = makeApp();
  app.box = 'asiair-plus-cm4';
  app.action = 'install';
  const r = newRun(['x'], 0);
  reduceEvent(r, { event: 'progress', phase: 'backup', done_bytes: 10, total_bytes: 100, bytes_per_sec: 5 } as Ev, 8000);
  app.run = r;
  const f = runFrame(app, { backups: 'Backups' });
  assert.match(f.body, /Read the whole disk/);
  assert.match(f.body, /Check it meets expectations/);
  assert.doesNotMatch(f.body, /Erase and write/);
  assert.match(f.body, /Next: Write \(step \d\)\. Nothing is written until the backup passes its check\./);
});

test('while the system asks for permission the run shows one stable screen: no drawing, no search checks', async () => {
  const { makeApp } = await import('../src/app.ts');
  const { runFrame } = await import('../src/views.ts');
  const app = makeApp();
  app.box = 'asiair-plus-cm4';
  app.action = 'install';
  const r = newRun(['--identified', 'flash'], 0);
  app.run = r;
  reduceEvent(r, { event: 'elevate', state: 'asking' } as Ev, 1000);
  assert.equal(runScreen(r), 'elevation');
  const f = runFrame(app, { backups: 'Backups' });
  assert.match(f.body, /Waiting for your permission: .* to write to the box\./);
  assert.doesNotMatch(f.body, /<svg|class="pic"|Looking for the box|Module seen on USB/);
  assert.ok(!f.overlay, 'nothing opens over it and vanishes');
  const again = runFrame(app, { backups: 'Backups' });
  assert.equal(again.body, f.body, 'the same on every redraw');
});

test('the library flow never goes through the old prepare screen on its way to the run', async () => {
  const { readFileSync } = await import('node:fs');
  const src = readFileSync(new URL('../src/libctl.ts', import.meta.url), 'utf8');
  assert.ok(!/['"]prepare['"]/.test(src));
  assert.ok(!/to-prepare/.test(readFileSync(new URL('../src/libviews.ts', import.meta.url), 'utf8')));
});

test('the connect screen shows the two nRPIBOOT photos beside the case-open steps', async () => {
  const { makeApp } = await import('../src/app.ts');
  const { connectScreen } = await import('../src/libviews.ts');
  const f = connectScreen(makeApp());
  assert.match(f.body, /img\/cm4-nrpiboot-overview\.jpg/);
  assert.match(f.body, /img\/cm4-nrpiboot-closeup\.jpg/);
  assert.match(f.body, /data-act="show-me"/);
});
