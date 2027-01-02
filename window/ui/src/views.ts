// The screens. Each returns the HTML of the mockups (docs/mockups/window-2026-12-28, build.mjs),
// filled from the app's state. Event handling is by `data-act` attributes (main.ts).

import { PHONE_APPS } from './links.ts';
import type { App, DiskRow } from './state.ts';
import type { Chosen, Release } from './model.ts';
import { showCommand } from './commands.ts';
import {
  FLOWS, type Steps, type Ev, flowOf, boxKind, isCm4, etaText, failureOf, gb, mmss, groupReleases, planStates, runScreen, speed, systemKind, systemName, notFoundAdvice, HOTSPOT_URL,
} from './model.ts';
import { boardName, fmtDay, shownId } from './library.ts';
import { sdBackupPlan } from './sdbackup.ts';
import { diskKind, splitDisks, whyNot } from './disks.ts';
import { manualWinusb, wrongBoardFrame } from './libviews.ts';
import { btn, cm4Drawing, dis, h, icons, maskromDrawing, rkDrawing } from './html.ts';

export interface Frame {
  cur: number;
  fail?: number;
  body: string;
  foot: string;
  overlay?: string;
  cmd?: string; // the command that runs (or will run)
  ev?: string;
  nocmd?: string;
  /** The step column (default: from the state, `flowFor`). */
  flow?: Steps;
  /** The boxes at the top of the left column (default: `defaultSels`). */
  sels?: [string, string | null][];
  /** No library chip in the left column (the SD-card path, the first launch). */
  libfoot?: boolean;
}

/** What every screen calls the chosen system: "SkyCtl OS 0.1.0-beta.7 \u00b7 Raspberry Pi 4 / 5". Built from the release's own fields and the board's name, never the asset file name. */
export function systemLabel(app: App, sel: Chosen | undefined = app.chosen): string {
  const n = systemName(sel);
  const b = boxName(app);
  return n && b ? `${n} \u00b7 ${b}` : n;
}

/** The names of the drives under /Volumes that these paths are on, each once. */
export function driveNames(paths: string[]): string[] {
  const out: string[] = [];
  for (const p of paths) {
    const m = /^\/Volumes\/([^/]+)/.exec(p);
    if (m && !out.includes(m[1])) out.push(m[1]);
  }
  return out;
}

export function boxName(app: App): string {
  return app.boxes.find((b) => b.id === app.box)?.name ?? '';
}

/** The name a screen gives the identified board: what the person called it, else the box and the last four. */
export function boardLabel(app: App): string {
  const i = app.ident;
  if (!i) return '';
  const names = { ...app.boardNames };
  if (!i.known && app.nick.trim()) names[i.boardKey] = app.nick.trim();
  const own = names[i.boardKey] || i.nickname;
  return own ? `${own} \u00b7 ${shownId(i.last4)}` : boardName({ nickname: null, box: i.box, last4: i.last4 }, {}, i.boardKey, boxName(app) || 'Box');
}

/** The board's name alone (no id), for "Ready to write Pier box". */
export function boardNameOnly(app: App): string {
  const i = app.ident;
  if (!i) return '';
  const own = (i.known ? app.boardNames[i.boardKey] || i.nickname : app.nick.trim() || app.boardNames[i.boardKey]) || '';
  return own || `${boxName(app) || 'the box'} ${shownId(i.last4)}`;
}

/** Which step column the screen shows (docs/design/library.md 8). */
export function flowFor(app: App): Steps {
  if (app.screen === 'libsetup') return 'first';
  if (app.sd || app.box === 'raspberry-pi') return 'sd';
  if (app.run?.offer || app.run?.offerEnd) return 'usbnew';
  if (app.action === 'factory') return 'zwo';
  if (app.action === 'import' || app.screen === 'library') return 'lib';
  if (app.action === 'rescue') return 'rescue';
  if (app.action === 'backup' || app.action === 'fingerprint' || app.action === 'verify') return 'more';
  const i = app.ident;
  if (i && boxKind(i.box) === 'cm4' && !i.stockBackup && !(i.known && i.onDisk && i.onDisk.class !== 'stock') && !app.noWay) return 'usbnew';
  return 'usb';
}

export function defaultSels(app: App): [string, string | null][] {
  const lib = app.library;
  switch (app.screen) {
    case 'libsetup': return [['Library', null]];
    case 'library': return [['Library', lib?.volume ?? null], ['Boards', String(lib?.list?.boards.length ?? 0)]];
    case 'libmissing': return [['Library', lib?.volume ?? null], ['Board', null]];
    case 'connect': return [['Board', null], ['System', null]];
    default: break;
  }
  const sys = app.chosen && app.chosen.state !== 'failed' ? systemLabel(app) : null;
  if (app.sd || app.box === 'raspberry-pi') return [['Box', boxName(app) || 'Raspberry Pi 4 / 5'], ['System', sys]];
  const b = boardLabel(app) || null;
  if (app.action === 'factory') return [['Board', b], ['Action', 'Back to the factory system']];
  if (app.action === 'import') return [['Board', b], ['Action', 'Import a backup']];
  return [['Board', b], ['System', sys]];
}

const steps = (flow: Steps, cur: number, fail?: number): string =>
  FLOWS[flow]
    .map((n, i) => {
      const k = i + 1;
      const cls = fail === k ? 'fail' : k < cur ? 'done' : k === cur ? 'now' : '';
      const m = fail === k ? '!' : k < cur ? '&#10003;' : String(k);
      return `<div class="st ${cls}"><span class="m">${m}</span>${n}</div>`;
    })
    .join('');

const sel = (label: string, value: string | null): string => `<div class="sel ${value ? '' : 'empty'}"><small>${label}</small><b>${value ? h(value) : 'Not yet'}</b></div>`;

/** The small library chip at the foot of the left column: where the library is and whether it is there. */
function libChip(app: App): string {
  const l = app.library;
  if (!l) return '';
  const off = l.state !== 'ok';
  const free = l.free !== null ? ` &middot; ${gb(l.free)} free` : '';
  return `<button class="libchip" data-act="open-library" style="width:100%;text-align:left"><span class="d ${off ? 'off' : ''}"></span><span><b>Library</b>${off ? `${h(l.volume)} is not connected` : `${h(l.volume)}${free}`}</span></button>`;
}

export function shell(app: App, f: Frame): string {
  const flow = f.flow ?? flowFor(app);
  const sels = (f.sels ?? defaultSels(app)).map(([l, v]) => sel(l, v)).join('');
  const cmd = !app.showCmd
    ? ''
    : f.cmd
      ? `<div class="cmdbar"><b>Runs</b><code>${h(f.cmd)}</code>${f.ev ? `<span class="ev">${h(f.ev)}</span>` : ''}</div>`
      : `<div class="cmdbar"><b>Runs</b><code style="color:var(--faint)">${h(f.nocmd ?? 'nothing yet: this screen only collects your choice')}</code></div>`;
  const tb = app.chrome ? '<div class="tb"><div class="l"><i></i><i></i><i></i></div><div class="t">SkyCtl Imager</div></div>' : '';
  const wrapLi = (x: string): string => x.replace(/<li([^>]*)>([\s\S]*?)<\/li>/g, '<li$1><span>$2</span></li>');
  return wrapLi(`<div class="win">${tb}
<div class="ib">
<aside class="side">
<div class="brand"><img src="imager-mark.svg" alt=""><b>Sky<i>Ctl</i></b><span>Imager</span></div>
${sels}
<div class="stephd">Steps</div>
${steps(flow, f.cur, f.fail)}
<div class="foot">${f.libfoot === false ? '' : libChip(app)}<button class="cmdtoggle lnk" style="color:var(--muted);text-decoration:none" data-act="toggle-cmd"><span class="sw ${app.showCmd ? 'on' : ''}"><i></i></span>Show the commands</button>SkyCtl is independent. All trademarks belong to their owners.</div>
</aside>
<main>${f.body}</main>
</div>
${cmd}
<div class="ft">${f.foot}</div>
${f.overlay ?? ''}
</div>`);
}

export const back = btn('Back', 'back');
export const helpBtn = btn('Help', 'help', 'ghost');
/** Every run is logged; the folder opens from the error screens and from Help. */
export const logsBtn = btn('Open the logs folder', 'open-logs', 'ghost');
export const foot = (right: string, left = back, why = ''): string => `${left}<span class="sp"></span>${why ? `<p class="why">${why}</p>` : ''}${right}`;

export const link = (label: string, act: string, data = ''): string => `<button class="lnk" data-act="${act}" ${data}>${label}</button>`;

// ---------------------------------------------------------------- 3 system

