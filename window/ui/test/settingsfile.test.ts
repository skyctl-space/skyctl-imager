// The settings file of a run lives until the run that reads it has ended, and is removed after.
// The shell is a fake: no disk, no process. The call order is what is tested.
import { test } from 'node:test';
import assert from 'node:assert/strict';

type Cb = (e: { payload: unknown }) => void;
const live = new Set<string>();
const started: { id: string; argv: string[]; existed: boolean }[] = [];
const listeners = new Map<string, Cb>();
let n = 0;
(globalThis as unknown as { window: unknown }).window = {
  __TAURI__: {
    core: {
      invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
        if (cmd === 'write_settings') {
          n += 1;
          const p = `/tmp/skyctl-imager-settings-1-${n}/settings.json`;
          live.add(p);
          return p;
        }
        if (cmd === 'remove_settings') {
          live.delete(String(args.path));
          return null;
        }
        if (cmd === 'cli_start') {
          const argv = args.args as string[];
          const i = argv.indexOf('--settings');
          started.push({ id: String(args.id), argv, existed: i >= 0 && live.has(argv[i + 1]) });
          await new Promise((r) => setTimeout(r, 5));
          return null;
        }
        return null;
      },
    },
    event: { listen: async (name: string, cb: Cb) => void listeners.set(name, cb) },
  },
};

const { Controller, makeApp } = await import('../src/app.ts');

function ctl() {
  const app = makeApp();
  app.box = 'raspberry-pi';
  app.action = 'install';
  app.sd = true;
  app.disk = '/dev/disk9';
  app.chosen = { path: '/bundle/pi', name: 'SkyCtl OS', kind: 'skyctl' } as never;
  app.info = { sim_args: '--sim-disks /x' } as never;
  return new Controller(app, () => {});
}
const settingsOf = (argv: string[]): string => argv[argv.indexOf('--settings') + 1];
const exit = (id: string, code = 0) => listeners.get('cli-exit')!({ payload: { id, code, stderr: '' } });

test('the settings file is there when the run starts, and stays until that run ends', async () => {
  const c = ctl();
  await c.startRun();
  const r = started.at(-1)!;
  assert.ok(r.existed, 'the file was written before the run started');
  const p = settingsOf(r.argv);
  assert.ok(live.has(p), 'still there while the run goes');
  exit(r.id);
  assert.ok(!live.has(p), 'removed once the run ended');
});

test('a second start while the first is being set up does not take the first one its file', async () => {
  const c = ctl();
  const before = started.length;
  await Promise.all([c.startRun(), c.startRun()]);
  const runs = started.slice(before);
  assert.ok(runs.length >= 1);
  for (const r of runs) assert.ok(r.existed, 'every started run had its file');
  for (const r of runs) assert.ok(live.has(settingsOf(r.argv)), 'no run lost its file to the other');
  for (const r of runs) exit(r.id);
});

test('the end of an earlier run does not remove the file of the run that is going', async () => {
  const c = ctl();
  await c.startRun();
  const first = started.at(-1)!;
  c.reset();
  await c.startRun();
  const second = started.at(-1)!;
  assert.notEqual(first.id, second.id);
  exit(first.id);
  assert.ok(live.has(settingsOf(second.argv)), 'the second run still has its file');
  exit(second.id);
  assert.ok(!live.has(settingsOf(second.argv)));
});

test('trying again after a failure writes a fresh file, never the old path', async () => {
  const c = ctl();
  await c.startRun();
  const first = started.at(-1)!;
  exit(first.id, 1);
  const gone = settingsOf(first.argv);
  assert.ok(!live.has(gone));
  await c.retry();
  const again = started.at(-1)!;
  assert.ok(again.existed, 'the retry has its file');
  assert.ok(live.has(settingsOf(again.argv)));
  exit(again.id);
});
