// SkyCtl Imager's window. It renders the core's View and sends Acts; every rule lives in
// the core (crates/imager-core/src/flow.rs). No innerHTML: every text goes in as text.
'use strict';

// ---------- bridge: the Tauri app, or the preview server (browser tests) ----------
const T = window.__TAURI__;
const bridge = T
  ? {
      view: () => T.core.invoke('view'),
      act: (act) => T.core.invoke('act', { act }),
      pickFolder: () => T.core.invoke('pick_folder'),
      pickFile: () => T.core.invoke('pick_file'),
      readKey: () => T.core.invoke('read_pub_key'),
      openPath: (path) => T.core.invoke('open_path', { path }),
      openUrl: (url) => T.core.invoke('open_url', { url }),
    }
  : {
      view: () => fetch('/api/view').then((r) => r.json()),
      act: (act) =>
        fetch('/api/act', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(act) }).then(async (r) => {
          const j = await r.json();
          if (!r.ok) throw j.error || 'refused';
          return j;
        }),
      pickFolder: async () => window.prompt('Folder for the backups (preview: type a full path)') || null,
      pickFile: async () => window.prompt('Image bundle (a folder with manifest.json, or a .tar; full path)') || null,
      readKey: async () => window.prompt('Paste the SSH public key') || null,
      openPath: async () => {},
      openUrl: async () => {},
    };

// ---------- tiny DOM helpers ----------
function h(tag, attrs, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'value') el.value = v;
    else if (k === 'checked') el.checked = !!v;
    else if (k === 'style') Object.assign(el.style, v);
    else el.setAttribute(k, v === true ? '' : v);
  }
  add(el, kids);
  return el;
}
function add(el, kids) {
  for (const k of kids.flat(9)) {
    if (k === null || k === undefined || k === false) continue;
    el.append(k instanceof Node ? k : document.createTextNode(String(k)));
  }
}
const NS = 'http://www.w3.org/2000/svg';
function s(tag, attrs, ...kids) {
  const el = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs || {})) el.setAttribute(k, v);
  for (const k of kids.flat(9)) if (k) el.append(k instanceof Node ? k : document.createTextNode(String(k)));
  return el;
}

// ---------- formats ----------
function size(b) {
  if (b === null || b === undefined) return '';
  if (b >= 1e9) return (b / 1e9).toFixed(b >= 1e11 ? 0 : 1) + ' GB';
  if (b >= 1e6) return Math.round(b / 1e6) + ' MB';
  if (b >= 1e3) return Math.round(b / 1e3) + ' kB';
  return b + ' B';
}
function day(utc) {
  if (!utc) return '';
  const d = new Date(utc);
  const today = new Date();
  if (d.toDateString() === today.toDateString()) return 'today';
  return d.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}
function minutesLeft(p) {
  if (!p || !p.bytes_per_sec || p.done_bytes <= 0) return '';
  const s = (p.total_bytes - p.done_bytes) / p.bytes_per_sec;
  if (s < 90) return 'about a minute left';
  return 'about ' + Math.round(s / 60) + ' min left';
}
function rate(p) {
  return p && p.bytes_per_sec ? Math.round(p.bytes_per_sec / 1e6) + ' MB/s' : '';
}

// ---------- drawings (generic line style, no maker's logo; from the mockups) ----------
function boxDrawing({ hi = [], usb = false, v12 = false, hold = false, numbers = {} } = {}) {
  const t = (x, y, str, size = 10, col = '#cdc5c0') => s('text', { x, y, 'text-anchor': 'middle', 'font-size': size, fill: col, stroke: 'none' }, str);
  const ring = (name, cx, cy, r) => (hi.includes(name) ? s('circle', { cx, cy, r, fill: 'none', stroke: '#F2652A', 'stroke-width': 2.5 }) : null);
  const num = (name, x, y) =>
    numbers[name]
      ? [s('circle', { cx: x, cy: y, r: 11, fill: '#F2652A', stroke: 'none' }), s('text', { x, y: y + 4.5, 'text-anchor': 'middle', 'font-size': 13, 'font-weight': 800, fill: '#0E0C0B', stroke: 'none' }, numbers[name])]
      : null;
  const ports = [];
  for (let i = 0; i < 4; i++) {
    const x = 172 + i * 24;
    ports.push(s('circle', { cx: x, cy: 80, r: 6 }), s('circle', { cx: x, cy: 80, r: 1.8, fill: '#a39a95', stroke: 'none' }), t(x, 98, String(i + 1), 9.5, '#a39a95'));
  }
  return s(
    'svg',
    { viewBox: '0 0 330 260', 'font-family': 'system-ui', fill: 'none', stroke: '#a39a95', 'stroke-width': 1.5, role: 'img', 'aria-label': 'The port side of the box' },
    s('rect', { x: 20, y: 40, width: 290, height: 110, rx: 14 }),
    s('path', { d: 'M34 40 L48 22 H296 L310 40', stroke: '#6b6360' }),
    t(165, 14, 'PORT SIDE OF THE BOX', 11, '#a39a95'),
    s('circle', { cx: 52, cy: 80, r: 5 }), t(52, 100, 'RESET'), ring('reset', 52, 80, 11),
    s('rect', { x: 80, y: 75, width: 24, height: 10, rx: 5 }), t(92, 100, 'USB-C'), ring('usbc', 92, 80, 18),
    s('circle', { cx: 134, cy: 80, r: 9 }), s('circle', { cx: 134, cy: 80, r: 2.5, fill: '#a39a95' }), t(134, 104, '12 V IN'), ring('dcin', 134, 80, 16),
    ports,
    t(208, 112, '12 V OUT'),
    s('rect', { x: 272, y: 66, width: 22, height: 9, rx: 1.5 }), s('rect', { x: 272, y: 84, width: 22, height: 9, rx: 1.5 }), t(283, 108, 'USB'),
    usb ? [s('path', { d: 'M92 86 V120 C92 160 70 170 70 200', stroke: '#cdc5c0', 'stroke-width': 3 }), s('rect', { x: 30, y: 200, width: 80, height: 44, rx: 4, stroke: '#cdc5c0' }), s('path', { d: 'M20 248 H120', stroke: '#cdc5c0', 'stroke-width': 2 }), t(70, 227, 'this computer')] : null,
    v12 ? [s('path', { d: 'M134 90 V130 C134 165 190 170 190 200', stroke: '#cdc5c0', 'stroke-width': 3 }), s('rect', { x: 160, y: 200, width: 60, height: 32, rx: 5, stroke: '#cdc5c0' }), t(190, 221, '12 V supply')] : null,
    hold ? [s('path', { d: 'M52 70 L40 30', stroke: '#F2652A', 'stroke-width': 3, 'stroke-linecap': 'round' }), s('text', { x: 18, y: 140, 'font-size': 10.5, fill: '#F2652A', stroke: 'none', 'font-weight': 700 }, 'hold')] : null,
    num('reset', 30, 62), num('usbc', 112, 62), num('dcin', 152, 62)
  );
}
function smallBox(off) {
  const c = off ? '#6b6360' : '#cdc5c0';
  return s('svg', { viewBox: '0 0 92 64', fill: 'none', stroke: c, 'stroke-width': 1.5 },
    s('rect', { x: 6, y: 18, width: 80, height: 38, rx: 6 }), s('path', { d: 'M12 18 L18 9 H74 L80 18' }),
    s('circle', { cx: 18, cy: 37, r: 2 }), s('rect', { x: 26, y: 34, width: 10, height: 5, rx: 2.5 }), s('circle', { cx: 46, cy: 37, r: 4 }),
    s('circle', { cx: 58, cy: 37, r: 2.5 }), s('circle', { cx: 66, cy: 37, r: 2.5 }), s('circle', { cx: 74, cy: 37, r: 2.5 }));
}
function cardBox() {
  return s('svg', { viewBox: '0 0 92 64', fill: 'none', stroke: '#6b6360', 'stroke-width': 1.5 },
    s('rect', { x: 6, y: 14, width: 80, height: 42, rx: 6 }), s('path', { d: 'M58 14 v-8 h16 l4 4 v4' }), s('path', { d: 'M62 9h2M67 9h2' }),
    s('circle', { cx: 20, cy: 35, r: 3 }), s('circle', { cx: 32, cy: 35, r: 3 }));
}
function icon(name) {
  const p = {
    backup: [s('path', { d: 'M10 3v9M6.5 8.5 10 12l3.5-3.5' }), s('path', { d: 'M3.5 13v2.5h13V13' })],
    install: [s('rect', { x: 3, y: 4, width: 14, height: 12, rx: 2 }), s('path', { d: 'M6.5 10.5 9 13l4.5-5' })],
    restore: [s('path', { d: 'M4 10a6 6 0 1 0 2-4.5' }), s('path', { d: 'M4 3.5V7h3.5' })],
    linux: [s('rect', { x: 3, y: 4, width: 14, height: 12, rx: 2 }), s('path', { d: 'M6 8.5l2.2 1.8L6 12M10 12.5h4' })],
    file: [s('path', { d: 'M5 2.5h6.5L15 6v11.5H5z' }), s('path', { d: 'M11.5 2.5V6H15' })],
  }[name];
  if (name === 'skyctl') return h('img', { src: 'logo-mark.svg', alt: '', style: { width: '26px', height: '26px' } });
  return s('svg', { width: 22, height: 22, viewBox: '0 0 20 20', fill: 'none', stroke: 'currentColor', 'stroke-width': 1.7, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }, p);
}

