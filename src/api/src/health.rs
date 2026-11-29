//! The health report (F-010).
//!
//! ADE's headline forensic surface: everything that can be said about an
//! image's condition, gathered in one pass and ranked by how much it matters.
//!
//! # It reports, it does not judge
//!
//! Real disks are full of oddities. 567 of 4652 corpus images carry a
//! datestamp of day zero; 260 have a stale bitmap flag; a quarter hold no
//! AmigaDOS volume at all. If everything unusual were an error, the report
//! would be noise and the genuinely broken disks would hide in it. So findings
//! carry a [`Severity`], and the cosmetic is separated from the dangerous.
//!
//! The distinction that matters most is **would this lose data**. A day-zero
//! datestamp would not. A block referenced by a file but marked free in the
//! bitmap would: the next write puts something else there.
//!
//! # Not covered here
//!
//! F-010's acceptance also names bad sectors and weak bits. Both are
//! flux-level properties — a sector is "bad" because it would not read off the
//! physical medium, and weak bits only exist in a flux capture. Neither is
//! knowable from a decoded image, so both belong to Phase 4 and are absent
//! rather than faked.

use std::collections::{HashMap, HashSet};

/// How many cache disagreements to report before saying so in one line.
const MAX_DIRCACHE_FINDINGS: usize = 20;

use ade_container::bytes::{Blocks, ByteSource, Flat};
use ade_filesystem::{
    bitmap::Bitmap,
    dircache::{self, T_DIRCACHE},
    dostype::Mode,
    entry::{EntryKind, T_DATA, T_HEADER, T_LIST},
    volume::Volume,
};

use crate::{inspect::Inspection, json::Value};

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Worth recording; not a problem.
    Info,
    /// Odd, or a sign of past trouble. Common on real disks.
    Warning,
    /// Would lose or corrupt data.
    Error,
}

impl Severity {
    /// Lower-case identifier, stable for the JSON surface (F-015).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

impl core::fmt::Display for Severity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One thing found wrong, or worth noting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Stable machine-readable identifier. Part of the F-015 contract.
    pub code: &'static str,
    /// How much it matters.
    pub severity: Severity,
    /// Human-readable description. May be reworded; the code may not.
    pub message: String,
    /// The block it concerns, where there is one.
    pub block: Option<u32>,
}

impl Finding {
    fn new(code: &'static str, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            code,
            severity,
            message: message.into(),
            block: None,
        }
    }
    fn at(mut self, block: u32) -> Self {
        self.block = Some(block);
        self
    }
}

/// What the bitmap says, and whether it is telling the truth.
#[derive(Debug, Clone)]
pub struct BitmapHealth {
    /// Blocks the bitmap marks in use.
    pub marked_used: usize,
    /// The specific blocks in use by files but marked free. Naming them is the
    /// difference between "something is wrong" and "here is what to repair".
    pub at_risk_blocks: Vec<u32>,
    /// The specific blocks marked in use but unreachable.
    pub orphaned_blocks: Vec<u32>,
    /// Blocks actually reachable from the directory tree.
    pub actually_used: usize,
    /// Marked in use, but nothing references them. Lost space, or deleted
    /// files whose blocks were never freed.
    pub orphaned: usize,
    /// Referenced by a file, but the bitmap says free. **Dangerous**: the next
    /// write would overwrite live data.
    pub referenced_but_free: usize,
    /// Blocks the bitmap covers at all.
    pub covered: u32,
    /// Whether `bm_flag` claimed the map was valid.
    pub flagged_valid: bool,
    /// On a volume with no entries, the blocks the bitmap marks free that
    /// hold something other than zeros or a formatter's fill (IMP-019),
    /// whether or not deleting left them. Always zero on a volume with
    /// entries.
    pub free_holding_data: usize,
    /// Those blocks, for a map to show.
    pub free_holding_data_blocks: Vec<u32>,
}

/// The condition of one image.
#[derive(Debug)]
pub struct Health {
    /// What the image is, and what its headers say.
    pub inspection: Inspection,
    /// Bitmap cross-check, where a volume was mountable.
    pub bitmap: Option<BitmapHealth>,
    /// Directory-cache cross-check, on a `DOS\4`/`DOS\5` volume only.
    pub dircache: Option<DirCacheHealth>,
    /// Directories reached.
    pub directories: usize,
    /// Files reached.
    pub files: usize,
    /// Bytes recovered across every file.
    pub bytes_recovered: u64,
    /// Everything found, worst first.
    pub findings: Vec<Finding>,
    /// What was actually examined: the volume's label, and the partition it
    /// came from where the image is a device.
    ///
    /// `None` means nothing mounted, which is why a report can be empty without
    /// the image being sound.
    pub examined: Option<Examined>,
    /// What the disk is, in the terms a person browsing it needs: above all,
    /// why a disk with no files has none.
    pub kind: DiskKind,
}

/// What the directory-cache cross-check found.
///
/// Present only on a cached volume. `disagreements` of zero is the interesting
/// case to state plainly: two independent descriptions of every directory were
/// compared and matched.
#[derive(Debug, Clone, Default)]
pub struct DirCacheHealth {
    /// Directories that carry a cache.
    pub directories: usize,
    /// Cache blocks across all of them.
    pub blocks: usize,
    /// Records across all of them.
    pub records: usize,
    /// How many ways the caches and the directories differ.
    pub disagreements: usize,
}

/// What a disk is, read from the evidence the report already has.
///
/// A quarter of real images hold no AmigaDOS files, and "no rootblock at
/// block 880" is true of all of them and explains none. Measured 2026-10-28
/// over the 4,653 corpus images: of the 1,166 with nothing to list, 702 boot
/// into a loader of their own, 339 are data disks that cannot boot — 322 of
/// them disk 2 or later of a set — 87 are games behind an empty root
/// (IMP-019), 5 are raw-track images of protected disks, and the rest are
/// blank or every block marked used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskKind {
    /// An AmigaDOS volume with something on it.
    Files,
    /// A partitioned hard disk: its volumes are in its partitions.
    Device,
    /// An AmigaDOS volume with nothing on it, and nothing in its free space.
    Blank,
    /// No volume, and every byte zero: a disk never formatted, or a dump of
    /// nothing.
    Unformatted,
    /// An AmigaDOS volume with nothing on it, whose free blocks hold only
    /// what deleting left.
    Emptied,
    /// An empty AmigaDOS volume over a game its own loader reads: data in
    /// blocks the bitmap marks free, or blocks marked used that no file
    /// reaches (IMP-019).
    GameBehindEmptyRoot,
    /// No AmigaDOS volume, and a bootblock Kickstart will run: the disk boots
    /// into a loader of its own, which reads the tracks directly.
    OwnLoader,
    /// No AmigaDOS volume, and a bootblock that cannot boot — no `DOS`, a bad
    /// checksum, or no code: read by another disk's loader.
    DataDisk,
    /// Raw tracks rather than sectors, without a volume: a custom format, as
    /// copy protection used, that only its own loader reads.
    CustomTracks,
    /// Not readable as a disk at all: no geometry, a container ADE does not
    /// unpack, or an image shorter than its geometry.
    Unreadable,
}

impl DiskKind {
    /// Stable identifier for the JSON surface (F-015).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Device => "device",
            Self::Blank => "blank",
            Self::Unformatted => "unformatted",
            Self::Emptied => "emptied",
            Self::GameBehindEmptyRoot => "game-behind-empty-root",
            Self::OwnLoader => "own-loader",
            Self::DataDisk => "data-disk",
            Self::CustomTracks => "custom-tracks",
            Self::Unreadable => "unreadable",
        }
    }

    /// Whether the disk holds AmigaDOS files a person could list.
    #[must_use]
    pub const fn has_files(self) -> bool {
        matches!(self, Self::Files | Self::Device)
    }

    /// A few words for a row or a status line.
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Files => "AmigaDOS files",
            Self::Device => "a hard disk; its volumes are in its partitions",
            Self::Blank => "blank: an AmigaDOS volume with nothing on it",
            Self::Unformatted => "unformatted: every byte is zero",
            Self::Emptied => "no files; its free space holds what deleting left",
            Self::GameBehindEmptyRoot => "a game behind an empty volume, read by its own loader",
            Self::OwnLoader => "boots into its own loader; no AmigaDOS files",
            Self::DataDisk => "a data disk for another disk's loader; no AmigaDOS files",
            Self::CustomTracks => "custom track format, read by its own loader",
            Self::Unreadable => "not readable as a disk",
        }
    }

    /// What it means, for a person looking at a disk with nothing listed.
    #[must_use]
    pub const fn explanation(self) -> &'static str {
        match self {
            Self::Files => "An AmigaDOS volume: its files and folders are listed.",
            Self::Device => {
                "A hard disk holds no volume of its own: each partition is a volume, listed \
                 beneath it."
            }
            Self::Blank => {
                "An AmigaDOS volume with nothing on it, and nothing left in its free space."
            }
            Self::Unformatted => {
                "Every byte of this disk is zero: it was never formatted, or the dump holds \
                 nothing."
            }
            Self::Emptied => {
                "An AmigaDOS volume with no files, whose free blocks still hold what deleting \
                 left. Carve may recover it."
            }
            Self::GameBehindEmptyRoot => {
                "An AmigaDOS volume with nothing in it, so Workbench shows a named disk, over a \
                 game that its own loader reads straight from the tracks. Writing a file to it \
                 would overwrite the game, so ADE asks first."
            }
            Self::OwnLoader => {
                "This disk boots into code of its own, which reads the tracks directly instead \
                 of through AmigaDOS, as most games did. There is no directory to list."
            }
            Self::DataDisk => {
                "This disk neither boots nor holds AmigaDOS files. Another disk's loader reads \
                 it directly, usually the first disk of its set."
            }
            Self::CustomTracks => {
                "This disk is kept as raw tracks, not all of them AmigaDOS sectors: a custom \
                 format, often copy protection, that only its own loader reads."
            }
            Self::Unreadable => "ADE cannot read this image as a disk; the container says why.",
        }
    }
}

