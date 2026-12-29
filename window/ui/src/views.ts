// The screens. Each returns the HTML of the mockups (docs/mockups/window-2026-12-28, build.mjs),
// filled from the app's state. Event handling is by `data-act` attributes (main.ts).

import type { App } from './state.ts';
import { showCommand, installCm4 } from './commands.ts';
import {
  COUNTRIES, FLOWS, type Flow, type Ev, etaText, failureOf, flowOf, gb, mmss, needBackupBytes, releaseChoices, runScreen, speed, systemKind, systemName,
  validateSettings,
} from './model.ts';
import { btn, cardBox, cm4Drawing, dis, h, icons, maskromDrawing, rkDrawing, smallBox } from './html.ts';

export interface Frame {
  cur: number;
  fail?: number;
  body: string;
  foot: string;
  overlay?: string;
  cmd?: string; // the command that runs (or will run)
  ev?: string;
  nocmd?: string;
  /** Hide the "System" selection even if chosen. */
}

const ACTION_LABEL: Record<string, string> = {
  install: 'Install a system',
  backup: 'Back up only',
  restore: 'Put a backup back',
  fingerprint: 'Keep the fingerprint only',
  rescue: 'Rescue',
  verify: 'Check the written disk',
};

export function boxName(app: App): string {
  return app.boxes.find((b) => b.id === app.box)?.name ?? '';
}

const steps = (flow: Flow, cur: number, fail?: number): string =>
  FLOWS[flow]
    .map((n, i) => {
      const k = i + 1;
      const cls = fail === k ? 'fail' : k < cur ? 'done' : k === cur ? 'now' : '';
      const m = fail === k ? '!' : k < cur ? '&#10003;' : String(k);
      return `<div class="st ${cls}"><span class="m">${m}</span>${n}</div>`;
    })
    .join('');

const sel = (label: string, value: string): string => `<div class="sel ${value ? '' : 'empty'}"><small>${label}</small><b>${value ? h(value) : 'Not chosen'}</b></div>`;