// ---------- state ----------
let V = null;
let lastKey = '';
let busy = false;
let flash = '';
let modal = null;
let form = null; // the settings being edited

// Acts run one after another, in the order they were asked for.
let chain = Promise.resolve();
function act(a) {
  chain = chain.then(() => doAct(a)).catch((e) => console.error('act failed', e));
  return chain;
}
async function doAct(a) {
  busy = true;
  flash = '';
  try {
    V = await bridge.act(a);
  } catch (e) {
    flash = String(e);
    try { V = await bridge.view(); } catch (_) { /* keep the old view */ }
  }
  busy = false;
  render(true);
}

async function poll() {
  try {
    V = await bridge.view();
    render(false);
  } catch (_) { /* the next poll tries again */ }
  setTimeout(poll, 400);
}

// ---------- frame ----------
function btn(label, { pri, danger, disabled, ghost, onclick, testid } = {}) {
  const cls = ['btn', pri && !disabled ? 'pri' : '', danger && !disabled ? 'danger' : '', disabled ? 'dis' : '', ghost ? 'ghost' : ''].join(' ');
  return h('button', { class: cls, disabled: !!disabled, 'aria-disabled': disabled ? 'true' : null, onclick: disabled ? null : onclick, 'data-testid': testid }, label);
}
function systemLabel(v) {
  const sy = v.system;
  if (!sy) return null;
  if (sy.kind === 'skyctl') return `SkyCtl ${sy.version} (on Base ${sy.base_version})`;
  if (sy.kind === 'base') return `Base Linux (Nightbase) ${sy.version}`;
  return `${sy.title} ${sy.version} (file)`;
}
const ACTION = { backup: 'Back up', install: 'Install a system', restore: 'Restore the box\'s own software' };

function sidebar(v) {
  const steps = v.steps.map((st, i) =>
    h('div', { class: 'st ' + st.state }, h('span', { class: 'm' }, st.state === 'done' ? '✓' : st.state === 'fail' ? '!' : String(i + 1)), st.label)
  );
  return h('aside', { class: 'steps' },
    h('div', { class: 'brand' }, h('img', { src: 'logo-mark.svg', alt: '' }), h('b', {}, 'Sky', h('i', {}, 'Ctl')), h('span', {}, 'Imager')),
    h('div', { class: 'sel' + (v.box_name ? '' : ' empty') }, h('small', {}, 'Box'), h('b', {}, v.box_name || 'Not chosen')),
    h('div', { class: 'sel' + (v.action ? '' : ' empty') }, h('small', {}, 'Action'), h('b', {}, v.action ? ACTION[v.action] : 'Not chosen')),
    v.action === 'install' && v.system && v.screen !== 'choose_action' ? h('div', { class: 'sel' }, h('small', {}, 'System'), h('b', {}, systemLabel(v))) : null,
    steps.length ? [h('div', { class: 'stephd' }, 'Steps'), steps] : null,
    h('div', { class: 'foot' },
      steps.length ? null : 'SkyCtl Imager is not made by, or affiliated with, the makers of the boxes it lists. Their names only say which box is meant.',
      v.sim ? simBar(v) : null)
  );
}

function simBar(v) {
  const sm = v.sim;
  const b = (label, op, on) => h('button', { class: on ? 'on' : '', onclick: () => act({ type: 'sim', op }), 'data-testid': 'sim-' + op }, label);
  return h('div', { class: 'simbar', 'data-testid': 'simbar' },
    h('b', {}, 'Simulated box: ' + (sm.present === 'loader' ? 'in download mode' : sm.present === 'maskrom' ? 'in Maskrom' : 'not on USB')),
    b('Download mode', 'plug_loader'), b('Unplug', 'unplug'), b('Power cycle', 'power_cycle'), b('Maskrom', 'plug_maskrom'),
    b(sm.auto ? 'Person: auto' : 'Person: by hand', sm.auto ? 'auto_off' : 'auto_on', sm.auto),
    b('Pull cable mid-write', 'fail_write', sm.fail_armed),
    b('32 MB read limit', sm.read_limit ? 'read_limit_off' : 'read_limit_on', sm.read_limit));
}

