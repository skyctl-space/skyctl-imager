// Builds the static mockups of SkyCtl Imager's window (2026-12-28): one HTML file per screen,
// and index.html with every screen and its caption. Rendering to PNG is render.mjs.
//   node build.mjs
// Everything here is a picture: no behaviour, no real names, serials, places or tokens.
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));

// ---------------------------------------------------------------- pieces

const FLOWS = {
  cm4: ['Box', 'What to do', 'System', 'Your settings', 'Confirm', 'Prepare the box', 'Back up', 'Check the backup', 'Write', 'First start'],
  rk: ['Box', 'What to do', 'System', 'Your settings', 'Download mode', 'No way back', 'Write', 'First start'],
  pi: ['Box', 'What to do', 'System', 'Your settings', 'Choose the disk', 'Erase and write', 'First start'],
  rescue: ['Box', 'What to do', 'Fingerprint', 'Maskrom', 'Write back', 'Then: install'],
  restore: ['Box', 'What to do', 'Choose the backup', 'Prepare the box', 'Erase and restore', 'Done'],
  none: ['Box', 'What to do', '...'],
};

function steps(flow, cur, fail) {
  return FLOWS[flow]
    .map((n, i) => {
      const k = i + 1;
      const cls = fail === k ? 'fail' : k < cur ? 'done' : k === cur ? 'now' : '';
      const m = fail === k ? '!' : k < cur ? '&#10003;' : k;
      return `<div class="st ${cls}"><span class="m">${m}</span>${n}</div>`;
    })
    .join('');
}

function sel(label, value) {
  return `<div class="sel ${value ? '' : 'empty'}"><small>${label}</small><b>${value || 'Not chosen'}</b></div>`;
}

