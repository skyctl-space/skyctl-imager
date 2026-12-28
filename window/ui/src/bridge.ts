// The link to the Tauri shell. In a plain browser (the screenshot tests) there is no shell: the
// page then runs on fixtures and these calls do nothing.

import type { Ev } from './model.ts';

interface Tauri {
  core: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
  event: { listen: (name: string, cb: (e: { payload: unknown }) => void) => Promise<() => void> };
}

const tauri = (): Tauri | undefined => (window as unknown as { __TAURI__?: Tauri }).__TAURI__;

export const inShell = (): boolean => !!tauri();

export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const t = tauri();
  if (!t) throw new Error(`no shell for ${cmd}`);
  return (await t.core.invoke(cmd, args)) as T;
}

export interface Listener {
  onEvent: (ev: Ev) => void;
  onExit: (code: number | null, stderr: string) => void;
}

const listeners = new Map<string, Listener>();
let wired = false;

/** One subscription for all runs; each run has an id. */
async function wire(): Promise<void> {
  if (wired) return;
  wired = true;
  const t = tauri();
  if (!t) return;
  await t.event.listen('cli-line', (e) => {
    const p = e.payload as { id: string; line: string };
    const l = listeners.get(p.id);
    if (l) l.onEvent(parseLine(p.line));
  });
  await t.event.listen('cli-exit', (e) => {
    const p = e.payload as { id: string; code: number | null; stderr: string };
    const l = listeners.get(p.id);
    listeners.delete(p.id);
    if (l) l.onExit(p.code, p.stderr);
  });
}

/** One JSON object per line; anything else is shown as a plain info line, never parsed. */
export function parseLine(line: string): Ev {
  try {
    const v = JSON.parse(line) as unknown;
    if (v && typeof v === 'object' && typeof (v as Ev).event === 'string') return v as Ev;
  } catch {
    /* fall through */
  }
  return { event: 'info', code: 'raw', message: line };
}

let counter = 0;
export function newId(): string {
  counter += 1;
  return `run-${Date.now().toString(36)}-${counter}`;
}

export async function startCli(id: string, argv: string[], l: Listener, env?: [string, string][]): Promise<void> {
  await wire();
  listeners.set(id, l);
  try {
    await invoke('cli_start', { id, args: argv, env: env ?? null });
  } catch (e) {
    listeners.delete(id);
    throw e;
  }
}

export const sendStdin = (id: string, text: string, close = false): Promise<void> => invoke('cli_stdin', { id, text, close });
export const killCli = (id: string): Promise<void> => invoke('cli_kill', { id });

export interface Outcome {
  events: Ev[];
  result?: Ev;
  error?: Ev;
  code: number | null;
  stderr: string;
}

/** A short command: runs, collects the events, ends. */
export function runToEnd(argv: string[], opts: { stdin?: string; onEvent?: (e: Ev) => void } = {}): Promise<Outcome> {
  const id = newId();
  const events: Ev[] = [];
  return new Promise((resolve, reject) => {
    startCli(id, argv, {
      onEvent: (e) => {
        events.push(e);
        opts.onEvent?.(e);
      },
      onExit: (code, stderr) => resolve({ events, result: events.findLast((e) => e.event === 'result'), error: events.findLast((e) => e.event === 'error'), code, stderr }),
    })
      .then(() => {
        if (opts.stdin !== undefined) void sendStdin(id, opts.stdin, true).catch(() => {});
      })
      .catch(reject);
  });
}