/// What a disk with no mountable volume is.
fn kind_without_volume(inspection: &Inspection) -> DiskKind {
    if !inspection.partitions.is_empty() {
        return DiskKind::Device;
    }
    // Before the geometry: a raw-track image with no ordinary sector on any
    // track has none, and is a protected disk, not an unreadable file.
    if inspection.tracks.is_some() || inspection.flux.is_some() {
        return DiskKind::CustomTracks;
    }
    if inspection.geometry.is_none() {
        return DiskKind::Unreadable;
    }
    match &inspection.bootblock {
        // Kickstart runs a bootblock that says `DOS` and sums correctly; one
        // with no code would boot into nothing.
        Some(bb) if bb.is_dos() && bb.checksum_valid && bb.has_boot_code => DiskKind::OwnLoader,
        Some(_) => DiskKind::DataDisk,
        None => DiskKind::Unreadable,
    }
}

/// What a mounted volume with nothing on it is.
fn kind_of_empty(findings: &[Finding], bitmap: Option<&BitmapHealth>) -> DiskKind {
    let has = |code: &str| findings.iter().any(|f| f.code == code);
    if has("free-blocks-hold-data") || bitmap.is_some_and(|b| b.orphaned > 0) {
        DiskKind::GameBehindEmptyRoot
    } else if has("free-blocks-hold-deleted-files") {
        DiskKind::Emptied
    } else {
        DiskKind::Blank
    }
}

/// The volume a health report describes.
#[derive(Debug, Clone)]
pub struct Examined {
    /// The volume label from its rootblock.
    pub volume: String,
    /// The rootblock's block number, within the volume.
    pub rootblock: u32,
    /// The partition it came from, where the image is a partitioned device.
    pub partition: Option<String>,
}

impl Health {
    /// The worst severity present, if anything was found.
    #[must_use]
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }

    /// How many findings of each severity.
    #[must_use]
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut c: (usize, usize, usize) = (0, 0, 0);
        for f in &self.findings {
            match f.severity {
                Severity::Info => c.0 = c.0.saturating_add(1),
                Severity::Warning => c.1 = c.1.saturating_add(1),
                Severity::Error => c.2 = c.2.saturating_add(1),
            }
        }
        c
    }

    /// Whether nothing worse than `Info` was found.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        self.worst().is_none_or(|s| s < Severity::Warning)
    }
}

/// What a block is wrong with, for a map to show (F-027) — the Amiga's
/// answer to the Atari engine's orphaned, cross-linked and bad clusters.
/// Ordered worst first: a block wrong in two ways is shown by the worse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Damage {
    /// Claimed by two files: writing either corrupts the other.
    CrossLinked,
    /// A header, bitmap or rootblock whose checksum does not match.
    Checksum,
    /// Another error the health report names this block for.
    Structure,
    /// In use by a file, but the bitmap marks it free: the next write may
    /// land on it.
    AtRisk,
    /// Marked in use, and nothing reaches it.
    Orphaned,
    /// On a volume with no files, marked free and holding data — usually a
    /// game its own loader reads (IMP-019).
    HoldsData,
}

impl Damage {
    /// Its name, for a legend.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CrossLinked => "cross-linked",
            Self::Checksum => "bad checksum",
            Self::Structure => "damaged",
            Self::AtRisk => "at risk",
            Self::Orphaned => "orphaned",
            Self::HoldsData => "free, holding data",
        }
    }

    /// What it means, in a line.
    #[must_use]
    pub const fn describes(self) -> &'static str {
        match self {
            Self::CrossLinked => "two files claim this block: writing either corrupts the other",
            Self::Checksum => {
                "its checksum does not match: the block is damaged, or not what it seems"
            }
            Self::Structure => "the health report finds this block wrong",
            Self::AtRisk => {
                "a file uses it, but the bitmap says free: the next write may land here"
            }
            Self::Orphaned => {
                "marked in use, and nothing reaches it: lost space, or a loader's data"
            }
            Self::HoldsData => {
                "marked free on a volume with no files, and holding data a loader may read"
            }
        }
    }
}

/// Every damaged block of a whole image, numbered on the image, worst kind
/// first per block — what a map of the disk draws.
///
/// The image's own volume on a floppy or hardfile. On a partitioned device,
/// which has no volume of its own, every partition is examined and its
/// damage placed at its offset on the device (BUG-027): a partition's
/// report numbers blocks from its own start, and drawn as they stood they
/// landed on the wrong blocks.
#[must_use]
pub fn image_damage(image: &crate::Image) -> Vec<(u32, Damage)> {
    let reports = whole_image(image);
    let mut all: Vec<(u32, Damage)> = Vec::new();
    for (first_block, per, report) in &reports {
        for (block, damage) in damaged_blocks(report) {
            // A block of a partition of larger blocks is several of the
            // device's (BUG-035).
            let first = first_block.saturating_add(u64::from(block).saturating_mul(*per));
            for on_device in first..first.saturating_add(*per) {
                if let Ok(on_device) = u32::try_from(on_device) {
                    all.push((on_device, damage));
                }
            }
        }
    }
    all.sort_unstable_by_key(|(block, _)| *block);
    all
}

/// How many findings of each severity a volume's health report has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeverityCounts {
    /// Findings that would lose or corrupt data.
    pub errors: usize,
    /// Findings that are odd, or signs of past trouble.
    pub warnings: usize,
    /// Findings worth recording that are no problem.
    pub notes: usize,
}

impl SeverityCounts {
    /// The counts of one report.
    #[must_use]
    pub fn of(report: &Health) -> Self {
        let mut counts = Self::default();
        counts.add(report);
        counts
    }

    fn add(&mut self, report: &Health) {
        for f in &report.findings {
            match f.severity {
                Severity::Error => self.errors = self.errors.saturating_add(1),
                Severity::Warning => self.warnings = self.warnings.saturating_add(1),
                Severity::Info => self.notes = self.notes.saturating_add(1),
            }
        }
    }
}

/// The findings of a volume's health report, by severity: one partition's
/// when `partition` names one (drive name or index), and with `None` the
/// image's own volume or — on a partitioned disk — every partition's added
/// together, where examining the disk alone would examine its first
/// partition only (BUG-037). `None` when nothing could be examined.
#[must_use]
pub fn severity_counts(image: &crate::Image, partition: Option<&str>) -> Option<SeverityCounts> {
    let bytes = Flat(image.source());
    let inspection = crate::inspect::inspect_in_place(&bytes);
    let mut counts = SeverityCounts::default();
    let mut examined = false;
    let names: Vec<Option<String>> = match partition {
        Some(wanted) => vec![Some(wanted.to_owned())],
        None if inspection.partitions.is_empty() => vec![None],
        None => (0..inspection.partitions.len())
            .map(|i| Some(i.to_string()))
            .collect(),
    };
    for name in names {
        let report = examine_body(
            inspection.clone(),
            &bytes,
            name.as_deref(),
            &mut HashSet::new(),
        );
        if report.examined.is_some() {
            examined = true;
            counts.add(&report);
        }
    }
    examined.then_some(counts)
}

/// What [`partition_damage`] finds: each damaged block with its damage, and
/// the blocks the bitmap covers and marks used when there is a bitmap.
pub type PartitionDamage = (Vec<(u32, Damage)>, Option<(u64, u64)>);

/// What is wrong with each block of one partition of a device, in its own
/// numbering — as [`image_damage`] answers for an image — and the blocks its
/// bitmap covers and marks used: the partition looked at alone, as its map
/// is ([`crate::layout::Layout::of_partition`]). `wanted` is a drive name or
/// an index; no damage and no counts when it names no partition whose volume
/// can be examined.
#[must_use]
pub fn partition_damage(image: &crate::Image, wanted: &str) -> PartitionDamage {
    let bytes = Flat(image.source());
    let inspection = crate::inspect::inspect_in_place(&bytes);
    let report = examine_body(inspection, &bytes, Some(wanted), &mut HashSet::new());
    if report.examined.is_none() {
        return (Vec::new(), None);
    }
    let mut damaged = damaged_blocks(&report);
    damaged.sort_unstable_by_key(|(block, _)| *block);
    let counts = report
        .bitmap
        .as_ref()
        .map(|b| (u64::from(b.covered), b.marked_used as u64));
    (damaged, counts)
}