export function systemScreen(app: App): Frame {
  const box = boxName(app) || 'the box';
  const rl = app.releases;
  const offline = rl.state === 'ready' && rl.errors.length > 0 && rl.list.length > 0;
  const groups = groupReleases(rl.list);
  const pre = rl.list.find((r) => r.id === app.preselected);
  const chosen = app.chosen;
  const card = (r: Release): string => {
    {
      const on = chosen?.source === 'release' ? chosen.release?.id === r.id : !chosen && app.preselected === r.id;
      const skyctl = r.system === 'skyctl-os';
      const stateBadge = on && chosen
        ? chosen.state === 'downloading'
          ? `<span class="badge run">Downloading ${Math.round((chosen.progress ?? 0) * 100)}%</span>`
          : chosen.state === 'checking'
            ? '<span class="badge run">Checking</span>'
            : chosen.state === 'ready'
              ? '<span class="badge ok">Ready</span>'
              : '<span class="badge bad">Failed</span>'
        : r.downloaded
          ? '<span class="badge ok">In the library</span>'
          : '';
      const prog = on && chosen?.state === 'downloading' ? `<span class="prog mt6" style="display:block;max-width:420px"><i style="width:${Math.round((chosen.progress ?? 0) * 100)}%"></i></span>` : '';
      const err = on && chosen?.state === 'failed' ? `<small class="err-t">${h(chosen.error ?? '')}</small>` : '';
      const small = on && chosen?.state === 'ready' ? 'downloaded and checked' : r.downloaded ? 'already in your library: no download' : r.size ? `${gb(r.size)} to download` : '';
      return `<button class="act ${on ? 'on' : ''}" data-act="select-release" data-id="${h(r.id)}"><div class="ic">${skyctl ? icons.skyctl : icons.linux}</div><div class="tx"><b>${h(r.system === 'skyctl-os' ? 'SkyCtl OS' : r.system === 'nightbase' ? 'Nightbase' : r.title)} ${h(r.version)} ${stateBadge}${r.prerelease ? ' <span class="badge">Beta</span>' : ''}</b><span>${
        skyctl ? 'The imaging server: open it from a phone or laptop at http://&lt;name&gt;.local.' : "The plain base: Debian, the box's drivers, SSH. For people who bring their own software."
      }</span><small>${small}</small>${prog}${err}</div><span class="radio ${on ? 'on' : ''}"></span></button>`;
    }
  };
  const cards = groups
    .map((g) => {
      const open = offline || app.olderOpen.includes(g.system);
      const shown = open ? g.releases : g.releases.slice(0, 1);
      const older = g.releases.length - 1;
      const tog = older > 0 && !offline ? `<p class="small mt6">${link(open ? 'Hide older versions' : `Older versions (${older})`, 'show-all', `data-id="${h(g.system)}"`)}</p>` : '';
      return `<h2 class="grp">${h(g.title)}</h2><div class="acts">${shown.map(card).join('')}</div>${tog}`;
    })
    .join('');
  const fileOn = chosen?.source === 'file';
  const fileTitle = fileOn && chosen && chosen.state !== 'checking' && chosen.state !== 'failed' ? `${h(chosen.title ?? 'Bundle')} ${h(chosen.version ?? '')}` : '';
  const fileSmall = fileOn && chosen ? (chosen.state === 'failed' ? `<small class="err-t">${h(chosen.error ?? '')}</small>` : `<small>${h(chosen.path ?? '')}${chosen.state === 'checking' ? ' &middot; checking&hellip;' : ' &middot; checks match &middot; ' + (systemKind(chosen) === 'skyctl' ? 'SkyCtl OS (kind: skyctl)' : 'Nightbase only (kind: base)')}</small>`) : '';
  const fileRow = fileOn ? `<div class="note mt"><b>${fileTitle || 'A file'}</b> ${chosen?.state === 'ready' ? '<span class="badge ok">Checked</span>' : ''}${fileSmall ? '<br>' + fileSmall : ''}</div>` : '';
  let status = '';
  if (rl.state === 'loading') status = '<div class="note mt"><span class="spin" style="display:inline-block;width:12px;height:12px;border-radius:50%;border:2px solid var(--line);border-top-color:var(--accent);vertical-align:-2px;margin-right:6px"></span>Looking for published releases&hellip;</div>';
  else if (rl.state === 'ready' && rl.list.length === 0) status = `<div class="note warn mt"><span class="tri"></span>No release is published for ${h(box)} yet. Use a file you have downloaded or built.</div>`;
  const offlineNote = offline ? '<div class="note warn mt"><span class="tri"></span>You are offline: GitHub cannot be reached, so these are the versions already in your library.</div>' : '';
  const errs = (offline ? [] : rl.errors).map((e) => `<div class="note warn mt"><span class="tri"></span>Could not list the ${e.system === 'skyctl-os' ? 'SkyCtl OS' : 'Nightbase'} releases: ${h(e.message)}</div>`).join('');
  const more = `<p class="small mt">${link('Use a file&hellip;', 'choose-file')} &middot; ${link('Use a folder&hellip;', 'choose-folder')}<br>`;
  const ready = chosen?.state === 'ready';
  const act = pre && !chosen
    ? pre.downloaded
      ? btn('Use', 'pick-release', 'pri', `data-id="${h(pre.id)}"`)
      : btn(`Download${pre.size ? ' (' + gb(pre.size) + ')' : ''}`, 'pick-release', 'pri', `data-id="${h(pre.id)}"`)
    : chosen?.state === 'failed' && chosen.release
      ? btn('Try again', 'pick-release', 'pri', `data-id="${h(chosen.release.id)}"`)
      : null;
  const wait = chosen && (chosen.state === 'downloading' || chosen.state === 'checking');
  return {
    cur: 3,
    cmd: `skyctl-imager --json --box ${app.box} releases   ·   skyctl-imager --json --box ${app.box} download <id>   ·   skyctl-imager --json --box ${app.box} plan --offline <bundle>`,
    ev: chosen?.state === 'downloading' ? `progress download ${Math.round((chosen.progress ?? 0) * 100)}%` : rl.state === 'ready' ? `result: releases (${rl.list.length})` : '',
    body: `<h1>Which system?</h1><p class="lead">Both run on Nightbase, the plain Debian base for this box. SkyCtl OS adds the imaging server.</p>
${cards}${fileRow}${status}${errs}${offlineNote}
${more}Each is checked against its release's SHA-256, taken from the release page over HTTPS; ${app.signing === 'signed' ? 'the signature on its manifest is checked too, and an unsigned or wrongly signed release is refused.' : 'this build of the Imager has no signing key yet, so releases are not signature-checked.'}</p>`,
    foot: foot(ready ? btn('Next', 'next', 'pri') : act ?? dis('Next'), back, ready ? '' : wait ? 'Waits for the download and its check.' : pre && !chosen ? (pre.downloaded ? 'Use the copy in your library, or choose another.' : 'Nothing is downloaded until you press Download.') : 'Choose a system first.'),
  };
}

// ---------------------------------------------------------------- 5 confirm and friends

function summary(app: App): string {
  const s = app.settings;
  const keys = s.sshKeys.filter((k) => k.on).length;
  return `${h(s.hostname)} &middot; ${h(s.timezone)} &middot; astro (${s.password ? 'password' : 'no password'}${keys ? ` and ${keys} key${keys > 1 ? 's' : ''}` : ''}) &middot; hotspot ${s.hotspotOn ? `${h(s.hotspotName)}, ${s.band === 'a' ? '5' : '2.4'} GHz, ${h(s.country)}` : 'off'}${s.homeOn ? ` &middot; home Wi-Fi ${h(s.homeName)}` : ''}`;
}

export const ackBox = (id: string, text: string, on: boolean): string => `<button class="chk ${on ? 'on' : ''}" data-act="ack" data-id="${id}"><span class="bx">${on ? '&#10003;' : ''}</span><span>${text}</span></button>`;

function sdBackupSummary(app: App): string {
  const p = sdBackupPlan(app);
  return p.on ? 'The card is copied first, then erased' : 'None: the card is erased as it is';
}

export function confirmScreen(app: App): Frame {
  const a = app.acks;
  const sysName = h(systemLabel(app));
  if (app.action === 'verify') {
    const d = app.disks.list.find((x) => x.id === app.disk);
    return {
      cur: 2,
      nocmd: 'next: skyctl-imager --json --box raspberry-pi --real-disks --elevate verify <system> --disk <id> --settings <tmp>/settings.json',
      body: `<h1>Check this disk against the system</h1><p class="lead">The disk is read back and compared with the system and your settings, byte by byte, then ejected. <b>Nothing is written.</b></p>
<div class="kv"><span>System</span><b>${sysName}</b><span>Disk</span><b>${h(d?.model ?? '')} <span class="mono">${h(app.disk ?? '')}</span> &middot; ${gb(d?.size_bytes ?? 0)}</b><span>Your settings</span><b>${summary(app)}</b></div>`,
      foot: foot(btn('Check the disk', 'start-run', 'pri'), back),
    };
  }
  const d = app.disks.list.find((x) => x.id === app.disk);
  const ok = !!a.disk_erased;
  return {
    cur: 2,
    nocmd: 'next: skyctl-imager --json --box raspberry-pi --real-disks --elevate flash <release> --disk <id> --settings <tmp>/settings.json --i-understand-disk-erased',
    body: `<h1>Erase this card and write the system</h1><p class="lead">One run, about 15 minutes. Read this before you go on.</p>
<div class="kv"><span>System</span><b>${sysName}, checked</b><span>Disk</span><b>${h(d?.model ?? '')} <span class="mono">${h(app.disk ?? '')}</span> &middot; ${gb(d?.size_bytes ?? 0)}</b><span>Your settings</span><b>${summary(app)}</b>${app.sd ? `<span>Backup</span><b>${sdBackupSummary(app)}</b>` : ''}</div>
<div class="acklist mt">${ackBox('disk_erased', 'Everything on this disk is erased and replaced by the new system.', ok)}</div>`,
    foot: foot(ok ? btn('Erase and write', 'start-run', 'danger') : dis('Erase and write'), back, ok ? '' : 'Tick the box first.'),
  };
}

export function prepareScreen(app: App): Frame {
  const cmd = app.action === 'backup' ? 'backup --library <folder>' : app.action === 'verify' ? 'verify --on-disk' : 'flash';
  return {
    cur: 3,
    nocmd: `next: skyctl-imager --json --box asiair-plus-cm4 --real-usb --real-disks --elevate ${cmd} ...`,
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
    foot: foot(btn('Look for the box', 'start-run', 'pri')),
  };
}