export function shell(app: App, f: Frame): string {
  const flow = flowOf(app.box, app.action);
  const showSystem = app.screen !== 'box' && app.screen !== 'action' && (flow === 'cm4' || flow === 'rk' || flow === 'pi');
  const sels = [sel('Box', boxName(app)), app.action ? sel('Action', ACTION_LABEL[app.action] ?? '') : '', showSystem ? sel('System', app.chosen && app.chosen.state !== 'failed' ? systemName(app.chosen) : '') : ''].join('');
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
<div class="brand"><img src="logo-mark.svg" alt=""><b>Sky<i>Ctl</i></b><span>Imager</span></div>
${sels}
<div class="stephd">Steps</div>
${steps(flow, f.cur, f.fail)}
<div class="foot"><button class="cmdtoggle lnk" style="color:var(--muted);text-decoration:none" data-act="toggle-cmd"><span class="sw ${app.showCmd ? 'on' : ''}"><i></i></span>Show the commands</button>Not made by or affiliated with ZWO or Raspberry Pi.</div>
</aside>
<main>${f.body}</main>
</div>
${cmd}
<div class="ft">${f.foot}</div>
${f.overlay ?? ''}
</div>`);
}

const back = btn('Back', 'back');
const helpBtn = btn('Help', 'help', 'ghost');
/** Every run is logged; the folder opens from the error screens and from Help. */
const logsBtn = btn('Open the logs folder', 'open-logs', 'ghost');
export const foot = (right: string, left = back, why = ''): string => `${left}<span class="sp"></span>${why ? `<p class="why">${why}</p>` : ''}${right}`;

const link = (label: string, act: string, data = ''): string => `<button class="lnk" data-act="${act}" ${data}>${label}</button>`;

// ---------------------------------------------------------------- 1 box

const BOX_CARDS: { id: string; svg: string; badge: string; bcls: string; d: string; r: string; off?: string }[] = [
  { id: 'asiair-plus-rk3568', svg: smallBox, badge: 'Flash only', bcls: 'warn', d: "256 GB or 32 GB. The label's IC number ends in <b>ASIAIRPLUS</b>.", r: 'Reset button and a USB-C cable; the case stays closed. No backup: going back means contacting ZWO.' },
  { id: 'asiair-plus-cm4', svg: smallBox, badge: 'Backup first', bcls: 'info', d: "The label's IC number ends in <b>RPICM4</b>.", r: 'The case is opened once. A full backup of the box is made and checked before anything is written; it is your way back.' },
  { id: 'raspberry-pi', svg: cardBox, badge: '', bcls: '', d: 'An SD card or USB SSD you plug into this computer.', r: 'Written as a whole disk and read back. Nothing to back up.' },
  { id: 'touptek-stellavita', svg: smallBox, badge: 'Not yet', bcls: '', d: 'Built on the same module as the CM4 box.', r: 'Waits for the CM4 path to be proven on a real unit.', off: 'x' },
];
const CARD_TITLE: Record<string, string> = { 'asiair-plus-rk3568': 'ASIAIR Plus, RK3568', 'asiair-plus-cm4': 'ASIAIR Plus, CM4', 'raspberry-pi': 'Raspberry Pi 4 / 5', 'touptek-stellavita': 'ToupTek StellaVita' };

export function boxScreen(app: App): Frame {
  const cards = BOX_CARDS.map((c) => {
    const info = app.boxes.find((b) => b.id === c.id);
    const off = c.off || (app.boxes.length > 0 && info && !info.supported) || (app.boxes.length > 0 && !info);
    const on = app.box === c.id;
    const inner = `<div${c.svg === cardBox ? ' style="color:var(--muted)"' : ''}>${c.svg}</div><div><div class="nm">${CARD_TITLE[c.id]} ${c.badge ? `<span class="badge ${c.bcls}">${c.badge}</span>` : ''}</div><div class="d">${c.d}</div><div class="r">${c.r}</div></div>`;
    return off ? `<div class="boxc off">${inner}</div>` : `<button class="boxc ${on ? 'on' : ''}" data-act="pick-box" data-id="${c.id}">${inner}</button>`;
  }).join('');
  return {
    cur: 1,
    cmd: 'skyctl-imager --json boxes',
    ev: app.boxes.length ? `result: boxes (${app.boxes.length})` : 'waiting',
    body: `<h1>Which box are you writing?</h1><p class="lead">SkyCtl Imager puts SkyCtl, or the plain Nightbase system, on an astronomy box. Pick the one in front of you.</p>
<div class="grid">${cards}</div>
<div class="note mt"><b>Which ASIAIR Plus do I have?</b> Turn it over and read the IC number on the label. The storage size does not tell them apart.</div>`,
    foot: foot(app.box ? btn('Next', 'next', 'pri') : dis('Next'), `${helpBtn}${logsBtn}`, app.box ? '' : 'Choose a box first.'),
  };
}

// ---------------------------------------------------------------- 2 action

const act = (on: boolean, off: boolean, icon: string, title: string, text: string, small: string, id: string): string => {
  const inner = `<div class="ic">${icon}</div><div class="tx"><b>${title}</b><span>${text}</span>${small ? `<small>${small}</small>` : ''}</div>${off ? '' : `<span class="radio ${on ? 'on' : ''}"></span>`}`;
  return off ? `<div class="act off">${inner}</div>` : `<button class="act ${on ? 'on' : ''}" data-act="pick-action" data-id="${id}">${inner}</button>`;
};

export function actionScreen(app: App): Frame {
  const a = app.action;
  const cm4 = app.box === 'asiair-plus-cm4';
  const rk = app.box === 'asiair-plus-rk3568';
  let body: string;
  if (cm4) {
    body = `<h1>What do you want to do?</h1><p class="lead">Each choice is one command of SkyCtl Imager ("Show the commands" shows which).</p><div class="acts">
${act(a === 'install', false, icons.install, 'Install a system', 'In one go: back up the whole box, check the backup, and only if it passes, erase the box and write SkyCtl or Nightbase.', 'flash --backup-to', 'install')}
${act(a === 'backup', false, icons.backup, 'Back up only', "A full, checked copy of the box's 32 GB, kept on this computer. Nothing is written to the box.", 'backup', 'backup')}
${act(a === 'restore', false, icons.restore, 'Put a backup back', 'Erase the box and write a backup made by SkyCtl Imager: the way back to the system it came with.', 'restore &lt;folder&gt;', 'restore')}
${act(a === 'verify', false, icons.backup, 'Check the written disk', 'Read the box back and compare it with the system and your settings, byte by byte. Nothing is written, no backup is needed. Use it after a write that stopped at the end.', 'verify --on-disk', 'verify')}
${act(false, true, icons.rescue, 'Rescue a box that does not start', 'For the RK3568 only. This box is a Raspberry Pi module: it can always be reached with the nRPIBOOT short, so "Put a backup back" is its rescue.', '', 'rescue')}
</div>`;
  } else if (rk) {
    body = `<h1>What do you want to do?</h1><p class="lead">This box is <b>flash only</b>: SkyCtl Imager cannot back it up or put ZWO's system back.</p><div class="acts">
${act(a === 'install', false, icons.install, 'Install a system', "Keep the unit's fingerprint, write SkyCtl or Nightbase, read it back, restart the box.", 'plan, then flash --i-understand-no-way-back', 'install')}
${act(a === 'fingerprint', false, icons.finger, 'Keep the fingerprint only', 'The first 32 MiB of the box (partition table and boot chain) on this computer. Not a backup: it can only rebuild the start of THIS unit.', 'fingerprint', 'fingerprint')}
${act(false, true, icons.restore, "Back up or put ZWO's system back", "Not possible on this box with this tool: going back to ZWO's system means contacting ZWO.", '', 'x')}
${act(a === 'rescue', false, icons.rescue, 'Rescue a box that no longer starts', "Only when the reset button no longer brings up download mode. Needs the case opened and <b>this unit's own fingerprint</b>.", 'rescue --fingerprint &lt;folder&gt;', 'rescue')}
</div>`;
  } else {
    body = `<h1>What do you want to do?</h1><p class="lead">Write a system on an SD card or USB drive you plug into this computer.</p><div class="acts">
${act(a !== 'verify', false, icons.install, 'Install a system', 'Choose the card or drive, write SkyCtl or Nightbase on it and read it back.', 'flash --disk', 'install')}
${act(a === 'verify', false, icons.backup, 'Check the written disk', 'Read the card or drive back and compare it with the system and your settings. Nothing is written.', 'verify --disk', 'verify')}</div>`;
  }
  return { cur: 2, body, foot: foot(a ? btn('Next', 'next', 'pri') : dis('Next'), back, a ? '' : 'Choose what to do first.') };
}

// ---------------------------------------------------------------- 3 system

export function systemScreen(app: App): Frame {
  const box = boxName(app) || 'the box';
  const rl = app.releases;
  const choices = releaseChoices(rl.list, app.showAllReleases);
  const chosen = app.chosen;
  const cards = choices
    .map((r) => {
      const on = chosen?.source === 'release' && chosen.release?.id === r.id;
      const skyctl = r.system === 'skyctl-os';
      const stateBadge = on && chosen
        ? chosen.state === 'downloading'
          ? `<span class="badge run">Downloading ${Math.round((chosen.progress ?? 0) * 100)}%</span>`
          : chosen.state === 'checking'
            ? '<span class="badge run">Checking</span>'
            : chosen.state === 'ready'
              ? '<span class="badge ok">Downloaded, checked</span>'
              : '<span class="badge bad">Failed</span>'
        : '';
      const prog = on && chosen?.state === 'downloading' ? `<span class="prog mt6" style="display:block;max-width:420px"><i style="width:${Math.round((chosen.progress ?? 0) * 100)}%"></i></span>` : '';
      const err = on && chosen?.state === 'failed' ? `<small class="err-t">${h(chosen.error ?? '')}</small>` : '';
      return `<button class="act ${on ? 'on' : ''}" data-act="pick-release" data-id="${h(r.id)}"><div class="ic">${skyctl ? icons.skyctl : icons.linux}</div><div class="tx"><b>${skyctl ? 'SkyCtl OS' : 'Nightbase only'} ${h(r.version)} ${stateBadge}${r.prerelease ? ' <span class="badge">Pre-release</span>' : ''}</b><span>${
        skyctl ? 'Nightbase with SkyCtl on top: the imaging server, opened from a phone or laptop at http://&lt;name&gt;.local:8080.' : 'The plain base: Debian, the box\'s drivers, SSH, the hotspot. Log in over SSH as <b>astro</b>.'
      }</span><small>${h(r.title)}${r.size ? ' &middot; ' + gb(r.size) + ' to download' : ''} &middot; checked against the release's SHA-256 when it arrives${on && chosen?.state === 'ready' ? ' &middot; kept in Documents/SkyCtl Imager/Releases' : ''}</small>${prog}${err}</div><span class="radio ${on ? 'on' : ''}"></span></button>`;
    })
    .join('');
  const fileOn = chosen?.source === 'file';
  const fileTitle = fileOn && chosen && chosen.state !== 'checking' && chosen.state !== 'failed' ? `${h(chosen.title ?? 'Bundle')} ${h(chosen.version ?? '')}` : '';
  const fileSmall = fileOn && chosen ? (chosen.state === 'failed' ? `<small class="err-t">${h(chosen.error ?? '')}</small>` : `<small>${h(chosen.path ?? '')}${chosen.state === 'checking' ? ' &middot; checking&hellip;' : ' &middot; checks match &middot; ' + (systemKind(chosen) === 'skyctl' ? 'SkyCtl OS (kind: skyctl)' : 'Nightbase only (kind: base)')}</small>`) : '';
  const fileCard = `<div class="act ${fileOn ? 'on' : ''}" style="cursor:default"><div class="ic">${icons.file}</div><div class="tx"><b>Use a file&hellip; ${fileOn && chosen?.state === 'ready' ? '<span class="badge ok">Checked</span>' : ''}</b><span>${fileTitle ? `<b>${fileTitle}</b> &middot; ` : ''}A bundle folder or .tar with a manifest.json already on this computer, of either kind (Nightbase only, or SkyCtl OS). A bare .img is refused.</span>${fileSmall}<span class="row mt6"><button class="btn sm" data-act="choose-file">Choose a .tar&hellip;</button><button class="btn sm" data-act="choose-folder">Choose a folder&hellip;</button></span></div><span class="radio ${fileOn ? 'on' : ''}"></span></div>`;
  let status = '';
  if (rl.state === 'loading') status = '<div class="note mt"><span class="spin" style="display:inline-block;width:12px;height:12px;border-radius:50%;border:2px solid var(--line);border-top-color:var(--accent);vertical-align:-2px;margin-right:6px"></span>Looking for published releases&hellip;</div>';
  else if (rl.state === 'ready' && rl.list.length === 0) status = `<div class="note warn mt"><span class="tri"></span>No release is published for ${h(box)} yet. Use a file you have downloaded or built.</div>`;
  const errs = rl.errors.map((e) => `<div class="note warn mt"><span class="tri"></span>Could not list the ${e.system === 'skyctl-os' ? 'SkyCtl OS' : 'Nightbase'} releases: ${h(e.message)}</div>`).join('');
  const more = rl.list.length > choices.length || app.showAllReleases ? `<p class="small mt">Older releases: ${link(app.showAllReleases ? 'show the latest only' : 'show all', 'show-all')} &middot; ` : '<p class="small mt">';
  const ready = chosen?.state === 'ready';
  const wait = chosen && (chosen.state === 'downloading' || chosen.state === 'checking');
  return {
    cur: 3,
    cmd: `skyctl-imager --json --box ${app.box} releases   ·   skyctl-imager --json --box ${app.box} download <id>   ·   skyctl-imager --json --box ${app.box} plan --offline <bundle>`,
    ev: chosen?.state === 'downloading' ? `progress download ${Math.round((chosen.progress ?? 0) * 100)}%` : rl.state === 'ready' ? `result: releases (${rl.list.length})` : '',
    body: `<h1>Which system?</h1><p class="lead">Published for ${h(box)}. Both run on Nightbase, the plain Debian base for the box; SkyCtl OS adds the imaging server on top.</p>
<div class="acts">${cards}${fileCard}</div>${status}${errs}
${more}Releases are not signature-checked yet (no signing key); the SHA-256 comes from the release page over HTTPS.</p>`,
    foot: foot(ready ? btn('Next', 'next', 'pri') : dis('Next'), back, ready ? '' : wait ? 'Waits for the download and its check.' : 'Choose a system first.'),
  };
}

// ---------------------------------------------------------------- 4 settings

const TABS = ['General', 'Login', 'Wi-Fi hotspot', 'Advanced'] as const;

