// The screens of the library and the detect-first flow (docs/mockups/library-2026-12-28, L01 to L12,
// and the error screens that have no mockup). Everything here only draws: choices go through
// `data-act` to the controller (libctl.ts). Every text that came from outside goes through `h`.

import type { App } from './state.ts';
import { sdBackupPlan } from './sdbackup.ts';
import { showCommand } from './commands.ts';
import { systemLabel, type Frame, windowsDiskNote, evText, ackBox, back, boardNameOnly, boxName, foot, helpBtn, link, logsBtn } from './views.ts';
import { COUNTRIES, type Ev, suggestedCountry, boxKind, gb, passwordMismatches, systemKind, systemName, validateSettings } from './model.ts';
import {
  type GoView, boardBadge, fmtDateTime, prettyPath, boxesThatFit, checkedWhen, fmtDate, fmtDay, fmtWhen, fsLabel, fsVerdict, goView, historyRows, onDiskWords, prettySystem, shownId, stockOf,
  volumeName,
} from './library.ts';
import { btn, cardBox, dis, h, icons, rkDrawing, smallBox } from './html.ts';

const folderIcon = '<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 5.5h5l1.5 2h8.5v8.5h-15z"/></svg>';
const radio = (on: boolean): string => `<span class="radio ${on ? 'on' : ''}"></span>`;
const tz = (app: App): string | undefined => app.settings.timezone || undefined;

// ---------------------------------------------------------------- L01 the library folder

export function libSetupScreen(app: App): Frame {
  const s = app.libSetup;
  const f = s.facts;
  const verdict = f ? fsVerdict(f.fs) : undefined;
  const refused = verdict && !verdict.ok;
  const vol = s.path ? volumeName(s.path) : '';
  const fits = f ? boxesThatFit(f.free) : null;
  const old = app.old;
  const oldHas = !!old && (old.backups > 0 || old.fingerprints > 0 || old.releases > 0);
  let body = `<h1>Where should SkyCtl Imager keep your boxes' data?</h1><p class="lead">One folder, chosen once. It keeps a backup of each box's factory system (your way back), what was written and when, and the downloads. A factory system backup is about 31 GB per box.</p>`;
  if (!s.path) {
    body += `<div class="pickrow" style="border-color:var(--line)"><div class="ic2">${folderIcon}</div><div class="tx"><b>No folder chosen yet</b><small>An external drive is fine. Use a drive formatted APFS, exFAT, NTFS or ext4: not FAT32.</small></div>${btn('Choose a folder&hellip;', 'lib-choose', 'sm pri')}</div>`;
  } else {
    const fsText = f?.fs ? (verdict && verdict.ok ? fsLabel(verdict.kind) : f.fs.toUpperCase()) : 'file system not known';
    body += `<div class="pickrow ${refused ? '' : ''}" ${refused ? 'style="border-color:var(--bad)"' : ''}><div class="ic2">${folderIcon}</div><div class="tx"><b>${h(s.path)}</b><small>${vol ? `External drive "${h(vol)}" &middot; ` : ''}${h(fsText)}${f?.free !== null && f?.free !== undefined ? ` &middot; ${gb(f.free)} free` : ''}</small></div>${btn('Choose another folder&hellip;', 'lib-choose', 'sm')}</div>`;
    if (refused && verdict && !verdict.ok) {
      body += `<div class="redblock mt" style="max-width:720px"><b class="t"><span class="tri bad"></span>This drive cannot be the library</b><p>${h(verdict.reason)}</p></div>`;
    } else if (verdict && verdict.ok) {
      const room = fits !== null ? `${gb(f?.free ?? 0)} free: about ${fits} box${fits === 1 ? '' : 'es'}.` : 'Free space could not be read.';
      const links = verdict.hardLinks === true
        ? '<div class="ck"><span class="mk">&#10003;</span><div class="tx">Identical files are kept once<small>This drive supports hard links, so a file that is the same in two backups takes the space of one.</small></div></div>'
        : verdict.hardLinks === false
          ? '<div class="ck warn"><span class="mk">!</span><div class="tx">Identical files are kept as plain copies<small>exFAT has no hard links: the library works, and each backup takes its full space.</small></div></div>'
          : '<div class="ck"><span class="mk">&#10003;</span><div class="tx">Identical files<small>Whether this drive can keep identical files once is tested when the folder is made.</small></div></div>';
      body += `<div class="checks mt" style="max-width:720px">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Room for backups<small>${room}</small></div></div>${links}
<div class="ck warn"><span class="mk">!</span><div class="tx">Keep it private<small>A factory system backup holds that box's own settings, such as its Wi-Fi passwords. Do not share this folder.</small></div></div>
</div>`;
    }
    if (s.existing) body += '<div class="note mt" style="max-width:720px">A library is already in this folder: it is used as it is, nothing in it is changed.</div>';
  }
  if (oldHas && old) {
    const bits = [`${old.backups} backup${old.backups === 1 ? '' : 's'}`, `${old.fingerprints} fingerprint${old.fingerprints === 1 ? '' : 's'}`, `${old.releases} downloaded release${old.releases === 1 ? '' : 's'}`];
    body += `<div class="adopt mt"><div class="tx" style="flex:1.15"><b>Found in Documents/SkyCtl Imager</b><small>${bits.join(', ')}, made by an earlier version. Only backups of the factory system are brought in; backups of our own systems are left where they are.</small></div><button class="chk plain ${s.adopt ? 'on' : ''}" data-act="lib-adopt-toggle" style="padding:6px 10px;flex:1;width:auto"><span class="bx">${s.adopt ? '&#10003;' : ''}</span><span>Bring the factory ones into the library<small>Copied and checked; the originals stay until you delete them.</small></span></button></div>`;
  }
  if (s.error) body += `<div class="note warn mt" style="max-width:720px"><span class="tri"></span>${h(s.error)}</div>`;
  body += app.library?.state === 'ok' ? `<p class="small mt">${link('Keep the current folder', 'lib-keep')}</p>` : `<p class="small mt">${link('I only write SD cards for a Raspberry Pi', 'lib-skip')}</p>`;
  const ok = !!s.path && !!verdict && verdict.ok && !s.busy;
  return {
    cur: 1, flow: 'first', sels: [['Library', null]], libfoot: false,
    nocmd: 'next: skyctl-imager --json library init <folder>   ·   library adopt <Documents/SkyCtl Imager>',
    body,
    foot: foot(ok ? btn(s.busy ? 'Checking&hellip;' : 'Use this folder', 'lib-use', 'pri') : dis('Use this folder'), helpBtn, ok || !s.path ? 'You can change it later from the library menu.' : refused ? 'Choose a drive formatted APFS, exFAT, NTFS or ext4.' : ''),
  };
}

// ---------------------------------------------------------------- L02 connect