/// The report on each volume of an open image, the block it starts at, and
/// how many of the image's blocks each of its own is: the image's own, or
/// every partition's that could be examined.
fn whole_image(image: &crate::Image) -> Vec<(u64, u64, Health)> {
    let bytes = Flat(image.source());
    let inspection = crate::inspect::inspect_in_place(&bytes);
    let report =
        |name: Option<&str>| examine_body(inspection.clone(), &bytes, name, &mut HashSet::new());
    if inspection.partitions.is_empty() {
        return vec![(0, 1, report(None))];
    }
    let unit = u64::from(image.geometry().block_size()).max(1);
    inspection
        .partitions
        .iter()
        .enumerate()
        .map(|(i, part)| {
            let per = u64::from(part.block_size)
                .checked_div(unit)
                .unwrap_or(1)
                .max(1);
            (part.first_block, per, report(Some(&i.to_string())))
        })
        .filter(|(_, _, r)| r.examined.is_some())
        .collect()
}

/// Blocks the volumes of a whole image map, and how many of them are marked
/// used: the image's own volume, or every partition of a device added
/// together. `None` when no volume has a bitmap to count.
#[must_use]
pub fn image_block_counts(image: &crate::Image) -> Option<(u64, u64)> {
    let mut counted: Option<(u64, u64)> = None;
    for (_, _, report) in whole_image(image) {
        if let Some(b) = &report.bitmap {
            let (covered, used) = counted.unwrap_or((0, 0));
            counted = Some((
                covered.saturating_add(u64::from(b.covered)),
                used.saturating_add(b.marked_used as u64),
            ));
        }
    }
    counted
}

/// Every block the health report finds something wrong with, once each, by
/// the worst thing wrong with it, in block order.
#[must_use]
pub fn damaged_blocks(health: &Health) -> Vec<(u32, Damage)> {
    let mut worst: std::collections::BTreeMap<u32, Damage> = std::collections::BTreeMap::new();
    let mut mark = |block: u32, damage: Damage| {
        worst
            .entry(block)
            .and_modify(|d| *d = (*d).min(damage))
            .or_insert(damage);
    };
    for f in &health.findings {
        let Some(block) = f.block else { continue };
        if f.code == "cross-linked-block" {
            mark(block, Damage::CrossLinked);
        } else if f.code.ends_with("-checksum") {
            mark(block, Damage::Checksum);
        } else if f.severity == Severity::Error {
            mark(block, Damage::Structure);
        }
    }
    if let Some(b) = &health.bitmap {
        for &block in &b.at_risk_blocks {
            mark(block, Damage::AtRisk);
        }
        for &block in &b.orphaned_blocks {
            mark(block, Damage::Orphaned);
        }
        for &block in &b.free_holding_data_blocks {
            mark(block, Damage::HoldsData);
        }
    }
    worst.into_iter().collect()
}

/// Examine an image and report its condition.
///
/// Never fails on a bad image: an unreadable or unmountable one is a *finding*,
/// not an error, which is the whole point of a health report.
#[must_use]
pub fn examine(bytes: Vec<u8>) -> Health {
    examine_partition(bytes, None)
}

/// Examine one partition of a device, or the image's own volume.
///
/// `partition` names a partition by drive name or index. On a partitioned
/// device `None` means the first partition, since a device holds no volume of
/// its own — checking such an image without naming a partition should examine
/// something rather than report that there is nothing there.
///
/// # Panics
/// Never: an unreadable image is a finding, not a failure.
#[must_use]
pub fn examine_partition(bytes: Vec<u8>, partition: Option<&str>) -> Health {
    examine_into(bytes, partition, &mut HashSet::new())
}

/// [`examine`], handing back the bytes — so a caller that needs them again,
/// as an edit session does, lends them rather than copying them (D-024 part
/// 7). For a compressed or raw-track container, whose examination reads
/// unwrapped or reconstructed bytes, the bytes are copied first and the
/// originals handed back unchanged.
#[must_use]
pub fn examine_returning(bytes: Vec<u8>) -> (Health, Vec<u8>) {
    examine_lent(bytes, None, &mut HashSet::new())
}

/// [`examine_returning`] for one partition of a device, named by drive name
/// or index — what an edit session examines after editing that partition.
#[must_use]
pub fn examine_partition_returning(bytes: Vec<u8>, partition: Option<&str>) -> (Health, Vec<u8>) {
    examine_lent(bytes, partition, &mut HashSet::new())
}

fn examine_lent(
    bytes: Vec<u8>,
    partition: Option<&str>,
    in_use: &mut HashSet<u32>,
) -> (Health, Vec<u8>) {
    let head = bytes
        .get(..crate::inspect::HEAD_BYTES.min(bytes.len()))
        .unwrap_or(&[]);
    let kind = ade_container::sniff(head, bytes.len() as u64).kind;
    if matches!(
        kind,
        ade_container::Kind::Gzip
            | ade_container::Kind::ExtendedAdf { .. }
            | ade_container::Kind::Scp
    ) {
        let health = examine_core(bytes.clone(), partition, in_use).0;
        return (health, bytes);
    }
    examine_core(bytes, partition, in_use)
}

fn examine_into(bytes: Vec<u8>, partition: Option<&str>, in_use: &mut HashSet<u32>) -> Health {
    examine_core(bytes, partition, in_use).0
}

/// The examination, and the bytes it read: for a plain image the bytes
/// given; for a compressed or raw-track container the unwrapped or
/// reconstructed ones, which is why only [`examine_lent`] hands them to a
/// caller.
fn examine_core(
    bytes: Vec<u8>,
    partition: Option<&str>,
    in_use: &mut HashSet<u32>,
) -> (Health, Vec<u8>) {
    // The inspection unwraps an ADZ for itself; everything below reads blocks
    // directly, so it needs the same bytes the inspection saw. Passing the
    // still-compressed ones reported a truncated image on a sound disk.
    let (bytes, _) = crate::inspect::unwrap_container(bytes);
    // The inspection sees the container as it is — it does its own assembly
    // and reports the result — while the block reads below need the
    // reconstruction. Inspecting the assembled bytes instead would report a
    // protected disk's container as a plain ADF (F-007). The inspection hands
    // back exactly that reconstruction, so it is not made twice.
    let (inspection, bytes) = crate::inspect::inspect_returning(bytes);
    let health = examine_body(inspection, &bytes.as_slice(), partition, in_use);
    (health, bytes)
}

/// Examine an image whose bytes are its blocks, reading them where they are
/// rather than holding them (IMP-029).
pub(crate) fn examine_in_place(bytes: &dyn ByteSource, partition: Option<&str>) -> Health {
    let inspection = crate::inspect::inspect_in_place(bytes);
    examine_body(inspection, bytes, partition, &mut HashSet::new())
}

/// [`examine_in_place`], and every block the directory tree reaches,
/// numbered within the partition.
pub(crate) fn examine_in_place_in_use(
    bytes: &dyn ByteSource,
    partition: Option<&str>,
) -> (Health, HashSet<u32>) {
    let inspection = crate::inspect::inspect_in_place(bytes);
    let mut in_use = HashSet::new();
    let health = examine_body(inspection, bytes, partition, &mut in_use);
    (health, in_use)
}

/// Whether every byte is zero. Stops at the first that is not, which on a
/// real disk is in the first few.
fn all_zero(bytes: &dyn ByteSource) -> bool {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut at = 0u64;
    while at < bytes.size() {
        let left = usize::try_from(bytes.size().saturating_sub(at)).unwrap_or(usize::MAX);
        let n = left.min(buffer.len());
        let Some(piece) = buffer.get_mut(..n) else {
            return false;
        };
        if !bytes.read_at(at, piece) || piece.iter().any(|&b| b != 0) {
            return false;
        }
        at = at.saturating_add(n as u64);
    }
    true
}

