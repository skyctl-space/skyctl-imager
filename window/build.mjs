// Bundles the page into ui/dist (what the Tauri shell embeds). No framework.
import { build } from 'esbuild';
import { cpSync, mkdirSync, rmSync, writeFileSync, readFileSync } from 'node:fs';

rmSync('ui/dist', { recursive: true, force: true });
mkdirSync('ui/dist', { recursive: true });
await build({ entryPoints: ['ui/src/main.ts'], bundle: true, outfile: 'ui/dist/app.js', format: 'iife', target: 'es2022', minify: false, sourcemap: false });
cpSync('ui/app.css', 'ui/dist/app.css');
cpSync('ui/img', 'ui/dist/img', { recursive: true });
cpSync('ui/logo-mark.svg', 'ui/dist/logo-mark.svg');
cpSync('ui/imager-mark.svg', 'ui/dist/imager-mark.svg');
writeFileSync('ui/dist/index.html', readFileSync('ui/index.html'));
console.log('built ui/dist');