export function dlmodeScreen(app: App): Frame {
  const running = !!app.run && !app.run.error && !app.run.result;
  return {
    cur: 1,
    cmd: app.run ? showCommand(app.run.argv, app.info?.app_home) : undefined,
    nocmd: 'next: skyctl-imager --json --box asiair-plus-rk3568 --real-usb plan <release> --settings <tmp>/settings.json',
    ev: app.run?.prompt ? `prompt ${app.run.prompt}` : '',
    body: `<h1>Put the box in download mode</h1><p class="lead">The case stays closed. The reset button only chooses how the box starts; nothing is changed by it.</p>
<div class="two"><div class="pic">${rkDrawing()}</div>
<div class="ins"><ol class="do">
<li class="${running ? 'ok' : ''}">Unplug the box's 12 V power.</li>
<li class="${running ? 'cur' : ''}">Hold the <b>reset</b> button (a pin or a paper clip).</li>
<li>Keep holding, plug the USB-C cable into this computer, then the power.</li>
<li>Release the button after 3 seconds.</li>
</ol>
<div class="note">Then this tool reads the box's partition table and checks every write it would make against it. <b>Nothing is written yet.</b></div>
${running ? `<div class="wait"><span class="spin"></span><div><b>Waiting for the box in download mode&hellip;</b><span>Up to 2 minutes. A box in Maskrom is refused here (that is the rescue's).</span></div><span class="sp"></span>${btn('Stop', 'stop', 'sm')}</div>` : ''}
</div></div>`,
    foot: running ? foot(dis('Next'), back, 'Goes on by itself when the box is found and the dry run passes.') : foot(btn(app.action === 'fingerprint' ? 'Keep the fingerprint' : 'Look for the box', 'start-run', 'pri')),
  };
}

export function nowayScreen(app: App): Frame {
  const a = app.acks;
  const ok = !!a.no_backup && !!a.revert_via_zwo && !!a.pictures_erased && app.typed.trim().toLowerCase() === 'i understand';
  return {
    cur: 5,
    nocmd: 'next: skyctl-imager --json --box asiair-plus-rk3568 --real-usb flash <release> --settings <tmp>/settings.json --i-understand-no-way-back',
    body: `<h1>There is no way back with this tool</h1><p class="lead">The dry run passed: every write fits the box's partition table. Before the first write, read and accept all three.</p>
<div class="redblock"><b class="t"><span class="tri bad"></span>The factory system cannot be put back by SkyCtl Imager</b><p>This box cannot be backed up over its download mode, and your library has no backup of it that you imported. Without a backup there is no way back to the factory system.</p></div>
<div class="acklist mt">
${ackBox('no_backup', 'No backup of the box\'s own system is made. This tool cannot put it back.', !!a.no_backup)}
${ackBox('revert_via_zwo', 'Without a backup there is no way back to the factory system.', !!a.revert_via_zwo)}
${ackBox('pictures_erased', 'The picture partition (Data storage) is erased.', !!a.pictures_erased)}
</div>
<div class="form mt" style="grid-template-columns:1fr"><div><span class="lbl">Type "I understand"</span><div class="in" style="max-width:320px"><input id="f-typed" data-f="typed" value="${h(app.typed)}" placeholder="I understand" autocomplete="off" spellcheck="false"></div></div></div>
<div class="note">First, the unit's <b>fingerprint</b> (its first 32 MiB) is kept in your library. It is not a backup; it is the only thing that can rebuild the start of THIS box if a write goes badly wrong.</div>`,
    foot: foot(ok ? btn('Write, no way back', 'start-run', 'danger') : dis('Write, no way back'), back, ok ? '' : 'Tick all three and type "I understand" first.'),
  };
}

export function disksScreen(app: App): Frame {
  const d = app.disks;
  const { offered, hidden } = splitDisks(d.list);
  const row = (x: DiskRow): string => {
    const on = app.disk === x.id;
    const inner = `<span class="radio ${on ? 'on' : ''}" style="margin-top:2px"></span><div class="tx"><b>${h(x.model || 'Disk')}</b> <span class="mono">${h(x.id)}</span><small>${h(diskKind(x))}${x.volumes.length ? ' &middot; volume "' + h(x.volumes.join('", "')) + '" mounted (it will be unmounted)' : ''}</small></div><span class="sz">${gb(x.size_bytes)}</span>`;
    return `<button class="dk ${on ? 'on' : ''}" data-act="pick-disk" data-id="${h(x.id)}">${inner}</button>`;
  };
  const off = (x: DiskRow): string => `<div class="dk off"><span class="radio" style="margin-top:2px;border-style:dashed"></span><div class="tx"><b>${h(x.model || 'Disk')}</b> <span class="mono">${h(x.id)}</span><small class="no">${h(whyNot(x, d.min, d.max, d.minLabel))}</small></div><span class="sz">${gb(x.size_bytes)}</span></div>`;
  const fold = hidden.length
    ? `<div class="disks-fold mt6"><button class="lnk" data-act="disks-fold" aria-expanded="${app.disksFold}">${app.disksFold ? '&#9662;' : '&#9656;'} Not offered (${hidden.length})</button>${app.disksFold ? `<div class="disks mt6">${hidden.map(off).join('')}</div>` : ''}</div>`
    : '';
  const status = d.state === 'loading' ? '<p class="small mt">Reading the disks&hellip;</p>' : d.error ? `<div class="note warn mt"><span class="tri"></span>${h(d.error)}</div>` : d.list.length === 0 && d.state === 'ready' ? '<div class="note warn mt"><span class="tri"></span>No disk found. Plug in the card or drive and look again.</div>' : offered.length === 0 && d.state === 'ready' ? '<div class="note warn mt"><span class="tri"></span>No card or drive can be chosen yet. Put in the card (in this computer&rsquo;s SD card slot or a USB reader) or plug in the USB SSD and look again; open the list below to see why each disk is not offered.</div>' : '';
  return {
    cur: 1,
    cmd: 'skyctl-imager --json --box raspberry-pi --real-disks disks',
    ev: d.state === 'ready' ? `result: disks (${d.list.length})` : '',
    body: `<h1>Which card or drive?</h1><p class="lead">Put the SD card in this computer's SD card slot or in a USB reader, or plug in the USB SSD. Everything on the one you choose is erased.</p>
${offered.length ? `<div class="disks">${offered.map(row).join('')}</div>` : ''}${status}${fold}
<div class="row mt">${btn('Look again', 'refresh-disks', 'sm')}<span class="small">The list is read again just before writing: if the disk changed, nothing is written.</span></div>`,
    foot: foot(app.disk ? btn('Next', 'next', 'pri') : dis('Next'), back, app.disk ? '' : 'Choose a disk first. There is no default.'),
  };
}

export function rescueFpScreen(app: App): Frame {
  const rows = app.fingerprints.map((f) => {
    const on = app.folder === f.path;
    return `<button class="dk ${on ? 'on' : ''}" data-act="pick-folder-row" data-id="${h(f.path)}"><span class="radio ${on ? 'on' : ''}" style="margin-top:2px"></span><div class="tx"><b>${h(f.name)}</b><small>${new Date(f.modified * 1000).toLocaleString()}</small></div>${on && app.folderOk?.ok ? '<span class="badge ok">Matches its checksum</span>' : ''}</button>`;
  }).join('');
  const ok = app.folderOk;
  return {
    cur: 2,
    cmd: 'skyctl-imager --json verify <fingerprint folder>  ·  skyctl-imager --json rescue-loader',
    body: `<h1>This box's own fingerprint</h1><p class="lead">The rescue writes back the start of THIS box from the fingerprint taken before its first install. Nothing else can rebuild it.</p>
<div class="disks">${rows || '<div class="dk"><div class="tx"><b>No fingerprint found</b><small>in Documents/SkyCtl Imager/Fingerprints</small></div></div>'}
<button class="dk" data-act="choose-fp-folder"><span class="radio" style="margin-top:2px"></span><div class="tx"><b>Another folder&hellip;</b><small>A copy you kept elsewhere (another drive, a cloud folder)</small></div></button></div>
${ok?.checking ? '<div class="note mt">Checking the fingerprint and the loader&hellip;</div>' : ok ? `<div class="note ${ok.ok ? '' : 'bad'} mt">${h(ok.message)}</div>` : ''}
<div class="note warn"><span class="tri"></span>No fingerprint of this box? Then the rescue cannot help and <b>we know of no other way to repair it</b>. A fingerprint of another unit is refused once the box answers.</div>`,
    foot: foot(ok?.ok ? btn('Next', 'next', 'pri') : dis('Next'), back, ok?.ok ? '' : 'Choose a fingerprint that checks.'),
  };
}

export function ackRescueScreen(app: App): Frame {
  const a = app.acks;
  const running = !!app.run && !app.run.error && !app.run.result;
  const ok = !!a.r1 && !!a.r2 && !!a.r3;
  return {
    cur: 3,
    cmd: app.run ? showCommand(app.run.argv, app.info?.app_home) : undefined,
    nocmd: 'next: skyctl-imager --json --box asiair-plus-rk3568 --real-usb rescue --fingerprint <folder> --i-understand-rescue',
    body: `<h1>Put the box in Maskrom</h1><p class="lead">Only for a box that no longer starts. This tool never puts the box in Maskrom itself.</p>
<div class="two"><div class="pic">${maskromDrawing()}</div><div class="ins">
<div class="acklist">
${ackBox('r1', "This box does not start any more, and the reset button no longer gives download mode.", !!a.r1)}
${ackBox('r2', "I opened the case myself and shorted the eMMC's clock line to ground (see the guide).", !!a.r2)}
${ackBox('r3', "Only this unit's start-up area, boot loader and boot flags are written back from its own fingerprint.", !!a.r3)}
</div>
${running ? `<div class="wait"><span class="spin"></span><div><b>Waiting for the box in Maskrom&hellip;</b><span>Take the short off once this tool sees the box.</span></div><span class="sp"></span>${btn('Stop', 'stop', 'sm')}</div>` : ''}
</div></div>`,
    foot: running ? foot(dis('Rescue'), back, '') : foot(ok ? btn('Rescue', 'start-run', 'danger') : dis('Rescue'), back, ok ? '' : 'Tick all three first.'),
  };
}

// ---------------------------------------------------------------- the run's screens

const phaseRow = (state: 'done' | 'now' | 'todo', n: number, name: string, small: string, right: string, pw: string): string =>
  `<div class="ph ${state === 'todo' ? '' : state}"><span class="mk">${state === 'done' ? '&#10003;' : n}</span><div class="n">${name}${small ? `<small>${small}</small>` : ''}</div><span class="s">${right}</span><span class="pw">${pw}</span></div>`;

const dur = (a?: number, b?: number): string => (a !== undefined && b !== undefined && b >= a ? mmss((b - a) / 1000) : '');
const bar = (frac: number, ok = false): string => `<span class="prog ${ok ? 'ok' : ''}"><i style="width:${Math.round(Math.max(0, Math.min(1, frac)) * 100)}%"></i></span>`;
const fracOf = (p?: { done: number; total: number }): number => (p && p.total > 0 ? p.done / p.total : 0);

/** Windows notices about the disk during the box's boot and the write (the partitions it cannot read, "format it?"). */
export const windowsDiskNote = `<div class="note mt"><span class="tri"></span>Windows will show notices about the disk and may offer to format it (&ldquo;You need to format the disk&rdquo;): press <b>Cancel</b>, and close any File Explorer window that shows it. Nothing is lost: the Linux partitions are only unreadable to Windows.</div>`;

export function runFrame(app: App, env: { backups: string }): Frame {
  let f = runFrameInner(app, env);
  // This image cannot take the Wi-Fi country without a hotspot: said in the window, not only in the log.
  for (const code of ['country_needs_hotspot', 'home_wifi_unsupported']) {
    const cw = app.run?.warnings.find((w) => w.code === code);
    if (cw) f = { ...f, body: f.body + `<div class="note warn mt"><span class="tri"></span>${h(cw.message)}</div>` };
  }
  if (app.info?.os === 'windows' && app.run && !app.run.error && flowOf(app.box, app.action) !== 'rk') return { ...f, body: f.body + windowsDiskNote };
  return f;
}

function runFrameInner(app: App, env: { backups: string }): Frame {
  const r = app.run;
  if (!r) return { cur: 1, body: '', foot: '' };
  void env;
  const flow = flowOf(app.box, app.action);
  const scr = runScreen(r);
  const now = app.now;
  const cmd = showCommand(r.argv, app.info?.app_home);
  const ev = r.last ? evText(r.last) : '';
  const sf = flowFor(app);
  const stepFor = (kind: string): number => {
    if (sf === 'rescue') return { waiting: 2, elevation: 2, backup: 3, gate: 3, write: 4, readback: 4, done: 5, working: 3, fail: 2, rescue: 4 }[kind] ?? 3;
    if (sf === 'sd') return { waiting: 2, elevation: 2, backup: 2, gate: 2, write: 2, readback: 2, done: 3, working: 2, fail: 2, rescue: 2 }[kind] ?? 2;
    if (sf === 'zwo') return { waiting: 4, elevation: 4, backup: 4, gate: 4, write: 4, readback: 4, done: 5, working: 4, fail: 4, rescue: 4 }[kind] ?? 4;
    if (sf === 'more') return { waiting: 3, elevation: 3, backup: 3, gate: 3, write: 3, readback: 3, done: 4, working: 3, fail: 3, rescue: 3 }[kind] ?? 3;
    if (sf === 'lib' || sf === 'first') return 1;
    const nb = sf === 'usbnew' ? 1 : 0;
    return { waiting: 5, elevation: 5, backup: 6, gate: 6, write: 6 + nb, readback: 6 + nb, done: 7 + nb, working: 6 + nb, fail: 6 + nb, rescue: 6 + nb }[kind] ?? 5 + nb;
  };
  const base = { cmd, ev };
  if (scr === 'bootfiles') return bootFilesFrame(app, base, stepFor('waiting'));
  if (scr === 'verify') return verifyFrame(app, base, stepFor('working'));
  if (scr === 'fail') return failFrame(app, base, stepFor);
  if (scr === 'done') return doneFrame(app, base, stepFor('done'));
  const cur = stepFor(scr);
  const stopBtn = btn('Stop', 'stop');
  switch (scr) {
    case 'elevation': {
      // One stable screen while the computer's own prompt is up: no drawing, no search checks that blink.
      const win = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);
      const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.userAgent);
      const who = win ? 'Windows is asking' : mac ? 'your Mac is asking for your password' : 'your computer is asking for your password';
      return {
        cur, ...base,
        ev: "waiting for the system's permission",
        body: `<h1>Waiting for your permission</h1><p class="lead">Waiting for your permission: ${who} to write to the box.</p>
<div class="wait"><span class="spin"></span><div><b>Waiting for the prompt&hellip;</b><span>The prompt is your computer's own: SkyCtl Imager never sees your password and never keeps it. It is asked once for this run, only for this disk.</span></div><span class="sp"></span>${btn('Stop', 'stop', 'sm')}</div>
<p class="small mt">Cancel the prompt: nothing is read or written, and you can try again.</p>`,
        foot: foot(dis('Next'), dis('Back'), 'Goes on by itself once you have answered.'),
      };
    }
    case 'waiting': {
      const t = (c: string): string => (c in r.stages ? mmss(r.stages[c]) : '');
      const seen = 'rpiboot_rom_seen' in r.stages;
      const served = 'rpiboot_files_served' in r.stages;
      const disk = 'rpiboot_disk_seen' in r.stages || 'disk_selected' in r.stages;
      const mac = r.warnings.some((w) => w.code === 'macos_unreadable_dialog');
      const checks =
        flow === 'cm4'
          ? `<div class="checks">
<div class="ck ${seen ? '' : 'run'}"><span class="mk">${seen ? '&#10003;' : ''}</span><div class="tx">Module seen on USB (first time)<small>Its ROM asked for the first boot file; it was sent.</small></div><span class="val">${t('rpiboot_rom_seen')}</span></div>
<div class="ck ${served ? '' : seen ? 'run' : 'todo'}"><span class="mk">${served ? '&#10003;' : seen ? '' : '2'}</span><div class="tx">Boot files served<small>Raspberry Pi's mass-storage loader, checked by SHA-256.</small></div><span class="val">${t('rpiboot_files_served')}</span></div>
<div class="ck ${disk ? '' : served ? 'run' : 'todo'}"><span class="mk">${disk ? '&#10003;' : served ? '' : '3'}</span><div class="tx">Waiting for the module's disk (second time)<small>It appears as "mmcblk0 Media" on a Mac, "RPi-MSD" on Linux.</small></div><span class="val">${t('rpiboot_disk_seen')}</span></div>
<div class="ck ${r.elevate === 'granted' ? '' : r.elevate === 'asking' ? 'run' : 'todo'}"><span class="mk">${r.elevate === 'granted' ? '&#10003;' : r.elevate === 'asking' ? '' : '4'}</span><div class="tx">Ask for the right to read and write that disk<small>Your computer asks you, once for this whole run.</small></div></div>
</div>
<div class="note warn"><span class="tri"></span><b>On a Mac</b>: if "The disk you inserted was not readable" appears, press <b>Ignore</b>, never Initialize. The BOOT and ASIAIR volumes may also appear on the desktop: leave them; they are unmounted before anything is read.${mac ? ' <b>That message was reported just now.</b>' : ''}</div>`
          : `<div class="note">${h(r.prompts.at(-1)?.message ?? 'Looking for the box and the disk.')}</div>`;
      return {
        cur, ...base,
        ev,
        body: `<h1>Looking for the box</h1><p class="lead">The module starts in two steps; the computer sees it twice. This takes up to a minute.</p>
<div class="two"><div class="pic">${cm4Drawing(disk ? 'found' : 'wait')}</div>
<div class="ins">${checks}
<div class="wait"><span class="spin"></span><div><b>Waiting for the module&hellip;</b><span>${r.wait ? `${mmss(r.wait.elapsed + Math.floor((app.now - r.wait.at) / 1000))} of up to ${mmss(r.wait.limit)}` : 'Nothing after 2 minutes: we will say what to check.'}</span></div><span class="sp"></span>${btn('Stop', 'stop', 'sm')}</div>
${planPanel(app)}
</div></div>`,
        foot: foot(dis('Next'), dis('Back'), 'Goes on by itself when the module is found.'),
      };
    }
    case 'offer': {
      const o = r.offer!;
      const dc = r.diskClass;
      const factoryChanged = o.code === 'factory_changed_backup';
      const found = dc?.message ? h(dc.message) : factoryChanged ? 'The factory system, but not the copy your library keeps' : 'Something that is neither the factory system nor one of ours';
      const st = app.ident?.stockBackup;
      return {
        cur: stepFor('backup'), ...base,
        ev: `prompt ${o.code} (${o.seconds} s)`,
        body: `<h1>${factoryChanged ? 'The factory system changed' : 'This box holds something we do not know'}</h1><p class="lead">${factoryChanged ? 'It is the factory system, but not the copy your library keeps. A fresh copy is made first, so that the way back is what is on the box now.' : 'It is not the factory system as it came, and not one of our releases. We cannot write it again for you later, so a copy is made first.'}</p>
<div class="kv" style="max-width:720px"><span>Found</span><b>${found}</b><span>The copy</span><b>about 31 GB, kept in your library as "${factoryChanged ? 'The factory system, changed' : 'Not factory, not ours'}" &middot; about 15 min</b></div>
${st ? `<div class="note">The factory system backup for this board is still in your library (${h(fmtDay(st.made_utc, app.settings.timezone || undefined))}). This copy is only of what is on it now.</div>` : ''}
<div class="wait mt"><span class="spin"></span><div><b>Copying starts in ${o.left} second${o.left === 1 ? '' : 's'}</b><span>Skip it only if you are sure nothing on the box is worth keeping.</span></div><span class="sp"></span>${btn('Skip the copy', 'skip-backup', 'sm')}${btn('Stop', 'stop', 'sm')}</div>`,
        foot: foot(dis('Next'), dis('Back'), 'Nothing has been erased.'),
      };
    }
    case 'backup': {
      const bk = r.phases['backup'];
      const vb = r.phases['verify_backup'];
      const doing = r.phase === 'backup' ? bk : vb;
      const bps = doing ? speed(doing, now) : 0;
      const remain = doing ? doing.total - doing.done : 0;
      const bkDone = !!bk && bk.endedAt !== undefined;
      const total = bk?.total ?? 0;
      const folder = (r.log.find((e) => e.event === 'info' && e.code === 'backup_started')?.folder as string | undefined) ?? app.lastBackup ?? '';
      if (flow === 'pi') {
        const bkCard = `<h1>Backing up the card first</h1><p class="lead">A copy of the card, compressed, then read back and checked. <b>Nothing is erased until it passes.</b> Stop now and the card stays exactly as it is.</p>
<div class="nums"><div><small>${r.phase === 'backup' ? 'Read' : 'Checked'}</small><span class="big">${gb(doing?.done ?? 0)}</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">${gb(doing?.total ?? 0)}</b></div><div><small>Speed</small><b>${bps ? Math.round(bps / 1e6) + ' MB/s' : '&hellip;'}</b></div><div><small>Time left in this phase</small><b>${etaText(remain, bps)}</b></div></div>
<div class="prog"><i style="width:${Math.round(fracOf(doing) * 100)}%"></i></div>
<div class="phases mt">
${phaseRow(bkDone ? 'done' : 'now', 1, 'Read the whole card', 'into the backup, per partition', `${gb(bk?.done ?? 0)} / ${gb(bk?.total ?? 0)}`, bar(fracOf(bk), bkDone))}
${phaseRow(vb ? 'now' : 'todo', 2, 'Read the backup back', 'SHA-256 of the file and of the card\'s bytes', vb ? `${gb(vb.done)} / ${gb(vb.total)}` : 'a few minutes', vb ? bar(fracOf(vb)) : '')}
</div>`;
        return { cur, ...base, body: bkCard, foot: foot(stopBtn, dis('Back'), 'Stop: the card is untouched; the partial backup is deleted.') };
      }
      return {
        cur, ...base,
        body: `<h1>${r.diskClass && r.diskClass.class !== 'stock' ? 'Backing up what is on the box' : 'Backing up the factory system'}</h1><p class="lead">A full copy of the module's ${gb(total || 31.3e9)} disk into your library, read back and checked. Nothing is written to the box until the backup passes its check.</p>
<div class="nums"><div><small>${r.phase === 'backup' ? 'Read' : 'Checked'}</small><span class="big">${gb(doing?.done ?? 0)}</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">${gb(doing?.total ?? 0)}</b></div><div><small>Speed</small><b>${bps ? Math.round(bps / 1e6) + ' MB/s' : '&hellip;'}</b></div><div><small>Time left in this phase</small><b>${etaText(remain, bps)}</b></div></div>
<div class="prog"><i style="width:${Math.round(fracOf(doing) * 100)}%"></i></div>
<div class="phases mt">
${phaseRow(bkDone ? 'done' : 'now', 1, 'Read the whole disk', 'into your library, per partition', `${gb(bk?.done ?? 0)} / ${gb(bk?.total ?? 0)}`, bar(fracOf(bk), bkDone))}
${phaseRow(vb ? 'now' : 'todo', 2, 'Read the backup back', 'SHA-256 of the file and of the disk\'s bytes', vb ? `${gb(vb.done)} / ${gb(vb.total)}` : 'about 3 min', vb ? bar(fracOf(vb)) : '')}
${phaseRow('todo', 3, 'Check it meets expectations', 'this unit, readable, the factory system, firmware found', 'under a minute', '')}
</div>
<p class="small mt" style="color:var(--muted)">Next: Write (step ${cur + 1}). Nothing is written until the backup passes its check.</p>
<div class="note">Saved in your library${folder ? ` (<span class="mono">${h(folder)}</span>)` : ''}. The board is USB 2: this is normal. Keep this computer awake and the cable still.</div>`,
        foot: foot(stopBtn, dis('Back'), 'Stop: the box is untouched; the partial backup is deleted.'),
      };
    }
    case 'gate': {
      const g = r.gate!;
      const left = r.pause;
      const ck = g.checks.map((c) => `<div class="ck"><span class="mk">&#10003;</span><div class="tx">${h(c.message)}</div></div>`).join('');
      return {
        cur, ...base,
        body: `<h1>The backup meets expectations</h1><p class="lead">It is a whole, readable copy of the factory system on this unit: your way back. Nothing has been erased yet.</p>
<div class="checks">${ck}</div>
<div class="wait"><span class="spin"></span><div><b>${left !== undefined && !r.gatePassed ? `Erasing and writing in ${left} s&hellip;` : 'Starting the write&hellip;'}</b><span>Stop now and the box stays exactly as it is, with the backup kept.</span></div><span class="sp"></span>${btn('Stop before writing', 'stop', 'sm')}</div>`,
        foot: foot(dis('Next'), dis('Back'), 'Goes on by itself.'),
      };
    }
    case 'write':
    case 'readback': {
      const wr = r.phases['write'];
      const rb = r.phases['read_back'];
      const cur2 = scr === 'write' ? wr : rb;
      const bps = cur2 ? speed(cur2, now) : 0;
      const remain = cur2 ? cur2.total - cur2.done : 0;
      const hasBackup = !!r.phases['backup'] || r.argv.includes('--backup-to') || r.argv.includes('--backup-card');
      const donePh = hasBackup && flow === 'pi'
        ? phaseRow('done', 1, 'Back up the card and read it back', `${gb(r.phases['backup']?.total ?? 0)}, kept`, dur(r.phases['backup']?.startedAt, r.phases['verify_backup']?.endedAt), '')
        : hasBackup
        ? `${phaseRow('done', 1, 'Back up and read back', `${gb(r.phases['backup']?.total ?? 0)}, kept`, dur(r.phases['backup']?.startedAt, r.phases['verify_backup']?.endedAt), '')}${phaseRow('done', 2, 'Check it meets expectations', 'all checks passed', dur(r.phases['verify_backup']?.endedAt, r.phases['write']?.startedAt), '')}`
        : '';
      const o = hasBackup ? (flow === 'pi' ? 1 : 2) : 0;
      return {
        cur, ...base,
        body: `<h1>${scr === 'write' ? 'Writing the new system' : 'Checking what was written'}</h1><p class="lead">${scr === 'write' ? 'Do not unplug the cable or the power. If it stops anyway, your backup is safe and you can write again.' : 'Every byte is read back from the box and compared with what was sent.'}</p>
<div class="nums"><div><small>${scr === 'write' ? 'Written' : 'Compared'}</small><span class="big">${gb(cur2?.done ?? 0)}</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">${gb(cur2?.total ?? 0)}</b></div><div><small>Speed</small><b>${bps ? Math.round(bps / 1e6) + ' MB/s' : '&hellip;'}</b></div><div><small>Time left</small><b>${etaText(remain, bps)}</b></div></div>
<div class="prog"><i style="width:${Math.round(fracOf(cur2) * 100)}%"></i></div>
<div class="phases mt">
${donePh}
${phaseRow(scr === 'write' ? 'now' : 'done', o + 1, 'Erase and write', 'the system with your settings laid over the seed partition', scr === 'write' ? `${gb(wr?.done ?? 0)} / ${gb(wr?.total ?? 0)}` : dur(wr?.startedAt, wr?.endedAt), bar(fracOf(wr), scr !== 'write'))}
${phaseRow(scr === 'readback' ? 'now' : 'todo', o + 2, 'Read it back and compare', 'every byte, by SHA-256', rb ? `${gb(rb.done)} / ${gb(rb.total)}` : 'about 3 min', rb ? bar(fracOf(rb)) : '')}
</div>`,
        foot: foot(dis('Stop'), dis('Back'), scr === 'write' ? 'Stopping mid-write would leave the box without a system: wait for the end.' : 'Nearly done.'),
      };
    }
    case 'rescue': {
      const w = r.phases['rescue_write'];
      const v = r.phases['rescue_verify'];
      return {
        cur, ...base,
        body: `<h1>Writing back the start of this box</h1><p class="lead">The box was found in Maskrom. Rockchip's loader runs in its memory; only the start-up area, the boot loader and the boot flags are written back.</p>
<div class="two"><div class="pic">${maskromDrawing()}</div><div class="ins"><div class="checks">
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Box found in Maskrom</div></div>
<div class="ck ${v ? '' : 'run'}"><span class="mk">${v ? '&#10003;' : ''}</span><div class="tx">Write back boot loader, boot flags, start-up area<small>${gb(w?.done ?? 0)} of ${gb(w?.total ?? 0)}</small></div><span class="val">${Math.round(fracOf(w) * 100)}%</span></div>
<div class="ck ${v ? 'run' : 'todo'}"><span class="mk">${v ? '' : '3'}</span><div class="tx">Read back and compare, then restart the box</div><span class="val">${v ? Math.round(fracOf(v) * 100) + '%' : ''}</span></div>
</div>
<div class="note">If the cable or power goes now: the box stays in Maskrom (that part cannot be damaged). Run the rescue again; it writes the same bytes every time.</div></div></div>`,
        foot: foot(dis('Stop'), dis('Back'), 'About 20 seconds.'),
      };
    }
    default: {
      const last = r.log.filter((e) => e.event === 'info' || e.event === 'prompt').at(-1);
      const pr = r.phase ? r.phases[r.phase] : undefined;
      return {
        cur, ...base,
        body: `<h1>Working&hellip;</h1><p class="lead">${h(String(last?.message ?? 'The tool is working.'))}</p>${planPanel(app)}${stepPanel(app)}${pr && !r.steps.length ? `<div class="prog"><i style="width:${Math.round(fracOf(pr) * 100)}%"></i></div><p class="small mt">${h(r.phase)}: ${gb(pr.done)} of ${gb(pr.total)}</p>` : ''}${backupCheckPanel(app)}`,
        foot: foot(stopBtn, dis('Back')),
      };
    }
  }
}