function waitPanel(done, title, sub, testid) {
  return h('div', { class: 'wait' + (done ? ' ok' : ''), 'data-testid': testid || 'wait', role: 'status' },
    done ? h('span', { class: 'dotok' }, '✓') : h('span', { class: 'spin' }),
    h('div', {}, h('b', {}, title), h('span', {}, sub)));
}

function note(kind, ...kids) {
  return h('div', { class: 'note' + (kind ? ' ' + kind : '') }, ...kids);
}

function enterDownloadSteps() {
  return h('ol', { class: 'do' },
    h('li', {}, h('div', {}, 'Unplug the 12 V supply from the box.')),
    h('li', {}, h('div', {}, 'Plug a USB-C data cable from the box into this computer.', h('small', {}, 'A charging-only cable will not work.'))),
    h('li', {}, h('div', {}, 'Press and hold ', h('b', {}, 'RESET'), '.')),
    h('li', {}, h('div', {}, 'Still holding it, plug the 12 V supply back in.')),
    h('li', {}, h('div', {}, 'Keep holding for 5 seconds, then let go.')));
}
function enterPic() {
  return h('div', { class: 'pic' }, boxDrawing({ hi: ['reset', 'usbc', 'dcin'], usb: true, v12: true, hold: true, numbers: { reset: '3', usbc: '2', dcin: '4' } }));
}
function waitLoader(v, foundSub) {
  return v.seen === 'loader'
    ? waitPanel(true, 'Seen in download mode', foundSub)
    : waitPanel(false, 'Waiting for the box in download mode over USB…', 'Nothing seen after 20 seconds? Unplug 12 V and start again from step 3.');
}

function partRows(parts, labels) {
  return h('div', { class: 'parts', 'data-testid': 'parts' }, parts.map((p) => {
    const pct = p.bytes ? Math.min(100, (100 * p.done) / p.bytes) : 0;
    const st = labels[p.state] || [p.state.toUpperCase(), ''];
    const bar = st[1] === 'ok' ? 'prog ok' : st[1] === 'bad' ? 'prog bad' : 'prog';
    return h('div', { class: 'part' },
      h('span', { class: 'n' }, p.label, h('small', {}, p.note || p.name)),
      h('span', { class: 'pw' }, h('div', { class: bar }, h('i', { style: { width: (st[1] === 'ok' ? 100 : pct) + '%' } }))),
      h('span', { class: 's' }, size(p.bytes)),
      h('span', { class: 'badge ' + st[1] }, st[0]));
  }));
}
const COPY_LABELS = { next: ['Next', ''], copying: ['Copying', 'run'], checking: ['Checking', 'run'], checked: ['Checked', 'ok'] };
const WRITE_LABELS = { next: ['Next', ''], writing: ['Writing', 'run'], written: ['Written', 'ok'], stopped: ['Stopped', 'bad'] };

function backupPath(v, lb) {
  return lb ? v.backups_dir + ' / ' + lb.folder_name : v.backups_dir;
}