/// The examination itself, of the blocks `bytes` hold.
fn examine_body(
    inspection: Inspection,
    bytes: &dyn ByteSource,
    partition: Option<&str>,
    in_use: &mut HashSet<u32>,
) -> Health {
    let mut findings: Vec<Finding> = inspection
        .faults()
        .into_iter()
        .map(|f| Finding::new(f.code, severity_of(f.code), f.message))
        .collect();

    let Some(geometry) = inspection.geometry else {
        findings.push(Finding::new(
            "container-unsupported",
            Severity::Info,
            inspection
                .volume_absent
                .clone()
                .unwrap_or_else(|| "no geometry could be established".to_owned()),
        ));
        return barren(inspection, findings);
    };

    // Asked here, while the bytes are at hand, for the one kind a disk with
    // no volume cannot be told apart from without them. Stops at the first
    // non-zero byte, which on a real disk is in the first few.
    let unformatted = all_zero(bytes);
    let Ok(image) = Blocks::new(bytes, geometry) else {
        findings.push(Finding::new(
            "image-truncated",
            Severity::Error,
            "the image is shorter than the geometry it claims",
        ));
        return barren(inspection, findings);
    };
    // A partitioned device has no volume at its own rootblock; the volume to
    // examine is inside a partition.
    let window = select_window(&image, &inspection, partition, &mut findings);
    let chosen_name = window.as_ref().ok().and_then(|w| w.as_ref()).and_then(|w| {
        inspection
            .partitions
            .iter()
            .find(|p| p.first_block == w.start())
            .map(|p| p.name.clone())
    });
    if window.is_err() {
        return barren(inspection, findings);
    }
    let mounted = match &window {
        Ok(Some(w)) => Volume::mount(w),
        _ => Volume::mount(&image),
    };
    let Ok(volume) = mounted else {
        // Not an error: a quarter of real images are not AmigaDOS disks.
        findings.push(Finding::new(
            "no-volume",
            Severity::Info,
            inspection
                .volume_absent
                .clone()
                .unwrap_or_else(|| "no AmigaDOS volume".to_owned()),
        ));
        let mut health = barren(inspection, findings);
        if unformatted {
            health.kind = DiskKind::Unformatted;
        }
        return health;
    };

    volume_prelude(&inspection, &volume, &mut findings);

    let scan = scan_tree(&volume, &mut findings);
    let source: &dyn ade_block::BlockSource = match &window {
        Ok(Some(w)) => w,
        _ => &image,
    };
    // Nothing reached but the root: no file, directory or link.
    let empty = scan.referenced.len() <= 1;
    let bitmap = cross_check_bitmap(&volume, source, &scan.referenced, empty, &mut findings);
    in_use.clone_from(&scan.referenced);
    let kind = if !inspection.partitions.is_empty() {
        DiskKind::Device
    } else if empty {
        kind_of_empty(&findings, bitmap.as_ref())
    } else {
        DiskKind::Files
    };

    // Worst first, so the first line a reader sees is the one that matters.
    findings.sort_by_key(|f| core::cmp::Reverse(f.severity));
    Health {
        dircache: scan.dircache.clone(),
        bitmap,
        kind,
        directories: scan.directories,
        files: scan.files,
        bytes_recovered: scan.bytes,
        findings,
        examined: Some(Examined {
            volume: volume.rootblock().name_lossy(),
            rootblock: volume.root(),
            partition: window
                .as_ref()
                .ok()
                .and_then(|w| w.as_ref())
                .and_then(|_| chosen_name.clone()),
        }),
        inspection,
    }
}

struct TreeScan {
    directories: usize,
    files: usize,
    bytes: u64,
    referenced: HashSet<u32>,
    dircache: Option<DirCacheHealth>,
}

fn scan_tree(volume: &Volume<'_>, findings: &mut Vec<Finding>) -> TreeScan {
    let mut scan = TreeScan {
        directories: 0,
        files: 0,
        bytes: 0,
        referenced: HashSet::new(),
        dircache: None,
    };
    scan.referenced.insert(volume.root());

    let Ok(walked) = volume.walk(volume.root()) else {
        findings.push(Finding::new(
            "tree-unreadable",
            Severity::Error,
            "the directory tree could not be walked",
        ));
        return scan;
    };
    if walked.hit_limit {
        // A fault in ADE, not the disk (IMP-003).
        findings.push(Finding::new(
            "walk-capped",
            Severity::Error,
            "the tree walk hit its structural cap — cycle detection failed",
        ));
    }

    // A block referenced by two files is cross-linked: writing either corrupts
    // the other. Tracked by first owner so the report can name both — by its
    // header block, not its path: two entries of one name share a path, and
    // keyed by path their shared blocks looked like one file's (BUG-014).
    let mut owner: HashMap<u32, (u32, String)> = HashMap::new();

    for (path, entry) in &walked.entries {
        if entry.kind.is_directory() {
            scan.directories = scan.directories.saturating_add(1);
            scan.referenced.insert(entry.block);
            continue;
        }
        if !entry.kind.is_file() {
            scan.referenced.insert(entry.block);
            continue;
        }
        scan.files = scan.files.saturating_add(1);
        scan_file(volume, path, entry, &mut owner, &mut scan, findings);
    }

    scan_damaged_directories(&walked, findings);
    scan_dircaches(volume, &walked, &mut scan, findings);
    scan_hash_slots(volume, &walked, findings);
    scan_parents(volume, &walked, findings);
    scan_duplicate_names(volume, &walked, findings);
    scan_root_in_tables(volume, &walked, findings);
    scan_links(volume, &walked, findings);
    scan
}

/// Hard links and the chains that hold them together.
///
/// A link's header names its object (`real_entry`); the object names its
/// newest link (`next_link`), and each link the next older one, to 0 —
/// measured on links AmigaDOS's own `MakeLink` made in FS-UAE (D-023). When
/// the object is deleted, AmigaDOS promotes the head of that chain, and when
/// a link is deleted it unhooks it from the chain: so a chain that does not
/// list exactly the links naming the object, or a link naming something that
/// is not there, is a disk AmigaDOS will damage further the next time it
/// deletes. Checked here so ADE's own link writes are held to it too.
fn scan_links(
    volume: &Volume<'_>,
    walked: &ade_filesystem::volume::Walk,
    findings: &mut Vec<Finding>,
) {
    let live: HashMap<u32, &str> = walked
        .entries
        .iter()
        .map(|(path, e)| (e.block, path.as_str()))
        .collect();
    // Every link, grouped by the object it names.
    let mut naming: HashMap<u32, Vec<u32>> = HashMap::new();
    for (path, e) in &walked.entries {
        if !matches!(e.kind, EntryKind::HardLinkFile | EntryKind::HardLinkDir) {
            continue;
        }
        let wants = if e.kind == EntryKind::HardLinkFile {
            EntryKind::File
        } else {
            EntryKind::Directory
        };
        let target = volume.entry_at(e.real_entry).ok();
        let problem = match target {
            _ if e.real_entry == volume.root() => Some("the root".to_owned()),
            None => Some("a block that is not an entry".to_owned()),
            Some(t) if t.kind != wants => Some(format!(
                "{}, which is not a {}",
                t.name_lossy(),
                if wants == EntryKind::File {
                    "file"
                } else {
                    "directory"
                }
            )),
            Some(t) if !live.contains_key(&t.block) => Some(format!(
                "{}, which nothing in the tree reaches",
                t.name_lossy()
            )),
            Some(_) => None,
        };
        if let Some(problem) = problem {
            findings.push(
                Finding::new(
                    "link-target-missing",
                    Severity::Warning,
                    format!("{path}: a hard link to block {} — {problem}", e.real_entry),
                )
                .at(e.block),
            );
            continue;
        }
        naming.entry(e.real_entry).or_default().push(e.block);
    }

    let objects = walked
        .entries
        .iter()
        .filter(|(_, e)| matches!(e.kind, EntryKind::File | EntryKind::Directory));
    for (path, object) in objects {
        let expected = naming.remove(&object.block).unwrap_or_default();
        let fault = chain_fault(volume, object, expected, &live);
        if let Some(fault) = fault {
            findings.push(
                Finding::new(
                    "link-chain-broken",
                    Severity::Warning,
                    format!("{path}: its chain of hard links {fault}"),
                )
                .at(object.block),
            );
        }
    }
}

/// What is wrong with `object`'s chain of hard links, if anything: a loop, a
/// block in it that is not a link to the object, or a difference between the
/// links it lists and `expected`, the links in the tree that name it.
fn chain_fault(
    volume: &Volume<'_>,
    object: &ade_filesystem::entry::Entry,
    mut expected: Vec<u32>,
    live: &HashMap<u32, &str>,
) -> Option<String> {
    expected.sort_unstable();
    let mut chain: Vec<u32> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut next = object.next_link;
    while next != 0 {
        if u64::from(next) >= volume.geometry().total_blocks() {
            return Some(format!("names block {next}, which is outside the volume"));
        }
        if !seen.insert(next) {
            return Some(format!("loops at block {next}"));
        }
        match volume.entry_at(next) {
            Ok(link) if link.kind.is_link() && link.real_entry == object.block => {
                chain.push(next);
                next = link.next_link;
            }
            _ => return Some(format!("names block {next}, which is not a link to it")),
        }
    }
    let mut sorted = chain.clone();
    sorted.sort_unstable();
    if sorted == expected {
        return None;
    }
    let missing: Vec<String> = expected
        .iter()
        .filter(|b| !chain.contains(b))
        .map(|b| {
            live.get(b)
                .map_or_else(|| b.to_string(), |p| (*p).to_owned())
        })
        .collect();
    Some(if missing.is_empty() {
        "lists a link that is not in the tree".to_owned()
    } else {
        format!("leaves out {}, which links to it", missing.join(", "))
    })
}