// ---------------------------------------------------------------- what the command says it is doing

const pctOf = (p: { done: number; total: number } | undefined): number => (p && p.total > 0 ? Math.min(1, p.done / p.total) : 0);

/** The plan the command announced (`run_plan`), each step marked done, now or to come, from the steps it has started (`phase`). */
export function planPanel(app: App): string {
  const r = app.run;
  if (!r?.plan) return '';
  const rows = planStates(r)
    .map((st) => {
      const mark = { done: '&#10003;', skipped: '&#10003;', now: '', failed: '!', notrun: '&ndash;', todo: '&middot;' }[st.state];
      const val = { done: st.elapsed !== undefined ? `${st.elapsed} s` : '', skipped: 'skipped', now: '', failed: 'failed', notrun: 'not run', todo: '' }[st.state];
      const cls = st.state === 'now' ? 'run' : st.state === 'failed' ? 'bad' : st.state === 'todo' || st.state === 'notrun' ? 'todo' : '';
      return `<div class="ck ${cls}"><span class="mk">${mark}</span><div class="tx">${h(st.message)}${st.note ? `<small>Skipped: ${h(st.note)}</small>` : ''}</div><span class="val">${val}</span></div>`;
    })
    .join('');
  return `<div class="stephd">${h(r.plan.message)}</div><div class="checks">${rows}</div>`;
}