// ---------- screens ----------
const screens = {
  choose_box(v) {
    const chosen = v.box_id;
    const cards = v.boxes.map((b) =>
      h('button', {
        class: 'boxc' + (b.supported ? (chosen === b.id ? ' on' : '') : ' off'),
        'aria-disabled': b.supported ? null : 'true',
        'aria-pressed': chosen === b.id ? 'true' : 'false',
        'data-testid': 'box-' + b.id,
        onclick: b.supported ? () => act({ type: 'choose_box', id: b.id }) : null,
      },
      b.drawing === 'card' ? cardBox() : smallBox(!b.supported),
      h('div', {},
        h('div', { class: 'nm' }, b.card_title + ' ', h('span', { class: 'badge' + (b.supported ? ' ok' : '') }, b.supported ? 'Supported' : 'Not yet')),
        h('div', { class: 'd' }, b.summary),
        h('div', { class: 'r' }, b.detail))));
    return {
      main: [
        h('h1', {}, 'Choose your box'),
        h('p', { class: 'lead' }, 'SkyCtl Imager installs a system on a box, backs it up and puts its own software back. Pick the box in front of you.'),
        h('div', { class: 'grid' }, cards),
        note('', h('b', {}, 'Which one do I have? '), 'Turn the box over and read the IC number on the label. The storage size does not tell the two ASIAIR Plus boxes apart: both come in 32 GB. ',
          h('button', { class: 'lk', onclick: () => { modal = 'label'; render(true); } }, 'Show me where the label is')),
      ],
      foot: [btn('Help', { ghost: true, onclick: () => { modal = 'help'; render(true); } }), h('span', { class: 'sp' }), btn('Next', { pri: true, disabled: !v.can_next, onclick: () => act({ type: 'next' }), testid: 'next' })],
    };
  },

  choose_action(v) {
    const lb = v.last_backup;
    const card = (a, ic, title, text, badge, open) =>
      h('button', {
        class: 'act' + (!open ? ' off' : v.action === a ? ' on' : ''),
        'aria-disabled': open ? null : 'true',
        'data-testid': 'action-' + a,
        onclick: open ? () => act({ type: 'choose_action', action: a }) : null,
      }, h('span', { class: 'ic' }, icon(ic)), h('div', { class: 'tx' }, h('b', {}, title), h('span', {}, text)), badge);
    const cards = v.has_checked_backup
      ? [
          card('install', 'install', 'Install a system', 'SkyCtl, or the plain base Linux. The box\'s picture storage becomes the system\'s data storage.', h('span', { class: 'badge ok' }, 'Backup checked'), true),
          card('backup', 'backup', 'Back up', `Last backup of this box: ${day(lb.created_utc)}, ${size(lb.bytes)}, checked. You can make another.`, null, true),
          card('restore', 'restore', 'Restore the box\'s own software', 'Writes your backup back. What was installed, and its recordings on the box, are erased.', null, true),
        ]
      : [
          card('backup', 'backup', 'Back up', 'Copies this box\'s system to this computer and checks every part. Nothing on the box changes.', h('span', { class: 'badge run' }, 'Do this first'), true),
          card('install', 'install', 'Install a system', 'Needs a checked backup of this box first: it is the only way back to the box\'s own software (its maker publishes none).', null, false),
          card('restore', 'restore', 'Restore the box\'s own software', 'No backup of this box on this computer yet.', null, false),
        ];
    return {
      main: [
        h('h1', {}, 'What do you want to do?'),
        h('p', { class: 'lead' }, 'Backups are kept in ', h('code', {}, v.backups_dir), '. ',
          h('button', { class: 'lk', onclick: async () => { const p = await bridge.pickFolder(); if (p) act({ type: 'set_backups_dir', path: p }); } }, 'Change')),
        h('div', { class: 'acts' }, cards),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Next', { pri: true, disabled: !v.can_next, onclick: () => act({ type: 'next' }), testid: 'next' })],
    };
  },

  backup_connect(v) {
    return {
      main: [
        h('h1', {}, 'Put the box in download mode'),
        h('p', { class: 'lead' }, 'The box stays closed. SkyCtl Imager reads its system over USB in download mode; nothing on the box changes in this step.'),
        h('div', { class: 'two' }, enterPic(), h('div', { class: 'ins' }, enterDownloadSteps(),
          note('', 'What is read: the box\'s system, part by part. Not read: the picture storage (your pictures stay on the box). It goes to ', h('code', {}, v.backups_dir), '.'),
          waitLoader(v, 'Next: copy and check its system.'))),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Back up', { pri: true, disabled: !v.can_next, onclick: () => act({ type: 'start_backup' }), testid: 'start-backup' })],
    };
  },

  backup_copy(v) {
    const p = v.progress || { parts: [], done_bytes: 0, total_bytes: 0 };
    const pct = p.total_bytes ? (100 * p.done_bytes) / p.total_bytes : 0;
    return {
      main: [
        h('h1', {}, 'Copying the box\'s system'),
        h('p', { class: 'lead' }, 'Each part is copied, then read again and compared (SHA-256). Keep the box powered and the USB cable in.'),
        h('div', { class: 'mb' }, h('span', { class: 'big' }, `${size(p.done_bytes)} of ${size(p.total_bytes)}`), ' ', h('span', { class: 'why' }, [minutesLeft(p), rate(p)].filter(Boolean).join(' · '))),
        h('div', { class: 'prog mb' }, h('i', { style: { width: pct + '%' } })),
        partRows(p.parts, COPY_LABELS),
        note('', 'If the copy stops, start again: the box has not changed.'),
      ],
      foot: [btn('Stop', { onclick: () => act({ type: 'stop' }), testid: 'stop' }), h('span', { class: 'sp' }), btn('Next', { disabled: true })],
    };
  },

  backup_done(v) {
    const lb = v.last_backup;
    const p = v.progress || { parts: [] };
    return {
      main: [
        h('h1', {}, 'Backup copied and checked'),
        h('p', { class: 'lead' }, `${size(lb && lb.bytes)} in `, h('code', {}, backupPath(v, lb)), '. Every part matched when read again.'),
        partRows(p.parts, COPY_LABELS),
        note('warn', h('span', { class: 'tri' }), h('b', {}, 'Keep this backup. '), 'It is the only way back to the box\'s own software: its maker publishes none. Copy the folder to a second disk too.'),
      ],
      foot: [
        btn('Show the folder', { onclick: () => lb && bridge.openPath(lb.folder) }),
        h('span', { class: 'sp' }),
        btn('Done', { onclick: () => act({ type: 'to_start' }) }),
        btn('Install a system next', { pri: true, testid: 'install-next', onclick: async () => { await act({ type: 'to_start' }); await act({ type: 'choose_action', action: 'install' }); await act({ type: 'next' }); } }),
      ],
    };
  },

  backup_failed(v) {
    const e = v.error || {};
    let title = 'The backup stopped', lead = [e.message || ''], kv = null, extra = null;
    if (e.code === 'read_limit') {
      title = 'The box would not let its whole system be read';
      lead = ['In download mode this box serves only its first 32 MB; past that it answered with filler instead of data. ', h('b', {}, 'Nothing was changed on the box'), ', and no backup was kept.'];
      kv = h('div', { class: 'kv mt' }, h('span', {}, 'What happened'), h('b', {}, 'Reads past the first 32 MB came back as filler (0xCC)'), h('span', {}, 'Box'), h('b', {}, 'Its download mode limits reads'));
      extra = note('', 'Without a backup SkyCtl Imager installs nothing. A way to read the whole system over USB, with the case closed, is not known yet for this box.');
    } else if (e.code === 'cancelled') {
      title = 'The backup was stopped';
      lead = ['Nothing on the box changed, and the half-made copy was removed. Start again when you are ready.'];
    } else if (e.code === 'disconnected') {
      lead = ['The box left USB during the copy. ', h('b', {}, 'Nothing on the box changed'), '; the half-made copy was removed. Check the cable and start again.'];
    }
    return {
      main: [h('h1', {}, title), h('p', { class: 'lead' }, lead), kv, extra],
      foot: [btn('Save the log', { ghost: true, onclick: () => act({ type: 'save_log' }) }), v.log_saved ? h('span', { class: 'why' }, 'Saved: ' + v.log_saved) : null, h('span', { class: 'sp' }), btn('Back to the start', { onclick: () => act({ type: 'to_start' }), testid: 'to-start' })],
    };
  },

  choose_system(v) {
    const cat = Object.fromEntries(v.catalogue.map((c) => [c.kind, c]));
    const kind = v.system && v.system.kind;
    const opt = (k, ic, name, badge, badgeCls, desc, meta, open, extraCls) =>
      h('button', {
        class: 'act' + (extraCls || '') + (!open ? ' off' : kind === k ? ' on' : ''),
        'data-testid': 'system-' + k,
        'aria-disabled': open ? null : 'true',
        onclick: open ? (k === 'file' ? async () => { const p = await bridge.pickFile(); if (p) act({ type: 'choose_system', kind: 'file', path: p }); } : () => act({ type: 'choose_system', kind: k })) : null,
      },
      h('span', { class: 'ic' }, icon(ic)),
      h('div', { class: 'tx' }, h('b', {}, name, ' ', h('span', { class: 'badge ' + badgeCls }, badge)), h('span', {}, desc), h('span', { class: 'why' }, meta)),
      h('span', { class: 'radio' + (kind === k ? ' on' : '') }));
    const sk = cat.skyctl, ba = cat.base;
    const meta = (c, tail) => (c && c.available ? `${c.kind === 'skyctl' ? `SkyCtl ${c.version} on Base ${c.base_version}` : `Base ${c.version}`} · ${size(c.size_bytes)} · checksums checked · ${tail}` : 'Not published yet.');
    return {
      main: [
        h('h1', {}, 'Choose the system'),
        h('p', { class: 'lead' }, 'Both are built from the same base for this box. SkyCtl is the base with SkyCtl on top.'),
        h('div', { class: 'acts' },
          opt('skyctl', 'skyctl', 'SkyCtl', 'Recommended', 'ok', 'The base Linux with SkyCtl installed and started: open it in a browser from your phone or computer.', meta(sk, 'updates through apt'), sk && sk.available),
          opt('base', 'linux', 'Base Linux (Nightbase)', 'For your own software', '', 'Debian for this box, with its Wi-Fi, Bluetooth, 12 V ports and storage working, and nothing else. You log in over SSH and install what you want.', meta(ba, 'SkyCtl can be added later with apt'), ba && ba.available),
          opt('file', 'file', 'An image file on this computer', 'To decide', 'warn',
            'For testing a build of the base or of SkyCtl. There is no SkyCtl signing key yet: a file is checked by its checksums only, and written only after a second confirmation.',
            kind === 'file' ? `Chosen: ${v.system.file_name} (${v.system.title} ${v.system.version}). Only the kernel, system and data parts are written; the start-up area never.` : 'The same rules apply: only the kernel, system and data parts are written; the start-up area never.', true, ' decide')),
        v.system_error ? h('div', { class: 'err-line', role: 'alert' }, 'That file cannot be used: ' + v.system_error) : null,
        kind === 'file'
          ? h('label', { class: 'chk mt' + (v.custom_confirmed ? ' on' : '') }, h('input', { type: 'checkbox', checked: v.custom_confirmed, 'data-testid': 'confirm-file', onchange: (e) => act({ type: 'confirm_custom', on: e.target.checked }) }),
              h('span', { class: 'bx' }, v.custom_confirmed ? '✓' : ''), h('div', {}, 'Write this file even though no SkyCtl key vouches for it.'))
          : null,
        note('', 'Not sure? Choose SkyCtl. You can install the other one later; each install erases the box again.'),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Next', { pri: true, disabled: !v.can_next, onclick: () => act({ type: 'next' }), testid: 'next' })],
    };
  },

  windows_driver(v) {
    return {
      main: [
        h('h1', {}, 'Windows needs a USB driver, once'),
        h('p', { class: 'lead' }, 'To talk to the box in download mode, Windows needs a standard USB driver (WinUSB) for it. Windows asks for an administrator\'s permission to install it. You do this once per computer.'),
        h('div', { class: 'kv' }, h('span', {}, 'What is installed'), h('b', {}, 'Microsoft\'s own WinUSB driver, for this device only'), h('span', {}, 'What it changes'), h('b', {}, 'Nothing else on this computer'), h('span', {}, 'To remove it'), h('b', {}, 'Device Manager')),
        note('warn', 'Not built into this version yet: install WinUSB for the device 2207:350a with Zadig (zadig.akeo.ie), then press Skip.'),
        note('', 'On a Mac nothing is needed. On Linux the app asks once for your password to add a device rule.'),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Skip', { onclick: () => act({ type: 'next' }) }), btn('Install the driver', { disabled: true })],
    };
  },

  reset_enter(v) {
    return {
      main: [
        h('h1', {}, 'Test the reset button'),
        h('p', { class: 'lead' }, 'Before anything is written, we check that this box\'s way back works: the reset button starts it in ', h('b', {}, 'download mode'), ', where SkyCtl Imager can write it over USB. Nothing is written in this step.'),
        h('div', { class: 'two' }, enterPic(), h('div', { class: 'ins' }, enterDownloadSteps(), waitLoader(v, 'Next: leave it again.'))),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Next', { disabled: true })],
    };
  },

  reset_leave(v) {
    const still = v.seen === 'loader' && !v.reset_left;
    return {
      main: [
        h('h1', {}, 'Now leave download mode'),
        h('p', { class: 'lead' }, 'The box answered in download mode: the way back works on this box. Now let it start normally, to show it comes back by itself.'),
        h('div', { class: 'two' },
          h('div', { class: 'pic' }, boxDrawing({ hi: ['dcin'], usb: true, numbers: { dcin: '1' } })),
          h('div', { class: 'ins' },
            waitPanel(true, 'Seen in download mode', 'Over USB, as an RK3568 device in download mode.', 'seen'),
            h('ol', { class: 'do mt' },
              h('li', { class: v.reset_left ? 'ok' : 'cur' }, h('div', {}, 'Unplug the 12 V supply, wait 3 seconds and plug it back in. Do not touch RESET.')),
              h('li', { class: v.reset_passed ? 'ok' : '' }, h('div', {}, 'Wait. The box starts its own software as before.'))),
            still ? note('warn', 'The box is still in download mode. Unplug the 12 V supply and plug it back in without holding RESET.') : null,
            v.reset_passed
              ? waitPanel(true, 'The box started by itself', 'Next: your settings.')
              : waitPanel(false, 'Waiting for the box to start normally…', 'About a minute. Leave the USB cable in.'))),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Next', { pri: true, disabled: !v.can_next, onclick: () => act({ type: 'next' }), testid: 'next' })],
    };
  },

  settings(v) {
    if (!form) form = { ...v.settings };
    const base = v.settings.system === 'base';
    const err = v.settings_error;
    const field = (id, label, input, help) =>
      h('div', {}, h('label', { class: 'lbl', for: 'f-' + id }, label), input, err && err[0] === id ? h('p', { class: 'ferr', role: 'alert' }, err[1]) : help ? h('p', { class: 'why' }, help) : null);
    const inp = (id, type, ph) => h('input', { id: 'f-' + id, class: 'in', type, value: form[id] || '', placeholder: ph || null, autocomplete: 'off', spellcheck: 'false', oninput: (e) => { form[id] = e.target.value; } });
    const country = h('select', { id: 'f-country', class: 'in', onchange: (e) => { form.country = e.target.value; } },
      h('option', { value: '' }, 'Choose your country'),
      v.countries.map(([c, n]) => h('option', { value: c, selected: form.country === c ? true : null }, n)));
    country.value = form.country || '';
    const host = form.hostname || (base ? 'astrobox' : 'skyctl');
    const fields = [
      field('wifi_name', 'Box Wi-Fi name', inp('wifi_name', 'text'), `Suggested: ${base ? 'Base' : 'SkyCtl'} and four letters. The box starts this Wi-Fi by itself.`),
      field('wifi_password', 'Box Wi-Fi password', inp('wifi_password', 'password'), 'At least 8 characters.'),
      field('country', 'Country', country, 'Sets the Wi-Fi channels the box may use.'),
      field('hostname', 'Box name on the network', inp('hostname', 'text'), base ? `Reached as ${host}.local` : `You will open it as http://${host}.local:8080`),
    ];
    if (base) {
      fields.push(
        field('user_name', 'User name', inp('user_name', 'text'), 'A normal user with sudo. There is no root login.'),
        field('user_password', 'Password', inp('user_password', 'password'), 'Required: SSH is on.'),
        field('ssh_key', 'SSH public key (optional)',
          h('div', { style: { display: 'flex', gap: '6px' } }, inp('ssh_key', 'text', 'Paste a key, or choose a .pub file'),
            btn('Choose…', { onclick: async () => { const k = await bridge.readKey(); if (k) { form.ssh_key = k.trim(); render(true); } } })),
          'With a key, password login over SSH can be turned off.'));
    } else {
      fields.push(h('div', { style: { gridColumn: '1 / 3' } }, field('admin_password', 'SkyCtl password (admin)', inp('admin_password', 'password', 'Optional: set it now or later in SkyCtl\'s Settings > Security'))));
    }
    return {
      main: [
        h('h1', {}, 'Your settings'),
        h('p', { class: 'lead' }, base ? 'Asked once and written with the system. Base Linux has no web page: you log in over SSH.' : 'Asked once and written with the system. You can change all of them later in SkyCtl\'s Settings.'),
        h('form', { class: 'form', onsubmit: (e) => e.preventDefault() }, fields),
        note('', 'Also taken from your backup, on this computer: the box\'s Wi-Fi and Bluetooth chip files. They are the maker\'s and never come from us.'),
      ],
      foot: [btn('Back', { onclick: () => { form = null; act({ type: 'back' }); } }), h('span', { class: 'sp' }),
        btn('Next', { pri: true, testid: 'next', onclick: async () => { await act({ type: 'set_settings', settings: { ...form, system: v.settings.system } }); await act({ type: 'next' }); } })],
    };
  },

  erase(v) {
    const lb = v.last_backup;
    const sysName = v.system ? (v.system.kind === 'skyctl' ? `SkyCtl ${v.system.version} on Base ${v.system.base_version}` : v.system.kind === 'base' ? `Base Linux (Nightbase) ${v.system.version}` : `${v.system.title} ${v.system.version} (file)`) : '';
    return {
      main: [
        h('h1', {}, 'Erase and install'),
        h('p', { class: 'lead' }, 'Read this before you go on.'),
        h('div', { class: 'redblock', role: 'alert' },
          h('b', { class: 't' }, h('span', { class: 'tri bad' }), 'The pictures on the box will be erased'),
          h('p', {}, `The box's picture storage${v.data_bytes ? ` (${size(v.data_bytes)})` : ''} becomes the new system's data storage. Every picture still on it is lost. `, h('b', {}, 'Your backup does not contain them'), ', and restoring the box later brings back an empty picture storage.')),
        h('label', { class: 'chk mt' + (v.erase_ticked ? ' on' : '') },
          h('input', { type: 'checkbox', checked: v.erase_ticked, 'data-testid': 'tick-erase', onchange: (e) => act({ type: 'tick_erase', on: e.target.checked }) }),
          h('span', { class: 'bx' }, v.erase_ticked ? '✓' : ''),
          h('div', {}, 'I have copied the pictures I want to keep off the box, or I do not need them.', h('small', { class: 'why', style: { display: 'block' } }, 'Copy them with the ASIAIR app first if you have not.'))),
        h('div', { class: 'kv mt' },
          h('span', {}, 'System'), h('b', {}, `${sysName} for ${v.box_name}, checksums checked`),
          h('span', {}, 'Written'), h('b', {}, 'Kernel (boot) · System (rootfs) · your settings · data storage (ext4)'),
          h('span', {}, 'Never touched'), h('b', {}, 'The start-up area, boot loader and boot flags: the reset button keeps working'),
          h('span', {}, 'Backup'), h('b', {}, lb ? `Checked ${day(lb.created_utc)}, ${size(lb.bytes)} ` : '', h('span', { class: 'badge ok' }, 'Checked'))),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), !v.can_next && v.next_reason ? h('span', { class: 'why' }, v.next_reason) : null,
        btn('Erase pictures and install', { danger: true, disabled: !v.can_next, onclick: () => act({ type: 'start_install' }), testid: 'erase-install' })],
    };
  },

  erase_connect(v) {
    return connectScreen(v, 'Put the box in download mode again', 'As in the test: hold RESET while you plug the 12 V back in. Writing starts by itself when the box is seen; nothing is written before.', 'Writing starts now.');
  },
  restore_connect(v) {
    return connectScreen(v, 'Put the box in download mode', 'Hold RESET while you plug the 12 V back in. Writing your backup starts by itself when the box is seen.', 'Writing starts now.');
  },

  writing(v) {
    const sy = v.system || {};
    return writingScreen(v, sy.kind === 'base' ? 'Installing Base Linux' : sy.kind === 'file' ? `Installing ${sy.title}` : 'Installing SkyCtl',
      'The box is in download mode (you held RESET as in the test). Do not unplug the box or the USB cable.');
  },
  restoring(v) {
    return writingScreen(v, 'Putting the box\'s own software back', 'The box is in download mode. Do not unplug the box or the USB cable.');
  },

  write_failed(v) { return failedScreen(v, false); },
  restore_failed(v) { return failedScreen(v, true); },

  first_start(v) {
    const base = v.settings.system === 'base';
    return {
      main: [
        h('h1', {}, 'First start'),
        h('p', { class: 'lead' }, 'Written. Now the box starts the new system for the first time; the app checks what it can from here.'),
        checksList(v),
        h('ol', { class: 'do mt' },
          h('li', { class: v.checks.find((c) => c.id === 'left_usb').state === 'ok' ? 'ok' : 'cur' }, h('div', {}, 'Unplug the 12 V supply, wait 3 seconds and plug it back in. Do not touch RESET.')),
          h('li', {}, h('div', {}, 'Join the Wi-Fi ', h('b', {}, v.settings.wifi_name), ' from this computer.', h('small', {}, 'The first start takes a few minutes: the box prepares its data storage.'))),
          h('li', {}, h('div', {}, 'Wait here until the box answers.'))),
        waitPanel(false, `Looking for ${v.settings.hostname}.local on this network…`, `Checks every 2 seconds for ${base ? 'SSH' : 'SkyCtl'}. Nothing to press: this step moves on by itself.`),
      ],
      foot: [btn('Save the log', { ghost: true, onclick: () => act({ type: 'save_log' }) }), h('span', { class: 'sp' }), btn('Next', { disabled: true })],
    };
  },

  done(v) {
    const base = v.settings.system === 'base';
    const host = v.settings.hostname + '.local';
    const lb = v.last_backup;
    const ssh = `ssh ${v.settings.user_name}@${host}`;
    return {
      main: base
        ? [
            h('h1', {}, 'Base Linux is installed'),
            h('p', { class: 'lead' }, 'The box started and its SSH answered. Unplug the USB cable; leave the 12 V in.'),
            checksList(v),
            h('h3', { class: 'mt' }, 'Log in'),
            h('ol', { class: 'do' },
              h('li', {}, h('div', {}, 'Join the Wi-Fi ', h('b', {}, v.settings.wifi_name), '.')),
              h('li', {}, h('div', {}, 'In a terminal: ', h('span', { class: 'cmd' }, ssh), ' ', btn('Copy', { onclick: () => navigator.clipboard && navigator.clipboard.writeText(ssh) }),
                h('small', {}, 'The box made its own SSH key at first start: check the fingerprint it shows before you accept it.'))),
              h('li', {}, h('div', {}, 'To add SkyCtl later: ', h('span', { class: 'cmd' }, 'sudo apt install skyctl')))),
            note('warn', h('span', { class: 'tri' }), 'Keep your backup: it is the only way back to the box\'s own software.'),
          ]
        : [
            h('h1', {}, 'SkyCtl is installed'),
            h('p', { class: 'lead' }, 'The box started SkyCtl and answered. Unplug the USB cable; leave the 12 V in.'),
            checksList(v),
            h('h3', { class: 'mt' }, 'Next'),
            h('ol', { class: 'do' },
              h('li', {}, h('div', {}, 'Join the Wi-Fi ', h('b', {}, v.settings.wifi_name), ' from your phone or computer.')),
              h('li', {}, h('div', {}, 'Open ', h('b', {}, `http://${host}:8080`), '. The Setup wizard starts.'))),
            note('warn', h('span', { class: 'tri' }), 'Keep your backup in ', h('code', {}, v.backups_dir), ': it is the only way back to the box\'s own software.'),
          ],
      foot: [btn('Show the backup folder', { onclick: () => bridge.openPath(lb ? lb.folder : v.backups_dir) }), h('span', { class: 'sp' }),
        base ? [btn('Base Linux guide', { ghost: true, onclick: () => bridge.openUrl('https://github.com/skyctl-space/nightbase') }), btn('Done', { pri: true, onclick: () => act({ type: 'to_start' }) })]
             : btn('Open SkyCtl', { pri: true, onclick: () => bridge.openUrl(`http://${host}:8080`) })],
    };
  },

  restore_confirm(v) {
    const lb = v.last_backup;
    return {
      main: [
        h('h1', {}, 'Restore the box\'s own software'),
        h('p', { class: 'lead' }, 'Read this before you go on.'),
        h('div', { class: 'redblock', role: 'alert' },
          h('b', { class: 't' }, h('span', { class: 'tri bad' }), 'What was installed on the box is erased'),
          h('p', {}, 'Your backup\'s kernel and system are written back, the picture storage becomes an empty store again and the swap area is reset. ', h('b', {}, 'Recordings kept on the box are lost'), ': copy them off first.')),
        h('label', { class: 'chk mt' + (v.restore_ticked ? ' on' : '') },
          h('input', { type: 'checkbox', checked: v.restore_ticked, 'data-testid': 'tick-restore', onchange: (e) => act({ type: 'tick_restore', on: e.target.checked }) }),
          h('span', { class: 'bx' }, v.restore_ticked ? '✓' : ''),
          h('div', {}, 'I have copied what I want to keep off the box, or I do not need it.')),
        h('div', { class: 'kv mt' },
          h('span', {}, 'Backup'), h('b', {}, lb ? `${lb.folder_name}, ${size(lb.bytes)} ` : '', h('span', { class: 'badge ok' }, 'Checked')),
          h('span', {}, 'Written'), h('b', {}, 'Kernel (boot) · System (rootfs) · picture storage (empty FAT32) · swap'),
          h('span', {}, 'Never touched'), h('b', {}, 'The start-up area, boot loader and boot flags: the reset button keeps working')),
        note('', 'The backup used is the one made of this very box; the app checks every part again before writing.'),
      ],
      foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), !v.can_next && v.next_reason ? h('span', { class: 'why' }, v.next_reason) : null,
        btn('Erase and restore', { danger: true, disabled: !v.can_next, onclick: () => act({ type: 'start_restore' }), testid: 'erase-restore' })],
    };
  },

  restore_done(v) {
    const lb = v.last_backup;
    return {
      main: [
        h('h1', {}, 'The box\'s own software is back'),
        h('p', { class: 'lead' }, 'Written, and read back where the box allows.'),
        h('ol', { class: 'do' },
          h('li', {}, h('div', {}, 'Unplug the USB cable.')),
          h('li', {}, h('div', {}, 'Unplug the 12 V supply, wait 3 seconds and plug it back in. Do not touch RESET.', h('small', {}, 'The box starts its own software; its app finds it as before.')))),
        note('warn', h('span', { class: 'tri' }), 'The picture storage is empty now. Whether the box\'s own software accepts a freshly made store has not been checked on a real box yet.'),
      ],
      foot: [btn('Show the backup folder', { onclick: () => bridge.openPath(lb ? lb.folder : v.backups_dir) }), h('span', { class: 'sp' }), btn('Done', { pri: true, onclick: () => act({ type: 'to_start' }), testid: 'to-start' })],
    };
  },

  no_backup_for_unit(v) {
    return {
      main: [
        h('h1', {}, 'This box has no backup on this computer'),
        h('p', { class: 'lead' }, 'The box in download mode is not one backed up here. Each box is known by its storage\'s own identity, which the app never shows or sends. ', h('b', {}, 'Nothing was written.')),
        note('', 'Back up this box first, or choose the folder where its backup is (What do you want to do? > Change).'),
      ],
      foot: [btn('Back to the start', { onclick: () => act({ type: 'to_start' }), testid: 'to-start' }), h('span', { class: 'sp' }),
        btn('Back up this box', { pri: true, onclick: async () => { await act({ type: 'to_start' }); await act({ type: 'choose_action', action: 'backup' }); await act({ type: 'next' }); } })],
    };
  },

  maskrom(v) {
    return {
      main: [
        h('h1', {}, 'The box is in a mode SkyCtl Imager cannot help with'),
        h('p', { class: 'lead' }, 'It answered over USB in a low-level mode that SkyCtl Imager does not use and its steps cannot cause. Bringing a box back from it needs the case opened, which this app never asks for.'),
        note('bad', h('b', {}, 'Stop here. '), 'Unplug the box. The help page says what is known and whom to ask.'),
        note('', 'If this happened during a SkyCtl Imager step, please send the log: it is a bug we need to know about.'),
      ],
      foot: [btn('Save the log', { ghost: true, onclick: () => act({ type: 'save_log' }) }), v.log_saved ? h('span', { class: 'why' }, 'Saved: ' + v.log_saved) : null, h('span', { class: 'sp' }),
        btn('Open the help page', { onclick: () => bridge.openUrl('https://github.com/skyctl-space/skyctl-imager#if-the-box-shows-up-in-maskrom') })],
    };
  },
};

function connectScreen(v, title, lead, foundSub) {
  return {
    main: [h('h1', {}, title), h('p', { class: 'lead' }, lead), h('div', { class: 'two' }, enterPic(), h('div', { class: 'ins' }, enterDownloadSteps(), waitLoader(v, foundSub)))],
    foot: [btn('Back', { onclick: () => act({ type: 'back' }) }), h('span', { class: 'sp' }), btn('Next', { disabled: true })],
  };
}

function writingScreen(v, title, lead) {
  const p = v.progress || { parts: [], phase: '', done_bytes: 0, total_bytes: 0 };
  const pct = p.total_bytes ? Math.floor((100 * p.done_bytes) / p.total_bytes) : 0;
  let headline, sub;
  if (p.phase === 'check_backup') { headline = 'Checking your backup…'; sub = `${size(p.done_bytes)} of ${size(p.total_bytes)}`; }
  else if (p.phase === 'check_image') { headline = 'Checking the image…'; sub = `${size(p.done_bytes)} of ${size(p.total_bytes)}`; }
  else if (p.phase === 'read_back' || p.phase === 'done') { headline = 'Reading back…'; sub = 'where the box allows'; }
  else {
    const cur = (p.parts.find((r) => r.state === 'writing') || {}).label || '';
    headline = `${pct} %`; sub = [cur, minutesLeft(p)].filter(Boolean).join(' · ');
  }
  return {
    main: [
      h('h1', {}, title), h('p', { class: 'lead' }, lead),
      h('div', { class: 'mb' }, h('span', { class: 'big', 'data-testid': 'headline' }, headline), ' ', h('span', { class: 'why' }, sub)),
      h('div', { class: 'prog mb' }, h('i', { style: { width: pct + '%' } })),
      p.phase === 'write' || p.phase === 'read_back' || p.phase === 'done' ? partRows(p.parts, WRITE_LABELS) : null,
      note('', 'If anything stops here, nothing is lost that the reset button cannot bring back: the start-up area is never written. The app will tell you what to do.'),
    ],
    foot: [h('span', { class: 'sp' }), btn('Next', { disabled: true })],
  };
}

function failedScreen(v, restore) {
  const e = v.error || {};
  const p = v.progress || { parts: [] };
  const parts = p.parts.map((r) => (r.state === 'writing' ? { ...r, state: 'stopped' } : r));
  const verb = restore ? 'Restoring' : 'Writing';
  const main = e.written_any
    ? [
        h('h1', {}, `${verb} stopped at ${e.percent} %`),
        h('p', { class: 'lead' },
          e.code === 'disconnected' ? `The box disconnected from USB while the ${e.part_label} part was written. ` : `It stopped while the ${e.part_label || 'last'} part was written: ${e.message}. `,
          'It will not start as it is, ', h('b', {}, 'and it is not broken'), ': the start-up area was never written, so the reset button still brings it to download mode.'),
        partRows(parts, WRITE_LABELS),
      ]
    : [
        h('h1', {}, 'Nothing was written'),
        h('p', { class: 'lead' }, `SkyCtl Imager stopped before writing: ${e.message}. `, h('b', {}, 'The box is as it was.')),
      ];
  main.push(
    h('h3', { class: 'mt' }, 'Bring it back'),
    h('ol', { class: 'do' },
      h('li', {}, h('div', {}, 'Check the USB-C cable at both ends; try another port on this computer.')),
      h('li', {}, h('div', {}, 'Unplug 12 V. Hold RESET, plug 12 V back, let go after 5 seconds (as in the test).')),
      h('li', {}, h('div', {}, restore ? 'Press Try again.' : ['Press ', h('b', {}, 'Write again'), ', or put the box\'s own software back from your backup.']))),
    restore ? null : waitLoader(v, 'Write again is open.'));
  return {
    main,
    foot: [btn('Save the log', { ghost: true, onclick: () => act({ type: 'save_log' }) }), v.log_saved ? h('span', { class: 'why' }, 'Saved') : null, h('span', { class: 'sp' }),
      restore
        ? [btn('Back to the start', { onclick: () => act({ type: 'to_start' }) }), btn('Try again', { pri: true, onclick: () => act({ type: 'go_restore' }) })]
        : [btn('Restore from backup', { onclick: () => act({ type: 'go_restore' }), testid: 'go-restore' }), btn('Write again', { pri: true, disabled: !v.can_next, onclick: () => act({ type: 'write_again' }), testid: 'write-again' })]],
  };
}

const CHECK_TEXT = {
  written: () => 'Written and read back where the box allows',
  left_usb: () => 'The box left download mode',
  network: () => 'Box started, its Wi-Fi is on',
  app: (v) => (v.settings.system === 'base' ? 'SSH answered' : 'SkyCtl answered'),
  bluetooth: () => 'Bluetooth found (for a ZWO AM mount)',
  data: (v) => `Data storage${v.data_bytes ? ': ' + size(v.data_bytes) : ''}, empty${v.settings.system === 'base' ? ', at /srv/data' : ''}`,
};
function checksList(v) {
  return h('div', { class: 'parts', 'data-testid': 'checks' }, v.checks.map((c) =>
    h('div', { class: 'part' }, h('span', { class: 'n' }, CHECK_TEXT[c.id](v)),
      h('span', { class: 'badge ' + (c.state === 'ok' ? 'ok' : c.state === 'not_here' ? 'info' : '') }, c.state === 'ok' ? 'OK' : c.state === 'not_here' ? 'Check on the box' : 'Waiting'))),
    v.firmware_missing && v.firmware_missing.length
      ? h('div', { class: 'part' }, h('span', { class: 'n' }, `Not found in your backup: ${v.firmware_missing.join(', ')}. Wi-Fi or Bluetooth may not work.`), h('span', { class: 'badge warn' }, 'Note'))
      : null);
}

function modalBox() {
  if (!modal) return null;
  const close = () => { modal = null; render(true); };
  const body = modal === 'label'
    ? [h('h2', {}, 'Where the label is'), h('p', {}, 'Turn the box over: the label on its underside has an IC number. If it ends in ASIAIRPLUS, the box is built on the RK3568 and SkyCtl Imager supports it. If it ends in RPICM4, it is the CM4 box, which is not supported yet.'), h('p', { class: 'why' }, 'The storage size does not tell them apart: both come in 32 GB.')]
    : [h('h2', {}, 'Help'), h('p', {}, 'SkyCtl Imager backs up, installs and restores a box over a USB-C cable, using the box\'s own download mode (the reset button). It never asks you to open the case.'), h('p', {}, 'Every step waits for the box itself: you never have to press "done". A backup of the box is required, and checked, before anything is written.'), h('p', { class: 'why' }, 'Source and issues: github.com/skyctl-space/skyctl-imager')];
  return h('div', { class: 'modal', onclick: (e) => { if (e.target === e.currentTarget) close(); } }, h('div', { class: 'box', role: 'dialog', 'aria-modal': 'true' }, body, h('div', { class: 'mt' }, btn('Close', { onclick: close }))));
}

function render(force) {
  if (!V) return;
  // While the person types their settings, the polls must not rebuild the form.
  const key = JSON.stringify(V) + '|' + modal + '|' + flash;
  if (!force && key === lastKey) return;
  if (!force && V.screen === 'settings' && lastScreen === 'settings' && document.activeElement && document.activeElement.closest && document.activeElement.closest('form')) return;
  if (V.screen !== 'settings') form = null;
  lastKey = key;
  lastScreen = V.screen;
  const scr = (screens[V.screen] || (() => ({ main: [h('h1', {}, V.screen)], foot: [] })))(V);
  const root = document.getElementById('app');
  root.replaceChildren(
    h('div', { class: 'ib' }, sidebar(V), h('main', { 'data-screen': V.screen }, scr.main, flash ? h('div', { class: 'err-line', role: 'alert' }, flash) : null)),
    h('div', { class: 'ft' }, scr.foot),
    modalBox() || '');
}
let lastScreen = '';

poll();