const tabsHtml = (app: App): string =>
  `<div class="tabs">${TABS.map((t) => `<button class="tab ${t === app.tab ? 'on' : ''}" data-act="tab" data-id="${t}">${t}${app.tabsSeen.includes(t) && t !== app.tab && !problemsOn(app, t) ? '<span class="tick">&#10003;</span>' : ''}${problemsOn(app, t) && app.showProblems ? '<span class="need"></span>' : ''}</button>`).join('')}</div>`;

function problemsOn(app: App, tab: string): boolean {
  return validateSettings(app.settings, systemKind(app.chosen), true).some((p) => p.tab === tab);
}

const fieldErr = (app: App, field: string): string => {
  if (!app.showProblems) return '';
  const p = validateSettings(app.settings, systemKind(app.chosen), true).find((x) => x.field === field);
  return p ? `<p class="ferr">${h(p.message)}</p>` : '';
};
const errCls = (app: App, field: string): string => (app.showProblems && validateSettings(app.settings, systemKind(app.chosen), true).some((x) => x.field === field) ? 'err' : '');

const seg = (opts: [string, string][], cur: string, field: string, off = false): string =>
  `<div class="seg ${off ? 'dis' : ''}">${opts.map(([v, l]) => `<button data-act="set" data-f="${field}" data-v="${v}" ${off ? 'disabled' : ''} class="${v === cur ? 'on' : ''}">${l}</button>`).join('')}</div>`;

export function settingsScreen(app: App): Frame {
  const s = app.settings;
  const kind = systemKind(app.chosen);
  const flow = flowOf(app.box, app.action);
  const remember = `<button class="chk plain ${s.remember ? 'on' : ''}" style="padding:6px 10px;font-size:13px;margin-left:6px;width:auto" data-act="toggle-remember"><span class="bx">${s.remember ? '&#10003;' : ''}</span><span>Remember these settings <small>name, time zone, country, hotspot name, SSH keys; never a password</small></span></button>`;
  let body = '';
  if (app.tab === 'General') {
    body = `<h1>Your settings</h1><p class="lead">Written into the box's first-boot seed and applied once when it first starts. Like Raspberry Pi Imager's "OS customisation".</p>${tabsHtml(app)}
<div class="form">
<div><span class="lbl">Name on the network</span><div class="in ${errCls(app, 'hostname')}"><input id="f-hostname" data-f="hostname" value="${h(s.hostname)}" autocomplete="off" spellcheck="false" maxlength="63">${s.hostnameSuggested ? '<span class="pre" style="color:var(--info);border-color:var(--info)">Suggested</span>' : ''}</div>${fieldErr(app, 'hostname') || `<p class="why">The box answers at <b style="color:var(--fg)">${h(s.hostname)}.local</b>. The box type and four letters, so two boxes never share a name. Lower-case letters, digits and "-".</p>`}</div>
<div><span class="lbl">Time zone</span><div class="in ${errCls(app, 'timezone')}"><input id="f-timezone" data-f="timezone" list="tzs" value="${h(s.timezone)}" autocomplete="off" spellcheck="false"><span class="pre">From this computer</span><span class="caret">&#9662;</span></div><datalist id="tzs">${tzList().map((z) => `<option value="${h(z)}">`).join('')}</datalist>${fieldErr(app, 'timezone') || '<p class="why">File names on the box use local time; what is inside the files stays UTC.</p>'}</div>
<div class="full"><span class="lbl">System</span><div class="seg"><button class="on" style="cursor:default">${kind === 'skyctl' ? 'SkyCtl OS' : 'Nightbase only'}</button></div><p class="why">Chosen on the previous screen; shown here so the settings below make sense.</p></div>
</div>
<div class="note mt">Everything here can be changed later on the box. Nothing on this screen leaves this computer except inside the seed written to the box.</div>`;
  } else if (app.tab === 'Login') {
    const keys = s.sshKeys
      .map((k, i) => `<button class="chk plain ${k.on ? 'on' : ''}" data-act="toggle-key" data-i="${i}" style="margin-bottom:6px"><span class="bx">${k.on ? '&#10003;' : ''}</span><span><span class="mono" style="color:var(--fg)">${h(shortKey(k.key))}</span><small>${h(k.label)}</small></span></button>`)
      .join('');
    body = `<h1>Your settings</h1><p class="lead">How you log in to the box over SSH or its console. Without a password or a key the user stays locked: there is no default password.</p>${tabsHtml(app)}
<div class="form">
<div><span class="lbl">User</span><div class="in dis">astro</div><p class="why">Fixed by Nightbase: one user, with sudo. root cannot log in.</p></div>
<div><span class="lbl">Password</span><div class="in ${errCls(app, 'password')}"><input id="f-password" data-f="password" type="password" value="${h(s.password)}" autocomplete="new-password"></div>${fieldErr(app, 'password') || '<p class="why">Turned into a hash on this computer; only the hash goes to the box, and neither is ever saved here.</p>'}</div>
<div class="full"><span class="lbl">SSH public keys</span>${keys || '<p class="why">No key found in ~/.ssh.</p>'}
<div class="row mt6"><button class="btn sm" data-act="add-key-file">Add a key file&hellip;</button><button class="btn sm" data-act="paste-key">Paste a key</button><span class="small">Only public keys (.pub). With a key you can log in without the password.</span></div>
${app.busy === 'paste-key' ? `<div class="in mt6"><input id="f-paste" data-f="paste" placeholder="ssh-ed25519 AAAA..." autocomplete="off" spellcheck="false"><button class="btn sm" data-act="paste-ok">Add</button></div>` : ''}</div>
</div>
<div class="note warn mt"><span class="tri"></span>Leave both empty and the box can only be reached by SkyCtl's web page (if you chose SkyCtl OS), not over SSH.</div>`;
  } else if (app.tab === 'Wi-Fi hotspot') {
    body = `<h1>Your settings</h1><p class="lead">The box makes its own Wi-Fi network in the field. Join it from a phone, a tablet or a laptop and open the box at 10.42.0.1 or ${h(s.hostname)}.local.</p>${tabsHtml(app)}
<div class="row mb"><button class="sw big ${s.hotspotOn ? 'on' : ''}" data-act="hotspot-switch" style="cursor:default" aria-label="Hotspot"><i></i></button><b style="font-size:14px">Hotspot on</b><span class="small">Always on in this version: the command line's seed has no "off" yet.</span></div>
<div class="form">
<div><span class="lbl">Hotspot name</span><div class="in ${errCls(app, 'hotspotName')}"><input id="f-hotspotName" data-f="hotspotName" value="${h(s.hotspotName)}" placeholder="Nightbase-Field" autocomplete="off" spellcheck="false" maxlength="32"></div>${fieldErr(app, 'hotspotName') || '<p class="why">1 to 32 characters. Use one per box if you have several.</p>'}</div>
<div><span class="lbl">Hotspot password</span><div class="in ${errCls(app, 'hotspotPassword')}"><input id="f-hotspotPassword" data-f="hotspotPassword" type="password" value="${h(s.hotspotPassword)}" autocomplete="new-password"></div>${fieldErr(app, 'hotspotPassword') || '<p class="why">8 to 63 letters, digits and signs, no backslash. Never saved on this computer.</p>'}</div>
<div><span class="lbl">Country</span><div class="in ${errCls(app, 'country')}"><select id="f-country" data-f="country">${s.country ? '' : '<option value="">Choose&hellip;</option>'}${COUNTRIES.map(([c, n]) => `<option value="${c}" ${c === s.country ? 'selected' : ''}>${h(n)} (${c})</option>`).join('')}</select><span class="pre">From this computer</span><span class="caret">&#9662;</span></div>${fieldErr(app, 'country') || '<p class="why">Sets the channels the radio may use there.</p>'}</div>
<div><span class="lbl">Band</span>${seg([['a', '5 GHz'], ['bg', '2.4 GHz']], s.band, 'band')}<p class="why">5 GHz is faster for live pictures; 2.4 GHz reaches further through walls.</p></div>
<div><span class="lbl">Channel</span><div class="in"><select id="f-channel" data-f="channel"><option value="" ${s.channel === null ? 'selected' : ''}>Nightbase's default (${s.band === 'a' ? 36 : 6})</option>${(s.band === 'a' ? [36, 40, 44, 48, 149, 153, 157, 161] : [1, 6, 11]).map((c) => `<option value="${c}" ${s.channel === c ? 'selected' : ''}>${c}</option>`).join('')}</select><span class="caret">&#9662;</span></div><p class="why">36 on 5 GHz, 6 on 2.4 GHz. Choose another only if that one is crowded.</p></div>
</div>
<div class="note mt">The hotspot gives the box an address only: no internet goes through it, so your phone keeps its mobile data.</div>`;
  } else if (flow === 'rk') {
    body = `<h1>Your settings</h1><p class="lead">Things that depend on this box.</p>${tabsHtml(app)}
<div class="form">
<div class="full"><span class="lbl">Data storage (222 GB on a 256 GB box)</span>
<div class="redblock"><b class="t"><span class="tri bad"></span>The pictures on the box will be erased</b><p>The box's picture storage becomes the new system's data storage. Every picture still on it is lost, and this box has no backup.</p></div>
<button class="chk ${s.formatData ? 'on' : ''} mt6" data-act="toggle-format" style="margin-top:6px"><span class="bx">${s.formatData ? '&#10003;' : ''}</span><span>I have copied the pictures I want to keep off the box, or I do not need them.<small>Copy them with the ASIAIR app first if you have not.</small></span></button></div>
<div><span class="lbl">Wi-Fi antenna</span><div class="seg dis"><button disabled>Internal</button><button disabled>External</button></div><p class="why">Only the CM4 box has an antenna setting.</p></div>
<div><span class="lbl">Wi-Fi and Bluetooth firmware</span><div class="in">In the system<span class="pre">AP6256</span></div><p class="why">Rockchip's public firmware for the box's AP6256 chip comes with Nightbase: the hotspot works without a backup.</p></div>
</div>`;
  } else if (flow === 'cm4') {
    body = `<h1>Your settings</h1><p class="lead">Things that depend on this box. The defaults are right for an ASIAIR Plus (CM4).</p>${tabsHtml(app)}
<div class="form">
<div><span class="lbl">Wi-Fi antenna</span>${seg([['internal', 'Internal'], ['external', 'External']], s.antenna, 'antenna')}<p class="why">This board has an external antenna; ZWO's own system uses it too. Applied from the box's <b>second</b> start (a boot setting), so the first start may have weak Wi-Fi: Ethernet is the sure way in.</p></div>
<div><span class="lbl">Data partition</span><div class="chk dis static" style="padding:7px 10px"><span class="bx"></span><span>Format it at first start<small>Not needed: the whole disk is erased and the new system brings an empty data partition (about 24 GB after it grows).</small></span></div></div>
<div class="full"><span class="lbl">USB 3 firmware from</span>
<div class="checks">
<div class="ck ${app.cm4.firmwareFrom ? '' : 'todo'}"><span class="mk">${app.cm4.firmwareFrom ? '&#10003;' : '?'}</span><div class="tx">USB 3 controller: <span class="mono">renesas_usb_fw.mem</span><small>${app.cm4.firmwareFrom ? `Taken from the stock backup folder <span class="mono">${h(app.cm4.firmwareFrom)}</span> (only the path is remembered, never what is in it).` : 'Taken from the backup made in this run. If this box no longer runs ZWO\'s system (it runs Nightbase or SkyCtl now), that backup has no firmware: choose the backup of the stock system here, or you will be asked when it is missing. Without it the blue USB 3 ports stay dead.'}</small></div><span class="val">${app.cm4.firmwareFrom ? 'stock backup' : 'this run\'s backup'}</span></div>
<div class="ck"><span class="mk">&#10003;</span><div class="tx">Wi-Fi and Bluetooth<small>Come with the system; Bluetooth works (ZWO's system only switches it off).</small></div><span class="val">in the image</span></div>
</div>
<div class="row mt6"><button class="btn sm" data-act="pick-fw-folder">${app.cm4.firmwareFrom ? 'Change the stock backup folder&hellip;' : 'Choose the stock backup folder&hellip;'}</button>${app.cm4.firmwareFrom ? '<button class="btn sm" data-act="clear-fw">Use this run\'s backup</button>' : ''}</div>
<p class="why">These files are the maker's: SkyCtl Imager never downloads them; it copies them from your own box's backup into the seed.</p>
<div class="stephd" style="margin-top:14px">Raspberry Pi's boot files</div>
<div class="row mt6"><span class="small">${app.cm4.bootFiles ? `Taken from <span class="mono">${h(app.cm4.bootFiles)}</span>` : 'Downloaded once when the box step needs them, and checked by SHA-256.'}</span><button class="btn sm" data-act="pick-boot-folder">${app.cm4.bootFiles ? 'Change&hellip;' : 'Choose a folder that has them&hellip;'}</button>${app.cm4.bootFiles ? '<button class="btn sm" data-act="clear-boot">Download them instead</button>' : ''}</div></div>
</div>`;
  } else {
    body = `<h1>Your settings</h1><p class="lead">Things that depend on this box.</p>${tabsHtml(app)}
<div class="form"><div><span class="lbl">Wi-Fi antenna</span><div class="seg dis"><button disabled>Internal</button><button disabled>External</button></div><p class="why">Only the CM4 box has an antenna setting.</p></div>
<div><span class="lbl">Data partition</span><div class="chk dis static" style="padding:7px 10px"><span class="bx"></span><span>Format it at first start<small>Not needed: the whole disk is erased and the image brings its own partitions.</small></span></div></div></div>`;
  }
  const last = app.tab === 'Advanced';
  return {
    cur: 4,
    nocmd: 'nothing yet: settings.json is written to a private temporary folder (0600) when the write starts, and deleted after it',
    body,
    foot: foot(btn(last ? 'Next' : 'Next', 'next', 'pri'), back + remember),
  };
}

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

