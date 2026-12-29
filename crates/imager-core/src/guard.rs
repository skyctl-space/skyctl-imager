//! The write guard: the only code that can write to a box.
//!
//! - Only partitions named in the box definition's `write_allow` (for the RK3568: `boot`,
//!   `rootfs`, `swap`, `asiair`, that is p3, p7, p8 and p5); writes go by name, never by a raw
//!   sector number from outside.
//! - Never below the write floor: the larger of the definition's fixed floor and the start of
//!   the kernel partition read from the unit's own GPT. The GPT, the loader area, `uboot` and
//!   `misc` lie below it, so the reset button keeps working whatever else goes wrong.
//! - Never outside the partition named, never past the end of the disk.
//! - The unit's GPT must agree with the box definition's fixed layout, or nothing is written.
//! - Only after the person acknowledged what the box's definition says ([`Acknowledged`]).
//!   There is no backup of the box's own system to require (the RK3568 is flash only); a box
//!   whose definition says `requires_backup` is refused outright until backups exist.
//!
//! A refused write fails before anything is sent to the box. [`Planner`] is the same rule set
//! without a device or an acknowledgement: it can only say yes or no, so `plan` can run the dry
//! run first.

use crate::boxdef::{BoxDef, ack_text};
use crate::device::{Device, WritePermit};
use crate::gpt::{Gpt, SECTOR};
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct UnitLayout {
    pub gpt: Gpt,
    pub capacity: u64,
    pub identity: String,
}

impl UnitLayout {
    pub fn part(&self, name: &str) -> Result<&crate::gpt::Partition> {
        self.gpt
            .find(name)
            .ok_or_else(|| Error::Layout(format!("no partition named {name}")))
    }
}

/// Proof that the person acknowledged everything the box's definition lists. Only
/// [`Acknowledged::new`] makes one, and it fails unless every id is there.
#[derive(Debug, Clone)]
pub struct Acknowledged {
    box_id: String,
}

impl Acknowledged {
    /// `given` are the acknowledgement ids the person accepted (the CLI's flag, or the typed
    /// confirmation, gives all of them).
    pub fn new(b: &BoxDef, given: &[String]) -> Result<Acknowledged> {
        let missing: Vec<&str> = b
            .acknowledgements
            .iter()
            .filter(|a| !given.contains(a))
            .map(|a| a.as_str())
            .collect();
        if !missing.is_empty() {
            return Err(Error::AckRequired(
                missing
                    .iter()
                    .map(|m| ack_text(m))
                    .collect::<Vec<_>>()
                    .join(" "),
            ));
        }
        if b.acknowledgements.is_empty() {
            return Err(Error::AckRequired(
                "this box lists no acknowledgements, so it cannot be written".into(),
            ));
        }
        Ok(Acknowledged {
            box_id: b.id.clone(),
        })
    }
}

/// The acknowledgements that say "there is no way back to the factory system". A restore from a
/// factory system backup (one the person imported) IS the way back, so these are not asked for it.
pub const NO_WAY_BACK_ACKS: [&str; 2] = ["no_backup", "revert_via_zwo"];

impl Acknowledged {
    /// [`Acknowledged::new`] for putting a backup back: everything the box lists except the
    /// no-way-back statements.
    pub fn new_for_restore(b: &BoxDef, given: &[String]) -> Result<Acknowledged> {
        let kept: Vec<String> = b
            .acknowledgements
            .iter()
            .filter(|a| !NO_WAY_BACK_ACKS.contains(&a.as_str()))
            .cloned()
            .collect();
        let missing: Vec<&String> = kept.iter().filter(|a| !given.contains(a)).collect();
        if !missing.is_empty() {
            return Err(Error::AckRequired(
                missing
                    .iter()
                    .map(|m| ack_text(m))
                    .collect::<Vec<_>>()
                    .join(" "),
            ));
        }
        Ok(Acknowledged {
            box_id: b.id.clone(),
        })
    }

    /// Whether the acknowledgement was given for this box.
    pub fn is_for(&self, b: &BoxDef) -> bool {
        self.box_id == b.id
    }
}

/// Reads the unit's size and GPT and checks them against the box definition.
pub fn read_unit(dev: &mut dyn Device, b: &BoxDef) -> Result<UnitLayout> {
    let capacity = dev.capacity_sectors()?;
    let gpt = crate::read_gpt(dev)?;
    check_layout(b, &gpt, capacity)?;
    let identity = crate::identity(&gpt.disk_guid, capacity);
    Ok(UnitLayout {
        gpt,
        capacity,
        identity,
    })
}

pub fn check_layout(b: &BoxDef, gpt: &Gpt, capacity: u64) -> Result<()> {
    let layout = b.layout();
    for f in &layout.fixed {
        let p = gpt
            .find(&f.name)
            .ok_or_else(|| Error::Layout(format!("no partition named {}", f.name)))?;
        if p.first_lba != f.start {
            return Err(Error::Layout(format!(
                "{} starts at {:#x}, expected {:#x}",
                f.name, p.first_lba, f.start
            )));
        }
        if let Some(s) = f.sectors
            && p.sectors() != s
        {
            return Err(Error::Layout(format!(
                "{} has {:#x} sectors, expected {:#x}",
                f.name,
                p.sectors(),
                s
            )));
        }
    }
    for name in &b.write_allow {
        let p = gpt
            .find(name)
            .ok_or_else(|| Error::Layout(format!("no partition named {name}")))?;
        if p.last_lba >= capacity {
            return Err(Error::Layout(format!(
                "{name} ends past the end of the disk"
            )));
        }
    }
    let floor = floor(b, gpt)?;
    for name in &b.write_allow {
        let p = gpt.find(name).unwrap();
        if p.first_lba < floor {
            return Err(Error::Layout(format!(
                "{name} starts below the write floor"
            )));
        }
    }
    // Partitions may not overlap one another.
    let mut parts: Vec<_> = gpt.partitions.iter().collect();
    parts.sort_by_key(|p| p.first_lba);
    for w in parts.windows(2) {
        if w[1].first_lba <= w[0].last_lba {
            return Err(Error::Layout(format!(
                "{} and {} overlap",
                w[0].name, w[1].name
            )));
        }
    }
    Ok(())
}

