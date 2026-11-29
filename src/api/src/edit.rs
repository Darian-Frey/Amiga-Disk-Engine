//! Editing a disk, and saving the result (D-018).
//!
//! The filesystem layer knows how to place a directory or a file on a volume
//! ([`ade_filesystem::edit`]). This is everything around that a front end
//! would otherwise have to get right for itself, and every part of it is one
//! of D-018's four terms:
//!
//! 1. **Edits are buffered.** A [`Session`] holds the image in memory. An edit
//!    changes that and nothing else, so closing without saving costs nothing,
//!    and undo is a stack of earlier copies rather than a promise about a
//!    file.
//! 2. **A save over the file the image was opened from is a separate,
//!    confirmed call** — [`Session::save_over_original`] — which keeps the
//!    original beside it as `.orig` the first time (D-020, amending D-018's
//!    "never"). [`Session::save_as`] still refuses that file, and any other
//!    existing file the session did not make: the majority behaviour IMP-010
//!    records, and the one that matches a preservation tool.
//! 3. **A save is atomic.** A temporary file beside the destination, flushed,
//!    then renamed over it. A process killed halfway leaves the old file or
//!    the new one, never a torn one.
//! 4. **An edit must leave a disk ADE accepts.** Each one is checked with the
//!    health report before it is kept: if the result has a warning or error
//!    the disk did not already have, the edit is undone and refused. The other
//!    half of part four — ADFlib mounting the result — is the test suite's,
//!    since D-002 forbids linking the oracle into anything that ships.
//!
//! # What can be edited
//!
//! Plain ADFs and unpartitioned hardfiles: images whose file *is* their
//! blocks, so what is saved is the same kind of file that was opened. A
//! compressed or flux container would have to be saved as something other
//! than what it was, and a partitioned device needs a partition chosen; both
//! are refused with the reason rather than quietly converted.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use ade_block::Geometry;
use ade_filesystem::edit::{self as fs_edit, Draft, EditError as FsEditError, Writes};
use ade_filesystem::entry::EntryKind;
use ade_filesystem::format::Stamp;
use ade_filesystem::repair;
use ade_filesystem::volume::{FsError, Volume};
pub use ade_filesystem::wipe::Wiped;

use crate::health::{self, Severity};
use crate::store::{Region, Store};
use ade_container::bytes::ByteSource;
use ade_container::file::FileBytes;
use std::borrow::Cow;

mod table;

pub use table::Imported;

/// How much memory the undo history may hold.
///
/// Sixty floppies, or one hard disk. Past this the oldest step is dropped:
/// running out of undo is a nuisance, running out of memory is a crash.
const UNDO_BUDGET: usize = 64 * 1024 * 1024;

/// Why an edit or a save was refused.
#[derive(Debug)]
pub enum EditError {
    /// The image is not one ADE can edit and save back in the same form.
    NotEditable(String),
    /// The disk already has damage an edit could make worse.
    Unsound(String),
    /// The filesystem layer refused the edit.
    Refused(FsEditError),
    /// The edit was made and then undone, because the health report found
    /// new problems with the result. Each string is one of them.
    ///
    /// This is a bug in ADE rather than in the disk, and is reported as one.
    WouldDamage(Vec<String>),
    /// A path inside the volume did not resolve.
    Lookup(FsError),
    /// The destination is the file the image was opened from (D-018 part 2).
    WouldOverwriteOriginal,
    /// The destination already exists and is not one this session made.
    Exists,
    /// There is nowhere to save to yet: the first save is a Save As.
    NoDestination,
    /// The session was not opened from a file, so there is no original to
    /// save over.
    NoOriginal,
    /// The original file changed on disk after it was opened. Saving over it
    /// would destroy changes this session never saw (D-020).
    ChangedOnDisk,
    /// The volume holds no entries, but this many blocks its bitmap marks
    /// free hold data — usually a game its own loader reads — and the caller
    /// has not said to write over them (IMP-019).
    FreeBlocksHoldData(usize),
    /// Reading or writing a file failed.
    Io(std::io::Error),
}