const shortKey = (k: string): string => {
  const p = k.trim().split(/\s+/);
  return p.length >= 2 ? `${p[0]} ${p[1].slice(0, 16)}…${p[1].slice(-4)}${p[2] ? ' ' + p[2] : ''}` : k;
};

// ---------------------------------------------------------------- 5 confirm and friends

function summary(app: App): string {
  const s = app.settings;
  const keys = s.sshKeys.filter((k) => k.on).length;
  return `${h(s.hostname)} &middot; ${h(s.timezone)} &middot; astro (${s.password ? 'password' : 'no password'}${keys ? ` and ${keys} key${keys > 1 ? 's' : ''}` : ''}) &middot; hotspot ${h(s.hotspotName)}, ${s.band === 'a' ? '5' : '2.4'} GHz, ${h(s.country)}${app.box === 'asiair-plus-cm4' ? ` &middot; antenna ${s.antenna === 'external' ? 'External' : 'Internal'}` : ''}`;
}

const ackBox = (id: string, text: string, on: boolean): string => `<button class="chk ${on ? 'on' : ''}" data-act="ack" data-id="${id}"><span class="bx">${on ? '&#10003;' : ''}</span><span>${text}</span></button>`;

export function confirmScreen(app: App, env: { backups: string; simArgs?: string[]; releases: string }): Frame {
  const a = app.acks;
  const sysName = h(systemName(app.chosen));
  if (app.action === 'restore') {
    const f = app.backups.find((b) => b.path === app.folder);
    const ok = !!a.disk_erased && app.folderOk?.ok === true;
    return {
      cur: 5,
      nocmd: `next: ${showCommand(['--json', '--box', app.box ?? '', '--real-usb', '--real-disks', '--elevate', 'restore', app.folder ?? '<folder>', '--i-understand-disk-erased'], app.info?.app_home ? undefined : undefined)}`,
      body: `<h1>Put this backup back on the box</h1><p class="lead">The box gets back exactly what was on it when the backup was made.</p>
<div class="kv"><span>Backup</span><b>${h(f?.name ?? app.folder ?? '')} ${app.folderOk?.ok ? '<span class="badge ok">Matches its checksums</span>' : ''}</b><span>Made of</span><b>${h(boxName(app))}, ZWO's system as it came</b><span>Time</span><b>about 25 minutes (write 31.3 GB, read it back)</b></div>
<div class="acklist mt">${ackBox('disk_erased', "Everything on the box's disk is erased and replaced by the backup.<small>Pictures or settings made since the backup are lost.</small>", !!a.disk_erased)}</div>`,
      foot: foot(ok ? btn('Erase the box and put the backup back', 'start-run', 'danger') : dis('Erase the box and put the backup back'), back, ok ? '' : 'Tick the box first.'),
    };
  }
  if (app.action === 'verify') {
    const d = app.disks.list.find((x) => x.id === app.disk);
    return {
      cur: 6,
      nocmd: 'next: skyctl-imager --json --box raspberry-pi --real-disks --elevate verify <system> --disk <id> --settings <tmp>/settings.json',
      body: `<h1>Check this disk against the system</h1><p class="lead">The disk is read back and compared with the system and your settings, byte by byte, then ejected. <b>Nothing is written.</b></p>
<div class="kv"><span>System</span><b>${sysName}</b><span>Disk</span><b>${h(d?.model ?? '')} <span class="mono">${h(app.disk ?? '')}</span> &middot; ${gb(d?.size_bytes ?? 0)}</b><span>Your settings</span><b>${summary(app)}</b></div>`,
      foot: foot(btn('Check the disk', 'start-run', 'pri'), back),
    };
  }
  if (app.box === 'raspberry-pi') {
    const d = app.disks.list.find((x) => x.id === app.disk);
    const ok = !!a.disk_erased;
    return {
      cur: 6,
      nocmd: 'next: skyctl-imager --json --box raspberry-pi --real-disks --elevate flash <release> --disk <id> --settings <tmp>/settings.json --i-understand-disk-erased',
      body: `<h1>Erase this card and write the system</h1><p class="lead">One run, about 15 minutes. Read this before you go on.</p>
<div class="kv"><span>System</span><b>${sysName}, checked</b><span>Disk</span><b>${h(d?.model ?? '')} <span class="mono">${h(app.disk ?? '')}</span> &middot; ${gb(d?.size_bytes ?? 0)}</b><span>Your settings</span><b>${summary(app)}</b></div>
<div class="acklist mt">${ackBox('disk_erased', 'Everything on this disk is erased and replaced by the new system.', ok)}</div>`,
      foot: foot(ok ? btn('Erase and write', 'start-run', 'danger') : dis('Erase and write'), back, ok ? '' : 'Tick the box first.'),
    };
  }
  const existing = app.cm4.backupMode === 'existing';
  const ok = !!a.disk_erased && !!a.keep_backup && (existing ? !!app.cm4.existingBackup : !!app.cm4.backupTo || !!env.simArgs);
  const label = app.action === 'backup' ? 'Back up' : existing ? 'Check the backup, erase and write' : 'Back up, check, erase and write';
  void env;
  const choice = `<div class="stephd">Which backup?</div>
<div class="disks">
<button class="dk ${existing ? '' : 'on'}" data-act="backup-mode" data-id="new"><span class="radio ${existing ? '' : 'on'}" style="margin-top:2px"></span><div class="tx"><b>Make a new backup in this run</b><small>The whole disk is read and checked first; then ${'10'} seconds in which Stop writes nothing; then the box is erased.</small></div></button>
<button class="dk ${existing ? 'on' : ''}" data-act="backup-mode" data-id="existing"><span class="radio ${existing ? 'on' : ''}" style="margin-top:2px"></span><div class="tx"><b>Use an existing backup</b><small>${existing && app.cm4.existingBackup ? `<span class="mono">${h(app.cm4.existingBackup)}</span>` : 'A backup folder made by SkyCtl Imager for this unit. It is checked (checksums, this box, looks like its stock system) before anything is erased, and the result is shown.'}</small></div></button>
</div>${!existing ? `<div class="row mt6"><span class="small">Back up into: ${app.cm4.backupTo ? `<span class="mono">${h(app.cm4.backupTo)}</span>` : '<b>not chosen yet</b>'} (needs about ${gb(needBackupBytes(app.box ?? ''))} free)</span><button class="btn sm" data-act="pick-backup-to">${app.cm4.backupTo ? 'Change&hellip;' : 'Choose a folder&hellip;'}</button></div>` : ''}${existing ? `<div class="row mt6"><button class="btn sm" data-act="pick-existing-backup">${app.cm4.existingBackup ? 'Change the backup folder&hellip;' : 'Choose the backup folder&hellip;'}</button><span class="small">A unit that a first write changed is no longer the unit of its own old backup: this tool remembers what it wrote and accepts the same stock backup again, and says so.</span></div>` : ''}
<div class="row mt6"><span class="small">USB 3 firmware: ${app.cm4.firmwareFrom ? `from <span class="mono">${h(app.cm4.firmwareFrom)}</span>` : 'from the backup used in this run'}</span><button class="btn sm" data-act="pick-fw-folder">${app.cm4.firmwareFrom ? 'Change&hellip;' : 'Choose a stock backup&hellip;'}</button>${app.cm4.firmwareFrom ? '<button class="btn sm" data-act="clear-fw">Clear</button>' : ''}</div>`;
  return {
    cur: 5,
    nocmd: 'next: skyctl-imager --json --box asiair-plus-cm4 --real-usb --real-disks --elevate flash <release> --backup-to <Backups> --settings <tmp>/settings.json --i-understand-disk-erased',
    body: `<h1>Back up, check, then erase and write</h1><p class="lead">One run, about 35 minutes. Read this before you go on.</p>
<div class="kv"><span>System</span><b>${sysName}, checked</b><span>Box</span><b>${h(boxName(app))}</b><span>Your settings</span><b>${summary(app)}</b><span>1. Back up</span><b>${existing ? 'not now: the backup you chose is used' : `the whole 31.3 GB disk to ${app.cm4.backupTo ? h(app.cm4.backupTo) : 'the folder you choose below'}, then read back (about 18 min)`}</b><span>2. Check the backup</span><b>it must be whole, of this unit, readable, and ZWO's own system. <span class="badge info">If not, the run stops</span></b><span>3. Erase and write</span><b>${h(gb(app.chosen?.imageBytes ?? 6.5e9))}, then read back every byte (about 10 min)</b></div>
${choice}
<div class="acklist mt">
${ackBox('disk_erased', "Once the backup passes its check, everything on the box's disk is erased and replaced by the new system.", !!a.disk_erased)}
${ackBox('keep_backup', 'I keep the backup of this unit: it is the only way back to ZWO\'s system.', !!a.keep_backup)}
</div>`,
    foot: foot(ok ? btn(label, 'to-prepare', 'danger') : dis(label), back, ok ? '' : existing && !app.cm4.existingBackup ? 'Choose the backup folder, then tick both.' : !existing && !app.cm4.backupTo && !env.simArgs ? 'Choose where the backup goes, then tick both.' : 'Tick both first.'),
  };
}