/// The lowest sector any write may touch.
pub fn floor(b: &BoxDef, gpt: &Gpt) -> Result<u64> {
    let kernel = gpt
        .find(&b.layout().kernel_partition)
        .ok_or_else(|| Error::Layout("no kernel partition".into()))?;
    Ok(b.layout().write_floor_lba.max(kernel.first_lba))
}

/// The guard's rules without a device: for the dry run.
pub struct Planner<'b> {
    boxdef: &'b BoxDef,
    unit: UnitLayout,
    floor: u64,
}

impl<'b> Planner<'b> {
    pub fn new(boxdef: &'b BoxDef, unit: UnitLayout) -> Result<Planner<'b>> {
        if boxdef.requires_backup {
            return Err(Error::BackupRequired(format!(
                "{} needs a full backup before any write",
                boxdef.name
            )));
        }
        let floor = floor(boxdef, &unit.gpt)?;
        Ok(Planner {
            boxdef,
            unit,
            floor,
        })
    }
    pub fn unit(&self) -> &UnitLayout {
        &self.unit
    }
    pub fn floor(&self) -> u64 {
        self.floor
    }
    /// Where a write of `len` bytes at `offset` into `part` would go; an error if it is not allowed.
    pub fn plan(&self, part: &str, offset: u64, len: u64) -> Result<u64> {
        check_write(self.boxdef, &self.unit, self.floor, part, offset, len)
    }
}

pub struct Guard<'d> {
    dev: &'d mut dyn Device,
    plan: Planner<'d>,
    _ack: Acknowledged,
}

impl<'d> Guard<'d> {
    /// Opens the guard for this unit. Refuses without the person's acknowledgement (of this box),
    /// and refuses a box that requires a backup (none can be made yet).
    pub fn open(
        dev: &'d mut dyn Device,
        boxdef: &'d BoxDef,
        ack: &Acknowledged,
    ) -> Result<Guard<'d>> {
        if ack.box_id != boxdef.id {
            return Err(Error::AckRequired(
                "the acknowledgement was given for another box".into(),
            ));
        }
        let unit = read_unit(dev, boxdef)?;
        let plan = Planner::new(boxdef, unit)?;
        Ok(Guard {
            dev,
            plan,
            _ack: ack.clone(),
        })
    }

    pub fn unit(&self) -> &UnitLayout {
        self.plan.unit()
    }

    pub fn floor(&self) -> u64 {
        self.plan.floor()
    }

    pub fn plan(&self, part: &str, offset: u64, len: u64) -> Result<u64> {
        self.plan.plan(part, offset, len)
    }

    pub fn write(&mut self, part: &str, offset: u64, data: &[u8]) -> Result<()> {
        let lba = self.plan(part, offset, data.len() as u64)?;
        self.dev.write(&WritePermit { _sealed: () }, lba, data)
    }

    /// Reads from a partition (reads are never limited by the guard).
    pub fn read(&mut self, part: &str, offset: u64, buf: &mut [u8]) -> Result<()> {
        let p = self.plan.unit().part(part)?;
        if !offset.is_multiple_of(SECTOR as u64) || offset + buf.len() as u64 > p.bytes() {
            return Err(Error::Usb("read outside the partition".into()));
        }
        let lba = p.first_lba + offset / SECTOR as u64;
        self.dev.read(lba, buf)
    }

    /// Leave download mode (the box starts by itself).
    pub fn reset(&mut self) -> Result<()> {
        self.dev.reset()
    }
}

/// The guard's rule for one write, as a pure function (tested on the real layouts).
pub fn check_write(
    b: &BoxDef,
    unit: &UnitLayout,
    floor: u64,
    part: &str,
    offset: u64,
    len: u64,
) -> Result<u64> {
    if !b.write_allow.iter().any(|a| a == part) {
        return Err(Error::Refused(format!(
            "{part} is not one of the partitions this tool may write"
        )));
    }
    let p = unit
        .part(part)
        .map_err(|_| Error::Refused(format!("no partition named {part}")))?;
    if !offset.is_multiple_of(SECTOR as u64) || !len.is_multiple_of(SECTOR as u64) || len == 0 {
        return Err(Error::Refused("a write must be whole sectors".into()));
    }
    let lba = p.first_lba + offset / SECTOR as u64;
    let end = lba
        .checked_add(len / SECTOR as u64)
        .ok_or_else(|| Error::Refused("write range overflows".into()))?;
    if lba < floor || p.first_lba < floor {
        return Err(Error::Refused(format!(
            "the write would touch sector {lba:#x}, below the floor {floor:#x}"
        )));
    }
    if end > p.last_lba + 1 {
        return Err(Error::Refused(format!(
            "the write would run past the end of {part}"
        )));
    }
    if end > unit.capacity {
        return Err(Error::Refused(
            "the write would run past the end of the disk".into(),
        ));
    }
    Ok(lba)
}