impl core::fmt::Display for EditError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotEditable(why) | Self::Unsound(why) => f.write_str(why),
            Self::Refused(e) => write!(f, "{e}"),
            Self::WouldDamage(found) => write!(
                f,
                "ADE undid this edit because the result failed its own health check \
                 (this is a bug in ADE): {}",
                found.join("; ")
            ),
            Self::Lookup(e) => write!(f, "{e}"),
            Self::WouldOverwriteOriginal => f.write_str(
                "that is the file this disk was opened from; Save As always makes a new \
                 file, and Save is what writes over the original (D-020)",
            ),
            Self::NoOriginal => f.write_str("this disk was not opened from a file"),
            Self::ChangedOnDisk => f.write_str(
                "the file has changed on disk since it was opened; saving over it would lose \
                 those changes, so use Save As",
            ),
            Self::Exists => f.write_str("already exists, refusing to overwrite"),
            Self::FreeBlocksHoldData(n) => write!(
                f,
                "the volume holds no files, but {n} {} its bitmap marks free {} data — on a \
                 disk like this usually a game its own loader reads — and writing here would \
                 overwrite it; ADE does that only when told to",
                if *n == 1 { "block" } else { "blocks" },
                if *n == 1 { "holds" } else { "hold" },
            ),
            Self::NoDestination => f.write_str("nothing has been saved yet; use Save As"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl core::error::Error for EditError {}

impl From<FsEditError> for EditError {
    fn from(e: FsEditError) -> Self {
        Self::Refused(e)
    }
}

/// One step of history: the blocks an edit changed, each holding the version
/// the image does *not* have — the one before the edit while the step is on
/// the undo stack, the one after it on the redo stack (D-024 part 7).
///
/// Applying a step swaps its blocks with the image's, which makes it its own
/// inverse: undo and redo are the same operation, and neither copies the
/// image. An edit to a 500 MB hardfile that changes ten blocks is ten blocks
/// of history, where a whole-image snapshot was 500 MB.
#[derive(Debug, Clone, Default)]
struct Step {
    /// Each changed chunk: its byte offset on the image, and the version it
    /// holds.
    chunks: Vec<(usize, Vec<u8>)>,
    /// The areas — the image, or partitions of a device — the step wrote
    /// in, by index: what to examine again after undoing or redoing it.
    areas: std::collections::BTreeSet<usize>,
    /// Whether it changed the partition table, so that undoing or redoing it
    /// changes what the partitions are and the session reads them again.
    table: bool,
    /// When the image changed length — which no edit does, but a step must
    /// not be wrong if one ever did — the other whole image instead.
    whole: Option<Vec<u8>>,
}

/// The granularity [`Step::between`] compares in: one 512-byte block.
#[cfg(test)]
const CHUNK: usize = 512;

impl Step {
    /// Make `writes` in `bytes` — block number to new contents, `block_size`
    /// bytes each — and return the step that takes them back: the blocks
    /// they replaced, as they were. No copy of the image, and no comparing
    /// it afterwards (IMP-023).
    ///
    /// The writes are numbered in an area — the image, or one partition's
    /// part of it — at byte `offset` of the image, and `area` is its index;
    /// the step records image offsets, so it can be undone whatever area is
    /// being edited by then.
    fn make(
        store: &mut Store,
        writes: &Writes,
        block_size: usize,
        (offset, area): (usize, usize),
    ) -> Self {
        let mut chunks = Vec::with_capacity(writes.len());
        for (&block, raw) in writes {
            let at = offset.saturating_add((block as usize).saturating_mul(block_size));
            let mut there = vec![0u8; raw.len()];
            if store.read_at(at as u64, &mut there) && store.write(at as u64, raw) {
                chunks.push((at, there));
            }
        }
        Self {
            chunks,
            areas: std::collections::BTreeSet::from([area]),
            table: false,
            whole: None,
        }
    }

    /// The step from `before` to `after`: every chunk that differs, holding
    /// `before`'s version.
    #[cfg(test)]
    fn between(before: Vec<u8>, after: &[u8]) -> Self {
        if before.len() != after.len() {
            return Self {
                chunks: Vec::new(),
                areas: std::collections::BTreeSet::from([0]),
                table: false,
                whole: Some(before),
            };
        }
        let chunks = before
            .chunks(CHUNK)
            .zip(after.chunks(CHUNK))
            .enumerate()
            .filter(|(_, (old, new))| old != new)
            .map(|(i, (old, _))| (i.saturating_mul(CHUNK), old.to_vec()))
            .collect();
        Self {
            chunks,
            areas: std::collections::BTreeSet::from([0]),
            table: false,
            whole: None,
        }
    }

    /// Swap this step's blocks with the image's.
    fn apply(&mut self, store: &mut Store) {
        if let Some(whole) = self.whole.as_mut() {
            store.swap_whole(whole);
            return;
        }
        let mut there = Vec::new();
        for (at, chunk) in &mut self.chunks {
            there.resize(chunk.len(), 0);
            if store.read_at(*at as u64, &mut there) && store.write(*at as u64, chunk) {
                chunk.copy_from_slice(&there);
            }
        }
    }

    /// Fold a later step of the same group into this one: chunks this step
    /// already holds keep their earlier version, the rest are added.
    fn absorb(&mut self, later: Self) {
        if self.whole.is_some() {
            return;
        }
        if later.whole.is_some() {
            *self = later;
            return;
        }
        self.areas.extend(later.areas.iter().copied());
        self.table |= later.table;
        let held: std::collections::HashSet<usize> =
            self.chunks.iter().map(|(at, _)| *at).collect();
        self.chunks.extend(
            later
                .chunks
                .into_iter()
                .filter(|(at, _)| !held.contains(at)),
        );
    }

    /// The bytes this step holds.
    fn size(&self) -> usize {
        self.whole
            .as_ref()
            .map_or_else(|| self.chunks.iter().map(|(_, c)| c.len()).sum(), Vec::len)
    }
}

/// One place an edit can land: the image itself, or one partition of a
/// partitioned device (D-024).
#[derive(Debug, Clone)]
struct Area {
    /// The partition's drive name; `None` for the image itself.
    name: Option<String>,
    /// Where it starts on the image, in bytes.
    offset: usize,
    /// Its own shape: blocks numbered from its start.
    geometry: Geometry,
    /// Its health state while another area is selected; `None` while it is
    /// the one selected, or when its volume does not mount and so cannot be
    /// edited.
    saved: Option<AreaState>,
    /// Whether its volume mounts.
    mounts: bool,
}

/// What a session tracks about one area's health between edits.
#[derive(Debug, Clone)]
struct AreaState {
    baseline: HashMap<&'static str, usize>,
    unsound: Option<String>,
    free_holding_data: usize,
    free_data: FreeData,
}

/// A disk open for editing.
pub struct Session {
    /// The image: held, or left in its file with what edits wrote laid over
    /// it (ROADMAP §Scale).
    store: Store,
    /// Whether the image is a partitioned hard disk — even one whose table
    /// lists no partitions.
    partitioned: bool,
    /// The selected area's shape. Every edit is planned in it.
    geometry: Geometry,
    /// Where the selected area starts on the image, in bytes.
    offset: usize,
    /// Every place an edit can land, and which is selected.
    areas: Vec<Area>,
    current: usize,
    /// The file it was opened from, which is never written.
    origin: Option<PathBuf>,
    /// Where this session last saved, which may be saved over again.
    destination: Option<PathBuf>,
    /// Warnings and errors the current bytes already carry, by code.
    baseline: HashMap<&'static str, usize>,
    /// Why no edit but a repair may be made, while the bitmap marks live
    /// blocks free.
    unsound: Option<String>,
    /// On a volume with no entries, the blocks the bitmap marks free that
    /// hold data (IMP-019): an edit that takes or wipes a free block is
    /// refused while this is non-zero and `free_data` protects them.
    free_holding_data: usize,
    free_data: FreeData,
    /// History, as the blocks each edit changed (D-024 part 7): never whole
    /// images, which on a hard disk would be several copies of it.
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Whether there are edits no save has captured.
    dirty: bool,
    /// A fixed datestamp for edits, in place of the clock.
    clock: Option<Stamp>,
    /// The original file's length and CRC32 as this session last knew it: at
    /// open, then after each save over it. A mismatch means somebody else
    /// wrote it in between (D-020).
    origin_digest: Option<(u64, u32)>,
    /// Where this session kept the original before first saving over it.
    backup: Option<PathBuf>,
    /// How many groups are open; edits inside one undo as one (IMP-014).
    group_depth: u32,
    /// Whether the open group has saved its undo snapshot yet. Only its first
    /// edit does: that snapshot is the state before the whole group.
    group_snapshot: bool,
}

impl Session {
    /// Open an image file for editing.
    ///
    /// # Errors
    /// [`EditError::Io`] if it cannot be read; [`EditError::NotEditable`] or
    /// [`EditError::Unsound`] as for [`Self::from_bytes`].
    pub fn open(path: &Path) -> Result<Self, EditError> {
        Self::open_over(path, crate::input::WHOLE_UP_TO)
    }

    /// [`Self::open`], reading in place any image larger than `limit` whose
    /// blocks are its file's — a plain hardfile or a partitioned disk —
    /// rather than holding it (ROADMAP §Scale).
    ///
    /// # Errors
    /// As [`Self::open`].
    pub fn open_over(path: &Path, limit: u64) -> Result<Self, EditError> {
        let file = fs::File::open(path).map_err(EditError::Io)?;
        let about = file.metadata().map_err(EditError::Io)?;
        let mut session = if about.is_file() && about.len() > limit {
            let bytes = FileBytes::new(file).map_err(EditError::Io)?;
            let kind = ade_container::sniff(&crate::inspect::head_of(&bytes), bytes.size()).kind;
            if crate::inspect::reads_in_place(kind) {
                Self::from_store(Store::file(bytes))?
            } else {
                Self::from_bytes(fs::read(path).map_err(EditError::Io)?)?
            }
        } else {
            Self::from_bytes(fs::read(path).map_err(EditError::Io)?)?
        };
        session.origin = Some(path.to_path_buf());
        session.origin_digest = Some(session.store.digest());
        Ok(session)
    }

    /// Edit bytes already in memory.
    ///
    /// # Errors
    /// [`EditError::NotEditable`] for anything but a plain ADF or an
    /// unpartitioned hardfile holding a volume.
    ///
    /// A disk whose bitmap marks live blocks free opens, but every edit on it
    /// but [`Self::repair`] is refused with [`EditError::Unsound`]: any
    /// allocation could land on data, and refusing is the only safe answer
    /// until the bitmap is repaired.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, EditError> {
        let head = bytes
            .get(..crate::inspect::HEAD_BYTES.min(bytes.len()))
            .unwrap_or(&[]);
        if ade_container::sniff(head, bytes.len() as u64).kind == ade_container::Kind::Gzip {
            // A compressed partitioned disk is edited as the disk it holds.
            let (bytes, _) = crate::inspect::unwrap_container(bytes);
            return Self::device(Store::held(bytes));
        }
        Self::from_store(Store::held(bytes))
    }

    /// A session over an image: a plain one, or a partitioned disk.
    fn from_store(store: Store) -> Result<Self, EditError> {
        if let Some((_, geometry)) = crate::inspect::plain_volume_geometry(&store) {
            let whole = Area {
                name: None,
                offset: 0,
                geometry,
                saved: None,
                mounts: true,
            };
            return Self::assemble(store, vec![whole], 0, false);
        }
        Self::device(store)
    }

    /// A session over a partitioned disk.
    fn device(store: Store) -> Result<Self, EditError> {
        let inspection = crate::inspect::inspect_in_place(&store);
        if !matches!(
            inspection.detection.kind,
            ade_container::sniff::Kind::RigidDisk
        ) || inspection.rdb.is_none()
        {
            return Err(EditError::NotEditable(
                "ADE edits plain ADF images, hardfiles, and partitioned hard disk images; \
                 convert this one to ADF first"
                    .to_owned(),
            ));
        }
        let faults = table_faults(&inspection, store.len());
        if !faults.is_empty() {
            return Err(EditError::NotEditable(format!(
                "the partition table is not sound, so ADE will not write to this disk: {}",
                faults.join("; ")
            )));
        }
        let areas = device_areas(&inspection);
        // A sound table whose partitions hold no volume ADE can mount — or
        // that has none — still opens: its table can be edited, a partition
        // added and formatted. File edits wait for a volume.
        let first = areas.iter().position(|a| a.mounts).unwrap_or(areas.len());
        Self::assemble(store, areas, first, true)
    }

    /// A session over `store` with `current` of `areas` selected — or none,
    /// on a partitioned disk with no volume ADE can mount.
    fn assemble(
        store: Store,
        areas: Vec<Area>,
        current: usize,
        partitioned: bool,
    ) -> Result<Self, EditError> {
        let (geometry, offset) = match areas.get(current) {
            Some(area) => (area.geometry, area.offset),
            None if partitioned => (Geometry::DD_FLOPPY, 0),
            None => return Err(EditError::NotEditable("no area to edit".to_owned())),
        };
        let mut session = Self {
            store,
            partitioned,
            geometry,
            offset,
            areas,
            current,
            origin: None,
            destination: None,
            unsound: None,
            free_holding_data: 0,
            free_data: FreeData::Unprotected,
            baseline: HashMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            clock: None,
            group_depth: 0,
            group_snapshot: false,
            origin_digest: None,
            backup: None,
        };
        if !session.has_volume() {
            return Ok(session);
        }
        let report = session.examine(current);
        if report.examined.is_none() {
            return Err(EditError::NotEditable(
                "there is no volume on this image that ADE can mount".to_owned(),
            ));
        }
        session.load(&AreaState::of(&report, None));
        Ok(session)
    }

    /// Whether a volume is selected for file edits: always on a floppy or
    /// hardfile, and on a partitioned disk unless no partition holds one
    /// ADE can mount.
    #[must_use]
    pub fn has_volume(&self) -> bool {
        self.areas.get(self.current).is_some_and(|a| a.mounts)
    }

    /// Refuse a file edit when no volume is selected: on a partitioned disk
    /// whose partitions hold none ADE can mount, the table is all there is
    /// to edit.
    fn require_volume(&self) -> Result<(), EditError> {
        if self.has_volume() {
            return Ok(());
        }
        if let Some(name) = self.partition() {
            return Err(EditError::NotEditable(format!(
                "partition {name} holds no volume ADE can mount; format it, or select one that \
                 does"
            )));
        }
        Err(EditError::NotEditable(
            "no partition on this disk holds a volume ADE can mount; add one, or select one \
             that does"
                .to_owned(),
        ))
    }

    /// Whether the image is a partitioned hard disk.
    #[must_use]
    pub const fn is_partitioned(&self) -> bool {
        self.partitioned
    }

    /// Examine area `index` — on a device, that partition alone; the table
    /// is held to D-024's checks when the session opens, and no edit can
    /// write outside the partition it was planned in.
    fn examine(&self, index: usize) -> health::Health {
        let name = self.areas.get(index).and_then(|a| a.name.clone());
        health::examine_in_place(&self.store, name.as_deref())
    }

    /// As [`Self::examine`] for the selected area, with the blocks in use.
    fn examine_in_use(&self) -> (health::Health, std::collections::HashSet<u32>) {
        let name = self.areas.get(self.current).and_then(|a| a.name.clone());
        health::examine_in_place_in_use(&self.store, name.as_deref())
    }

    fn load(&mut self, state: &AreaState) {
        self.baseline.clone_from(&state.baseline);
        self.unsound.clone_from(&state.unsound);
        self.free_holding_data = state.free_holding_data;
        self.free_data = state.free_data;
    }

    fn state(&self) -> AreaState {
        AreaState {
            baseline: self.baseline.clone(),
            unsound: self.unsound.clone(),
            free_holding_data: self.free_holding_data,
            free_data: self.free_data,
        }
    }

    /// The partitions of a partitioned device, by drive name, and whether
    /// each holds a volume ADE can edit. Empty for an unpartitioned image.
    #[must_use]
    pub fn partitions(&self) -> Vec<(String, bool)> {
        self.areas
            .iter()
            .filter_map(|a| a.name.clone().map(|n| (n, a.mounts)))
            .collect()
    }

    /// The partition later edits go to, on a partitioned device.
    #[must_use]
    pub fn partition(&self) -> Option<&str> {
        self.areas.get(self.current).and_then(|a| a.name.as_deref())
    }

    /// Send later edits, lookups and repairs to the partition `wanted` —
    /// by drive name, ignoring case, or by index — on a partitioned device.
    /// Block numbers are then that partition's, counted from its start.
    /// History stays the device's: Undo takes back the last edit wherever it
    /// was made.
    ///
    /// # Errors
    /// [`EditError::NotEditable`] on an image with no partitions, for a
    /// partition the device does not have, or one holding no volume ADE can
    /// mount. The selection is unchanged.
    pub fn select_partition(&mut self, wanted: &str) -> Result<(), EditError> {
        if !self.is_partitioned() {
            return Err(EditError::NotEditable(format!(
                "this image has no partitions, so no partition {wanted:?}"
            )));
        }
        let index = self
            .areas
            .iter()
            .position(|a| {
                a.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
            })
            .or_else(|| {
                wanted
                    .parse::<usize>()
                    .ok()
                    .filter(|i| *i < self.areas.len())
            })
            .ok_or_else(|| {
                let names: Vec<String> = self.areas.iter().filter_map(|a| a.name.clone()).collect();
                EditError::NotEditable(format!(
                    "no partition {wanted:?}; this device has {}",
                    names.join(", ")
                ))
            })?;
        self.select_partition_at(index)
    }

    /// As [`Self::select_partition`], by the partition's place in the table
    /// — the index the C ABI and [`crate::inspect_bytes`] number partitions
    /// by.
    ///
    /// # Errors
    /// As [`Self::select_partition`].
    pub fn select_partition_at(&mut self, index: usize) -> Result<(), EditError> {
        if !self.is_partitioned() {
            return Err(EditError::NotEditable(
                "this image has no partitions to select".to_owned(),
            ));
        }
        if index == self.current {
            return Ok(());
        }
        let state = self.state_of(index)?;
        let previous = self.state();
        if let Some(area) = self.areas.get_mut(self.current) {
            area.saved = Some(previous);
        }
        if let Some(area) = self.areas.get_mut(index) {
            area.saved = None;
            self.geometry = area.geometry;
            self.offset = area.offset;
        }
        self.current = index;
        self.load(&state);
        Ok(())
    }

    /// What partition `index` — not the selected one — is known to be like,
    /// examining it the first time it is asked about and keeping the answer
    /// for when it is selected.
    fn state_of(&mut self, index: usize) -> Result<AreaState, EditError> {
        let Some(target) = self.areas.get(index) else {
            return Err(EditError::NotEditable(format!(
                "no partition {index}; this device has {}",
                self.areas.len()
            )));
        };
        // One that holds no volume ADE can mount is selected all the same,
        // so it can be formatted (IMP-032); every other edit there is
        // refused, naming it (`require_volume`).
        if !target.mounts {
            return Ok(AreaState::empty());
        }
        if let Some(state) = target.saved.clone() {
            return Ok(state);
        }
        let report = self.examine(index);
        if report.examined.is_none() {
            return Err(EditError::NotEditable(format!(
                "partition {} holds no volume ADE can mount",
                target_name(&self.areas, index)
            )));
        }
        let state = AreaState::of(&report, None);
        if let Some(area) = self.areas.get_mut(index) {
            area.saved = Some(state.clone());
        }
        Ok(state)
    }

    /// The selected area as blocks: the image, or one partition of it.
    fn region(&self) -> Region<'_> {
        self.store.region(self.offset as u64, self.geometry)
    }

    /// A draft of the selected area, nothing yet written.
    fn draft(&self) -> Draft<'_> {
        Draft::over(Box::new(self.region()), self.geometry)
    }

    /// The image as it now stands: borrowed when the session holds it, and
    /// copied — the whole image — when it is read from its file
    /// ([`Self::reads_in_place`]).
    #[must_use]
    pub fn bytes(&self) -> Cow<'_, [u8]> {
        self.store
            .held_bytes()
            .map_or_else(|| Cow::Owned(self.store.to_vec()), Cow::Borrowed)
    }

    /// The image's length in bytes.
    #[must_use]
    pub fn image_len(&self) -> u64 {
        self.store.len()
    }

    /// Whether the image is read from its file rather than held — every
    /// image past [`crate::input::WHOLE_UP_TO`] that [`Self::open`] can read
    /// in place. What edits write is then all the session holds of it.
    #[must_use]
    pub const fn reads_in_place(&self) -> bool {
        self.store.in_place()
    }

    /// The bytes the session holds for the image: the whole image when it is
    /// held, and what edits have written over it when it is read in place.
    #[must_use]
    pub fn held(&self) -> usize {
        self.store
            .held_bytes()
            .map_or_else(|| self.store.changed_bytes(), <[u8]>::len)
    }

    /// The image as it now stands, to browse: read where it is, through a
    /// second handle on its file and a copy of what the edits wrote — or, for
    /// an image the session holds, a copy of it. Later edits do not change
    /// it.
    ///
    /// # Errors
    /// [`crate::InspectionError`] if it cannot be read as an image.
    pub fn image(&self) -> Result<crate::Image, crate::InspectionError> {
        crate::Image::from_store(self.store.snapshot()?)
    }

    /// The image as it now stands, inspected in place.
    #[must_use]
    pub fn inspect(&self) -> crate::Inspection {
        crate::inspect::inspect_in_place(&self.store)
    }

    /// The whole image as it now stands, examined in place — on a
    /// partitioned disk, the disk rather than the selected partition.
    #[must_use]
    pub fn examine_image(&self) -> health::Health {
        health::examine_in_place(&self.store, None)
    }

    /// Write the image as it now stands to `out`, a piece at a time.
    ///
    /// # Errors
    /// Whatever writing reports, or reading the image from its file.
    pub fn write_into(&self, out: &mut dyn Write) -> std::io::Result<()> {
        self.store.write_into(out)
    }

    /// The volume's shape.
    #[must_use]
    pub const fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// The rootblock's block number: the parent to give for the top level.
    #[must_use]
    pub fn root(&self) -> u32 {
        u32::try_from(self.geometry.root_block().0).unwrap_or(0)
    }

    /// Whether there are edits no save has captured.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Where the next [`Self::save`] would write, if anywhere.
    #[must_use]
    pub fn destination(&self) -> Option<&Path> {
        self.destination.as_deref()
    }

    /// The directory at a slash-separated path, as a block to pass as a
    /// parent. An empty path is the root.
    ///
    /// # Errors
    /// [`EditError::Lookup`] if it does not resolve, or is not a directory.
    pub fn directory(&self, path: &str) -> Result<u32, EditError> {
        let view = self.view();
        let volume = Volume::mount(&view).map_err(EditError::Lookup)?;
        let entry = volume.lookup(path).map_err(EditError::Lookup)?;
        if !entry.kind.is_directory() {
            return Err(EditError::Lookup(FsError::NotADirectory {
                name: entry.name_lossy(),
            }));
        }
        Ok(entry.block)
    }

    /// The entry at a slash-separated path, as a block to delete or rename.
    ///
    /// Resolved as AmigaDOS resolves it (BUG-013), so a name held twice gives
    /// the copy an Amiga would open.
    ///
    /// # Errors
    /// [`EditError::Lookup`] if it does not resolve.
    pub fn entry(&self, path: &str) -> Result<u32, EditError> {
        let view = self.view();
        let volume = Volume::mount(&view).map_err(EditError::Lookup)?;
        Ok(volume.lookup(path).map_err(EditError::Lookup)?.block)
    }

    /// Every deleted file and directory on the disk, as [`crate::carve`]
    /// finds and grades them — read in place, without a copy of the image.
    #[must_use]
    pub fn deleted(&self) -> Vec<crate::carve::Carved> {
        crate::carve::carve_source(&self.view())
    }

    /// The session's own bytes as blocks a volume can be mounted on — a draft
    /// with nothing written, so reading needs no copy of the image (IMP-023).
    fn view(&self) -> Draft<'_> {
        self.draft()
    }

    /// Delete the entry at `block`: a file, a soft link, or an empty
    /// directory. Its blocks are freed and left as they were, as AmigaDOS
    /// leaves them, so the carver can still find it (SPEC §Deletion).
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn delete(&mut self, block: u32) -> Result<(), EditError> {
        self.require_volume()?;
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::delete_in(bytes, geometry, block, when).map(|()| block))
            .map(|_| ())
    }

    /// Put back the deleted file or directory whose header is at `block`
    /// (F-012) — the inverse of [`Self::delete`] and of AmigaDOS's `Delete`.
    ///
    /// Kept, like every edit, only if the health report finds nothing new.
    /// Refused when the filesystem layer refuses (a block in use again, a
    /// deleted directory, a name taken — see
    /// [`ade_filesystem::edit::undelete`]), and when an OFS file is only
    /// partly confirmed by its own data blocks: some of them name another
    /// header or fail their checksums, so their contents are not this file's,
    /// and putting it back would present them as if they were. An FFS file
    /// cannot be confirmed either way and is put back; [`crate::carve`] says
    /// how far its contents can be trusted.
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn undelete(&mut self, block: u32) -> Result<(), EditError> {
        self.require_volume()?;
        {
            let view = self.view();
            if let Some(c) = crate::carve::carve_one(&view, block)
                && let crate::carve::Evidence::Partial { good, bad } = c.evidence
            {
                return Err(EditError::Refused(FsEditError::NotRestorable(format!(
                    "{}: {bad} of its data blocks no longer name it and {good} do, so part of \
                     its contents is something else now; `ade carve` recovers the part that \
                     is still its own",
                    c.name
                ))));
            }
        }
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::undelete_in(bytes, geometry, block, when).map(|()| block))
            .map(|_| ())
    }

    /// Delete the entry at `block` and, if it is a directory, everything in
    /// it — deepest first, as one step for undo (IMP-014). Returns how many
    /// entries went.
    ///
    /// Each removal is checked like any other edit. If one is refused, the
    /// ones already made are undone and the session is as it was.
    ///
    /// # Errors
    /// The first refusal.
    pub fn delete_tree(&mut self, block: u32) -> Result<usize, EditError> {
        self.require_volume()?;
        let order = self.deletion_order(block)?;
        let (undo_depth, redo, dirty, baseline) = (
            self.undo.len(),
            self.redo.clone(),
            self.dirty,
            self.baseline.clone(),
        );
        let result = self.grouped(|s| {
            for &b in &order {
                s.delete(b)?;
            }
            Ok(order.len())
        });
        if result.is_err() {
            // All or nothing: a half-deleted folder is not what was asked for.
            // The removals that were kept are one grouped step; taking it
            // back puts every block they changed back as it was.
            while self.undo.len() > undo_depth {
                if let Some(mut step) = self.undo.pop() {
                    step.apply(&mut self.store);
                }
            }
            self.redo = redo;
            self.dirty = dirty;
            self.baseline = baseline;
        }
        result
    }

    /// The entries under `block`, children before their directory, and
    /// `block` last. Hard links to directories are not followed: they are
    /// entries to delete, not trees to descend (AV-001).
    fn deletion_order(&self, block: u32) -> Result<Vec<u32>, EditError> {
        let view = self.view();
        let volume = Volume::mount(&view).map_err(EditError::Lookup)?;
        let mut order = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut stack: Vec<(u32, bool)> = vec![(block, false)];
        while let Some((b, expanded)) = stack.pop() {
            if expanded {
                order.push(b);
                continue;
            }
            if !seen.insert(b) {
                continue;
            }
            stack.push((b, true));
            let entry = volume.entry_at(b).map_err(EditError::Lookup)?;
            if entry.kind == ade_filesystem::entry::EntryKind::Directory {
                for child in volume.list(b).map_err(EditError::Lookup)?.entries {
                    stack.push((child.block, false));
                }
            }
        }
        Ok(order)
    }

    /// Rename the entry at `block`, keeping it in the same directory.
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn rename(&mut self, block: u32, name: &[u8]) -> Result<(), EditError> {
        self.require_volume()?;
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::rename_in(bytes, geometry, block, name, when).map(|()| block))
            .map(|_| ())
    }

    /// Repair what can be put back from the volume's own structures, as one
    /// step for undo: the bitmap, made to mark every block the tree uses and
    /// flagged valid; and entries filed under the wrong hash slot, moved to
    /// the one their name hashes to.
    ///
    /// Blocks the map marks used that nothing reaches stay used unless
    /// `free_orphans` is set: a trackloaded game keeps its data outside any
    /// file, and those bits are what stop AmigaDOS writing over it. The
    /// bitmap is left alone when the tree cannot be read in full, as
    /// AmigaDOS's own validator leaves it, since a block the walk missed
    /// would be marked free.
    ///
    /// Anything that needed repair and was not repaired is listed in the
    /// result with the reason, rather than failing the rest.
    ///
    /// # Errors
    /// [`EditError::WouldDamage`] if the repaired disk is less healthy than
    /// it was, which is a bug in ADE; [`EditError::NotEditable`] or
    /// [`EditError::Lookup`] if the volume cannot be read. A refused repair
    /// leaves the session as it was.
    pub fn repair(&mut self, free_orphans: bool) -> Result<Repaired, EditError> {
        self.require_volume()?;
        let (report, in_use) = self.examine_in_use();
        let view = self.view();
        let volume = Volume::mount(&view).map_err(EditError::Lookup)?;
        let walk = volume.walk(volume.root()).map_err(EditError::Lookup)?;
        let directories: Vec<(String, u32)> = std::iter::once((String::new(), volume.root()))
            .chain(
                walk.entries
                    .iter()
                    .filter(|(_, e)| e.kind == EntryKind::Directory)
                    .map(|(path, e)| (path.clone(), e.block)),
            )
            .collect();
        let mut done = Repaired::default();
        let mut draft = self.draft();

        if let Some(bitmap) = &report.bitmap {
            let wrong = bitmap.referenced_but_free > 0
                || !bitmap.flagged_valid
                || report
                    .findings
                    .iter()
                    .any(|f| f.code == "bitmap-checksum" || f.code == "bitmap-pointer-invalid")
                || (free_orphans && bitmap.orphaned > 0);
            if wrong {
                let outcome = match unwalked(&report, &walk) {
                    Some(why) => Err(why),
                    None => {
                        repair::rebuild_bitmap_in(&mut draft, self.geometry, &in_use, free_orphans)
                            .map_err(|e| e.to_string())
                    }
                };
                match outcome {
                    Ok(r) if !r.is_empty() => done.bitmap = Some(r),
                    Ok(_) => {}
                    Err(why) => done.declined.push(format!("the bitmap: {why}")),
                }
            }
            if !free_orphans {
                done.orphans_kept = bitmap.orphaned;
            }
        }

        for (dir_path, dir) in &directories {
            let Ok(found) = volume.misplaced(*dir) else {
                continue;
            };
            for m in found {
                let name: String = m.name.iter().map(|&b| char::from(b)).collect();
                let path = if dir_path.is_empty() {
                    name
                } else {
                    format!("{dir_path}/{name}")
                };
                match fs_edit::refile_in(&mut draft, self.geometry, m.block) {
                    Ok(()) => done.refiled.push(path),
                    Err(e) => done
                        .declined
                        .push(format!("{path}, in the wrong hash slot: {e}")),
                }
            }
        }

        let writes = draft.into_writes();
        drop(volume);
        drop(view);
        if !done.is_empty() {
            // Orphaned blocks are allowed to appear: a bitmap block that
            // failed its checksum hid what it marked, and the repaired one
            // shows it. Everything else is held to the edit's standard.
            self.commit(&writes, &["orphaned-blocks"])?;
        }
        Ok(done)
    }

    /// Move the entry at `block` into the directory at `to`, keeping its
    /// name.
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn move_entry(&mut self, block: u32, to: u32) -> Result<(), EditError> {
        self.require_volume()?;
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::move_entry_in(bytes, geometry, block, to, when).map(|()| block))
            .map(|_| ())
    }

    /// Format the disk in place, as AmigaDOS's quick format does: a new
    /// bootblock, rootblock and bitmap, of the same size and filesystem,
    /// named `name` or, given none, what it was called. Every other block is
    /// left as it was — marked free, and findable by `carve` until something
    /// is written over it. The boot code goes, as it does under AmigaDOS
    /// without `Install` (AV-002).
    ///
    /// Allowed on a disk too damaged for any other edit: a format is the
    /// answer to that. One step for undo.
    ///
    /// # Errors
    /// [`EditError::NotEditable`] for a volume with no dostype, a long-name
    /// volume, one too large for ADE's bitmap, or a name AmigaDOS would not
    /// accept — the existing name included, when it is damaged.
    pub fn format(&mut self, name: Option<&[u8]>) -> Result<(), EditError> {
        self.format_as(name, None)
    }

    /// As [`Self::format`], with a different filesystem when `filesystem` is
    /// given: its dostype goes into the new bootblock and, on a partitioned
    /// disk, into the partition's table entry too, so the two agree (ADF FAQ
    /// §6.3) — a change of filesystem on a hard disk is always a reformat.
    ///
    /// # Errors
    /// As [`Self::format`]; on a partitioned disk, as a table edit
    /// ([`Self::add_partition`]) when the table entry cannot take the
    /// dostype.
    pub fn format_as(
        &mut self,
        name: Option<&[u8]>,
        filesystem: Option<ade_filesystem::dostype::Dostype>,
    ) -> Result<(), EditError> {
        if self.is_partitioned() && !self.has_volume() && self.partition().is_some() {
            return self.format_unreadable(name, filesystem);
        }
        self.require_volume()?;
        let (dostype, name) = {
            let view = self.view();
            let volume = Volume::mount(&view).map_err(EditError::Lookup)?;
            let Some(dostype) = filesystem.or_else(|| volume.dostype()) else {
                return Err(EditError::NotEditable(
                    "the bootblock carries no dostype, so there is no filesystem to format with"
                        .to_owned(),
                ));
            };
            let name = name.map_or_else(|| volume.rootblock().name.clone(), <[u8]>::to_vec);
            (dostype, name)
        };
        let writes = quick_format_writes(self.geometry, dostype, &name, self.now())?;
        if filesystem.is_some() && self.is_partitioned() {
            return self.reformat_partition(&writes, dostype);
        }
        self.commit(&writes, &[])
    }

    /// Format the selected partition when it holds no volume ADE can mount
    /// — never formatted, or another filesystem's (IMP-032). Nothing is read
    /// from it: the filesystem is `filesystem`, or the one its table entry
    /// names when ADE writes that one; the volume is named `name`, or after
    /// the drive. The table entry is given the dostype, so it and the
    /// bootblock agree, and the edit is kept only if the table passes its
    /// checks and the new volume examines clean — there is no volume before
    /// it to compare with.
    fn format_unreadable(
        &mut self,
        name: Option<&[u8]>,
        filesystem: Option<ade_filesystem::dostype::Dostype>,
    ) -> Result<(), EditError> {
        let drive = self.partition().unwrap_or_default().to_owned();
        let dostype = match filesystem {
            Some(d) => d,
            None => self
                .table_dostype()
                .filter(|d| d.mode() != ade_filesystem::dostype::Mode::LongNames)
                .ok_or_else(|| {
                    EditError::NotEditable(format!(
                        "partition {drive} holds no volume ADE can read and its table names no \
                         filesystem ADE writes; say which to format it with"
                    ))
                })?,
        };
        let name = name.map_or_else(|| drive.clone().into_bytes(), <[u8]>::to_vec);
        let writes = quick_format_writes(self.geometry, dostype, &name, self.now())?;
        self.reformat_partition(&writes, dostype)
    }

    /// Zero every file's slack — the bytes after its last one, in its last
    /// block — and, with `free`, every block the bitmap marks free that
    /// nothing uses, which destroys anything `carve` could have recovered
    /// from them. Both or neither, as one step for undo. Files ADE cannot
    /// account for are left, and listed.
    ///
    /// # Errors
    /// [`EditError::Unsound`] when the bitmap marks live blocks free, or —
    /// for free blocks — the tree cannot be read in full: either way a block
    /// in use could be zeroed. [`EditError::Refused`] when the bitmap is not
    /// trusted to say which blocks are free. A refusal leaves the session as
    /// it was.
    pub fn wipe(&mut self, slack: bool, free: bool) -> Result<Wipe, EditError> {
        self.require_volume()?;
        if let Some(why) = &self.unsound {
            return Err(EditError::Unsound(format!("{why}; repair the disk first")));
        }
        if free {
            self.free_data_allowed()?;
        }
        let mut done = Wipe::default();
        let mut in_use_for_free = None;
        if free {
            let (report, in_use) = self.examine_in_use();
            let view = self.view();
            let volume = Volume::mount(&view).map_err(EditError::Lookup)?;
            let walk = volume.walk(volume.root()).map_err(EditError::Lookup)?;
            if let Some(why) = unwalked(&report, &walk) {
                return Err(EditError::Unsound(why.replace(
                    "a block in use could be marked free",
                    "a block in use could be wiped",
                )));
            }
            in_use_for_free = Some(in_use);
        }
        let writes = {
            let mut draft = self.draft();
            if let Some(in_use) = &in_use_for_free {
                done.free = Some(ade_filesystem::wipe::free_space_in(
                    &mut draft,
                    self.geometry,
                    in_use,
                )?);
            }
            if slack {
                done.slack = Some(ade_filesystem::wipe::slack_in(&mut draft, self.geometry)?);
            }
            draft.into_writes()
        };
        if done.blocks() > 0 {
            self.commit(&writes, &[])?;
        }
        Ok(done)
    }

    /// Make an empty directory in the directory at `parent`.
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn make_dir(&mut self, parent: u32, name: &[u8]) -> Result<u32, EditError> {
        self.require_volume()?;
        self.free_data_allowed()?;
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::make_dir_in(bytes, geometry, parent, name, when))
    }

    /// Make a hard link called `name` in the directory at `parent`, to the
    /// file or directory at `object`, as AmigaDOS's `MakeLink … HARD` does.
    /// Returns the link's block. See [`ade_filesystem::edit::make_link`].
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn make_link(&mut self, object: u32, parent: u32, name: &[u8]) -> Result<u32, EditError> {
        self.require_volume()?;
        self.free_data_allowed()?;
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::make_link_in(bytes, geometry, object, parent, name, when))
    }

    /// Add a file holding `data` to the directory at `parent`.
    ///
    /// # Errors
    /// See [`EditError`]. A refused edit leaves the session as it was.
    pub fn add_file(&mut self, parent: u32, name: &[u8], data: &[u8]) -> Result<u32, EditError> {
        self.require_volume()?;
        self.free_data_allowed()?;
        let geometry = self.geometry;
        let when = self.now();
        self.edit(|bytes| fs_edit::add_file_in(bytes, geometry, parent, name, data, when))
    }

    /// On a volume with no entries, how many blocks the bitmap marks free
    /// hold data (IMP-019) — zero on any other, and on a disk that was not
    /// like this when it was opened, since an edit cannot put a loader's data
    /// there. While it is not zero, adding a file or a directory and wiping
    /// free blocks are refused with [`EditError::FreeBlocksHoldData`] until
    /// [`Self::allow_overwriting_free_data`] is called.
    #[must_use]
    pub fn free_blocks_holding_data(&self) -> usize {
        if self.free_data == FreeData::Unprotected {
            0
        } else {
            self.free_holding_data
        }
    }

    /// Say that writing over free blocks that hold data is meant, for the
    /// rest of this session: the disk is being reused, and whatever a loader
    /// read from those blocks is to be given up.
    pub fn allow_overwriting_free_data(&mut self) {
        if self.free_data == FreeData::Protected {
            self.free_data = FreeData::Allowed;
        }
    }

    /// As [`Self::free_blocks_holding_data`], for partition `index` of a
    /// partitioned disk, whichever is selected — so a front end can ask about
    /// the partition an edit is about to go to before making it (IMP-024).
    ///
    /// # Errors
    /// As [`Self::select_partition_at`], whose refusals it shares; nothing is
    /// selected.
    pub fn free_blocks_holding_data_in(&mut self, index: usize) -> Result<usize, EditError> {
        if !self.is_partitioned() {
            return Err(EditError::NotEditable(
                "this image has no partitions".to_owned(),
            ));
        }
        if index == self.current {
            return Ok(self.free_blocks_holding_data());
        }
        let state = self.state_of(index)?;
        Ok(if state.free_data == FreeData::Unprotected {
            0
        } else {
            state.free_holding_data
        })
    }

    /// As [`Self::allow_overwriting_free_data`], for partition `index` of a
    /// partitioned disk, whichever is selected. Allowing it for one partition
    /// does not allow it for another.
    ///
    /// # Errors
    /// As [`Self::free_blocks_holding_data_in`].
    pub fn allow_overwriting_free_data_in(&mut self, index: usize) -> Result<(), EditError> {
        if !self.is_partitioned() {
            return Err(EditError::NotEditable(
                "this image has no partitions".to_owned(),
            ));
        }
        if index == self.current {
            self.allow_overwriting_free_data();
            return Ok(());
        }
        let mut state = self.state_of(index)?;
        if state.free_data == FreeData::Protected {
            state.free_data = FreeData::Allowed;
        }
        if let Some(area) = self.areas.get_mut(index) {
            area.saved = Some(state);
        }
        Ok(())
    }

    fn free_data_allowed(&self) -> Result<(), EditError> {
        match self.free_blocks_holding_data() {
            0 => Ok(()),
            _ if self.free_data == FreeData::Allowed => Ok(()),
            n => Err(EditError::FreeBlocksHoldData(n)),
        }
    }

    /// Stamp every later edit with `when` instead of the clock, so a test's
    /// result is the same bytes on every run. `None` restores the clock.
    pub fn set_clock(&mut self, when: Option<Stamp>) {
        self.clock = when;
    }

    fn now(&self) -> Stamp {
        self.clock.unwrap_or_else(crate::create::now)
    }

    /// Plan one edit on a draft, and keep it only if the result is no less
    /// healthy.
    fn edit(
        &mut self,
        change: impl FnOnce(&mut Draft<'_>) -> Result<u32, FsEditError>,
    ) -> Result<u32, EditError> {
        if let Some(why) = &self.unsound {
            return Err(EditError::Unsound(format!("{why}; repair the disk first")));
        }
        let (block, writes) = {
            let mut draft = self.draft();
            let block = change(&mut draft)?;
            (block, draft.into_writes())
        };
        self.commit(&writes, &[])?;
        Ok(block)
    }

    /// Make `writes` in the image, in place, keeping the blocks they replace;
    /// examine the result; and keep it only if it finds no warning or error
    /// the image did not already have — other than the codes in `allowed` —
    /// or else put those blocks back. The kept blocks are the edit's step of
    /// history. No copy of the image is made (IMP-023): the health check
    /// borrows it, and nothing else reads it between the write and the
    /// verdict.
    fn commit(&mut self, writes: &Writes, allowed: &[&str]) -> Result<(), EditError> {
        self.require_volume()?;
        let block_size = self.geometry.block_size() as usize;
        let at = (self.offset, self.current);
        let mut step = Step::make(&mut self.store, writes, block_size, at);
        let report = self.examine(self.current);
        match self.judge(&report, allowed) {
            Ok(after) => {
                self.record(step, &report, after);
                Ok(())
            }
            Err(refused) => {
                step.apply(&mut self.store);
                Err(refused)
            }
        }
    }

    /// The problems `report` finds, by code, if it finds none the image did
    /// not already have — other than the codes in `allowed`.
    fn judge(
        &self,
        report: &health::Health,
        allowed: &[&str],
    ) -> Result<HashMap<&'static str, usize>, EditError> {
        // A session only opens a disk with a volume it can mount, so a result
        // without one is a volume the edit destroyed. The health report says
        // so as `no-volume`, information rather than a warning — a quarter of
        // real disks have no AmigaDOS volume — so the count below would not
        // see it (BUG-029).
        if report.examined.is_none() {
            let why = report
                .findings
                .iter()
                .find(|f| f.code == "no-volume")
                .map_or_else(String::new, |f| format!(": {}", f.message));
            return Err(EditError::WouldDamage(vec![format!(
                "the edit leaves no volume ADE can mount{why}"
            )]));
        }
        let after = problems(report);
        let mut new: Vec<String> = report
            .findings
            .iter()
            .filter(|f| f.severity >= Severity::Warning)
            .filter(|f| !allowed.contains(&f.code))
            // What is on the disk, not damage an edit did: deleting the last
            // file, or a format, empties a volume over blocks still holding
            // what was in them.
            .filter(|f| f.code != "free-blocks-hold-data")
            .filter(|f| {
                after.get(f.code).copied().unwrap_or(0)
                    > self.baseline.get(f.code).copied().unwrap_or(0)
            })
            .map(|f| format!("{}: {}", f.code, f.message))
            .collect();
        new.dedup();
        if !new.is_empty() {
            return Err(EditError::WouldDamage(new));
        }
        Ok(after)
    }

    /// Keep an edit that passed: its step goes on the history, and the
    /// baseline and the rest follow `report`.
    fn record(&mut self, step: Step, report: &health::Health, after: HashMap<&'static str, usize>) {
        // Inside a group every edit joins one step, so the whole group comes
        // off with one Undo; a block the group already changed keeps the
        // version from before the group.
        match self.undo.last_mut() {
            Some(open) if self.group_depth > 0 && self.group_snapshot => open.absorb(step),
            _ => {
                self.push_undo(step);
                self.group_snapshot = self.group_depth > 0;
            }
        }
        self.redo.clear();
        self.baseline = after;
        self.unsound = unsound(report);
        self.free_holding_data = free_holding_data(report);
        self.dirty = true;
    }

    fn push_undo(&mut self, step: Step) {
        self.undo.push(step);
        let mut held: usize = self.undo.iter().map(Step::size).sum();
        while held > UNDO_BUDGET && self.undo.len() > 1 {
            let dropped = self.undo.remove(0);
            held = held.saturating_sub(dropped.size());
        }
    }

    /// Start a group: every edit until the matching [`Self::end_group`] is
    /// one step for undo and redo (IMP-014).
    ///
    /// For an operation a person sees as one thing — dropping twenty files is
    /// one action, not twenty — so one Undo takes it back. Groups nest; only
    /// the outermost counts. A group in which no edit succeeded leaves nothing
    /// to undo.
    pub fn begin_group(&mut self) {
        if self.group_depth == 0 {
            self.group_snapshot = false;
        }
        self.group_depth = self.group_depth.saturating_add(1);
    }

    /// Close the group [`Self::begin_group`] opened. Closing one that is not
    /// open does nothing.
    pub fn end_group(&mut self) {
        self.group_depth = self.group_depth.saturating_sub(1);
        if self.group_depth == 0 {
            self.group_snapshot = false;
        }
    }

    /// Run `body` as one group, closing it however `body` returns.
    pub fn grouped<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        self.begin_group();
        let out = body(self);
        self.end_group();
        out
    }

    /// Moving through history closes any open group: undo means "before what
    /// I did", and a group left open would fold the next edit into the step
    /// just undone.
    fn close_groups(&mut self) {
        self.group_depth = 0;
        self.group_snapshot = false;
    }

    /// Whether there is an edit to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// How many bytes Undo and Redo hold: the blocks edits changed, never
    /// the image (D-024 part 7).
    #[must_use]
    pub fn history_bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(Step::size).sum()
    }

    /// Whether there is an undone edit to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the last edit. Returns whether there was one.
    pub fn undo(&mut self) -> bool {
        self.close_groups();
        let Some(mut step) = self.undo.pop() else {
            return false;
        };
        step.apply(&mut self.store);
        let (touched, table) = (step.areas.clone(), step.table);
        self.redo.push(step);
        self.after_history(&touched, table);
        true
    }

    /// Redo the last undone edit. Returns whether there was one.
    pub fn redo(&mut self) -> bool {
        self.close_groups();
        let Some(mut step) = self.redo.pop() else {
            return false;
        };
        step.apply(&mut self.store);
        let (touched, table) = (step.areas.clone(), step.table);
        self.push_undo(step);
        self.after_history(&touched, table);
        true
    }

    /// After a step of history moved: a table step changes what the
    /// partitions are, so they are read again; any other is examined where
    /// it wrote.
    fn after_history(&mut self, touched: &std::collections::BTreeSet<usize>, table: bool) {
        if table {
            let prefer = self.partition().map(str::to_owned);
            self.rebuild_areas(prefer.as_deref());
            self.dirty = true;
        } else {
            self.settle(touched);
        }
    }

    /// After moving through history: the baseline follows the bytes, and the
    /// disk counts as changed — a save may already hold a different state.
    ///
    /// Each area the step touched is examined again; one not selected keeps
    /// what it found for when it is.
    fn settle(&mut self, touched: &std::collections::BTreeSet<usize>) {
        for &index in touched {
            let report = self.examine(index);
            if index == self.current {
                let state = AreaState::of(&report, Some(self.free_data));
                self.load(&state);
            } else if let Some(area) = self.areas.get_mut(index) {
                let consent = area.saved.as_ref().map(|s| s.free_data);
                area.saved = Some(AreaState::of(&report, consent));
            }
        }
        self.dirty = true;
    }

    /// Save to a new file, which later [`Self::save`] calls reuse.
    ///
    /// # Errors
    /// [`EditError::WouldOverwriteOriginal`] for the file the image came
    /// from, [`EditError::Exists`] for any other file this session did not
    /// make, or [`EditError::Io`].
    pub fn save_as(&mut self, path: &Path) -> Result<(), EditError> {
        if self.origin.as_deref().is_some_and(|o| same_file(o, path)) {
            return Err(EditError::WouldOverwriteOriginal);
        }
        let ours = self
            .destination
            .as_deref()
            .is_some_and(|d| same_file(d, path));
        if path.exists() && !ours {
            return Err(EditError::Exists);
        }
        // Read in place, the image is its file under the edits, and a change
        // to the file since it was read would be saved mixed with them. The
        // file is checksummed as it is written out, in the same pass, and
        // the save abandoned if it is not what was read.
        let expected = self
            .store
            .in_place()
            .then_some(self.origin_digest)
            .flatten();
        let changed = std::cell::Cell::new(false);
        let saved = write_atomically(path, &|out| {
            let digests = self.store.write_digested(out)?;
            if expected.is_some_and(|d| d != digests.under) {
                changed.set(true);
                return Err(std::io::Error::other("the image's file changed"));
            }
            Ok(())
        });
        if changed.get() {
            return Err(EditError::ChangedOnDisk);
        }
        saved.map_err(EditError::Io)?;
        self.destination = Some(path.to_path_buf());
        self.dirty = false;
        Ok(())
    }

    /// Save over the file this session was opened from (D-020).
    ///
    /// Only ever called after the person has confirmed it — that is the front
    /// end's job, and the reason this is a separate call rather than what
    /// [`Self::save`] does. With `keep_backup`, the first save over the
    /// original in this session first copies the file as it is on disk to
    /// `<file>.orig` beside it (or `.orig-2`, `-3` … — an existing backup is
    /// never overwritten), so a wrong edit is still recoverable. The backup is
    /// written and flushed in full before the original is touched, and the
    /// original is then replaced atomically, as every save is.
    ///
    /// Returns the backup's path when this call made one.
    ///
    /// # Errors
    /// [`EditError::NoOriginal`] for a session not opened from a file,
    /// [`EditError::ChangedOnDisk`] if the file is no longer what this
    /// session last read or wrote, or [`EditError::Io`].
    pub fn save_over_original(&mut self, keep_backup: bool) -> Result<Option<PathBuf>, EditError> {
        let origin = self.origin.clone().ok_or(EditError::NoOriginal)?;
        let mut made = None;
        if keep_backup && self.backup.is_none() {
            let path = backup_name(&origin).ok_or_else(|| {
                EditError::Io(std::io::Error::other(
                    "no free name for a backup beside the file",
                ))
            })?;
            // The backup is the file as it is on disk, checksummed as it is
            // copied: one read of a hardfile, not two.
            let found = std::cell::Cell::new(None);
            write_new(&path, &|out| {
                found.set(Some(copy_digesting(&origin, out)?));
                Ok(())
            })
            .map_err(EditError::Io)?;
            if found.get() != self.origin_digest {
                let _ = fs::remove_file(&path);
                return Err(EditError::ChangedOnDisk);
            }
            self.backup = Some(path.clone());
            made = Some(path);
        } else {
            self.check_origin()?;
        }
        let written = std::cell::Cell::new(None);
        write_atomically(&origin, &|out| {
            written.set(Some(self.store.write_digested(out)?.written));
            Ok(())
        })
        .map_err(EditError::Io)?;
        if self.store.in_place() {
            // The file read from is the one just replaced: what is left
            // open is the old one, gone from its folder. Read the new one,
            // which holds every edit, with nothing laid over it.
            let file = fs::File::open(&origin)
                .and_then(FileBytes::new)
                .map_err(EditError::Io)?;
            self.store.reread(file);
        }
        self.origin_digest = written.get();
        self.dirty = false;
        Ok(made)
    }

    /// Where this session kept the original, once it has saved over it.
    #[must_use]
    pub fn backup(&self) -> Option<&Path> {
        self.backup.as_deref()
    }

    /// The file this session was opened from, if any.
    #[must_use]
    pub fn origin(&self) -> Option<&Path> {
        self.origin.as_deref()
    }

    /// Save over the file the last [`Self::save_as`] made.
    ///
    /// # Errors
    /// [`EditError::NoDestination`] before any Save As, or as
    /// [`Self::save_as`].
    pub fn save(&mut self) -> Result<(), EditError> {
        let path = self.destination.clone().ok_or(EditError::NoDestination)?;
        self.save_as(&path)
    }

    /// Refuse to save over the file the session was opened from while it is
    /// not as the session last knew it (D-020).
    fn check_origin(&self) -> Result<(), EditError> {
        let Some(origin) = self.origin.as_deref() else {
            return Ok(());
        };
        if Some(file_digest(origin).map_err(EditError::Io)?) != self.origin_digest {
            return Err(EditError::ChangedOnDisk);
        }
        Ok(())
    }
}