export function prepareScreen(app: App): Frame {
  const restore = app.action === 'restore';
  const backupOnly = app.action === 'backup';
  const cmd = restore ? 'restore <folder>' : backupOnly ? 'backup' : app.action === 'verify' ? 'verify --on-disk' : app.cm4.backupMode === 'existing' ? 'flash --backup' : 'flash --backup-to';
  return {
    cur: restore ? 4 : 6,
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
<li>Press "${restore ? 'Next' : 'Look for the box'}". You can let go once the box is found.</li>
</ol>
<div class="note warn"><span class="tri"></span><b>On a Mac</b>, a "disk not readable" message may appear when the box shows up. Press <b>Ignore</b>. Never press Initialize.</div>
</div></div>`,
    foot: foot(btn(restore ? 'Next' : 'Look for the box', restore ? 'to-confirm' : 'start-run', 'pri')),
  };
}

export function dlmodeScreen(app: App): Frame {
  const running = !!app.run && !app.run.error && !app.run.result;
  return {
    cur: 5,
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
    cur: 6,
    nocmd: 'next: skyctl-imager --json --box asiair-plus-rk3568 --real-usb flash <release> --settings <tmp>/settings.json --i-understand-no-way-back',
    body: `<h1>There is no way back with this tool</h1><p class="lead">The dry run passed: every write fits the box's partition table. Before the first write, read and accept all three.</p>
<div class="redblock"><b class="t"><span class="tri bad"></span>ZWO's system cannot be put back by SkyCtl Imager</b><p>This box cannot be backed up over its download mode. If you want ZWO's system again later, ZWO has to recover the box for you.</p></div>
<div class="acklist mt">
${ackBox('no_backup', 'No backup of the box\'s own system is made. This tool cannot put it back.', !!a.no_backup)}
${ackBox('revert_via_zwo', 'To go back to ZWO\'s system you must contact ZWO for a recovery.', !!a.revert_via_zwo)}
${ackBox('pictures_erased', 'The picture partition (Data storage) is erased.', !!a.pictures_erased)}
</div>
<div class="form mt" style="grid-template-columns:1fr"><div><span class="lbl">Type "I understand"</span><div class="in" style="max-width:320px"><input id="f-typed" data-f="typed" value="${h(app.typed)}" placeholder="I understand" autocomplete="off" spellcheck="false"></div></div></div>
<div class="note">First, the unit's <b>fingerprint</b> (its first 32 MiB) is kept in Documents/SkyCtl Imager/Fingerprints. It is not a backup; it is the only thing that can rebuild the start of THIS box if a write goes badly wrong. Keep a copy off this computer.</div>`,
    foot: foot(ok ? btn('Write, no way back', 'start-run', 'danger') : dis('Write, no way back'), back, ok ? '' : 'Tick all three and type "I understand" first.'),
  };
}

