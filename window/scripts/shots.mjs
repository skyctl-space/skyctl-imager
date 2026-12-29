// Renders every screen of the library flow (test mode, fixtures, no command line) at 1100 x 760 and,
// next to each, the mockup it must match (docs/mockups/library-2026-12-28). Output:
// ../docs/screens/library-window/<id>.png (the page) and <id>-vs-mockup.png (mockup on the left,
// built on the right). The error screens that have no mockup (E01 to E05) are drawn alone.
//   PLAYWRIGHT_BROWSERS_PATH=<dir> node scripts/shots.mjs [id ...]
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { chromium } from 'playwright-core';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const mock = resolve(root, '../docs/mockups/library-2026-12-28');
const out = resolve(root, '../docs/screens/library-window');
mkdirSync(out, { recursive: true });
const extra = ['E01-two-boxes', 'E02-boot-files-missing', 'E03-wrong-board', 'E04-library-lost', 'E05-import-done'];
const screens = [...JSON.parse(readFileSync(join(mock, 'screens.json'), 'utf8')).map((s) => s.id), ...extra];
const want = process.argv.slice(2);
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {});
const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 }, deviceScaleFactor: 1 });
for (const id of screens) {
  if (want.length && !want.some((w) => id.startsWith(w))) continue;
  const day = id.endsWith('-day');
  const key = id.replace(/-day$/, '');
  const page = await ctx.newPage();
  await page.emulateMedia({ colorScheme: day ? 'light' : 'dark' });
  const msgs = [];
  page.on('pageerror', (e) => msgs.push(String(e)));
  page.on('console', (m) => m.type() === 'error' && msgs.push(m.text()));
  const url = pathToFileURL(join(root, 'ui/dist/index.html')).href + `?screen=${key.split('-')[0]}&chrome=1${day ? '&theme=day' : ''}`;
  await page.goto(url);
  await page.waitForSelector('.win');
  await page.screenshot({ path: join(out, `${id}.png`) });
  if (msgs.length) console.log(id, 'ERRORS', msgs.join(' | '));
  await page.close();
  if (/^E\d\d/.test(id)) {
    console.log('shot', id);
    continue;
  }
  // side by side
  const cmp = await ctx.newPage();
  await cmp.setViewportSize({ width: 2210, height: 760 });
  const m = pathToFileURL(join(mock, 'png', `${id}.png`)).href;
  const b = pathToFileURL(join(out, `${id}.png`)).href;
  const tmp = join(process.env.TMPDIR || '/tmp', `cmp-${id}.html`);
  writeFileSync(tmp, `<body style="margin:0;background:#444;display:flex;gap:10px"><img src="${m}" width=1100><img src="${b}" width=1100></body>`);
  await cmp.goto(pathToFileURL(tmp).href);
  await cmp.screenshot({ path: join(out, `${id}-vs-mockup.png`) });
  await cmp.close();
  console.log('shot', id);
}
await browser.close();