/** The step the command is in: its words, how long it usually takes, the countdown while it waits, the bytes while it moves them. */
export function stepPanel(app: App): string {
  const r = app.run;
  if (!r) return '';
  const cur = r.steps.at(-1);
  if (!cur || cur.elapsed !== undefined) return '';
  const p = r.phases[r.phase];
  const w = r.wait && r.wait.code === cur.code ? r.wait : undefined;
  const left = w ? Math.max(0, w.limit - w.elapsed - Math.floor((app.now - w.at) / 1000)) : 0;
  return `<div class="wait"><span class="spin"></span><div><b>${h(cur.message)}</b>${w ? `<span>Waiting: ${mmss(w.elapsed + Math.floor((app.now - w.at) / 1000))} of up to ${mmss(w.limit)} (${mmss(left)} left)</span>` : cur.expect ? `<span>Usually ${h(cur.expect)}.</span>` : ''}</div></div>${p && p.total > 0 ? `<div class="prog"><i style="width:${Math.round(pctOf(p) * 100)}%"></i></div><p class="small mt">${gb(p.done)} of ${gb(p.total)}${p.bps ? ' &middot; ' + Math.round(speed(p, app.now) / 1e6) + ' MB/s' : ''}</p>` : ''}`;
}

/** What was checked about the backup, whichever way it came: made in this run, or chosen. */
export function backupCheckPanel(app: App): string {
  const g = app.run?.gate;
  if (!g) return '';
  const rows = g.checks.map((c) => `<div class="ck ${c.ok ? '' : 'bad'}"><span class="mk">${c.ok ? '&#10003;' : '!'}</span><div class="tx">${h(c.message)}</div><span class="val">${c.ok ? 'checked' : 'failed'}</span></div>`).join('');
  return `<div class="stephd">The backup${g.existing ? ' you chose' : ' made in this run'}: ${g.passed ? 'it passed its checks' : 'it did NOT pass'}</div><div class="checks">${rows}</div>`;
}