function shell(o) {
  const sels = [sel('Box', o.box), sel('Action', o.action), o.system !== undefined ? sel('System', o.system) : ''].join('');
  // The RUNS bar is off by default (owner, 2026-12-28): "Show the commands" in the left column turns it on.
  const cmd = !o.showCmd ? '' : o.cmd
    ? `<div class="cmdbar"><b>Runs</b><code>${o.cmd}</code>${o.ev ? `<span class="ev">${o.ev}</span>` : ''}</div>`
    : `<div class="cmdbar"><b>Runs</b><code style="color:var(--faint)">${o.nocmd || 'nothing yet: this screen only collects your choice'}</code></div>`;
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${o.title}</title><link rel="stylesheet" href="mockup.css"></head>
<body class="${o.theme || ''}"><div class="win">
<div class="tb"><div class="l"><i></i><i></i><i></i></div><div class="t">SkyCtl Imager</div></div>
<div class="ib">
<aside class="side">
<div class="brand"><img src="logo-mark.svg" alt=""><b>Sky<i>Ctl</i></b><span>Imager</span></div>
${sels}
<div class="stephd">Steps</div>
${steps(o.flow || 'none', o.cur || 1, o.fail)}
<div class="foot"><div class="cmdtoggle"><span class="sw ${o.showCmd ? 'on' : ''}"><i></i></span>Show the commands</div>${o.sidefoot || 'SkyCtl is independent. All trademarks belong to their owners.'}</div>
</aside>
<main>${o.body}</main>
</div>
${cmd}
<div class="ft">${o.foot}</div>
${o.overlay || ''}
</div></body></html>`;
}

const back = '<span class="btn">Back</span>';
const help = '<span class="btn ghost">Help</span>';
const foot = (right, left = back, why = '') => `${left}<span class="sp"></span>${why ? `<p class="why">${why}</p>` : ''}${right}`;

// drawings (thin technical lines, currentColor)
const smallBox = `<svg viewBox="0 0 92 64" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="6" y="18" width="80" height="38" rx="6"/><path d="M12 18 L18 9 H74 L80 18"/><circle cx="18" cy="37" r="2"/><rect x="26" y="34" width="10" height="5" rx="2.5"/><circle cx="46" cy="37" r="4"/><circle cx="58" cy="37" r="2.5"/><circle cx="66" cy="37" r="2.5"/><circle cx="74" cy="37" r="2.5"/></svg>`;
const cardBox = `<svg viewBox="0 0 92 64" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="6" y="14" width="80" height="42" rx="6"/><path d="M58 14 v-8 h16 l4 4 v4"/><path d="M62 9h2M67 9h2"/><circle cx="20" cy="35" r="3"/><circle cx="32" cy="35" r="3"/></svg>`;
const icons = {
  install: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="12" rx="2"/><path d="M6.5 10.5 9 13l4.5-5"/></svg>',
  backup: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3v9M6.5 8.5 10 12l3.5-3.5"/><path d="M3.5 13v2.5h13V13"/></svg>',
  restore: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10a6 6 0 1 0 2-4.5"/><path d="M4 3.5V7h3.5"/></svg>',
  finger: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 2.5h6.5L15 6v11.5H5z"/><path d="M11.5 2.5V6H15"/><path d="M7.5 10h5M7.5 13h3.5"/></svg>',
  rescue: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="7"/><circle cx="10" cy="10" r="3"/><path d="M5 5l2.8 2.8M15 5l-2.8 2.8M5 15l2.8-2.8M15 15l-2.8-2.8"/></svg>',
  file: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 2.5h6.5L15 6v11.5H5z"/><path d="M11.5 2.5V6H15"/></svg>',
  skyctl: '<img src="logo-mark.svg" alt="" style="width:26px;height:26px">',
  linux: '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="12" rx="2"/><path d="M6 8.5l2.2 1.8L6 12M10 12.5h4"/></svg>',
};

// The CM4 board with the case open: the module, the two nRPIBOOT pads, the USB-C data port, 12 V.
function cm4Drawing(state) {
  const pads = state === 'short' || state === 'wait' || state === 'found';
  return `<svg viewBox="0 0 360 300" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
  <rect x="20" y="30" width="320" height="170" rx="8" stroke="#a39a95"/>
  <text x="28" y="24" fill="#a39a95" stroke="none">Carrier board, case open (top view)</text>
  <rect x="70" y="60" width="170" height="100" rx="4"/>
  <text x="155" y="105" fill="#cdc5c0" stroke="none" text-anchor="middle" font-weight="700">CM4 module</text>
  <text x="155" y="121" fill="#a39a95" stroke="none" text-anchor="middle">32 GB eMMC</text>
  <rect x="262" y="78" width="14" height="10" rx="1.5" stroke="#F2652A" stroke-width="2"/>
  <rect x="282" y="78" width="14" height="10" rx="1.5" stroke="#F2652A" stroke-width="2"/>
  ${pads ? '<path d="M266 70 C272 52 288 52 292 70" stroke="#F2652A" stroke-width="3" stroke-linecap="round"/>' : ''}
  <text x="279" y="104" fill="#F2652A" stroke="none" text-anchor="middle" font-weight="700">nRPIBOOT</text>
  <text x="279" y="117" fill="#a39a95" stroke="none" text-anchor="middle">${pads ? 'shorted' : 'two pads'}</text>
  <rect x="34" y="186" width="26" height="12" rx="4"/><text x="66" y="196" fill="#cdc5c0" stroke="none">USB-C</text>
  <rect x="300" y="182" width="24" height="18" rx="3"/><text x="294" y="195" fill="#cdc5c0" stroke="none" text-anchor="end">12 V</text>
  <path d="M47 198 V236 C47 252 70 256 86 256" stroke-width="3"/>
  <rect x="86" y="240" width="150" height="34" rx="4"/><text x="161" y="261" fill="#cdc5c0" stroke="none" text-anchor="middle">this computer (USB-A)</text>
  <text x="70" y="290" fill="#a39a95" stroke="none">a DATA cable, USB-C to USB-A</text>
  <path d="M312 200 V240" stroke-width="3"/><rect x="286" y="240" width="52" height="28" rx="4"/><text x="312" y="258" fill="#cdc5c0" stroke="none" text-anchor="middle">supply</text>
  ${state === 'found' ? '<circle cx="161" cy="226" r="9" fill="#62e38f" stroke="none"/><path d="M156.5 226l3 3 5.5-6" stroke="#0E0C0B" stroke-width="2"/>' : ''}
</svg>`;
}

function rkDrawing() {
  return `<svg viewBox="0 0 360 290" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
  <text x="20" y="22" fill="#a39a95" stroke="none">ASIAIR Plus, the side with the ports</text>
  <rect x="20" y="40" width="320" height="80" rx="10"/>
  <circle cx="58" cy="80" r="6" stroke="#F2652A" stroke-width="2"/><text x="58" y="108" fill="#F2652A" stroke="none" text-anchor="middle" font-weight="700">reset</text>
  <rect x="100" y="74" width="24" height="11" rx="4"/><text x="112" y="108" fill="#cdc5c0" stroke="none" text-anchor="middle">USB-C</text>
  <circle cx="160" cy="80" r="7"/><text x="160" y="108" fill="#cdc5c0" stroke="none" text-anchor="middle">12 V in</text>
  <rect x="200" y="72" width="22" height="16" rx="2"/><rect x="232" y="72" width="22" height="16" rx="2"/><rect x="264" y="72" width="22" height="16" rx="2"/><rect x="296" y="72" width="22" height="16" rx="2"/>
  <path d="M58 66 L44 30" stroke="#F2652A" stroke-width="3" stroke-linecap="round"/><text x="26" y="34" fill="#F2652A" stroke="none" font-weight="700">hold</text>
  <path d="M112 85 V170 C112 196 96 204 96 220" stroke-width="3"/><rect x="40" y="220" width="112" height="34" rx="4"/><text x="96" y="241" fill="#cdc5c0" stroke="none" text-anchor="middle">this computer</text>
  <path d="M160 87 V180 C160 200 220 204 220 220" stroke-width="3"/><rect x="190" y="220" width="60" height="30" rx="4"/><text x="220" y="239" fill="#cdc5c0" stroke="none" text-anchor="middle">12 V</text>
</svg>`;
}

function maskromDrawing() {
  return `<svg viewBox="0 0 360 290" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
  <text x="20" y="22" fill="#a39a95" stroke="none">Case open: the eMMC (placeholder, photos come later)</text>
  <rect x="20" y="36" width="320" height="180" rx="8" stroke="#a39a95"/>
  <rect x="70" y="70" width="90" height="70" rx="3"/><text x="115" y="110" fill="#cdc5c0" stroke="none" text-anchor="middle">RK3568</text>
  <rect x="200" y="80" width="80" height="54" rx="3"/><text x="240" y="111" fill="#cdc5c0" stroke="none" text-anchor="middle">eMMC</text>
  <circle cx="214" cy="150" r="4" stroke="#F2652A" stroke-width="2"/><circle cx="244" cy="150" r="4" stroke="#F2652A" stroke-width="2"/>
  <path d="M214 158 C220 176 238 176 244 158" stroke="#F2652A" stroke-width="3" stroke-linecap="round"/>
  <text x="229" y="196" fill="#F2652A" stroke="none" text-anchor="middle" font-weight="700">clock to ground</text>
  <text x="20" y="246" fill="#a39a95" stroke="none">Where exactly: in the guide, with photos (not written yet).</text>
  <text x="20" y="264" fill="#a39a95" stroke="none">Take the short off once this tool sees the box.</text>
</svg>`;
}

function piDrawing() {
  return `<svg viewBox="0 0 360 260" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
  <rect x="40" y="40" width="70" height="96" rx="6"/><path d="M40 60 h-6 v12 h6"/><text x="75" y="156" fill="#cdc5c0" stroke="none" text-anchor="middle">SD card</text>
  <rect x="180" y="50" width="140" height="70" rx="8"/><text x="250" y="90" fill="#cdc5c0" stroke="none" text-anchor="middle">USB card reader or SSD</text>
  <path d="M250 120 V190" stroke-width="3"/><rect x="190" y="190" width="120" height="34" rx="4"/><text x="250" y="211" fill="#cdc5c0" stroke="none" text-anchor="middle">this computer</text>
  <text x="20" y="250" fill="#a39a95" stroke="none">The built-in SD slot of a laptop is refused: use a USB reader.</text>
</svg>`;
}

// ---------------------------------------------------------------- screens

const S = [];
// a list item's text is one flex child, so bold words and small lines do not split into columns
const wrapLi = (h) => h.replace(/<li([^>]*)>([\s\S]*?)<\/li>/g, '<li$1><span>$2</span></li>');
const add = (id, caption, o) => S.push({ id, caption, run: o.cmd || o.nocmd || '', html: wrapLi(shell({ title: id, ...o })) });

const CM4 = 'ASIAIR Plus (CM4)';
const RK = 'ASIAIR Plus (RK3568)';
const SYS = 'SkyCtl 1.0 on Nightbase 2027.01';
const NAME = 'asiair-cm4-7f3a';
const B = '--box asiair-plus-cm4';
// The CM4 install is ONE run (owner, 2026-12-28): back up, check the backup, only then erase and write.
const FLASH = `skyctl-imager --json ${B} --real-usb --real-disks --elevate flash &lt;release&gt; --backup-to "~/Documents/SkyCtl Imager/Backups" --settings &lt;tmp&gt;/settings.json --i-understand-disk-erased`;
const remember = '<label class="chk plain on" style="padding:6px 10px;font-size:13px;margin-left:6px"><span class="bx">&#10003;</span><span>Remember these settings <small>name, time zone, country, hotspot name, SSH keys; never a password</small></span></label>';

// 01 choose box
const chooseBox = (theme) => ({
  cur: 1, flow: 'none', theme,
  cmd: 'skyctl-imager --json boxes', ev: 'result: boxes (5)',
  body: `<h1>Which box are you writing?</h1><p class="lead">SkyCtl Imager puts SkyCtl, or the plain Nightbase system, on an astronomy box. Pick the one in front of you.</p>
<div class="grid">
<div class="boxc"><div>${smallBox}</div><div><div class="nm">ASIAIR Plus, RK3568 <span class="badge warn">Flash only</span></div><div class="d">256 GB or 32 GB. The label's IC number ends in <b>ASIAIRPLUS</b>.</div><div class="r">Reset button and a USB-C cable; the case stays closed. No backup: without one there is no way back.</div></div></div>
<div class="boxc on"><div>${smallBox}</div><div><div class="nm">ASIAIR Plus, CM4 <span class="badge info">Backup first</span></div><div class="d">The label's IC number ends in <b>RPICM4</b>.</div><div class="r">The case is opened once. A full backup of the box is made and checked before anything is written; it is your way back.</div></div></div>
<div class="boxc"><div style="color:var(--muted)">${cardBox}</div><div><div class="nm">Raspberry Pi 4 / 5</div><div class="d">An SD card or USB SSD you plug into this computer.</div><div class="r">Written as a whole disk and read back. Nothing to back up.</div></div></div>
<div class="boxc off"><div>${smallBox}</div><div><div class="nm">ToupTek StellaVita <span class="badge">Not yet</span></div><div class="d">Built on the same module as the CM4 box.</div><div class="r">Waits for the CM4 path to be proven on a real unit.</div></div></div>
</div>
<div class="note mt"><b>Which ASIAIR Plus do I have?</b> Turn it over and read the IC number on the label. The storage size does not tell them apart. <span style="color:var(--link);text-decoration:underline">Show me where the label is</span></div>`,
  foot: foot('<span class="btn pri">Next</span>', help),
});
add('01-choose-box', 'Choose the box. Three can be written; the others are listed, dashed, with the reason. The list is the CLI\'s `boxes` result; the card text comes from boxes.json.', chooseBox());
add('01-choose-box-day', 'The same screen in the day theme: the window follows the computer\'s light or dark setting, with SkyCtl\'s palette in both (owner, 2026-12-28).', chooseBox('day'));

// 02 actions
add('02a-action-cm4', 'What to do, CM4. Install is one run: back up, check the backup, and only then erase and write. "Back up only" and "Put a backup back" are there on their own. The CM4 has no Maskrom rescue: the restore is its way back.', {
  box: CM4, cur: 2, flow: 'cm4',
  body: `<h1>What do you want to do?</h1><p class="lead">Each choice is one command of SkyCtl Imager ("Show the commands" shows which).</p>
<div class="acts">
<div class="act on"><div class="ic">${icons.install}</div><div class="tx"><b>Install a system</b><span>In one go: back up the whole box, check the backup, and only if it passes, erase the box and write SkyCtl or Nightbase.</span><small>flash --backup-to</small></div><span class="radio on"></span></div>
<div class="act"><div class="ic">${icons.backup}</div><div class="tx"><b>Back up only</b><span>A full, checked copy of the box's 32 GB, kept on this computer. Nothing is written to the box.</span><small>backup</small></div><span class="radio"></span></div>
<div class="act"><div class="ic">${icons.restore}</div><div class="tx"><b>Put a backup back</b><span>Erase the box and write a backup made by SkyCtl Imager: the way back to the system it came with.</span><small>restore &lt;folder&gt;</small></div><span class="radio"></span></div>
<div class="act off"><div class="ic">${icons.rescue}</div><div class="tx"><b>Rescue a box that does not start</b><span>For the RK3568 only. This box is a Raspberry Pi module: it can always be reached with the nRPIBOOT short, so "Put a backup back" is its rescue.</span></div></div>
</div>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

add('02b-action-rk3568', 'What to do, RK3568. No backup and no restore exist; the fingerprint is offered on its own, and Rescue is a separate, clearly marked path.', {
  box: RK, cur: 2, flow: 'rk',
  body: `<h1>What do you want to do?</h1><p class="lead">This box is <b>flash only</b>: SkyCtl Imager cannot back it up or put ZWO's system back.</p>
<div class="acts">
<div class="act on"><div class="ic">${icons.install}</div><div class="tx"><b>Install a system</b><span>Keep the unit's fingerprint, write SkyCtl or Nightbase, read it back, restart the box.</span><small>plan, then flash --i-understand-no-way-back</small></div><span class="radio on"></span></div>
<div class="act"><div class="ic">${icons.finger}</div><div class="tx"><b>Keep the fingerprint only</b><span>The first 32 MiB of the box (partition table and boot chain) on this computer. Not a backup: it can only rebuild the start of THIS unit.</span><small>fingerprint</small></div><span class="radio"></span></div>
<div class="act off"><div class="ic">${icons.restore}</div><div class="tx"><b>Back up or put ZWO's system back</b><span>Not possible on this box with this tool: without a backup there is no way back to the factory system.</span></div></div>
<div class="act"><div class="ic">${icons.rescue}</div><div class="tx"><b>Rescue a box that no longer starts</b><span>Only when the reset button no longer brings up download mode. Needs the case opened and <b>this unit's own fingerprint</b>.</span><small>rescue --fingerprint &lt;folder&gt;</small></div><span class="radio"></span></div>
</div>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

// 03 system: release list + file (owner, 2026-12-28)
add('03-choose-system', 'Choose the system: the published releases for the chosen box (downloaded, then checked against the release\'s SHA-256 and with `plan --offline`), or "Use a file..." for a bundle already on this computer (owner, 2026-12-28). Listing and downloading releases is a CLI addition (gap 13).', {
  box: CM4, action: 'Install a system', cur: 3, flow: 'cm4',
  cmd: `skyctl-imager --json ${B} releases &nbsp;&middot;&nbsp; skyctl-imager --json ${B} download skyctl-1.0 &nbsp;&middot;&nbsp; skyctl-imager --json ${B} plan --offline &lt;release&gt;`, ev: 'PROPOSED &middot; progress download 64%',
  body: `<h1>Which system?</h1><p class="lead">Published for the ASIAIR Plus (CM4). Both run on Nightbase, the plain Debian base for the box; SkyCtl adds the imaging server on top.</p>
<div class="acts">
<div class="act on"><div class="ic">${icons.skyctl}</div><div class="tx"><b>SkyCtl 1.0 <span class="badge run">Downloading 64%</span></b><span>The imaging server: open it from a phone or laptop at http://&lt;name&gt;.local:8080.</span><small>on Nightbase 2027.01 &middot; 1.4 GB to download, 6.5 GB written &middot; checked against the release's SHA-256 when it arrives</small><span class="prog mt6" style="display:block;max-width:420px"><i style="width:64%"></i></span></div><span class="radio on"></span></div>
<div class="act"><div class="ic">${icons.linux}</div><div class="tx"><b>Nightbase 2027.01 <span class="badge ok">Downloaded, checked</span></b><span>The plain base: Debian, the box's drivers, SSH, the hotspot. Log in over SSH as <b>astro</b>.</span><small>5.9 GB written &middot; kept in Documents/SkyCtl Imager/Releases</small></div><span class="radio"></span></div>
<div class="act"><div class="ic">${icons.file}</div><div class="tx"><b>Use a file&hellip;</b><span>A bundle folder or .tar with a manifest.json already on this computer. A bare .img is refused.</span></div><span class="radio"></span></div>
</div>
<p class="small mt">Older releases: <span style="color:var(--link);text-decoration:underline">show all</span> &middot; Releases are not signature-checked yet (no signing key); the SHA-256 comes from the release page over HTTPS.</p>`,
  foot: foot('<span class="btn dis">Next</span>', back, 'Waits for the download and its check.'),
});

// 04 settings
const tabs = (on, done = []) =>
  `<div class="tabs">${['General', 'Login', 'Wi-Fi hotspot', 'Advanced']
    .map((t) => `<div class="tab ${t === on ? 'on' : ''}">${t}${done.includes(t) ? '<span class="tick">&#10003;</span>' : ''}</div>`)
    .join('')}</div>`;
const setFoot = foot('<span class="btn pri">Next</span>', back + remember);
const setCmd = { nocmd: 'nothing yet: settings.json is written to a private temporary folder (0600) when the write starts, and deleted after it' };

const general = (theme) => ({
  box: CM4, action: 'Install a system', system: SYS, cur: 4, flow: 'cm4', theme, ...setCmd,
  body: `<h1>Your settings</h1><p class="lead">Written into the box's first-boot seed and applied once when it first starts. Like Raspberry Pi Imager's "OS customisation".</p>
${tabs('General')}
<div class="form">
<div><span class="lbl">Name on the network</span><div class="in">${NAME}<span class="pre" style="color:var(--info);border-color:var(--info)">Suggested</span></div><p class="why">The box answers at <b style="color:var(--fg)">${NAME}.local</b>. The box type and four letters, so two boxes never share a name. Lower-case letters, digits and "-".</p></div>
<div><span class="lbl">Time zone</span><div class="in">America/Denver<span class="pre">From this computer</span><span class="caret">&#9662;</span></div><p class="why">File names on the box use local time; what is inside the files stays UTC.</p></div>
<div class="full"><span class="lbl">System</span><div class="seg"><span class="on">SkyCtl 1.0</span><span>Nightbase only</span></div><p class="why">Chosen on the previous screen; shown here so the settings below make sense.</p></div>
</div>
<div class="note mt">Everything here can be changed later on the box. Nothing on this screen leaves this computer except inside the seed written to the box.</div>`,
  foot: setFoot,
});
add('04a-settings-general', 'Your settings, General. The name is suggested unique (box type plus four letters, owner 2026-12-28); "Write another box" suggests a new one and never reuses the last name silently. The time zone comes from this computer.', general());
add('04a-settings-general-day', 'The settings screen in the day theme.', general('day'));

add('04b-settings-login', 'Your settings, Login. One user, "astro" (Nightbase\'s fixed user). The password is hashed on this computer by the CLI (yescrypt) before it goes in the seed; Nightbase refuses a plain one. An SSH key found in ~/.ssh is offered, not chosen silently.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 4, flow: 'cm4', ...setCmd,
  body: `<h1>Your settings</h1><p class="lead">How you log in to the box over SSH or its console. Without a password or a key the user stays locked: there is no default password.</p>
${tabs('Login', ['General'])}
<div class="form">
<div><span class="lbl">User</span><div class="in dis">astro</div><p class="why">Fixed by Nightbase: one user, with sudo. root cannot log in.</p></div>
<div><span class="lbl">Password</span><div class="in">&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;</div><p class="why">Turned into a hash on this computer; only the hash goes to the box, and neither is ever saved here.</p></div>
<div class="full"><span class="lbl">SSH public keys</span>
<div class="chk plain on"><span class="bx">&#10003;</span><span><span class="mono" style="color:var(--fg)">ssh-ed25519 AAAAC3NzaC1lZDI1&hellip;Qk2f astro@laptop</span><small>Found in ~/.ssh/id_ed25519.pub on this computer</small></span></div>
<div class="row mt6"><span class="btn sm">Add a key file&hellip;</span><span class="btn sm">Paste a key</span><span class="small">Only public keys (.pub). With a key you can log in without the password.</span></div></div>
</div>
<div class="note warn mt"><span class="tri"></span>Leave both empty and the box can only be reached by SkyCtl's web page (if you chose SkyCtl), not over SSH.</div>`,
  foot: setFoot,
});

add('04c-settings-wifi', 'Your settings, Wi-Fi hotspot. A switch turns the hotspot on or off (off: no `hotspot` in the seed). Band choices are the box\'s `hotspot_bands`; the channel is left out of the seed unless chosen, and Nightbase then uses 36 on 5 GHz or 6 on 2.4 GHz (seed.py on main: `channel` optional).', {
  box: CM4, action: 'Install a system', system: SYS, cur: 4, flow: 'cm4', ...setCmd,
  body: `<h1>Your settings</h1><p class="lead">The box makes its own Wi-Fi network in the field. Join it from a phone, a tablet or a laptop and open the box at 10.42.0.1 or ${NAME}.local.</p>
${tabs('Wi-Fi hotspot', ['General', 'Login'])}
<div class="row mb"><span class="sw big on"><i></i></span><b style="font-size:14px">Hotspot on</b><span class="small">Off: the box uses Ethernet only until you set Wi-Fi on it.</span></div>
<div class="form">
<div><span class="lbl">Hotspot name</span><div class="in">Nightbase-Field<span class="pre">Saved</span></div><p class="why">1 to 32 characters. Use one per box if you have several.</p></div>
<div><span class="lbl">Hotspot password</span><div class="in">&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;</div><p class="why">8 to 63 letters, digits and signs, no backslash. Never saved on this computer.</p></div>
<div><span class="lbl">Country</span><div class="in">United States (US)<span class="pre">From this computer</span><span class="caret">&#9662;</span></div><p class="why">Sets the channels the radio may use there.</p></div>
<div><span class="lbl">Band</span><div class="seg"><span class="on">5 GHz</span><span>2.4 GHz</span></div><p class="why">5 GHz is faster for live pictures; 2.4 GHz reaches further through walls.</p></div>
<div><span class="lbl">Channel</span><div class="in">Nightbase's default (36)<span class="caret">&#9662;</span></div><p class="why">36 on 5 GHz, 6 on 2.4 GHz. Choose another only if that one is crowded.</p></div>
</div>
<div class="note mt">The hotspot gives the box an address only: no internet goes through it, so your phone keeps its mobile data.</div>`,
  foot: setFoot,
});

add('04d-settings-advanced-cm4', 'Your settings, Advanced (CM4). Antenna External, confirmed from the stock config.txt (dtparam=ant2). The data partition needs no confirmation: the whole disk is erased and the image brings an empty one. The USB 3 firmware is taken from the backup made in this run.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 4, flow: 'cm4', ...setCmd,
  body: `<h1>Your settings</h1><p class="lead">Things that depend on this box. The defaults are right for an ASIAIR Plus (CM4).</p>
${tabs('Advanced', ['General', 'Login', 'Wi-Fi hotspot'])}
<div class="form">
<div><span class="lbl">Wi-Fi antenna</span><div class="seg"><span>Internal</span><span class="on">External</span></div><p class="why">This board has an external antenna; ZWO's own system uses it too. Applied from the box's <b>second</b> start (a boot setting), so the first start may have weak Wi-Fi: Ethernet is the sure way in.</p></div>
<div><span class="lbl">Data partition</span><div class="chk dis" style="padding:7px 10px"><span class="bx"></span><span>Format it at first start<small>Not needed: the whole disk is erased and the new system brings an empty data partition (about 24 GB after it grows).</small></span></div></div>
<div class="full"><span class="lbl">Firmware taken from your backup</span>
<div class="checks">
<div class="ck todo"><span class="mk">?</span><div class="tx">USB 3 controller: <span class="mono">renesas_usb_fw.mem</span><small>Taken from the backup made in this run. Without it the blue USB 3 ports stay dead (cameras, mounts, drives); Ethernet, Wi-Fi and SSH still work.</small></div><span class="val">not required</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Wi-Fi and Bluetooth<small>Come with the system; Bluetooth works (ZWO's system only switches it off).</small></div><span class="val">in the image</span></div>
</div><p class="why">These files are the maker's: SkyCtl Imager never downloads them; it copies them from your own box into the seed.</p></div>
</div>`,
  foot: setFoot,
});

