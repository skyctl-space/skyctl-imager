// The window talks to Rust through `invoke('<command>', { keys })`. Tauri turns a camelCase key into
// the snake_case parameter, and a key that matches nothing makes the call fail (the library folder
// was once never remembered because `{ path, libraryId }` met `set_library(value)`, and the failure
// was swallowed). This reads both sides: every call's keys must be the command's parameters.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { rememberLibrary } from '../src/libctl.ts';

const here = fileURLToPath(new URL('.', import.meta.url));
const src = resolve(here, '../src');
const rust = readFileSync(resolve(here, '../../src-tauri/src/lib.rs'), 'utf8');

const snake = (k: string): string => k.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);
const SKIP = new Set(['app', 'runs', 'state', 'window', 'webview']);

/** Split a parameter list at the commas that are not inside <> or (). */
function splitTop(list: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let cur = '';
  for (const c of list) {
    if (c === '<' || c === '(') depth += 1;
    if (c === '>' || c === ')') depth -= 1;
    if (c === ',' && depth === 0) {
      out.push(cur);
      cur = '';
    } else cur += c;
  }
  out.push(cur);
  return out.map((p) => p.trim()).filter(Boolean);
}

/** command name -> its parameter names (without the ones Tauri injects). */
function commands(): Map<string, string[]> {
  const out = new Map<string, string[]>();
  const re = /#\[tauri::command[^\]]*\]\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)\s*\(([^)]*)\)/g;
  for (const m of rust.matchAll(re)) {
    const params = splitTop(m[2])
      .map((p) => p.split(':')[0].trim())
      .filter((n) => !SKIP.has(n));
    out.set(m[1], params);
  }
  return out;
}

/** The index of the quote that closes the string (or template) opened at `at`. */
function endOfString(text: string, at: number): number {
  const q = text[at];
  for (let i = at + 1; i < text.length; i++) {
    if (text[i] === '\\') i += 1;
    else if (text[i] === q) return i;
    else if (q === '`' && text[i] === '$' && text[i + 1] === '{') {
      let depth = 0;
      for (i += 1; i < text.length; i++) {
        if (text[i] === '`' || text[i] === "'" || text[i] === '"') i = endOfString(text, i);
        else if (text[i] === '{') depth += 1;
        else if (text[i] === '}' && --depth === 0) break;
      }
    }
  }
  return text.length - 1;
}

/** Top-level keys of an object literal starting at `{`. */
function keysOf(text: string, open: number): string[] {
  const keys: string[] = [];
  let depth = 0;
  let i = open;
  let seg = '';
  for (; i < text.length; i++) {
    const c = text[i];
    if (c === "'" || c === '"' || c === '`') {
      const end = endOfString(text, i);
      seg += text.slice(i, end + 1);
      i = end;
    } else if (c === '{' || c === '(' || c === '[') {
      depth += 1;
      if (depth > 1) seg += c;
    } else if (c === '}' || c === ')' || c === ']') {
      depth -= 1;
      if (depth === 0) break;
      seg += c;
    } else if (c === ',' && depth === 1) {
      keys.push(seg);
      seg = '';
    } else seg += c;
  }
  keys.push(seg);
  return keys.map((k) => k.trim()).filter(Boolean).map((k) => /^([A-Za-z_]\w*)\s*(:|$)/.exec(k)?.[1] ?? '');
}

test('every invoke() passes exactly the keys of its Rust command', () => {
  const cmds = commands();
  assert.ok(cmds.size > 15 && cmds.has('set_library'), 'the Rust commands were not found');
  let seen = 0;
  for (const f of readdirSync(src).filter((n) => n.endsWith('.ts'))) {
    const text = readFileSync(resolve(src, f), 'utf8');
    for (const m of text.matchAll(/\binvoke(?:<[^>(]*>)?\(\s*(?:'([a-z_]+)'|[^,)]*\?\s*'([a-z_]+)'\s*:\s*'([a-z_]+)')\s*(,|\))/g)) {
      const names = [m[1], m[2], m[3]].filter((n): n is string => !!n);
      for (const name of names) {
        seen += 1;
        const want = cmds.get(name);
        assert.ok(want, `${f}: invoke('${name}') has no #[tauri::command]`);
        let got: string[] = [];
        if (m[4] === ',') {
          const rest = text.slice(m.index! + m[0].length);
          const brace = rest.search(/\S/);
          if (rest[brace] === '{') {
            got = keysOf(rest, brace).map(snake);
            // a conditional second argument (`cond ? {} : { start: null }`) is read by its own call below
          } else continue; // arguments built elsewhere (bridge.ts forwards `args`)
        }
        const optional = new Set(want.filter((_, i) => /Option</.test(paramTypes(name)[i] ?? '')));
        const missing = want.filter((w) => !got.includes(w) && !optional.has(w));
        const extra = got.filter((g) => !want.includes(g));
        assert.deepEqual({ missing, extra }, { missing: [], extra: [] }, `${f}: invoke('${name}') vs fn ${name}(${want.join(', ')})`);
      }
    }
  }
  assert.ok(seen >= 15, `only ${seen} calls were checked`);
});

function paramTypes(name: string): string[] {
  const m = new RegExp(`fn\\s+${name}\\s*\\(([^)]*)\\)`).exec(rust);
  if (!m) return [];
  return splitTop(m[1]).filter((p) => !SKIP.has(p.split(':')[0].trim())).map((p) => p.split(':').slice(1).join(':'));
}

test('the library folder is remembered as { value: { library, library_id } }', async () => {
  const calls: Array<[string, Record<string, unknown>]> = [];
  const why = await rememberLibrary('/Volumes/Astro/SkyCtl Library', 'lib-4f2a', async (c, a) => void calls.push([c, a]));
  assert.equal(why, undefined);
  assert.deepEqual(calls, [['set_library', { value: { library: '/Volumes/Astro/SkyCtl Library', library_id: 'lib-4f2a' } }]]);
});

test('a pointer that could not be saved is reported, not swallowed', async () => {
  const calls: string[] = [];
  const why = await rememberLibrary('/x', 'lib-4f2a', async (c) => {
    calls.push(c);
    if (c === 'set_library') throw new Error('invalid args');
    return undefined;
  });
  assert.match(why ?? '', /invalid args/);
  assert.ok(calls.includes('ui_ready'), 'the failure goes to the debug log');
});