function verifyFrame(app: App, base: { cmd: string; ev: string }, cur: number): Frame {
  return {
    cur, ...base,
    body: `<h1>Checking the disk</h1><p class="lead">The disk is read back and compared with the system and your settings. Nothing is written.</p>${planPanel(app)}${stepPanel(app)}`,
    foot: foot(btn('Stop', 'stop'), dis('Back')),
  };
}

/** Fetching Raspberry Pi's boot files (one short run before the box step): what is downloaded, then each file's SHA-256. */
function bootFilesFrame(app: App, base: { cmd: string; ev: string }, cur: number): Frame {
  const r = app.run!;
  const lines = r.log.filter((e) => e.event === 'info' && typeof e.message === 'string').map((e) => `<div class="ck"><span class="mk">&#10003;</span><div class="tx">${h(String(e.message))}</div></div>`).join('');
  const files = Array.isArray(r.result?.files) ? (r.result?.files as { name: string; sha256: string }[]) : [];
  const sums = files.map((f) => `<div class="ck"><span class="mk">&#10003;</span><div class="tx"><span class="mono">${h(f.name)}</span><small class="mono">SHA-256 ${h(f.sha256)}</small></div><span class="val">checked</span></div>`).join('');
  return {
    cur, ...base,
    body: `<h1>Getting the boot files</h1><p class="lead">The box's USB boot step needs a few small files from Raspberry Pi. They are downloaded once (needs the internet), checked by SHA-256 against the pinned copy, and kept. ${app.cm4.bootFiles ? `Using the folder <span class="mono">${h(app.cm4.bootFiles)}</span>.` : ''}</p>
${r.result ? `<div class="checks">${sums}</div><p class="small">Going on to the box step&hellip;</p>` : `<div class="wait"><span class="spin"></span><div><b>Checking the boot files, downloading what is missing&hellip;</b></div></div><div class="checks">${lines}</div>`}`,
    foot: foot(btn('Stop', 'stop'), dis('Back')),
  };
}

export function accessScreen(app: App): Frame {
  const a = app.access;
  const checking = !a || a.state === 'checking';
  return {
    cur: 5,
    nocmd: `skyctl-imager --json --elevate check-access ${(a?.paths ?? []).map((p) => `'${p}'`).join(' ') || '<the drive files>'}`,
    body: checking
      ? `<h1>Checking that the app can read your drive</h1><p class="lead">The write runs with administrator rights, and macOS can keep even that out of an external drive. This one short check reads a little of the system file, its checksum and your library${driveNames(a?.paths ?? []).length ? ` on ${driveNames(a?.paths ?? []).map(h).join(' and ')}` : ''}, and asks for your computer's password once.</p><div class="wait"><span class="spin"></span><div><b>Reading them&hellip;</b></div></div>`
      : `<h1>macOS does not let the app read your drive</h1><p class="lead">The files are on an external drive, and the elevated copy of the tool was refused. Nothing was written. Allow the app once, then check again.</p>
<div class="redblock"><b class="t">${h(a?.error ?? '')}</b></div>
<ol class="do"><li>Open <b>System Settings &gt; Privacy &amp; Security &gt; Full Disk Access</b> (the button below), switch on <b>SkyCtl Imager</b>.<small>If it is not in the list, press + and add SkyCtl Imager from where you keep it.</small></li><li><b>Quit SkyCtl Imager and open it again</b>: macOS only applies it to a new start.</li><li>Press &ldquo;Check again&rdquo;.</li></ol>
<div class="row mt6"><button class="btn" data-act="open-pane" data-id="full_disk">Open Full Disk Access</button><button class="btn sm" data-act="open-pane" data-id="removable">Open Removable Volumes</button></div>
<div class="note mt">Another way that never needs this: copy the files to the internal disk, or run the same command in Terminal with <span class="mono">sudo</span> and without --elevate.</div>`,
    foot: foot(checking ? dis('Check again') : btn('Check again', 'access-again', 'pri'), btn('Back', 'back')),
  };
}

export function evText(e: Ev): string {
  if (e.event === 'progress') return `progress ${e.phase} ${e.total_bytes ? Math.round((Number(e.done_bytes) / Number(e.total_bytes)) * 100) : 0}%${Number(e.bytes_per_sec) ? ' · ' + Math.round(Number(e.bytes_per_sec) / 1e6) + ' MB/s' : ''}`;
  if (e.event === 'result') return `result: ${e.command}`;
  if (e.event === 'error') return `error ${e.code}`;
  return `${e.event}${e.code ? ' ' + e.code : ''}`;
}

// ---------------------------------------------------------------- done

