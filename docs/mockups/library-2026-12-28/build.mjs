// Builds the static mockups of SkyCtl Imager's library and detect-first flow (2026-12-28): one
// HTML file per screen, and index.html with every screen and its caption. Rendering is render.mjs.
//   node build.mjs
// Everything here is a picture: no behaviour. Every name, serial, MAC, drive name and date is
// invented; none is a real unit's.
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));

// ---------------------------------------------------------------- pieces

const FLOWS = {
  usb: ['Connect', 'Identified', 'System', 'Name and password', 'Go', 'Write', 'First start'],
  usbnew: ['Connect', 'Identified', 'System', 'Name and password', 'Go', 'Back up the factory system', 'Write', 'First start'],
  zwo: ['Connect', 'Identified', 'Back to the factory system', 'Erase and put back', 'Done'],
  sd: ['System, card, name', 'Erase and write', 'First start'],
  first: ['Library folder', 'Connect', '...'],
  lib: ['Library'],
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
  return `<div class="sel ${value ? '' : 'empty'}"><small>${label}</small><b>${value || 'Not yet'}</b></div>`;
}

function shell(o) {
  const sels = (o.sels || [['Board', o.board], ['System', o.system]]).map(([l, v]) => sel(l, v)).join('');
  const cmd = !o.showCmd ? '' : `<div class="cmdbar"><b>Runs</b><code>${o.cmd || o.nocmd}</code>${o.ev ? `<span class="ev">${o.ev}</span>` : ''}</div>`;
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${o.title}</title><link rel="stylesheet" href="mockup.css"><link rel="stylesheet" href="library.css"></head>
<body><div class="win">
<div class="tb"><div class="l"><i></i><i></i><i></i></div><div class="t">SkyCtl Imager</div></div>
<div class="ib">
<aside class="side">
<div class="brand"><img src="imager-mark.svg" alt=""><b>Sky<i>Ctl</i></b><span>Imager</span></div>
${sels}
<div class="stephd">Steps</div>
${steps(o.flow || 'usb', o.cur || 1, o.fail)}
<div class="foot">${o.libfoot === false ? '' : `<div class="libchip"><span class="d ${o.libOff ? 'off' : ''}"></span><span><b>Library</b>${o.libOff ? 'Astro Backups is not connected' : 'Astro Backups &middot; 1.2 TB free'}</span></div>`}<div class="cmdtoggle"><span class="sw ${o.showCmd ? 'on' : ''}"><i></i></span>Show the commands</div>SkyCtl is independent. All trademarks belong to their owners.</div>
</aside>
<main>${o.body}</main>
</div>
${cmd}
<div class="ft">${o.foot}</div>
${o.overlay || ''}
</div></body></html>`;
}

const back = '<span class="btn">Back</span>';
const foot = (right, left = back, why = '') => `${left}<span class="sp"></span>${why ? `<p class="why">${why}</p>` : ''}${right}`;
const link = (t) => `<span class="lk">${t}</span>`;

const boardIcon = `<svg viewBox="0 0 92 64" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="6" y="18" width="80" height="38" rx="6"/><path d="M12 18 L18 9 H74 L80 18"/><circle cx="18" cy="37" r="2"/><rect x="26" y="34" width="10" height="5" rx="2.5"/><circle cx="46" cy="37" r="4"/><circle cx="58" cy="37" r="2.5"/><circle cx="66" cy="37" r="2.5"/><circle cx="74" cy="37" r="2.5"/></svg>`;
const folderIcon = '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 5.5h5l1.5 2h8.5v8.5h-15z"/></svg>';
const skyctl = '<img src="logo-mark.svg" alt="" style="width:26px;height:26px">';
const linux = '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="12" rx="2"/><path d="M6 8.5l2.2 1.8L6 12M10 12.5h4"/></svg>';
const restoreIc = '<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10a6 6 0 1 0 2-4.5"/><path d="M4 3.5V7h3.5"/></svg>';

const S = [];
const wrapLi = (h) => h.replace(/<li([^>]*)>([\s\S]*?)<\/li>/g, '<li$1><span>$2</span></li>');
const add = (id, caption, o) => S.push({ id, caption, run: o.cmd || o.nocmd || '', html: wrapLi(shell({ title: id, ...o })) });

const KNOWN = 'Pier box &middot; &hellip;91d2';
const NEWB = 'ASIAIR Plus (CM4) &middot; &hellip;4a07';
const SYS = 'SkyCtl OS 1.0';
const LIB = '"/Volumes/Astro Backups/SkyCtl Library"';
const TOKEN = 'id-5e1b';

// ---------------------------------------------------------------- L01 first launch

add('L01-first-launch-library', 'First launch only: one folder keeps everything (backups of the factory system per board, the firmware taken from them, the history of writes, releases, boot files). An external drive is fine. The folder\'s file system is tested on the spot: hard links (APFS, ext4, NTFS) keep identical files once; exFAT keeps plain copies; FAT32 is refused (files over 4 GB). Below: the old Documents folder is found and its factory system backups offered for adoption; backups of our own systems are not adopted (design 5, decision L2).', {
  sels: [['Library', null]], flow: 'first', cur: 1, libfoot: false,
  cmd: `skyctl-imager --json library init ${LIB} &nbsp;&middot;&nbsp; skyctl-imager --json library adopt "~/Documents/SkyCtl Imager"`,
  body: `<h1>Where should SkyCtl Imager keep your boxes' data?</h1><p class="lead">One folder, chosen once. It keeps a backup of each box's factory system (your way back), what was written and when, and the downloads. A factory system backup is about 31 GB per box.</p>
<div class="pickrow"><div class="ic2">${folderIcon}</div><div class="tx"><b>/Volumes/Astro Backups/SkyCtl Library</b><small>External drive "Astro Backups" &middot; APFS &middot; 1.2 TB free</small></div><span class="btn sm">Choose another folder&hellip;</span></div>
<div class="checks mt" style="max-width:720px">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Room for backups<small>1.2 TB free: about 38 boxes.</small></div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Identical files are kept once<small>This drive supports hard links, so a file that is the same in two backups takes the space of one.</small></div></div>
<div class="ck warn"><span class="mk">!</span><div class="tx">Keep it private<small>A factory system backup holds that box's own settings, such as its Wi-Fi passwords. Do not share this folder.</small></div></div>
</div>
<div class="adopt mt"><div class="tx"><b>Found in Documents/SkyCtl Imager</b><small>1 factory system backup (31.3 GB), 1 fingerprint, 3 downloaded releases, made by an earlier version. Backups of our own systems are left where they are.</small></div><label class="chk plain on" style="padding:6px 10px"><span class="bx">&#10003;</span><span>Bring them into the library<small>Copied and checked; the originals stay until you delete them.</small></span></label></div>`,
  foot: foot('<span class="btn pri">Use this folder</span>', '<span class="btn ghost">Help</span>', 'You can change it later from the library menu.'),
});