add('04e-settings-advanced-rk3568', 'Your settings, Advanced (RK3568). The data partition holds ZWO\'s pictures: the format request (data.format) is set only after this explicit tick. Wi-Fi and Bluetooth need no backup: Nightbase ships Rockchip\'s public rkwifibt firmware for the AP6256.', {
  box: RK, action: 'Install a system', system: SYS, cur: 4, flow: 'rk', ...setCmd,
  body: `<h1>Your settings</h1><p class="lead">Things that depend on this box.</p>
${tabs('Advanced', ['General', 'Login', 'Wi-Fi hotspot'])}
<div class="form">
<div class="full"><span class="lbl">Data storage (222 GB on a 256 GB box)</span>
<div class="redblock"><b class="t"><span class="tri bad"></span>The pictures on the box will be erased</b><p>The box's picture storage becomes the new system's data storage. Every picture still on it is lost, and this box has no backup.</p></div>
<div class="chk on mt6"><span class="bx">&#10003;</span><span>I have copied the pictures I want to keep off the box, or I do not need them.<small>Copy them with the ASIAIR app first if you have not.</small></span></div></div>
<div><span class="lbl">Wi-Fi antenna</span><div class="seg dis"><span>Internal</span><span>External</span></div><p class="why">Only the CM4 box has an antenna setting.</p></div>
<div><span class="lbl">Wi-Fi and Bluetooth firmware</span><div class="in">In the system<span class="pre">AP6256</span></div><p class="why">Rockchip's public firmware for the box's AP6256 chip comes with Nightbase: the hotspot works without a backup.</p></div>
</div>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

// 09 (step 5) confirm: before the one run, because the CLI takes the acknowledgement up front
add('09-confirm-cm4', 'Confirm (CM4), before the one run starts: the summary and the CLI\'s two acknowledgements (`disk_erased`, `keep_backup`) as ticks. It says plainly that nothing is erased unless the backup passes its check. No power cycle is needed any more (one run).', {
  box: CM4, action: 'Install a system', system: SYS, cur: 5, flow: 'cm4',
  nocmd: `next: ${FLASH}`,
  body: `<h1>Back up, check, then erase and write</h1><p class="lead">One run, about 35 minutes. Read this before you go on.</p>
<div class="kv"><span>System</span><b>SkyCtl 1.0 on Nightbase 2027.01, checked</b><span>Box</span><b>ASIAIR Plus (CM4)</b><span>Your settings</span><b>${NAME} &middot; America/Denver &middot; astro (password and 1 key) &middot; hotspot Nightbase-Field, 5 GHz, US &middot; antenna External</b><span>1. Back up</span><b>the whole 31.3 GB disk to Documents/SkyCtl Imager/Backups, then read back (about 18 min)</b><span>2. Check the backup</span><b>it must be whole, of this unit, readable, and ZWO's own system. <span class="badge info">If not, the run stops</span></b><span>3. Erase and write</span><b>6.5 GB, then read back every byte (about 10 min)</b></div>
<div class="acklist mt">
<div class="chk on"><span class="bx">&#10003;</span><span>Once the backup passes its check, everything on the box's disk is erased and replaced by the new system.</span></div>
<div class="chk on"><span class="bx">&#10003;</span><span>I keep the backup of this unit: it is the only way back to ZWO's system.</span></div>
</div>`,
  foot: foot('<span class="btn danger">Back up, check, erase and write</span>'),
});

// 05 prepare: the owner's own unit, photographed (serial sticker blurred, no metadata)
add('05a-prepare-cm4', 'Prepare the CM4, with photos of the owner\'s own unit (serial sticker blurred, no metadata): the whole board, then the two nRPIBOOT pads. A bent paper clip does the job; a jumper lead is the hands-free option. "Look for the box" starts the one `flash --backup-to` run.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 6, flow: 'cm4',
  nocmd: `next: ${FLASH}`,
  body: `<h1>Open the box and short the two nRPIBOOT pads</h1><p class="lead">Done once. Unplug the 12 V supply before you touch the board.</p>
<div class="two">
<div class="photos">
<figure><img src="img/cm4-nrpiboot-overview.jpg" alt="The board from the solder side, the pads boxed in orange"><figcaption><b>1</b> At the board's corner, next to the corner screw and the microSD slot (J2), away from the 12 V sockets.</figcaption></figure>
<figure><img src="img/cm4-nrpiboot-closeup.jpg" alt="The two pads circled in orange"><figcaption><b>2</b> These two pads, nothing else. Here a jumper lead holds them.</figcaption></figure>
</div>
<div class="ins"><ol class="do">
<li>Unplug the 12 V supply. Open the case and turn the board so you see this side.</li>
<li>Bend a <b>paper clip</b> into a U and touch <b>both pads</b> with it. Touch no other pads.<small>A jumper lead on the two pins (as in the photo) does the same hands-free.</small></li>
<li>Keep it there while you plug the USB-C <b>data</b> cable into this computer, then the 12 V.<small>USB-C to USB-A is fine: the board is USB 2. Charge-only cables do not work.</small></li>
<li>Press "Look for the box". You can let go once the box is found.</li>
</ol>
<div class="note warn"><span class="tri"></span><b>On a Mac</b>, a "disk not readable" message may appear when the box shows up. Press <b>Ignore</b>. Never press Initialize.</div>
</div></div>`,
  foot: foot('<span class="btn pri">Look for the box</span>'),
});

add('05b-prepare-cm4-waiting', 'Waiting for the box: the rpiboot step needs TWO enumerations (the ROM, then the mass-storage gadget). Each line is an event of the running command (stable codes: CLI gap 10).', {
  box: CM4, action: 'Install a system', system: SYS, cur: 6, flow: 'cm4',
  cmd: FLASH, ev: 'prompt short_nrpiboot &middot; info &hellip;',
  body: `<h1>Looking for the box</h1><p class="lead">The module starts in two steps; the computer sees it twice. This takes up to a minute.</p>
<div class="two"><div class="pic">${cm4Drawing('wait')}</div>
<div class="ins"><div class="checks">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Module seen on USB (first time)<small>Its ROM asked for the first boot file; it was sent.</small></div><span class="val">0:04</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Boot files served<small>Raspberry Pi's mass-storage loader, checked by SHA-256.</small></div><span class="val">0:09</span></div>
<div class="ck run"><span class="mk"></span><div class="tx">Waiting for the module's disk (second time)<small>It appears as "mmcblk0 Media" on a Mac, "RPi-MSD" on Linux.</small></div><span class="val">0:21</span></div>
<div class="ck todo"><span class="mk">4</span><div class="tx">Ask for the right to read and write that disk<small>Your computer asks you, once for this whole run.</small></div></div>
</div>
<div class="note warn"><span class="tri"></span><b>On a Mac</b>: if "The disk you inserted was not readable" appears, press <b>Ignore</b>, never Initialize. The BOOT and ASIAIR volumes may also appear on the desktop: leave them; they are unmounted before anything is read.</div>
<div class="wait"><span class="spin"></span><div><b>Waiting for the module&hellip;</b><span>Nothing after 2 minutes: we will say what to check.</span></div><span class="sp"></span><span class="btn sm">Stop</span></div>
</div></div>`,
  foot: foot('<span class="btn dis">Next</span>', back, 'Goes on by itself when the module is found.'),
});

add('06-elevation-macos', 'Administrator rights, macOS. The CLI asks for them itself (`--elevate`, owner 2026-12-28), only for the disk step, once for the whole run, and keeps streaming its events to the window. The prompt is the system\'s; the password never reaches SkyCtl Imager. Windows (UAC) and Linux (pkexec) in window.md.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 6, flow: 'cm4', showCmd: true,
  cmd: FLASH, ev: 'waiting for the system\'s permission',
  body: `<h1>Looking for the box</h1><p class="lead">The module starts in two steps; the computer sees it twice.</p><div class="two"><div class="pic">${cm4Drawing('found')}</div><div class="ins"></div></div>`,
  foot: foot('<span class="btn dis">Next</span>'),
  overlay: `<div class="scrim"><div style="display:flex;gap:26px;align-items:center">
<div class="osdlg"><div class="ico"><img src="logo-mark.svg" alt="" style="width:40px"></div><b>skyctl-imager wants to read and write the disk "mmcblk0 Media".</b><p>Enter your password to allow this.</p><div class="f">User name</div><div class="f">Password</div><div class="bt"><span>Cancel</span><span class="p">OK</span></div></div>
<div style="width:320px;color:var(--fg);background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:14px 16px"><b style="font-size:15px">The box was found</b><p style="color:var(--muted);margin:6px 0 0">Reading its whole disk, and later writing it, needs administrator rights. <b style="color:var(--fg)">This prompt is your computer's own</b>: SkyCtl Imager never sees your password and never keeps it. It is asked once for this run, only for this disk.</p><p class="small" style="margin-top:8px">Cancel: nothing is read or written, and you can try again.</p></div>
</div></div>`,
});

// 07 backup progress
add('07-backup-progress', 'Backing up (RUNS bar turned on). The CLI\'s `progress` events (backup, then verify_backup); time left is computed from bytes_per_sec. Honest estimate from the real run: 31.3 GB in about 15 minutes over USB 2. Stop is allowed: nothing has been written.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 7, flow: 'cm4', showCmd: true,
  cmd: FLASH, ev: 'progress backup 41% &middot; 35 MB/s',
  body: `<h1>Backing up the box</h1><p class="lead">A full copy of the module's 31.3 GB disk, read back and checked. Nothing is written to the box until the backup passes its check.</p>
<div class="nums"><div><small>Read</small><span class="big">12.9 GB</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">31.3 GB</b></div><div><small>Speed</small><b>35 MB/s</b></div><div><small>Time left in this run</small><b>about 9 min backing up, then about 15 min</b></div></div>
<div class="prog"><i style="width:41%"></i></div>
<div class="phases mt">
<div class="ph now"><span class="mk">1</span><div class="n">Read the whole disk<small>into backup.img.zst, compressed as it goes</small></div><span class="s">12.9 / 31.3 GB</span><span class="pw"><span class="prog"><i style="width:41%"></i></span></span></div>
<div class="ph"><span class="mk">2</span><div class="n">Read the backup back<small>SHA-256 of the file and of the disk's bytes</small></div><span class="s">about 3 min</span><span class="pw"></span></div>
<div class="ph"><span class="mk">3</span><div class="n">Check it meets expectations<small>this unit, readable, ZWO's own system, firmware found</small></div><span class="s">under a minute</span><span class="pw"></span></div>
<div class="ph"><span class="mk">4</span><div class="n">Erase and write, then read back</div><span class="s">about 10 min</span><span class="pw"></span></div>
</div>
<div class="note">Saved in <span class="mono">~/Documents/SkyCtl Imager/Backups/asiair-plus-cm4-20261228T120000-&hellip;</span>. The board is USB 2: this is normal. Keep this computer awake and the cable still.</div>`,
  foot: foot('<span class="btn">Stop</span>', '<span class="btn dis">Back</span>', 'Stop: the box is untouched; the partial backup is deleted.'),
});

// 08 gate, inside the run
const GATE = '<span style="color:var(--link);text-decoration:underline">in progress in another pull request</span>';
add('08a-backup-gate-pass', 'The backup gate, inside the one run: every check passes, and the write starts by itself after a 10-second pause the person can stop. The checks are being built in the CLI in another pull request (in progress); the stock partition details shown are illustrative.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 8, flow: 'cm4',
  cmd: FLASH, ev: 'result of the backup check: ok',
  body: `<h1>The backup meets expectations</h1><p class="lead">It is a whole, readable copy of ZWO's own system on this unit: your way back. Nothing has been erased yet.</p>
<div class="checks">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It reads back and matches its checksums<small>31.3 GB, SHA-256 of the disk and of the file</small></div><span class="val">checked</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It is of this box, and of this unit</div><span class="val">same unit</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Its partition table can be read<small>BOOT (FAT32), the system (ext4), ASIAIR (pictures)</small></div><span class="val">3 partitions</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It looks like ZWO's own system<small>not an empty disk, not one already replaced by Nightbase</small></div><span class="val">stock</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">The firmware the new system needs was found in it<small><span class="mono">renesas_usb_fw.mem</span> (USB 3), put into the seed</small></div><span class="val">1 of 1</span></div>
</div>
<div class="wait"><span class="spin"></span><div><b>Erasing and writing in 8 s&hellip;</b><span>Stop now and the box stays exactly as it is, with the backup kept.</span></div><span class="sp"></span><span class="btn sm">Stop before writing</span></div>
<p class="small mt">The checks in the CLI: ${GATE}.</p>`,
  foot: foot('<span class="btn dis">Next</span>', '<span class="btn dis">Back</span>', 'Goes on by itself.'),
});

const gateBody = `<h1>Stopped before writing: this backup is not what we expected</h1><p class="lead">Nothing has been written to the box. It is exactly as it was, and the backup is kept.</p>
<div class="checks">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It reads back and matches its checksums</div><span class="val">checked</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It is of this box, and of this unit</div><span class="val">same unit</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Its partition table can be read<small>GPT with 5 partitions</small></div><span class="val">5 partitions</span></div>
<div class="ck bad"><span class="mk">!</span><div class="tx">It does not look like ZWO's own system<small>The disk already holds Nightbase 2027.01 (partition "seed" found). A backup of it cannot bring ZWO's system back.</small><small class="next"><b>What to do:</b> install with the backup you made before the first install (Documents/SkyCtl Imager/Backups, the oldest folder for this unit). If you have none, without a backup there is no way back to the factory system.</small></div><span class="val">not stock</span></div>
<div class="ck bad"><span class="mk">!</span><div class="tx">The USB 3 firmware was not found in it<small>The new system would start with the blue USB 3 ports dead until the file is added.</small></div><span class="val">0 of 1</span></div>
</div>`;
add('08b-backup-gate-refused', 'Failure: the backup does not meet expectations, so the run stops before writing (error `backup_unfit`, exit 2; RUNS bar turned on). Here the box had already been written once: the backup is of Nightbase, not ZWO\'s system. "Stop" stays the primary action; a small "Use it anyway..." link opens 08c. Checksum, size or identity failures never offer that link.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 8, fail: 8, flow: 'cm4', showCmd: true,
  cmd: FLASH, ev: 'error backup_unfit &middot; exit 2 &middot; nothing written',
  body: gateBody,
  foot: foot('<span class="btn ghost" style="font-size:12.5px;font-weight:600">Use it anyway&hellip;</span><span class="btn">Install with an earlier backup&hellip;</span><span class="btn pri">Stop</span>', '<span class="btn dis">Back</span>'),
});

add('08c-backup-use-anyway', 'Use a backup that failed its expectations, very explicitly (owner, 2026-12-28): a red confirmation lists every failed check with one tick each, the person types the 8-character code of this backup, and "Erase with this backup" stays greyed until all of that is done. It runs `flash --backup <folder> --i-understand-backup-unexpected --confirm-unexpected <code>` (Imager PR #7). Checksum, size and identity failures are never overridable.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 8, fail: 8, flow: 'cm4', showCmd: true,
  cmd: `skyctl-imager --json ${B} --real-usb --real-disks --elevate flash &lt;release&gt; --backup &lt;folder&gt; --i-understand-backup-unexpected --confirm-unexpected 7c41e0a9 --i-understand-disk-erased`, ev: 'not started',
  body: gateBody,
  foot: foot('<span class="btn pri">Stop</span>', '<span class="btn dis">Back</span>'),
  overlay: `<div class="scrim"><div class="danger-dlg">
<b class="t"><span class="tri bad"></span>Erase the box with a backup that failed its checks?</b>
<p>If you go on, this backup may <b>not</b> bring ZWO's system back. SkyCtl Imager keeps it, but cannot promise it is a way back. Tick each one:</p>
<div class="acklist">
<div class="chk"><span class="bx"></span><span>It does not look like ZWO's own system: it may not bring ZWO's system back.</span></div>
<div class="chk on"><span class="bx">&#10003;</span><span>The USB 3 firmware was not found in it: the blue USB 3 ports stay dead until I add the file.</span></div>
</div>
<div class="row mt"><div style="flex:1"><span class="lbl">Type this backup's code: <span class="mono" style="color:var(--fg);font-size:14px;letter-spacing:.08em">7c41e0a9</span></span><div class="in" style="max-width:220px;font-family:ui-monospace,Menlo,monospace">7c41</div></div></div>
<p class="small">The code is the start of this backup's identity: it makes sure you mean this backup and no other.</p>
<div class="row mt"><span class="sp"></span><span class="btn">Cancel</span><span class="btn dis">Erase with this backup</span></div>
<p class="why" style="text-align:right">Tick both and type the whole code first.</p>
</div></div>`,
});

// 10 RK3568 no way back
add('10-rk3568-no-way-back', 'The RK3568 no-way-back confirmation: the CLI\'s three acknowledgements (no_backup, revert_via_zwo, pictures_erased) each ticked, plus typing "I understand" as in the terminal. The fingerprint is taken first, before any write.', {
  box: RK, action: 'Install a system', system: SYS, cur: 6, flow: 'rk',
  nocmd: 'next: skyctl-imager --json --box asiair-plus-rk3568 --real-usb flash &lt;release&gt; --settings &lt;tmp&gt;/settings.json --i-understand-no-way-back',
  body: `<h1>There is no way back with this tool</h1><p class="lead">The dry run passed: every write fits the box's partition table. Before the first write, read and accept all three.</p>
<div class="redblock"><b class="t"><span class="tri bad"></span>ZWO's system cannot be put back by SkyCtl Imager</b><p>This box cannot be backed up over its download mode. If you want ZWO's system again later, ZWO has to recover the box for you.</p></div>
<div class="acklist mt">
<div class="chk on"><span class="bx">&#10003;</span><span>No backup of the box's own system is made. This tool cannot put it back.</span></div>
<div class="chk on"><span class="bx">&#10003;</span><span>Without a backup there is no way back to the factory system.</span></div>
<div class="chk"><span class="bx"></span><span>The picture partition (Data storage) is erased.</span></div>
</div>
<div class="form mt" style="grid-template-columns:1fr"><div><span class="lbl">Type "I understand"</span><div class="in ph" style="max-width:320px">I understand</div></div></div>
<div class="note">First, the unit's <b>fingerprint</b> (its first 32 MiB) is kept in Documents/SkyCtl Imager/Fingerprints. It is not a backup; it is the only thing that can rebuild the start of THIS box if a write goes badly wrong. Keep a copy off this computer.</div>`,
  foot: foot('<span class="btn dis">Write, no way back</span>', back, 'Tick all three and type "I understand" first.'),
});