/// How many damaged directories to report before saying so in one line.
const MAX_DAMAGED_DIRECTORIES: usize = 20;

/// Directories whose hash table could not be listed in full (BUG-016).
///
/// `ade ls` has always printed these faults; the health report walked past
/// them, so a disk could read as whole with entries missing from it. One
/// finding per directory, naming what kind of damage it is, because they
/// mean different things: a pointer to nothing or to a non-entry may hide
/// entries; a loop hides them *and* hangs AmigaDOS listing the directory —
/// which crack groups used on purpose, a README whose chain points at itself
/// in a directory named for the group; a merge of two chains loses nothing,
/// but is a structure AmigaDOS never writes. Measured 2026-10-26 over 3,606
/// corpus volumes: 29 directories on 22 disks — 22 pointing at non-entries
/// (3 of them with merged chains too) and 7 loops.
fn scan_damaged_directories(walked: &ade_filesystem::volume::Walk, findings: &mut Vec<Finding>) {
    for (i, d) in walked.damaged.iter().enumerate() {
        if i == MAX_DAMAGED_DIRECTORIES {
            findings.push(Finding::new(
                "directory-damaged",
                Severity::Warning,
                format!(
                    "{} more directories are damaged",
                    walked.damaged.len().saturating_sub(i)
                ),
            ));
            break;
        }
        let place = if d.path.is_empty() {
            "the root directory".to_owned()
        } else {
            d.path.clone()
        };
        let mut said = Vec::new();
        if let Some(first) = d.faults.first() {
            said.push(match d.faults.len() {
                1 => format!("1 hash-table pointer leads to no entry ({first})"),
                n => format!("{n} hash-table pointers lead to no entry (first: {first})"),
            });
        }
        if let Some(first) = d.cycles.first() {
            said.push(format!(
                "a {first}, so listing it the way AmigaDOS does never finishes"
            ));
        }
        if let Some(first) = d.merges.first() {
            said.push(format!(
                "two hash chains merge at block {first}, which AmigaDOS never writes"
            ));
        }
        findings.push(
            Finding::new(
                "directory-damaged",
                Severity::Warning,
                format!("{place}: {}", said.join("; ")),
            )
            .at(d.block),
        );
    }
}

/// How many misplaced entries to report before saying so in one line.
const MAX_SLOT_FINDINGS: usize = 20;

/// Entries filed under a hash slot their name does not hash to (IMP-012).
///
/// A walk visits every slot, so such an entry is listed — by ADE, and by
/// ADFlib's `unadf -l` — but a lookup by name hashes the name and looks in
/// one slot, so AmigaDOS cannot open it — confirmed against ADFlib, whose
/// `unadf -p` cannot find one by name either. Measured 2026-10-23 over the
/// corpus: 30 entries on 6 of 3,606 volumes, every one consistent with a hand
/// edit or damage (a stale duplicate of a renamed file, directory-art names,
/// names holding NUL bytes) and none with the C-006 mistake of hashing with
/// the wrong function. An entry reachable from its right slot as well as a
/// wrong one — two chains merged — is found by name, and is not reported.
fn scan_hash_slots(
    volume: &Volume<'_>,
    walked: &ade_filesystem::volume::Walk,
    findings: &mut Vec<Finding>,
) {
    let directories = core::iter::once((String::new(), volume.root())).chain(
        walked
            .entries
            .iter()
            .filter(|(_, e)| e.kind == EntryKind::Directory)
            .map(|(path, e)| (path.clone(), e.block)),
    );
    let mut reported = 0usize;
    for (dir_path, dir) in directories {
        let Ok(found) = volume.misplaced(dir) else {
            continue;
        };
        for m in found {
            if reported >= MAX_SLOT_FINDINGS {
                reported = reported.saturating_add(1);
                continue;
            }
            reported = reported.saturating_add(1);
            let name: String = m.name.iter().map(|&b| char::from(b)).collect();
            let path = if dir_path.is_empty() {
                name
            } else {
                format!("{dir_path}/{name}")
            };
            let mode = if m.other_mode {
                " It fits the other hash function, which is the mistake C-006 describes."
            } else {
                ""
            };
            findings.push(
                Finding::new(
                    "entry-wrong-slot",
                    Severity::Warning,
                    format!(
                        "{path}: filed under hash slot {}, but its name hashes to {}; it is \
                         listed, and AmigaDOS cannot open it by name.{mode}",
                        m.slot, m.expected
                    ),
                )
                .at(m.block),
            );
        }
    }
    if reported > MAX_SLOT_FINDINGS {
        findings.push(Finding::new(
            "entry-wrong-slot",
            Severity::Warning,
            format!(
                "{} more entries are filed under the wrong hash slot",
                reported.saturating_sub(MAX_SLOT_FINDINGS)
            ),
        ));
    }
}

/// Entries whose header names a directory other than the one listing them
/// (BUG-018).
///
/// Every entry's `parent` field names its directory, and AmigaDOS follows
/// it: `ParentDir()` does, and so does every edit, which finds the entry's
/// directory through it. Measured 2026-10-27 over 3,606 corpus volumes: 18
/// entries on 3 disks, all Putty's, listed in the root and naming other
/// blocks — some not directories at all. The volume's own row (a root listed
/// in a hash table, IMP-015) is the root, not an entry, and is left to its
/// own finding.
fn scan_parents(
    volume: &Volume<'_>,
    walked: &ade_filesystem::volume::Walk,
    findings: &mut Vec<Finding>,
) {
    let directories = core::iter::once((String::new(), volume.root())).chain(
        walked
            .entries
            .iter()
            .filter(|(_, e)| e.kind == EntryKind::Directory)
            .map(|(path, e)| (path.clone(), e.block)),
    );
    let mut reported = 0usize;
    for (dir_path, dir) in directories {
        let Ok(listing) = volume.list(dir) else {
            continue;
        };
        for e in listing
            .entries
            .iter()
            .filter(|e| e.kind != EntryKind::Root && e.parent != dir)
        {
            reported = reported.saturating_add(1);
            if reported > MAX_SLOT_FINDINGS {
                continue;
            }
            let name = e.name_lossy();
            let path = if dir_path.is_empty() {
                name
            } else {
                format!("{dir_path}/{name}")
            };
            let named = match volume.entry_at(e.parent) {
                _ if e.parent == volume.root() => "the root".to_owned(),
                Ok(p) if p.kind.is_directory() => format!("the directory {}", p.name_lossy()),
                Ok(p) => format!("{}, which is not a directory", p.name_lossy()),
                Err(_) => "a block that is not an entry".to_owned(),
            };
            let listed = if dir == volume.root() {
                "the root".to_owned()
            } else {
                dir_path.clone()
            };
            findings.push(
                Finding::new(
                    "entry-wrong-parent",
                    Severity::Warning,
                    format!(
                        "{path}: listed in {listed}, but its header names block {} as its \
                         directory — {named}",
                        e.parent
                    ),
                )
                .at(e.block),
            );
        }
    }
    if reported > MAX_SLOT_FINDINGS {
        findings.push(Finding::new(
            "entry-wrong-parent",
            Severity::Warning,
            format!(
                "{} more entries name a directory other than the one listing them",
                reported.saturating_sub(MAX_SLOT_FINDINGS)
            ),
        ));
    }
}

/// Directories holding two or more entries of one name (IMP-016).
///
/// AmigaDOS cannot create them — a name is how it finds a file — but disks
/// carry them. Only one of a group can be opened by name, and a listing shows
/// them all without saying which, so the finding names it: the first match
/// down the slot the name hashes to, which is what AmigaDOS opens. Measured
/// 2026-10-25: 11 groups on 5 of 3,606 corpus volumes, 8 of them reachable
/// by name from none — every copy filed in a wrong slot.
fn scan_duplicate_names(
    volume: &Volume<'_>,
    walked: &ade_filesystem::volume::Walk,
    findings: &mut Vec<Finding>,
) {
    let directories = core::iter::once((String::new(), volume.root())).chain(
        walked
            .entries
            .iter()
            .filter(|(_, e)| e.kind == EntryKind::Directory)
            .map(|(path, e)| (path.clone(), e.block)),
    );
    let mut reported = 0usize;
    for (dir_path, dir) in directories {
        let Ok(found) = volume.duplicates(dir) else {
            continue;
        };
        for d in found {
            reported = reported.saturating_add(1);
            if reported > MAX_SLOT_FINDINGS {
                continue;
            }
            let name: String = d.name.iter().map(|&b| char::from(b)).collect();
            let path = if dir_path.is_empty() {
                name
            } else {
                format!("{dir_path}/{name}")
            };
            let blocks: Vec<String> = d.blocks.iter().map(u32::to_string).collect();
            let opened = match d.reached {
                Some(b) => format!(
                    "AmigaDOS opens block {b} by name, and the others appear only in a listing"
                ),
                None => "AmigaDOS can open none of them by name: each is filed under a wrong \
                         hash slot"
                    .to_owned(),
            };
            findings.push(
                Finding::new(
                    "duplicate-name",
                    Severity::Warning,
                    format!(
                        "{path}: {} entries share this name (blocks {}); {opened}.",
                        d.blocks.len(),
                        blocks.join(", ")
                    ),
                )
                .at(d.reached.or(d.blocks.first().copied()).unwrap_or(0)),
            );
        }
    }
    if reported > MAX_SLOT_FINDINGS {
        findings.push(Finding::new(
            "duplicate-name",
            Severity::Warning,
            format!(
                "{} more names are shared by several entries",
                reported.saturating_sub(MAX_SLOT_FINDINGS)
            ),
        ));
    }
}

