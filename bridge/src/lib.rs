//! The C ABI over ADE's core, for the Qt6 GUI (D-001, F-002).
//!
//! D-001 chose a Rust core with a C-ABI bridge and a Qt6 front end over it,
//! partly so no engine logic could end up in UI code (F-002) and partly
//! because memory safety serves the untrusted-input mandate (D-006). This
//! crate is that bridge, and it is the **only** place in ADE that writes
//! `unsafe`.
//!
//! # Three rules this file exists to keep
//!
//! **No panic may cross the boundary.** Unwinding into C is undefined
//! behaviour, so every entry point is wrapped in [`std::panic::catch_unwind`]
//! and returns a null or an error code instead. The workspace already forbids
//! panicking constructs in library code; this is the belt to that's braces,
//! because "should not panic" and "cannot unwind into C" are different claims.
//!
//! **Names are bytes, not C strings.** Amiga filenames are Latin-1 and
//! routinely hold bytes above 0x7F — `äpfel` is in the corpus. Handing those
//! out as `char*` would either lie about the encoding or mangle the name, so
//! anything that came off a disk is returned as an explicit pointer-and-length
//! [`AdeBytes`] and the caller decides how to decode it. Only ADE's own
//! diagnostics, which are ASCII by construction, are C strings.
//!
//! **The caller owns nothing it did not ask for.** Every pointer handed out is
//! either borrowed from a live handle and valid until that handle is freed, or
//! owned and freed by a named function. Each one says which.
//!
//! # Safety
//!
//! Every `unsafe` block here is dereferencing a pointer the caller supplied.
//! The contract is stated per function; in all cases a null pointer is handled
//! rather than dereferenced, because a C caller that has just had an error will
//! pass one.

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use ade_core::layers::filesystem::entry::EntryKind;
use ade_core::layers::filesystem::volume::Volume;
use ade_core::{Image, Inspection};

/// How a call turned out.
///
/// Deliberately flat integers rather than a Rust error type: the GUI switches
/// on these, and they are part of the ABI once released.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeResult {
    /// The call succeeded.
    Ok = 0,
    /// A null pointer was passed where one was required.
    NullArgument = 1,
    /// The file could not be read.
    Io = 2,
    /// The container was recognised but holds no mountable volume.
    NoVolume = 3,
    /// A path or name was not valid UTF-8.
    BadEncoding = 4,
    /// The requested block or index does not exist.
    NotFound = 5,
    /// Something in the engine failed in a way the ABI has no code for.
    Internal = 6,
    /// A file is already there, and the call would not overwrite it.
    ///
    /// Its own code rather than an I/O error because a front end wants to say
    /// so: "already exists" is a thing the person can fix by choosing another
    /// name, and "could not write" is not.
    AlreadyExists = 7,
    /// ADE declined: an edit it will not make, or a save it will not do.
    ///
    /// The calls that can return it also hand back a message saying why,
    /// because the reasons are many — a full disk, a damaged directory, the
    /// original file as a destination — and each is something a person can
    /// act on only if told which.
    Refused = 8,
}

/// A borrowed run of bytes, with no encoding claimed.
///
/// Used for anything that came off a disk. `data` is valid for as long as the
/// handle it came from, and is never null when `len` is non-zero.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeBytes {
    /// Start of the run.
    pub data: *const u8,
    /// Length in bytes.
    pub len: usize,
}

impl AdeBytes {
    /// An empty run, which is what every failure returns.
    const fn empty() -> Self {
        Self {
            data: std::ptr::null(),
            len: 0,
        }
    }

    fn of(slice: &[u8]) -> Self {
        Self {
            data: slice.as_ptr(),
            len: slice.len(),
        }
    }
}

/// What kind of thing a directory entry is.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeEntryKind {
    /// A file.
    File = 0,
    /// A directory.
    Directory = 1,
    /// A hard link to a file.
    LinkFile = 2,
    /// A hard link to a directory.
    LinkDir = 3,
    /// A soft link.
    SoftLink = 4,
    /// Something else, reported rather than guessed at.
    Unknown = 5,
    /// The volume's own rootblock, met as an entry: a directory's hash table
    /// leads back to it (IMP-015). Not a folder to open — it is the disk.
    Volume = 6,
}

impl From<EntryKind> for AdeEntryKind {
    fn from(kind: EntryKind) -> Self {
        match kind {
            EntryKind::File => Self::File,
            EntryKind::Directory => Self::Directory,
            EntryKind::Root => Self::Volume,
            EntryKind::HardLinkFile => Self::LinkFile,
            EntryKind::HardLinkDir => Self::LinkDir,
            EntryKind::SoftLink => Self::SoftLink,
            EntryKind::Unknown(_) => Self::Unknown,
        }
    }
}

/// One directory entry, flattened for C.
///
/// `name` borrows from the [`AdeListing`] it came from.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeEntry {
    /// The name exactly as stored — Latin-1, not UTF-8.
    pub name: AdeBytes,
    /// The full path from the volume root, for entries from [`ade_walk_open`].
    ///
    /// Empty for entries from [`ade_dir_open`], which are already relative to
    /// the directory that was asked for.
    pub path: AdeBytes,
    /// The block the entry occupies, and the handle for descending into it.
    pub block: u32,
    /// File size in bytes; zero for a directory.
    pub size: u32,
    /// What this entry is.
    pub kind: AdeEntryKind,
    /// Protection flags, as stored.
    pub protection: u32,
    /// Days since 1978-01-01.
    pub days: u32,
    /// Minutes past midnight.
    pub mins: u32,
    /// Ticks past the minute, at 50 Hz.
    pub ticks: u32,
}

/// Passed as `partition` to mean "the image's own volume, not a partition".
///
/// A floppy has one volume and no partition table; a hard disk has a partition
/// table and no volume of its own. One selector covers both, which is why the
/// reading calls take it rather than coming in two families — a device is not
/// a special case of an image, it is what an image is when it has an RDB.
pub const ADE_WHOLE_IMAGE: u32 = u32::MAX;

/// Where a partition sits in its table, how the Amiga boots from it, and its
/// filesystem named: what a partition-table view shows beside an
/// [`AdePartition`], whose layout is fixed.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdePartitionPlace {
    /// Its first cylinder, inclusive, in its own cylinders.
    pub low_cylinder: u32,
    /// Its last cylinder, inclusive.
    pub high_cylinder: u32,
    /// Its own cylinder in the device's 512-byte blocks: heads times blocks
    /// per track, which is the disk's unless the partition has its own (F-038).
    pub cylinder_blocks: u32,
    /// Among bootable partitions, the highest is tried first.
    pub boot_priority: i32,
    /// The filesystem its table entry names — `DOS\3 (FFS, INTL)`, or the
    /// tag itself, `PFS\0`, for one that is not AmigaDOS's. UTF-8.
    pub filesystem: AdeBytes,
}

/// The shape of a partition table: where partitions may go.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct AdeTableShape {
    /// The disk's cylinder in its 512-byte blocks (`CylBlocks`).
    pub cylinder_blocks: u32,
    /// The first cylinder partitions may use; before it is the table's own.
    pub low_cylinder: u32,
    /// The last cylinder partitions may use.
    pub high_cylinder: u32,
    /// The disk's 512-byte blocks.
    pub blocks: u64,
}

/// One partition of a device.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdePartition {
    /// The drive name, `DH0`. Latin-1 bytes, like every other name.
    pub name: AdeBytes,
    /// The volume's own name, empty when the partition does not mount.
    pub volume_name: AdeBytes,
    /// The dostype longword, unmodified.
    pub dostype: u32,
    /// First block of the partition on the device.
    pub first_block: u32,
    /// Blocks the partition spans.
    pub blocks: u32,
    /// Bytes per block. Usually 512, and not always.
    pub block_size: u32,
    /// Blocks reserved at the front, which fixes where the rootblock sits.
    pub reserved: u32,
    /// The rootblock, relative to the partition. Zero when it does not mount.
    pub root_block: u32,
    /// Whether the partition is flagged bootable.
    pub bootable: bool,
    /// Whether an AmigaDOS volume actually mounts inside it.
    ///
    /// Separate from `bootable`, and the more useful of the two: a partition
    /// can be flagged bootable and hold nothing, or hold a perfectly good
    /// volume and not be bootable. It can also be a `PFS\0` or `SFS\0`
    /// partition, which is a real partition ADE cannot read.
    pub mounts: bool,
}

/// A loaded dataset, owned by the caller until freed.
///
/// Held rather than reloaded per image, because loading 88,921 entries takes
/// 140 ms and a front end opens many images in one session: paid once at
/// startup, spent on every disk after (F-013).
pub struct AdeCatalogue {
    inner: ade_core::layers::catalogue::Catalogue,
}

/// A device's partition table, owned by the caller until freed.
pub struct AdePartitions {
    /// Owns the name bytes the entries point into — same role as
    /// [`AdeListing::names`], and the same reason it must not be removed.
    #[allow(dead_code, reason = "keeps the name buffers alive for `entries`")]
    names: Vec<Vec<u8>>,
    entries: Vec<AdePartition>,
    places: Vec<AdePartitionPlace>,
    shape: AdeTableShape,
}

/// An open image. Opaque to C.
///
/// # Everything expensive is done once, at open
///
/// The mounted [`Image`] is held rather than the raw bytes, and the health
/// count is computed here rather than on demand. Both were per-call before
/// (IMP-006), and the cost was not the copy: `Image::from_bytes` reassembles
/// the container, so every directory expansion re-decoded 160 tracks of an SCP
/// or re-inflated an ADZ. Measured at ~131 ms per interaction with 30 MB
/// captures open, against ~16 ms on plain ADFs.
pub struct AdeImage {
    /// The mounted image. Volumes borrow from this, which is why it is stored
    /// rather than rebuilt: a `Volume` cannot outlive the `Image` it came
    /// from, and rebuilding per call was the way to sidestep that.
    ///
    /// `None` when the bytes match no usable geometry — a truncated file, or a
    /// container ADE does not read. **The handle still opens**, because the
    /// container and the reason are worth having and are the whole point of
    /// opening such a file: a quarter of real images hold no AmigaDOS volume,
    /// and a front end that could not open them would be refusing to describe
    /// exactly the disks a person is puzzled by.
    image: Option<Image>,
    inspection: Inspection,
    /// What a dataset called this image, when one was supplied at open.
    identified: Option<String>,
    /// Findings from a full health check, counted at open.
    ///
    /// `examine` walks the whole volume and cross-checks the bitmap, so
    /// running it per call — which is what a badge in a GUI asks for — cost
    /// more than everything else the window did.
    findings: usize,
    /// On a volume with no entries, free blocks holding data (IMP-019),
    /// counted with the findings at open. Once there is a session, it is
    /// the one that knows.
    free_holding_data: usize,
    /// What the disk is, counted with the findings; its words are kept
    /// beside it so a front end can borrow them.
    kind: ade_core::DiskKind,
    kind_summary: CString,
    kind_explanation: CString,
    container: CString,
    absent: Option<CString>,
    /// The file this was opened from: where an edit session reads its bytes,
    /// and the one place a save may never write (D-018).
    path: PathBuf,
    /// Edits made through this handle, once there are any (D-018).
    ///
    /// Started on the first edit rather than at open, so a front end holding
    /// four hundred images for browsing holds four hundred file handles and
    /// not four hundred copies of the disk.
    session: Option<ade_core::edit::Session>,
    /// Groups opened before the first edit created the session; handed to it
    /// when it is (IMP-014).
    group_depth: u32,
    /// The partitions — `ADE_WHOLE_IMAGE` for a disk that is its own volume
    /// — where writing over free blocks that hold data has been allowed,
    /// handed to the session each time an edit selects one (IMP-024).
    free_data_allowed: std::collections::HashSet<u32>,
    /// Findings by severity, by partition — `ADE_WHOLE_IMAGE` for a disk that
    /// is its own volume — each examined at most once until an edit changes
    /// the disk (F-039). A badge on every row asks; examining again each time
    /// doubled the cost of opening a large disk.
    severity: std::sync::Mutex<std::collections::HashMap<u32, Option<ade_core::SeverityCounts>>>,
}

/// A directory listing or a whole-volume walk, owned by the caller until freed.
pub struct AdeListing {
    /// The path bytes each entry's `path` points into, when this came from a
    /// walk. Same ownership role as `names`.
    #[allow(dead_code, reason = "keeps the path buffers alive for `entries`")]
    paths: Vec<Vec<u8>>,
    /// The name bytes each entry's [`AdeBytes`] points into.
    ///
    /// **Never read, and must not be removed.** It is the owner of the
    /// allocations that `entries[..].name` borrows: dropping it would leave
    /// every name in the listing dangling. `dead_code` is right that nothing
    /// reads it and wrong about what that means, which is exactly the kind of
    /// lint a C ABI attracts.
    #[allow(dead_code, reason = "keeps the name buffers alive for `entries`")]
    names: Vec<Vec<u8>>,
    entries: Vec<AdeEntry>,
    /// Each entry's comment, Latin-1, empty for none (F-039): beside the
    /// entries rather than in them, so `AdeEntry`'s layout is unchanged.
    comments: Vec<Vec<u8>>,
}

/// A file's contents, owned by the caller until freed.
pub struct AdeBuffer {
    bytes: Vec<u8>,
}

/// Everything the reading calls need to reach a volume.
///
/// The three functions that read — a directory, a walk, a file — each need an
/// `Image` that outlives the `Volume` borrowed from it, and each may be asked
/// for a partition instead of the image's own volume. Written once here so the
/// partition lookup cannot drift between them: a device whose third partition
/// listed differently from the one it extracted would be a bad way to find out
/// they were three copies of the same logic.
///
/// Returns null-equivalent (`None`) rather than an error, because every caller
/// of it returns a null pointer on failure and C has no other channel here.
fn with_volume<T>(
    image: &AdeImage,
    partition: u32,
    body: impl FnOnce(&Volume<'_>) -> Option<T>,
) -> Option<T> {
    let handle = image.image.as_ref()?;
    if partition == ADE_WHOLE_IMAGE {
        let volume = handle.volume().ok()?;
        return body(&volume);
    }
    let (partitions, _faults) = handle.partitions().ok()?;
    let chosen = partitions.get(partition as usize)?;
    // The window borrows the image and the volume borrows the window, so both
    // are bound here rather than chained: a temporary window would be dropped
    // while the volume still pointed into it.
    let window = handle.partition_window(chosen).ok()?;
    let volume = Volume::mount(&window).ok()?;
    body(&volume)
}

/// Run `body`, turning any panic into `fallback`.
///
/// Unwinding into C is undefined behaviour. Nothing here is expected to panic —
/// the workspace denies the constructs that would — but "expected not to" is
/// not the same as "cannot".
fn guard<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

/// ADE's version string, NUL-terminated ASCII and valid for the program's life.
#[unsafe(no_mangle)]
pub extern "C" fn ade_version() -> *const c_char {
    // A leaked allocation, once, so the pointer is valid forever and the caller
    // never has to free it.
    static VERSION: std::sync::OnceLock<CString> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| CString::new(ade_core::version()).unwrap_or_default())
        .as_ptr()
}

/// Open an image.
///
/// Returns null on failure and writes the reason to `out_err` when that is not
/// null. The handle must be released with [`ade_image_free`].
///
/// # Safety
/// `path` must be a valid NUL-terminated string, and `out_err` must be null or
/// point to a writable [`AdeResult`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_open(
    path: *const c_char,
    catalogue: *const AdeCatalogue,
    out_err: *mut AdeResult,
) -> *mut AdeImage {
    let set = |code: AdeResult| {
        if !out_err.is_null() {
            // SAFETY: checked non-null; the caller promises it is writable.
            unsafe { *out_err = code };
        }
    };
    if path.is_null() {
        set(AdeResult::NullArgument);
        return std::ptr::null_mut();
    }
    // SAFETY: checked non-null; the caller promises NUL termination.
    let raw = unsafe { CStr::from_ptr(path) };
    let Ok(text) = raw.to_str() else {
        set(AdeResult::BadEncoding);
        return std::ptr::null_mut();
    };
    let path = PathBuf::from(text);

    guard(std::ptr::null_mut(), || {
        // Held if it is small; a large one is left in its file and only the
        // parts looked at are read (IMP-029).
        let Ok(input) = ade_core::Input::open(&path) else {
            set(AdeResult::Io);
            return std::ptr::null_mut();
        };
        // Identification on open (F-013). Null is the ordinary case: most
        // callers have no dataset, and it costs them nothing.
        // SAFETY: the caller's contract; null is checked by `as_ref`.
        let identified = match unsafe { catalogue.as_ref() }.map(|c| input.names(&c.inner)) {
            Some(Err(_)) => {
                set(AdeResult::Io);
                return std::ptr::null_mut();
            }
            Some(Ok(names)) => names.into_iter().next(),
            None => None,
        };
        let inspection = input.inspect();
        let report = input.examine(None);
        let findings = report.findings.len();
        let report_counts = Some(ade_core::SeverityCounts::of(&report));
        let examined = report.examined.is_some();
        let free_holding_data = report.bitmap.as_ref().map_or(0, |b| b.free_holding_data);
        let kind = report.kind;
        // A container ADE cannot mount still gets a handle: the caller wants
        // the container and the reason. The reading calls simply find nothing.
        //
        // Opened **lazily** (IMP-005): a front end holds every image it opens,
        // and holding the bytes is the whole cost — 400 floppies is 400 MB.
        // Blocks come from the file instead, and a container whose blocks are
        // not its file falls back to reading whole on its own.
        drop(input);
        let handle = Image::open_lazy(&path).ok();
        // What the open's own check found, kept by severity for the tree's
        // badge; a partitioned disk's findings are every partition's,
        // examined with no partition named, it is its first partition that is
        // (BUG-037).
        let mut severity = std::collections::HashMap::new();
        if inspection.partitions.is_empty() {
            severity.insert(ADE_WHOLE_IMAGE, report_counts.filter(|_| examined));
        }
        let findings =
            whole_findings(handle.as_ref(), &inspection, &mut severity).unwrap_or(findings);
        let container = CString::new(inspection.detection.kind.to_string()).unwrap_or_default();
        let absent = inspection
            .volume_absent
            .as_ref()
            .and_then(|s| CString::new(s.as_str()).ok());
        set(AdeResult::Ok);
        Box::into_raw(Box::new(AdeImage {
            image: handle,
            identified,
            inspection,
            findings,
            free_holding_data,
            kind,
            kind_summary: CString::new(kind.summary()).unwrap_or_default(),
            kind_explanation: CString::new(kind.explanation()).unwrap_or_default(),
            container,
            absent,
            path,
            session: None,
            group_depth: 0,
            free_data_allowed: std::collections::HashSet::new(),
            severity: std::sync::Mutex::new(severity),
        }))
    })
}

/// Every partition's findings added together, on a partitioned disk; `None`
/// for anything else, whose own report already counts them.
fn whole_findings(
    handle: Option<&Image>,
    inspection: &Inspection,
    kept: &mut std::collections::HashMap<u32, Option<ade_core::SeverityCounts>>,
) -> Option<usize> {
    if inspection.partitions.is_empty() {
        return None;
    }
    let handle = handle?;
    let mut total = 0usize;
    for index in 0..inspection.partitions.len() {
        let Ok(i) = u32::try_from(index) else { break };
        let counts = ade_core::severity_counts(handle, Some(&index.to_string()));
        if let Some(c) = counts {
            total = total
                .saturating_add(c.errors)
                .saturating_add(c.warnings)
                .saturating_add(c.notes);
        }
        kept.insert(i, counts);
    }
    Some(total)
}

/// What a file tree shows as a bar on a disk or partition row: blocks its
/// bitmap covers and marks used (F-039).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct AdeUsage {
    /// Blocks the bitmap covers.
    pub blocks: u64,
    /// Of those, marked in use.
    pub used: u64,
    /// False where no volume mounts or its bitmap does not cover it.
    pub known: bool,
}

/// A volume's findings by severity, for a badge (F-039).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct AdeSeverityCounts {
    /// Findings that would lose or corrupt data.
    pub errors: u32,
    /// Findings that are odd, or signs of past trouble.
    pub warnings: u32,
    /// Findings that are no problem.
    pub notes: u32,
    /// False when nothing could be examined.
    pub known: bool,
}

/// A partition index as the engine names it, or `None` for the whole image.
fn wanted(partition: u32) -> Option<String> {
    (partition != ADE_WHOLE_IMAGE).then(|| partition.to_string())
}

