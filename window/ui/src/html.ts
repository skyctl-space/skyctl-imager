// Small HTML helpers and the line drawings of the mockups. Everything that comes from outside
// (names, messages, paths) goes through `h`: the page never inserts text it did not escape.

export const h = (s: unknown): string =>
  String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');

export const btn = (label: string, act: string, cls = '', data = ''): string =>
  `<button class="btn ${cls}" data-act="${act}" ${data}>${label}</button>`;
export const dis = (label: string): string => `<button class="btn dis" disabled>${label}</button>`;

export const smallBox = `<svg viewBox="0 0 92 64" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="6" y="18" width="80" height="38" rx="6"/><path d="M12 18 L18 9 H74 L80 18"/><circle cx="18" cy="37" r="2"/><rect x="26" y="34" width="10" height="5" rx="2.5"/><circle cx="46" cy="37" r="4"/><circle cx="58" cy="37" r="2.5"/><circle cx="66" cy="37" r="2.5"/><circle cx="74" cy="37" r="2.5"/></svg>`;
export const cardBox = `<svg viewBox="0 0 92 64" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="6" y="14" width="80" height="42" rx="6"/><path d="M58 14 v-8 h16 l4 4 v4"/><path d="M62 9h2M67 9h2"/><circle cx="20" cy="35" r="3"/><circle cx="32" cy="35" r="3"/></svg>`;

const ic = (inner: string): string =>
  `<svg width="22" height="22" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">${inner}</svg>`;
export const icons = {
  install: ic('<rect x="3" y="4" width="14" height="12" rx="2"/><path d="M6.5 10.5 9 13l4.5-5"/>'),
  backup: ic('<path d="M10 3v9M6.5 8.5 10 12l3.5-3.5"/><path d="M3.5 13v2.5h13V13"/>'),
  restore: ic('<path d="M4 10a6 6 0 1 0 2-4.5"/><path d="M4 3.5V7h3.5"/>'),
  finger: ic('<path d="M5 2.5h6.5L15 6v11.5H5z"/><path d="M11.5 2.5V6H15"/><path d="M7.5 10h5M7.5 13h3.5"/>'),
  rescue: ic('<circle cx="10" cy="10" r="7"/><circle cx="10" cy="10" r="3"/><path d="M5 5l2.8 2.8M15 5l-2.8 2.8M5 15l2.8-2.8M15 15l-2.8-2.8"/>'),
  file: ic('<path d="M5 2.5h6.5L15 6v11.5H5z"/><path d="M11.5 2.5V6H15"/>'),
  skyctl: '<img src="logo-mark.svg" alt="" style="width:26px;height:26px">',
  linux: ic('<rect x="3" y="4" width="14" height="12" rx="2"/><path d="M6 8.5l2.2 1.8L6 12M10 12.5h4"/>'),
};

export function cm4Drawing(state: 'short' | 'wait' | 'found' | 'idle'): string {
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

export const rkDrawing = (): string => `<svg viewBox="0 0 360 290" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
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

export const maskromDrawing = (): string => `<svg viewBox="0 0 360 290" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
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

export const piDrawing = (): string => `<svg viewBox="0 0 360 260" fill="none" stroke="#cdc5c0" stroke-width="1.4" font-family="system-ui" font-size="11">
  <rect x="40" y="40" width="70" height="96" rx="6"/><path d="M40 60 h-6 v12 h6"/><text x="75" y="156" fill="#cdc5c0" stroke="none" text-anchor="middle">SD card</text>
  <rect x="180" y="50" width="140" height="70" rx="8"/><text x="250" y="90" fill="#cdc5c0" stroke="none" text-anchor="middle">USB card reader or SSD</text>
  <path d="M250 120 V190" stroke-width="3"/><rect x="190" y="190" width="120" height="34" rx="4"/><text x="250" y="211" fill="#cdc5c0" stroke="none" text-anchor="middle">this computer</text>
</svg>`;