/// A directory whose hash table leads to the rootblock (IMP-015).
///
/// Measured 2026-10-25: 7 of 3,606 corpus volumes, every one the root's own
/// table listing the root under the volume's name — a cracker's signature,
/// by the names (`Billiard from NightMaster`, `ACKERLIGHT 'The French
/// Light'`). It breaks nothing ADE can see: the walk does not descend into it
/// and it holds no data. Information, so a listing that shows the volume as
/// an entry of itself is explained rather than mistaken for damage.
fn scan_root_in_tables(
    volume: &Volume<'_>,
    walked: &ade_filesystem::volume::Walk,
    findings: &mut Vec<Finding>,
) {
    let directories = core::iter::once((String::new(), volume.root())).chain(
        walked
            .entries
            .iter()
            .filter(|(_, e)| e.kind == EntryKind::Directory)
            .map(|(path, e)| (path.clone(), e.block)),
    );
    for (dir_path, dir) in directories {
        let Ok(slots) = volume.slots_reaching_root(dir) else {
            continue;
        };
        if slots.is_empty() {
            continue;
        }
        let place = if dir_path.is_empty() {
            "the root's own hash table".to_owned()
        } else {
            format!("the hash table of {dir_path}")
        };
        let slots: Vec<String> = slots.iter().map(u32::to_string).collect();
        findings.push(
            Finding::new(
                "root-in-hash-table",
                Severity::Info,
                format!(
                    "slot {} of {place} leads to the rootblock, so the volume is listed as an \
                     entry of itself. It holds no data and nothing descends into it.",
                    slots.join(", ")
                ),
            )
            .at(dir),
        );
    }
}

/// Read every directory cache and account for the blocks it occupies.
///
/// Two jobs, and the first is the one that matters most. A dircache block is
/// marked used in the bitmap; if nothing reaches it, the bitmap cross-check
/// calls it orphaned. Before this ran, every `DOS\5` disk in the corpus
/// reported lost space that was not lost — 19 blocks on the Workbench 3.1
/// install disk alone.
///
/// The second job is the cross-check SPEC asks for: the cache duplicates what
/// the hash chains hold, so a disagreement means the disk is damaged or the
/// cache is stale. Neither side is preferred; the difference is reported.
fn scan_dircaches(
    volume: &Volume<'_>,
    walked: &ade_filesystem::volume::Walk,
    scan: &mut TreeScan,
    findings: &mut Vec<Finding>,
) {
    if !volume.has_dircache() {
        return;
    }

    // Only real directories carry a cache. A hard link to a directory has an
    // `extension` field like anything else, but it does not point at one, and
    // following it would walk whatever happens to be there.
    let directories = core::iter::once(volume.root()).chain(
        walked
            .entries
            .iter()
            .filter(|(_, e)| e.kind == EntryKind::Directory)
            .map(|(_, e)| e.block),
    );

    let mut summary = DirCacheHealth::default();
    let mut disagreements = 0usize;
    for dir in directories {
        let Ok(chain) = volume.dircache(dir) else {
            continue;
        };
        if !chain.blocks.is_empty() {
            summary.directories = summary.directories.saturating_add(1);
        }
        summary.blocks = summary.blocks.saturating_add(chain.blocks.len());
        summary.records = summary.records.saturating_add(chain.records().len());
        for block in chain.block_numbers() {
            scan.referenced.insert(block);
        }
        for fault in &chain.faults {
            findings.push(Finding::new(
                "dircache-chain-broken",
                Severity::Error,
                format!("directory cache for block {dir}: {fault}"),
            ));
        }

        let Ok(listing) = volume.list(dir) else {
            continue;
        };
        let differences = dircache::compare(&chain.records(), &listing.entries);
        summary.disagreements = summary.disagreements.saturating_add(differences.len());
        for difference in differences {
            // Capped: a systematically stale cache would otherwise produce one
            // finding per entry on the disk, burying everything else.
            if disagreements >= MAX_DIRCACHE_FINDINGS {
                continue;
            }
            disagreements = disagreements.saturating_add(1);
            findings.push(Finding::new(
                "dircache-disagrees",
                Severity::Warning,
                difference.to_string(),
            ));
        }
    }

    scan.dircache = Some(summary);

    if disagreements >= MAX_DIRCACHE_FINDINGS {
        findings.push(Finding::new(
            "dircache-disagrees",
            Severity::Warning,
            format!(
                "at least {MAX_DIRCACHE_FINDINGS} cache disagreements — \
                 the directory cache is systematically stale, not locally damaged"
            ),
        ));
    }
}

/// Everything one file contributes: its blocks, its cross-links, its contents.
fn scan_file(
    volume: &Volume<'_>,
    path: &str,
    entry: &ade_filesystem::entry::Entry,
    owner: &mut HashMap<u32, (u32, String)>,
    scan: &mut TreeScan,
    findings: &mut Vec<Finding>,
) {
    {
        if !entry.checksum_valid {
            findings.push(
                Finding::new(
                    "entry-checksum",
                    Severity::Warning,
                    format!("{path}: file header checksum does not match"),
                )
                .at(entry.block),
            );
        }

        if let Ok(blocks) = volume.file_blocks(entry) {
            for b in blocks {
                if let Some((first_block, first)) = owner.get(&b) {
                    if *first_block != entry.block {
                        // Equal paths are two entries of one name; their
                        // header blocks are what tells them apart.
                        let message = if first == path {
                            format!(
                                "block shared by {first} (header {first_block}) and {path} \
                                 (header {})",
                                entry.block
                            )
                        } else {
                            format!("block shared by {first} and {path}")
                        };
                        findings.push(
                            Finding::new("cross-linked-block", Severity::Error, message).at(b),
                        );
                    }
                } else {
                    owner.insert(b, (entry.block, path.to_owned()));
                }
                scan.referenced.insert(b);
            }
        }

        match volume.read_file(entry) {
            Ok(contents) => {
                scan.bytes = scan.bytes.saturating_add(contents.bytes.len() as u64);
                if contents.short_by > 0 {
                    findings.push(
                        Finding::new(
                            "file-short",
                            Severity::Warning,
                            format!(
                                "{path}: recovered {} of {} declared bytes",
                                contents.bytes.len(),
                                contents.declared_size
                            ),
                        )
                        .at(entry.block),
                    );
                }
                for fault in &contents.faults {
                    findings.push(
                        Finding::new(
                            "data-block-structure",
                            Severity::Warning,
                            format!("{path}: {fault}"),
                        )
                        .at(fault.first_block),
                    );
                }
                if contents.exceeded_volume {
                    findings.push(
                        Finding::new(
                            "file-exceeds-volume",
                            Severity::Error,
                            format!("{path}: read stopped at the volume's size"),
                        )
                        .at(entry.block),
                    );
                }
            }
            Err(e) => findings.push(
                Finding::new("file-unreadable", Severity::Error, format!("{path}: {e}"))
                    .at(entry.block),
            ),
        }
    }
}

