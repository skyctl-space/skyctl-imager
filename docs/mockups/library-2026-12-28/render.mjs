// Renders every screen of screens.json to png/<id>.png at 1100 x 760 with a headless Chromium.
//   PLAYWRIGHT_CORE=/path/to/node_modules/playwright-core PLAYWRIGHT_BROWSERS_PATH=<dir> node render.mjs
// (PLAYWRIGHT_CORE defaults to the package name, resolved from this folder.)
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || 'playwright-core');
const screens = JSON.parse(readFileSync(join(here, 'screens.json'), 'utf8'));

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1100, height: 760 }, deviceScaleFactor: 1 });
for (const s of screens) {
  await page.goto(pathToFileURL(join(here, `${s.id}.html`)).href);
  await page.screenshot({ path: join(here, 'png', `${s.id}.png`) });
}
await browser.close();
console.log(`rendered ${screens.length}`);