/// How full partition `partition`'s volume is — or, with [`ADE_WHOLE_IMAGE`],
/// the image's own volume, or every partition's together — counted from its
/// bitmap without examining it (F-039).
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_volume_usage(image: *const AdeImage, partition: u32) -> AdeUsage {
    with_image(image, AdeUsage::default(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return AdeUsage::default();
        };
        ade_core::tree::volume_usage(handle, wanted(partition).as_deref()).map_or_else(
            AdeUsage::default,
            |u| AdeUsage {
                blocks: u.covered,
                used: u.used,
                known: true,
            },
        )
    })
}

/// Partition `partition`'s findings by severity — or, with
/// [`ADE_WHOLE_IMAGE`], the image's own volume's, or every partition's
/// together (F-039, BUG-037). Examines the volume, so it costs what a health
/// check costs.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_severity_counts(
    image: *const AdeImage,
    partition: u32,
) -> AdeSeverityCounts {
    with_image(image, AdeSeverityCounts::default(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return AdeSeverityCounts::default();
        };
        let to32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let Ok(mut kept) = image.severity.lock() else {
            return AdeSeverityCounts::default();
        };
        let mut one = |p: u32| -> Option<ade_core::SeverityCounts> {
            *kept
                .entry(p)
                .or_insert_with(|| ade_core::severity_counts(handle, wanted(p).as_deref()))
        };
        // The whole of a partitioned disk is its partitions together.
        let counts = if partition == ADE_WHOLE_IMAGE && !image.inspection.partitions.is_empty() {
            let mut sum: Option<ade_core::SeverityCounts> = None;
            for index in 0..image.inspection.partitions.len() {
                let Ok(i) = u32::try_from(index) else { break };
                if let Some(c) = one(i) {
                    let s = sum.get_or_insert_with(ade_core::SeverityCounts::default);
                    s.errors = s.errors.saturating_add(c.errors);
                    s.warnings = s.warnings.saturating_add(c.warnings);
                    s.notes = s.notes.saturating_add(c.notes);
                }
            }
            sum
        } else {
            one(partition)
        };
        counts.map_or_else(AdeSeverityCounts::default, |c| AdeSeverityCounts {
            errors: to32(c.errors),
            warnings: to32(c.warnings),
            notes: to32(c.notes),
            known: true,
        })
    })
}

/// What the link at `block` leads to, as UTF-8: a hard link's target as a
/// path from the volume's root, a soft link's path as stored. Null for
/// anything else. Free with [`ade_string_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_link_target(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut c_char {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return std::ptr::null_mut();
        };
        let Some(path) = ade_core::tree::link_target(handle, wanted(partition).as_deref(), block)
        else {
            return std::ptr::null_mut();
        };
        // Latin-1 to UTF-8: every byte is a character of the same number.
        let text: String = path.iter().map(|&b| char::from(b)).collect();
        CString::new(text).map_or(std::ptr::null_mut(), CString::into_raw)
    })
}

/// How many blocks the entry at `block` uses: a file its header, extension
/// and data blocks; anything else its header. 0 when it cannot be read.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_entry_blocks(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> u32 {
    with_image(image, 0, |image| {
        image
            .image
            .as_ref()
            .and_then(|h| ade_core::tree::entry_blocks(h, wanted(partition).as_deref(), block))
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    })
}

/// A Workbench icon's picture for a file tree (F-039): its normal image with
/// pen 0 transparent. Opaque to C.
pub struct AdeIconImage {
    picture: ade_core::decode::Picture,
}

/// The picture of the Workbench icon in the `.info` file at `block`, as
/// Workbench drew it — its normal image, pen 0 transparent — for a small
/// picture beside the file. Null when the file is not an icon with an image,
/// or cannot be read. Release with [`ade_icon_image_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_icon_image_open(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut AdeIconImage {
    with_image(image, std::ptr::null_mut(), |image| {
        let bytes = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            Some(volume.read_file(&entry).ok()?.into_bytes())
        });
        bytes
            .and_then(|b| ade_core::decode::icon_thumbnail(&b))
            .map_or(std::ptr::null_mut(), |picture| {
                Box::into_raw(Box::new(AdeIconImage { picture }))
            })
    })
}

/// The picture's `width * height` `0xAARRGGBB` pixels, borrowed until the
/// handle is freed; null, with both sizes 0, for a null handle.
///
/// # Safety
/// `icon` must be a live handle or null; `width` and `height` writable or
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_icon_image_pixels(
    icon: *const AdeIconImage,
    width: *mut u32,
    height: *mut u32,
) -> *const u32 {
    guard(std::ptr::null(), || {
        // SAFETY: the caller's contract; each is checked for null.
        let found = unsafe { icon.as_ref() };
        let (w, h, pixels) = found.map_or((0, 0, std::ptr::null()), |i| {
            (
                u32::try_from(i.picture.width).unwrap_or(0),
                u32::try_from(i.picture.height).unwrap_or(0),
                i.picture.argb.as_ptr(),
            )
        });
        if let Some(out) = unsafe { width.as_mut() } {
            *out = w;
        }
        if let Some(out) = unsafe { height.as_mut() } {
            *out = h;
        }
        pixels
    })
}

/// The shape of the picture's pixels as the Amiga showed them, width to
/// height — 1 × 2 for an icon on a high-resolution screen. Both 0 for a null
/// handle.
///
/// # Safety
/// `icon` must be a live handle or null; `width` and `height` writable or
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_icon_image_shape(
    icon: *const AdeIconImage,
    width: *mut u32,
    height: *mut u32,
) {
    guard((), || {
        // SAFETY: the caller's contract; each is checked for null.
        let (w, h) = unsafe { icon.as_ref() }.map_or((0, 0), |i| {
            (
                u32::from(i.picture.pixel_shape.0),
                u32::from(i.picture.pixel_shape.1),
            )
        });
        if let Some(out) = unsafe { width.as_mut() } {
            *out = w;
        }
        if let Some(out) = unsafe { height.as_mut() } {
            *out = h;
        }
    });
}

/// Release an icon picture.
///
/// # Safety
/// `icon` must have come from [`ade_icon_image_open`] and not been freed, or
/// be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_icon_image_free(icon: *mut AdeIconImage) {
    guard((), || {
        if !icon.is_null() {
            // SAFETY: the caller's contract: a pointer from `Box::into_raw`.
            drop(unsafe { Box::from_raw(icon) });
        }
    });
}

/// How many sounds a decoded file holds that can be played: one for an IFF
/// 8SVX sound, none for most files.
///
/// # Safety
/// `decoded` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_sound_count(decoded: *const AdeDecoded) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { decoded.as_ref() }.map_or(0, |d| d.sounds.len())
    })
}

/// Sound `index`'s signed 8-bit samples, borrowed until the handle is freed,
/// with their rate in samples a second and their count. Null, with both 0,
/// past the end.
///
/// # Safety
/// `decoded` must be a live handle or null; `rate` and `count` writable or
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_sound(
    decoded: *const AdeDecoded,
    index: usize,
    rate: *mut u32,
    count: *mut usize,
) -> *const i8 {
    guard(std::ptr::null(), || {
        // SAFETY: the caller's contract; each is checked for null.
        let sound = unsafe { decoded.as_ref() }.and_then(|d| d.sounds.get(index));
        let (r, n, p) = sound.map_or((0, 0, std::ptr::null()), |s| {
            (s.rate, s.samples.len(), s.samples.as_ptr())
        });
        if let Some(out) = unsafe { rate.as_mut() } {
            *out = r;
        }
        if let Some(out) = unsafe { count.as_mut() } {
            *out = n;
        }
        p
    })
}

/// Sound `index`'s name, UTF-8, borrowed; empty past the end.
///
/// # Safety
/// `decoded` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_sound_name(
    decoded: *const AdeDecoded,
    index: usize,
) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { decoded.as_ref() }
            .and_then(|d| d.sounds.get(index))
            .map_or_else(AdeBytes::empty, |s| AdeBytes::of(s.name.as_bytes()))
    })
}

/// A ProTracker module's bytes, borrowed, for [`ade_song_open`], and in
/// `seconds` (if not null) how long its song plays; empty, and -1, for any
/// other file.
///
/// # Safety
/// `decoded` must be a live handle or null; `seconds` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_song(
    decoded: *const AdeDecoded,
    seconds: *mut f64,
) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        let song = unsafe { decoded.as_ref() }.and_then(|d| d.song.as_ref());
        // SAFETY: the caller's contract; null is checked.
        if let Some(out) = unsafe { seconds.as_mut() } {
            *out = song.map_or(-1.0, |s| s.1);
        }
        song.map_or_else(AdeBytes::empty, |s| AdeBytes::of(&s.0))
    })
}

/// A module's song being played (F-033).
pub struct AdeSong {
    player: ade_core::layers::object::replay::Player,
}

/// Start playing the module in `bytes` at `rate` frames a second. Null if
/// it is not a module, its song has no positions, or `rate` is 0.
///
/// # Safety
/// `bytes` must point to `len` readable bytes, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_song_open(bytes: *const u8, len: usize, rate: u32) -> *mut AdeSong {
    guard(std::ptr::null_mut(), || {
        if bytes.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's contract: `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
        ade_core::decode::song(bytes, rate).map_or(std::ptr::null_mut(), |player| {
            Box::into_raw(Box::new(AdeSong { player }))
        })
    })
}

/// Render up to `frames` frames of 16-bit stereo, left then right, into
/// `out`; how many were rendered, fewer than asked only at the song's end.
///
/// # Safety
/// `song` must be a live handle or null; `out` must have room for
/// `2 * frames` values, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_song_render(
    song: *mut AdeSong,
    out: *mut i16,
    frames: usize,
) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        let Some(song) = (unsafe { song.as_mut() }) else {
            return 0;
        };
        if out.is_null() {
            return 0;
        }
        // SAFETY: the caller's contract: room for `2 * frames` values.
        let out = unsafe { std::slice::from_raw_parts_mut(out, frames.saturating_mul(2)) };
        song.player.render(out)
    })
}

/// Move on `frames` frames unheard, as if rendered, so a song can start
/// part-way; how many were passed, fewer only at the song's end.
///
/// # Safety
/// `song` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_song_skip(song: *mut AdeSong, frames: u64) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { song.as_mut() }.map_or(0, |s| s.player.skip(frames))
    })
}

/// Frames rendered so far.
///
/// # Safety
/// `song` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_song_frames_played(song: *const AdeSong) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { song.as_ref() }.map_or(0, |s| s.player.frames_played())
    })
}

/// Release a song.
///
/// # Safety
/// `song` must come from [`ade_song_open`] and not have been freed, or be
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_song_free(song: *mut AdeSong) {
    if song.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller's contract.
        drop(unsafe { Box::from_raw(song) });
    });
}

/// Release an image opened by [`ade_image_open`].
///
/// # Safety
/// `image` must be a pointer from [`ade_image_open`] that has not been freed.
/// Passing null is allowed and does nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_free(image: *mut AdeImage) {
    if image.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller promises it came from
        // `ade_image_open` and has not already been freed.
        drop(unsafe { Box::from_raw(image) });
    });
}

/// Borrow an image handle, or return `fallback` if it is null.
fn with_image<T>(image: *const AdeImage, fallback: T, body: impl FnOnce(&AdeImage) -> T) -> T {
    if image.is_null() {
        return fallback;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    let image = unsafe { &*image };
    guard(fallback, || body(image))
}

/// The container ADE identified, as NUL-terminated ASCII.
///
/// Borrowed from the handle; valid until it is freed.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_container(image: *const AdeImage) -> *const c_char {
    with_image(image, std::ptr::null(), |i| i.container.as_ptr())
}

/// Why no volume was found, as NUL-terminated ASCII, or null if one was.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_volume_absent(image: *const AdeImage) -> *const c_char {
    with_image(image, std::ptr::null(), |i| {
        i.absent.as_ref().map_or(std::ptr::null(), |s| s.as_ptr())
    })
}

/// What the disk is, as `AdeDiskKind`: above all, why a disk with nothing to
/// list has nothing — its own loader, another disk's, a game behind an empty
/// volume, raw tracks, or blank. `ADE_KIND_UNREADABLE` for null.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_kind(image: *const AdeImage) -> u32 {
    use ade_core::DiskKind;
    with_image(image, 8, |i| match i.kind {
        DiskKind::Files => 0,
        DiskKind::Device => 1,
        DiskKind::Blank => 2,
        DiskKind::Emptied => 3,
        DiskKind::GameBehindEmptyRoot => 4,
        DiskKind::OwnLoader => 5,
        DiskKind::DataDisk => 6,
        DiskKind::CustomTracks => 7,
        DiskKind::Unreadable => 8,
        DiskKind::Unformatted => 9,
    })
}

/// What the disk is in a few words, for a row or a status line: borrowed,
/// valid until the handle is freed or edited. Null for null.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_kind_summary(image: *const AdeImage) -> *const c_char {
    with_image(image, std::ptr::null(), |i| i.kind_summary.as_ptr())
}

/// What the disk is, explained in a sentence or three for a person looking
/// at a disk with nothing listed: borrowed, as [`ade_image_kind_summary`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_kind_explanation(image: *const AdeImage) -> *const c_char {
    with_image(image, std::ptr::null(), |i| i.kind_explanation.as_ptr())
}

/// The image's size in bytes.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_size(image: *const AdeImage) -> u64 {
    with_image(image, 0, |i| i.inspection.size)
}

/// Whether the image holds a mountable volume.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_has_volume(image: *const AdeImage) -> bool {
    with_image(image, false, |i| i.inspection.volume.is_some())
}

/// The volume label, exactly as stored — Latin-1, not UTF-8.
///
/// Borrowed from the handle. Empty when there is no volume.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_volume_name(image: *const AdeImage) -> AdeBytes {
    with_image(image, AdeBytes::empty(), |i| {
        i.inspection
            .volume
            .as_ref()
            .map_or(AdeBytes::empty(), |v| AdeBytes::of(&v.rootblock.name))
    })
}

/// The root directory's block number, for use with [`ade_dir_open`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_root_block(image: *const AdeImage) -> u32 {
    with_image(image, 0, |i| {
        i.inspection
            .volume
            .as_ref()
            .map_or(0, |v| u32::try_from(v.rootblock_at).unwrap_or(0))
    })
}

/// How many findings a health check reports.
///
/// A count rather than the findings themselves: the GUI's first use is a
/// badge, and the detail can follow when there is a panel to put it in.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_finding_count(image: *const AdeImage) -> usize {
    with_image(image, 0, |i| i.findings)
}

/// List a directory.
///
/// `block` is a root or directory block, from [`ade_image_root_block`], an
/// [`AdePartition`], or an [`AdeEntry`]. `partition` selects which volume the
/// block belongs to: an index from [`ade_partitions_open`], or
/// [`ADE_WHOLE_IMAGE`] for a floppy or hardfile that holds its own volume.
///
/// Returns null if there is no such volume or the block is not a directory.
/// Release with [`ade_listing_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_dir_open(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut AdeListing {
    with_image(image, std::ptr::null_mut(), |image| {
        let found = with_volume(image, partition, |volume| {
            let listing = volume.list(block).ok()?;

            // Names are copied out so they outlive the volume, which borrows
            // the image bytes and is dropped at the end of this call.
            let names: Vec<Vec<u8>> = listing.entries.iter().map(|e| e.name.clone()).collect();
            let comments: Vec<Vec<u8>> =
                listing.entries.iter().map(|e| e.comment.clone()).collect();
            let entries = listing
                .entries
                .iter()
                .zip(names.iter())
                .map(|(entry, name)| AdeEntry {
                    name: AdeBytes::of(name),
                    path: AdeBytes::empty(),
                    block: entry.block,
                    size: entry.byte_size,
                    kind: entry.kind.into(),
                    protection: entry.protection.0,
                    days: entry.altered.days,
                    mins: entry.altered.mins,
                    ticks: entry.altered.ticks,
                })
                .collect();
            Some(AdeListing {
                names,
                paths: Vec::new(),
                entries,
                comments,
            })
        });
        found.map_or(std::ptr::null_mut(), |listing| {
            Box::into_raw(Box::new(listing))
        })
    })
}

/// Every entry on the volume, flattened, with full paths.
///
/// This exists so a front end never has to write its own traversal. Walking an
/// Amiga volume safely is engine logic, not UI logic: a hard link to a
/// directory makes cycles reachable on an *uncorrupted* disk (AV-001), and the
/// engine's walk carries both a visited set and an explicit depth bound —
/// the latter because a cycle grows the path *strings* without bound even
/// while the entry count stays inside its cap (IMP-003). A recursive
/// `ade_dir_open` in C++ would have neither.
///
/// Release with [`ade_listing_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_walk_open(image: *const AdeImage, partition: u32) -> *mut AdeListing {
    with_image(image, std::ptr::null_mut(), |image| {
        let found = with_volume(image, partition, |volume| {
            let walk = volume.walk(volume.root()).ok()?;

            let names: Vec<Vec<u8>> = walk.entries.iter().map(|(_, e)| e.name.clone()).collect();
            let comments: Vec<Vec<u8>> = walk
                .entries
                .iter()
                .map(|(_, e)| e.comment.clone())
                .collect();
            let paths: Vec<Vec<u8>> = walk
                .entries
                .iter()
                .map(|(path, _)| path.as_bytes().to_vec())
                .collect();
            let entries = walk
                .entries
                .iter()
                .zip(names.iter())
                .zip(paths.iter())
                .map(|(((_, entry), name), path)| AdeEntry {
                    name: AdeBytes::of(name),
                    path: AdeBytes::of(path),
                    block: entry.block,
                    size: entry.byte_size,
                    kind: entry.kind.into(),
                    protection: entry.protection.0,
                    days: entry.altered.days,
                    mins: entry.altered.mins,
                    ticks: entry.altered.ticks,
                })
                .collect();
            Some(AdeListing {
                paths,
                names,
                entries,
                comments,
            })
        });
        found.map_or(std::ptr::null_mut(), |listing| {
            Box::into_raw(Box::new(listing))
        })
    })
}

/// Load every datfile in a directory.
///
/// Returns null when the directory holds none, or cannot be read. Release with
/// [`ade_catalogue_free`].
///
/// # Safety
/// `dir` must be a NUL-terminated path, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_catalogue_open(dir: *const c_char) -> *mut AdeCatalogue {
    guard(std::ptr::null_mut(), || {
        if dir.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: checked non-null; the caller promises NUL termination.
        let raw = unsafe { CStr::from_ptr(dir) };
        let Ok(text) = raw.to_str() else {
            return std::ptr::null_mut();
        };
        match ade_core::layers::catalogue::Catalogue::load_dir(&PathBuf::from(text)) {
            Ok(inner) => Box::into_raw(Box::new(AdeCatalogue { inner })),
            Err(_) => std::ptr::null_mut(),
        }
    })
}

/// Where a dataset lives when the front end was not told.
///
/// Checks `$ADE_DATFILES` then the conventional data directory, and returns
/// null when neither exists — which is the ordinary case and not an error.
/// The returned string is owned by the caller and must be freed with
/// [`ade_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn ade_datfiles_location() -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let Some(dir) = ade_core::datfiles_location(None) else {
            return std::ptr::null_mut();
        };
        CString::new(dir.display().to_string())
            .map_or(std::ptr::null_mut(), std::ffi::CString::into_raw)
    })
}

/// Release a string this library allocated.
///
/// # Safety
/// `text` must have come from a call documented as returning an owned string,
/// or be null. Freeing twice is undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_string_free(text: *mut c_char) {
    guard((), || {
        if !text.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { CString::from_raw(text) });
        }
    });
}

/// How many entries a dataset holds.
///
/// # Safety
/// `catalogue` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_catalogue_count(catalogue: *const AdeCatalogue) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { catalogue.as_ref() }.map_or(0, |c| c.inner.len())
    })
}

/// Release a dataset.
///
/// # Safety
/// `catalogue` must come from [`ade_catalogue_open`], or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_catalogue_free(catalogue: *mut AdeCatalogue) {
    guard((), || {
        if !catalogue.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { Box::from_raw(catalogue) });
        }
    });
}

/// What a dataset called this image, from [`ade_image_open`].
///
/// Empty when no catalogue was supplied at open, or when the dataset does not
/// hold this image. The bytes borrow from the handle.
///
/// # Why this is decided at open and not asked later
///
/// The handle holds a mounted image, not the file's bytes (IMP-006), so it
/// cannot hash itself after the fact. That suits F-013, which asks for
/// identification **on open** rather than on demand: the bytes are in hand
/// exactly once, and that is when the question gets answered.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_identified(image: *const AdeImage) -> AdeBytes {
    with_image(image, AdeBytes::empty(), |i| {
        i.identified
            .as_ref()
            .map_or(AdeBytes::empty(), |name| AdeBytes::of(name.as_bytes()))
    })
}