export function connectScreen(app: App): Frame {
  const l = app.listen;
  // The closed kind (the RK3568) is shown only when the command line lists it (it is hidden until a unit has been tested).
  const rkOffered = app.boxes.some((b) => b.id === 'asiair-plus-rk3568');
  const err = l.error;
  const hasErr = !!err;
  const body = `<h1>Connect your box</h1><p class="lead">Use either way below. SkyCtl Imager recognises the box when it appears and looks it up in your library. Nothing is written by connecting.</p>
<div class="grid2 ${rkOffered ? 'g3' : ''}">
<div class="howto"><div class="hd">${smallBox}<div><b>The case-open kind</b><small>ASIAIR Plus whose label ends in RPICM4</small></div></div>
<ol class="do"><li>Unplug the 12 V power and open the case.</li><li>Short the two <b>nRPIBOOT</b> pads with a bent paper clip. ${link('Show me', 'show-me', 'data-id="cm4"')}</li><li>Plug the USB-C cable into this computer, then the 12 V.</li></ol><div class="thumbs"><figure><img src="img/cm4-nrpiboot-overview.jpg" alt="The board from the solder side, the pads boxed in orange" data-act="show-me" data-id="cm4"><figcaption>1 At the corner, by the microSD slot.</figcaption></figure><figure><img src="img/cm4-nrpiboot-closeup.jpg" alt="The two pads circled in orange" data-act="show-me" data-id="cm4"><figcaption>2 These two pads.</figcaption></figure></div></div>
${rkOffered ? `<div class="howto"><div class="hd">${smallBox}<div><b>The closed kind</b><small>ASIAIR Plus whose label ends in ASIAIRPLUS</small></div></div>
<ol class="do"><li>Unplug the 12 V power. The case stays closed.</li><li>Hold the <b>reset</b> button with a pin. ${link('Show me', 'show-me', 'data-id="rk"')}</li><li>Plug the USB-C cable, then the 12 V; release after 3 seconds.</li></ol></div>` : ''}
<div class="howto tap" data-act="goto-sd" data-tour="sd-card-box"><div class="hd">${cardBox}<div><b>Raspberry Pi 4 or 5</b><small>SD card or USB drive of 32 GB or more, in this computer</small></div></div>
<div class="row">${btn('Write an SD card', 'goto-sd', 'sm')}</div></div>
</div>
${hasErr ? '' : `<div class="wait"><span class="spin"></span><div><b>${l.seen ? 'A box appeared: reading it&hellip;' : 'Listening for a box on USB&hellip;'}</b><span>One box at a time. The boot files for the case-open kind are ready (fetched and checked by themselves).</span></div><span class="sp"></span></div>`}
${hasErr ? connectError(app) : ''}
${app.info?.os === 'windows' ? windowsDiskNote : ''}<p class="small mt">${link('Which kind do I have?', 'help')}</p>${showMe(app)}`;
  return {
    cur: 1, sels: [['Board', null], ['System', null]],
    cmd: app.listen.cmd, ev: l.seen ? `info rpiboot_rom_seen (${l.seen})` : `info listening (${app.boxes.filter((b) => b.id === 'asiair-plus-cm4' || b.id === 'asiair-plus-rk3568').map((b) => b.id).join(', ')})`,
    nocmd: 'next: skyctl-imager --json --real-usb --library <folder> identify',
    body,
    foot: foot(dis('Next'), btn('Library', 'open-library'), hasErr ? '' : 'Goes on by itself when a box appears.'),
  };
}

/** Not filled in: the clock's time zone suggests a country, and one tap accepts it. */
function countryHint(s: { country: string; timezone: string }): string {
  const c = s.country ? '' : suggestedCountry(s.timezone);
  const name = COUNTRIES.find(([code]) => code === c)?.[1];
  return name ? `<small>Your clock's time zone suggests ${h(name)}. ${link('Use ' + h(name), 'accept-country', `data-id="${c}"`)}</small>` : '';
}

function showMe(app: App): string {
  const k = app.showMe;
  if (!k) return '';
  const inner = k === 'cm4'
    ? `<div class="photos"><figure><img src="img/cm4-nrpiboot-overview.jpg" alt="The board from the solder side, the pads boxed in orange"><figcaption><b>1</b> At the board's corner, next to the corner screw and the microSD slot (J2), away from the 12 V sockets.</figcaption></figure>
<figure><img src="img/cm4-nrpiboot-closeup.jpg" alt="The two pads circled in orange"><figcaption><b>2</b> These two pads, nothing else.</figcaption></figure></div>`
    : `<div class="pic" style="max-width:420px">${rkDrawing()}</div>`;
  return `<div class="scrim"><div class="sheet"><div class="row"><b class="t">${k === 'cm4' ? 'The two nRPIBOOT pads' : 'The reset button'}</b><span class="sp"></span>${btn('Close', 'show-me-close', 'sm')}</div>${inner}</div></div>`;
}

/** The hand route, when the installer does not bind the driver (it is what worked on a real Windows 10). */
export const manualWinusb = `<div class="note mt"><b>If the installer does not fix it, bind the driver by hand:</b><ol class="do"><li>Open Device Manager; under <b>Other devices</b> find <b>BCM2711 Boot</b>.</li><li>Right-click it, <b>Update driver</b>, <b>Browse my computer for drivers</b>, <b>Let me pick from a list of available drivers on my computer</b>.</li><li>Choose <b>Universal Serial Bus devices</b>, then <b>WinUSB Device</b>, and confirm.</li><li>Power the box off and on again with the pads shorted, then press <b>Look again</b>.</li></ol></div>`;

/** The error of a listening run, written in place on the Connect screen. */
function connectError(app: App): string {
  const e = app.listen.error!;
  const code = String(e.code ?? '');
  const msg = h(String(e.message ?? ''));
  const head = (t: string): string => `<div class="redblock mt" style="max-width:760px"><b class="t"><span class="tri bad"></span>${h(t)}</b><p>${msg}</p><p class="mono" style="color:var(--muted)">error [${h(code)}]</p></div>`;
  switch (code) {
    case 'two_boxes':
      return `${head('Two boxes are connected')}<ol class="do mt"><li>Unplug one of the two boxes.</li><li>Press <b>Look again</b>.</li></ol><div class="row mt6">${btn('Look again', 'listen-again', 'pri')}</div>`;
    case 'boot_files_missing':
      return `${head("The boot files are missing and could not be fetched")}<p class="small mt">The case-open kind needs a few small files from Raspberry Pi to start. They are fetched once and checked; this computer seems to be offline. Connect it to the internet and try again.</p><div class="row mt6">${btn('Try again', 'listen-again', 'pri')}</div>`;
    case 'library_lost':
    case 'library_missing':
      return `${head('Your library went away')}<p class="small mt">The drive of the library disappeared while the box was being read. Nothing was written.</p><div class="row mt6">${btn('Look again', 'lib-recheck', 'pri')}${btn('Choose the library folder&hellip;', 'lib-choose', '')}</div>`;
    case 'wrong_board':
      return `${head('This backup belongs to another box')}<p class="small mt">A factory system carries its board's own serial and licence, so it can only go back to the board it was taken from. There is no way to override this.</p><div class="row mt6">${btn('Back to the library', 'open-library', 'pri')}${btn('Look again', 'listen-again')}</div>`;
    case 'usb_driver_missing':
      return `${head('Windows needs a USB driver for the box')}<p class="small mt">The box is connected and in USB boot mode, but Windows has no WinUSB driver bound to it (Device Manager shows &ldquo;BCM2711 Boot&rdquo; with a yellow mark). Raspberry Pi publishes the installer for it; it only has to run once, <b>with the box connected</b>.</p><ol class="do mt"><li>Keep the box connected (pads shorted, 12 V on) and press <b>Download and run the installer</b>. Accept Windows&rsquo; prompt and press Install in its window.</li><li>Unplug the 12 V, keep the pads shorted, and plug it in again.</li><li>Press <b>Look again</b>.</li></ol>${manualWinusb}<div class="row mt6">${btn('Download and run the installer', 'install-usb-driver', 'pri')}${btn('Look again', 'listen-again')}${logsBtn}</div>`;
    case 'elevation_denied':
      return `${head('The system did not give permission')}<div class="row mt6">${btn('Try again', 'listen-again', 'pri')}</div>`;
    default:
      return `${head('The box could not be read')}<div class="row mt6">${btn('Look again', 'listen-again', 'pri')}${logsBtn}</div>`;
  }
}

