// The system screen: the newest release is pre-selected, nothing is downloaded until the person
// presses Download; a release already in the library is used as it is; offline, the library's
// versions are listed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Controller, makeApp } from '../src/app.ts';
import { systemScreen } from '../src/views.ts';
import * as C from '../src/commands.ts';

type Handler = (e: { payload: unknown }) => void;

const h: Record<string, Handler> = {};

function fakeShell(releases: Record<string, unknown>[], errors: Record<string, unknown>[] = []) {
  const calls: string[][] = [];
  const emit = (id: string, ev: Record<string, unknown>) => h['cli-line']({ payload: { id, line: JSON.stringify(ev) } });
  (globalThis as unknown as { window: unknown }).window = {
    __TAURI__: {
      event: { listen: async (n: string, cb: Handler) => ((h[n] = cb), () => {}) },
      core: {
        invoke: async (cmd: string, a: Record<string, unknown>) => {
          if (cmd !== 'cli_start') return null;
          const argv = a.args as string[];
          calls.push(argv);
          const id = a.id as string;
          setTimeout(() => {
            const verb = argv.find((x) => ['releases', 'download', 'plan'].includes(x));
            if (verb === 'releases') emit(id, { event: 'result', command: 'releases', releases, errors });
            if (verb === 'download') emit(id, { event: 'result', command: 'download', path: '/lib/releases/x.tar', reused: false });
            if (verb === 'plan') emit(id, { event: 'result', command: 'plan', title: 'SkyCtl OS', version: '1.0', kind: 'skyctl', image_bytes: 6e9 });
            h['cli-exit']({ payload: { id, code: 0, stderr: '' } });
          }, 0);
          return null;
        },
      },
    },
  };
  return calls;
}

const rel = (o: Record<string, unknown>) => ({ system: 'skyctl-os', title: 'SkyCtl OS', size: 1.4e9, published: '2026-12-30T00:00:00Z', ...o });
const verbs = (calls: string[][]) => calls.map((c) => c.find((x) => ['releases', 'download', 'plan'].includes(x)));

function ctl() {
  const app = makeApp();
  app.box = 'asiair-plus-cm4';
  app.info = { app_home: '/h', backups: '/b', fingerprints: '', releases: '/lib/releases', ssh_keys: [], cli_path: '', cli_version: '', cli_error: null, window_version: '', os: 'macos', sim_args: null, remembered: {} } as never;
  return { app, c: new Controller(app, () => {}) };
}

test('entering the system screen pre-selects the newest release and downloads nothing', async () => {
  const calls = fakeShell([rel({ id: 'skyctl-os/v1.1', version: '1.1', published: '2026-12-31T00:00:00Z' }), rel({ id: 'skyctl-os/v1.0', version: '1.0' })]);
  const { app, c } = ctl();
  await c.enter('system');
  assert.deepEqual(verbs(calls), ['releases']);
  assert.equal(app.preselected, 'skyctl-os/v1.1');
  assert.equal(app.chosen, undefined);
  const f = systemScreen(app);
  assert.match(f.foot, /data-act="pick-release" data-id="skyctl-os\/v1.1"/);
  assert.match(f.foot, /Download/);
  assert.match(f.foot, /Nothing is downloaded until you press Download/);
  assert.ok(!f.foot.includes('data-act="next"'), 'Next waits');
});

test('Download starts the download; clicking a card only selects it', async () => {
  const calls = fakeShell([rel({ id: 'skyctl-os/v1.1', version: '1.1', published: '2026-12-31T00:00:00Z' }), rel({ id: 'skyctl-os/v1.0', version: '1.0' })]);
  const { app, c } = ctl();
  await c.enter('system');
  await c.dispatch('select-release', { dataset: { id: 'skyctl-os/v1.0' } } as never);
  assert.equal(app.preselected, 'skyctl-os/v1.0');
  assert.deepEqual(verbs(calls), ['releases']);
  await c.dispatch('pick-release', { dataset: { id: 'skyctl-os/v1.0' } } as never);
  assert.deepEqual(verbs(calls), ['releases', 'download', 'plan']);
  assert.equal(app.chosen?.state, 'ready');
});

test('a release already in the library is used without a download, and says so', async () => {
  const calls = fakeShell([rel({ id: 'skyctl-os/v1.0', version: '1.0', downloaded: true, path: '/lib/releases/a.tar' })]);
  const { app, c } = ctl();
  await c.enter('system');
  const f = systemScreen(app);
  assert.match(f.foot, /Use<\/button>/);
  assert.match(f.body, /In the library/);
  await c.dispatch('pick-release', { dataset: { id: 'skyctl-os/v1.0' } } as never);
  assert.deepEqual(verbs(calls), ['releases', 'plan']);
  assert.equal(app.chosen?.path, '/lib/releases/a.tar');
});

test('offline, the versions in the library are listed, older ones too, and the screen says offline', async () => {
  fakeShell(
    [rel({ id: 'skyctl-os/v1.1', version: '1.1', downloaded: true, local_only: true, path: '/a' }), rel({ id: 'skyctl-os/v1.0', version: '1.0', downloaded: true, local_only: true, path: '/b' })],
    [{ system: 'nightbase', code: 'network', message: 'no route' }],
  );
  const { app, c } = ctl();
  await c.enter('system');
  const f = systemScreen(app);
  assert.match(f.body, /You are offline/);
  assert.equal((f.body.match(/data-act="select-release"/g) ?? []).length, 2);
  assert.ok(!/Could not list/.test(f.body));
});

test('the releases command is given the library folder, so it can mark what is downloaded', () => {
  assert.deepEqual(C.releasesArgs('asiair-plus-cm4', { backups: '/b', releases: '/r' }), ['--json', '--box', 'asiair-plus-cm4', 'releases', '--dir', '/r']);
});

test('the releases are grouped by system, newest first, the rest under "Older versions", betas marked', async () => {
  fakeShell([
    rel({ id: 'nightbase/v2', system: 'nightbase', title: 'Nightbase', version: '2', published: '2026-12-29T00:00:00Z' }),
    rel({ id: 'skyctl-os/v1.1-beta.1', version: '1.1-beta.1', published: '2026-12-31T00:00:00Z', prerelease: true }),
    rel({ id: 'skyctl-os/v1.0', version: '1.0' }),
    rel({ id: 'weird/v9', system: 'weird', title: 'Weird thing', version: '9' }),
  ]);
  const { app, c } = ctl();
  await c.enter('system');
  let f = systemScreen(app);
  const heads = [...f.body.matchAll(/<h2 class="grp">([^<]+)</g)].map((m) => m[1]);
  assert.deepEqual(heads, ['SkyCtl OS', 'Nightbase', 'Other']);
  assert.match(f.body, /Beta/);
  assert.equal(app.preselected, 'skyctl-os/v1.1-beta.1');
  assert.ok(!f.body.includes('data-id="skyctl-os/v1.0"'), 'older one hidden');
  assert.match(f.body, /Older versions \(1\)/);
  await c.dispatch('show-all', { dataset: { id: 'skyctl-os' } } as never);
  f = systemScreen(app);
  assert.ok(f.body.includes('data-id="skyctl-os/v1.0"'));
  assert.match(f.body, /Hide older versions/);
});