// ---------------------------------------------------------------- L02 connect

add('L02-connect', 'Connect your box: detect the board first. One screen listens for both kinds at once (the CM4\'s ROM 0a5c:2711 and Rockchip\'s Loader 2207:350a); whichever appears says which box it is, so "Which box" and "What to do" leave the main path. The two pad photos of window.md 05a sit small in the case-open how-to and open full size from "Show me". A plain Raspberry Pi goes to the SD-card path.', {
  sels: [['Board', null], ['System', null]], cur: 1,
  cmd: `skyctl-imager --json --real-usb --library ${LIB} identify`, ev: 'info listening (asiair-plus-cm4, asiair-plus-rk3568)',
  body: `<h1>Connect your box</h1><p class="lead">Use either way below. SkyCtl Imager recognises the box when it appears and looks it up in your library. Nothing is written by connecting.</p>
<div class="grid2">
<div class="howto"><div class="hd">${boardIcon}<div><b>The case-open kind</b><small>ASIAIR Plus whose label ends in RPICM4</small></div></div>
<ol class="do"><li>Unplug the 12 V power and open the case.</li><li>Short the two <b>nRPIBOOT</b> pads with a bent paper clip. ${link('Show me')}</li><li>Plug the USB-C cable into this computer, then the 12 V.</li></ol><div class="thumbs"><figure><img src="img/cm4-nrpiboot-overview.jpg" alt="The board from the solder side, the pads boxed in orange"><figcaption>1 At the corner, by the microSD slot.</figcaption></figure><figure><img src="img/cm4-nrpiboot-closeup.jpg" alt="The two pads circled in orange"><figcaption>2 These two pads.</figcaption></figure></div></div>
<div class="howto"><div class="hd">${boardIcon}<div><b>The closed kind</b><small>ASIAIR Plus whose label ends in ASIAIRPLUS</small></div></div>
<ol class="do"><li>Unplug the 12 V power. The case stays closed.</li><li>Hold the <b>reset</b> button with a pin. ${link('Show me')}</li><li>Plug the USB-C cable, then the 12 V; release after 3 seconds.</li></ol></div>
</div>
<div class="wait"><span class="spin"></span><div><b>Listening for a box on USB&hellip;</b><span>One box at a time. The boot files for the case-open kind are ready (fetched and checked by themselves).</span></div><span class="sp"></span></div>
<p class="small mt">${link('It\'s a Raspberry Pi with an SD card or USB drive')} &middot; ${link('Which kind do I have?')}</p>`,
  foot: foot('<span class="btn dis">Next</span>', '<span class="btn">Library</span>', 'Goes on by itself when a box appears.'),
});

// ---------------------------------------------------------------- L03 identified