function doneFrame(app: App, base: { cmd: string; ev: string }, cur: number): Frame {
  const r = app.run!;
  const name = app.settings.hostname;
  const kind = systemKind(app.chosen);
  const d = app.done;
  const res = r.result!;
  const cmd = String(res.command);
  const sha = String(res.written_sha256 ?? '');
  const bytes = Number(res.bytes_written ?? res.read_back_bytes ?? 0);
  const folder = r.log.map((e) => e.folder).filter((x): x is string => typeof x === 'string').at(-1) ?? app.lastBackup ?? '';
  const common = `${backupCheckPanel(app)}<p class="small mt">${folder ? `Backup kept in ${h(folder)} &middot; ` : ''}${sha ? `written SHA-256 ${h(sha.slice(0, 4))}&hellip;${h(sha.slice(-4))} &middot; ` : ''}${link('Save a report', 'save-report')}</p>`;
  if (cmd === 'verify_disk') {
    const ns = r.nextSteps ? `<ol class="do" style="max-width:720px">${r.nextSteps.steps.map((x) => `<li class="ok">${h(x)}</li>`).join('')}</ol>` : '';
    return {
      cur, ...base,
      body: `<h1><span class="dot" style="display:inline-flex;vertical-align:-3px;margin-right:8px">&#10003;</span>The disk matches</h1><p class="lead">Read back and compared: ${gb(Number(res.read_back_bytes ?? 0))}. Nothing was written, and the disk was ejected.${Number(res.seed_bytes ?? 0) === 0 ? ' No settings were given, so the seed partition was not compared.' : ''}</p>${ns}${planPanel(app)}${common}`,
      foot: foot(btn('Done', 'finish')),
    };
  }
  if (cmd === 'backup' || cmd === 'fingerprint') {
    return {
      cur, ...base,
      body: `<h1><span class="dot" style="display:inline-flex;vertical-align:-3px;margin-right:8px">&#10003;</span>${cmd === 'backup' ? 'Backed up and checked' : 'Fingerprint kept'}</h1><p class="lead">${cmd === 'backup' ? 'The whole disk is saved and read back. Nothing was written to the box.' : 'Nothing was written to the box. This is not a backup: it can only rebuild the start of THIS unit.'}</p>
<div class="kv"><span>Kept in</span><b class="mono">${h(String(res.folder ?? folder))}</b></div><div class="note mt">Keep a second copy of this folder somewhere else.</div>${common}`,
      foot: foot(btn('Done', 'finish'), btn('Show in Finder', 'reveal', '', `data-path="${h(String(res.folder ?? folder))}"`)),
    };
  }
  if (cmd === 'rescue') {
    return {
      cur, ...base,
      body: `<h1><span class="dot" style="display:inline-flex;vertical-align:-3px;margin-right:8px">&#10003;</span>Rescued</h1><p class="lead">Written back and read back. Take the short off the eMMC, close the case, then power the box and put it in download mode with its reset button. Then install a system.</p>${common}`,
      foot: foot(btn('Install a system', 'rescue-then-install', 'pri'), btn('Done', 'finish')),
    };
  }
  const restoreDone = cmd === 'restore';
  const steps =
    isCm4(app.box)
      ? `<ol class="do" style="max-width:720px">
<li class="ok">Unplug the 12 V supply and the USB-C cable.</li>
<li class="ok">Take the paper clip or jumper off the nRPIBOOT pads, and close the case.</li>
<li class="ok">${restoreDone ? 'Plug the 12 V supply back in: the box starts the factory system again.' : 'Plug an <b>Ethernet</b> cable into your router, then the 12 V supply.<small>The first start takes 2 to 4 minutes (it applies your settings and grows the data partition).</small>'}</li></ol>`
      : app.box === 'asiair-plus-rk3568'
        ? '<ol class="do" style="max-width:720px"><li class="ok">The box restarts by itself.</li><li class="ok">Plug an <b>Ethernet</b> cable into your router and wait 2 to 4 minutes for the first start.</li></ol>'
        : '<ol class="do" style="max-width:720px"><li class="ok">Eject the card or drive, put it in the Raspberry Pi and power it on.</li><li class="ok">Plug an <b>Ethernet</b> cable into your router. The first start takes 2 to 4 minutes.</li></ol>';
  const doneSteps = r.nextSteps && r.nextSteps.steps.length ? `<ol class="do" style="max-width:720px">${r.nextSteps.steps.map((x) => `<li class="ok">${h(x)}</li>`).join('')}</ol>` : steps;
  let find = '';
  if (!restoreDone) {
    if (d.lookup === 'found') {
      find = `<div class="wait ok" style="margin-top:14px"><span class="dot">&#10003;</span><div><b>Found at ${h(name)}.local (${h(d.ip ?? '')})</b><span>It answered ${mmss(d.seconds ?? 0)} after we started looking. SSH: <span class="mono" style="color:var(--fg)">ssh astro@${h(name)}.local</span></span></div><span class="sp"></span>${kind === 'skyctl' ? btn('Open SkyCtl', 'open-skyctl', 'pri') : ''}</div>`;
    } else if (d.lookup === 'notfound') {
      find = `<div class="wait warn" style="margin-top:14px"><span class="dot warn">!</span><div><b>${h(name)}.local did not answer in 5 minutes</b><span>${h(notFoundAdvice(app.settings))}</span></div><span class="sp"></span>${btn('Look again', 'look-again', 'sm')}</div>`;
    } else {
      find = `<div class="wait" style="margin-top:14px"><span class="spin"></span><div><b>Looking for ${h(name)}.local&hellip;</b><span>The first start takes 2 to 4 minutes. We look for 5 minutes.</span></div><span class="sp"></span></div>`;
    }
  }
  return {
    cur, ...base,
    cmd: `${base.cmd}   ·   then the window: mDNS lookup of ${name}.local`,
    body: `<h1><span class="dot" style="display:inline-flex;vertical-align:-3px;margin-right:8px">&#10003;</span>${restoreDone ? 'Backup put back and checked' : 'Written and checked'}</h1><p class="lead">${gb(bytes)} written and read back, every byte the same. ${restoreDone ? 'Two things before the box starts:' : 'Three things before the box starts its new system:'}</p>
${doneSteps}${find}
${restoreDone ? '' : `<div class="find mt">
<div class="card"><b>Not found?</b><small>We look for 5 minutes. ${h(notFoundAdvice(app.settings))}</small></div>
${app.settings.hotspotOn ? `<div class="card"><b>In the field, over its hotspot</b><span class="mono">${h(app.settings.hotspotName)} &rarr; ${HOTSPOT_URL}</span><small>${isCm4(app.box) ? 'The external antenna is used from the second start.' : 'Join the hotspot from a phone or laptop.'}</small></div>` : ''}${kind === 'skyctl' ? phoneAppsCard() : ''}</div>`}
${common}`,
    foot: foot(btn('Done', 'finish'), restoreDone ? '' : btn('Write another box', 'another'), restoreDone ? '' : '"Write another box" suggests a new name.'),
  };
}

/** The card on the last screen that suggests the phone apps. The Android link opens in the browser; the iPhone one is text until PHONE_APPS.ios.url is set. */
function phoneAppsCard(): string {
  const ios = PHONE_APPS.ios.url ? btn('Get it for iPhone and iPad', 'open-phone-ios', 'sm') : '<span class="soon">iPhone and iPad: coming soon</span>';
  return `<div class="card phone"><b>Control it from your phone</b><small>The SkyCtl app finds the box on your network, or through its hotspot.</small><div class="row mt">${btn('Get it for Android', 'open-phone-android', 'sm')}${ios}</div></div>`;
}

// ---------------------------------------------------------------- failures

/** An error screen always offers the logs folder, whatever its kind. */
function failFrame(app: App, base: { cmd: string; ev: string }, stepFor: (k: string) => number): Frame {
  const f = failFrameOf(app, base, stepFor);
  return { ...f, foot: f.foot.replace('<span class="sp"></span>', `<span class="sp"></span>${logsBtn}`) };
}