/// An Amiga name for a host name: Latin-1 bytes, which is what AmigaDOS
/// stores.
///
/// Every character up to U+00FF has a Latin-1 byte; anything past that has
/// none, and is refused with the character rather than replaced, because a
/// file renamed silently on the way in is one nobody can find again. The
/// AmigaDOS rules — length, `:` and `/` — are the filesystem layer's, and are
/// checked when the name is used.
///
/// # Errors
/// The first character with no Latin-1 byte.
pub fn amiga_name(host: &str) -> Result<Vec<u8>, char> {
    host.chars()
        .map(|c| u8::try_from(u32::from(c)).map_err(|_| c))
        .collect()
}

/// Warnings and errors in a report, counted by code.
///
/// Counted rather than listed because a code is what stays the same across
/// an edit — the message names blocks, and blocks move.
impl AreaState {
    /// Nothing known: a partition with no volume to examine.
    fn empty() -> Self {
        Self {
            baseline: HashMap::new(),
            unsound: None,
            free_holding_data: 0,
            free_data: FreeData::Unprotected,
        }
    }

    /// What `report` says, keeping a consent to overwrite free data given
    /// earlier while there is still free data to overwrite.
    fn of(report: &health::Health, earlier: Option<FreeData>) -> Self {
        let holding = free_holding_data(report);
        let free_data = match earlier {
            _ if holding == 0 => FreeData::Unprotected,
            Some(FreeData::Allowed) => FreeData::Allowed,
            _ => FreeData::Protected,
        };
        Self {
            baseline: problems(report),
            unsound: unsound(report),
            free_holding_data: holding,
            free_data,
        }
    }
}