/// The device's partition table.
///
/// Returns null when the image has no Rigid Disk Block, which is most images —
/// a floppy has no partition table and that is not a fault. Release with
/// [`ade_partitions_free`].
///
/// # Why a partition is not just an offset
///
/// It would be tempting for a front end to take `first_block` and read from
/// there. It must not: a partition carries its own block size and its own
/// reserved-block count, and the rootblock is computed from both (C-007). A
/// partition with four reserved blocks instead of two puts its rootblock
/// somewhere a caller assuming the usual layout will not find it. `root_block`
/// here is the computed answer, and the reading calls take a partition index
/// so they can do the same computation rather than trusting an offset.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partitions_open(image: *const AdeImage) -> *mut AdePartitions {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return std::ptr::null_mut();
        };
        // A broken chain yields the partitions found before it rather than
        // nothing: half a partition table is still worth browsing.
        let Ok((partitions, _faults)) = handle.partitions() else {
            return std::ptr::null_mut();
        };
        if partitions.is_empty() {
            return std::ptr::null_mut();
        }

        let mut names: Vec<Vec<u8>> = Vec::with_capacity(partitions.len().saturating_mul(3));
        let mut entries = Vec::with_capacity(partitions.len());
        let mut places = Vec::with_capacity(partitions.len());
        for partition in &partitions {
            // Whether it mounts is worth more than whether it is flagged
            // bootable, and only mounting it answers that. A `PFS\0` partition
            // is a real partition ADE cannot read, and saying so beats an
            // empty listing.
            let mounted = handle.partition_window(partition).ok().and_then(|window| {
                Volume::mount(&window)
                    .ok()
                    .map(|v| (v.rootblock().name.clone(), v.root()))
            });

            names.push(partition.name.clone());
            let name_index = names.len().saturating_sub(1);
            names.push(mounted.as_ref().map(|(n, _)| n.clone()).unwrap_or_default());
            let volume_index = names.len().saturating_sub(1);

            entries.push(AdePartition {
                name: AdeBytes::of(names.get(name_index).map_or(&[][..], Vec::as_slice)),
                volume_name: AdeBytes::of(names.get(volume_index).map_or(&[][..], Vec::as_slice)),
                dostype: partition.dostype,
                first_block: u32::try_from(partition.first_block()).unwrap_or(0),
                blocks: u32::try_from(partition.block_count()).unwrap_or(0),
                block_size: partition.block_size,
                reserved: partition.reserved,
                root_block: mounted.as_ref().map_or(0, |(_, root)| *root),
                bootable: partition.bootable,
                mounts: mounted.is_some(),
            });
            names.push(filesystem_name(partition.dostype).into_bytes());
            let fs_index = names.len().saturating_sub(1);
            places.push(AdePartitionPlace {
                low_cylinder: partition.low_cylinder,
                high_cylinder: partition.high_cylinder,
                cylinder_blocks: partition
                    .surfaces
                    .saturating_mul(partition.blocks_per_track)
                    .saturating_mul(partition.unit.max(512) / 512),
                boot_priority: partition.boot_priority,
                filesystem: AdeBytes::of(names.get(fs_index).map_or(&[][..], Vec::as_slice)),
            });
        }
        let shape = match handle.rdb() {
            Ok(Some(rdb)) => AdeTableShape {
                cylinder_blocks: rdb.cylinder_blocks,
                low_cylinder: rdb.lo_cylinder,
                high_cylinder: rdb.hi_cylinder,
                blocks: handle.geometry().total_blocks(),
            },
            _ => AdeTableShape::default(),
        };
        Box::into_raw(Box::new(AdePartitions {
            names,
            entries,
            places,
            shape,
        }))
    })
}

/// A map of a whole image. Opaque to C.
pub struct AdeLayout {
    /// Owns the owner strings the spans point into — same role as
    /// [`AdeListing::names`], and the same reason it must not be removed.
    #[allow(dead_code, reason = "keeps the owner buffers alive for `spans`")]
    owners: Vec<Vec<u8>>,
    spans: Vec<AdeSpan>,
}

/// One run of blocks that are all the same thing. Mirrors `AdeSpan` in `ade.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdeSpan {
    /// First byte.
    pub offset: u64,
    /// How many bytes.
    pub length: u64,
    /// First block.
    pub block: u64,
    /// How many blocks.
    pub blocks: u64,
    /// What it is.
    pub region: u32,
    /// The owning path, Latin-1; empty when nothing owns it.
    pub owner: AdeBytes,
    /// The block of the owning directory entry, or 0 for none.
    pub owner_block: u32,
}

/// Map what occupies every block of an image (F-022): with
/// [`ADE_WHOLE_IMAGE`] the image — on a device, every partition at its place
/// in the device's blocks — and with a partition index that partition alone,
/// in its own blocks and numbering, as a floppy is mapped. Null for an index
/// that names no partition.
///
/// Release with [`ade_layout_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_layout_open(image: *const AdeImage, partition: u32) -> *mut AdeLayout {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return std::ptr::null_mut();
        };
        let map = if partition == ADE_WHOLE_IMAGE {
            ade_core::layout::Layout::of(handle)
        } else {
            match ade_core::layout::Layout::of_partition(handle, &partition.to_string()) {
                Ok(map) => map,
                Err(_) => return std::ptr::null_mut(),
            }
        };

        let mut owners: Vec<Vec<u8>> = Vec::with_capacity(map.spans.len());
        let mut spans = Vec::with_capacity(map.spans.len());
        for span in &map.spans {
            owners.push(span.owner.clone().unwrap_or_default().into_bytes());
            let at = owners.len().saturating_sub(1);
            spans.push(AdeSpan {
                offset: span.start,
                length: span.end.saturating_sub(span.start),
                block: span.block,
                blocks: span.blocks,
                region: span.region as u32,
                owner: AdeBytes::of(owners.get(at).map_or(&[][..], Vec::as_slice)),
                owner_block: span.owner_block.unwrap_or(0),
            });
        }
        Box::into_raw(Box::new(AdeLayout { owners, spans }))
    })
}

/// How many spans the map holds.
///
/// # Safety
/// `layout` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_layout_count(layout: *const AdeLayout) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { layout.as_ref() }.map_or(0, |l| l.spans.len())
    })
}

/// Copy span `index` into `*out`.
///
/// # Safety
/// `layout` must be a live handle or null, and `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_layout_span(
    layout: *const AdeLayout,
    index: usize,
    out: *mut AdeSpan,
) -> AdeResult {
    guard(AdeResult::Internal, || {
        // SAFETY: the caller's contract; both are checked.
        let (Some(layout), Some(out)) = (unsafe { layout.as_ref() }, unsafe { out.as_mut() })
        else {
            return AdeResult::NullArgument;
        };
        let Some(span) = layout.spans.get(index) else {
            return AdeResult::NotFound;
        };
        *out = *span;
        AdeResult::Ok
    })
}

/// Release a map.
///
/// # Safety
/// `layout` must have come from [`ade_layout_open`], or be null, and must not
/// be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_layout_free(layout: *mut AdeLayout) {
    guard((), || {
        if !layout.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { Box::from_raw(layout) });
        }
    });
}

/// What came off one track. Mirrors `AdeTrack` in `ade.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdeTrack {
    /// 0–159: cylinder times two, plus the head.
    pub track: u32,
    /// The cylinder.
    pub cylinder: u32,
    /// Which side.
    pub head: u32,
    /// Sectors actually recovered.
    pub sectors: u32,
    /// Sectors a whole track holds.
    pub expected: u32,
    /// Where they came from, as `AdeTrackSource`.
    pub source: u32,
}

/// Read what came off each track, for a surface view (F-029).
///
/// Zero for a container carrying no track-level information, which is most of
/// them and is not a failure. Fills up to `count` and returns how many there
/// are, so a caller can size a buffer with `out` null.
///
/// # Safety
/// `image` must be a live handle or null, and `out` must point at `count`
/// writable `AdeTrack`s or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_surface_read(
    image: *const AdeImage,
    out: *mut AdeTrack,
    count: usize,
) -> usize {
    with_image(image, 0, |image| {
        // Taken from the inspection rather than recomputed. What came off the
        // medium is recorded in the container's raw tracks and is gone once
        // they have been assembled into sectors — so it is kept from the
        // assembly that already happened at open, rather than reading the file
        // again to learn something already known.
        let Some(assembly) = image.inspection.assembly.as_ref() else {
            return 0;
        };

        if !out.is_null() {
            for (index, state) in assembly.tracks.iter().take(count).enumerate() {
                let entry = AdeTrack {
                    track: u32::try_from(state.index).unwrap_or(0),
                    cylinder: u32::try_from(state.cylinder()).unwrap_or(0),
                    head: u32::try_from(state.head()).unwrap_or(0),
                    sectors: u32::from(state.sectors),
                    expected: u32::from(state.expected),
                    source: match state.source {
                        ade_core::assemble::TrackSource::Sectors => 0,
                        ade_core::assemble::TrackSource::RawMfm => 1,
                        ade_core::assemble::TrackSource::Absent => 2,
                    },
                };
                // SAFETY: `index` is below `count`, and the caller promises
                // that many writable entries.
                unsafe { out.add(index).write(entry) };
            }
        }
        assembly.tracks.len()
    })
}

/// Files nothing points at any more (F-030). Opaque to C.
pub struct AdeCarve {
    /// What was found, in disk order.
    found: Vec<ade_core::carve::Carved>,
    /// The host filename for each, precomputed so the accessor can borrow it.
    names: Vec<Vec<u8>>,
}

/// Recover the files a disk no longer points at (F-030).
///
/// Never asks for a mounted volume: the disks worth carving are largely the
/// ones that do not mount.
///
/// Release with [`ade_carve_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_open(image: *const AdeImage) -> *mut AdeCarve {
    // SAFETY: the caller's contract, passed on.
    unsafe { ade_carve_open_partition(image, ADE_WHOLE_IMAGE) }
}

/// [`ade_carve_open`] for one partition alone, its blocks numbered from its
/// start — or, with [`ADE_WHOLE_IMAGE`], the image and every partition of
/// it. Null for an index that names no partition.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_open_partition(
    image: *const AdeImage,
    partition: u32,
) -> *mut AdeCarve {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return std::ptr::null_mut();
        };
        let found = if partition == ADE_WHOLE_IMAGE {
            ade_core::carve::carve(handle)
        } else {
            match ade_core::carve::carve_partition(handle, &partition.to_string()) {
                Ok(found) => found,
                Err(_) => return std::ptr::null_mut(),
            }
        };
        let names = found
            .iter()
            .map(|c| ade_core::carve::recovered_name(c).into_bytes())
            .collect();
        Box::into_raw(Box::new(AdeCarve { found, names }))
    })
}

/// How many orphaned headers were found.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_count(carve: *const AdeCarve) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }.map_or(0, |c| c.found.len())
    })
}

/// The Amiga name, borrowed until the handle is freed. Latin-1, not UTF-8.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_name(carve: *const AdeCarve, index: usize) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .map_or_else(AdeBytes::empty, |c| AdeBytes::of(c.name.as_bytes()))
    })
}

/// The partition it was found in (`DH0`), whose start its block numbers
/// count from — empty on a floppy or an unpartitioned hardfile. Borrowed
/// until the handle is freed.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_partition(carve: *const AdeCarve, index: usize) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .and_then(|c| c.partition.as_ref())
            .map_or_else(AdeBytes::empty, |p| AdeBytes::of(p.as_bytes()))
    })
}

/// The directory orphaned file `index`'s header names as its parent: where it
/// was, and where it would be put back. 0 past the end.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_parent(carve: *const AdeCarve, index: usize) -> u32 {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .map_or(0, |c| c.parent)
    })
}

/// The block the header sits at — the thing that makes each answer unique.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_block(carve: *const AdeCarve, index: usize) -> u32 {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .map_or(0, |c| c.block)
    })
}

/// The size the header claims, which a partial recovery does not reach.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_size(carve: *const AdeCarve, index: usize) -> u32 {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .map_or(0, |c| c.size)
    })
}

/// How many bytes are actually confirmed, which is what would be written.
///
/// Zero for a header-only carve. Shown beside [`ade_carve_size`] this is the
/// difference between a recovery and a claim.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_confirmed(carve: *const AdeCarve, index: usize) -> u32 {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .map_or(0, |c| {
                // Every confirmed block but the last is full; the last is short.
                // Cheaper than reassembling the file to measure it.
                u32::try_from(c.blocks.len().saturating_mul(488))
                    .unwrap_or(u32::MAX)
                    .min(c.size)
            })
    })
}

/// How far the disk supports this carve, as `AdeEvidence`.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_evidence(carve: *const AdeCarve, index: usize) -> u32 {
    guard(2, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .map_or(2, |c| match c.evidence {
                ade_core::carve::Evidence::SelfEvident => 0,
                ade_core::carve::Evidence::Partial { .. } => 1,
                ade_core::carve::Evidence::HeaderOnly => 2,
            })
    })
}

/// Whether this is a directory rather than a file.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_is_directory(carve: *const AdeCarve, index: usize) -> bool {
    guard(false, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.found.get(index))
            .is_some_and(|c| c.kind == ade_core::layers::filesystem::entry::EntryKind::Directory)
    })
}

/// The filename this would be written under, borrowed until the handle is
/// freed.
///
/// # Safety
/// `carve` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_filename(carve: *const AdeCarve, index: usize) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { carve.as_ref() }
            .and_then(|c| c.names.get(index))
            .map_or_else(AdeBytes::empty, |n| AdeBytes::of(n))
    })
}

/// Write one carved file into `dir`.
///
/// `AdeResult::NotFound` for a header-only carve, because there is nothing
/// confirmed to write and a file carrying the right name with unconfirmed
/// bytes is worse than no file. `AlreadyExists` rather than overwriting.
///
/// # Safety
/// `image` and `carve` must be live handles or null, and `dir` must be a
/// NUL-terminated path or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_write(
    image: *const AdeImage,
    carve: *const AdeCarve,
    index: usize,
    dir: *const c_char,
) -> AdeResult {
    with_image(image, AdeResult::NullArgument, |image| {
        if dir.is_null() {
            return AdeResult::NullArgument;
        }
        let Some(handle) = image.image.as_ref() else {
            return AdeResult::NoVolume;
        };
        // SAFETY: the caller's contract; null is checked by `as_ref`.
        let Some(found) = (unsafe { carve.as_ref() }) else {
            return AdeResult::NullArgument;
        };
        let (Some(entry), Some(name)) = (found.found.get(index), found.names.get(index)) else {
            return AdeResult::NotFound;
        };
        if !ade_core::carve::is_recoverable(entry) {
            return AdeResult::NotFound;
        }
        // SAFETY: checked non-null; the caller promises NUL termination.
        let Ok(text) = (unsafe { CStr::from_ptr(dir) }).to_str() else {
            return AdeResult::BadEncoding;
        };
        let Ok(name) = std::str::from_utf8(name) else {
            return AdeResult::BadEncoding;
        };
        let target = PathBuf::from(text).join(name);
        if target.exists() {
            return AdeResult::AlreadyExists;
        }
        if std::fs::create_dir_all(text).is_err() {
            return AdeResult::Io;
        }
        match std::fs::write(&target, ade_core::carve::contents(handle, entry)) {
            Ok(()) => AdeResult::Ok,
            Err(_) => AdeResult::Io,
        }
    })
}

/// Release a carve handle.
///
/// # Safety
/// `carve` must have come from [`ade_carve_open`], or be null, and must not be
/// used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_carve_free(carve: *mut AdeCarve) {
    guard((), || {
        if !carve.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { Box::from_raw(carve) });
        }
    });
}

/// What a disk says it needs. Opaque to C.
pub struct AdeSpecs {
    /// Owns the strings the accessors hand back.
    facts: Vec<(Vec<u8>, Vec<u8>)>,
}

/// Read what a disk will admit to (F-028).
///
/// Release with [`ade_specs_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_specs_open(image: *const AdeImage) -> *mut AdeSpecs {
    // SAFETY: the caller's contract, passed on.
    unsafe { ade_specs_open_partition(image, ADE_WHOLE_IMAGE) }
}

/// [`ade_specs_open`] for one partition of a hard disk: where it is and
/// whether it boots, and its own boot blocks, filesystem and libraries. With
/// [`ADE_WHOLE_IMAGE`], the image. Null for an index that names no
/// partition.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_specs_open_partition(
    image: *const AdeImage,
    partition: u32,
) -> *mut AdeSpecs {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return std::ptr::null_mut();
        };
        let specs = if partition == ADE_WHOLE_IMAGE {
            ade_core::specs::Specs::of_image(handle)
        } else {
            match ade_core::specs::Specs::of_partition(handle, &partition.to_string()) {
                Ok(specs) => specs,
                Err(_) => return std::ptr::null_mut(),
            }
        };
        Box::into_raw(Box::new(AdeSpecs {
            facts: specs
                .facts
                .into_iter()
                .map(|f| (f.what.into_bytes(), f.because.into_bytes()))
                .collect(),
        }))
    })
}

/// How many facts there are.
///
/// # Safety
/// `specs` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_specs_count(specs: *const AdeSpecs) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { specs.as_ref() }.map_or(0, |s| s.facts.len())
    })
}

/// The claim at `index`, borrowed until the specs are freed.
///
/// # Safety
/// `specs` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_specs_what(specs: *const AdeSpecs, index: usize) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { specs.as_ref() }
            .and_then(|s| s.facts.get(index))
            .map_or_else(AdeBytes::empty, |f| AdeBytes::of(&f.0))
    })
}

/// The evidence at `index`, borrowed until the specs are freed.
///
/// # Safety
/// `specs` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_specs_because(specs: *const AdeSpecs, index: usize) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { specs.as_ref() }
            .and_then(|s| s.facts.get(index))
            .map_or_else(AdeBytes::empty, |f| AdeBytes::of(&f.1))
    })
}

/// Release a specs handle.
///
/// # Safety
/// `specs` must have come from [`ade_specs_open`], or be null, and must not be
/// used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_specs_free(specs: *mut AdeSpecs) {
    guard((), || {
        if !specs.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { Box::from_raw(specs) });
        }
    });
}

/// How many things a disk image cannot say.
///
/// # Safety
/// None: takes nothing and returns a count.
#[unsafe(no_mangle)]
pub extern "C" fn ade_specs_unknowable_count() -> usize {
    ade_core::specs::UNKNOWABLE.len()
}

/// What cannot be known at `index`. Static; never freed.
///
/// # Safety
/// None: takes an integer and returns a pointer to static storage.
#[unsafe(no_mangle)]
pub extern "C" fn ade_specs_unknowable_what(index: usize) -> *const c_char {
    unknowable_string(index, |pair| pair.0)
}

/// Why it cannot be known at `index`. Static; never freed.
///
/// # Safety
/// None: takes an integer and returns a pointer to static storage.
#[unsafe(no_mangle)]
pub extern "C" fn ade_specs_unknowable_why(index: usize) -> *const c_char {
    unknowable_string(index, |pair| pair.1)
}

/// The blind-spot strings, NUL-terminated, built once.
static UNKNOWABLE_STRINGS: std::sync::OnceLock<Vec<(CString, CString)>> =
    std::sync::OnceLock::new();

/// One of the two strings, or empty past the end.
fn unknowable_string(
    index: usize,
    pick: fn(&(&'static str, &'static str)) -> &'static str,
) -> *const c_char {
    guard(c"".as_ptr(), || {
        let table = UNKNOWABLE_STRINGS.get_or_init(|| {
            ade_core::specs::UNKNOWABLE
                .iter()
                .map(|(what, why)| {
                    (
                        CString::new(*what).unwrap_or_default(),
                        CString::new(*why).unwrap_or_default(),
                    )
                })
                .collect()
        });
        let (Some(entry), Some(source)) =
            (table.get(index), ade_core::specs::UNKNOWABLE.get(index))
        else {
            return c"".as_ptr();
        };
        if pick(source) == source.0 {
            entry.0.as_ptr()
        } else {
            entry.1.as_ptr()
        }
    })
}

/// Whether the container was recognised at all.
///
/// False for a file that is no kind of disk image. Distinct from having no
/// volume: a DMS archive is recognised and unreadable, and worth opening to
/// say so; an executable is neither.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_recognised(image: *const AdeImage) -> bool {
    guard(false, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { image.as_ref() }.is_some_and(|handle| {
            !matches!(
                handle.inspection.detection.kind,
                ade_core::layers::container::Kind::Unknown
            )
        })
    })
}