add('L03a-identified-known', 'Identified, a known board: the second-stage USB serial (invented here) matched a board in the library. What the library knows: the factory system is kept and checked, the USB 3 firmware is in the library, and the last write. "Install" goes on with no backup; "Back to the factory system" is one button. Rare actions sit in "More".', {
  board: KNOWN, cur: 2,
  cmd: `skyctl-imager --json --real-usb --library ${LIB} identify`, ev: 'result identify {known: true}',
  body: `<h1>Pier box <span class="badge ok">Known board</span></h1><p class="lead">ASIAIR Plus (CM4), board &hellip;91d2. First seen 12 December 2026.</p>
<div class="facts">
<div class="fact ok"><span class="dot">&#10003;</span><div><b>The factory system is in your library</b><small>Backed up 12 Dec 2026 &middot; 31.3 GB &middot; checked today. No new backup is needed to install.</small></div></div>
<div class="fact ok"><span class="dot">&#10003;</span><div><b>USB 3 firmware is in your library</b><small>Taken from that backup; it goes onto the box with the system.</small></div></div>
<div class="fact"><span class="dot info">i</span><div><b>On it, last time: SkyCtl OS 1.0</b><small>Written 28 Dec 2026, 21:55, and read back. Checked again when the write starts.</small></div></div>
</div>
<div class="acts mt" style="max-width:none">
<div class="act on"><div class="ic">${skyctl}</div><div class="tx"><b>Install a system</b><span>SkyCtl OS or Nightbase. About 10 minutes.</span></div><span class="radio on"></span></div>
<div class="act"><div class="ic">${restoreIc}</div><div class="tx"><b>Back to the factory system</b><span>Put the copy of 12 Dec back. About 25 minutes.</span></div><span class="radio"></span></div>
</div>`,
  foot: foot('<span class="btn pri">Next</span>', '<span class="btn">More&hellip;</span>'),
});

add('L03b-identified-new', 'Identified, a new board: not in the library. An optional name (default: the box and the last four of the serial). The run will back up the factory system first, check it, take the USB 3 firmware from it, and only then write. A person with an old backup made before the library can link it here (design 5, typed code).', {
  board: NEWB, cur: 2, flow: 'usbnew',
  cmd: `skyctl-imager --json --real-usb --library ${LIB} identify`, ev: 'result identify {known: false}',
  body: `<h1>A new box <span class="badge info">Not in your library</span></h1><p class="lead">ASIAIR Plus (CM4), board &hellip;4a07. SkyCtl Imager has not seen it before.</p>
<div class="form" style="grid-template-columns:1fr;max-width:420px"><div><span class="lbl">A name for it in your library (optional)</span><div class="in">Garden box</div></div></div>
<div class="facts mt">
<div class="fact"><span class="dot info">1</span><div><b>First, a backup of the factory system goes into your library</b><small>If the box still has its factory system, it is backed up and checked before anything is erased: about 18 minutes, once for this box.</small></div></div>
<div class="fact"><span class="dot info">2</span><div><b>The USB 3 firmware is taken from that copy</b><small>It cannot be shipped with the system; your box has its own.</small></div></div>
<div class="fact"><span class="dot info">3</span><div><b>Then the system you choose is written</b><small>Later installs on this box skip the backup.</small></div></div>
</div>
<p class="small mt">${link('I have a backup of this box made by an earlier version&hellip;')}</p>`,
  foot: foot('<span class="btn pri">Next</span>', '<span class="btn">More&hellip;</span>'),
});

// ---------------------------------------------------------------- L04 system