export function disksScreen(app: App): Frame {
  const d = app.disks;
  const rows = d.list
    .map((x) => {
      const on = app.disk === x.id;
      const inner = `<span class="radio ${on ? 'on' : ''}" style="margin-top:2px;${x.eligible ? '' : 'border-style:dashed'}"></span><div class="tx"><b>${h(x.model || 'Disk')}</b> <span class="mono">${h(x.id)}</span><small ${x.eligible ? '' : 'class="no"'}>${x.eligible ? `${h(x.bus.toUpperCase())}${x.volumes.length ? ' &middot; volume "' + h(x.volumes.join('", "')) + '" mounted (it will be unmounted)' : ''}` : 'Not eligible: ' + h(x.reasons.join('; '))}</small></div><span class="sz">${gb(x.size_bytes)}</span>`;
      return x.eligible ? `<button class="dk ${on ? 'on' : ''}" data-act="pick-disk" data-id="${h(x.id)}">${inner}</button>` : `<div class="dk off">${inner}</div>`;
    })
    .join('');
  const status = d.state === 'loading' ? '<p class="small mt">Reading the disks&hellip;</p>' : d.error ? `<div class="note warn mt"><span class="tri"></span>${h(d.error)}</div>` : d.list.length === 0 && d.state === 'ready' ? '<div class="note warn mt"><span class="tri"></span>No disk found. Plug in the card or drive and look again.</div>' : '';
  return {
    cur: 5,
    cmd: 'skyctl-imager --json --box raspberry-pi --real-disks disks',
    ev: d.state === 'ready' ? `result: disks (${d.list.length})` : '',
    body: `<h1>Which card or drive?</h1><p class="lead">Plug the SD card (in a USB reader) or the USB SSD into this computer. Everything on the one you choose is erased.</p>
<div class="disks">${rows}</div>${status}
<div class="row mt">${btn('Look again', 'refresh-disks', 'sm')}<span class="small">The list is read again just before writing: if the disk changed, nothing is written.</span></div>`,
    foot: foot(app.disk ? btn('Next', 'next', 'pri') : dis('Next'), back, app.disk ? '' : 'Choose a disk first. There is no default.'),
  };
}

export function chooseBackupScreen(app: App): Frame {
  const rows = app.backups.map((f) => {
    const on = app.folder === f.path;
    return `<button class="dk ${on ? 'on' : ''}" data-act="pick-folder-row" data-id="${h(f.path)}"><span class="radio ${on ? 'on' : ''}" style="margin-top:2px"></span><div class="tx"><b>${h(f.name)}</b><small>${new Date(f.modified * 1000).toLocaleString()}</small></div></button>`;
  }).join('');
  const ok = app.folderOk;
  return {
    cur: 3,
    cmd: app.folder ? showCommand(['--json', '--box', app.box ?? '', 'verify', app.folder]) : undefined,
    body: `<h1>Which backup?</h1><p class="lead">A backup made by SkyCtl Imager. It is checked against its checksums before anything is asked of the box.</p>
<div class="disks">${rows || '<div class="dk"><div class="tx"><b>No backup found</b><small>in Documents/SkyCtl Imager/Backups</small></div></div>'}</div>
<div class="row mt">${btn('Another folder&hellip;', 'choose-backup-folder', 'sm')}</div>
${ok?.checking ? '<div class="note mt">Checking the backup&hellip;</div>' : ok ? `<div class="note ${ok.ok ? '' : 'bad'} mt">${h(ok.message)}</div>` : ''}`,
    foot: foot(ok?.ok ? btn('Next', 'next', 'pri') : dis('Next'), back, ok?.ok ? '' : 'Choose a backup that checks.'),
  };
}

export function rescueFpScreen(app: App): Frame {
  const rows = app.fingerprints.map((f) => {
    const on = app.folder === f.path;
    return `<button class="dk ${on ? 'on' : ''}" data-act="pick-folder-row" data-id="${h(f.path)}"><span class="radio ${on ? 'on' : ''}" style="margin-top:2px"></span><div class="tx"><b>${h(f.name)}</b><small>${new Date(f.modified * 1000).toLocaleString()}</small></div>${on && app.folderOk?.ok ? '<span class="badge ok">Matches its checksum</span>' : ''}</button>`;
  }).join('');
  const ok = app.folderOk;
  return {
    cur: 3,
    cmd: 'skyctl-imager --json verify <fingerprint folder>  ·  skyctl-imager --json rescue-loader',
    body: `<h1>This box's own fingerprint</h1><p class="lead">The rescue writes back the start of THIS box from the fingerprint taken before its first install. Nothing else can rebuild it.</p>
<div class="disks">${rows || '<div class="dk"><div class="tx"><b>No fingerprint found</b><small>in Documents/SkyCtl Imager/Fingerprints</small></div></div>'}
<button class="dk" data-act="choose-fp-folder"><span class="radio" style="margin-top:2px"></span><div class="tx"><b>Another folder&hellip;</b><small>A copy you kept elsewhere (another drive, a cloud folder)</small></div></button></div>
${ok?.checking ? '<div class="note mt">Checking the fingerprint and the loader&hellip;</div>' : ok ? `<div class="note ${ok.ok ? '' : 'bad'} mt">${h(ok.message)}</div>` : ''}
<div class="note warn"><span class="tri"></span>No fingerprint of this box? Then the rescue cannot help and <b>ZWO is needed</b>. A fingerprint of another unit is refused once the box answers.</div>`,
    foot: foot(ok?.ok ? btn('Next', 'next', 'pri') : dis('Next'), back, ok?.ok ? '' : 'Choose a fingerprint that checks.'),
  };
}