/// How many filesystems ADE will write.
///
/// # Safety
/// None: takes nothing and returns a count.
#[unsafe(no_mangle)]
pub extern "C" fn ade_create_type_count() -> usize {
    ade_core::create::TYPES.len()
}

/// How many block sizes a partition can be made with (C-005).
///
/// # Safety
/// None: takes nothing and returns a count.
#[unsafe(no_mangle)]
pub extern "C" fn ade_create_block_size_count() -> usize {
    ade_core::create::BLOCK_SIZES.len()
}

/// Block size `index`, in bytes: 512 first. 0 past the last.
///
/// # Safety
/// None: takes an integer and returns one.
#[unsafe(no_mangle)]
pub extern "C" fn ade_create_block_size(index: usize) -> u32 {
    ade_core::create::BLOCK_SIZES
        .get(index)
        .copied()
        .unwrap_or(0)
}

/// The name `ade_create` takes for type `index`. Static; never freed.
///
/// # Safety
/// None: takes an integer and returns a pointer to static storage.
#[unsafe(no_mangle)]
pub extern "C" fn ade_create_type_name(index: usize) -> *const c_char {
    create_string(index, |t| t.name)
}

/// The label a person reads for type `index`. Static; never freed.
///
/// # Safety
/// None: takes an integer and returns a pointer to static storage.
#[unsafe(no_mangle)]
pub extern "C" fn ade_create_type_label(index: usize) -> *const c_char {
    create_string(index, |t| t.label)
}

/// The type strings, NUL-terminated, in `ade_core::create::TYPES` order.
///
/// Built once. The engine's strings are `&str` without a NUL, and converting
/// per call would allocate something C never frees — the same problem the
/// region names have, solved the same way, except that here there are two
/// strings per type and a table of literals would be four places to keep in
/// step instead of two. `the_create_type_strings_match_the_engines` pins them.
static CREATE_STRINGS: std::sync::OnceLock<Vec<(CString, CString)>> = std::sync::OnceLock::new();

/// One of the two strings for a type, or empty past the end.
fn create_string(
    index: usize,
    pick: fn(&ade_core::create::DiskType) -> &'static str,
) -> *const c_char {
    guard(c"".as_ptr(), || {
        let table = CREATE_STRINGS.get_or_init(|| {
            ade_core::create::TYPES
                .iter()
                .map(|t| {
                    (
                        CString::new(t.name).unwrap_or_default(),
                        CString::new(t.label).unwrap_or_default(),
                    )
                })
                .collect()
        });
        let Some(entry) = table.get(index) else {
            return c"".as_ptr();
        };
        let Some(source) = ade_core::create::TYPES.get(index) else {
            return c"".as_ptr();
        };
        if pick(source) == source.name {
            entry.0.as_ptr()
        } else {
            entry.1.as_ptr()
        }
    })
}

/// Make a blank disk at `path` (F-019, F-025).
///
/// Never overwrites: [`AdeResult::AlreadyExists`] if something is there.
///
/// # Safety
/// `path` must be a NUL-terminated path; `type_name` and `volume_name` may be
/// null for the defaults.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_create(
    path: *const c_char,
    type_name: *const c_char,
    volume_name: *const c_char,
    shape: u32,
    megabytes: u32,
) -> AdeResult {
    use ade_core::create::{self, CreateError, Shape};

    guard(AdeResult::Internal, || {
        if path.is_null() {
            return AdeResult::NullArgument;
        }
        // SAFETY: checked non-null; the caller promises NUL termination.
        let Ok(path) = (unsafe { CStr::from_ptr(path) }).to_str() else {
            return AdeResult::BadEncoding;
        };
        // SAFETY: the caller's contract; null means the default.
        let kind = match unsafe { type_name.as_ref() } {
            None => create::DEFAULT_TYPE,
            // SAFETY: non-null, so NUL-terminated by the caller's contract.
            Some(_) => match (unsafe { CStr::from_ptr(type_name) }).to_str() {
                Ok(s) => s,
                Err(_) => return AdeResult::BadEncoding,
            },
        };
        // SAFETY: the caller's contract; null means the default.
        let volume = match unsafe { volume_name.as_ref() } {
            None => ade_core::layers::filesystem::format::DEFAULT_NAME,
            // SAFETY: non-null, so NUL-terminated by the caller's contract.
            Some(_) => match (unsafe { CStr::from_ptr(volume_name) }).to_str() {
                Ok(s) => s,
                Err(_) => return AdeResult::BadEncoding,
            },
        };
        let shape = match shape {
            0 => Shape::Dd,
            1 => Shape::Hd,
            2 => Shape::Dd525,
            3 => Shape::Hard(megabytes),
            _ => return AdeResult::NotFound,
        };

        match create::blank(
            std::path::Path::new(path),
            kind,
            volume,
            shape,
            create::now(),
        ) {
            Ok(()) => AdeResult::Ok,
            Err(CreateError::Exists) => AdeResult::AlreadyExists,
            Err(CreateError::UnknownType(_) | CreateError::Shape(_)) => AdeResult::NotFound,
            Err(CreateError::Format(_)) => AdeResult::NoVolume,
            Err(CreateError::Io(_)) => AdeResult::Io,
        }
    })
}

/// One partition of a disk [`ade_create_partitioned`] makes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdePartitionSpec {
    /// Drive name, UTF-8: `DH0`.
    pub name: *const c_char,
    /// Its size in megabytes; 0 for the rest of the disk, last only.
    pub megabytes: u32,
    /// Its filesystem, one of `ade_create_type_name`'s; null for the disk's
    /// default.
    pub type_name: *const c_char,
    /// Its volume name, UTF-8; null for the drive name.
    pub volume_name: *const c_char,
}

/// A C string the caller may pass as null: `Ok(None)` for null, the text
/// otherwise, or `Err` when it is not UTF-8.
///
/// # Safety
/// `text` must be null or NUL-terminated.
unsafe fn optional_text<'a>(text: *const c_char) -> Result<Option<&'a str>, AdeResult> {
    if text.is_null() {
        return Ok(None);
    }
    // SAFETY: non-null, so NUL-terminated by the caller's contract.
    (unsafe { CStr::from_ptr(text) })
        .to_str()
        .map(Some)
        .map_err(|_| AdeResult::BadEncoding)
}

/// Make a partitioned hard disk of `megabytes` at `path` (F-038): an RDB
/// with one partition per spec, in order, each formatted. As `ade create
/// --partition`, and refused for the same reasons, with the reason in
/// `out_message`.
///
/// # Safety
/// `path` and `default_type` NUL-terminated or null; `specs` pointing to
/// `count` readable specs whose strings are NUL-terminated or null;
/// `out_message` writable or null, and a message written there is freed with
/// [`ade_string_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_create_partitioned(
    path: *const c_char,
    megabytes: u32,
    specs: *const AdePartitionSpec,
    count: usize,
    default_type: *const c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract, passed on.
    unsafe {
        ade_create_partitioned_blocks(
            path,
            megabytes,
            specs,
            count,
            default_type,
            512,
            out_message,
        )
    }
}

/// As [`ade_create_partitioned`], every partition's filesystem in blocks of
/// `block_size` bytes: one of `ade_create_block_size` (C-005).
///
/// # Safety
/// As [`ade_create_partitioned`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_create_partitioned_blocks(
    path: *const c_char,
    megabytes: u32,
    specs: *const AdePartitionSpec,
    count: usize,
    default_type: *const c_char,
    block_size: u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    use ade_core::create::{self, CreateError, PartitionSize, PartitionSpec};
    guard(AdeResult::Internal, || {
        if path.is_null() || (specs.is_null() && count > 0) {
            return AdeResult::NullArgument;
        }
        // SAFETY: the caller's contract.
        let path = match unsafe { optional_text(path) } {
            Ok(Some(p)) => p,
            Ok(None) => return AdeResult::NullArgument,
            Err(code) => return code,
        };
        // SAFETY: the caller's contract.
        let default_type = match unsafe { optional_text(default_type) } {
            Ok(t) => t.unwrap_or(create::DEFAULT_TYPE),
            Err(code) => return code,
        };
        let given: &[AdePartitionSpec] = if count == 0 {
            &[]
        } else {
            // SAFETY: non-null, and `count` readable specs by the contract.
            unsafe { std::slice::from_raw_parts(specs, count) }
        };
        let mut plan = Vec::with_capacity(given.len());
        for spec in given {
            // SAFETY: the caller's contract, for each string.
            let (name, kind, volume) = match unsafe {
                (
                    optional_text(spec.name),
                    optional_text(spec.type_name),
                    optional_text(spec.volume_name),
                )
            } {
                (Ok(Some(n)), Ok(k), Ok(v)) => (n, k, v),
                (Ok(None), _, _) => return AdeResult::NullArgument,
                _ => return AdeResult::BadEncoding,
            };
            plan.push(PartitionSpec {
                name: name.to_owned(),
                size: if spec.megabytes == 0 {
                    PartitionSize::Rest
                } else {
                    PartitionSize::Megabytes(spec.megabytes)
                },
                type_name: kind.map(str::to_owned),
                volume: volume.map(str::to_owned),
            });
        }
        match create::partitioned_with(
            std::path::Path::new(path),
            megabytes,
            &plan,
            default_type,
            block_size,
            create::now(),
        ) {
            Ok(_) => AdeResult::Ok,
            Err(e) => {
                set_message(out_message, &e.to_string());
                match e {
                    CreateError::Exists => AdeResult::AlreadyExists,
                    CreateError::UnknownType(_) | CreateError::Shape(_) => AdeResult::Refused,
                    CreateError::Format(_) => AdeResult::NoVolume,
                    CreateError::Io(_) => AdeResult::Io,
                }
            }
        }
    })
}

/// Write every file on the image into `dir` (F-024).
///
/// The name mapping lives in the engine, not here and not in a front end: get
/// it wrong and a name is lost while appearing to be preserved.
///
/// # Safety
/// `image` must be a live handle or null, `dir` a NUL-terminated path or null,
/// and `written`/`skipped` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_unpack(
    image: *const AdeImage,
    partition: u32,
    dir: *const c_char,
    written: *mut u64,
    skipped: *mut u64,
) -> AdeResult {
    guard(AdeResult::Internal, || {
        if dir.is_null() {
            return AdeResult::NullArgument;
        }
        // SAFETY: checked non-null; the caller promises NUL termination.
        let Ok(path) = (unsafe { CStr::from_ptr(dir) }).to_str() else {
            return AdeResult::BadEncoding;
        };
        // SAFETY: the caller's contract; null is checked inside.
        let Some(handle) = (unsafe { image.as_ref() }) else {
            return AdeResult::NullArgument;
        };

        let done = with_volume(handle, partition, |volume| {
            ade_core::unpack::unpack(volume, std::path::Path::new(path)).ok()
        });
        let Some(done) = done else {
            // Two different failures, and they are worth telling apart: no
            // volume to read, against a folder that could not be made.
            return if handle.image.is_none() {
                AdeResult::NoVolume
            } else {
                AdeResult::Io
            };
        };

        if let Some(out) = unsafe { written.as_mut() } {
            *out = done.files;
        }
        if let Some(out) = unsafe { skipped.as_mut() } {
            *out = done.skipped.len() as u64;
        }
        AdeResult::Ok
    })
}

/// A content search over one image. Opaque to C.
pub struct AdeSearch {
    /// Owns the owner strings the matches point into.
    #[allow(dead_code, reason = "keeps the owner buffers alive for `matches`")]
    owners: Vec<Vec<u8>>,
    matches: Vec<AdeMatch>,
    /// Why the pattern was refused, empty when it was not.
    error: Vec<u8>,
    was_hex: bool,
}

/// One place a pattern was found. Mirrors `AdeMatch` in `ade.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdeMatch {
    /// Byte offset into the mounted image.
    pub offset: u64,
    /// The block it falls in.
    pub block: u64,
    /// What that part of the disk is.
    pub region: u32,
    /// The owning path, Latin-1; empty when nothing owns it.
    pub owner: AdeBytes,
    /// The owning entry's block, or 0 for none.
    pub owner_block: u32,
}

/// Search an image for text or hex (F-021).
///
/// **This one does not return null.** Every other opening call in this ABI
/// answers failure with a null pointer; this answers it with a handle carrying
/// the reason, because the reason is the useful part. A search that could not
/// run and a search that found nothing are different answers and must not look
/// alike — the first means "ask me again", the second means "it is not there",
/// which is the distinction the command line draws with exit 2 against exit 1.
/// A null pointer here would collapse them back together and throw away the
/// message a front end wants to show.
///
/// So: always check [`ade_find_error`] first. Non-empty means no search
/// happened. Null is returned only if the allocation itself fails.
///
/// Release with [`ade_find_free`].
///
/// # Safety
/// `image` must be a live handle or null, and `pattern` a NUL-terminated string
/// or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_find_open(
    image: *const AdeImage,
    pattern: *const c_char,
    text: bool,
    ignore_case: bool,
) -> *mut AdeSearch {
    use ade_core::layers::object::find::Pattern;

    guard(std::ptr::null_mut(), || {
        if pattern.is_null() {
            return refused(b"no pattern given".to_vec());
        }
        // SAFETY: checked non-null; the caller promises NUL termination.
        let Ok(text_pattern) = (unsafe { CStr::from_ptr(pattern) }).to_str() else {
            return refused(b"the pattern is not valid UTF-8".to_vec());
        };
        let parsed = match Pattern::parse(text_pattern, text, ignore_case) {
            Ok(p) => p,
            Err(e) => return refused(e.to_string().into_bytes()),
        };

        // SAFETY: the caller's contract; null is checked inside.
        let found = unsafe { image.as_ref() }
            .and_then(|handle| handle.image.as_ref())
            .map(|open| ade_core::find::Search::of_image(open, &parsed));
        let Some(found) = found else {
            return refused(b"the image could not be searched".to_vec());
        };

        let mut owners: Vec<Vec<u8>> = Vec::with_capacity(found.matches.len());
        let mut matches = Vec::with_capacity(found.matches.len());
        for hit in &found.matches {
            owners.push(hit.owner.clone().unwrap_or_default().into_bytes());
            let at = owners.len().saturating_sub(1);
            matches.push(AdeMatch {
                offset: hit.at.offset,
                block: hit.at.block,
                region: hit.region as u32,
                owner: AdeBytes::of(owners.get(at).map_or(&[][..], Vec::as_slice)),
                owner_block: hit.owner_block.unwrap_or(0),
            });
        }
        Box::into_raw(Box::new(AdeSearch {
            owners,
            matches,
            error: Vec::new(),
            was_hex: found.was_hex,
        }))
    })
}

/// A search that never happened, carrying why.
fn refused(why: Vec<u8>) -> *mut AdeSearch {
    Box::into_raw(Box::new(AdeSearch {
        owners: Vec::new(),
        matches: Vec::new(),
        error: why,
        was_hex: false,
    }))
}

/// How many matches the search found.
///
/// # Safety
/// `search` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_find_count(search: *const AdeSearch) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { search.as_ref() }.map_or(0, |s| s.matches.len())
    })
}

/// Copy match `index` into `*out`.
///
/// # Safety
/// `search` must be a live handle or null, and `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_find_match(
    search: *const AdeSearch,
    index: usize,
    out: *mut AdeMatch,
) -> AdeResult {
    guard(AdeResult::Internal, || {
        // SAFETY: the caller's contract; both are checked.
        let (Some(search), Some(out)) = (unsafe { search.as_ref() }, unsafe { out.as_mut() })
        else {
            return AdeResult::NullArgument;
        };
        let Some(hit) = search.matches.get(index) else {
            return AdeResult::NotFound;
        };
        *out = *hit;
        AdeResult::Ok
    })
}

/// Whether the pattern was read as hex rather than as text.
///
/// # Safety
/// `search` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_find_was_hex(search: *const AdeSearch) -> bool {
    guard(false, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { search.as_ref() }.is_some_and(|s| s.was_hex)
    })
}

/// Why the pattern was refused, or empty if it was not.
///
/// # Safety
/// `search` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_find_error(search: *const AdeSearch) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { search.as_ref() }.map_or_else(AdeBytes::empty, |s| AdeBytes::of(&s.error))
    })
}

/// Release a search.
///
/// # Safety
/// `search` must have come from [`ade_find_open`], or be null, and must not be
/// used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_find_free(search: *mut AdeSearch) {
    guard((), || {
        if !search.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { Box::from_raw(search) });
        }
    });
}

/// A region's short name, for a legend. Static; never freed.
///
/// # Safety
/// None: takes an integer and returns a pointer to static storage.
#[unsafe(no_mangle)]
pub extern "C" fn ade_region_name(region: u32) -> *const c_char {
    region_text(region, &REGION_NAMES)
}

/// What a block on the map is wrong with (F-027). The order is the
/// engine's: worst first.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeDamageKind {
    /// Claimed by two files.
    CrossLinked = 0,
    /// A checksum that does not match.
    Checksum = 1,
    /// Another error the health report names the block for.
    Structure = 2,
    /// In use by a file but marked free.
    AtRisk = 3,
    /// Marked in use, and nothing reaches it.
    Orphaned = 4,
    /// Marked free on a volume with no files, and holding data.
    HoldsData = 5,
}

const DAMAGES: [ade_core::Damage; 6] = [
    ade_core::Damage::CrossLinked,
    ade_core::Damage::Checksum,
    ade_core::Damage::Structure,
    ade_core::Damage::AtRisk,
    ade_core::Damage::Orphaned,
    ade_core::Damage::HoldsData,
];

/// One damaged block.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeDamagedBlock {
    /// The block.
    pub block: u32,
    /// The worst thing wrong with it.
    pub kind: AdeDamageKind,
}

/// The counts a map's legend gives beside it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct AdeBlockCounts {
    /// Blocks the bitmap covers.
    pub blocks: u64,
    /// Of those, marked in use.
    pub used: u64,
    /// Of those, marked free.
    pub free: u64,
    /// Files on the volume.
    pub files: u64,
    /// Files whose blocks are in more than one run.
    pub in_pieces: u64,
    /// Whether the counts mean anything: false with no mounted volume.
    pub known: bool,
}

/// A disk's damaged blocks and its counts, for its map.
pub struct AdeDamage {
    blocks: Vec<AdeDamagedBlock>,
    counts: AdeBlockCounts,
}

/// The blocks of the image the health report finds wrong, each by the worst
/// thing wrong with it, and the counts of used, free and fragmented. Read
/// from the disk as it now stands, edits included. Only
/// `ADE_WHOLE_IMAGE`, as the map itself; null for a partition, or null.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_damage(
    image: *const AdeImage,
    partition: u32,
) -> *mut AdeDamage {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return std::ptr::null_mut();
        };
        let (damage, counted, map) = if partition == ADE_WHOLE_IMAGE {
            (
                ade_core::image_damage(handle),
                ade_core::image_block_counts(handle),
                ade_core::layout::Layout::of(handle),
            )
        } else {
            let wanted = partition.to_string();
            let Ok(map) = ade_core::layout::Layout::of_partition(handle, &wanted) else {
                return std::ptr::null_mut();
            };
            let (damage, counted) = ade_core::partition_damage(handle, &wanted);
            (damage, counted, map)
        };
        let blocks = damage
            .into_iter()
            .map(|(block, damage)| AdeDamagedBlock {
                block,
                kind: match damage {
                    ade_core::Damage::CrossLinked => AdeDamageKind::CrossLinked,
                    ade_core::Damage::Checksum => AdeDamageKind::Checksum,
                    ade_core::Damage::Structure => AdeDamageKind::Structure,
                    ade_core::Damage::AtRisk => AdeDamageKind::AtRisk,
                    ade_core::Damage::Orphaned => AdeDamageKind::Orphaned,
                    ade_core::Damage::HoldsData => AdeDamageKind::HoldsData,
                },
            })
            .collect();
        let counts = counted.map_or_else(AdeBlockCounts::default, |(covered, used)| {
            let (files, in_pieces) = map.files();
            AdeBlockCounts {
                blocks: covered,
                used,
                free: covered.saturating_sub(used),
                files: files as u64,
                in_pieces: in_pieces as u64,
                known: true,
            }
        });
        Box::into_raw(Box::new(AdeDamage { blocks, counts }))
    })
}

/// How many damaged blocks.
///
/// # Safety
/// `damage` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_damage_count(damage: *const AdeDamage) -> usize {
    if damage.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(0, || unsafe { &*damage }.blocks.len())
}