add('L04-choose-system', 'Which system: the release list for the identified box, newest first, one already chosen. "Use a file..." is a small link. The download starts at once and is checked against the release\'s SHA-256; releases are kept in the library.', {
  board: KNOWN, cur: 3,
  cmd: '--box asiair-plus-cm4 releases &nbsp;&middot;&nbsp; download skyctl-os/v1.0.0', ev: 'progress download 100%',
  body: `<h1>Which system?</h1><p class="lead">Both run on Nightbase, the plain Debian base for this box. SkyCtl OS adds the imaging server.</p>
<div class="acts">
<div class="act on"><div class="ic">${skyctl}</div><div class="tx"><b>SkyCtl OS 1.0 <span class="badge ok">Ready</span></b><span>The imaging server: open it from a phone or laptop at http://&lt;name&gt;.local:8080.</span><small>on Nightbase 2027.01 &middot; downloaded and checked</small></div><span class="radio on"></span></div>
<div class="act"><div class="ic">${linux}</div><div class="tx"><b>Nightbase 2027.01</b><span>The plain base: Debian, the box's drivers, SSH. For people who bring their own software.</span><small>1.3 GB to download</small></div><span class="radio"></span></div>
</div>
<p class="small mt">${link('Older releases')} &middot; ${link('Use a file&hellip;')}</p>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

// ---------------------------------------------------------------- L05 name and password

add('L05-name-and-password', 'Name and password: one screen, two fields, the SSH key row when one is found. No tabs. Everything else (hotspot, antenna, firmware, backup, time zone) is in Advanced with defaults that need no answer.', {
  board: KNOWN, system: SYS, cur: 4,
  nocmd: 'hash-password (stdin) &nbsp;&middot;&nbsp; settings.json in a private temporary folder when the write starts',
  body: `<h1>Name and password</h1><p class="lead">How you will find the box on your network and log in to it.</p>
<div class="form" style="grid-template-columns:1fr;max-width:460px">
<div><span class="lbl">Name on the network</span><div class="in">asiair-cm4-7f3a<span class="pre">Unique</span></div><p class="why">You will open it at http://asiair-cm4-7f3a.local:8080</p></div>
<div><span class="lbl">Password for the user "astro"</span><div class="in">&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;</div><p class="why">Turned into a hash on this computer; the box never receives it in plain text.</p></div>
<div><span class="lbl">Type it again</span><div class="in">&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;&bull;</div></div>
<label class="chk plain on"><span class="bx">&#10003;</span><span>Also let in my SSH key <small>~/.ssh/id_ed25519.pub, found on this computer</small></span></label>
</div>
<p class="mt">${link('Advanced&hellip;')} <span class="small">Hotspot off, antenna external, USB 3 firmware from your library, time zone Europe/Lisbon.</span></p>`,
  foot: foot('<span class="btn pri">Next</span>', back + '<label class="chk plain on" style="padding:6px 10px;font-size:13px;margin-left:6px"><span class="bx">&#10003;</span><span>Remember these</span></label>'),
});

// ---------------------------------------------------------------- L06 go

add('L06a-go-known-ours', 'Go, a known board with one of our systems on it (tonight\'s case): no backup, by the rule "we back up the factory system, not ours". The skipped step is shown with its reason. The proof for the write is "this board\'s serial has a checked stock backup in the library", not the state of the disk. One acknowledgement, the danger button.', {
  board: KNOWN, system: SYS, cur: 5,
  nocmd: `next: skyctl-imager --json --real-usb --real-disks --elevate --library ${LIB} flash skyctl-os/v1.0.0 --identified ${TOKEN} --settings &lt;tmp&gt;/settings.json --i-understand-disk-erased`,
  body: `<h1>Ready to write Pier box</h1><p class="lead">About 10 minutes. You can leave it: it finishes and checks itself.</p>
<div class="checks" style="max-width:760px">
<div class="ck plan"><span class="mk">1</span><div class="tx">Write SkyCtl OS 1.0 and read it back<small>Name asiair-cm4-7f3a, your password and SSH key, hotspot off.</small></div><span class="val">about 10 min</span></div>
<div class="ck skip"><span class="mk">&ndash;</span><div class="tx">Back up what is on the box: <b>not needed</b><small>It holds SkyCtl OS 1.0, one of our systems: it can be written again from a release. The factory system backup is already in your library (12 Dec, checked today).</small></div></div>
<div class="ck plan"><span class="mk">2</span><div class="tx">USB 3 firmware from your library, into the system<small>renesas_usb_fw.mem, 13,012 bytes.</small></div></div>
<div class="ck plan"><span class="mk">3</span><div class="tx">Recorded in this board's history<small>What was on it, what was written, when.</small></div></div>
</div>
<div class="acklist mt" style="max-width:760px"><div class="chk on"><span class="bx">&#10003;</span><span>Everything on the box is erased and replaced.<small>Pictures and settings made in SkyCtl OS on the box are lost. The factory system backup stays in your library.</small></span></div></div>`,
  foot: foot('<span class="btn danger">Erase the box and write SkyCtl OS</span>'),
});

add('L06b-go-new-stock', 'Go, a new board with the factory system on it: the backup into the library comes first, then the check (the gate of D1 and its 10-second pause, D16), then the write. The firmware is taken from that backup. Nothing is erased unless the backup passes.', {
  board: NEWB.replace('ASIAIR Plus (CM4)', 'Garden box'), system: SYS, cur: 5, flow: 'usbnew',
  nocmd: `next: skyctl-imager --json --real-usb --real-disks --elevate --library ${LIB} flash skyctl-os/v1.0.0 --identified id-0c77 --settings &lt;tmp&gt;/settings.json --i-understand-disk-erased`,
  body: `<h1>Ready to write Garden box</h1><p class="lead">About 30 minutes, most of it the one-time backup of the factory system.</p>
<div class="checks" style="max-width:760px">
<div class="ck plan"><span class="mk">1</span><div class="tx">Copy the factory system into your library and check it<small>31.3 GB read once, kept per partition. If the check fails, nothing is erased.</small></div><span class="val">about 18 min</span></div>
<div class="ck plan"><span class="mk">2</span><div class="tx">Take the USB 3 firmware from that copy</div></div>
<div class="ck plan"><span class="mk">3</span><div class="tx">Write SkyCtl OS 1.0 and read it back<small>Name asiair-cm4-b2d9, your password and SSH key, hotspot off.</small></div><span class="val">about 10 min</span></div>
</div>
<div class="note">Space: 1.2 TB free on Astro Backups, about 31 GB needed.</div>
<div class="acklist mt" style="max-width:760px"><div class="chk on"><span class="bx">&#10003;</span><span>After the copy passes its check, everything on the box is erased and replaced.<small>The copy in your library is your way back to the factory system.</small></span></div></div>`,
  foot: foot('<span class="btn danger">Back up, then erase and write</span>'),
});

