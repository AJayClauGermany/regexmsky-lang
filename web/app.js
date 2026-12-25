{
const $ = (id) => document.getElementById(id);
const make = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};
const { programs, files: sampleFiles } = window.EXAMPLES;
const EMBEDDED = window.EMBEDDED; // set in the single-file build
const DRAFT = 'regexmsky-draft';
const TRACE_LIMIT = 5000;
const PAGE = 200;

const GUIDE = [
  ['Strings', [
    ["'text'", 'Exactly this text'],
    ['"a\\tb {x}"', 'Text with escapes, and values in braces'],
    ["'a' x 'b'", 'Side by side means joined'],
    ["['a', 'b']", 'A list. Everything works on each string in it'],
    ['x | f | g', 'Pass a value through functions. f(x) is the same as x | f'],
  ]],
  ['Rewriting', [
    ["'a' => 'b'", 'A rule: pattern, then replacement'],
    ['once { … }', 'The first rule that matches, one time'],
    ['each { … }', 'Every match, in a single pass'],
    ['fix { … }', 'Like once, until nothing changes'],
    ['match { … }', 'The first rule that matches the whole string'],
    ['fix(f | g)', 'Repeat a pipeline until nothing changes'],
  ]],
  ['Patterns', [
    ["'text'  [w]  [s]  .", 'Text, a word character, a space, any character but a newline'],
    ["['a'-'z' '_']+", 'One or more from a set. Also * ? {2,3}'],
    ["'a' | 'b'", 'Either one'],
    [':x( … )   ::x   it', 'Capture as x, the same text again, the whole match'],
    ['Start  End  %', 'The start, the end, a word boundary'],
    ["(>> 'a')  (!<< 'b')", 'If a follows, if b is not before'],
    ['/\\d+/', 'A plain regex'],
  ]],
  ['Types and definitions', [
    ["type Hex = [d 'a'-'f']+;", 'Name a pattern, to use in others'],
    ['fn f = each { … } | g;', 'Name a pipeline'],
    ["fn f : Num -> Hex = …;", 'Say what goes in and what comes out'],
    ["let x = 'a';", 'Name a value'],
    ['Any Num Int Word Letter Bool', 'Some types that are already there'],
  ]],
  ['Lists', [
    ['find(Num)', 'Every match, as a list'],
    ["split(',')  join(', ')", 'Take apart, put together'],
    ['keep(Num)  drop(Num)', 'Only the strings that are, or are not, a Num'],
    ['is(Num)  as(Num)', "Answer 'true' or 'false', or stop with an error"],
    ['lines words chars count sum', 'Functions that are already there'],
  ]],
  ['In and out', [
    ['input', 'What was typed in, or standard input'],
    ["read('a.txt')", 'The text of a file'],
    ['print', 'Show a value, and pass it on'],
    ["write('b.txt')  append('b.txt')", 'Put it in a file, and pass it on'],
  ]],
];
$('cards').append(...GUIDE.map(([title, rows]) => make('div', {},
  make('h3', { textContent: title }),
  make('dl', {}, ...rows.flatMap(([code, text]) => [
    make('dt', { textContent: code }), make('dd', { textContent: text }),
  ])))));

// ---- editor ----

const source = $('source');
const TOKENS = new RegExp([
  /(?<c>#[^\n]*)/,
  /(?<s>'[^']*'?|"(?:\\[^]|[^"\\])*"?)/,
  /(?<n>::?[A-Za-z_]\w*|\b[A-Z]\w*)/,
  /(?<k>\b(?:type|fn|let|match|once|each|fix|find|split|keep|drop|is|as|join|print|write|append|read|input|it)\b|=>|->)/,
  /\w+/,
].map((r) => r.source).join('|'), 'g');
let problems = [];

function paint() {
  const text = source.value;
  const wrong = problems.filter((p) => !p.prelude)
    .map((p) => [p.start, Math.max(p.end, p.start + 1)]);
  const nodes = [];
  // Cut a token where an underline starts or ends inside it.
  const add = (from, to, kind) => {
    const cuts = [from, ...wrong.flat().filter((i) => i > from && i < to), to].sort((a, b) => a - b);
    for (let i = 0; i + 1 < cuts.length; i++) {
      if (cuts[i] === cuts[i + 1]) continue;
      const piece = text.slice(cuts[i], cuts[i + 1]);
      const bad = wrong.some(([a, b]) => cuts[i] >= a && cuts[i + 1] <= b);
      nodes.push(kind || bad ? make(bad ? 'u' : 'span', { className: kind, textContent: piece }) : piece);
    }
  };
  let at = 0;
  for (const m of text.matchAll(TOKENS)) {
    add(at, m.index, '');
    add(m.index, m.index + m[0].length, Object.keys(m.groups).find((k) => m.groups[k]) ?? '');
    at = m.index + m[0].length;
  }
  add(at, text.length, '');
  $('paint').replaceChildren(...nodes, '\n');
}

let leaving = false;
source.addEventListener('keydown', (e) => {
  // Escape, then Tab, moves on to the next control.
  if (e.key === 'Tab' && !e.shiftKey && !leaving) {
    e.preventDefault();
    source.setRangeText('  ', source.selectionStart, source.selectionEnd, 'end');
    source.dispatchEvent(new Event('input'));
  }
  leaving = e.key === 'Escape';
});
addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); run(); }
});