/// Copy damaged block `index` into `*out`. [`AdeResult::NotFound`] past the
/// end.
///
/// # Safety
/// `damage` must be a live handle or null; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_damage_get(
    damage: *const AdeDamage,
    index: usize,
    out: *mut AdeDamagedBlock,
) -> AdeResult {
    if damage.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let Some(found) = unsafe { &*damage }.blocks.get(index) else {
            return AdeResult::NotFound;
        };
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe { *out = *found };
        AdeResult::Ok
    })
}

/// The disk's counts, beside its map.
///
/// # Safety
/// `damage` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_damage_counts(damage: *const AdeDamage) -> AdeBlockCounts {
    if damage.is_null() {
        return AdeBlockCounts::default();
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(AdeBlockCounts::default(), || unsafe { &*damage }.counts)
}

/// Release the damage.
///
/// # Safety
/// `damage` must come from `ade_image_damage` and not have been freed, or be
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_damage_free(damage: *mut AdeDamage) {
    if damage.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller's contract.
        drop(unsafe { Box::from_raw(damage) });
    });
}

/// The words for each kind of damage, made once from the engine's.
fn damage_texts() -> &'static [(CString, CString); 6] {
    static TEXTS: std::sync::OnceLock<[(CString, CString); 6]> = std::sync::OnceLock::new();
    TEXTS.get_or_init(|| {
        DAMAGES.map(|d| {
            (
                CString::new(d.name()).unwrap_or_default(),
                CString::new(d.describes()).unwrap_or_default(),
            )
        })
    })
}

/// A kind of damage's short name, for a legend. Static; never freed; empty
/// for a code this build does not know.
#[unsafe(no_mangle)]
pub extern "C" fn ade_damage_name(kind: u32) -> *const c_char {
    guard(c"".as_ptr(), || {
        usize::try_from(kind)
            .ok()
            .and_then(|i| damage_texts().get(i))
            .map_or(c"".as_ptr(), |(name, _)| name.as_ptr())
    })
}

/// What a kind of damage means, in a line. Static; never freed.
#[unsafe(no_mangle)]
pub extern "C" fn ade_damage_describes(kind: u32) -> *const c_char {
    guard(c"".as_ptr(), || {
        usize::try_from(kind)
            .ok()
            .and_then(|i| damage_texts().get(i))
            .map_or(c"".as_ptr(), |(_, text)| text.as_ptr())
    })
}

/// What the file at `block` is, as a code for an icon (`AdeFileKind`): read
/// from its contents, and its name for a library. `ADE_FILE_DATA` for one
/// that cannot be read; `ADE_FILE_EMPTY` for no bytes.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_file_kind(image: *const AdeImage, partition: u32, block: u32) -> u32 {
    use ade_core::decode::FileKind;
    let data = FileKind::ALL
        .iter()
        .position(|k| *k == FileKind::Data)
        .unwrap_or(0);
    with_image(image, u32::try_from(data).unwrap_or(0), |image| {
        let kind = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            // Read to be named, so bounded: a file of many megabytes on a
            // hard disk is data, not worth reading whole for an icon.
            if entry.byte_size > 8 << 20 {
                return Some(FileKind::Data);
            }
            let bytes = volume.read_file(&entry).ok()?.into_bytes();
            Some(ade_core::decode::kind(&entry.name, &bytes))
        })
        .unwrap_or(FileKind::Data);
        let at = FileKind::ALL
            .iter()
            .position(|k| *k == kind)
            .unwrap_or(data);
        u32::try_from(at).unwrap_or(0)
    })
}

/// What the file at `block` is, as [`ade_file_kind`] says, and in words that
/// may say more — which packer, which IFF type (F-040) — written into
/// `words`, UTF-8 and NUL-terminated, cut to `capacity` bytes at a character's
/// end. One read of the file for both.
///
/// # Safety
/// `image` must be a live handle or null; `words` must have room for
/// `capacity` bytes, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_file_identify(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    words: *mut c_char,
    capacity: usize,
) -> u32 {
    use ade_core::decode::{FileKind, Identified};
    let data = FileKind::ALL
        .iter()
        .position(|k| *k == FileKind::Data)
        .unwrap_or(0);
    let unread = || Identified {
        kind: FileKind::Data,
        words: FileKind::Data.name().to_owned(),
    };
    guard(u32::try_from(data).unwrap_or(0), || {
        let found = with_image(image, None, |image| {
            with_volume(image, partition, |volume| {
                let entry = volume.entry_at(block).ok()?;
                // As `ade_file_kind`: a file of many megabytes is data.
                if entry.byte_size > 8 << 20 {
                    return None;
                }
                let bytes = volume.read_file(&entry).ok()?.into_bytes();
                Some(ade_core::decode::identify(&entry.name, &bytes))
            })
        })
        .unwrap_or_else(unread);
        if !words.is_null() && capacity > 0 {
            let mut end = found.words.len().min(capacity.saturating_sub(1));
            while !found.words.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let text = found.words.as_bytes().get(..end).unwrap_or(&[]);
            // SAFETY: the caller's contract: room for `capacity` bytes, and
            // `end` is below it, leaving one for the NUL.
            unsafe {
                std::ptr::copy_nonoverlapping(text.as_ptr(), words.cast::<u8>(), end);
                *words.add(end) = 0;
            }
        }
        let at = FileKind::ALL
            .iter()
            .position(|k| *k == found.kind)
            .unwrap_or(data);
        u32::try_from(at).unwrap_or(0)
    })
}

/// A file kind's words, for a tooltip: "a program", "an IFF picture".
/// Static; never freed; empty for a code this build does not know.
#[unsafe(no_mangle)]
pub extern "C" fn ade_file_kind_name(kind: u32) -> *const c_char {
    static NAMES: std::sync::OnceLock<Vec<CString>> = std::sync::OnceLock::new();
    guard(c"".as_ptr(), || {
        let names = NAMES.get_or_init(|| {
            ade_core::decode::FileKind::ALL
                .iter()
                .map(|k| CString::new(k.name()).unwrap_or_default())
                .collect()
        });
        usize::try_from(kind)
            .ok()
            .and_then(|i| names.get(i))
            .map_or(c"".as_ptr(), |n| n.as_ptr())
    })
}

/// A region's one-line description, for a legend. Static; never freed.
///
/// # Safety
/// None: takes an integer and returns a pointer to static storage.
#[unsafe(no_mangle)]
pub extern "C" fn ade_region_describes(region: u32) -> *const c_char {
    region_text(region, &REGION_DESCRIPTIONS)
}

/// The region names, NUL-terminated, in `AdeRegion` order.
///
/// Spelled out here rather than converted from [`ade_core::layout::Region`] at
/// call time, because converting means allocating and a call that allocates a
/// string it never frees is a leak the caller cannot see. `the_region_strings_
/// match_the_engines` pins these against the engine's, so the duplication
/// cannot drift into two different names for one thing.
static REGION_NAMES: [&CStr; 7] = [
    c"bootblock",
    c"rootblock",
    c"bitmap",
    c"directory",
    c"file",
    c"unclaimed",
    c"partition table",
];

/// The region descriptions, NUL-terminated, in `AdeRegion` order.
static REGION_DESCRIPTIONS: [&CStr; 7] = [
    c"boot code and the dostype — where protection lives",
    c"the volume's name, datestamps and hash table",
    c"which blocks are free; a set bit means free",
    c"a directory header, holding its name",
    c"a file's header or its data",
    c"nothing points here: free space, deleted data, or damage",
    c"the hard disk's RDSK block and partition entries",
];

/// One of a static table, or an empty string for a code this build does not
/// know — never a wrong name. A front end built against a newer header must
/// not be told that region 6 is a bootblock.
fn region_text(region: u32, table: &'static [&'static CStr; 7]) -> *const c_char {
    guard(c"".as_ptr(), || {
        usize::try_from(region)
            .ok()
            .and_then(|i| table.get(i))
            .map_or(c"".as_ptr(), |text| text.as_ptr())
    })
}

/// How many partitions the table holds.
///
/// # Safety
/// `partitions` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partitions_count(partitions: *const AdePartitions) -> usize {
    guard(0, || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { partitions.as_ref() }.map_or(0, |p| p.entries.len())
    })
}

/// The filesystem a dostype names, for a person: AmigaDOS's by its name,
/// any other by its tag.
fn filesystem_name(raw: u32) -> String {
    if let Ok(dostype) = ade_core::layers::filesystem::dostype::Dostype::from_raw(raw) {
        return dostype.to_string();
    }
    let mut tag = [0u8; 4];
    let _ = ade_core::layers::endian::put_u32(&mut tag, 0, raw);
    tag.iter()
        .map(|&b| {
            if b.is_ascii_graphic() {
                char::from(b).to_string()
            } else {
                format!("\\{b}")
            }
        })
        .collect()
}

/// Where partition `index` sits in its table, how it boots, and its
/// filesystem named.
///
/// # Safety
/// `partitions` must be a live handle or null, and `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partitions_place(
    partitions: *const AdePartitions,
    index: usize,
    out: *mut AdePartitionPlace,
) -> AdeResult {
    guard(AdeResult::Internal, || {
        // SAFETY: the caller's contract; both are checked for null.
        let Some(table) = (unsafe { partitions.as_ref() }) else {
            return AdeResult::NullArgument;
        };
        let Some(slot) = (unsafe { out.as_mut() }) else {
            return AdeResult::NullArgument;
        };
        let Some(place) = table.places.get(index) else {
            return AdeResult::NotFound;
        };
        *slot = *place;
        AdeResult::Ok
    })
}

/// The table's shape: the disk's cylinders and where partitions may go.
///
/// # Safety
/// `partitions` must be a live handle or null, and `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partitions_shape(
    partitions: *const AdePartitions,
    out: *mut AdeTableShape,
) -> AdeResult {
    guard(AdeResult::Internal, || {
        // SAFETY: the caller's contract; both are checked for null.
        let Some(table) = (unsafe { partitions.as_ref() }) else {
            return AdeResult::NullArgument;
        };
        let Some(slot) = (unsafe { out.as_mut() }) else {
            return AdeResult::NullArgument;
        };
        *slot = table.shape;
        AdeResult::Ok
    })
}

/// Copy one partition out of the table.
///
/// # Safety
/// `partitions` must be a live handle or null, and `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partitions_entry(
    partitions: *const AdePartitions,
    index: usize,
    out: *mut AdePartition,
) -> AdeResult {
    guard(AdeResult::Internal, || {
        // SAFETY: the caller's contract; both are checked for null.
        let Some(table) = (unsafe { partitions.as_ref() }) else {
            return AdeResult::NullArgument;
        };
        let Some(slot) = (unsafe { out.as_mut() }) else {
            return AdeResult::NullArgument;
        };
        let Some(entry) = table.entries.get(index) else {
            return AdeResult::NotFound;
        };
        *slot = *entry;
        AdeResult::Ok
    })
}

/// Release a partition table.
///
/// # Safety
/// `partitions` must come from [`ade_partitions_open`], or be null. Freeing
/// twice is undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partitions_free(partitions: *mut AdePartitions) {
    guard((), || {
        if !partitions.is_null() {
            // SAFETY: the caller's contract.
            drop(unsafe { Box::from_raw(partitions) });
        }
    });
}

/// How many entries a listing holds.
///
/// # Safety
/// `listing` must be a live listing or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_listing_count(listing: *const AdeListing) -> usize {
    if listing.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live listing.
    let listing = unsafe { &*listing };
    listing.entries.len()
}

/// Entry `index`'s comment, Latin-1, borrowed from the listing; empty for
/// none or past the end (F-039).
///
/// # Safety
/// `listing` must be a live listing or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_listing_comment(listing: *const AdeListing, index: usize) -> AdeBytes {
    guard(AdeBytes::empty(), || {
        // SAFETY: the caller's contract; null is checked.
        unsafe { listing.as_ref() }
            .and_then(|l| l.comments.get(index))
            .map_or_else(AdeBytes::empty, |c| AdeBytes::of(c))
    })
}

/// Copy one entry out of a listing.
///
/// Returns [`AdeResult::NotFound`] if `index` is past the end. The `name` in
/// the entry borrows from the listing and is valid until it is freed.
///
/// # Safety
/// `listing` must be a live listing or null, and `out` must be null or point
/// to a writable [`AdeEntry`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_listing_entry(
    listing: *const AdeListing,
    index: usize,
    out: *mut AdeEntry,
) -> AdeResult {
    if listing.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    // SAFETY: checked non-null; the caller promises a live listing.
    let listing = unsafe { &*listing };
    let Some(entry) = listing.entries.get(index) else {
        return AdeResult::NotFound;
    };
    // SAFETY: checked non-null; the caller promises it is writable.
    unsafe { *out = *entry };
    AdeResult::Ok
}

/// Release a listing from [`ade_dir_open`].
///
/// # Safety
/// `listing` must come from [`ade_dir_open`] and not have been freed. Null is
/// allowed and does nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_listing_free(listing: *mut AdeListing) {
    if listing.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller promises provenance.
        drop(unsafe { Box::from_raw(listing) });
    });
}

/// Read a file's contents by its entry block.
///
/// Returns null if there is no volume, the block is not a file, or it cannot
/// be read. Release with [`ade_buffer_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_file_read(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut AdeBuffer {
    with_image(image, std::ptr::null_mut(), |image| {
        let found = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            Some(volume.read_file(&entry).ok()?.into_bytes())
        });
        found.map_or(std::ptr::null_mut(), |bytes| {
            Box::into_raw(Box::new(AdeBuffer { bytes }))
        })
    })
}

/// Read raw bytes of the mounted image, for a hex view of the disk itself.
///
/// Offsets are in the space [`ade_layout_open`] maps and [`ade_image_size`]
/// counts: the image as it mounts, not the file as it sits on disk. A short
/// read at the end is not an error, and past the end is an empty buffer rather
/// than null — a caller scrolling off the bottom gets nothing, not a failure.
///
/// Release with [`ade_buffer_free`].
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_read(
    image: *const AdeImage,
    offset: u64,
    length: u64,
) -> *mut AdeBuffer {
    with_image(image, std::ptr::null_mut(), |image| {
        let bytes = image
            .image
            .as_ref()
            .map(|handle| handle.read_range(offset, length))
            .unwrap_or_default();
        Box::into_raw(Box::new(AdeBuffer { bytes }))
    })
}

/// The bytes a buffer holds, borrowed until it is freed.
///
/// # Safety
/// `buffer` must be a live buffer or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_buffer_bytes(buffer: *const AdeBuffer) -> AdeBytes {
    if buffer.is_null() {
        return AdeBytes::empty();
    }
    // SAFETY: checked non-null; the caller promises a live buffer.
    let buffer = unsafe { &*buffer };
    AdeBytes::of(&buffer.bytes)
}

/// Release a buffer from [`ade_file_read`].
///
/// # Safety
/// `buffer` must come from [`ade_file_read`] and not have been freed. Null is
/// allowed and does nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_buffer_free(buffer: *mut AdeBuffer) {
    if buffer.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller promises provenance.
        drop(unsafe { Box::from_raw(buffer) });
    });
}

// ---------------------------------------------------------------------------
// Writing into a disk (D-018)
// ---------------------------------------------------------------------------

/// Borrow an image handle mutably, or return `fallback` if it is null.
fn with_image_mut<T>(
    image: *mut AdeImage,
    fallback: T,
    body: impl FnOnce(&mut AdeImage) -> T,
) -> T {
    if image.is_null() {
        return fallback;
    }
    // SAFETY: checked non-null; the caller promises a live handle that
    // nothing else is using for the duration of the call.
    let image = unsafe { &mut *image };
    guard(fallback, || body(image))
}

/// Hand a reason back through `out_message`, if the caller asked for one.
fn set_message(out_message: *mut *mut c_char, text: &str) {
    if out_message.is_null() {
        return;
    }
    let owned = CString::new(text.replace('\0', " ")).unwrap_or_default();
    // SAFETY: checked non-null; the caller promises it is writable.
    unsafe { *out_message = owned.into_raw() };
}

/// The code a refused edit or save reports.
fn edit_code(e: &ade_core::edit::EditError) -> AdeResult {
    use ade_core::edit::EditError;
    use ade_core::layers::filesystem::edit::EditError as FsEditError;
    match e {
        EditError::Io(_) => AdeResult::Io,
        EditError::Exists | EditError::Refused(FsEditError::Exists { .. }) => {
            AdeResult::AlreadyExists
        }
        EditError::Lookup(_) | EditError::Refused(FsEditError::NotADirectory { .. }) => {
            AdeResult::NotFound
        }
        // ADE undid its own edit because the result failed its health check:
        // that is ADE's bug, not the disk's or the caller's.
        EditError::WouldDamage(_) => AdeResult::Internal,
        _ => AdeResult::Refused,
    }
}

/// Mount the edited bytes in place of what was opened.
///
/// Everything the reading calls see is rebuilt from the session, so a
/// listing taken after an edit shows it. Identification is dropped: the
/// bytes are no longer the ones the dataset named.
fn refresh(image: &mut AdeImage) {
    let Some(session) = image.session.as_ref() else {
        return;
    };
    // The edited disk is read where the session has it — in its file with
    // the edits laid over it, for a large one — rather than copied for the
    // health report, the inspection and the reading calls (IMP-025, ROADMAP
    // §Scale). The reading it replaces goes first.
    image.image = None;
    let report = session.examine_image();
    image.findings = report.findings.len();
    // An edit can change what a disk is: a file put on a blank disk, the last
    // one deleted.
    if image.kind != report.kind {
        image.kind = report.kind;
        image.kind_summary = CString::new(report.kind.summary()).unwrap_or_default();
        image.kind_explanation = CString::new(report.kind.explanation()).unwrap_or_default();
    }
    image.inspection = session.inspect();
    image.container = CString::new(image.inspection.detection.kind.to_string()).unwrap_or_default();
    image.absent = image
        .inspection
        .volume_absent
        .as_ref()
        .and_then(|s| CString::new(s.as_str()).ok());
    image.image = session.image().ok();
    // The edit may have changed any count: kept again from this check, and
    // each partition's afresh.
    let mut severity = std::collections::HashMap::new();
    if image.inspection.partitions.is_empty() {
        severity.insert(
            ADE_WHOLE_IMAGE,
            report
                .examined
                .is_some()
                .then(|| ade_core::SeverityCounts::of(&report)),
        );
    }
    if let Some(all) = whole_findings(image.image.as_ref(), &image.inspection, &mut severity) {
        image.findings = all;
    }
    if let Ok(mut kept) = image.severity.lock() {
        *kept = severity;
    }
    image.identified = None;
}

/// Start the handle's edit session if it has none.
fn ensure_session(image: &mut AdeImage) -> Result<(), ade_core::edit::EditError> {
    if image.session.is_none() {
        let mut s = ade_core::edit::Session::open(&image.path)?;
        for _ in 0..image.group_depth {
            s.begin_group();
        }
        image.session = Some(s);
    }
    Ok(())
}

/// Run an edit through the handle's session, starting one if needed.
fn edit(
    image: *mut AdeImage,
    partition: u32,
    out_block: *mut u32,
    out_message: *mut *mut c_char,
    change: impl FnOnce(&mut ade_core::edit::Session) -> Result<u32, ade_core::edit::EditError>,
) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |image| {
        if let Err(e) = ensure_session(image) {
            set_message(out_message, &e.to_string());
            return edit_code(&e);
        }
        let allowed = image.free_data_allowed.contains(&partition);
        let Some(session) = image.session.as_mut() else {
            return AdeResult::Internal;
        };
        // The partition the edit is made in, named on every call as the
        // reading calls name it, so a front end's idea of where it is cannot
        // drift from the session's.
        let chosen = if partition != ADE_WHOLE_IMAGE {
            session.select_partition_at(partition as usize)
        } else if session.is_partitioned() {
            Err(ade_core::edit::EditError::NotEditable(
                "this is a partitioned hard disk: pass the index of the partition to edit, \
                 not ADE_WHOLE_IMAGE"
                    .to_owned(),
            ))
        } else {
            Ok(())
        };

        if let Err(e) = chosen {
            set_message(out_message, &e.to_string());
            return edit_code(&e);
        }
        if allowed {
            session.allow_overwriting_free_data();
        }
        match change(session) {
            Ok(block) => {
                if !out_block.is_null() {
                    // SAFETY: checked non-null; the caller promises it is
                    // writable.
                    unsafe { *out_block = block };
                }
                refresh(image);
                AdeResult::Ok
            }
            Err(e) => {
                set_message(out_message, &e.to_string());
                edit_code(&e)
            }
        }
    })
}