// ---------------------------------------------------------------- L07 non-stock cases

add('L07a-other-disk-backup', 'Inside the run: the disk is neither the factory system nor one of ours (a modified factory system or someone else\'s OS). It cannot be rebuilt from a release, so a backup is offered, on by default, with the reason; it counts down 10 s like the gate (prompt other_disk_backup, stdin skip-backup). The copy is kept as kind "other", never as the stock backup.', {
  board: KNOWN, system: SYS, cur: 6, flow: 'usbnew', showCmd: true,
  cmd: `flash skyctl-os/v1.0.0 --library ${LIB} --identified ${TOKEN} --backup auto ...`, ev: 'prompt other_disk_backup (10 s)',
  body: `<h1>This box holds something we do not know</h1><p class="lead">It is not the factory system as it came, and not one of our releases. We cannot write it again for you later, so a copy is made first.</p>
<div class="kv" style="max-width:720px"><span>Found</span><b>A partition table with 3 partitions; a Linux root file system; no Nightbase release file</b><span>Could be</span><b>The factory system changed by hand, or another system someone installed</b><span>The copy</span><b>about 31 GB, kept in your library as "Not factory, not ours, 28 Dec" &middot; about 15 min</b></div>
<div class="note">The factory system backup for this board is still in your library (12 Dec). This copy is only of what is on it now.</div>
<div class="wait mt"><span class="spin"></span><div><b>Copying starts in 8 seconds</b><span>Skip it only if you are sure nothing on the box is worth keeping.</span></div><span class="sp"></span><span class="btn sm">Skip the copy</span><span class="btn sm">Stop</span></div>`,
  foot: foot('<span class="btn dis">Next</span>', '<span class="btn dis">Back</span>', 'Nothing has been erased.'),
});

add('L07b-no-way-back-to-factory', 'The red case: the library has no factory system backup for this board and the disk is not the factory system (someone already replaced it). There is nothing of the factory system left to save. The danger button is renamed for what it does; one tick. CLI: error no_way_back_to_factory unless --i-understand-no-way-back-to-factory.', {
  board: 'ASIAIR Plus (CM4) &middot; &hellip;e815', system: SYS, cur: 5,
  nocmd: `next: ... flash skyctl-os/v1.0.0 --library ${LIB} --identified id-91aa --i-understand-disk-erased --i-understand-no-way-back-to-factory`,
  body: `<h1>Ready to write this box</h1><p class="lead">About 10 minutes.</p>
<div class="redblock" style="max-width:760px"><b class="t"><span class="tri bad"></span>There is no way back to the factory system for this box</b><p>Your library has no factory system backup for board &hellip;e815, and the box no longer has it: it holds Nightbase 2026.12 (written before this library existed, or on another computer). SkyCtl Imager cannot put the factory system back on it. Without a backup there is no way back.</p></div>
<div class="checks mt" style="max-width:760px">
<div class="ck plan"><span class="mk">1</span><div class="tx">Write SkyCtl OS 1.0 and read it back</div><span class="val">about 10 min</span></div>
<div class="ck warn"><span class="mk">!</span><div class="tx">USB 3 firmware: from Pier box's copy in your library<small>Another board of the same model; the file is very likely the same on every unit (not yet compared across two units). ${link('Do not use it')}</small></div></div>
</div>
<div class="acklist mt" style="max-width:760px"><div class="chk on" style="border-color:var(--bad)"><span class="bx" style="background:var(--bad);border-color:var(--bad)">&#10003;</span><span>I understand there is no way back to the factory system with this tool.</span></div></div>`,
  foot: foot('<span class="btn danger">Erase without a way back to the factory system</span>'),
});

// ---------------------------------------------------------------- L08 advanced