fn target_name(areas: &[Area], index: usize) -> String {
    areas
        .get(index)
        .and_then(|a| a.name.clone())
        .unwrap_or_default()
}

/// The blocks a quick format writes on a volume of `geometry`, and what it
/// writes there: the reserved blocks, the rootblock, the bitmap and its
/// `bm_ext` chain, and on a dircache volume the root's empty cache (BUG-025).
/// The formatter names them itself (`format::blank_blocks`), so they cannot
/// disagree with what a whole format lays out — and no volume-sized blank is
/// built to read them off (IMP-027). Every other block is left as it is.
fn quick_format_writes(
    geometry: Geometry,
    dostype: ade_filesystem::dostype::Dostype,
    name: &[u8],
    when: Stamp,
) -> Result<Writes, EditError> {
    let blocks = ade_filesystem::format::blank_blocks(geometry, dostype, name, when)
        .map_err(|e| EditError::NotEditable(e.to_string()))?;
    blocks
        .into_iter()
        .map(|(b, raw)| {
            u32::try_from(b).map(|b| (b, raw)).map_err(|_| {
                EditError::NotEditable(format!("block {b} is past what a volume addresses"))
            })
        })
        .collect()
}

/// The places on a partitioned disk an edit can go: one per partition, in
/// table order, each marked whether its volume mounts.
fn device_areas(inspection: &crate::inspect::Inspection) -> Vec<Area> {
    inspection
        .partitions
        .iter()
        .map(|p| {
            // Numbered in its own blocks, which may be larger than the
            // device's (C-005).
            let geometry = p
                .blocks
                .saturating_mul(512)
                .checked_div(u64::from(p.block_size))
                .and_then(|blocks| u32::try_from(blocks).ok())
                .and_then(|blocks| Geometry::new(blocks, 1, 1, p.block_size, p.reserved).ok());
            Area {
                name: Some(p.name.clone()),
                offset: usize::try_from(p.first_block.saturating_mul(512)).unwrap_or(usize::MAX),
                mounts: p.volume_name.is_some() && geometry.is_some(),
                geometry: geometry.unwrap_or(Geometry::DD_FLOPPY),
                saved: None,
            }
        })
        .collect()
}