function failFrameOf(app: App, base: { cmd: string; ev: string }, stepFor: (k: string) => number): Frame {
  const r = app.run!;
  const err = r.error!;
  const flow = flowOf(app.box, app.action);
  const f = failureOf(err, r.gate, flow, app.tries, r.warnings);
  const code = f.code;
  const next = String(err.next ?? '');
  const redblock = `<div class="redblock"><b class="t">${h(String(err.message ?? f.title))}</b><p class="mono" style="color:var(--muted)">error [${h(code)}]</p></div>`;
  const tool = next ? `<div class="note">What the tool says: <i>${h(next)}</i></div>` : '';
  const phaseStep = r.phase === 'write' || r.phase === 'read_back' ? stepFor('write') : r.phase === 'backup' || r.phase === 'verify_backup' ? stepFor('backup') : r.gate ? stepFor('gate') : stepFor('waiting');
  const fail = code === 'backup_unexpected' || code === 'backup_unfit' ? stepFor('gate') : phaseStep;
  const ctx = { ...base, cur: fail, fail };
  switch (f.kind) {
    case 'gate': {
      const checks = (r.gate?.checks ?? [])
        .map((c) => `<div class="ck ${c.ok ? '' : 'bad'}"><span class="mk">${c.ok ? '&#10003;' : '!'}</span><div class="tx">${h(c.message)}</div><span class="val">${c.ok ? 'checked' : c.overridable === false ? 'cannot be overridden' : 'failed'}</span></div>`)
        .join('');
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing has been written to the box. It is exactly as it was, and the backup is kept.</p>
<div class="checks">${checks}</div>${tool}`,
        foot: foot(btn('Stop', 'finish', 'pri'), dis('Back')),
      };
    }
    case 'wrong_box': {
      const code = /--confirm-unexpected ([0-9a-f]{8})/.exec(String(err.message ?? ''))?.[1] ?? '';
      const open = app.busy === 'wrongbox';
      const expert = open
        ? `<div class="redblock mt"><b class="t">Only if you are sure which box this is</b>
<p>A wrong image can leave this box's USB hub dead, so its USB ports and card reader stop working until the factory system is put back from your backup. Nothing but you knows which box is on the cable.</p>
${ackBox('wrong_box', 'I know which box this is, and I accept that a wrong image can leave its USB hub dead.', !!app.acks.wrong_box)}
<div class="form mt" style="grid-template-columns:1fr"><div><span class="lbl">Type this backup's code: <b class="mono">${h(code)}</b></span><div class="in" style="max-width:320px"><input id="f-typed" data-f="typed" value="${h(app.typed)}" placeholder="${h(code)}" autocomplete="off" spellcheck="false"></div></div></div>
${app.wbNote ? `<p class="small mt">${h(app.wbNote)}</p>` : ''}
<div class="row mt6">${btn('Erase the disk and write anyway', 'wrongbox-go')}</div></div>`
        : '';
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. A StellaVita and an ASIAIR Plus CM4 look the same to the USB boot, so this tool reads the factory backup to tell them apart, and this backup does not show the box you chose (or cannot be told).</p>${redblock}${tool}
<ol class="do mt"><li>Go back and choose the box that is really on the cable, then run it again.</li><li>The backup is kept. Do not delete it.</li></ol>${expert}`,
        foot: foot(btn('Back', 'finish', 'pri'), open ? '' : btn('Expert: write anyway&hellip;', 'wrongbox-expert')),
      };
    }
    case 'unchecked':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">The last byte was written, then the check that follows could not finish. The disk is probably fine, but it was <b>not compared</b>.</p>${redblock}${tool}
<div class="stephd" style="margin-top:14px">Two ways on</div>
<ol class="do"><li>Check it now: the disk is read back and compared with the system and your settings. It writes nothing.</li><li>Or eject it and start the box with it; if it does not start, write again.</li></ol>`,
        foot: foot(btn(f.button.label, 'verify-now', 'pri'), btn('Back', 'back-to-step')),
      };
    case 'firmware_needed':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written to the box. The USB 3 firmware is not in your library for this board, and the box holds neither the factory system nor a SkyCtl OS install that has it to take it from. Import a backup of the factory system for this board, and the write goes on.</p>${redblock}${tool}`,
        foot: foot(btn('Import a backup&hellip;', 'import-from-error', 'pri'), btn('Stop', 'finish')),
      };
    case 'bootfiles': {
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written to the box. The USB boot step needs Raspberry Pi's boot files; they are fetched by this window, never from a terminal. ${f.title.includes('downloaded') ? '<b>This computer seems to be offline:</b> connect it to the internet and try again, or choose a folder that already holds the files.' : 'They are missing or do not check.'}</p>${redblock}${tool}
<div class="row mt6"><button class="btn sm" data-act="pick-boot-folder">Choose a boot-files folder&hellip;</button>${app.cm4.bootFiles ? `<span class="small">Chosen: <span class="mono">${h(app.cm4.bootFiles)}</span></span>` : ''}</div>`,
        foot: foot(btn(f.button.label, 'get-boot-files', 'pri'), btn('Back', 'back-to-step')),
      };
    }
    case 'access':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. macOS keeps programs out of external and removable drives until you allow them.</p>${redblock}${tool}
<ol class="do"><li>Open <b>System Settings &gt; Privacy &amp; Security &gt; Full Disk Access</b> and switch on <b>SkyCtl Imager</b>.</li><li>Quit SkyCtl Imager and open it again, then try again.</li></ol>
<div class="row mt6"><button class="btn" data-act="open-pane" data-id="full_disk">Open Full Disk Access</button></div>`,
        foot: foot(btn(f.button.label, 'retry', 'pri')),
      };
    case 'wrong_board':
      return wrongBoardFrame(app, err, fail);
    case 'two_boxes':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was read or written. More than one box answered, and SkyCtl Imager works on one at a time.</p>${redblock}<ol class="do mt"><li>Unplug one of the two boxes.</li><li>Press <b>Look again</b>.</li></ol>`, foot: foot(btn('Look again', 'retry', 'pri')) };
    case 'library_lost':
    case 'library_full':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">${f.kind === 'library_full' ? 'The backup does not fit in the library. Nothing was erased.' : 'The drive of the library went away during the run. Nothing was erased unless the run had already started writing.'}</p>${redblock}${tool}`, foot: foot(`${btn('Choose the library folder&hellip;', 'lib-choose')}${btn(f.kind === 'library_full' ? 'Back' : 'Look again', f.kind === 'library_full' ? 'back-to-step' : 'lib-recheck', 'pri')}`) };
    case 'card_backup':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead"><b>Nothing was written to the card.</b> It is exactly as it was. The backup is a choice: try again, or write without it.</p>${redblock}${tool}`,
        foot: foot(btn('Try again', 'retry', 'pri'), btn('Write without a backup', 'sd-no-backup-go'), btn('Back', 'back-to-step')),
      };
    case 'boot_files_missing':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. The case-open kind needs Raspberry Pi's boot files; they are fetched once and checked. This computer seems to be offline: connect it to the internet and try again.</p>${redblock}${tool}`, foot: foot(btn('Try again', 'retry', 'pri')) };
    case 'board_changed':
    case 'conflict':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. ${f.kind === 'conflict' ? 'Two of the ids this tool reads from the box disagree, so it will not decide which board it is.' : 'The box on the cable is not the one that was identified a moment ago, or its disk could not be read.'}</p>${redblock}${tool}`, foot: foot(btn('Connect it again', 'identify-again', 'pri')) };
    case 'no_way_back':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. Your library has no factory system backup for this board, and the box does not hold the factory system any more.</p>${redblock}${tool}`, foot: foot(btn('Show me', 'no-way-back', 'pri'), btn('Back', 'back-to-step')) };
    case 'no_box':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was read or written.</p>${redblock}
<div class="stephd" style="margin-top:14px">Check, then look again</div>
${flow === 'rk' ? '<ol class="do"><li>The USB-C cable carries data (many cables only charge) and is plugged straight into this computer.</li><li>Unplug the power, hold the reset button, plug the cable and then the power, and release after 3 seconds.</li></ol>' + (app.info?.os === 'windows' ? '<div class="note warn mt"><span class="tri"></span>On Windows this box needs a USB driver that this version of SkyCtl Imager does not set up yet. Use a Mac or a Linux computer for this box.</div>' : '') : '<ol class="do"><li>The paper clip touches both nRPIBOOT pads while the 12 V goes in (the pads at the corner, by the screw and the microSD slot).</li><li>The cable carries data. Many USB-C cables only charge: try another one.</li><li>Unplug the 12 V, keep the pads shorted, and plug it in again now.</li><li>Plug the cable straight into this computer, not through a hub or a dock if you can.</li></ol>'}${app.info?.os === 'linux' ? '<div class="note mt"><span class="tri"></span>On Linux this computer must let you open the box&rsquo;s USB boot mode. The .deb installs that rule by itself; with the AppImage, copy <b>99-skyctl-imager.rules</b> (from the SkyCtl Imager repository, packaging/linux) to /etc/udev/rules.d/ once, run <b>sudo udevadm control --reload &amp;&amp; sudo udevadm trigger</b>, and power the box off and on again.</div>' : ''}${tool}`,
        foot: foot(btn(f.button.label, 'retry', 'pri')),
      };
    case 'usb_driver':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was read or written. The box is connected and in USB boot mode, but Windows has no driver that lets this program talk to it. Raspberry Pi publishes the one for its compute modules, and it only has to be installed once.</p>${redblock}
<div class="stephd" style="margin-top:14px">Install it once, then look again</div>
<ol class="do"><li>Keep the box connected (pads shorted, 12 V on) and press <b>Download and run the installer</b>. It is fetched from Raspberry Pi&rsquo;s own release and checked before it runs; this app installs no driver of its own.</li><li>Accept Windows&rsquo; prompt. The installer installs a driver called &ldquo;Raspberry Pi USB boot&rdquo;.</li><li>Unplug the 12 V, keep the pads shorted, and plug it in again.</li><li>Come back here and press <b>Look again</b>.</li></ol>${manualWinusb}${tool}`,
        foot: foot(btn('Download and run the installer', 'install-usb-driver', 'pri'), btn('Open the installer page', 'open-usb-driver'), btn(f.button.label, 'retry')),
      };
    case 'wrong_disk':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. Every disk is checked again just before the first write, and this one changed.</p>${redblock}<div class="note mt">Was a card swapped, or a drive plugged in? Choose the disk again: the list is read fresh.</div>${tool}`, foot: foot(btn(f.button.label, 'choose-disk-again', 'pri')) };
    case 'usb_drop': {
      const wr = r.phases['write'];
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">${wr ? `The write stopped at ${gb(wr.done)} of ${gb(wr.total)}. ` : ''}The box will not start like this, but nothing is lost: <b>whatever was backed up in this run is kept in your library</b> and you can write again.</p>${redblock}${tool}
<div class="stephd" style="margin-top:14px">Before you write again</div>
<ol class="do"><li>Check the cable at both ends; prefer a port on this computer over a dock or hub.</li><li>Keep this computer awake (plugged in, sleep off).</li><li>Power the box off and on again${flow === 'cm4' ? ' with the nRPIBOOT pads shorted' : ''}.</li></ol>`,
        foot: foot(btn(f.button.label, 'write-again', 'pri')),
      };
    }
    case 'elevation':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was read or written. The box needs administrator rights to open its disk; the prompt is your computer's own.</p>${redblock}${tool}`, foot: foot(btn(f.button.label, 'retry', 'pri')) };
    case 'cancelled':
      return { ...ctx, fail: undefined, body: `<h1>Stopped</h1><p class="lead">${h(String(err.message ?? ''))}</p>${redblock}${tool}`, foot: foot(btn('Back to the step', 'back-to-step', 'pri')) };
    case 'maskrom':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">The box is in Maskrom, which only the rescue uses.</p>${redblock}${tool}`, foot: foot(btn(f.button.label, 'go-rescue', 'pri'), btn('Back', 'back-to-step')) };
    case 'verify':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">What the box holds is not what was sent.</p>${redblock}${tool}${app.tries >= 2 ? '<div class="note warn"><span class="tri"></span>Failed twice: try another cable or port.</div>' : ''}`, foot: foot(btn(f.button.label, 'write-again', 'pri'), btn('Back', 'back-to-step')) };
    default:
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">${f.kind === 'image_bad' ? 'The system image does not check. Nothing was written.' : 'Nothing was written unless the message says so.'}</p>${redblock}${tool}`, foot: foot(btn(f.button.label, 'back-to-step', 'pri')) };
  }
}

// ---------------------------------------------------------------- fatal

export function fatalFrame(app: App): Frame {
  return {
    cur: 1,
    body: `<h1>SkyCtl Imager cannot start</h1><p class="lead">The command line that does the work is missing or is another version.</p><div class="redblock"><b class="t">${h(app.fatal ?? '')}</b><p class="mono" style="color:var(--muted)">${h(app.info?.cli_path ?? '')}</p></div>`,
    foot: foot(''),
  };
}