// 11 / 12 writing and read back
const donePh = `<div class="ph done"><span class="mk">&#10003;</span><div class="n">Back up and read back<small>31.3 GB, kept</small></div><span class="s">17:48</span><span class="pw"></span></div>
<div class="ph done"><span class="mk">&#10003;</span><div class="n">Check it meets expectations<small>all checks passed</small></div><span class="s">0:41</span><span class="pw"></span></div>`;
add('11-writing', 'Writing (RUNS bar turned on): the same run, after the gate. Phases: backup and read back, check, write, read back. Stop is greyed mid-write with its reason.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 9, flow: 'cm4', showCmd: true,
  cmd: FLASH, ev: 'progress write 58% &middot; 24 MB/s',
  body: `<h1>Writing the new system</h1><p class="lead">Do not unplug the cable or the power. If it stops anyway, your backup is safe and you can write again.</p>
<div class="nums"><div><small>Written</small><span class="big">3.8 GB</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">6.5 GB</b></div><div><small>Speed</small><b>24 MB/s</b></div><div><small>Time left</small><b>about 2 min, then about 3 min to read back</b></div></div>
<div class="prog"><i style="width:58%"></i></div>
<div class="phases mt">
${donePh}
<div class="ph now"><span class="mk">3</span><div class="n">Erase and write<small>the system with your settings laid over the seed partition</small></div><span class="s">3.8 / 6.5 GB</span><span class="pw"><span class="prog"><i style="width:58%"></i></span></span></div>
<div class="ph"><span class="mk">4</span><div class="n">Read it back and compare<small>every byte, by SHA-256</small></div><span class="s">about 3 min</span><span class="pw"></span></div>
</div>`,
  foot: foot('<span class="btn dis">Stop</span>', '<span class="btn dis">Back</span>', 'Stopping mid-write would leave the box without a system: wait for the end.'),
});