function select(start, end) {
  source.focus();
  source.setSelectionRange(start, end);
  const line = source.value.slice(0, start).split('\n').length;
  const height = parseFloat(getComputedStyle(source).lineHeight);
  $('editor').scrollTop = Math.max(0, line * height - $('editor').clientHeight / 2);
}

// ---- input and files ----

let files = {};
function showFiles() {
  $('files').replaceChildren(...Object.keys(files).map((name, i) => {
    const area = make('textarea', { id: `file-${i}`, rows: 6, spellcheck: false, value: files[name] });
    area.addEventListener('input', () => { files[name] = area.value; changed(); });
    return make('div', {}, make('label', { htmlFor: area.id, textContent: name }), area);
  }));
}
$('add').addEventListener('submit', (e) => {
  e.preventDefault();
  const name = $('filename').value.trim();
  if (!name || Object.hasOwn(files, name)) return;
  files[name] = '';
  $('filename').value = '';
  showFiles();
  changed();
});

// ---- running ----

let worker, compiled, current = 0, busy = false, timer;

function spawn() {
  worker?.terminate();
  busy = false;
  worker = new Worker(EMBEDDED ? EMBEDDED.worker : 'worker.js');
  worker.onmessage = ({ data }) => {
    if (data.prelude) { $('library').textContent = data.prelude; return; }
    if (data.id !== current) return;
    if (data.crash) {
      spawn();
      show({ ok: false, output: '', files: {}, trace: [], diagnostics: [
        { error: true, message: 'The interpreter crashed', label: data.crash, prelude: true },
      ] }, 0);
      return;
    }
    busy = false;
    show(data.result, data.ms);
  };
  const glue = EMBEDDED ? null : new URL('pkg/regexmsky_wasm.js', location.href).href;
  worker.postMessage({ module: compiled, glue });
}

function run() {
  clearTimeout(timer);
  if (!compiled) return;
  if (busy) spawn();
  busy = true;
  $('status').textContent = 'running…';
  worker.postMessage({
    id: ++current,
    request: {
      source: source.value,
      input: $('input').value,
      files,
      trace: TRACE_LIMIT,
      trace_prelude: $('prelude').checked,
    },
  });
}

function changed() {
  clearTimeout(timer);
  timer = setTimeout(run, 350);
  try {
    localStorage.setItem(DRAFT, JSON.stringify(state()));
  } catch { /* Drafts are a convenience. */ }
}

const state = () => ({ source: source.value, input: $('input').value, files });
function load(saved) {
  source.value = saved.source ?? '';
  $('input').value = saved.input ?? '';
  files = { ...saved.files };
  $('inputs').open = Boolean(saved.input) || Object.keys(files).length > 0;
  problems = [];
  paint();
  showFiles();
  $('editor').scrollTop = 0;
}

// ---- results ----

let steps = [];

function show(result, ms) {
  problems = result.diagnostics ?? [];
  paint();
  $('problems').replaceChildren(...problems.map((p) => {
    const where = p.prelude ? 'Outside your program' : `Line ${p.line}`;
    const button = make('button', { type: 'button', className: p.error ? 'problem' : 'problem warn' },
      make('b', { textContent: `${where}: ${p.message}` }));
    for (const text of [p.label, p.help]) {
      if (text) button.append(make('span', { textContent: text }));
    }
    if (!p.prelude) button.addEventListener('click', () => select(p.start, p.end));
    return button;
  }));
  $('status').textContent = result.ok ? `in ${ms < 10 ? ms.toFixed(1) : Math.round(ms)} ms` : 'stopped by an error';
  $('output').textContent = result.output;
  $('written').replaceChildren(...Object.entries(result.files)
    .filter(([name, text]) => files[name] !== text)
    .flatMap(([name, text]) => [
      make('h3', { textContent: `Wrote ${name}` }), make('pre', { textContent: text, tabIndex: 0 }),
    ]));
  steps = result.trace;
  $('count').textContent = steps.length >= TRACE_LIMIT ? `the first ${TRACE_LIMIT}` : steps.length;
  $('trace').replaceChildren();
  more();
}

