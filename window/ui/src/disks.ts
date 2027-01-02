// "Which card or drive?": the disks that can be chosen come first; the others sit under a closed fold, each with
// ONE short reason (the most telling). The full list of reasons stays in the command line's --json output.

import type { DiskRow } from './state.ts';
import { gb } from './model.ts';

/** What to call an offered disk: its bus, or (for this computer's own slot) one plain label. */
export function diskKind(d: DiskRow): string {
  return d.builtin_slot ? "this computer's SD card slot" : d.bus.toUpperCase();
}

/** The one short, plain reason a disk is not offered. `min` and `max` are the box's size limits, when known; `minLabel` is the smallest size as it is sold (32 for "32 GB"), said instead of `min` when the box has one. */
export function whyNot(d: DiskRow, min?: number, max?: number, minLabel?: number): string {
  const codes = d.codes ?? [];
  const has = (...c: string[]): boolean => c.some((x) => codes.includes(x));
  if (has('system_disk', 'system_mount', 'internal')) return "this computer's own disk";
  if (d.bus === 'virtual') return 'a disk image';
  if (has('bus')) return 'not a USB or SD disk';
  if (has('too_large')) return `too big for this box (${gb(d.size_bytes)}${max ? `, at most ${gb(max)}` : ''})`;
  if (has('too_small')) return `too small${minLabel ? ` (at least ${minLabel} GB)` : min ? ` (at least ${gb(min)})` : ''}`;
  if (has('not_removable')) return 'not a removable or external disk';
  if (has('read_only')) return "read only: check the card's lock switch";
  if (has('image_too_big')) return 'too small for this system';
  if (has('layout_risk')) return d.reasons[codes.indexOf('layout_risk')] ?? 'its layout is not safe to write';
  return d.reasons[0] ?? 'not eligible';
}

/** The disks that can be chosen, then the ones that cannot; each keeps the order the command line gave. */
export function splitDisks(list: DiskRow[]): { offered: DiskRow[]; hidden: DiskRow[] } {
  return { offered: list.filter((d) => d.eligible), hidden: list.filter((d) => !d.eligible) };
}