add('12-read-back', 'Verify: the read-back phase (progress phase read_back). A mismatch is the error `verify`; the screen then becomes a failure with "Write again".', {
  box: CM4, action: 'Install a system', system: SYS, cur: 9, flow: 'cm4',
  cmd: FLASH, ev: 'progress read_back 72% &middot; 36 MB/s',
  body: `<h1>Checking what was written</h1><p class="lead">Every byte is read back from the box and compared with what was sent.</p>
<div class="nums"><div><small>Compared</small><span class="big">4.7 GB</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">6.5 GB</b></div><div><small>Speed</small><b>36 MB/s</b></div><div><small>Time left</small><b>under a minute</b></div></div>
<div class="prog"><i style="width:72%"></i></div>
<div class="phases mt">
${donePh}
<div class="ph done"><span class="mk">&#10003;</span><div class="n">Erase and write<small>6.5 GB and the last megabyte of the disk cleared</small></div><span class="s">4:32</span><span class="pw"><span class="prog ok"><i style="width:100%"></i></span></span></div>
<div class="ph now"><span class="mk">4</span><div class="n">Read it back and compare<small>by SHA-256</small></div><span class="s">4.7 / 6.5 GB</span><span class="pw"><span class="prog"><i style="width:72%"></i></span></span></div>
</div>`,
  foot: foot('<span class="btn dis">Stop</span>', '<span class="btn dis">Back</span>', 'Nearly done.'),
});