// ---------------------------------------------------------------- L03 identified

export function identifiedScreen(app: App): Frame {
  const i = app.ident!;
  const kind = boxKind(i.box);
  const list = app.library?.list;
  const lb = list?.boards.find((b) => b.board_key === i.boardKey);
  const first = lb?.first_seen_utc ? fmtDate(lb.first_seen_utc, tz(app)) : '';
  const name = boardNameOnly(app);
  const bx = boxName(app) || 'The box';
  const st = i.stockBackup;
  const stDate = st ? fmtDay(st.made_utc, tz(app)) : '';
  const checked = st ? checkedWhen(st.last_checked_utc, app.now, tz(app)) : '';
  const hasFw = !!lb && lb.firmware.length > 0;
  const facts: string[] = [];
  let head: string;
  let acts = '';
  if (i.known) {
    head = `<h1>${h(name)} <span class="badge ok">Known board</span></h1><p class="lead">${h(bx)}, board ${h(shownId(i.last4))}.${first ? ` First seen ${h(first)}.` : ''}</p>`;
    if (st) {
      facts.push(`<div class="fact ok"><span class="dot">&#10003;</span><div><b>The factory system is in your library</b><small>${st.origin === 'imported' ? 'Imported, not made by SkyCtl Imager' : 'Backed up'} ${h(stDate)} &middot; 31.3 GB &middot; checked ${h(checked)}. No new backup is needed to install.</small></div></div>`);
      if (kind === 'cm4') facts.push(`<div class="fact ${hasFw ? 'ok' : ''}"><span class="dot ${hasFw ? '' : 'info'}">${hasFw ? '&#10003;' : 'i'}</span><div><b>USB 3 firmware ${hasFw ? 'is in your library' : 'comes from that copy'}</b><small>Taken from that backup; it goes onto the box with the system.</small></div></div>`);
    } else {
      facts.push(`<div class="fact"><span class="dot warn">!</span><div><b>No factory system backup in your library</b><small>${kind === 'rk' ? 'This box cannot be backed up by SkyCtl Imager. A backup you made yourself can be imported.' : 'Nothing of the factory system is kept for this board.'}</small></div></div>`);
    }
    if (i.onDisk) {
      const since = i.onDisk.since_utc ? `${fmtDate(i.onDisk.since_utc, tz(app))}, ${fmtWhen(i.onDisk.since_utc, tz(app)).slice(-5)}` : '';
      facts.push(`<div class="fact"><span class="dot info">i</span><div><b>On it, last time: ${h(onDiskWords(i.onDisk))}</b><small>${since ? `${i.onDisk.class === 'ours' ? 'Written' : 'Seen'} ${h(since)}. ` : ''}Checked again when the write starts.</small></div></div>`);
    }
    const canBack = !!st;
    acts = `<div class="acts mt" style="max-width:none">
<button class="act ${app.intent === 'install' ? 'on' : ''}" data-act="pick-intent" data-id="install"><div class="ic">${icons.skyctl}</div><div class="tx"><b>Install a system</b><span>SkyCtl OS or Nightbase. About 10 minutes.</span></div>${radio(app.intent === 'install')}</button>
${canBack ? `<button class="act ${app.intent === 'factory' ? 'on' : ''}" data-act="pick-intent" data-id="factory"><div class="ic">${icons.restore}</div><div class="tx"><b>Back to the factory system</b><span>Put the copy of ${h(stDate)} back. About 25 minutes.</span></div>${radio(app.intent === 'factory')}</button>`
  : `<div class="act off" style="cursor:default;opacity:.55"><div class="ic">${icons.restore}</div><div class="tx"><b>Back to the factory system</b><span>Not possible: this board has no factory system backup in your library.</span></div></div>`}
</div>`;
  } else if (kind === 'rk') {
    head = `<h1>A new box <span class="badge info">Not in your library</span></h1><p class="lead">${h(bx)}, board ${h(shownId(i.last4))}. SkyCtl Imager has not seen it before.</p>`;
    facts.push(`<div class="fact"><span class="dot warn">!</span><div><b>This box is flash only</b><small>SkyCtl Imager cannot back it up, so it cannot put the factory system back. If you already have a full backup of it, made by your own means, import it first: it becomes the way back.</small></div></div>`);
    facts.push('<div class="fact"><span class="dot info">1</span><div><b>The start of this box is kept</b><small>Its fingerprint (the first 32 MiB) is stored in your library before anything is written. It is not a backup.</small></div></div>');
  } else {
    head = `<h1>A new box <span class="badge info">Not in your library</span></h1><p class="lead">${h(bx)}, board ${h(shownId(i.last4))}. SkyCtl Imager has not seen it before.</p>`;
    facts.push('<div class="fact"><span class="dot info">1</span><div><b>First, a backup of the factory system goes into your library</b><small>If the box still has its factory system, it is backed up and checked before anything is erased: about 18 minutes, once for this box.</small></div></div>');
    facts.push('<div class="fact"><span class="dot info">2</span><div><b>The USB 3 firmware is taken from that copy</b><small>It cannot be shipped with the system; your box has its own.</small></div></div>');
    facts.push('<div class="fact"><span class="dot info">3</span><div><b>Then the system you choose is written</b><small>Later installs on this box skip the backup.</small></div></div>');
  }
  if (app.boxes.find((b) => b.id === i.box)?.untested) facts.unshift('<div class="fact"><span class="dot warn">!</span><div><b>Not tried on a real unit</b><small>This box is described from its documentation and tested on simulators only. It has not been written on a real one yet.</small></div></div>');
  const nick = i.known ? '' : `<div class="form" style="grid-template-columns:1fr;max-width:420px"><div><span class="lbl">A name for it in your library (optional)</span><div class="in"><input id="f-nick" data-f="nick" value="${h(app.nick)}" maxlength="40" placeholder="${h(bx)} ${h(shownId(i.last4))}" autocomplete="off" spellcheck="false"></div></div></div>`;
  const linkRow = !i.known && kind === 'cm4' ? `<p class="small mt">${link('I have a backup of this box made by an earlier version&hellip;', 'link-open')}</p>${app.linkOpen ? linkPanel(app) : ''}` : '';
  const body = `${head}${nick}<div class="facts ${i.known ? '' : 'mt'}">${facts.join('')}</div>${acts}${linkRow}${moreMenu(app)}`;
  return {
    cur: 2,
    cmd: app.listen.cmd, ev: `result identify {known: ${i.known}}`, nocmd: 'next: skyctl-imager --json --real-usb --library <folder> identify',
    body,
    foot: foot(btn('Next', 'next', 'pri'), btn('More&hellip;', 'more-open')),
  };
}

function linkPanel(app: App): string {
  const k = app.link;
  return `<div class="note mt" style="max-width:720px;display:block"><b>Link an earlier backup to this board</b><p class="small" style="margin:4px 0 8px">Choose the backup folder. It is checked first. Then type the code it shows to say it is this box's.</p>
<div class="row"><button class="btn sm" data-act="link-pick">${k.backup ? 'Change&hellip;' : 'Choose the backup folder&hellip;'}</button>${k.backup ? `<span class="small mono">${h(k.backup)}</span>` : ''}</div>
${k.backup ? `<div class="row mt6"><div class="in" style="max-width:220px;font-family:ui-monospace,Menlo,monospace"><input id="f-linkcode" data-f="linkcode" value="${h(k.code)}" maxlength="8" placeholder="the 8-letter code" autocomplete="off" spellcheck="false"></div>${k.code.trim().length >= 8 ? btn('Link it', 'link-go', 'sm pri') : dis('Link it')}</div>` : ''}
${k.error ? `<p class="ferr">${h(k.error)}</p>` : ''}</div>`;
}