add('L08-advanced', 'Advanced, a sheet over Name and password: every choice has a default that needs no answer. Hotspot off ("set it up later in SkyCtl"); antenna from boxes.json; the USB 3 firmware from the library (read only); the backup rule (read only); time zone from this computer. Turning the hotspot on reveals window.md\'s fields.', {
  board: KNOWN, system: SYS, cur: 4,
  nocmd: 'nothing: these go into settings.json when the write starts',
  body: `<h1>Name and password</h1><p class="lead">How you will find the box on your network and log in to it.</p>`,
  overlay: `<div class="scrim"><div class="sheet"><div class="row"><b class="t">Advanced</b><span class="sp"></span><span class="small">Nothing here needs changing.</span></div>
<div class="arow"><div class="tx"><b>Wi-Fi hotspot</b><small>Off. You can set it up later in SkyCtl, from a phone on the same network. Turn on to choose its name and password now.</small></div><span class="sw big"><i></i></span></div>
<div class="arow"><div class="tx"><b>Antenna</b><small>External: what this box uses (from the factory settings). Takes effect from the second start.</small></div><div class="seg"><span>Internal</span><span class="on">External</span></div></div>
<div class="arow"><div class="tx"><b>USB 3 firmware</b><small>From your library: renesas_usb_fw.mem, taken from the copy of 12 Dec 2026. Without it the blue USB ports stay dead.</small></div><span class="badge ok">In your library</span></div>
<div class="arow"><div class="tx"><b>Factory system backup</b><small>Made by itself the first time a box is seen, and kept. Our own systems are never copied: they can be written again from a release.</small></div><span class="badge ok">Kept, 12 Dec</span></div>
<div class="arow"><div class="tx"><b>Time zone</b><small>From this computer.</small></div><div class="in" style="width:220px">Europe/Lisbon<span class="caret">&#9662;</span></div></div>
<div class="row mt"><span class="sp"></span><span class="btn">Reset to defaults</span><span class="btn pri">Done</span></div></div></div>`,
  foot: foot('<span class="btn pri">Next</span>'),
});

// ---------------------------------------------------------------- L09 back to the factory system

add('L09-back-to-factory', 'Back to the factory system: one confirmation from the Identified screen. The factory system backup, its date and size, its last check; what is lost; the time. One tick and the danger button named for what it does. Runs restore --library --board --stock.', {
  board: KNOWN, sels: [['Board', KNOWN], ['Action', 'Back to the factory system']], flow: 'zwo', cur: 3,
  nocmd: `next: skyctl-imager --json --real-usb --real-disks --elevate --library ${LIB} restore --board cm4:serial:&hellip;91d2 --stock --identified ${TOKEN} --i-understand-disk-erased`,
  body: `<h1>Put the factory system back on Pier box</h1><p class="lead">The box gets back exactly what it had on 12 December 2026, bit for bit.</p>
<div class="kv" style="max-width:720px"><span>Copy</span><b>the factory system, 12 Dec 2026, 20:15 &middot; 31.3 GB <span class="badge ok">Checked today</span></b><span>Kept in</span><b>Astro Backups / SkyCtl Library / Pier box</b><span>On the box now</span><b>SkyCtl OS 1.0, written 28 Dec</b><span>Time</span><b>about 25 minutes (write 31.3 GB, read it back)</b></div>
<div class="acklist mt" style="max-width:720px"><div class="chk on"><span class="bx">&#10003;</span><span>Everything on the box is erased and replaced by the factory system.<small>Pictures and settings made in SkyCtl OS on the box are lost. The copy stays in your library: you can install SkyCtl again any time, with no new backup.</small></span></div></div>
<div class="note">This copy goes back to this board only: a factory system carries its board's own serial and licence. After it: take the short off the pads, close the case, and use the box's own app as before.</div>`,
  foot: foot('<span class="btn danger">Erase the box and put the factory system back</span>'),
});

// ---------------------------------------------------------------- L10 library view