/// What is wrong with a device's partition table, by D-024 part 3: an edit
/// is only trusted on a disk whose table says unambiguously where each
/// partition is. Empty when it does.
fn table_faults(inspection: &crate::inspect::Inspection, image_bytes: u64) -> Vec<String> {
    let mut faults: Vec<String> = inspection.partition_faults.clone();
    let blocks = image_bytes / 512;
    // Where the RDB says partitions may lie, in blocks: from its first
    // partition cylinder to the end of its last (IMP-026).
    let mut allowed: Option<(u64, u64)> = None;
    let reserved_end = if let Some(rdb) = &inspection.rdb {
        let per = u64::from(rdb.cylinder_blocks);
        if per == 0 || rdb.hi_cylinder < rdb.lo_cylinder {
            faults.push(format!(
                "the RDSK block's partition cylinders ({} to {}, {per} blocks each) are no range",
                rdb.lo_cylinder, rdb.hi_cylinder
            ));
        } else {
            allowed = Some((
                u64::from(rdb.lo_cylinder).saturating_mul(per),
                u64::from(rdb.hi_cylinder)
                    .saturating_add(1)
                    .saturating_mul(per),
            ));
        }
        if !rdb.checksum_valid {
            faults.push("the RDSK block's checksum does not verify".to_owned());
        }
        if rdb.block_size != 512 {
            faults.push(format!(
                "the device's blocks are {} bytes; ADE writes 512-byte blocks",
                rdb.block_size
            ));
        }
        u64::from(rdb.high_rdsk_block)
    } else {
        faults.push("there is no RDSK block".to_owned());
        0
    };
    let parts = &inspection.partitions;
    for (i, p) in parts.iter().enumerate() {
        if !p.checksum_valid {
            faults.push(format!("{}'s PART block checksum does not verify", p.name));
        }
        if p.blocks == 0 {
            faults.push(format!("{} has no blocks", p.name));
        }
        let end = p.first_block.saturating_add(p.blocks);
        if end > blocks {
            faults.push(format!(
                "{} ends at block {end}, past the disk's {blocks}",
                p.name
            ));
        }
        if let Some((low, high)) = allowed {
            if p.first_block < low || end > high {
                faults.push(format!(
                    "{} lies at blocks {} to {}, outside the cylinders the RDSK block \
                     reserves for partitions (blocks {low} to {})",
                    p.name,
                    p.first_block,
                    end.saturating_sub(1),
                    high.saturating_sub(1)
                ));
            }
        }
        if p.first_block <= reserved_end {
            faults.push(format!(
                "{} starts at block {}, inside the partition table's blocks (to {reserved_end})",
                p.name, p.first_block
            ));
        }
        for q in parts.iter().skip(i.saturating_add(1)) {
            let q_end = q.first_block.saturating_add(q.blocks);
            if p.first_block < q_end && q.first_block < end {
                faults.push(format!("{} and {} overlap", p.name, q.name));
            }
            if p.name.eq_ignore_ascii_case(&q.name) {
                faults.push(format!("two partitions are named {}", p.name));
            }
        }
    }
    faults
}

