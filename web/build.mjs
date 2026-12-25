// Builds the playground into dist/, which any static file host can serve.
//
//   node web/build.mjs            dist/index.html and the files it loads
//   node web/build.mjs --single   also dist/playground.html, everything in one file
//
// Needs the wasm32-unknown-unknown target and a wasm-bindgen CLI of the version in Cargo.lock.

import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const at = (...parts) => join(root, ...parts);
const read = (...parts) => readFileSync(at(...parts), 'utf8');
const run = (command, ...args) => execFileSync(command, args, { cwd: root, stdio: 'inherit' });

const target = 'wasm32-unknown-unknown';
run('cargo', 'build', '--release', '--locked', '--target', target, '-p', 'regexmsky-wasm');
rmSync(at('dist'), { recursive: true, force: true });
mkdirSync(at('dist'));
run('wasm-bindgen', '--target', 'no-modules', '--no-typescript', '--remove-name-section', '--out-dir', 'dist/pkg',
  `target/${target}/release/regexmsky_wasm.wasm`);

// Shown in this order; any others follow.
const order = ['hello', 'addition', 'types', 'log', 'calculator', 'sort', 'binary', 'fizzbuzz'];
const names = readdirSync(at('examples')).filter((f) => f.endsWith('.rxm')).map((f) => f.slice(0, -4));
const rank = (name) => (order.includes(name) ? order.indexOf(name) : order.length);
names.sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
const examples = {
  programs: Object.fromEntries(names.map((n) => [n, read('examples', `${n}.rxm`)])),
  files: { 'server.log': read('examples', 'server.log') },
};
const examplesJs = `window.EXAMPLES = ${JSON.stringify(examples).replaceAll('<', '\\u003c')};\n`;
writeFileSync(at('dist/examples.js'), examplesJs);
for (const file of ['index.html', 'style.css', 'app.js', 'worker.js']) cpSync(at('web', file), at('dist', file));

if (process.argv.includes('--single')) {
  const wasm = readFileSync(at('dist/pkg/regexmsky_wasm_bg.wasm')).toString('base64');
  const worker = `${read('dist/pkg/regexmsky_wasm.js')}\n${read('web/worker.js')}`;
  const embedded = `window.EMBEDDED = {
  worker: URL.createObjectURL(new Blob([${JSON.stringify(worker).replaceAll('<', '\\u003c')}], { type: 'text/javascript' })),
  wasm: () => Uint8Array.from(atob(document.getElementById('wasm').textContent), (c) => c.charCodeAt(0)),
};`;
  const swaps = {
    '<link rel="stylesheet" href="style.css">': `<style>\n${read('web/style.css')}</style>`,
    '<script src="examples.js"></script>': `<script type="text/plain" id="wasm">${wasm}</script>\n<script>\n${examplesJs}${embedded}\n</script>`,
    '<script src="app.js"></script>': `<script>\n${read('web/app.js')}</script>`,
  };
  let html = read('web/index.html');
  for (const [from, to] of Object.entries(swaps)) {
    if (!html.includes(from)) throw new Error(`index.html no longer has ${from}`);
    html = html.replace(from, () => to);
  }
  writeFileSync(at('dist/playground.html'), html);
}