function moreMenu(app: App): string {
  if (!app.moreOpen) return '';
  const i = app.ident!;
  const kind = boxKind(i.box);
  const items: [string, string, string][] = [];
  if (kind === 'cm4') items.push(['more-backup', 'Back up only', 'Copy the whole disk into your library, change nothing.']);
  items.push(['more-import', 'Import a backup', 'A full backup of this box made by your own means.']);
  if (kind === 'rk') items.push(['more-fingerprint', "Keep this unit's fingerprint", 'The first 32 MiB of the box, kept in your library.']);
  if (kind === 'rk') items.push(['more-rescue', 'Rescue a box that no longer starts', 'Needs the case open and a short on the eMMC.']);
  items.push(['more-verify', 'Check a written disk', 'Compare what is on the box with a system. Writes nothing.']);
  return `<div class="scrim"><div class="sheet" style="width:520px"><div class="row"><b class="t">More</b><span class="sp"></span>${btn('Close', 'more-close', 'sm')}</div>${items.map(([a, t, d]) => `<button class="arow" style="width:100%;text-align:left;background:none;border-left:0;border-right:0;border-bottom:0;color:inherit;cursor:pointer" data-act="${a}"><div class="tx"><b>${t}</b><small>${d}</small></div></button>`).join('')}</div></div>`;
}

// ---------------------------------------------------------------- L05 name and password, L08 advanced

const shortKey = (k: string): string => {
  const p = k.trim().split(/\s+/);
  return p.length >= 2 ? `${p[0]} ${p[1].slice(0, 16)}…${p[1].slice(-4)}${p[2] ? ' ' + p[2] : ''}` : k;
};
const seg = (opts: [string, string][], cur: string, field: string): string =>
  `<div class="seg">${opts.map(([v, l]) => `<button data-act="set" data-f="${field}" data-v="${v}" class="${v === cur ? 'on' : ''}">${l}</button>`).join('')}</div>`;