fn problems(report: &health::Health) -> HashMap<&'static str, usize> {
    let mut out: HashMap<&'static str, usize> = HashMap::new();
    for f in report
        .findings
        .iter()
        .filter(|f| f.severity >= Severity::Warning)
    {
        let n = out.entry(f.code).or_insert(0);
        *n = n.saturating_add(1);
    }
    out
}

/// What [`Session::wipe`] did: each part asked for.
#[derive(Debug, Clone, Default)]
pub struct Wipe {
    /// File slack, when asked for.
    pub slack: Option<Wiped>,
    /// Free blocks, when asked for.
    pub free: Option<Wiped>,
}

impl Wipe {
    /// Blocks written, both parts together.
    #[must_use]
    pub fn blocks(&self) -> usize {
        self.slack.iter().chain(&self.free).map(|w| w.blocks).sum()
    }

    /// What was done, one line per part and one per file left, for a person.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (what, w) in [("file slack", &self.slack), ("free blocks", &self.free)] {
            let Some(w) = w else { continue };
            out.push(format!(
                "{what}: {} {} zeroed, {} bytes that held something",
                w.blocks,
                if w.blocks == 1 { "block" } else { "blocks" },
                w.bytes
            ));
            out.extend(w.skipped.iter().map(|why| format!("  left — {why}")));
        }
        out
    }
}