/// Bytes from C, or `None` for a null pointer with a non-zero length.
///
/// # Safety
/// `bytes.data` must point to `bytes.len` readable bytes, or be null with a
/// length of zero.
unsafe fn borrowed<'a>(bytes: AdeBytes) -> Option<&'a [u8]> {
    if bytes.len == 0 {
        return Some(&[]);
    }
    if bytes.data.is_null() {
        return None;
    }
    // SAFETY: the caller's contract. The lifetime is the call's; nothing
    // here keeps the slice past it.
    Some(unsafe { std::slice::from_raw_parts(bytes.data, bytes.len) })
}

/// Make an empty directory called `name` in the directory at `parent`.
///
/// # Safety
/// `image` must be a live handle or null; `name` must describe readable
/// bytes; `out_block` must be writable or null; `out_message` must be
/// writable or null, and a message written there is freed with
/// [`ade_string_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_mkdir(
    image: *mut AdeImage,
    partition: u32,
    parent: u32,
    name: AdeBytes,
    out_block: *mut u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let Some(name) = (unsafe { borrowed(name) }) else {
        return AdeResult::NullArgument;
    };
    edit(image, partition, out_block, out_message, |s| {
        s.make_dir(parent, name)
    })
}

/// Make a hard link called `name` in the directory at `parent`, to the file
/// or directory at `object`, as AmigaDOS's `MakeLink … HARD` does.
///
/// # Safety
/// As [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_link(
    image: *mut AdeImage,
    partition: u32,
    object: u32,
    parent: u32,
    name: AdeBytes,
    out_block: *mut u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let Some(name) = (unsafe { borrowed(name) }) else {
        return AdeResult::NullArgument;
    };
    edit(image, partition, out_block, out_message, |s| {
        s.make_link(object, parent, name)
    })
}

/// Add a file called `name`, holding `data`, to the directory at `parent`.
///
/// # Safety
/// As [`ade_edit_mkdir`], and `data` must describe readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_add_file(
    image: *mut AdeImage,
    partition: u32,
    parent: u32,
    name: AdeBytes,
    data: AdeBytes,
    out_block: *mut u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let (Some(name), Some(data)) = (unsafe { borrowed(name) }, unsafe { borrowed(data) }) else {
        return AdeResult::NullArgument;
    };
    edit(image, partition, out_block, out_message, |s| {
        s.add_file(parent, name, data)
    })
}

/// Delete the entry at `block`: a file, a soft link or an empty directory —
/// or, with `all`, a directory and everything in it, as one step for undo.
/// The blocks are freed and left as they were (SPEC §Deletion).
///
/// # Safety
/// `image` must be a live handle or null; `out_message` as for
/// [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_delete(
    image: *mut AdeImage,
    partition: u32,
    block: u32,
    all: bool,
    out_message: *mut *mut c_char,
) -> AdeResult {
    edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        if all {
            s.delete_tree(block).map(|_| block)
        } else {
            s.delete(block).map(|()| block)
        }
    })
}

/// Put back the deleted file or directory whose header is at `block` (F-012),
/// as `ade_image_carve` lists them — the inverse of [`ade_edit_delete`] and of
/// AmigaDOS's own `Delete`. One undo step.
///
/// # Safety
/// `image` must be a live handle or null; `out_message` as for
/// [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_undelete(
    image: *mut AdeImage,
    partition: u32,
    block: u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        s.undelete(block).map(|()| block)
    })
}

/// Rename the entry at `block` to `name`, in the directory it is in.
///
/// # Safety
/// As [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_rename(
    image: *mut AdeImage,
    partition: u32,
    block: u32,
    name: AdeBytes,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let Some(name) = (unsafe { borrowed(name) }) else {
        return AdeResult::NullArgument;
    };
    edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        s.rename(block, name).map(|()| block)
    })
}

/// Move the entry at `block` into the directory at `to`, keeping its name.
///
/// # Safety
/// `image` must be a live handle or null; `out_message` as for
/// [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_move(
    image: *mut AdeImage,
    partition: u32,
    block: u32,
    to: u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        s.move_entry(block, to).map(|()| block)
    })
}

/// Quick-format the disk in place, as one undo step: a new bootblock,
/// rootblock and bitmap of the same size and filesystem, named `name` —
/// Latin-1 bytes, or empty to keep the name it had. Every other block is
/// left as it was, free, for `carve` to find. Allowed on a disk too damaged
/// for any other edit.
///
/// # Safety
/// As [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_format(
    image: *mut AdeImage,
    partition: u32,
    name: AdeBytes,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let Some(name) = (unsafe { borrowed(name) }) else {
        return AdeResult::NullArgument;
    };
    edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        s.format((!name.is_empty()).then_some(name)).map(|()| 0)
    })
}

/// As [`ade_edit_format`], as another filesystem: `type_name` is one of
/// `ade_create_type_name`'s, or null to keep the one it has. On a partitioned
/// disk the partition's table entry changes with its bootblock (F-038).
///
/// # Safety
/// As [`ade_edit_format`], and `type_name` NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_format_as(
    image: *mut AdeImage,
    partition: u32,
    name: AdeBytes,
    type_name: *const c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let Some(name) = (unsafe { borrowed(name) }) else {
        return AdeResult::NullArgument;
    };
    // SAFETY: the caller's contract.
    let filesystem = match unsafe { optional_text(type_name) } {
        Ok(None) => None,
        Ok(Some(t)) => {
            let Some(d) = ade_core::create::dostype(t) else {
                set_message(
                    out_message,
                    &ade_core::create::CreateError::UnknownType(t.to_owned()).to_string(),
                );
                return AdeResult::NotFound;
            };
            Some(d)
        }
        Err(code) => return code,
    };
    edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        s.format_as((!name.is_empty()).then_some(name), filesystem)
            .map(|()| 0)
    })
}

/// Run a partition-table edit through the handle's session, starting one if
/// needed. The handle forgets which partitions free data was allowed in: a
/// table edit can change which partition an index means, and asking again is
/// safe where answering for the wrong partition is not (IMP-024).
fn table_edit(
    image: *mut AdeImage,
    out_message: *mut *mut c_char,
    change: impl FnOnce(&mut ade_core::edit::Session) -> Result<(), ade_core::edit::EditError>,
) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |image| {
        if let Err(e) = ensure_session(image) {
            set_message(out_message, &e.to_string());
            return edit_code(&e);
        }
        let Some(session) = image.session.as_mut() else {
            return AdeResult::Internal;
        };
        if !session.is_partitioned() {
            set_message(out_message, "this image has no partition table");
            return AdeResult::Refused;
        }
        match change(session) {
            Ok(()) => {
                image.free_data_allowed.clear();
                refresh(image);
                AdeResult::Ok
            }
            Err(e) => {
                set_message(out_message, &e.to_string());
                edit_code(&e)
            }
        }
    })
}

/// The drive name of partition `index` of the session's disk.
fn partition_name(
    session: &ade_core::edit::Session,
    index: u32,
) -> Result<String, ade_core::edit::EditError> {
    session
        .partitions()
        .into_iter()
        .nth(index as usize)
        .map(|(name, _)| name)
        .ok_or_else(|| {
            ade_core::edit::EditError::NotEditable(format!(
                "no partition {index}; this disk has {}",
                session.partitions().len()
            ))
        })
}

/// Add a partition to a partitioned disk (F-038, D-024 part 5): in the first
/// unused cylinders that hold `spec->megabytes` (0: the largest unused run),
/// formatted with its filesystem and volume name, not bootable. On success
/// `*out_index` (if not null) is its index among the disk's partitions.
///
/// # Safety
/// `image` a live handle or null; `spec` readable or null, its strings
/// NUL-terminated or null; `out_index` writable or null; `out_message` as for
/// [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_add(
    image: *mut AdeImage,
    spec: *const AdePartitionSpec,
    out_index: *mut u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract, passed on.
    unsafe { ade_partition_add_blocks(image, spec, 512, out_index, out_message) }
}

/// As [`ade_partition_add`], its filesystem in blocks of `block_size` bytes:
/// one of `ade_create_block_size` (C-005).
///
/// # Safety
/// As [`ade_partition_add`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_add_blocks(
    image: *mut AdeImage,
    spec: *const AdePartitionSpec,
    block_size: u32,
    out_index: *mut u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    use ade_core::create::{self, PartitionSize};
    // SAFETY: the caller's contract.
    let Some(spec) = (unsafe { spec.as_ref() }) else {
        return AdeResult::NullArgument;
    };
    // SAFETY: the caller's contract, for each string.
    let (name, kind, volume) = match unsafe {
        (
            optional_text(spec.name),
            optional_text(spec.type_name),
            optional_text(spec.volume_name),
        )
    } {
        (Ok(Some(n)), Ok(k), Ok(v)) => (n.to_owned(), k, v.map(str::to_owned)),
        (Ok(None), _, _) => return AdeResult::NullArgument,
        _ => return AdeResult::BadEncoding,
    };
    let kind = kind.unwrap_or(create::DEFAULT_TYPE);
    let Some(filesystem) = create::dostype(kind) else {
        set_message(
            out_message,
            &create::CreateError::UnknownType(kind.to_owned()).to_string(),
        );
        return AdeResult::NotFound;
    };
    let size = if spec.megabytes == 0 {
        PartitionSize::Rest
    } else {
        PartitionSize::Megabytes(spec.megabytes)
    };
    let mut index = 0usize;
    let result = table_edit(image, out_message, |s| {
        index = s.add_partition_with(&name, size, filesystem, volume.as_deref(), block_size)?;
        Ok(())
    });
    if result == AdeResult::Ok && !out_index.is_null() {
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe { *out_index = u32::try_from(index).unwrap_or(u32::MAX) };
    }
    result
}

/// The code a refused conversion earns.
fn reshape_code(e: &ade_core::reshape::ReshapeError) -> AdeResult {
    use ade_core::reshape::ReshapeError;
    match e {
        ReshapeError::Refused(_) => AdeResult::Refused,
        ReshapeError::Exists => AdeResult::AlreadyExists,
        ReshapeError::Io(_) => AdeResult::Io,
    }
}

/// Make a conversion from the handle's image as it now stands, to `path`.
///
/// # Safety
/// `path` NUL-terminated or null; `out_report` and `out_message` as
/// `out_message` is for [`ade_edit_mkdir`].
unsafe fn reshape(
    image: *const AdeImage,
    path: *const c_char,
    out_report: *mut *mut c_char,
    out_message: *mut *mut c_char,
    convert: impl FnOnce(
        &Image,
        &Inspection,
        &std::path::Path,
    ) -> Result<ade_core::reshape::Reshaped, ade_core::reshape::ReshapeError>,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let path = match unsafe { optional_text(path) } {
        Ok(Some(p)) => p.to_owned(),
        Ok(None) => return AdeResult::NullArgument,
        Err(code) => return code,
    };
    with_image(image, AdeResult::NullArgument, |image| {
        let Some(open) = image.image.as_ref() else {
            set_message(out_message, "ADE could not read this image's blocks");
            return AdeResult::Refused;
        };
        match convert(open, &image.inspection, std::path::Path::new(&path)) {
            Ok(made) => {
                set_message(out_report, &made.notes.join("\n"));
                AdeResult::Ok
            }
            Err(e) => {
                set_message(out_message, &e.to_string());
                reshape_code(&e)
            }
        }
    })
}

/// Copy partition `partition` out to `path` as a standalone hardfile, byte
/// for byte, or with `compressed` as an HDZ (F-038). The image as it now
/// stands, edits not yet saved included; nothing in it changes. Never over an
/// existing file. `out_report` receives what a reader of the hardfile should
/// know, a line each — that it has no drive name, for one.
///
/// # Safety
/// `image` a live handle or null; `path` NUL-terminated or null; `out_report`
/// and `out_message` as `out_message` is for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_export(
    image: *const AdeImage,
    partition: u32,
    path: *const c_char,
    compressed: bool,
    out_report: *mut *mut c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract, passed on.
    unsafe {
        reshape(image, path, out_report, out_message, |open, about, path| {
            let index = partition as usize;
            ade_core::reshape::partition_out(open, about, index, path, compressed)
        })
    }
}

/// Make a new partitioned disk at `path` whose one partition, the bootable
/// `name`, is this image's volume byte for byte (F-038). Otherwise as
/// [`ade_partition_export`].
///
/// # Safety
/// As [`ade_partition_export`], and `name` NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_volume_to_disk(
    image: *const AdeImage,
    name: *const c_char,
    path: *const c_char,
    compressed: bool,
    out_report: *mut *mut c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let name = match unsafe { optional_text(name) } {
        Ok(Some(n)) => n.to_owned(),
        Ok(None) => return AdeResult::NullArgument,
        Err(code) => return code,
    };
    // SAFETY: the caller's contract, passed on.
    unsafe {
        reshape(image, path, out_report, out_message, |open, about, path| {
            ade_core::reshape::into_new_disk(open, about, &name, path, compressed)
        })
    }
}

/// Add a partition called `name` holding the volume in the image file at
/// `path` — a hardfile, an HDZ or a floppy image — byte for byte, in the
/// first unused cylinders it fits (F-038); not bootable. One undo step. On
/// success `*out_index` (if not null) is its index, and `out_report` receives
/// what to know of it, or an empty string.
///
/// # Safety
/// `image` a live handle or null; `name` and `path` NUL-terminated or null;
/// `out_index` writable or null; `out_report` and `out_message` as
/// `out_message` is for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_import(
    image: *mut AdeImage,
    name: *const c_char,
    path: *const c_char,
    out_index: *mut u32,
    out_report: *mut *mut c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract, for each string.
    let (name, path) = match unsafe { (optional_text(name), optional_text(path)) } {
        (Ok(Some(n)), Ok(Some(p))) => (n.to_owned(), PathBuf::from(p)),
        (Err(code), _) | (_, Err(code)) => return code,
        _ => return AdeResult::NullArgument,
    };
    let mut made = None;
    let result = table_edit(image, out_message, |s| {
        made = Some(s.import_partition(&name, &path)?);
        Ok(())
    });
    if let Some(made) = made.filter(|_| result == AdeResult::Ok) {
        set_message(out_report, made.note.as_deref().unwrap_or(""));
        if !out_index.is_null() {
            // SAFETY: checked non-null; the caller promises it is writable.
            unsafe { *out_index = u32::try_from(made.index).unwrap_or(u32::MAX) };
        }
    }
    result
}

/// Grow partition `partition` into the unused cylinders straight after it —
/// to `megabytes` in all, or 0 for all of them — and its volume with it: the
/// rootblock moves to the middle of the larger partition, as AmigaDOS
/// expects, and the bitmap grows (D-024 part 5). Never shrinks.
///
/// # Safety
/// `image` a live handle or null; `out_message` as for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_grow(
    image: *mut AdeImage,
    partition: u32,
    megabytes: u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    use ade_core::create::PartitionSize;
    let size = if megabytes == 0 {
        PartitionSize::Rest
    } else {
        PartitionSize::Megabytes(megabytes)
    };
    table_edit(image, out_message, |s| {
        let name = partition_name(s, partition)?;
        s.grow_partition(&name, size)
    })
}

/// Delete partition `partition` and its volume. Its blocks are left as they
/// were; Undo puts it back.
///
/// # Safety
/// `image` a live handle or null; `out_message` as for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_delete(
    image: *mut AdeImage,
    partition: u32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    table_edit(image, out_message, |s| {
        let name = partition_name(s, partition)?;
        s.delete_partition(&name)
    })
}

/// Rename partition `partition`'s drive to `name` (UTF-8: `WORK`).
///
/// # Safety
/// `image` a live handle or null; `name` NUL-terminated or null;
/// `out_message` as for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_rename(
    image: *mut AdeImage,
    partition: u32,
    name: *const c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let name = match unsafe { optional_text(name) } {
        Ok(Some(n)) => n.to_owned(),
        Ok(None) => return AdeResult::NullArgument,
        Err(code) => return code,
    };
    table_edit(image, out_message, |s| {
        let old = partition_name(s, partition)?;
        s.rename_partition(&old, &name)
    })
}

/// Mark partition `partition` bootable at `priority` (-128 to 127), or not
/// bootable.
///
/// # Safety
/// `image` a live handle or null; `out_message` as for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_partition_set_boot(
    image: *mut AdeImage,
    partition: u32,
    bootable: bool,
    priority: i32,
    out_message: *mut *mut c_char,
) -> AdeResult {
    if bootable && !(-128..=127).contains(&priority) {
        set_message(out_message, "a boot priority is -128 to 127");
        return AdeResult::Refused;
    }
    table_edit(image, out_message, |s| {
        let name = partition_name(s, partition)?;
        s.set_partition_boot(&name, bootable.then_some(priority))
    })
}

/// Zero file slack, free blocks, or both, as one undo step. `out_report`
/// receives a line per part — blocks zeroed, bytes that held something, and
/// each file left alone with why — freed with [`ade_string_free`]. Wiping
/// free blocks destroys what `carve` could recover, and is refused when the
/// bitmap or the tree cannot be trusted to say which blocks are free.
///
/// # Safety
/// `image` must be a live handle or null; `out_report` and `out_message` as
/// `out_message` is for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_wipe(
    image: *mut AdeImage,
    partition: u32,
    slack: bool,
    free: bool,
    out_report: *mut *mut c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    if !slack && !free {
        set_message(
            out_message,
            "nothing to wipe: ask for slack, free blocks or both",
        );
        return AdeResult::Refused;
    }
    let mut report = Vec::new();
    let result = edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        report = s.wipe(slack, free)?.lines();
        Ok(0)
    });
    if result == AdeResult::Ok {
        set_message(out_report, &report.join("\n"));
    }
    result
}

/// Repair the bitmap and any entries filed under the wrong hash slot, as one
/// step for undo. `out_report` receives what was done and what was left, one
/// line each — "nothing to repair" when nothing needed it — freed with
/// [`ade_string_free`]. With `free_orphans`, blocks the bitmap marks used that
/// nothing reaches are freed too, as AmigaDOS's validator frees them.
///
/// Something left unrepaired is not a failure: it is in the report, with why.
///
/// # Safety
/// `image` must be a live handle or null; `out_report` and `out_message` as
/// `out_message` is for [`ade_edit_mkdir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_repair(
    image: *mut AdeImage,
    partition: u32,
    free_orphans: bool,
    out_report: *mut *mut c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    let mut report = String::new();
    let result = edit(image, partition, std::ptr::null_mut(), out_message, |s| {
        let done = s.repair(free_orphans)?;
        report = done.lines().join("\n");
        Ok(0)
    });
    if result == AdeResult::Ok {
        set_message(out_report, &report);
    }
    result
}

/// On a volume with no files, how many blocks the bitmap marks free hold
/// data — usually a game its own loader reads (IMP-019). Zero on any other
/// volume, and for null. While it is not zero, adding a file or a directory
/// and wiping free blocks are refused until
/// [`ade_edit_allow_overwriting_free_data`] is called; a front end asks first.
///
/// `partition` is the one the edit is about to go to, as the edit calls take
/// it (IMP-024): `ADE_WHOLE_IMAGE` for a disk that is its own volume — zero
/// for it on a partitioned disk, which is no volume — and on a partitioned
/// disk the partition's index; zero for one that cannot be edited.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_free_blocks_holding_data(
    image: *mut AdeImage,
    partition: u32,
) -> usize {
    with_image_mut(image, 0, |i| {
        if partition == ADE_WHOLE_IMAGE {
            if !i.inspection.partitions.is_empty() {
                return 0;
            }
            return i.session.as_ref().map_or(
                i.free_holding_data,
                ade_core::edit::Session::free_blocks_holding_data,
            );
        }
        if ensure_session(i).is_err() {
            return 0;
        }
        i.session
            .as_mut()
            .and_then(|s| s.free_blocks_holding_data_in(partition as usize).ok())
            .unwrap_or(0)
    })
}

/// Allow edits in `partition` to write over free blocks that hold data, for
/// as long as the handle is open: the person has said that volume is being
/// reused, and what a loader read from those blocks is given up. Allowing it
/// for one partition does not allow it for another. `partition` as for
/// [`ade_image_free_blocks_holding_data`]; one that cannot be edited is
/// `ADE_REFUSED`.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_allow_overwriting_free_data(
    image: *mut AdeImage,
    partition: u32,
) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        if partition == ADE_WHOLE_IMAGE {
            if !i.inspection.partitions.is_empty() {
                return AdeResult::Refused;
            }
            i.free_data_allowed.insert(partition);
            if let Some(s) = i.session.as_mut() {
                s.allow_overwriting_free_data();
            }
            return AdeResult::Ok;
        }
        if let Err(e) = ensure_session(i) {
            return edit_code(&e);
        }
        let Some(session) = i.session.as_mut() else {
            return AdeResult::Internal;
        };
        match session.allow_overwriting_free_data_in(partition as usize) {
            Ok(()) => {
                i.free_data_allowed.insert(partition);
                AdeResult::Ok
            }
            Err(e) => edit_code(&e),
        }
    })
}