add('L10a-library-view', 'The library view (from the header or "Library" on Connect): boards, each with its factory system backup and its last check, what is on it now and the history; backups not linked to a board yet; space used and saved. Identical files (the BOOT partition of two boards on the same factory release, the firmware) are kept once on a drive with hard links. Nothing is said about how many copies exist (L4), and backups of our own systems never appear (L2). The factory version and the unit serial\'s last four are read from the backup by a later reader (values here invented). The RK3568 board has an imported backup (L12).', {
  sels: [['Library', 'Astro Backups'], ['Boards', '3']], flow: 'lib', cur: 1,
  cmd: `skyctl-imager --json --library ${LIB} library list &nbsp;&middot;&nbsp; library show cm4:serial:&hellip;91d2`,
  body: `<div class="row"><h1>Your library</h1><span class="sp"></span><span class="small">Astro Backups / SkyCtl Library &middot; APFS</span></div>
<div class="space"><div><small>Used</small><b>94.1 GB</b></div><div><small>Free</small><b>1.2 TB</b></div><div><small>Saved by keeping identical files once</small><b>412 MB</b></div><span class="sp"></span><span class="btn sm">Check everything</span></div>
<div class="libgrid">
<div class="boards">
<div class="brd on"><b>Pier box</b><small>CM4 &middot; &hellip;91d2</small><span class="badge ok">Factory kept</span></div>
<div class="brd"><b>Garden box</b><small>CM4 &middot; &hellip;4a07</small><span class="badge ok">Factory kept</span></div>
<div class="brd"><b>Shed box</b><small>RK3568 &middot; &hellip;c3f0</small><span class="badge info">Imported</span></div>
<div class="brd dim"><b>Not linked yet</b><small>1 backup from Documents</small></div>
</div>
<div class="bdetail">
<div class="row"><b style="font-size:15px">Pier box</b><span class="small">&nbsp; ASIAIR Plus (CM4) &middot; board &hellip;91d2 &middot; first seen 12 Dec 2026</span></div>
<div class="tbl mt6">
<div class="tr th"><span>Copies</span><span>Made</span><span>Size</span><span>Check</span><span></span></div>
<div class="tr"><span><b>Factory system</b></span><span>12 Dec 20:15</span><span>31.3 GB</span><span class="okt">today</span><span>${link('Put back')}</span></div>
</div>
<div class="tbl hist mt">
<div class="tr th"><span>History</span><span>When</span><span></span></div>
<div class="tr"><span>Wrote SkyCtl OS 1.0 over Nightbase 2026.12 &middot; no backup needed &middot; read back</span><span>28 Dec 21:55</span><span class="okt">&#10003;</span></div>
<div class="tr"><span>Wrote Nightbase 2026.12 over the factory system &middot; firmware from the copy &middot; read back</span><span>12 Dec 20:52</span><span class="okt">&#10003;</span></div>
<div class="tr"><span>Backed up the factory system, checked: every check passed</span><span>12 Dec 20:40</span><span class="okt">&#10003;</span></div>
<div class="tr"><span>First seen, the factory system on it</span><span>12 Dec 20:10</span><span></span></div>
</div>
<p class="small mt6">Factory system: version 2.4.1 (example) &middot; unit serial &hellip;8c21 &middot; goes back to this board only.<br>Firmware: renesas_usb_fw.mem (13,012 bytes), from the factory system backup of 12 Dec.</p>
</div></div>`,
  foot: foot('<span class="btn pri">Connect a box</span>', '<span class="btn">Choose another library folder&hellip;</span>'),
});

add('L10b-library-not-connected', 'Failure: the library is on a drive that is not connected. The USB box flows wait (no backup is ever written to a temporary place, and a new empty library is never made at the old path); the SD-card path still works. "Choose the library folder..." accepts the same library mounted elsewhere, recognised by its id.', {
  sels: [['Library', 'Astro Backups'], ['Board', null]], flow: 'usb', cur: 1, libOff: true,
  cmd: 'skyctl-imager --json library where', ev: 'error library_missing',
  body: `<h1>Your library is not connected</h1><p class="lead">It is on the drive <b>Astro Backups</b>. Connect that drive to go on with a box.</p>
<div class="wait bad" style="margin-top:0;max-width:720px"><span class="dot bad">!</span><div><b>/Volumes/Astro Backups/SkyCtl Library cannot be found</b><span>Last opened today at 21:40 on this computer.</span></div></div>
<ol class="do mt" style="max-width:720px"><li>Plug in the drive Astro Backups and wait for it to appear.<small>If it asks to be repaired, let your computer do that first.</small></li><li>Press <b>Look again</b>.</li></ol>
<div class="note mt">Why it waits: the library holds each box's factory system backup and its USB 3 firmware. Without it, SkyCtl Imager cannot tell what is safe to skip. ${link('Write an SD card instead')} does not need it.</div>`,
  foot: foot('<span class="btn pri">Look again</span>', '<span class="btn">Choose the library folder&hellip;</span>'),
});

// ---------------------------------------------------------------- L11 SD card

add('L11-sd-card', 'The SD-card path (a plain Raspberry Pi), like Raspberry Pi Imager: three choices on one screen and Write. No library step, no backup, no record per card. Advanced is the same link with the same defaults. Then the erase confirmation and the progress of window.md. Not yet tried by the owner on hardware.', {
  sels: [['Box', 'Raspberry Pi 4 / 5'], ['System', SYS]], flow: 'sd', cur: 1, libfoot: false,
  nocmd: 'next: skyctl-imager --json --box raspberry-pi --real-disks --elevate flash skyctl-os/v1.0.0 --disk /dev/disk4 --settings &lt;tmp&gt;/settings.json --i-understand-disk-erased',
  body: `<h1>Write an SD card for a Raspberry Pi</h1><p class="lead">For a Raspberry Pi 4 or 5. Put the card in a USB reader (or plug in a USB SSD).</p>
<div class="three">
<div class="pick on"><small>System</small><b>SkyCtl OS 1.0</b><span>on Nightbase 2027.01 &middot; ready</span><span class="btn sm">Change</span></div>
<div class="pick on"><small>Card or drive</small><b>SD card in a USB reader</b><span>/dev/disk4 &middot; 63.9 GB</span><span class="btn sm">Change</span></div>
<div class="pick"><small>Name and password</small><b>pi-3c8e</b><span>password set &middot; SSH key</span><span class="btn sm">Change</span></div>
</div>
<p class="mt">${link('Advanced&hellip;')} <span class="small">Hotspot off, time zone Europe/Lisbon.</span></p>
<div class="note warn mt"><span class="tri"></span>Everything on <b>SD card in a USB reader (63.9 GB)</b> is erased. The built-in SD slot of a laptop is not offered: use a USB reader.</div>`,
  foot: foot('<span class="btn danger">Erase the card and write</span>', '<span class="btn">Start over</span>'),
});