/// What [`Session::repair`] did, and what it left.
#[derive(Debug, Clone, Default)]
pub struct Repaired {
    /// What changed in the bitmap, if it was repaired.
    pub bitmap: Option<repair::BitmapRepair>,
    /// Entries moved to the hash slot their name hashes to, by path.
    pub refiled: Vec<String>,
    /// What needed repair and was left as it was, each with the reason.
    pub declined: Vec<String>,
    /// Blocks marked used that nothing reaches, left marked used.
    pub orphans_kept: usize,
}

impl Repaired {
    /// Whether nothing was changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bitmap.is_none() && self.refiled.is_empty()
    }

    /// What was done and what was not, one line each, for a person.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(b) = &self.bitmap {
            if !b.now_used.is_empty() {
                out.push(format!(
                    "marked {} in use that the bitmap had free: {}",
                    blocks(b.now_used.len()),
                    list(&b.now_used)
                ));
            }
            if !b.now_free.is_empty() {
                out.push(format!(
                    "freed {} nothing reaches: {}",
                    blocks(b.now_free.len()),
                    list(&b.now_free)
                ));
            }
            if !b.rewritten.is_empty() {
                out.push(format!("rewrote bitmap {}", list_named(&b.rewritten)));
            }
            if b.flag_set {
                out.push("set the rootblock's bitmap-valid flag".to_owned());
            }
        }
        for path in &self.refiled {
            out.push(format!(
                "refiled {path} under the hash slot its name hashes to"
            ));
        }
        if self.is_empty() {
            out.push(if self.declined.is_empty() {
                "nothing to repair".to_owned()
            } else {
                "nothing repaired".to_owned()
            });
        }
        for why in &self.declined {
            out.push(format!("not repaired — {why}"));
        }
        out
    }
}