function more() {
  const from = $('trace').children.length;
  $('trace').append(...steps.slice(from, from + PAGE).map(row));
  $('more').hidden = $('trace').children.length >= steps.length;
}
$('more').addEventListener('click', more);

const LONG = 160;
/** Keep the ends of a long unchanged stretch. */
const brief = (s) => (s.length > LONG ? `${s.slice(0, 60)} … ${s.slice(-60)}` : s);

function row(step) {
  const title = make('button', {
    type: 'button',
    textContent: `${step.function ?? 'main'} · ${step.strategy}`,
    title: step.rules.join('\n'),
  });
  if (!step.prelude) title.addEventListener('click', () => select(step.start, step.end));
  const line = make('li', {}, title);
  line.style.paddingLeft = `${Math.min(step.depth - (step.function ? 1 : 0), 6) * 14}px`;
  step.before.forEach((piece, i) => {
    line.append(i % 2 ? make('mark', { textContent: piece }) : brief(piece));
  });
  line.append('\n→ ');
  const [head, , tail] = step.before;
  step.after.forEach((text, i) => {
    if (i) line.append('\n→ ');
    // With a single match, what replaced it is whatever lies between the unchanged ends.
    if (step.before.length === 3 && text.length >= head.length + tail.length
      && text.startsWith(head) && text.endsWith(tail)) {
      line.append(brief(head),
        make('mark', { className: 'new', textContent: text.slice(head.length, text.length - tail.length) }),
        brief(tail));
    } else {
      line.append(text);
    }
  });
  if (!step.after.length) line.append('(deleted)');
  return line;
}

// ---- examples and links ----

$('example').append(
  make('option', { value: '', textContent: 'Your own', disabled: true }),
  ...Object.keys(programs).map((name) => make('option', {
    value: name, textContent: name[0].toUpperCase() + name.slice(1),
  })));

function open(name) {
  load({ source: programs[name], files: name === 'log' ? sampleFiles : {} });
  $('example').value = name;
  run();
}
$('example').addEventListener('change', (e) => {
  const name = e.target.value;
  history.replaceState(null, '', `#${name}`);
  try { localStorage.removeItem(DRAFT); } catch { /* see above */ }
  open(name);
});
for (const id of ['source', 'input']) {
  $(id).addEventListener('input', () => {
    if (id === 'source') {
      problems = [];
      paint();
      $('example').value = '';
    }
    changed();
  });
}
$('prelude').addEventListener('change', run);
$('run').addEventListener('click', run);

const encode = (value) => btoa(String.fromCharCode(...new TextEncoder().encode(JSON.stringify(value))))
  .replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');
const decode = (text) => JSON.parse(new TextDecoder().decode(Uint8Array.from(
  atob(text.replaceAll('-', '+').replaceAll('_', '/')), (c) => c.charCodeAt(0))));

// A page inside another one can't put a program in its address, so it copies the text instead.
if (EMBEDDED) $('share').textContent = 'Copy program';
$('share').addEventListener('click', async () => {
  const label = $('share').textContent;
  let text = source.value;
  if (!EMBEDDED) {
    history.replaceState(null, '', `#p=${encode(state())}`);
    text = location.href;
  }
  try {
    await navigator.clipboard.writeText(text);
    $('share').textContent = 'Copied';
  } catch {
    $('share').textContent = EMBEDDED ? "Couldn't copy" : 'Link is in the address bar';
  }
  setTimeout(() => { $('share').textContent = label; }, 1800);
});

function openFromAddress() {
  const hash = location.hash.slice(1);
  if (Object.hasOwn(programs, hash)) { open(hash); return true; }
  if (hash.startsWith('p=')) {
    try {
      load(decode(hash.slice(2)));
      $('example').value = '';
      run();
      return true;
    } catch { /* A damaged link: start as usual. */ }
  }
  return false;
}
addEventListener('hashchange', openFromAddress);

if (!openFromAddress()) {
  let draft;
  try { draft = JSON.parse(localStorage.getItem(DRAFT)); } catch { /* see above */ }
  if (draft?.source) {
    load(draft);
    $('example').value = '';
  } else {
    open('addition');
  }
}

(async () => {
  $('status').textContent = 'loading…';
  try {
    compiled = EMBEDDED
      ? await WebAssembly.compile(EMBEDDED.wasm())
      : await WebAssembly.compile(await (await fetch('pkg/regexmsky_wasm_bg.wasm')).arrayBuffer());
    spawn();
    run();
  } catch (e) {
    $('status').textContent = `couldn't start: ${e.message}`;
  }
})();
}