fn cross_check_bitmap(
    volume: &Volume<'_>,
    image: &dyn ade_block::BlockSource,
    referenced: &HashSet<u32>,
    empty: bool,
    findings: &mut Vec<Finding>,
) -> Option<BitmapHealth> {
    let bitmap = Bitmap::read(image, volume.geometry(), volume.rootblock()).ok()?;

    // The flag is not re-reported here: `Inspection` already raises
    // `bitmap-flag-clear` from the rootblock, and `examine` inherits every
    // inspection fault as a finding. Emitting it again listed the same warning
    // twice in slightly different words — found by a batch run, where the code
    // showed up on exactly twice as many images as carried it.
    for &bad in &bitmap.bad_checksums {
        findings.push(
            Finding::new(
                "bitmap-checksum",
                Severity::Warning,
                "bitmap block checksum does not match",
            )
            .at(bad),
        );
    }
    if bitmap.incomplete {
        findings.push(Finding::new(
            "bitmap-incomplete",
            Severity::Warning,
            "the bitmap does not cover the whole volume",
        ));
    }

    // The bitmap blocks and the rootblock are allocated but are not *reached*
    // by a tree walk — they are the filesystem's own overhead. Counting them as
    // orphans would report a false positive on every healthy disk.
    // Only the bitmap blocks that exist: a pointer outside the volume names
    // no block, and counting it as one in use called it live data the map
    // had marked free (BUG-015).
    let mut referenced = referenced.clone();
    referenced.insert(volume.root());
    // The `bm_ext` chain is the bitmap's too: nothing else reaches it.
    for &b in bitmap.blocks.iter().chain(&bitmap.extensions) {
        if !bitmap.out_of_range.contains(&b) {
            referenced.insert(b);
        }
    }
    if !bitmap.out_of_range.is_empty() {
        findings.push(Finding::new(
            "bitmap-pointer-invalid",
            Severity::Warning,
            format!(
                "the rootblock names {} for the bitmap outside the volume ({}) — the map \
                 is not all where it says, and what it says about some blocks is missing",
                if bitmap.out_of_range.len() == 1 {
                    "1 block".to_owned()
                } else {
                    format!("{} blocks", bitmap.out_of_range.len())
                },
                summarise(&bitmap.out_of_range)
            ),
        ));
    }

    // The two directions are not equally serious.
    let at_risk_blocks = bitmap.referenced_but_free(&referenced);
    let orphaned_blocks = bitmap.orphaned(&referenced);
    let referenced_but_free = at_risk_blocks.len();
    let orphaned = orphaned_blocks.len();

    if referenced_but_free > 0 {
        // Live data the filesystem believes is free: the next write destroys
        // it. This is the finding that justifies the whole cross-check.
        findings.push(Finding::new(
            "referenced-but-free",
            Severity::Error,
            format!(
                "{referenced_but_free} blocks are in use by files but marked free \
                 ({}) — writing to this volume would overwrite live data",
                summarise(&at_risk_blocks)
            ),
        ));
    }
    if orphaned > 0 {
        findings.push(Finding::new(
            "orphaned-blocks",
            Severity::Warning,
            format!(
                "{orphaned} blocks are marked in use but unreachable ({}) — lost \
                 space, or deleted files whose blocks were never freed",
                summarise(&orphaned_blocks)
            ),
        ));
    }

    let free_holding_data_blocks = if empty {
        report_free_data(image, volume.geometry(), &bitmap, &referenced, findings)
    } else {
        Vec::new()
    };
    let free_holding_data = free_holding_data_blocks.len();

    Some(BitmapHealth {
        marked_used: bitmap.used_count(),
        at_risk_blocks,
        orphaned_blocks,
        actually_used: referenced.len(),
        orphaned,
        referenced_but_free,
        covered: bitmap.covered(),
        flagged_valid: bitmap.flagged_valid,
        free_holding_data,
        free_holding_data_blocks,
    })
}

/// On a volume with no entries, report free blocks that hold data, and
/// return them.
fn report_free_data(
    image: &dyn ade_block::BlockSource,
    geometry: &ade_block::Geometry,
    bitmap: &Bitmap,
    referenced: &HashSet<u32>,
    findings: &mut Vec<Finding>,
) -> Vec<u32> {
    // A game that loads its own tracks can still carry a valid, empty root,
    // so Workbench shows a named disk — and leave the blocks it reads marked
    // free, since it never asked AmigaDOS for them. Such a disk reads as empty
    // and unused, and the next write lands on the game (IMP-019). Measured
    // 2026-10-28: of 120 floppy-sized corpus volumes with no entries, 87 hold
    // data in free blocks, 68 of them in more than a thousand. Asked only of
    // an empty volume, because free blocks holding deleted files are ordinary.
    let (holding, listed) = free_holding_data(image, geometry, bitmap, referenced);
    if holding.is_empty() {
        return holding;
    }
    let (blocks, hold) = if holding.len() == 1 {
        ("1 block".to_owned(), "holds")
    } else {
        (format!("{} blocks", holding.len()), "hold")
    };
    if listed == holding.len() {
        // Only what deleting left: the volume was emptied, and nothing says a
        // loader reads it. Still counted, and still guarded by an edit
        // session, because a game mastered as files and then cleared looks the
        // same less one stray block — Starush disk 2 is 1,755 of 1,756.
        findings.push(Finding::new(
            "free-blocks-hold-deleted-files",
            Severity::Info,
            format!(
                "the volume holds no files, but {blocks} the bitmap marks free {hold} what \
                 deleting left ({}) — `ade carve` may recover it, and writing to the volume \
                 would overwrite it",
                summarise(&holding)
            ),
        ));
        return holding;
    }
    let deleted = match listed {
        0 => String::new(),
        1 => "; 1 of them listed by a deleted file's header".to_owned(),
        n => format!("; {n} of them listed by deleted files' headers"),
    };
    findings.push(Finding::new(
        "free-blocks-hold-data",
        Severity::Warning,
        format!(
            "the volume holds no files, but {blocks} the bitmap marks free {hold} data \
             ({}{deleted}) — on a disk like this it is usually a game its own loader reads, \
             and writing to the volume would overwrite it",
            summarise(&holding)
        ),
    ));
    holding
}

/// The bitmap cross-check as JSON, split out to keep `Health::to_json`
/// readable.
fn bitmap_json(b: &BitmapHealth) -> Value {
    Value::Obj(vec![
        ("marked_used", Value::Num(b.marked_used as u64)),
        (
            "at_risk_blocks",
            Value::Arr(
                b.at_risk_blocks
                    .iter()
                    .map(|x| Value::Num(u64::from(*x)))
                    .collect(),
            ),
        ),
        ("actually_used", Value::Num(b.actually_used as u64)),
        ("orphaned", Value::Num(b.orphaned as u64)),
        (
            "referenced_but_free",
            Value::Num(b.referenced_but_free as u64),
        ),
        ("flagged_valid", Value::Bool(b.flagged_valid)),
        ("free_holding_data", Value::Num(b.free_holding_data as u64)),
        ("covered", Value::Num(u64::from(b.covered))),
        (
            // Integer arithmetic: a percentage derived from
            // block counts has no business going through a
            // float and back.
            "fill_percent",
            Value::Num(
                (b.marked_used as u64)
                    .saturating_mul(100)
                    .checked_div(u64::from(b.covered))
                    .unwrap_or(0),
            ),
        ),
    ])
}

/// Blocks the bitmap marks free, that nothing reaches, holding something
/// other than one 32-bit word repeated — zeros, or the fill a formatter
/// wrote: `DOS\0` from AmigaDOS's, `0xE5` from a PC's, and others the corpus
/// shows — with how many of them deleting left behind.
///
/// Deleting leaves what was deleted where it was: a file's or directory's
/// header, its extension blocks, its OFS data blocks and a directory's cache
/// blocks each still carry their type and a valid checksum, and a file's
/// header still lists its data blocks, which on FFS carry nothing of their
/// own. When every block is one of those, the volume was emptied by deleting,
/// which is information rather than a warning: without this, deleting the
/// last file on a disk called it a game. When some are not, it is a warning,
/// and every block counts, because a disk mastered by writing files and then
/// clearing the directory leaves exactly that for its loader to read.
fn free_holding_data(
    image: &dyn ade_block::BlockSource,
    geometry: &ade_block::Geometry,
    bitmap: &Bitmap,
    referenced: &HashSet<u32>,
) -> (Vec<u32>, usize) {
    let read = |b: u32| {
        let mut raw = vec![0u8; geometry.block_size() as usize];
        ade_block::read_at(image, ade_block::BlockIndex(u64::from(b)), &mut raw)
            .ok()
            .map(|()| raw)
    };
    let start = u64::from(geometry.reserved());
    let end = start
        .saturating_add(u64::from(bitmap.covered()))
        .min(geometry.total_blocks());
    let mut holding = Vec::new();
    let mut deleted: HashSet<u32> = HashSet::new();
    for b in start..end {
        let Ok(b) = u32::try_from(b) else { break };
        if bitmap.is_allocated(b) || referenced.contains(&b) || bitmap.is_own_block(b) {
            continue;
        }
        let Some(raw) = read(b) else { continue };
        let word = raw.get(..4).unwrap_or_default();
        // One long repeated — zeros, or a filler — is not data, and neither
        // is what a full `Format` writes into every block (BUG-024): a
        // freshly formatted disk is blank, not a game behind an empty root.
        if raw.chunks(4).all(|w| w == word) || ade_filesystem::format::is_format_fill(&raw) {
            continue;
        }
        holding.push(b);
        if !ade_block::checksum::normal_valid(&raw) {
            continue;
        }
        let kind = ade_endian::u32_at(&raw, 0).unwrap_or(0);
        if matches!(kind, T_LIST | T_DATA | T_DIRCACHE) {
            deleted.insert(b);
        } else if kind == T_HEADER {
            match ade_filesystem::entry::Entry::parse(&raw, b) {
                Ok(e) if e.looks_like_an_entry() && e.kind == EntryKind::File => {
                    claim_deleted(&read, b, raw, &mut deleted);
                }
                Ok(e) if e.looks_like_an_entry() => {
                    deleted.insert(b);
                }
                _ => {}
            }
        }
    }
    let listed = holding.iter().filter(|b| deleted.contains(b)).count();
    (holding, listed)
}