fn blocks(n: usize) -> String {
    if n == 1 {
        "1 block".to_owned()
    } else {
        format!("{n} blocks")
    }
}

/// Up to six block numbers, and how many more.
fn list(blocks: &[u32]) -> String {
    let shown: Vec<String> = blocks.iter().take(6).map(u32::to_string).collect();
    match blocks.len().saturating_sub(6) {
        0 => shown.join(", "),
        more => format!("{}, and {more} more", shown.join(", ")),
    }
}

fn list_named(blocks: &[u32]) -> String {
    if blocks.len() == 1 {
        format!("block {}", list(blocks))
    } else {
        format!("blocks {}", list(blocks))
    }
}

/// Why the walk cannot be trusted to have found every block in use, if it
/// cannot.
fn unwalked(report: &health::Health, walk: &ade_filesystem::volume::Walk) -> Option<String> {
    const LOST: [&str; 5] = [
        "tree-unreadable",
        "walk-capped",
        "file-unreadable",
        "file-exceeds-volume",
        "dircache-chain-broken",
    ];
    if let Some(f) = report.findings.iter().find(|f| LOST.contains(&f.code)) {
        return Some(format!(
            "the tree cannot be read in full ({}), so a block in use could be marked free",
            f.message
        ));
    }
    // A merge of two chains loses nothing, so it does not stop a repair; a
    // fault or a loop may hide entries (BUG-016).
    walk.damaged.iter().find(|d| d.loses_entries()).map(|d| {
        let what = if d.path.is_empty() {
            "the root directory"
        } else {
            d.path.as_str()
        };
        format!("{what} cannot be listed in full, so a block in use could be marked free")
    })
}

/// Whether a session guards free blocks that hold data (IMP-019).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FreeData {
    /// The disk had none when it was opened. An edit cannot put a loader's
    /// data on a disk: deleting the last file leaves its blocks free and the
    /// volume empty, and they are the person's own.
    Unprotected,
    /// It had some, and edits that would write over them are refused.
    Protected,
    /// It had some, and the caller has said writing over them is meant.
    Allowed,
}

fn free_holding_data(report: &health::Health) -> usize {
    report.bitmap.as_ref().map_or(0, |b| b.free_holding_data)
}

/// Why a disk in this condition may not be edited, if it may not.
fn unsound(report: &health::Health) -> Option<String> {
    let bitmap = report.bitmap.as_ref()?;
    (bitmap.referenced_but_free > 0).then(|| {
        format!(
            "the bitmap marks {} blocks free that files are using, so a new block could land \
             on live data",
            bitmap.referenced_but_free
        )
    })
}

/// Whether two paths name the same file, including through a link.
fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) else {
        return false;
    };
    if ca == cb {
        return true;
    }
    // Two names for one file: a hard link canonicalises to itself.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) {
            return ma.dev() == mb.dev() && ma.ino() == mb.ino();
        }
    }
    false
}

/// A file's length and CRC32: enough to notice that it changed.
/// Copy the file at `path` to `out`, returning its length and CRC32.
fn copy_digesting(path: &Path, out: &mut dyn Write) -> std::io::Result<(u64, u32)> {
    let mut file = fs::File::open(path)?;
    let mut piece = vec![0u8; 1 << 20];
    let (mut len, mut crc) = (0u64, 0u32);
    loop {
        let n = std::io::Read::read(&mut file, &mut piece)?;
        let Some(got) = piece.get(..n).filter(|g| !g.is_empty()) else {
            return Ok((len, crc));
        };
        crc = ade_block::checksum::crc32_continue(crc, got);
        len = len.saturating_add(n as u64);
        out.write_all(got)?;
    }
}

/// The length and CRC32 of the file at `path`, read a piece at a time.
fn file_digest(path: &Path) -> std::io::Result<(u64, u32)> {
    let file = FileBytes::new(fs::File::open(path)?)?;
    Ok(crate::store::digest_of(&file))
}

/// The first of `<file>.orig`, `<file>.orig-2` … that does not exist.
fn backup_name(origin: &Path) -> Option<PathBuf> {
    let name = origin.file_name()?.to_string_lossy().into_owned();
    (1..1000u32)
        .map(|n| {
            let suffix = if n == 1 {
                ".orig".to_owned()
            } else {
                format!(".orig-{n}")
            };
            origin.with_file_name(format!("{name}{suffix}"))
        })
        .find(|p| !p.exists())
}

/// Write a file that must not already exist, flushed before returning. A
/// partial one is removed: a half-written backup is worse than none, because
/// it would be trusted.
fn write_new(path: &Path, contents: Fill<'_>) -> std::io::Result<()> {
    let result = (|| {
        let mut file = fs::File::create_new(path)?;
        contents(&mut file)?;
        file.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

/// Write `bytes` to `path` so that `path` holds either its old contents or
/// all of the new ones, whatever happens part way (D-018 part 3).
/// What writes a file's contents to it.
type Fill<'a> = &'a dyn Fn(&mut dyn Write) -> std::io::Result<()>;

fn write_atomically(path: &Path, contents: Fill<'_>) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = path
        .file_name()
        .map_or_else(|| "image".into(), |n| n.to_string_lossy().into_owned());
    // In the destination's own directory, so the rename never crosses a
    // filesystem — a cross-device rename is a copy, and a copy is not atomic.
    let temp = dir.join(format!(".{name}.ade-{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create_new(&temp)?;
        {
            // Buffered: an image read from its file arrives a piece at a
            // time, and a held one in one write either way.
            let mut out = std::io::BufWriter::with_capacity(1 << 20, &mut file);
            contents(&mut out)?;
            out.flush()?;
        }
        file.sync_all()?;
        fs::rename(&temp, path)?;
        // Make the rename itself durable. Best effort: not every platform can
        // open a directory to sync it, and the data is already safe.
        if let Ok(d) = fs::File::open(&dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "tests build their own buffers"
)]
mod tests {
    use super::{CHUNK, Session, Step, Store, Writes};
    use ade_block::Geometry;
    use ade_filesystem::dostype::Dostype;
    use ade_filesystem::format::{self, Stamp};

    #[test]
    fn a_refused_write_is_put_back_exactly_with_no_copy_kept() {
        // IMP-023: an edit is made in place and its replaced blocks kept; a
        // write the health check objects to must come out again, leaving the
        // image as it was and nothing on the history.
        let when = Stamp {
            days: 17_000,
            mins: 1,
            ticks: 0,
        };
        let dostype = Dostype::from_raw(0x444F_5301).unwrap();
        let blank = format::blank(Geometry::DD_FLOPPY, dostype, "Refuse", when).unwrap();
        let mut s = Session::from_bytes(blank.clone()).unwrap();
        // Noise over the rootblock: the volume no longer mounts as it did.
        let mut writes = Writes::new();
        writes.insert(880, vec![0xA5; 512]);
        writes.insert(1000, vec![0x5A; 512]);
        assert!(s.commit(&writes, &[]).is_err());
        assert!(
            s.bytes() == blank.as_slice(),
            "every written block put back"
        );
        assert!(!s.can_undo() && s.history_bytes() == 0);
        assert!(!s.is_dirty());
    }

    #[test]
    fn a_step_holds_only_what_changed_and_is_its_own_inverse() {
        let before = vec![1u8; CHUNK * 8];
        let mut after = before.clone();
        after[CHUNK * 3 + 7] = 9;
        after[CHUNK * 6] = 9;
        let mut step = Step::between(before.clone(), &after);
        assert_eq!(step.size(), CHUNK * 2, "two blocks changed, two held");

        let mut image = Store::held(after.clone());
        step.apply(&mut image);
        assert_eq!(image.to_vec(), before, "applied once: undone");
        step.apply(&mut image);
        assert_eq!(image.to_vec(), after, "applied again: redone");
    }

    #[test]
    fn a_group_keeps_each_blocks_earliest_version() {
        // Three states of one image; a group spanning both edits must take
        // it back to the first, even where the second edit changed a block
        // the first had already changed.
        let first = vec![0u8; CHUNK * 4];
        let mut second = first.clone();
        second[0] = 1;
        let mut third = second.clone();
        third[0] = 2;
        third[CHUNK * 2] = 2;
        let mut group = Step::between(first.clone(), &second);
        group.absorb(Step::between(second, &third));
        let mut image = Store::held(third);
        group.apply(&mut image);
        assert_eq!(image.to_vec(), first);
    }

    #[test]
    fn an_image_that_changed_length_is_held_whole() {
        let before = vec![5u8; CHUNK * 2];
        let after = vec![5u8; CHUNK * 3];
        let mut step = Step::between(before.clone(), &after);
        let mut image = Store::held(after.clone());
        step.apply(&mut image);
        assert_eq!(image.to_vec(), before);
        step.apply(&mut image);
        assert_eq!(image.to_vec(), after);
    }
}