// 13 done, with "find the box"
add('13-done-cm4', 'Done (CM4): the `remove_nrpiboot` prompt as steps, then the window looks for `<name>.local` for a few minutes and says "found at ..." with an "Open SkyCtl" button (owner, 2026-12-28). The hotspot is the field way in.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 10, flow: 'cm4',
  cmd: `${FLASH} &nbsp;&middot;&nbsp; then the window: mDNS lookup of ${NAME}.local`, ev: 'result: flash &middot; exit 0',
  body: `<h1><span class="dot" style="display:inline-flex;vertical-align:-3px;margin-right:8px">&#10003;</span>Written and checked</h1><p class="lead">6.5 GB written and read back, every byte the same. Three things before the box starts its new system:</p>
<ol class="do" style="max-width:720px">
<li class="ok">Unplug the 12 V supply and the USB-C cable.</li>
<li class="ok">Take the paper clip or jumper off the nRPIBOOT pads, and close the case.</li>
<li class="ok">Plug an <b>Ethernet</b> cable into your router, then the 12 V supply.<small>The first start takes 2 to 4 minutes (it applies your settings and grows the data partition).</small></li>
</ol>
<div class="wait ok" style="margin-top:14px"><span class="dot">&#10003;</span><div><b>Found at ${NAME}.local (192.168.1.23)</b><span>It answered 2 min 40 s after we started looking. SSH: <span class="mono" style="color:var(--fg)">ssh astro@${NAME}.local</span></span></div><span class="sp"></span><span class="btn pri">Open SkyCtl</span></div>
<div class="find mt">
<div class="card"><b>Not found?</b><small>We look for 5 minutes. Check the Ethernet cable and the box's light; your router's list of devices also shows it.</small></div>
<div class="card"><b>In the field, over its hotspot</b><span class="mono">Nightbase-Field &rarr; http://10.42.0.1:8080</span><small>The external antenna is used from the second start.</small></div>
</div>
<p class="small mt">Backup kept in ~/Documents/SkyCtl Imager/Backups/asiair-plus-cm4-20261228T120000-&hellip; &middot; written SHA-256 3f9c&hellip;a21e &middot; <span style="color:var(--link);text-decoration:underline">Save a report</span></p>`,
  foot: foot('<span class="btn">Done</span>', '<span class="btn">Write another box</span>', '"Write another box" suggests a new name.'),
});