/// Add a deleted file's header, its extension blocks and every data block
/// they list to `claimed`. Bounded by a visited set and a cap, since what it reads is
/// whatever was left in free space (AV-001).
fn claim_deleted(
    read: &dyn Fn(u32) -> Option<Vec<u8>>,
    header: u32,
    raw: Vec<u8>,
    claimed: &mut HashSet<u32>,
) {
    /// More extension blocks than a double-density floppy could need.
    const CAP: usize = 64;
    let size = raw.len();
    let mut seen = HashSet::new();
    let (mut block, mut raw) = (header, raw);
    while seen.len() < CAP && seen.insert(block) {
        claimed.insert(block);
        let high = ade_endian::u32_at(&raw, 8).unwrap_or(0) as usize;
        for index in 0..high.min(size / 4) {
            let at = size
                .checked_sub(204)
                .and_then(|base| base.checked_sub(index.saturating_mul(4)));
            match at.map(|at| ade_endian::u32_at(&raw, at)) {
                Some(Ok(0)) => {}
                Some(Ok(data)) => {
                    claimed.insert(data);
                }
                _ => break,
            }
        }
        let next = size
            .checked_sub(8)
            .and_then(|at| ade_endian::u32_at(&raw, at).ok())
            .unwrap_or(0);
        let Some(next_raw) = (next != 0).then(|| read(next)).flatten() else {
            break;
        };
        (block, raw) = (next, next_raw);
    }
}

/// Severity for the faults `Inspection` already knows about.
fn severity_of(code: &str) -> Severity {
    match code {
        // Cosmetic: 567 corpus images have a day-zero datestamp and are
        // otherwise perfect.
        "datestamp-day-zero" | "datestamp-minutes-range" | "datestamp-ticks-range" => {
            Severity::Info
        }
        // The volume header itself is damaged.
        "rootblock-checksum" => Severity::Error,
        // Everything else — structural, but survivable and common: a stale
        // bitmap flag, undocumented dostype bits, an over-long name length.
        _ => Severity::Warning,
    }
}

impl Health {
    /// The report as a JSON value (F-015).
    #[must_use]
    pub fn to_json(&self) -> Value {
        let (info, warning, error) = self.counts();
        Value::Obj(vec![
            ("image", self.inspection.to_json()),
            (
                "kind",
                Value::Obj(vec![
                    ("code", Value::str(self.kind.as_str())),
                    ("summary", Value::str(self.kind.summary())),
                ]),
            ),
            (
                "examined",
                Value::opt(self.examined.as_ref(), |e| {
                    Value::Obj(vec![
                        ("volume", Value::str(e.volume.clone())),
                        ("rootblock", Value::Num(u64::from(e.rootblock))),
                        ("partition", Value::opt(e.partition.as_ref(), Value::str)),
                    ])
                }),
            ),
            (
                "tree",
                Value::Obj(vec![
                    ("directories", Value::Num(self.directories as u64)),
                    ("files", Value::Num(self.files as u64)),
                    ("bytes_recovered", Value::Num(self.bytes_recovered)),
                ]),
            ),
            (
                "dircache",
                Value::opt(self.dircache.as_ref(), |d| {
                    Value::Obj(vec![
                        ("directories", Value::Num(d.directories as u64)),
                        ("blocks", Value::Num(d.blocks as u64)),
                        ("records", Value::Num(d.records as u64)),
                        ("disagreements", Value::Num(d.disagreements as u64)),
                    ])
                }),
            ),
            ("bitmap", Value::opt(self.bitmap.as_ref(), bitmap_json)),
            (
                "summary",
                Value::Obj(vec![
                    ("info", Value::Num(info as u64)),
                    ("warning", Value::Num(warning as u64)),
                    ("error", Value::Num(error as u64)),
                    (
                        "worst",
                        Value::opt(self.worst(), |s| Value::str(s.as_str())),
                    ),
                ]),
            ),
            (
                "findings",
                Value::Arr(
                    self.findings
                        .iter()
                        .map(|f| {
                            Value::Obj(vec![
                                ("code", Value::str(f.code)),
                                ("severity", Value::str(f.severity.as_str())),
                                ("message", Value::str(f.message.clone())),
                                ("block", Value::opt(f.block, |b| Value::Num(u64::from(b)))),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

/// Render a block list compactly: a health report naming 15,863 blocks
/// individually is worse than one naming none.
fn summarise(blocks: &[u32]) -> String {
    const SHOWN: usize = 6;
    let head: Vec<String> = blocks.iter().take(SHOWN).map(u32::to_string).collect();
    if blocks.len() > SHOWN {
        format!(
            "{}, and {} more",
            head.join(", "),
            blocks.len().saturating_sub(SHOWN)
        )
    } else {
        head.join(", ")
    }
}

/// Findings that describe the *volume* rather than anything found in it.
///
/// Pushed before the tree walk because they change how everything after them
/// should be read.
fn volume_prelude(inspection: &Inspection, volume: &Volume<'_>, findings: &mut Vec<Finding>) {
    // F-007: everything below reads a reconstruction, not the file. Said
    // before any of it, because "880 orphaned blocks" means something quite
    // different on a disk half of which could not be decoded — there the
    // blocks are not lost, they were never recovered.
    if let Some(assembly) = &inspection.assembly {
        findings.push(Finding::new(
            "volume-reconstructed",
            Severity::Info,
            format!(
                "this volume was reassembled from a raw-track container — {} of {} sectors \
                 recovered ({}% of a disk). Missing sectors read as zeros, so unreachable \
                 blocks and short files below are expected rather than damage",
                assembly.sectors_placed,
                assembly.sectors_total,
                assembly.percent_complete()
            ),
        ));
    }

    // D-013: the long-name block layout is not implemented, and a classic read
    // of one does not fail — it silently produces the wrong name. The entry
    // blocks share a primary type, a secondary type and a checksum algorithm
    // with classic ones, and a wrong reading still checksums, so nothing
    // downstream will notice. Say so rather than present names that cannot
    // have been read correctly.
    if volume
        .dostype()
        .is_some_and(|d| d.mode() == Mode::LongNames)
    {
        findings.push(Finding::new(
            "lnfs-unsupported",
            Severity::Warning,
            "this volume uses the long-name layout (LNFS), which is not implemented \
             (D-013) — names and comments are being read at their classic offsets \
             and are unreliable; block accounting and checksums are not affected",
        ));
    }
}

/// Choose the window to examine, if the image is a partitioned device.
///
/// `Ok(None)` means the image is a single volume and should be examined as it
/// stands. `Err(())` means the caller named a partition that is not there, so
/// examining anything at all would answer a question nobody asked — a finding
/// is pushed and the report stops.
fn select_window<'a>(
    image: &'a dyn ade_block::BlockSource,
    inspection: &Inspection,
    wanted: Option<&str>,
    findings: &mut Vec<Finding>,
) -> Result<Option<ade_container::Window<'a>>, ()> {
    for fault in &inspection.partition_faults {
        findings.push(Finding::new(
            "partition-table-broken",
            Severity::Error,
            fault.clone(),
        ));
    }
    if inspection.partitions.is_empty() {
        if let Some(name) = wanted {
            findings.push(Finding::new(
                "no-partition-table",
                Severity::Error,
                format!("no partition table, so no partition {name:?}"),
            ));
            return Err(());
        }
        return Ok(None);
    }

    // A name is matched first, then an index, because a drive legitimately
    // named "0" should reach itself rather than the first partition.
    let index = match wanted {
        None => 0,
        Some(name) => {
            let found = inspection
                .partitions
                .iter()
                .position(|p| p.name.eq_ignore_ascii_case(name))
                .or_else(|| {
                    name.parse::<usize>()
                        .ok()
                        .filter(|i| *i < inspection.partitions.len())
                });
            let Some(i) = found else {
                findings.push(Finding::new(
                    "no-such-partition",
                    Severity::Error,
                    format!("this device has no partition {name:?}"),
                ));
                return Err(());
            };
            i
        }
    };
    let Some(chosen) = inspection.partitions.get(index) else {
        return Ok(None);
    };

    let blocks = u32::try_from(
        chosen
            .blocks
            .saturating_mul(512)
            .checked_div(u64::from(chosen.block_size))
            .unwrap_or(0),
    )
    .unwrap_or(u32::MAX);
    match ade_container::Window::new(
        image,
        chosen.first_block,
        blocks,
        chosen.block_size,
        chosen.reserved,
    ) {
        Ok(w) => Ok(Some(w)),
        Err(e) => {
            findings.push(Finding::new(
                "partition-out-of-range",
                Severity::Error,
                format!(
                    "partition {index} ({}) does not fit the device: {e}",
                    chosen.name
                ),
            ));
            Err(())
        }
    }
}

/// A report for an image that yielded no volume to examine.
///
/// The findings say why; everything a tree walk would have filled in is empty
/// rather than zeroed-and-plausible.
fn barren(inspection: Inspection, findings: Vec<Finding>) -> Health {
    Health {
        kind: kind_without_volume(&inspection),
        inspection,
        bitmap: None,
        dircache: None,
        directories: 0,
        files: 0,
        bytes_recovered: 0,
        findings,
        examined: None,
    }
}