const tzCache: string[] = [];
function tzList(): string[] {
  if (tzCache.length) return tzCache;
  try {
    const f = (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf;
    if (f) tzCache.push(...f('timeZone'));
  } catch {
    /* ignore */
  }
  if (!tzCache.length) tzCache.push('UTC');
  return tzCache;
}

const problems = (app: App) => validateSettings(app.settings, systemKind(app.chosen), true);
const fieldErr = (app: App, field: string): string => {
  if (!app.showProblems) return '';
  const p = problems(app).find((x) => x.field === field);
  return p ? `<p class="ferr">${h(p.message)}</p>` : '';
};
const errCls = (app: App, field: string): string => (app.showProblems && problems(app).some((x) => x.field === field) ? 'err' : '');

/**
 * The confirmation under a password. The "differ" line is drawn (hidden until it applies) so that leaving the field
 * can show it without redrawing the page (main.ts); it is shown once the person has typed in, or left, this field.
 */
function againField(app: App, field: 'password' | 'hotspotPassword', label: string): string {
  const s = app.settings;
  const value = field === 'password' ? s.passwordAgain : s.hotspotPasswordAgain;
  const bad = passwordMismatches(s).includes(field) && s.againSeen[field];
  return `<div><span class="lbl">${label}</span><div class="in ${bad ? 'err' : ''}"><input id="f-${field}Again" data-f="${field}Again" data-again-of="${field}" type="password" value="${h(value)}" autocomplete="new-password"></div><p class="ferr" data-again-msg="${field}" ${bad ? '' : 'hidden'}>The two passwords differ.</p></div>`;
}

/** The one line under "Advanced..." that says what the defaults are. */
export function advancedSummary(app: App): string {
  const s = app.settings;
  const kind = boxKind(app.box);
  const parts = [`Hotspot ${s.hotspotOn ? 'on' : 'off'}`, `home Wi-Fi ${s.homeOn ? 'on' : 'off'}`];
  if (kind === 'cm4') parts.push(`antenna ${s.antenna}`, 'USB 3 firmware from your library');
  parts.push(`time zone ${s.timezone}`);
  return parts.join(', ') + '.';
}

export function namepwScreen(app: App): Frame {
  const s = app.settings;
  const keys = s.sshKeys
    .map((k, i) => `<button class="chk plain ${k.on ? 'on' : ''}" data-act="toggle-key" data-i="${i}" style="margin-bottom:6px"><span class="bx">${k.on ? '&#10003;' : ''}</span><span>Also let in my SSH key <small title="${h(shortKey(k.key))}">${h(k.label)}</small></span></button>`)
    .join('');
  const remember = `<button class="chk plain ${s.remember ? 'on' : ''}" style="padding:6px 10px;font-size:13px;margin-left:6px;width:auto" data-act="toggle-remember"><span class="bx">${s.remember ? '&#10003;' : ''}</span><span>Remember these</span></button>`;
  const sd = app.sd || app.box === 'raspberry-pi';
  const pw = !s.password && s.sshKeys.filter((k) => k.on).length === 0 && systemKind(app.chosen) === 'base';
  void pw;
  const mism = passwordMismatches(s);
  return {
    cur: sd ? 1 : 4,
    nocmd: 'hash-password (stdin)   ·   settings.json in a private temporary folder when the write starts',
    overlay: app.advancedOpen ? advancedSheet(app) : '',
    body: `<h1>Name and password</h1><p class="lead">How you will find the box on your network and log in to it.</p>
<div class="form" style="grid-template-columns:1fr;max-width:460px">
<div><span class="lbl">Name on the network</span><div class="in ${errCls(app, 'hostname')}"><input id="f-hostname" data-f="hostname" value="${h(s.hostname)}" autocomplete="off" spellcheck="false" maxlength="63">${s.hostnameSuggested ? '<span class="pre" style="color:var(--info);border-color:var(--info)">Suggested</span>' : ''}</div>${fieldErr(app, 'hostname') || `<p class="why">You will open it at http://${h(s.hostname || '<name>')}.local</p>`}</div>
<div><span class="lbl">Password for the user "astro"</span><div class="in ${errCls(app, 'password')}"><input id="f-password" data-f="password" type="password" value="${h(s.password)}" autocomplete="new-password"></div>${fieldErr(app, 'password') || '<p class="why">Turned into a hash on this computer; the box never receives it in plain text.</p>'}</div>
${againField(app, 'password', 'Type it again')}
${keys}
</div>
<p class="mt">${link('Advanced&hellip;', 'advanced-open')} <span class="small">${h(advancedSummary(app))}</span></p>`,
    foot: foot(mism.length ? dis('Next') : btn('Next', 'next', 'pri'), back + remember, mism.includes('hotspotPassword') && !mism.includes('password') ? 'Type the hotspot password twice, in Advanced.' : ''),
  };
}

export function advancedSheet(app: App): string {
  const s = app.settings;
  const kind = boxKind(app.box);
  const st = app.ident?.stockBackup;
  const list = app.library?.list;
  const lb = list?.boards.find((b) => b.board_key === app.ident?.boardKey);
  const fw = lb?.firmware[0];
  const rows: string[] = [];
  rows.push(`<div class="arow"><div class="tx"><b>Wi-Fi hotspot</b><small>${s.hotspotOn ? 'On: the box makes its own Wi-Fi network in the field.' : 'Off. You can set it up later in SkyCtl, from a phone on the same network. Turn on to choose its name and password now.'}</small></div><button class="sw big ${s.hotspotOn ? 'on' : ''}" data-act="hotspot-switch" aria-label="Hotspot"><i></i></button></div>`);
  if (s.hotspotOn) {
    rows.push(`<div class="arow" style="display:block"><div class="form" style="margin:0">
<div><span class="lbl">Hotspot name</span><div class="in ${errCls(app, 'hotspotName')}"><input id="f-hotspotName" data-f="hotspotName" value="${h(s.hotspotName)}" placeholder="Nightbase-Field" autocomplete="off" spellcheck="false" maxlength="32"></div>${fieldErr(app, 'hotspotName')}</div>
<div><span class="lbl">Hotspot password</span><div class="in ${errCls(app, 'hotspotPassword')}"><input id="f-hotspotPassword" data-f="hotspotPassword" type="password" value="${h(s.hotspotPassword)}" autocomplete="new-password"></div>${fieldErr(app, 'hotspotPassword') || '<p class="why">8 to 63 characters. Never saved on this computer.</p>'}</div>
${againField(app, 'hotspotPassword', 'Type it again')}
<div><span class="lbl">Band</span>${seg([['a', '5 GHz'], ['bg', '2.4 GHz']], s.band, 'band')}</div></div></div>`);
  }
  rows.push(`<div class="arow"><div class="tx"><b>Home Wi-Fi</b><small>${s.homeOn ? 'On: the box joins your own Wi-Fi network at its first start, so it needs no cable. It knows this one network (plus its hotspot), never a list. This is a starting value: you can change it later in SkyCtl\'s Settings.' : 'Off. Turn on to give the box your home network now: it then needs no cable or hotspot to be found. The box knows one home network at most. You can also do it later in SkyCtl\'s Settings.'}</small></div><button class="sw big ${s.homeOn ? 'on' : ''}" data-act="home-switch" aria-label="Home Wi-Fi"><i></i></button></div>`);
  if (s.homeOn) {
    rows.push(`<div class="arow" style="display:block"><div class="form" style="margin:0">
<div><span class="lbl">Network name</span><div class="in ${errCls(app, 'homeName')}"><input id="f-homeName" data-f="homeName" value="${h(s.homeName)}" autocomplete="off" spellcheck="false" maxlength="32"></div>${fieldErr(app, 'homeName') || '<p class="why">As your router calls it. A hidden or open network is not supported.</p>'}</div>
<div><span class="lbl">Network password</span><div class="in ${errCls(app, 'homePassword')}"><input id="f-homePassword" data-f="homePassword" type="${app.showHomePassword ? 'text' : 'password'}" value="${h(s.homePassword)}" autocomplete="off" spellcheck="false"></div>${fieldErr(app, 'homePassword') || '<p class="why">Never saved on this computer.</p>'}<p class="small">${link(app.showHomePassword ? 'Hide the password' : 'Show the password', 'home-show')}</p></div></div></div>`);
  }
  rows.push(`<div class="arow" style="display:block"><div class="form" style="margin:0"><div><span class="lbl">Wi-Fi country</span><div class="in ${errCls(app, 'country')}"><select id="f-country" data-f="country"><option value="" ${s.country ? '' : 'selected'}>Choose&hellip;</option>${COUNTRIES.map(([c, n]) => `<option value="${c}" ${c === s.country ? 'selected' : ''}>${h(n)} (${c})</option>`).join('')}</select><span class="caret">&#9662;</span></div>${fieldErr(app, 'country')}${countryHint(s)}<small>The box needs it to switch its Wi-Fi on, for the hotspot, your home network, or a network you join later.${s.hotspotOn || s.homeOn ? '' : ' Optional while both are off, but without one Wi-Fi stays off.'}</small></div></div></div>`);
  if (kind === 'cm4') {
    rows.push(`<div class="arow"><div class="tx"><b>Antenna</b><small>${s.antenna === 'external' ? 'External: what this box uses (from the factory settings).' : 'Internal.'} Takes effect from the second start.</small></div>${seg([['internal', 'Internal'], ['external', 'External']], s.antenna, 'antenna')}</div>`);
    rows.push(`<div class="arow"><div class="tx"><b>USB 3 firmware</b><small>${fw ? `From your library: ${h(fw.seed_name)}${st ? `, taken from the copy of ${h(fmtDate(st.made_utc, tz(app)))}` : ''}.` : 'Taken from the copy of the factory system made in this run.'} Without it the blue USB ports stay dead.</small></div><span class="badge ${fw ? 'ok' : 'info'}">${fw ? 'In your library' : 'From the new copy'}</span></div>`);
    rows.push(`<div class="arow"><div class="tx"><b>Factory system backup</b><small>Made by itself the first time a box is seen, and kept. Our own systems are never copied: they can be written again from a release.</small></div><span class="badge ${st ? 'ok' : 'info'}">${st ? `Kept, ${h(fmtDay(st.made_utc, tz(app)))}` : 'Made first'}</span></div>`);
  }
  if (kind === 'rk') {
    rows.push(`<div class="arow"><div class="tx"><b>Picture storage</b><small>The box's data partition. Tick only if the pictures on it are copied or not needed: they are lost.</small></div><button class="sw big ${s.formatData ? 'on' : ''}" data-act="toggle-format" aria-label="Erase pictures"><i></i></button></div>`);
  }
  rows.push(`<div class="arow"><div class="tx"><b>Time zone</b><small>From this computer.</small></div><div class="in ${errCls(app, 'timezone')}" style="width:220px"><input id="f-timezone" data-f="timezone" list="tzs" value="${h(s.timezone)}" autocomplete="off" spellcheck="false"><span class="caret">&#9662;</span></div><datalist id="tzs">${tzList().map((z) => `<option value="${h(z)}">`).join('')}</datalist></div>`);
  return `<div class="scrim"><div class="sheet"><div class="row"><b class="t">Advanced</b><span class="sp"></span><span class="small">Nothing here needs changing.</span></div>${rows.join('')}
<div class="row sfoot"><span class="sp"></span>${btn('Reset to defaults', 'advanced-reset')}${btn('Done', 'advanced-close', 'pri')}</div></div></div>`;
}

// ---------------------------------------------------------------- L06 Go (and L07b)

export function goViewOf(app: App): GoView {
  const i = app.ident!;
  const kind = boxKind(i.box) === 'rk' ? 'rk' : 'cm4';
  const list = app.library?.list;
  const lb = list?.boards.find((b) => b.board_key === i.boardKey);
  const free = app.library?.free ?? null;
  const s = app.settings;
  return goView({
    kind, ident: i, boardLabel: boardNameOnly(app), systemName: systemName(app.chosen), hostname: s.hostname, hotspotOn: s.hotspotOn, hasPassword: !!s.password, hasKey: s.sshKeys.some((k) => k.on),
    noWayLearned: app.noWay, firmware: lb?.firmware[0] ? { name: lb.firmware[0].seed_name, size: lb.firmware[0].size } : undefined,
    freeText: !i.stockBackup && free !== null ? `Space: ${gb(free)} free on ${app.library?.volume ?? 'the library drive'}, about 31 GB needed.` : undefined, now: app.now, tz: tz(app),
  });
}

export function goScreen(app: App): Frame {
  const g = goViewOf(app);
  const a = app.acks;
  const ackOn = !!a[g.ack.id];
  const items = g.items
    .map((x) => {
      const cls = x.kind === 'plan' ? 'plan' : x.kind === 'skip' ? 'skip' : 'warn';
      const mk = x.kind === 'plan' ? String(x.n ?? '') : x.kind === 'skip' ? '&ndash;' : '!';
      return `<div class="ck ${cls}"><span class="mk">${mk}</span><div class="tx">${x.kind === 'skip' ? x.title : h(x.title)}${x.small ? `<small>${h(x.small)}</small>` : ''}</div>${x.val ? `<span class="val">${h(x.val)}</span>` : ''}</div>`;
    })
    .join('');
  const red = g.red ? `<div class="redblock" style="max-width:760px"><b class="t"><span class="tri bad"></span>${h(g.red.title)}</b><p>${h(g.red.text)}</p></div>` : '';
  const ack = g.ack.red
    ? `<div class="acklist mt" style="max-width:760px"><button class="chk ${ackOn ? 'on' : ''}" data-act="ack" data-id="${g.ack.id}" style="border-color:var(--bad)"><span class="bx" ${ackOn ? 'style="background:var(--bad);border-color:var(--bad)"' : ''}>${ackOn ? '&#10003;' : ''}</span><span>${h(g.ack.text)}</span></button></div>`
    : `<div class="acklist mt" style="max-width:760px">${ackBox(g.ack.id, `${h(g.ack.text)}${g.ack.small ? `<small>${h(g.ack.small)}</small>` : ''}`, ackOn)}</div>`;
  const isRk = g.case === 'rk_flash_only' || g.case === 'rk_imported';
  const cmd = `next: skyctl-imager --json --real-usb --real-disks --elevate --library <folder> ${isRk ? 'plan' : 'flash'} ${isRk ? '<release>' : '<release> --identified <token>'} --settings <tmp>/settings.json --i-understand-disk-erased${g.case === 'no_way_back' ? ' --i-understand-no-way-back-to-factory' : ''}`;
  return {
    cur: 5, nocmd: cmd,
    body: `<h1>${h(g.title)}</h1><p class="lead">${h(g.lead)}</p>${red}<div class="checks ${g.red ? 'mt' : ''}" style="max-width:760px">${items}</div>${g.note ? `<div class="note">${h(g.note)}</div>` : ''}${ack}`,
    foot: foot(ackOn ? btn(h(g.button), 'go', 'danger') : dis(h(g.button)), back, ackOn ? '' : 'Tick the box first.'),
  };
}

// ---------------------------------------------------------------- L09 back to the factory system

export function factoryScreen(app: App): Frame {
  const i = app.ident ?? undefined;
  const st = i?.stockBackup;
  const name = boardNameOnly(app);
  const ack = !!app.acks.erase;
  const lib = app.library;
  return {
    cur: 3, flow: 'zwo',
    nocmd: 'next: skyctl-imager --json --real-usb --real-disks --elevate --library <folder> restore --board <board> --stock --identified <token> --i-understand-disk-erased',
    body: `<h1>Put the factory system back on ${h(name)}</h1><p class="lead">The box gets back exactly what it had${st ? ` on ${h(fmtDate(st.made_utc, tz(app)))}` : ''}, bit for bit.</p>
<div class="kv" style="max-width:720px"><span>Copy</span><b>the factory system, ${st ? h(fmtDateTime(st.made_utc, tz(app))) : ''} &middot; 31.3 GB <span class="badge ok">Checked ${st ? h(checkedWhen(st.last_checked_utc, app.now, tz(app))) : ''}</span></b><span>Kept in</span><b>${h(lib ? prettyPath(lib.path) : 'your library')} / ${h(name)}</b>${i?.onDisk ? `<span>On the box now</span><b>${h(onDiskWords(i.onDisk))}${i.onDisk.since_utc ? `, written ${h(fmtDay(i.onDisk.since_utc, tz(app)))}` : ''}</b>` : ''}<span>Time</span><b>about 25 minutes (write 31.3 GB, read it back)</b></div>
<div class="acklist mt" style="max-width:720px">${ackBox('erase', `Everything on the box is erased and replaced by the factory system.<small>Pictures and settings made in ${h(i?.onDisk?.class === 'ours' ? onDiskWords(i.onDisk) : 'the system')} on the box are lost. The copy stays in your library: you can install SkyCtl again any time, with no new backup.</small>`, ack)}</div>
<div class="note">This copy goes back to this board only: a factory system carries its board's own serial and licence. After it: take the short off the pads, close the case, and use the box's own app as before.</div>`,
    foot: foot(ack ? btn('Erase the box and put the factory system back', 'go-factory', 'danger') : dis('Erase the box and put the factory system back'), back, ack ? '' : 'Tick the box first.'),
  };
}

// ---------------------------------------------------------------- L10 the library

export function libraryScreen(app: App): Frame {
  const l = app.library;
  const list = l?.list;
  const sel = list?.boards.find((b) => b.board_key === l?.selected) ?? list?.boards[0];
  const vol = l?.volume ?? '';
  const boards = (list?.boards ?? [])
    .map((b) => {
      const bd = boardBadge(b);
      const nm = b.name || `${boxLabel(app, b.box)} ${shownId(b.last4)}`;
      return `<button class="brd ${sel?.board_key === b.board_key ? 'on' : ''}" data-act="lib-select" data-id="${h(b.board_key)}" style="text-align:left;color:inherit;width:100%"><b>${h(nm)}</b><small>${h(shortBox(b.box))} &middot; ${h(shownId(b.last4))}</small><span class="badge ${bd.cls}">${h(bd.text)}</span></button>`;
    })
    .join('');
  const nl = list?.not_linked ?? [];
  const nlHtml = nl.length ? `<div class="brd dim"><b>Not linked yet</b><small>${nl.length} backup${nl.length === 1 ? '' : 's'} waiting</small></div>` : '';
  let detail = '<div class="bdetail"><p class="small">No box in this library yet. Connect one and it is added here.</p></div>';
  if (sel) {
    const nm = sel.name || `${boxLabel(app, sel.box)} ${shownId(sel.last4)}`;
    const backs = sel.backups
      .slice()
      .sort((a, b) => b.made_utc.localeCompare(a.made_utc))
      .map((b) => {
        const stock = b.kind === 'stock';
        const label = stock ? (b.origin === 'imported' ? 'Factory system (imported)' : 'Factory system') : 'Not factory, not ours';
        const act = stock ? link('Put back', 'lib-putback', `data-id="${h(b.id)}" data-kind="stock"`) : link('Put back', 'lib-putback', `data-id="${h(b.id)}" data-kind="other"`);
        return `<div class="tr"><span><b>${label}</b></span><span>${h(fmtWhen(b.made_utc, tz(app)))}</span><span>${gb(b.uncompressed_size)}</span><span class="${b.checks === 'pass' ? 'okt' : ''}">${b.checks === 'pass' ? h(checkedWhen(b.last_checked_utc, app.now, tz(app))) : 'not checked'}</span><span>${act}</span></div>`;
      })
      .join('');
    const hist = (l?.history ?? [])
      .map((r) => `<div class="tr"><span>${h(r.text)}</span><span>${h(r.when)}</span><span class="okt">${r.ok ? '&#10003;' : ''}</span></div>`)
      .join('');
    const fw = sel.firmware[0];
    detail = `<div class="bdetail">
<div class="row"><b style="font-size:15px">${h(nm)}</b><span class="small">&nbsp; ${h(boxLabel(app, sel.box))} &middot; board ${h(shownId(sel.last4))}${sel.first_seen_utc ? ` &middot; first seen ${h(fmtDate(sel.first_seen_utc, tz(app)))}` : ''}</span></div>
<div class="tbl mt6"><div class="tr th"><span>Copies</span><span>Made</span><span>Size</span><span>Check</span><span></span></div>${backs || '<div class="tr"><span>No copy kept for this board.</span><span></span><span></span><span></span><span></span></div>'}</div>
<div class="tbl hist mt"><div class="tr th"><span>History</span><span>When</span><span></span></div>${hist || '<div class="tr"><span>Nothing recorded yet.</span><span></span><span></span></div>'}</div>
${fw ? `<p class="small mt6">Firmware: ${h(fw.seed_name)} (${fw.size.toLocaleString('en-US')} bytes)${fw.from_backup ? ', from the factory system backup' : ''}. A factory system goes back to this board only.</p>` : '<p class="small mt6">A factory system goes back to this board only.</p>'}
</div>`;
  }
  const sp = list;
  const checked = l?.checked ? `<span class="small ${l.checked.ok ? 'okt' : ''}" style="color:${l.checked.ok ? 'var(--ok)' : 'var(--bad)'}">${l.checked.ok ? 'Every check passed' : h(l.checked.message ?? 'A check failed')}</span>` : '';
  return {
    cur: 1, flow: 'lib',
    cmd: l ? `skyctl-imager --json --library ${l.path} library list` : undefined, nocmd: 'skyctl-imager --json --library <folder> library list   ·   library show <board>',
    body: `<div class="row"><h1>Your library</h1><span class="sp"></span><span class="small">${sp ? h(fsLabel(sp.fs.kind)) : ''}</span></div>
<div class="pickrow mt6"><div class="ic2">${folderIcon}</div><div class="tx"><b>Library folder</b><small class="mono">${h(prettyPath(l?.path ?? ''))}</small></div>${btn('Change&hellip;', 'lib-change', 'sm')}${btn('Show in Finder', 'reveal', 'sm', `data-path="${h(l?.path ?? '')}"`)}</div>
<div class="space"><div><small>Used</small><b>${gb(sp?.used ?? 0)}</b></div><div><small>Free</small><b>${l?.free !== null && l?.free !== undefined ? gb(l.free) : '&ndash;'}</b></div><div><small>Saved by keeping identical files once</small><b>${sp ? (sp.saved >= 1e9 ? gb(sp.saved) : `${Math.round(sp.saved / 1e6)} MB`) : '&ndash;'}</b></div><span class="sp"></span>${checked}${l?.busy === 'check' ? '<span class="spin"></span>' : btn('Check everything', 'lib-check', 'sm')}</div>
<div class="libgrid"><div class="boards">${boards}${nlHtml}</div>${detail}</div>`,
    sels: [['Library', vol || null], ['Boards', String(list?.boards.length ?? 0)]],
    foot: foot(btn('Connect a box', 'lib-connect', 'pri'), btn('Import a backup&hellip;', 'lib-import'), ''),
  };
}

function shortBox(id: string): string {
  return id === 'asiair-plus-cm4' ? 'CM4' : id === 'asiair-plus-rk3568' ? 'RK3568' : id;
}
function boxLabel(app: App, id: string): string {
  return app.boxes.find((b) => b.id === id)?.name ?? (id === 'asiair-plus-cm4' ? 'ASIAIR Plus (CM4)' : id === 'asiair-plus-rk3568' ? 'ASIAIR Plus' : id);
}

export function libMissingScreen(app: App): Frame {
  const l = app.library;
  const vol = l?.volume ?? 'the library drive';
  const other = l?.state === 'other';
  return {
    cur: 1, flow: 'usb', sels: [['Library', vol], ['Board', null]],
    cmd: 'skyctl-imager --json library where', ev: 'error library_missing',
    body: `<h1>Your library is not connected</h1><p class="lead">It is on the drive <b>${h(vol)}</b>. Connect that drive to go on with a box.</p>
<div class="wait bad" style="margin-top:0;max-width:720px"><span class="dot bad">!</span><div><b>${h(l?.path ?? '')} cannot be found</b><span>${l?.lastOpened ? `Last opened ${checkedWhen(new Date(l.lastOpened).toISOString(), app.now, tz(app)) === 'today' ? `today at ${h(fmtWhen(new Date(l.lastOpened).toISOString(), tz(app)).slice(-5))}` : h(fmtWhen(new Date(l.lastOpened).toISOString(), tz(app)))} on this computer.` : ''}${other ? ' A different library is at that place now.' : ''}</span></div></div>
<ol class="do mt" style="max-width:720px"><li>Plug in the drive ${h(vol)} and wait for it to appear.<small>If it asks to be repaired, let your computer do that first.</small></li><li>Press <b>Look again</b>.</li></ol>
<div class="note mt">Why it waits: the library holds each box's factory system backup and its USB 3 firmware. Without it, SkyCtl Imager cannot tell what is safe to skip. ${link('Write an SD card instead', 'goto-sd')} does not need it.</div>`,
    foot: foot(btn('Look again', 'lib-recheck', 'pri'), btn('Choose the library folder&hellip;', 'lib-choose'), ''),
  };
}

// ---------------------------------------------------------------- L11 the SD card

/** The optional backup of the card: offered only when the card holds something; on by default; one click to turn it off. */
function sdBackupRow(app: App): string {
  const p = sdBackupPlan(app);
  const d = app.disks.list.find((x) => x.id === app.disk);
  if (!d || !p.offered) return '';
  const where = p.where === 'library' ? `your library (${prettyPath(app.library?.path ?? '')})` : p.where === 'folder' ? prettyPath(p.folder ?? '') : '';
  const sub = p.where === 'none'
    ? 'No library or backup folder is chosen, so the card is not backed up. Choose a folder to keep a copy.'
    : p.on
      ? `Kept in ${h(where)}. The card is ${gb(d.size_bytes)}; the copy is compressed, about the size of what is on it. Read back and checked before anything is erased.`
      : `Off: nothing is copied. Turn it on to keep a copy in ${h(where)} before the card is erased.`;
  const toggle = p.where === 'none' ? '' : btn(p.on ? 'Turn off' : 'Turn on', 'sd-backup-toggle', 'sm');
  const folder = p.where === 'library' ? '' : btn(p.where === 'folder' ? 'Change folder&hellip;' : 'Choose a folder&hellip;', 'sd-backup-folder', 'sm');
  return `<div class="pickrow mt" data-tour="sd-backup"><div class="ic2">${folderIcon}</div><div class="tx"><b>Back up this card first${p.on ? '' : p.where === 'none' ? '' : ' (off)'}</b><small>${sub}</small></div>${folder}${toggle}</div>`;
}

export function sdcardScreen(app: App): Frame {
  const c = app.chosen;
  const sysOk = c?.state === 'ready';
  const d = app.disks.list.find((x) => x.id === app.disk);
  const s = app.settings;
  const keys = s.sshKeys.filter((k) => k.on).length;
  const nameOk = validateSettings(s, systemKind(c), true).length === 0;
  const ready = sysOk && !!d && nameOk;
  const pre = !c ? app.releases.list.find((r) => r.id === app.preselected) : undefined;
  const sysSub = pre ? (pre.downloaded ? 'in your library' : `${pre.size ? gb(pre.size) + ', ' : ''}not downloaded yet`) : !c ? 'Not chosen yet' : c.state === 'ready' ? 'ready' : c.state === 'failed' ? 'did not check' : c.state === 'downloading' ? `downloading ${Math.round((c.progress ?? 0) * 100)}%` : 'checking';
  return {
    cur: 1, flow: 'sd', libfoot: false, sels: [['Box', boxName(app) || 'Raspberry Pi 4 / 5'], ['System', sysOk ? systemLabel(app, c) : null]],
    nocmd: 'next: skyctl-imager --json --box raspberry-pi --real-disks --elevate flash <release> --disk <id> --settings <tmp>/settings.json --i-understand-disk-erased',
    overlay: app.advancedOpen ? advancedSheet(app) : '',
    body: `<h1>Write an SD card for a Raspberry Pi</h1><p class="lead">For a Raspberry Pi 4 or 5. Put the card in this computer's SD card slot or in a USB reader (or plug in a USB SSD).</p>
<div class="three">
<div class="pick ${sysOk ? 'on' : ''}"><small>System</small><b>${c && c.state !== 'failed' ? h(systemLabel(app, c)) : pre ? h(`${pre.system === 'skyctl-os' ? 'SkyCtl OS' : 'Nightbase'} ${pre.version}`) : 'Choose a system'}</b><span>${h(sysSub)}</span>${pre ? btn(pre.downloaded ? 'Use' : 'Download', 'pick-release', 'sm pri', `data-id="${h(pre.id)}"`) + ' ' : ''}${btn('Change', 'sd-system', 'sm')}</div>
<div class="pick ${d ? 'on' : ''}"><small>Card or drive</small><b>${d ? h(d.model || 'Disk') : 'Choose a card'}</b><span>${d ? `${h(d.id)} &middot; ${gb(d.size_bytes)}` : 'Not chosen yet'}</span>${btn('Change', 'sd-disk', 'sm')}</div>
<div class="pick ${nameOk && s.hostname ? 'on' : ''}"><small>Name and password</small><b>${h(s.hostname || 'Choose a name')}</b><span>${s.password ? 'password set' : 'no password'}${keys ? ' &middot; SSH key' : ''}</span>${btn('Change', 'sd-name', 'sm')}</div>
</div>
<p class="mt">${link('Advanced&hellip;', 'advanced-open')} <span class="small">${h(advancedSummary(app))}</span></p>
${sdBackupRow(app)}
${d ? `<div class="note warn mt"><span class="tri"></span>Everything on <b>${h(d.model || 'the disk')} (${gb(d.size_bytes)})</b> is erased.</div>` : ''}`,
    foot: foot(ready ? btn('Erase the card and write', 'sd-go', 'danger') : dis('Erase the card and write'), btn('Start over', 'sd-reset'), ready ? '' : 'Choose a system, a card and a name first.'),
  };
}

// ---------------------------------------------------------------- L12 import

const CHECK_TITLES: Record<string, string> = {
  size: 'Size', layout: 'Partition table and layout', stock: 'It is the factory system, not one of ours', ours: 'It is not one of our systems', fingerprint: 'It is this unit', checksums: 'Checksums', table: 'Partition table',
};

export function importScreen(app: App): Frame {
  const im = app.import;
  const r = app.run;
  const i = app.ident;
  const kind = boxKind(im.box ?? app.box);
  const label = im.boardLabel || (i ? boardNameOnly(app) : '');
  const rep = (r?.result?.report ?? null) as { checks?: { id: string; ok: boolean; detail: string }[]; backup?: string; code?: string; board_key?: string | null } | null;
  const prog = r?.phases['import'];
  const pct = prog && prog.total > 0 ? Math.round((prog.done / prog.total) * 100) : 0;
  const running = !!r && !r.result && !r.error;
  const file = im.source ? im.source.split(/[\\/]/).pop() ?? im.source : '';
  const dir = im.source ? im.source.slice(0, Math.max(0, im.source.length - file.length - 1)) : '';
  const fileRow = `<div class="pickrow" style="border-color:var(--line)"><div class="ic2">${folderIcon}</div><div class="tx"><b>${file ? h(file) : 'No file chosen yet'}</b><small>${file ? `${h(dir)}` : 'A whole-disk image (.img, .img.zst) or a folder of its partitions.'}</small></div>${running ? '' : `<button class="btn sm" data-act="import-pick-file">${file ? 'Choose another file&hellip;' : 'Choose a file&hellip;'}</button><button class="btn sm" data-act="import-pick-folder">Choose a folder&hellip;</button>`}</div>`;
  const checks = (rep?.checks ?? [])
    .map((c) => `<div class="ck ${c.ok ? '' : 'warn'}"><span class="mk">${c.ok ? '&#10003;' : '!'}</span><div class="tx">${h(CHECK_TITLES[c.id] ?? c.id)}<small>${h(c.detail)}</small></div></div>`)
    .join('');
  const run = running ? `<div class="ck run"><span class="mk"></span><div class="tx">Checking it and keeping it in your library, per partition<small>Your file stays where it is.</small></div><span class="val">${pct}%</span></div>` : '';
  let tail = '';
  if (r?.error) tail = `<div class="redblock mt" style="max-width:760px"><b class="t"><span class="tri bad"></span>${h(String(r.error.message ?? 'The import did not finish.'))}</b><p class="mono" style="color:var(--muted)">error [${h(String(r.error.code ?? ''))}]</p></div>`;
  else if (rep && !rep.board_key) tail = `<div class="note warn mt" style="max-width:760px"><span class="tri"></span>It was kept under "Not linked yet" as <span class="mono">${h(rep.backup ?? '')}</span>: it is not tied to a board.</div>`;
  else if (rep) tail = '<div class="note ok mt" style="max-width:760px">It is now this board\'s way back to the factory system.</div>';
  const canGo = !!im.source && !running && !r?.result;
  return {
    cur: 1, flow: 'lib', sels: [['Board', label || null], ['Action', 'Import a backup']],
    cmd: r ? showCommand(r.argv, app.info?.app_home) : undefined, ev: r?.result ? 'result library_import' : r?.last ? evText(r.last) : undefined, nocmd: 'next: skyctl-imager --json --box <box> --library <folder> library import <file> --board <board>',
    body: `<h1>Import a backup${label ? ` of ${h(label)}` : ''} <span class="badge info">Imported: not made by SkyCtl Imager</span></h1><p class="lead">${kind === 'rk' ? 'SkyCtl Imager cannot back this box up. If you already have a full copy of it, made by your own means, it can be checked and kept here as the way back to the factory system.' : 'A full copy of this box made by your own means or by an earlier version can be checked and kept here as the way back to the factory system.'}</p>
${fileRow}${checks || run ? `<div class="checks mt" style="max-width:760px">${checks}${run}</div>` : ''}${tail}
<div class="note mt" style="max-width:760px">We do not explain or support how such a backup is made. A restore from it rewrites only the system and data partitions; the box's start-up area is never written.</div>`,
    foot: foot(r?.result ? btn('Done', 'import-done', 'pri') : canGo ? btn('Check and keep it', 'import-go', 'pri') : dis(running ? 'Working&hellip;' : 'Check and keep it'), running ? btn('Stop', 'stop') : back, running ? 'Nothing is written to the box by an import.' : ''),
  };
}

// ---------------------------------------------------------------- error screens without a mockup

export function wrongBoardFrame(app: App, e: Ev, cur: number): Frame {
  return {
    cur, fail: cur,
    body: `<h1>This backup belongs to another box</h1><p class="lead">Nothing was written. A factory system carries its board's own serial and licence, so it can only go back to the board it was taken from. There is no way to override this.</p>
<div class="redblock"><b class="t">${h(String(e.message ?? ''))}</b><p class="mono" style="color:var(--muted)">error [${h(String(e.code ?? 'wrong_board'))}]</p></div>`,
    foot: foot(btn('Back to the library', 'lib-connect', 'pri'), back),
  };
}

export { prettySystem, historyRows, stockOf };