// ---------------------------------------------------------------- L12 import

add('L12-import-backup', 'Import a backup someone made themselves (decision L7). SkyCtl Imager makes no backup of an RK3568 (a full read needs Maskrom or a jailbreak, both outside its rules), but a full backup the person already has can be imported and checked: size equals this board\'s eMMC, the GPT parses, the layout is the factory system\'s, it is not one of our systems, and its first 32 MiB equal this unit\'s fingerprint. It is stored per partition, marked "Imported: not made by SkyCtl Imager". A restore from it writes only at or above the write floor. The same import works for the CM4.', {
  board: 'Shed box &middot; &hellip;c3f0', sels: [['Board', 'Shed box &middot; &hellip;c3f0'], ['Action', 'Import a backup']], flow: 'lib', cur: 1, showCmd: true,
  cmd: `skyctl-imager --json --library ${LIB} library import "/Volumes/Astro Backups/shed-box-full.img.zst" --box asiair-plus-rk3568 --board rk3568:gpt:&hellip;c3f0`, ev: 'result import {checks: 6, ok: 6}',
  body: `<h1>Import a backup of Shed box <span class="badge info">Imported: not made by SkyCtl Imager</span></h1><p class="lead">SkyCtl Imager cannot back up this box. If you already have a full copy of it, made by your own means, it can be checked and kept here as the way back to the factory system.</p>
<div class="pickrow" style="border-color:var(--line)"><div class="ic2">${folderIcon}</div><div class="tx"><b>shed-box-full.img.zst</b><small>/Volumes/Astro Backups &middot; 9.8 GB compressed &middot; 31.3 GB as a disk</small></div><span class="btn sm">Choose another file&hellip;</span></div>
<div class="checks mt" style="max-width:760px">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Size<small>Exactly the size of this board's storage (31,268,536,320 bytes).</small></div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Partition table and layout<small>A GPT with the factory system's partitions where this box keeps them.</small></div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It is the factory system, not one of ours</div></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">It is this unit<small>Its first 32 MiB match the fingerprint kept on 3 Dec.</small></div></div>
<div class="ck run"><span class="mk"></span><div class="tx">Keeping it in your library, per partition<small>Your file stays where it is.</small></div><span class="val">41%</span></div>
</div>
<div class="note">We do not explain or support how such a backup is made. A restore from it rewrites only the system and data partitions; the box's start-up area is never written.</div>`,
  foot: foot('<span class="btn dis">Done</span>', '<span class="btn">Stop</span>', 'Nothing is written to the box by an import.'),
});

// ---------------------------------------------------------------- write

for (const s of S) writeFileSync(join(here, `${s.id}.html`), s.html);

const esc = (t) => t.replace(/&(?![a-z#0-9]+;)/g, '&amp;').replace(/</g, '&lt;').replace(/`([^`]+)`/g, '<code>$1</code>');
const index = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>SkyCtl Imager library, mockups 2026-12-28</title>
<style>body{background:#0E0C0B;color:#fff;font:14px/1.45 system-ui,sans-serif;margin:24px;max-width:1140px}h1{font-size:22px}p,li{color:#cdc5c0}
figure{margin:0 0 34px}figcaption{margin:0 0 8px;font-weight:600}figcaption b{color:#F2652A}img{width:1100px;border:1px solid #2b2624;border-radius:8px}code{color:#cdc5c0}a{color:#9fd0ff}</style></head><body>
<h1>SkyCtl Imager, the library and detect-first flow: mockups of 2026-12-28</h1>
<p>Static pictures at 1100 x 760 in the approved window's look (mockup.css, unchanged; library.css adds the few new pieces). Design: <a href="../../design/library.md">docs/design/library.md</a>. Every name, serial and drive name is invented. The RUNS bar is off by default (D8); L07a shows it on. Every caption says what the screen runs. Rebuild with <code>node build.mjs</code>, render with <code>node render.mjs</code>.</p>
${S.map((s) => `<figure><figcaption><b>${s.id}</b> &middot; ${esc(s.caption)}${s.run ? `<br><small style="font-weight:400;color:#a39a95">Runs: <code>${s.run}</code></small>` : ''}</figcaption><a href="${s.id}.html"><img src="png/${s.id}.png" alt="${s.id}"></a></figure>`).join('\n')}
</body></html>`;
writeFileSync(join(here, 'index.html'), index);
writeFileSync(join(here, 'screens.json'), JSON.stringify(S.map((s) => ({ id: s.id, caption: s.caption })), null, 1));
console.log(`${S.length} screens`);