// 14 failures
add('14a-fail-no-box', 'Failure: no box. The CM4 module never appeared (error `no_disk`, exit 3). The CLI\'s message and `next` are shown as they are; the window adds the checklist of the usual causes and "Look again", which runs the same command again.', {
  box: CM4, action: 'Install a system', system: SYS, cur: 6, fail: 6, flow: 'cm4',
  cmd: FLASH, ev: 'error no_disk &middot; exit 3',
  body: `<h1>The box did not appear</h1><p class="lead">Nothing was read or written.</p>
<div class="redblock"><b class="t">No disk that identifies as the module appeared after the rpiboot step in 120 s</b><p class="mono" style="color:var(--muted)">error [no_disk]</p></div>
<div class="stephd" style="margin-top:14px">Check, then look again</div>
<ol class="do">
<li>The paper clip touches both nRPIBOOT pads while the 12 V goes in (the pads at the corner, by the screw and the microSD slot).</li>
<li>The cable carries data. Many USB-C cables only charge: try another one.</li>
<li>Unplug the 12 V, keep the pads shorted, and plug it in again now.</li>
<li>Plug the cable straight into this computer, not through a hub or a dock if you can.</li>
</ol>
<div class="note">What the tool says: <i>Run \`skyctl-imager disks\` to see the disks of this computer and why each is or is not eligible.</i> <span style="color:var(--link);text-decoration:underline">Show the disks</span></div>`,
  foot: foot('<span class="btn pri">Look again</span>'),
});

add('14b-fail-wrong-disk', 'Failure: wrong disk. Between choosing and writing, the card was swapped: the guard lists the disks again and refuses (error `refused`, exit 1). Nothing was written; the person chooses again.', {
  box: 'Raspberry Pi 4 / 5', action: 'Install a system', system: SYS, cur: 6, fail: 6, flow: 'pi',
  cmd: 'skyctl-imager --json --box raspberry-pi --real-disks --elevate flash &lt;release&gt; --disk /dev/disk4 --settings &lt;tmp&gt; --i-understand-disk-erased', ev: 'error refused &middot; exit 1',
  body: `<h1>That is not the disk you chose</h1><p class="lead">Nothing was written. Every disk is checked again just before the first write, and this one changed.</p>
<div class="redblock"><b class="t">/dev/disk4 is not the disk that was chosen any more (its size, model or serial changed)</b><p class="mono" style="color:var(--muted)">error [refused]</p></div>
<div class="kv mt"><span>You chose</span><span>SD card in a USB reader, 63.9 GB</span><span>Now at /dev/disk4</span><span>USB drive "BACKUP", 128.0 GB</span></div>
<div class="note mt">Was a card swapped, or a drive plugged in? Choose the disk again: the list is read fresh.</div>`,
  foot: foot('<span class="btn pri">Choose the disk again</span>'),
});

add('14c-fail-usb-drop', 'Failure: the USB cable dropped mid-write (error `disconnected`). The backup made in this run is kept and untouched. "Write again" runs `flash --backup <that folder>` (not a new backup of a half-written disk); that needs a unit identity that survives a write (CLI gap 8). The `next` text shown is the corrected whole-disk wording (CLI gap 7).', {
  box: CM4, action: 'Install a system', system: SYS, cur: 9, fail: 9, flow: 'cm4',
  cmd: FLASH, ev: 'error disconnected &middot; exit 1',
  body: `<h1>The box was disconnected while writing</h1><p class="lead">The write stopped at 2.1 of 6.5 GB. The box will not start like this, but nothing is lost: <b>the backup made in this run is kept</b> and you can write again.</p>
<div class="redblock"><b class="t">The disk went away during the write</b><p class="mono" style="color:var(--muted)">error [disconnected]</p></div>
<div class="note mt">What the tool says: <i>Write again: power the box off and on (the short stays) and run the same command again with the backup made in this run. Until a write finishes the module does not start a system; your backup can always be put back.</i></div>
<div class="stephd" style="margin-top:14px">Before you write again</div>
<ol class="do">
<li>Check the cable at both ends; prefer a port on this computer over a dock or hub.</li>
<li>Keep this computer awake (plugged in, sleep off).</li>
<li>Power the box off and on again with the nRPIBOOT pads shorted.</li>
</ol>`,
  foot: foot('<span class="btn pri">Write again</span>', '<span class="btn">Put the backup back instead</span>', 'Uses the backup of this run; no new backup.'),
});