export function ackRescueScreen(app: App): Frame {
  const a = app.acks;
  const running = !!app.run && !app.run.error && !app.run.result;
  const ok = !!a.r1 && !!a.r2 && !!a.r3;
  return {
    cur: 4,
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

export function runFrame(app: App, env: { backups: string }): Frame {
  const r = app.run;
  if (!r) return { cur: 1, body: '', foot: '' };
  void env;
  const flow = flowOf(app.box, app.action);
  const scr = runScreen(r);
  const now = app.now;
  const cmd = showCommand(r.argv, app.info?.app_home);
  const ev = r.last ? evText(r.last) : '';
  const stepFor = (kind: string): number => {
    if (flow === 'cm4') return { waiting: 6, elevation: 6, backup: 7, gate: 8, write: 9, readback: 9, done: 10, working: 6, fail: 6, rescue: 9 }[kind] ?? 6;
    if (flow === 'rk') return { waiting: 7, elevation: 7, backup: 7, gate: 7, write: 7, readback: 7, done: 8, working: 7, fail: 7, rescue: 7 }[kind] ?? 7;
    if (flow === 'pi') return { waiting: 6, elevation: 6, backup: 6, gate: 6, write: 6, readback: 6, done: 7, working: 6, fail: 6, rescue: 6 }[kind] ?? 6;
    if (flow === 'restore') return { waiting: 5, elevation: 5, backup: 5, gate: 5, write: 5, readback: 5, done: 6, working: 5, fail: 5, rescue: 5 }[kind] ?? 5;
    if (flow === 'rescue') return { waiting: 4, elevation: 4, backup: 5, gate: 5, write: 5, readback: 5, done: 6, working: 5, fail: 4, rescue: 5 }[kind] ?? 5;
    return 5;
  };
  const base = { cmd, ev };
  if (scr === 'bootfiles') return bootFilesFrame(app, base, stepFor('waiting'));
  if (scr === 'verify') return verifyFrame(app, base, stepFor('working'));
  if (scr === 'fail') return failFrame(app, base, stepFor);
  if (scr === 'done') return doneFrame(app, base, stepFor('done'));
  const cur = stepFor(scr);
  const stopBtn = btn('Stop', 'stop');
  switch (scr) {
    case 'waiting':
    case 'elevation': {
      const t = (c: string): string => (c in r.stages ? mmss(r.stages[c]) : '');
      const seen = 'rpiboot_rom_seen' in r.stages;
      const served = 'rpiboot_files_served' in r.stages;
      const disk = 'rpiboot_disk_seen' in r.stages || 'disk_selected' in r.stages;
      const mac = r.warnings.some((w) => w.code === 'macos_unreadable_dialog');
      const checks =
        flow === 'cm4' || flow === 'restore'
          ? `<div class="checks">
<div class="ck ${seen ? '' : 'run'}"><span class="mk">${seen ? '&#10003;' : ''}</span><div class="tx">Module seen on USB (first time)<small>Its ROM asked for the first boot file; it was sent.</small></div><span class="val">${t('rpiboot_rom_seen')}</span></div>
<div class="ck ${served ? '' : seen ? 'run' : 'todo'}"><span class="mk">${served ? '&#10003;' : seen ? '' : '2'}</span><div class="tx">Boot files served<small>Raspberry Pi's mass-storage loader, checked by SHA-256.</small></div><span class="val">${t('rpiboot_files_served')}</span></div>
<div class="ck ${disk ? '' : served ? 'run' : 'todo'}"><span class="mk">${disk ? '&#10003;' : served ? '' : '3'}</span><div class="tx">Waiting for the module's disk (second time)<small>It appears as "mmcblk0 Media" on a Mac, "RPi-MSD" on Linux.</small></div><span class="val">${t('rpiboot_disk_seen')}</span></div>
<div class="ck ${r.elevate === 'granted' ? '' : r.elevate === 'asking' ? 'run' : 'todo'}"><span class="mk">${r.elevate === 'granted' ? '&#10003;' : r.elevate === 'asking' ? '' : '4'}</span><div class="tx">Ask for the right to read and write that disk<small>Your computer asks you, once for this whole run.</small></div></div>
</div>
<div class="note warn"><span class="tri"></span><b>On a Mac</b>: if "The disk you inserted was not readable" appears, press <b>Ignore</b>, never Initialize. The BOOT and ASIAIR volumes may also appear on the desktop: leave them; they are unmounted before anything is read.${mac ? ' <b>That message was reported just now.</b>' : ''}</div>`
          : `<div class="note">${h(r.prompts.at(-1)?.message ?? 'Looking for the box and the disk.')}</div>`;
      const overlay =
        scr === 'elevation'
          ? `<div class="scrim"><div style="width:420px;color:var(--fg);background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:14px 16px"><b style="font-size:15px">The box was found</b><p style="color:var(--muted);margin:6px 0 0">Reading its whole disk, and later writing it, needs administrator rights. <b style="color:var(--fg)">The prompt is your computer's own</b>: SkyCtl Imager never sees your password and never keeps it. It is asked once for this run, only for this disk.</p><p class="small" style="margin-top:8px">Cancel the prompt: nothing is read or written, and you can try again.</p></div></div>`
          : '';
      return {
        cur, ...base, overlay,
        ev: scr === 'elevation' ? "waiting for the system's permission" : ev,
        body: `<h1>Looking for the box</h1><p class="lead">The module starts in two steps; the computer sees it twice. This takes up to a minute.</p>
<div class="two"><div class="pic">${cm4Drawing(scr === 'elevation' || disk ? 'found' : 'wait')}</div>
<div class="ins">${checks}
<div class="wait"><span class="spin"></span><div><b>Waiting for the module&hellip;</b><span>${r.wait ? `${mmss(r.wait.elapsed + Math.floor((app.now - r.wait.at) / 1000))} of up to ${mmss(r.wait.limit)}` : 'Nothing after 2 minutes: we will say what to check.'}</span></div><span class="sp"></span>${btn('Stop', 'stop', 'sm')}</div>
${planPanel(app)}
</div></div>`,
        foot: foot(dis('Next'), dis('Back'), 'Goes on by itself when the module is found.'),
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
      return {
        cur, ...base,
        body: `<h1>Backing up the box</h1><p class="lead">A full copy of the module's ${gb(total || 31.3e9)} disk, read back and checked. Nothing is written to the box until the backup passes its check.</p>
<div class="nums"><div><small>${r.phase === 'backup' ? 'Read' : 'Checked'}</small><span class="big">${gb(doing?.done ?? 0)}</span></div><div><small>of</small><b style="font-size:28px;font-weight:700;color:var(--muted)">${gb(doing?.total ?? 0)}</b></div><div><small>Speed</small><b>${bps ? Math.round(bps / 1e6) + ' MB/s' : '&hellip;'}</b></div><div><small>Time left in this phase</small><b>${etaText(remain, bps)}</b></div></div>
<div class="prog"><i style="width:${Math.round(fracOf(doing) * 100)}%"></i></div>
<div class="phases mt">
${phaseRow(bkDone ? 'done' : 'now', 1, 'Read the whole disk', 'into backup.img.zst, compressed as it goes', `${gb(bk?.done ?? 0)} / ${gb(bk?.total ?? 0)}`, bar(fracOf(bk), bkDone))}
${phaseRow(vb ? 'now' : 'todo', 2, 'Read the backup back', 'SHA-256 of the file and of the disk\'s bytes', vb ? `${gb(vb.done)} / ${gb(vb.total)}` : 'about 3 min', vb ? bar(fracOf(vb)) : '')}
${phaseRow('todo', 3, 'Check it meets expectations', "this unit, readable, ZWO's own system, firmware found", 'under a minute', '')}
${phaseRow('todo', 4, 'Erase and write, then read back', '', 'about 10 min', '')}
</div>
<div class="note">Saved in <span class="mono">${h(folder || 'Documents/SkyCtl Imager/Backups/…')}</span>. The board is USB 2: this is normal. Keep this computer awake and the cable still.</div>`,
        foot: foot(stopBtn, dis('Back'), 'Stop: the box is untouched; the partial backup is deleted.'),
      };
    }
    case 'gate': {
      const g = r.gate!;
      const left = r.pause;
      const ck = g.checks.map((c) => `<div class="ck"><span class="mk">&#10003;</span><div class="tx">${h(c.message)}</div></div>`).join('');
      return {
        cur, ...base,
        body: `<h1>The backup meets expectations</h1><p class="lead">It is a whole, readable copy of ZWO's own system on this unit: your way back. Nothing has been erased yet.</p>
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
      const hasBackup = !!r.phases['backup'] || r.argv.includes('--backup-to');
      const donePh = hasBackup
        ? `${phaseRow('done', 1, 'Back up and read back', `${gb(r.phases['backup']?.total ?? 0)}, kept`, dur(r.phases['backup']?.startedAt, r.phases['verify_backup']?.endedAt), '')}${phaseRow('done', 2, 'Check it meets expectations', 'all checks passed', dur(r.phases['verify_backup']?.endedAt, r.phases['write']?.startedAt), '')}`
        : '';
      const o = hasBackup ? 2 : 0;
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
  const started = new Set(r.steps.map((x) => x.code));
  const finished = new Set(r.steps.filter((x) => x.elapsed !== undefined).map((x) => x.code));
  const cur = r.steps.at(-1);
  const rows = r.plan.steps
    .map((st) => {
      const state = finished.has(st.code) ? 'done' : started.has(st.code) && cur?.code === st.code ? 'now' : started.has(st.code) ? 'done' : 'todo';
      const mark = state === 'done' ? '&#10003;' : state === 'now' ? '' : '&middot;';
      const took = r.steps.find((x) => x.code === st.code && x.elapsed !== undefined);
      return `<div class="ck ${state === 'now' ? 'run' : state === 'todo' ? 'todo' : ''}"><span class="mk">${mark}</span><div class="tx">${h(st.message)}</div><span class="val">${took ? (took.elapsed ?? 0) + ' s' : ''}</span></div>`;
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
  const list = (a?.paths ?? []).map((p) => `<li class="mono">${h(p)}</li>`).join('');
  return {
    cur: 6,
    nocmd: 'skyctl-imager --json --elevate check-access <the drive files>',
    body: checking
      ? `<h1>Checking that the app can read your drive</h1><p class="lead">The write runs with administrator rights, and macOS can keep even that out of an external drive. This one short check reads the start, middle and end of these files, and asks for your computer's password once.</p><ul class="do">${list}</ul><div class="wait"><span class="spin"></span><div><b>Reading them&hellip;</b></div></div>`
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
    app.box === 'asiair-plus-cm4'
      ? `<ol class="do" style="max-width:720px">
<li class="ok">Unplug the 12 V supply and the USB-C cable.</li>
<li class="ok">Take the paper clip or jumper off the nRPIBOOT pads, and close the case.</li>
<li class="ok">${restoreDone ? 'Plug the 12 V supply back in: the box starts ZWO\'s system again.' : 'Plug an <b>Ethernet</b> cable into your router, then the 12 V supply.<small>The first start takes 2 to 4 minutes (it applies your settings and grows the data partition).</small>'}</li></ol>`
      : app.box === 'asiair-plus-rk3568'
        ? '<ol class="do" style="max-width:720px"><li class="ok">The box restarts by itself.</li><li class="ok">Plug an <b>Ethernet</b> cable into your router and wait 2 to 4 minutes for the first start.</li></ol>'
        : '<ol class="do" style="max-width:720px"><li class="ok">Eject the card or drive, put it in the Raspberry Pi and power it on.</li><li class="ok">Plug an <b>Ethernet</b> cable into your router. The first start takes 2 to 4 minutes.</li></ol>';
  const doneSteps = r.nextSteps && r.nextSteps.steps.length ? `<ol class="do" style="max-width:720px">${r.nextSteps.steps.map((x) => `<li class="ok">${h(x)}</li>`).join('')}</ol>` : steps;
  let find = '';
  if (!restoreDone) {
    if (d.lookup === 'found') {
      find = `<div class="wait ok" style="margin-top:14px"><span class="dot">&#10003;</span><div><b>Found at ${h(name)}.local (${h(d.ip ?? '')})</b><span>It answered ${mmss(d.seconds ?? 0)} after we started looking. SSH: <span class="mono" style="color:var(--fg)">ssh astro@${h(name)}.local</span></span></div><span class="sp"></span>${kind === 'skyctl' ? btn('Open SkyCtl', 'open-skyctl', 'pri') : ''}</div>`;
    } else if (d.lookup === 'notfound') {
      find = `<div class="wait bad" style="margin-top:14px"><span class="dot warn">!</span><div><b>${h(name)}.local did not answer in 5 minutes</b><span>Check the Ethernet cable and the box's light; your router's list of devices also shows it.</span></div><span class="sp"></span>${btn('Look again', 'look-again', 'sm')}</div>`;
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
<div class="card"><b>Not found?</b><small>We look for 5 minutes. Check the Ethernet cable and the box's light; your router's list of devices also shows it.</small></div>
<div class="card"><b>In the field, over its hotspot</b><span class="mono">${h(app.settings.hotspotName)} &rarr; http://10.42.0.1:8080</span><small>${app.box === 'asiair-plus-cm4' ? 'The external antenna is used from the second start.' : 'Join the hotspot from a phone or laptop.'}</small></div></div>`}
${common}`,
    foot: foot(btn('Done', 'finish'), restoreDone ? '' : btn('Write another box', 'another'), restoreDone ? '' : '"Write another box" suggests a new name.'),
  };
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
  const ov = app.override.open ? overrideDialog(app) : '';
  switch (f.kind) {
    case 'gate': {
      const checks = (r.gate?.checks ?? [])
        .map((c) => `<div class="ck ${c.ok ? '' : 'bad'}"><span class="mk">${c.ok ? '&#10003;' : '!'}</span><div class="tx">${h(c.message)}</div><span class="val">${c.ok ? 'checked' : c.overridable === false ? 'cannot be overridden' : 'failed'}</span></div>`)
        .join('');
      return {
        ...ctx,
        overlay: ov,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing has been written to the box. It is exactly as it was, and the backup is kept.</p>
<div class="checks">${checks}</div>${tool}`,
        foot: foot(`${f.overridable ? link('Use it anyway&hellip;', 'override-open') : ''}${btn('Install with an earlier backup&hellip;', 'earlier-backup')}${btn('Stop', 'finish', 'pri')}`, dis('Back')),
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
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written to the box. The backup of this run was kept and is good, but this unit no longer runs ZWO's system, so the USB 3 firmware is not in it. Point to the backup of the <b>stock system</b> (made before the first write) and the write goes on with the backup you have: no new backup is made.</p>${redblock}${tool}`,
        foot: foot(btn('Choose the stock backup folder&hellip;', 'fw-and-retry', 'pri'), btn('Stop', 'finish')),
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
    case 'no_box':
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was read or written.</p>${redblock}
<div class="stephd" style="margin-top:14px">Check, then look again</div>
${flow === 'rk' ? '<ol class="do"><li>The USB-C cable carries data (many cables only charge) and is plugged straight into this computer.</li><li>Unplug the power, hold the reset button, plug the cable and then the power, and release after 3 seconds.</li></ol>' : '<ol class="do"><li>The paper clip touches both nRPIBOOT pads while the 12 V goes in (the pads at the corner, by the screw and the microSD slot).</li><li>The cable carries data. Many USB-C cables only charge: try another one.</li><li>Unplug the 12 V, keep the pads shorted, and plug it in again now.</li><li>Plug the cable straight into this computer, not through a hub or a dock if you can.</li></ol>'}${tool}`,
        foot: foot(btn(f.button.label, 'retry', 'pri')),
      };
    case 'wrong_disk':
      return { ...ctx, body: `<h1>${h(f.title)}</h1><p class="lead">Nothing was written. Every disk is checked again just before the first write, and this one changed.</p>${redblock}<div class="note mt">Was a card swapped, or a drive plugged in? Choose the disk again: the list is read fresh.</div>${tool}`, foot: foot(btn(f.button.label, 'choose-disk-again', 'pri')) };
    case 'usb_drop': {
      const wr = r.phases['write'];
      return {
        ...ctx,
        body: `<h1>${h(f.title)}</h1><p class="lead">${wr ? `The write stopped at ${gb(wr.done)} of ${gb(wr.total)}. ` : ''}The box will not start like this, but nothing is lost: <b>the backup made in this run is kept</b> and you can write again.</p>${redblock}${tool}
<div class="stephd" style="margin-top:14px">Before you write again</div>
<ol class="do"><li>Check the cable at both ends; prefer a port on this computer over a dock or hub.</li><li>Keep this computer awake (plugged in, sleep off).</li><li>Power the box off and on again${flow === 'cm4' ? ' with the nRPIBOOT pads shorted' : ''}.</li></ol>`,
        foot: foot(btn(f.button.label, 'write-again', 'pri'), flow === 'cm4' ? btn('Put the backup back instead', 'restore-instead') : '', flow === 'cm4' ? 'Uses the backup of this run; no new backup.' : ''),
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

export function overrideDialog(app: App): string {
  const r = app.run;
  const g = r?.gate;
  const failed = (g?.checks ?? []).filter((c) => !c.ok);
  const o = app.override;
  const allTicked = failed.length > 0 && failed.every((_, i) => o.ticks[i]);
  const codeOk = !!g && o.code.trim().toLowerCase() === g.identity8.toLowerCase() && g.identity8.length === 8;
  const rows = failed.map((c, i) => `<button class="chk ${o.ticks[i] ? 'on' : ''}" data-act="override-tick" data-i="${i}"><span class="bx">${o.ticks[i] ? '&#10003;' : ''}</span><span>${h(c.message)}</span></button>`).join('');
  return `<div class="scrim"><div class="danger-dlg">
<b class="t"><span class="tri bad"></span>Erase the box with a backup that failed its checks?</b>
<p>If you go on, this backup may <b>not</b> bring ZWO's system back. SkyCtl Imager keeps it, but cannot promise it is a way back. Tick each one:</p>
<div class="acklist">${rows}</div>
<div class="row mt"><div style="flex:1"><span class="lbl">Type this backup's code: <span class="mono" style="color:var(--fg);font-size:14px;letter-spacing:.08em">${h(g?.identity8 ?? '')}</span></span><div class="in" style="max-width:220px;font-family:ui-monospace,Menlo,monospace"><input id="f-ovcode" data-f="ovcode" value="${h(o.code)}" maxlength="8" autocomplete="off" spellcheck="false"></div></div></div>
<p class="small">The code is the start of this backup's identity: it makes sure you mean this backup and no other.</p>
<div class="row mt"><span class="sp"></span>${btn('Cancel', 'override-close')}${allTicked && codeOk ? btn('Erase with this backup', 'override-go', 'danger') : dis('Erase with this backup')}</div>
<p class="why" style="text-align:right">Tick every line and type the whole code first.</p>
</div></div>`;
}

// ---------------------------------------------------------------- fatal

export function fatalFrame(app: App): Frame {
  return {
    cur: 1,
    body: `<h1>SkyCtl Imager cannot start</h1><p class="lead">The command line that does the work is missing or is another version.</p><div class="redblock"><b class="t">${h(app.fatal ?? '')}</b><p class="mono" style="color:var(--muted)">${h(app.info?.cli_path ?? '')}</p></div>`,
    foot: foot(''),
  };
}

export { installCm4 };