/// Open a group: every edit until the matching [`ade_edit_group_end`] undoes
/// and redoes as one step (IMP-014). Groups nest; only the outermost counts.
/// Undo and redo close any open group.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_group_begin(image: *mut AdeImage) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        i.group_depth = i.group_depth.saturating_add(1);
        if let Some(s) = i.session.as_mut() {
            s.begin_group();
        }
        AdeResult::Ok
    })
}

/// Close the group [`ade_edit_group_begin`] opened. [`AdeResult::NotFound`]
/// when none is open.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_group_end(image: *mut AdeImage) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        if i.group_depth == 0 {
            return AdeResult::NotFound;
        }
        i.group_depth = i.group_depth.saturating_sub(1);
        if let Some(s) = i.session.as_mut() {
            s.end_group();
        }
        AdeResult::Ok
    })
}

/// Whether the image has edits no save has captured.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_is_modified(image: *const AdeImage) -> bool {
    with_image(image, false, |i| {
        i.session
            .as_ref()
            .is_some_and(ade_core::edit::Session::is_dirty)
    })
}

/// Whether there is an edit to undo.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_can_undo(image: *const AdeImage) -> bool {
    with_image(image, false, |i| {
        i.session
            .as_ref()
            .is_some_and(ade_core::edit::Session::can_undo)
    })
}

/// Whether there is an undone edit to redo.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_can_redo(image: *const AdeImage) -> bool {
    with_image(image, false, |i| {
        i.session
            .as_ref()
            .is_some_and(ade_core::edit::Session::can_redo)
    })
}

/// Undo the last edit. [`AdeResult::NotFound`] when there is none.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_undo(image: *mut AdeImage) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        // Moving through history closes any open group, here and in the
        // session alike.
        i.group_depth = 0;
        if !i
            .session
            .as_mut()
            .is_some_and(ade_core::edit::Session::undo)
        {
            return AdeResult::NotFound;
        }
        refresh(i);
        AdeResult::Ok
    })
}

/// Redo the last undone edit. [`AdeResult::NotFound`] when there is none.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_edit_redo(image: *mut AdeImage) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        // Moving through history closes any open group, here and in the
        // session alike.
        i.group_depth = 0;
        if !i
            .session
            .as_mut()
            .is_some_and(ade_core::edit::Session::redo)
        {
            return AdeResult::NotFound;
        }
        refresh(i);
        AdeResult::Ok
    })
}

/// Save the edited image to a new file, `path` (D-018).
///
/// Never the file the image was opened from, and never a file that already
/// exists unless this handle saved it: [`AdeResult::Refused`] and
/// [`AdeResult::AlreadyExists`] respectively, with a message. The write is
/// atomic — a temporary file beside `path`, then a rename.
///
/// # Safety
/// `image` must be a live handle or null; `path` a NUL-terminated UTF-8 path
/// or null; `out_message` writable or null, freed with [`ade_string_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_save_as(
    image: *mut AdeImage,
    path: *const c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    if path.is_null() {
        return AdeResult::NullArgument;
    }
    // SAFETY: checked non-null; the caller promises NUL termination.
    let Ok(path) = (unsafe { CStr::from_ptr(path) }).to_str() else {
        return AdeResult::BadEncoding;
    };
    let path = PathBuf::from(path);
    with_image_mut(image, AdeResult::NullArgument, |i| {
        let Some(session) = i.session.as_mut() else {
            set_message(out_message, "there are no edits to save");
            return AdeResult::NotFound;
        };
        match session.save_as(&path) {
            Ok(()) => AdeResult::Ok,
            Err(e) => {
                set_message(out_message, &e.to_string());
                edit_code(&e)
            }
        }
    })
}

/// Save over the file the last [`ade_image_save_as`] made.
///
/// [`AdeResult::Refused`] before any Save As: the first save always names a
/// new file.
///
/// # Safety
/// As [`ade_image_save_as`], without `path`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_save(
    image: *mut AdeImage,
    out_message: *mut *mut c_char,
) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        let Some(session) = i.session.as_mut() else {
            set_message(out_message, "there are no edits to save");
            return AdeResult::NotFound;
        };
        match session.save() {
            Ok(()) => AdeResult::Ok,
            Err(e) => {
                set_message(out_message, &e.to_string());
                edit_code(&e)
            }
        }
    })
}

/// Save over the file the image was opened from, after the person has
/// confirmed it (D-020).
///
/// With `keep_backup`, the first such save on this handle first keeps the
/// file as it is on disk beside it as `<file>.orig` (`.orig-2` … if that is
/// taken); its path goes to `*out_backup`, to free with [`ade_string_free`],
/// and is left NULL when no backup was made. Without it — for a disk this
/// front end created — the file is simply replaced. Either way the write is
/// atomic. [`AdeResult::Refused`] with a message if the file changed on disk
/// after it was opened; [`AdeResult::NotFound`] when nothing was edited.
///
/// # Safety
/// `image` must be a live handle or null; `out_backup` and `out_message`
/// writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_save_over(
    image: *mut AdeImage,
    keep_backup: bool,
    out_backup: *mut *mut c_char,
    out_message: *mut *mut c_char,
) -> AdeResult {
    with_image_mut(image, AdeResult::NullArgument, |i| {
        let Some(session) = i.session.as_mut() else {
            set_message(out_message, "there are no edits to save");
            return AdeResult::NotFound;
        };
        match session.save_over_original(keep_backup) {
            Ok(backup) => {
                if let Some(path) = backup {
                    set_message(out_backup, &path.to_string_lossy());
                }
                AdeResult::Ok
            }
            Err(e) => {
                set_message(out_message, &e.to_string());
                edit_code(&e)
            }
        }
    })
}

/// Where [`ade_image_save`] would write: the last Save As destination, as a
/// NUL-terminated UTF-8 path to free with [`ade_string_free`]. Null before
/// any Save As.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_image_save_destination(image: *const AdeImage) -> *mut c_char {
    with_image(image, std::ptr::null_mut(), |i| {
        i.session
            .as_ref()
            .and_then(|s| s.destination())
            .and_then(|p| CString::new(p.to_string_lossy().into_owned()).ok())
            .map_or(std::ptr::null_mut(), CString::into_raw)
    })
}

// ---------------------------------------------------------------------------
// Disassembly (F-032)
// ---------------------------------------------------------------------------

/// What a listing line is.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeAsmKind {
    /// A section heading: a hunk, the boot code.
    Heading = 0,
    /// A label naming the next line's address.
    Label = 1,
    /// An instruction.
    Code = 2,
    /// Bytes shown as data.
    Data = 3,
    /// A remark about the listing.
    Note = 4,
}

/// One line of a listing. `text` borrows from the listing.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeAsmLine {
    /// What the line is.
    pub kind: AdeAsmKind,
    /// Whether `offset` and `length` say where the line's bytes are.
    pub has_offset: bool,
    /// Where the bytes start, counted from the start of the file — or of the
    /// image, for boot code.
    pub offset: u64,
    /// How many bytes the line stands for.
    pub length: u32,
    /// The line, columns included. UTF-8; in practice ASCII.
    pub text: AdeBytes,
    /// What the line does, in words, UTF-8; empty for a line with nothing to
    /// explain. Separate from `text` so a view can hide it.
    pub comment: AdeBytes,
}

/// A disassembly, or the reason there is none.
pub struct AdeDisasm {
    lines: Vec<ade_core::disasm::Line>,
    names: std::collections::BTreeMap<String, u64>,
    refusal: Vec<u8>,
}

impl AdeDisasm {
    fn from(result: Result<ade_core::disasm::Listing, ade_core::disasm::NotCode>) -> *mut Self {
        let handle = match result {
            Ok(listing) => Self {
                lines: listing.lines,
                names: listing.names,
                refusal: Vec::new(),
            },
            Err(why) => Self {
                lines: Vec::new(),
                names: std::collections::BTreeMap::new(),
                refusal: why.0.into_bytes(),
            },
        };
        Box::into_raw(Box::new(handle))
    }
}

/// Disassemble the file at `block`. With `raw` false only an AmigaDOS
/// executable is listed, and anything else comes back as a handle with no
/// lines and a reason; with `raw` true the file is decoded from its first
/// byte, headed as a guess.
///
/// Null if the image is null or the file cannot be read.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_open(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    raw: bool,
) -> *mut AdeDisasm {
    with_image(image, std::ptr::null_mut(), |image| {
        let bytes = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            Some(volume.read_file(&entry).ok()?.into_bytes())
        });
        let Some(bytes) = bytes else {
            return std::ptr::null_mut();
        };
        let mode = if raw {
            ade_core::disasm::Mode::Raw
        } else {
            ade_core::disasm::Mode::Auto
        };
        AdeDisasm::from(ade_core::disasm::file(&bytes, mode))
    })
}

/// Disassemble the image's boot code. A handle with no lines and a reason
/// when the image does not begin with an AmigaDOS bootblock.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_bootblock(image: *const AdeImage) -> *mut AdeDisasm {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return AdeDisasm::from(Err(ade_core::disasm::NotCode(
                "ADE could not read this image's blocks".to_owned(),
            )));
        };
        AdeDisasm::from(ade_core::disasm::bootblock(handle))
    })
}

/// A view beside the listing (D-021).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeAsmView {
    /// The functions the walks found.
    Functions = 0,
    /// Every place referred to, and what refers to it.
    References = 1,
    /// Who calls whom, as an indented tree.
    CallGraph = 2,
    /// The call graph for Graphviz.
    CallGraphDot = 3,
    /// Source that assembles back to the program; executables only.
    Source = 4,
    /// The strings outside the code, and what refers to each.
    Strings = 5,
    /// What the code reads, writes or takes the address of by name.
    Variables = 6,
}

impl AdeAsmView {
    const fn engine(self) -> ade_core::disasm::View {
        match self {
            Self::Functions => ade_core::disasm::View::Functions,
            Self::References => ade_core::disasm::View::References,
            Self::CallGraph => ade_core::disasm::View::CallGraph,
            Self::CallGraphDot => ade_core::disasm::View::CallGraphDot,
            Self::Source => ade_core::disasm::View::Source,
            Self::Strings => ade_core::disasm::View::Strings,
            Self::Variables => ade_core::disasm::View::Variables,
        }
    }
}

impl AdeDisasm {
    /// A view's text as lines: a remark where it starts with `;`, data
    /// otherwise, none of them standing for bytes.
    fn view(result: Result<Vec<String>, ade_core::disasm::NotCode>) -> *mut Self {
        let listing = result.map(|lines| ade_core::disasm::Listing {
            lines: lines
                .into_iter()
                .map(|text| ade_core::disasm::Line {
                    kind: if text.starts_with(';') {
                        ade_core::disasm::LineKind::Note
                    } else {
                        ade_core::disasm::LineKind::Data
                    },
                    offset: None,
                    length: 0,
                    text,
                    comment: None,
                    flow: ade_core::disasm::Flow::None,
                    targets: Vec::new(),
                })
                .collect(),
            truncated: false,
            names: std::collections::BTreeMap::new(),
        });
        Self::from(listing)
    }
}

/// A view of the file at `block`, as a listing handle whose lines are the
/// view's text. A handle with no lines and a reason for a file that is not an
/// executable. Null if the image is null or the file cannot be read.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_view(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    view: AdeAsmView,
) -> *mut AdeDisasm {
    with_image(image, std::ptr::null_mut(), |image| {
        let bytes = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            Some(volume.read_file(&entry).ok()?.into_bytes())
        });
        let Some(bytes) = bytes else {
            return std::ptr::null_mut();
        };
        AdeDisasm::view(ade_core::disasm::file_view(&bytes, view.engine()))
    })
}

/// A view of the image's boot code, as [`ade_disasm_view`] gives a file's.
/// [`AdeAsmView::Source`] is refused: boot code is not a program file.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_bootblock_view(
    image: *const AdeImage,
    view: AdeAsmView,
) -> *mut AdeDisasm {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return AdeDisasm::from(Err(ade_core::disasm::NotCode(
                "ADE could not read this image's blocks".to_owned(),
            )));
        };
        AdeDisasm::view(ade_core::disasm::bootblock_view(handle, view.engine()))
    })
}

/// What a run of a program is (D-021): see [`ade_disasm_segments`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeSegmentClass {
    /// Instructions a walk reached.
    Reached = 0,
    /// Bytes of a code hunk no walk reached.
    Unreached = 1,
    /// A string.
    Text = 2,
    /// A data hunk's other bytes.
    Data = 3,
    /// Zeroed memory: BSS, or memory past a hunk's file bytes.
    Bss = 4,
}

/// One run of a program's bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeSegment {
    /// The hunk; 0 for boot code.
    pub hunk: u32,
    /// Where in the hunk the run starts, as the program addresses it.
    pub start: u32,
    /// Its length in bytes.
    pub length: u32,
    /// What it is.
    pub class: AdeSegmentClass,
    /// Whether `offset` means anything: false for memory the file does not
    /// hold.
    pub has_offset: bool,
    /// Where its first byte is in the file, or the image for boot code — the
    /// offset a listing line carries.
    pub offset: u64,
}

/// A program's runs, or the reason there are none.
pub struct AdeSegments {
    runs: Vec<AdeSegment>,
    refusal: Vec<u8>,
}

impl AdeSegments {
    fn from(
        result: Result<Vec<ade_core::disasm::Segment>, ade_core::disasm::NotCode>,
    ) -> *mut Self {
        use ade_core::disasm::Class;
        let handle = match result {
            Ok(runs) => Self {
                runs: runs
                    .iter()
                    .map(|r| AdeSegment {
                        hunk: u32::try_from(r.hunk).unwrap_or(u32::MAX),
                        start: r.start,
                        length: r.length,
                        class: match r.class {
                            Class::Reached => AdeSegmentClass::Reached,
                            Class::Unreached => AdeSegmentClass::Unreached,
                            Class::Text => AdeSegmentClass::Text,
                            Class::Data => AdeSegmentClass::Data,
                            Class::Bss => AdeSegmentClass::Bss,
                        },
                        has_offset: r.offset.is_some(),
                        offset: r.offset.unwrap_or(0),
                    })
                    .collect(),
                refusal: Vec::new(),
            },
            Err(why) => Self {
                runs: Vec::new(),
                refusal: why.0.into_bytes(),
            },
        };
        Box::into_raw(Box::new(handle))
    }
}

/// The file at `block` as runs of reached code, unreached code, strings,
/// data and zeroed memory, for a bar beside its listing. A handle with no
/// runs and a reason for a file that is not an executable; null if the
/// image is null or the file cannot be read.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_segments(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut AdeSegments {
    with_image(image, std::ptr::null_mut(), |image| {
        let bytes = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            Some(volume.read_file(&entry).ok()?.into_bytes())
        });
        let Some(bytes) = bytes else {
            return std::ptr::null_mut();
        };
        AdeSegments::from(ade_core::disasm::file_segments(&bytes))
    })
}

/// The image's boot code as runs.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_bootblock_segments(image: *const AdeImage) -> *mut AdeSegments {
    with_image(image, std::ptr::null_mut(), |image| {
        let Some(handle) = image.image.as_ref() else {
            return AdeSegments::from(Err(ade_core::disasm::NotCode(
                "ADE could not read this image's blocks".to_owned(),
            )));
        };
        AdeSegments::from(ade_core::disasm::bootblock_segments(handle))
    })
}

/// Runs in the handle; zero when there is a reason instead.
///
/// # Safety
/// `segments` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_segments_count(segments: *const AdeSegments) -> usize {
    if segments.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(0, || unsafe { &*segments }.runs.len())
}

/// Copy run `index` into `*out`. [`AdeResult::NotFound`] past the end.
///
/// # Safety
/// `segments` must be a live handle or null; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_segments_get(
    segments: *const AdeSegments,
    index: usize,
    out: *mut AdeSegment,
) -> AdeResult {
    if segments.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let segments = unsafe { &*segments };
        let Some(run) = segments.runs.get(index) else {
            return AdeResult::NotFound;
        };
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe { *out = *run };
        AdeResult::Ok
    })
}

/// Why there are no runs, as UTF-8 borrowed from the handle; empty when
/// there are.
///
/// # Safety
/// `segments` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_segments_refusal(segments: *const AdeSegments) -> AdeBytes {
    if segments.is_null() {
        return AdeBytes::empty();
    }
    guard(AdeBytes::empty(), || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let segments = unsafe { &*segments };
        if segments.refusal.is_empty() {
            AdeBytes::empty()
        } else {
            AdeBytes::of(&segments.refusal)
        }
    })
}

/// Release the runs.
///
/// # Safety
/// `segments` must come from `ade_disasm_segments` or
/// `ade_disasm_bootblock_segments` and not have been freed, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_segments_free(segments: *mut AdeSegments) {
    if segments.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller's contract.
        drop(unsafe { Box::from_raw(segments) });
    });
}

/// The program a listing is of — the file at `block`, or the boot code for
/// block 0 — and the place a listing line's `offset` is in it.
fn program_place(
    image: &AdeImage,
    partition: u32,
    block: u32,
    offset: u64,
) -> Result<(Vec<u8>, bool, ade_core::disasm::Place), (AdeResult, String)> {
    if block == 0 {
        let Some(handle) = image.image.as_ref() else {
            return Err((
                AdeResult::Io,
                "ADE could not read this image's blocks".to_owned(),
            ));
        };
        let boot = handle.read_range(0, 1024);
        let place = ade_core::project::boot_place_at(offset).ok_or((
            AdeResult::NotFound,
            "that line is not in the boot code".to_owned(),
        ))?;
        return Ok((boot, true, place));
    }
    let bytes = with_volume(image, partition, |volume| {
        let entry = volume.entry_at(block).ok()?;
        Some(volume.read_file(&entry).ok()?.into_bytes())
    })
    .ok_or((AdeResult::Io, "the file could not be read".to_owned()))?;
    let place = ade_core::project::place_at(&bytes, offset).ok_or((
        AdeResult::NotFound,
        "that line is not in one of the program's hunks".to_owned(),
    ))?;
    Ok((bytes, false, place))
}

/// Name or comment on the place a listing line stands for (D-022).
fn change_place(
    image: *const AdeImage,
    (partition, block, offset): (u32, u32, u64),
    text: AdeBytes,
    comment: bool,
    out_message: *mut *mut c_char,
) -> AdeResult {
    // SAFETY: the caller's contract.
    let Some(text) = (unsafe { borrowed(text) }) else {
        return AdeResult::NullArgument;
    };
    with_image(image, AdeResult::NullArgument, |image| {
        let Ok(text) = std::str::from_utf8(text) else {
            set_message(out_message, "the text is not UTF-8");
            return AdeResult::BadEncoding;
        };
        let (program, boot, place) = match program_place(image, partition, block, offset) {
            Ok(found) => found,
            Err((code, why)) => {
                set_message(out_message, &why);
                return code;
            }
        };
        let given = (!text.is_empty()).then_some(text);
        let change = if comment {
            ade_core::project::Change::Comment(given)
        } else {
            ade_core::project::Change::Name(given)
        };
        match ade_core::project::change(&program, boot, place, change) {
            Ok(_) => AdeResult::Ok,
            Err(why) => {
                set_message(out_message, &why);
                AdeResult::Refused
            }
        }
    })
}

/// Name the place a listing line stands for: the line at `offset` of the
/// listing of the file at `block`, or of the boot code for block 0. An
/// empty name clears it. Kept in the user's projects folder, by program,
/// never in the image (D-022). [`AdeResult::Refused`] with the reason in
/// `*out_message` for a name the rules refuse.
///
/// # Safety
/// `image` must be a live handle or null; `name` must describe readable
/// bytes; `out_message` writable or null, freed with [`ade_string_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_project_set_name(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    offset: u64,
    name: AdeBytes,
    out_message: *mut *mut c_char,
) -> AdeResult {
    change_place(image, (partition, block, offset), name, false, out_message)
}

