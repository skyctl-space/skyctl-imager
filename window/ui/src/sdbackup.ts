// The optional backup of a Raspberry Pi card (docs/design/library.md, section 13): offered when the card holds
// something, on by default, one click to turn it off. Where it goes: the library when one is set, else a folder
// the person picks. A blank card is not offered one.

import type { App } from './state.ts';

export interface SdBackupPlan {
  /** The card holds something (a volume is mounted): the offer is made. */
  offered: boolean;
  /** The backup will be made. */
  on: boolean;
  where: 'library' | 'folder' | 'none';
  folder?: string;
}

export function sdBackupPlan(a: App): SdBackupPlan {
  const d = a.disks.list.find((x) => x.id === a.disk);
  const offered = !!d && d.volumes.length > 0;
  const where = a.library?.state === 'ok' ? 'library' : a.sdBackup.folder ? 'folder' : 'none';
  const wanted = a.sdBackup.on ?? true;
  return { offered, on: offered && where !== 'none' && wanted, where, folder: a.sdBackup.folder };
}