// 15 rescue
add('15a-rescue-fingerprint', 'Rescue (RK3568 only), the fingerprint. The window finds fingerprints in Documents/SkyCtl Imager/Fingerprints and checks the chosen one before anything is asked of the box (`zwo_needed` without one, `fingerprint_bad` if damaged). The loader is Rockchip\'s pinned file (`rescue-loader`).', {
  box: RK, action: 'Rescue', cur: 3, flow: 'rescue',
  cmd: 'skyctl-imager --json verify "~/Documents/SkyCtl Imager/Fingerprints/asiair-plus-rk3568-&hellip;" &nbsp;&middot;&nbsp; skyctl-imager --json rescue-loader', ev: 'result: verify (fingerprint) &middot; result: rescue_loader',
  body: `<h1>This box's own fingerprint</h1><p class="lead">The rescue writes back the start of THIS box from the fingerprint taken before its first install. Nothing else can rebuild it.</p>
<div class="disks">
<div class="dk on"><span class="radio on" style="margin-top:2px"></span><div class="tx"><b>asiair-plus-rk3568, taken 2026-12-27 18:02</b><small>Before the first install &middot; 32 MiB &middot; loader area, boot loader, boot flags complete</small></div><span class="badge ok">Matches its checksum</span></div>
<div class="dk"><span class="radio" style="margin-top:2px"></span><div class="tx"><b>Another folder&hellip;</b><small>A copy you kept elsewhere (another drive, a cloud folder)</small></div></div>
</div>
<div class="checks mt">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">The fingerprint is whole<small>its SHA-256, the three regions complete and where the box's definition puts them</small></div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Its partition table reads and matches the box's layout</div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Rockchip's loader is here and checked<small>rk356x_spl_loader_v1.23.114.bin, pinned SHA-256 (Rockchip's rkbin licence)</small></div></div>
</div>
<div class="note warn"><span class="tri"></span>No fingerprint of this box? Then the rescue cannot help and <b>we know of no other way to repair it</b>. A fingerprint of another unit is refused once the box answers.</div>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

add('15b-rescue-maskrom', 'Rescue, Maskrom and the write-back. The three rescue acknowledgements are ticked on the previous step (same pattern as 10); the `enter_maskrom` prompt is the left picture (placeholder until there are photos); then progress phases rescue_write and rescue_verify.', {
  box: RK, action: 'Rescue', cur: 5, flow: 'rescue',
  cmd: 'skyctl-imager --json --box asiair-plus-rk3568 --real-usb rescue --fingerprint &lt;folder&gt; --i-understand-rescue', ev: 'progress rescue_write 64%',
  body: `<h1>Writing back the start of this box</h1><p class="lead">The box was found in Maskrom. Rockchip's loader runs in its memory; only the start-up area, the boot loader and the boot flags are written back.</p>
<div class="two"><div class="pic">${maskromDrawing()}</div>
<div class="ins"><div class="checks">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Box found in Maskrom</div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Loader started in the box's memory<small>nothing written to the eMMC by this</small></div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It is this unit<small>eMMC size matches; its partition table cannot be read, which is part of the damage</small></div></div>
<div class="ck run"><span class="mk"></span><div class="tx">Write back boot loader, boot flags, start-up area<small>8 MiB of 12 MiB</small></div><span class="val">64%</span></div>
<div class="ck todo"><span class="mk">5</span><div class="tx">Read back and compare, then restart the box</div></div>
</div>
<div class="note">If the cable or power goes now: the box stays in Maskrom (that part cannot be damaged). Run the rescue again; it writes the same bytes every time.</div>
</div></div>`,
  foot: foot('<span class="btn dis">Stop</span>', '<span class="btn dis">Back</span>', 'About 20 seconds.'),
});

// 05c / 05d (RK3568, Pi)
add('05c-prepare-rk3568', 'Prepare the RK3568: download mode with the reset button. The window runs `plan` (a dry run that writes nothing); its `enter_loader_mode` prompt is this screen. The no-way-back confirmation follows (10).', {
  box: RK, action: 'Install a system', system: SYS, cur: 5, flow: 'rk',
  cmd: 'skyctl-imager --json --box asiair-plus-rk3568 --real-usb plan &lt;release&gt; --settings &lt;tmp&gt;/settings.json', ev: 'prompt enter_loader_mode',
  body: `<h1>Put the box in download mode</h1><p class="lead">The case stays closed. The reset button only chooses how the box starts; nothing is changed by it.</p>
<div class="two"><div class="pic">${rkDrawing()}</div>
<div class="ins"><ol class="do">
<li class="ok">Unplug the box's 12 V power.</li>
<li class="cur">Hold the <b>reset</b> button (a pin or a paper clip).</li>
<li>Keep holding, plug the USB-C cable into this computer, then the power.</li>
<li>Release the button after 3 seconds.</li>
</ol>
<div class="note">Then this tool reads the box's partition table and checks every write it would make against it. <b>Nothing is written yet.</b></div>
<div class="wait"><span class="spin"></span><div><b>Waiting for the box in download mode&hellip;</b><span>Up to 2 minutes. A box in Maskrom is refused here (that is the rescue's).</span></div><span class="sp"></span><span class="btn sm">Stop</span></div>
</div></div>`,
  foot: foot('<span class="btn dis">Next</span>', back, 'Goes on by itself when the box is found and the dry run passes.'),
});

add('05d-choose-disk-pi', 'Choose the disk (Raspberry Pi). The list is `disks`: every disk of this computer, the eligible ones selectable, the others greyed with the CLI\'s reasons. There is no default: the person picks one, and the id is passed to --disk exactly.', {
  box: 'Raspberry Pi 4 / 5', action: 'Install a system', system: SYS, cur: 5, flow: 'pi',
  cmd: 'skyctl-imager --json --box raspberry-pi --real-disks disks', ev: 'result: disks (4)',
  body: `<h1>Which card or drive?</h1><p class="lead">Plug the SD card (in a USB reader) or the USB SSD into this computer. Everything on the one you choose is erased.</p>
<div class="disks">
<div class="dk on"><span class="radio on" style="margin-top:2px"></span><div class="tx"><b>SD card in a USB reader</b> <span class="mono">/dev/disk4</span><small>USB &middot; removable &middot; volume "bootfs" mounted (it will be unmounted)</small></div><span class="sz">63.9 GB</span></div>
<div class="dk"><span class="radio" style="margin-top:2px"></span><div class="tx"><b>USB SSD</b> <span class="mono">/dev/disk6</span><small>USB &middot; external &middot; volume "Photos" mounted (it will be unmounted)</small></div><span class="sz">500.1 GB</span></div>
<div class="dk off"><span class="radio" style="margin-top:2px;border-style:dashed"></span><div class="tx"><b>APPLE SSD</b> <span class="mono">/dev/disk0</span><small class="no">Not eligible: this disk holds the running system; the system calls this an internal disk</small></div><span class="sz">1.0 TB</span></div>
<div class="dk off"><span class="radio" style="margin-top:2px;border-style:dashed"></span><div class="tx"><b>Built-in SD reader</b> <span class="mono">/dev/disk3</span><small class="no">Not eligible: it is on the internal bus; this box takes only usb or sd. Use a USB card reader.</small></div><span class="sz">31.9 GB</span></div>
</div>
<div class="row mt"><span class="btn sm">Look again</span><span class="small">The list is read again just before writing: if the disk changed, nothing is written.</span></div>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

// 16 restore
add('16-restore-confirm', 'Put a backup back (CM4): `restore <folder>`. The backup is checked first (verify_backup); one acknowledgement (disk_erased); then the same prepare, permission and progress screens as the install.', {
  box: CM4, action: 'Put a backup back', cur: 5, flow: 'restore',
  nocmd: 'next: skyctl-imager --json --box asiair-plus-cm4 --real-usb --real-disks --elevate restore &lt;folder&gt; --i-understand-disk-erased',
  body: `<h1>Put this backup back on the box</h1><p class="lead">The box gets back exactly what was on it when the backup was made.</p>
<div class="kv"><span>Backup</span><b>asiair-plus-cm4-20261228T120000 &middot; 31.3 GB <span class="badge ok">Matches its checksums</span></b><span>Made of</span><b>ASIAIR Plus (CM4), ZWO's system as it came</b><span>Time</span><b>about 25 minutes (write 31.3 GB, read it back)</b></div>
<div class="acklist mt"><div class="chk on"><span class="bx">&#10003;</span><span>Everything on the box's disk is erased and replaced by the backup.<small>Pictures or settings made since the backup are lost.</small></span></div></div>`,
  foot: foot('<span class="btn danger">Erase the box and put the backup back</span>'),
});

// keep the gallery in flow order
const ORDER = ['01-choose-box', '01-choose-box-day', '02a', '02b', '03', '04a-settings-general', '04a-settings-general-day', '04b', '04c', '04d', '04e', '09', '05a', '05b', '06', '07', '08a', '08b', '08c', '11', '12', '13', '05c', '10', '05d', '14a', '14b', '14c', '15a', '15b', '16'];
const rank = (id) => ORDER.findIndex((p) => id === p || id.startsWith(p + '-'));
S.sort((a, b) => rank(a.id) - rank(b.id));

// ---------------------------------------------------------------- write

for (const s of S) writeFileSync(join(here, `${s.id}.html`), s.html);

const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/`([^`]+)`/g, '<code>$1</code>');
const index = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>SkyCtl Imager window, mockups 2026-12-28</title>
<style>body{background:#0E0C0B;color:#fff;font:14px/1.45 system-ui,sans-serif;margin:24px;max-width:1140px}h1{font-size:22px}p,li{color:#cdc5c0}
figure{margin:0 0 34px}figcaption{margin:0 0 8px;font-weight:600}figcaption b{color:#F2652A}img{width:1100px;border:1px solid #2b2624;border-radius:8px}code{color:#cdc5c0}a{color:#9fd0ff}</style></head><body>
<h1>SkyCtl Imager, the window: mockups of 2026-12-28</h1>
<p>Static pictures at 1100 x 760: night theme, and two in the day theme (the window follows the computer's light or dark setting). The RUNS bar is off by default; five screens (06, 07, 08b, 08c, 11) show it turned on. The flow, the commands each screen runs and the open questions are in <a href="../../design/window.md">docs/design/window.md</a>. Rebuild with <code>node build.mjs</code>, render with <code>node render.mjs</code>.</p>
${S.map((s) => `<figure><figcaption><b>${s.id}</b> &middot; ${esc(s.caption)}${s.run ? `<br><small style="font-weight:400;color:#a39a95">Runs: <code>${s.run}</code></small>` : ''}</figcaption><a href="${s.id}.html"><img src="png/${s.id}.png" alt="${s.id}"></a></figure>`).join('\n')}
</body></html>`;
writeFileSync(join(here, 'index.html'), index);
writeFileSync(join(here, 'screens.json'), JSON.stringify(S.map((s) => ({ id: s.id, caption: s.caption })), null, 1));
console.log(`${S.length} screens`);