/// Comment on the place a listing line stands for, as
/// [`ade_project_set_name`] names it. An empty comment clears it.
///
/// # Safety
/// As [`ade_project_set_name`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_project_set_comment(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    offset: u64,
    comment: AdeBytes,
    out_message: *mut *mut c_char,
) -> AdeResult {
    change_place(
        image,
        (partition, block, offset),
        comment,
        true,
        out_message,
    )
}

/// One node of a drawn graph. `label` borrows from the graph.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeGraphNode {
    /// Whether `offset` and `end` mean anything: false for a library
    /// function, which has no bytes in the program.
    pub has_offset: bool,
    /// Its first byte, as listing lines carry offsets.
    pub offset: u64,
    /// Past its last byte; for a function, its first.
    pub end: u64,
    /// What it is: an `AdeGraphNodeKind`.
    pub kind: u32,
    /// Its layer, from 0 at the top.
    pub layer: u32,
    /// Its place in the layer, from 0 at the left.
    pub order: u32,
    /// What to call it.
    pub label: AdeBytes,
}

/// One edge of a drawn graph.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AdeGraphEdge {
    /// The node it leaves.
    pub from: u32,
    /// The node it reaches.
    pub to: u32,
    /// How: an `AdeGraphEdgeKind`.
    pub kind: u32,
    /// Whether it closes a loop, going back up the drawing.
    pub back: bool,
}

/// A graph laid out to draw, or why there is none.
pub struct AdeGraph {
    /// The label bytes each node's [`AdeBytes`] points into: never read,
    /// and must not be removed, as [`AdeListing::names`] explains.
    #[allow(dead_code, reason = "keeps the label buffers alive for `nodes`")]
    labels: Vec<Vec<u8>>,
    nodes: Vec<AdeGraphNode>,
    edges: Vec<AdeGraphEdge>,
    refusal: Vec<u8>,
}

impl AdeGraph {
    fn from(result: Result<ade_core::disasm::Drawn, ade_core::disasm::NotCode>) -> *mut Self {
        use ade_core::disasm::{EdgeKind, NodeKind};
        let handle = match result {
            Ok(drawn) => {
                let labels: Vec<Vec<u8>> = drawn
                    .graph
                    .nodes
                    .iter()
                    .map(|n| n.label.clone().into_bytes())
                    .collect();
                let nodes = drawn
                    .graph
                    .nodes
                    .iter()
                    .zip(&drawn.offsets)
                    .zip(&labels)
                    .map(|((n, at), label)| AdeGraphNode {
                        has_offset: at.is_some(),
                        offset: at.map_or(0, |(o, _)| o),
                        end: at.map_or(0, |(_, e)| e),
                        kind: match n.kind {
                            NodeKind::Block => 0,
                            NodeKind::Entry => 1,
                            NodeKind::Exit => 2,
                            NodeKind::Function => 3,
                            NodeKind::Library => 4,
                        },
                        layer: n.layer,
                        order: n.order,
                        label: AdeBytes::of(label),
                    })
                    .collect();
                let edges = drawn
                    .graph
                    .edges
                    .iter()
                    .map(|e| AdeGraphEdge {
                        from: u32::try_from(e.from).unwrap_or(u32::MAX),
                        to: u32::try_from(e.to).unwrap_or(u32::MAX),
                        kind: match e.kind {
                            EdgeKind::Taken => 0,
                            EdgeKind::NotTaken => 1,
                            EdgeKind::Jump => 2,
                            EdgeKind::Next => 3,
                            EdgeKind::Call => 4,
                        },
                        back: e.back,
                    })
                    .collect();
                Self {
                    labels,
                    nodes,
                    edges,
                    refusal: Vec::new(),
                }
            }
            Err(why) => Self {
                labels: Vec::new(),
                nodes: Vec::new(),
                edges: Vec::new(),
                refusal: why.0.into_bytes(),
            },
        };
        Box::into_raw(Box::new(handle))
    }
}

/// The program a graph is drawn from — the file at `block`, or the boot
/// code for block 0 — and a way to draw it.
fn graph_of(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    draw: impl Fn(Result<&[u8], &Image>) -> Result<ade_core::disasm::Drawn, ade_core::disasm::NotCode>,
) -> *mut AdeGraph {
    with_image(image, std::ptr::null_mut(), |image| {
        if block == 0 {
            let Some(handle) = image.image.as_ref() else {
                return AdeGraph::from(Err(ade_core::disasm::NotCode(
                    "ADE could not read this image's blocks".to_owned(),
                )));
            };
            return AdeGraph::from(draw(Err(handle)));
        }
        let bytes = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            Some(volume.read_file(&entry).ok()?.into_bytes())
        });
        let Some(bytes) = bytes else {
            return std::ptr::null_mut();
        };
        AdeGraph::from(draw(Ok(&bytes)))
    })
}

/// The control flow of the function the listing line at `offset` is in, laid
/// out to draw: of the file at `block`, or of the boot code for block 0. A
/// handle with no nodes and a reason for what is not code.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_flow_graph(
    image: *const AdeImage,
    partition: u32,
    block: u32,
    offset: u64,
) -> *mut AdeGraph {
    graph_of(image, partition, block, |program| match program {
        Ok(bytes) => ade_core::disasm::file_flow_graph(bytes, offset),
        Err(handle) => ade_core::disasm::bootblock_flow_graph(handle, offset),
    })
}

/// Who calls whom, laid out to draw, as [`ade_disasm_flow_graph`] chooses
/// the program.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_call_graph(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut AdeGraph {
    graph_of(image, partition, block, |program| match program {
        Ok(bytes) => ade_core::disasm::file_call_graph(bytes),
        Err(handle) => ade_core::disasm::bootblock_call_graph(handle),
    })
}

/// Nodes in the graph.
///
/// # Safety
/// `graph` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_graph_node_count(graph: *const AdeGraph) -> usize {
    if graph.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(0, || unsafe { &*graph }.nodes.len())
}

/// Copy node `index` into `*out`. [`AdeResult::NotFound`] past the end.
///
/// # Safety
/// `graph` must be a live handle or null; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_graph_node(
    graph: *const AdeGraph,
    index: usize,
    out: *mut AdeGraphNode,
) -> AdeResult {
    if graph.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let Some(node) = unsafe { &*graph }.nodes.get(index) else {
            return AdeResult::NotFound;
        };
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe { *out = *node };
        AdeResult::Ok
    })
}

/// Edges in the graph.
///
/// # Safety
/// `graph` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_graph_edge_count(graph: *const AdeGraph) -> usize {
    if graph.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(0, || unsafe { &*graph }.edges.len())
}

/// Copy edge `index` into `*out`. [`AdeResult::NotFound`] past the end.
///
/// # Safety
/// `graph` must be a live handle or null; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_graph_edge(
    graph: *const AdeGraph,
    index: usize,
    out: *mut AdeGraphEdge,
) -> AdeResult {
    if graph.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let Some(edge) = unsafe { &*graph }.edges.get(index) else {
            return AdeResult::NotFound;
        };
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe { *out = *edge };
        AdeResult::Ok
    })
}

/// Why there is no graph, UTF-8, borrowed; empty when there is one.
///
/// # Safety
/// `graph` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_graph_refusal(graph: *const AdeGraph) -> AdeBytes {
    if graph.is_null() {
        return AdeBytes::empty();
    }
    guard(AdeBytes::empty(), || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let graph = unsafe { &*graph };
        if graph.refusal.is_empty() {
            AdeBytes::empty()
        } else {
            AdeBytes::of(&graph.refusal)
        }
    })
}

/// Release a graph.
///
/// # Safety
/// `graph` must come from `ade_disasm_flow_graph` or
/// `ade_disasm_call_graph` and not have been freed, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_graph_free(graph: *mut AdeGraph) {
    if graph.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller's contract.
        drop(unsafe { Box::from_raw(graph) });
    });
}

/// Lines in the listing; zero when there is a reason instead.
///
/// # Safety
/// `listing` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_count(listing: *const AdeDisasm) -> usize {
    if listing.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(0, || unsafe { &*listing }.lines.len())
}

/// Copy line `index` into `*out`. [`AdeResult::NotFound`] past the end.
///
/// # Safety
/// `listing` must be a live handle or null; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_line(
    listing: *const AdeDisasm,
    index: usize,
    out: *mut AdeAsmLine,
) -> AdeResult {
    if listing.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let listing = unsafe { &*listing };
        let Some(line) = listing.lines.get(index) else {
            return AdeResult::NotFound;
        };
        let kind = match line.kind {
            ade_core::disasm::LineKind::Heading => AdeAsmKind::Heading,
            ade_core::disasm::LineKind::Label => AdeAsmKind::Label,
            ade_core::disasm::LineKind::Code => AdeAsmKind::Code,
            ade_core::disasm::LineKind::Data => AdeAsmKind::Data,
            ade_core::disasm::LineKind::Note => AdeAsmKind::Note,
        };
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe {
            *out = AdeAsmLine {
                kind,
                has_offset: line.offset.is_some(),
                offset: line.offset.unwrap_or(0),
                length: line.length,
                text: AdeBytes::of(line.text.as_bytes()),
                comment: line
                    .comment
                    .as_ref()
                    .map_or_else(AdeBytes::empty, |c| AdeBytes::of(c.as_bytes())),
            };
        }
        AdeResult::Ok
    })
}

/// Where control goes from a listing line, so a view can colour it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdeAsmFlow {
    /// On to the next line, or not an instruction.
    None = 0,
    /// A call into the program, or through a register.
    Call = 1,
    /// A return.
    Return = 2,
    /// `bra`, `jmp`: on, and not back.
    Jump = 3,
    /// A conditional branch, or `dbcc`.
    Branch = 4,
    /// Into the system's handlers: `trap`.
    Trap = 5,
    /// A call through a library base the walks proved.
    Library = 6,
}

/// Where control goes from line `index`; [`AdeAsmFlow::None`] past the end.
///
/// # Safety
/// `listing` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_line_flow(
    listing: *const AdeDisasm,
    index: usize,
) -> AdeAsmFlow {
    use ade_core::disasm::Flow;
    if listing.is_null() {
        return AdeAsmFlow::None;
    }
    guard(AdeAsmFlow::None, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let listing = unsafe { &*listing };
        match listing.lines.get(index).map(|l| l.flow) {
            Some(Flow::Call) => AdeAsmFlow::Call,
            Some(Flow::Return) => AdeAsmFlow::Return,
            Some(Flow::Jump) => AdeAsmFlow::Jump,
            Some(Flow::Branch) => AdeAsmFlow::Branch,
            Some(Flow::Trap) => AdeAsmFlow::Trap,
            Some(Flow::Library) => AdeAsmFlow::Library,
            Some(Flow::None) | None => AdeAsmFlow::None,
        }
    })
}

/// The offsets line `index` refers to — a branch's target, an address it
/// reads, a pointer it holds — as listing lines carry them. Writes up to
/// `capacity` into `out` and returns how many there are, so a caller can
/// ask again with room for all; 0 past the end.
///
/// # Safety
/// `listing` must be a live handle or null; `out` must have room for
/// `capacity` offsets, or be null with `capacity` 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_line_targets(
    listing: *const AdeDisasm,
    index: usize,
    out: *mut u64,
    capacity: usize,
) -> usize {
    if listing.is_null() {
        return 0;
    }
    guard(0, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let listing = unsafe { &*listing };
        let Some(line) = listing.lines.get(index) else {
            return 0;
        };
        if !out.is_null() {
            for (n, t) in line.targets.iter().take(capacity).enumerate() {
                // SAFETY: n < capacity, which the caller promises fits.
                unsafe { *out.add(n) = *t };
            }
        }
        line.targets.len()
    })
}

/// The offset of the place `name` names in the listing — a label, a
/// place written `h1_0042`, a symbol or the user's name — into
/// `*out_offset`. [`AdeResult::NotFound`] for a name it does not know.
///
/// # Safety
/// `listing` must be a live handle or null; `name` must describe readable
/// bytes; `out_offset` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_locate(
    listing: *const AdeDisasm,
    name: AdeBytes,
    out_offset: *mut u64,
) -> AdeResult {
    if listing.is_null() || out_offset.is_null() {
        return AdeResult::NullArgument;
    }
    // SAFETY: the caller's contract.
    let Some(name) = (unsafe { borrowed(name) }) else {
        return AdeResult::NullArgument;
    };
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let listing = unsafe { &*listing };
        let Ok(name) = std::str::from_utf8(name) else {
            return AdeResult::BadEncoding;
        };
        match listing.names.get(name.trim()) {
            Some(&at) => {
                // SAFETY: checked non-null; the caller promises it is writable.
                unsafe { *out_offset = at };
                AdeResult::Ok
            }
            None => AdeResult::NotFound,
        }
    })
}

/// Why there is no listing, as UTF-8 borrowed from the handle; empty when
/// there is one.
///
/// # Safety
/// `listing` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_refusal(listing: *const AdeDisasm) -> AdeBytes {
    if listing.is_null() {
        return AdeBytes::empty();
    }
    guard(AdeBytes::empty(), || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let listing = unsafe { &*listing };
        if listing.refusal.is_empty() {
            AdeBytes::empty()
        } else {
            AdeBytes::of(&listing.refusal)
        }
    })
}

/// Release a listing.
///
/// # Safety
/// `listing` must come from `ade_disasm_open` or `ade_disasm_bootblock` and
/// not have been freed, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_disasm_free(listing: *mut AdeDisasm) {
    if listing.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller's contract.
        drop(unsafe { Box::from_raw(listing) });
    });
}

/// One decoded field (F-033). The strings borrow from the handle.
#[repr(C)]
pub struct AdeDecodedField {
    /// The part it belongs to, UTF-8: "Screen", "Printer".
    pub group: AdeBytes,
    /// What it is, UTF-8.
    pub label: AdeBytes,
    /// What it is set to, in words, UTF-8.
    pub value: AdeBytes,
    /// The colour the field names as `0xRRGGBB`, or -1 for none.
    pub colour: i32,
}

/// A decoded file, or the reason there is none.
pub struct AdeDecoded {
    title: Vec<u8>,
    fields: Vec<ade_core::decode::Field>,
    picture: Option<ade_core::decode::Picture>,
    refusal: Vec<u8>,
    /// What can be played of it.
    sounds: Vec<ade_core::decode::Sound>,
    /// A module's bytes and how long its song plays, if it is one.
    song: Option<(Vec<u8>, f64)>,
}

/// Decode the file at `block` (F-033): what it says, in words. A file ADE
/// does not recognise gives a handle with no fields and a reason.
///
/// Null if the image is null or the file cannot be read.
///
/// # Safety
/// `image` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_open(
    image: *const AdeImage,
    partition: u32,
    block: u32,
) -> *mut AdeDecoded {
    with_image(image, std::ptr::null_mut(), |image| {
        let file = with_volume(image, partition, |volume| {
            let entry = volume.entry_at(block).ok()?;
            let bytes = volume.read_file(&entry).ok()?.into_bytes();
            Some((entry.name, bytes))
        });
        let Some((name, bytes)) = file else {
            return std::ptr::null_mut();
        };
        let sounds = ade_core::decode::sounds(&bytes);
        let song = ade_core::decode::song_seconds(&bytes).map(|s| (bytes.clone(), s));
        let handle = match ade_core::decode::file(&name, &bytes) {
            Ok(d) => AdeDecoded {
                title: d.title.into_bytes(),
                fields: d.fields,
                picture: d.picture,
                refusal: Vec::new(),
                sounds,
                song,
            },
            Err(why) => AdeDecoded {
                title: Vec::new(),
                fields: Vec::new(),
                picture: None,
                refusal: why.0.into_bytes(),
                sounds,
                song,
            },
        };
        Box::into_raw(Box::new(handle))
    })
}

/// What the file is, UTF-8, borrowed; empty when it was not decoded.
///
/// # Safety
/// `decoded` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_title(decoded: *const AdeDecoded) -> AdeBytes {
    if decoded.is_null() {
        return AdeBytes::empty();
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(AdeBytes::empty(), || {
        AdeBytes::of(&unsafe { &*decoded }.title)
    })
}

/// Why the file was not decoded, UTF-8, borrowed; empty when it was.
///
/// # Safety
/// `decoded` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_refusal(decoded: *const AdeDecoded) -> AdeBytes {
    if decoded.is_null() {
        return AdeBytes::empty();
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(AdeBytes::empty(), || {
        AdeBytes::of(&unsafe { &*decoded }.refusal)
    })
}

/// Fields in the decoded file; zero when there is a reason instead.
///
/// # Safety
/// `decoded` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_count(decoded: *const AdeDecoded) -> usize {
    if decoded.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises a live handle.
    guard(0, || unsafe { &*decoded }.fields.len())
}

/// Copy field `index` into `*out`. [`AdeResult::NotFound`] past the end.
///
/// # Safety
/// `decoded` must be a live handle or null; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_field(
    decoded: *const AdeDecoded,
    index: usize,
    out: *mut AdeDecodedField,
) -> AdeResult {
    if decoded.is_null() || out.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let decoded = unsafe { &*decoded };
        let Some(field) = decoded.fields.get(index) else {
            return AdeResult::NotFound;
        };
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe {
            *out = AdeDecodedField {
                group: AdeBytes::of(field.group.as_bytes()),
                label: AdeBytes::of(field.label.as_bytes()),
                value: AdeBytes::of(field.value.as_bytes()),
                colour: field
                    .colour
                    .and_then(|c| i32::try_from(c & 0x00FF_FFFF).ok())
                    .unwrap_or(-1),
            };
        }
        AdeResult::Ok
    })
}

/// The picture the file holds: its size through `width` and `height`, and its
/// pixels as `width * height` `0xAARRGGBB` values borrowed from the handle.
/// Null, with both sizes 0, when it holds none.
///
/// # Safety
/// `decoded` must be a live handle or null; `width` and `height` writable or
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_picture(
    decoded: *const AdeDecoded,
    width: *mut u32,
    height: *mut u32,
) -> *const u32 {
    let set = |w: u32, h: u32| {
        // SAFETY: each checked non-null; the caller promises they are writable.
        unsafe {
            if !width.is_null() {
                *width = w;
            }
            if !height.is_null() {
                *height = h;
            }
        }
    };
    set(0, 0);
    if decoded.is_null() {
        return std::ptr::null();
    }
    guard(std::ptr::null(), || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let decoded = unsafe { &*decoded };
        let Some(p) = &decoded.picture else {
            return std::ptr::null();
        };
        let (Ok(w), Ok(h)) = (u32::try_from(p.width), u32::try_from(p.height)) else {
            return std::ptr::null();
        };
        set(w, h);
        p.argb.as_ptr()
    })
}

/// What the picture shows, UTF-8, borrowed; empty when there is none.
///
/// # Safety
/// `decoded` must be a live handle or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_picture_caption(decoded: *const AdeDecoded) -> AdeBytes {
    if decoded.is_null() {
        return AdeBytes::empty();
    }
    guard(AdeBytes::empty(), || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let decoded = unsafe { &*decoded };
        decoded
            .picture
            .as_ref()
            .map_or_else(AdeBytes::empty, |p| AdeBytes::of(p.caption.as_bytes()))
    })
}

/// The shape of the picture's pixels as the Amiga showed them, width to
/// height: 1 × 1 square, 1 × 2 twice as tall (a Workbench icon), 2 × 1 twice
/// as wide (a low-resolution interlaced picture). [`AdeResult::NotFound`],
/// with both 0, when there is no picture.
///
/// # Safety
/// `decoded` must be a live handle or null; `width` and `height` writable or
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_picture_pixel_shape(
    decoded: *const AdeDecoded,
    width: *mut u32,
    height: *mut u32,
) -> AdeResult {
    let set = |w: u32, h: u32| {
        // SAFETY: each checked non-null; the caller promises they are writable.
        unsafe {
            if !width.is_null() {
                *width = w;
            }
            if !height.is_null() {
                *height = h;
            }
        }
    };
    set(0, 0);
    if decoded.is_null() {
        return AdeResult::NullArgument;
    }
    guard(AdeResult::Internal, || {
        // SAFETY: checked non-null; the caller promises a live handle.
        let decoded = unsafe { &*decoded };
        let Some(p) = &decoded.picture else {
            return AdeResult::NotFound;
        };
        set(u32::from(p.pixel_shape.0), u32::from(p.pixel_shape.1));
        AdeResult::Ok
    })
}

/// Release a decoded file.
///
/// # Safety
/// `decoded` must come from `ade_decoded_open` and not have been freed, or be
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ade_decoded_free(decoded: *mut AdeDecoded) {
    if decoded.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: checked non-null; the caller's contract.
        drop(unsafe { Box::from_raw(decoded) });
    });
}
