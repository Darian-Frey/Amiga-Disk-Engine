//! Creating a blank AmigaDOS volume (F-019).
//!
//! # The first write path, and why it is allowed to be
//!
//! D-004 defers writing until "every write path ships only after its read path
//! is proven on fixtures". That condition is met for OFS and FFS — 4,652
//! corpus images read, 99.36% byte-identical agreement with ADFlib over 3,900
//! extracted files — and D-004's own consequence line puts write "from Phase
//! 4/5", which is where the project is.
//!
//! It is also the safest write there is. Formatting produces a **new** image;
//! it does not touch an existing one, which is the irreversible damage D-004
//! is actually about. Adding a file to a disk somebody already owns is a
//! different feature with a different risk, and is not this.
//!
//! # Written from SPEC, deliberately not from the fixture generator
//!
//! `ade-fixtures` already builds volumes, and reusing it here would have been
//! quicker. It would also have destroyed what makes it useful: D-010 keeps the
//! generator dependent on nothing so that a misreading in a layer crate cannot
//! cancel out against it. If this module were derived from the generator, the
//! two would share every mistake.
//!
//! So this is written from SPEC §Rootblock, §Bitmap and §Bootblock — the
//! primary-source documents — and validated three ways: ADE reads back what it
//! wrote, ADFlib reads it (D-002's oracle), and the fixture generator's
//! equivalent volume must agree with it structurally. Three independent
//! statements of one format.
//!
//! # What a blank disk is not
//!
//! It is not bootable. AmigaDOS's own `format` leaves the boot code zeroed
//! unless `install` is run afterwards, and ADE will not write boot code it
//! would then refuse to execute or interpret (AV-002). Only the dostype is
//! written; the 1,020 bytes after it are zeros.
//!
//! **No checksum, because a checksum is what makes a disk bootable** (BUG-023).
//! Kickstart boots any disk whose dostype and boot checksum agree, and jumps
//! to offset 12; over zeros, that runs until it meets an illegal instruction
//! and resets, then boots the same disk again. Workbench 3.1's `Format`,
//! run in FS-UAE, writes `DOS\1` and nothing else into block 0 — checksum 0,
//! rootblock pointer 0 — and so does this. (Block 1 it leaves holding the
//! fill a full format writes into every block, BUG-024; here it is zeros.)

use ade_block::{Geometry, checksum};
use ade_endian::put_u32;
use std::collections::BTreeMap;

use crate::dostype::Dostype;

/// The volume name a disk gets when the caller does not choose one.
pub const DEFAULT_NAME: &str = "Empty";

/// The longest volume name AmigaDOS stores — 30 bytes, per SPEC §Rootblock.
pub const MAX_NAME: usize = 30;

/// Why a volume could not be formatted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// The name is longer than the 30 bytes the rootblock holds.
    NameTooLong {
        /// How long it was.
        len: usize,
    },
    /// The name holds a byte AmigaDOS does not allow in one.
    NameInvalid {
        /// The offending byte.
        byte: u8,
    },
    /// The name holds a character Latin-1 has no byte for, so it cannot be
    /// in an Amiga name at all.
    NameNotLatin1 {
        /// The offending character.
        ch: char,
    },
    /// The geometry describes a volume too small to hold a filesystem.
    TooSmall {
        /// Blocks the geometry offers.
        blocks: u64,
    },
    /// The volume is larger than FFS can address.
    ///
    /// FFS and OFS address a volume in 32-bit byte offsets, so 4 GB is the
    /// end (C-002); the 64-bit extensions (TD64, NSD) are how a handler talks
    /// to a device, and whether they mean anything for an image file is an
    /// open question, not something to write around.
    TooLarge {
        /// Blocks the geometry offers.
        blocks: u64,
    },
}

impl core::fmt::Display for FormatError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NameTooLong { len } => {
                write!(f, "volume name is {len} bytes; AmigaDOS holds {MAX_NAME}")
            }
            Self::NameInvalid { byte } => {
                write!(
                    f,
                    "volume name contains a byte AmigaDOS forbids: {byte:#04x}"
                )
            }
            Self::NameNotLatin1 { ch } => write!(
                f,
                "volume name contains {ch:?}, which has no Latin-1 byte, so it cannot be in an \
                 Amiga name"
            ),
            Self::TooSmall { blocks } => {
                write!(f, "a volume needs more than {blocks} blocks")
            }
            Self::TooLarge { blocks } => write!(
                f,
                "{blocks} blocks is past the 4 GB an AmigaDOS volume can address (C-002)"
            ),
        }
    }
}

impl core::error::Error for FormatError {}

/// When a volume was created, as AmigaDOS counts time.
///
/// Taken from the caller rather than the clock, so formatting is
/// deterministic: two runs with the same arguments produce the same bytes,
/// which is what makes the result testable at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp {
    /// Days since 1978-01-01.
    pub days: u32,
    /// Minutes past midnight, below 1440.
    pub mins: u32,
    /// Ticks at 1/50 s past the minute, below 3000.
    pub ticks: u32,
}

/// Build a blank volume of `geometry`, returning the whole image.
///
/// `name` is stored in Latin-1, the character set an Amiga name is in.
///
/// # Errors
/// [`FormatError`] if the name will not fit or is not a legal AmigaDOS volume
/// name, or the geometry is too small to hold a rootblock and a bitmap.
pub fn blank(
    geometry: Geometry,
    dostype: Dostype,
    name: &str,
    created: Stamp,
) -> Result<Vec<u8>, FormatError> {
    // Latin-1, a character a byte, as AmigaDOS stores a name. Its UTF-8
    // bytes were stored until BUG-017: `Größe` became seven bytes an Amiga
    // shows as `GrÃ¶Ã\x9fe`.
    let latin1: Vec<u8> = name
        .chars()
        .map(|ch| u8::try_from(u32::from(ch)).map_err(|_| FormatError::NameNotLatin1 { ch }))
        .collect::<Result<_, _>>()?;
    blank_named(geometry, dostype, &latin1, created)
}

/// [`blank`], with the volume name given as the bytes to store: Latin-1, as
/// AmigaDOS stores it. What reformatting a disk under its own name needs,
/// since that name came off the disk as bytes.
///
/// # Errors
/// As [`blank`].
pub fn blank_named(
    geometry: Geometry,
    dostype: Dostype,
    name: &[u8],
    created: Stamp,
) -> Result<Vec<u8>, FormatError> {
    let mut image = vec![0u8; usize::try_from(geometry.total_bytes()).unwrap_or(0)];
    blank_into(&mut image, geometry, dostype, name, created)?;
    Ok(image)
}

/// [`blank_named`], formatting `image` in place rather than allocating one:
/// a partition of a larger disk, without a second copy of it.
///
/// `image` must be exactly `geometry`'s size and **all zeros**: the blocks a
/// quick format writes are written, and every other block is left as it is,
/// which on a new disk is what a blank volume holds. Nothing is written when
/// the format is refused.
///
/// # Errors
/// As [`blank`], and [`FormatError::TooSmall`] for an `image` that is not
/// `geometry`'s size.
pub fn blank_into(
    image: &mut [u8],
    geometry: Geometry,
    dostype: Dostype,
    name: &[u8],
    created: Stamp,
) -> Result<(), FormatError> {
    if u64::try_from(image.len()).ok() != Some(geometry.total_bytes()) {
        return Err(FormatError::TooSmall {
            blocks: geometry.total_blocks(),
        });
    }
    format_with(&mut Whole(image), geometry, dostype, name, created)
}

/// The blocks a quick format writes, and what goes in each — every reserved
/// block (zeros but the dostype, as a fresh format leaves the boot area), the
/// rootblock, the bitmap and its `bm_ext` chain, and on a dircache volume
/// the root's empty cache — without the rest of the volume (IMP-027). Laid
/// over zeros, they are exactly [`blank_named`]; laid over an existing
/// volume, they are a quick format of it.
///
/// # Errors
/// As [`blank`].
pub fn blank_blocks(
    geometry: Geometry,
    dostype: Dostype,
    name: &[u8],
    created: Stamp,
) -> Result<BTreeMap<u64, Vec<u8>>, FormatError> {
    let bsize = geometry.block_size() as usize;
    let mut blocks: BTreeMap<u64, Vec<u8>> = (0..u64::from(geometry.reserved()))
        .map(|b| (b, vec![0u8; bsize]))
        .collect();
    format_with(&mut blocks, geometry, dostype, name, created)?;
    Ok(blocks)
}

/// Where a format writes: a whole volume, or only the blocks it writes.
trait Sink {
    /// Block `b`, `bsize` bytes, to write into — zeros where nothing has
    /// been written — or `None` past the end.
    fn block(&mut self, b: u64, bsize: usize) -> Option<&mut [u8]>;
}

/// A whole volume's bytes.
struct Whole<'a>(&'a mut [u8]);

impl Sink for Whole<'_> {
    fn block(&mut self, b: u64, bsize: usize) -> Option<&mut [u8]> {
        let at = usize::try_from(b).ok()?.checked_mul(bsize)?;
        self.0.get_mut(at..at.checked_add(bsize)?)
    }
}

impl Sink for BTreeMap<u64, Vec<u8>> {
    fn block(&mut self, b: u64, bsize: usize) -> Option<&mut [u8]> {
        Some(
            self.entry(b)
                .or_insert_with(|| vec![0u8; bsize])
                .as_mut_slice(),
        )
    }
}

/// The quick format itself, into `sink`.
fn format_with(
    sink: &mut impl Sink,
    geometry: Geometry,
    dostype: Dostype,
    name: &[u8],
    created: Stamp,
) -> Result<(), FormatError> {
    check_name(name)?;
    let block_size = geometry.block_size() as usize;
    let total = geometry.total_blocks();
    let root = geometry.root_block().0;

    // How many bitmap blocks the volume needs. One 512-byte block carries a
    // checksum and then 127 longs, so it maps `(512/4 - 1) * 32 = 4064`
    // blocks — a floppy fits in one, and an 8 MB hardfile needs five. Writing
    // exactly one regardless is BUG-006, which panicked above about 2 MB.
    let mapped = total.saturating_sub(u64::from(geometry.reserved()));
    let per_block = bits_per_bitmap_block(geometry.block_size());
    let pages = mapped.div_ceil(per_block.max(1));

    if geometry.total_bytes() > MAX_VOLUME_BYTES {
        return Err(FormatError::TooLarge { blocks: total });
    }

    // On a dircache volume the root has a cache chain from the start, empty
    // but present, at the block after it — where AmigaDOS's `Format
    // DIRCACHE` puts it, and AmigaDOS's filesystem crashes writing into a
    // directory that has none (BUG-025). The bitmap follows, which is where
    // every real disk puts it and where a reader looking will find it first.
    let cache = dostype.has_dircache().then(|| root.saturating_add(1));
    let bitmap = root
        .saturating_add(1)
        .saturating_add(u64::from(cache.is_some()));
    let layout = lay_out_bitmap(bitmap, pages, geometry.block_size());
    if total <= layout.end {
        return Err(FormatError::TooSmall { blocks: total });
    }

    write_bootblock(sink, geometry, dostype);
    let in_rootblock = layout
        .pages
        .get(..layout.pages.len().min(BM_PAGES))
        .unwrap_or(&[]);
    let first_extension = layout.extensions.first().map(|(block, _)| *block);
    write_rootblock(
        sink,
        geometry,
        name,
        created,
        root,
        (in_rootblock, first_extension),
        cache,
    );
    if let Some(cache) = cache {
        write_empty_cache(sink, geometry, cache, root);
    }
    write_extensions(sink, geometry, &layout.extensions);
    let mut also_used: Vec<u64> = layout.extensions.iter().map(|(block, _)| *block).collect();
    also_used.extend(cache);
    write_bitmap(sink, geometry, root, &layout.pages, &also_used);
    let _ = block_size;
    Ok(())
}

/// Bitmap pointers the rootblock itself can hold. Past this a `bm_ext` chain
/// is needed, which is a hard disk above roughly 50 MB.
const BM_PAGES: usize = 25;

/// The most an AmigaDOS volume can hold: 32-bit byte offsets (C-002).
const MAX_VOLUME_BYTES: u64 = 1 << 32;

/// Where a volume's bitmap blocks go, and its `bm_ext` chain.
struct BitmapLayout {
    /// Every bitmap block, in map order.
    pages: Vec<u64>,
    /// Each extension block, with the bitmap blocks it lists.
    extensions: Vec<(u64, Vec<u64>)>,
    /// The first block after all of them.
    end: u64,
}

/// Lay out `pages` bitmap blocks from `start`, as AmigaDOS's `Format` does —
/// measured in FS-UAE on 100 MB and 500 MB hardfiles: the first 25 straight
/// after the rootblock (or its cache), each extension block directly before
/// the bitmap blocks it lists, up to `BSIZE/4 - 1` of them, the next
/// extension after those. On 500 MB that is root 512000, pages
/// 512001–512025, extension 512026 listing 512027–512153, extension 512154
/// listing 512155–512254.
fn lay_out_bitmap(start: u64, pages: u64, block_size: u32) -> BitmapLayout {
    let per_extension = (u64::from(block_size) / 4).saturating_sub(1).max(1);
    let direct = pages.min(BM_PAGES as u64);
    let mut next = start;
    let mut layout = BitmapLayout {
        pages: Vec::new(),
        extensions: Vec::new(),
        end: start,
    };
    for _ in 0..direct {
        layout.pages.push(next);
        next = next.saturating_add(1);
    }
    let mut remaining = pages.saturating_sub(direct);
    while remaining > 0 {
        let extension = next;
        next = next.saturating_add(1);
        let listed = remaining.min(per_extension);
        let these: Vec<u64> = (0..listed).map(|i| next.saturating_add(i)).collect();
        next = next.saturating_add(listed);
        layout.pages.extend(&these);
        layout.extensions.push((extension, these));
        remaining = remaining.saturating_sub(listed);
    }
    layout.end = next;
    layout
}

/// Each `bm_ext` block: the bitmap blocks it lists, then the next extension
/// in its last long (0 for the last). It carries no checksum (SPEC §Bitmap).
fn write_extensions(sink: &mut impl Sink, geometry: Geometry, extensions: &[(u64, Vec<u64>)]) {
    let bsize = geometry.block_size() as usize;
    for (i, (block, listed)) in extensions.iter().enumerate() {
        let next = extensions.get(i.saturating_add(1)).map_or(0, |(b, _)| *b);
        let Some(raw) = sink.block(*block, bsize) else {
            return;
        };
        for (slot, page) in listed.iter().enumerate() {
            let _ = put_u32(
                raw,
                slot.saturating_mul(4),
                u32::try_from(*page).unwrap_or(0),
            );
        }
        let _ = put_u32(
            raw,
            bsize.saturating_sub(4),
            u32::try_from(next).unwrap_or(0),
        );
    }
}

/// How many blocks one bitmap block can map.
///
/// A bitmap block spends its first long on a checksum and maps 32 blocks per
/// long after that.
const fn bits_per_bitmap_block(block_size: u32) -> u64 {
    ((block_size as u64 / 4).saturating_sub(1)).saturating_mul(32)
}

/// A volume name AmigaDOS would accept.
///
/// The forbidden bytes are the two path separators and the control range:
/// AmigaDOS parses `:` as the device terminator and `/` as the directory
/// separator, so a name holding either cannot be typed at a prompt.
fn check_name(name: &[u8]) -> Result<(), FormatError> {
    let bytes = name;
    if bytes.len() > MAX_NAME {
        return Err(FormatError::NameTooLong { len: bytes.len() });
    }
    for &byte in bytes {
        if byte == b':' || byte == b'/' || byte < 0x20 {
            return Err(FormatError::NameInvalid { byte });
        }
    }
    Ok(())
}

/// Whether a block holds exactly the fill a full AmigaDOS `Format` writes into
/// every block before laying the filesystem over it (BUG-024).
///
/// Such a block has never been written since the disk was formatted, so it
/// is empty in the sense that matters — nothing a loader or a person put
/// there — although it is not zeros. Read off Workbench 3.1's `Format` in
/// FS-UAE (D-023) and agreeing with every corpus disk that carries it (SPEC
/// §What a full format leaves): 64 pairs of equal longs, each `D`, `O` with
/// 0, `0x10`, `0x20` or `0x30` added, `S` with 0, 4 or 8 added, and a counter
/// that starts at 1 or 129 and rises by two from one pair to the next. Every
/// byte is constrained, so a block of real data does not match by accident.
#[must_use]
pub fn is_format_fill(block: &[u8]) -> bool {
    // Measured on 512-byte blocks only; a larger block's fill is unknown.
    if block.len() != 512 {
        return false;
    }
    let Some(&[d, o, s, start]) = block.first_chunk::<4>() else {
        return false;
    };
    if d != b'D'
        || o & 0xCF != b'O'
        || !matches!(s, 0x53 | 0x57 | 0x5B)
        || !matches!(start, 1 | 129)
    {
        return false;
    }
    let mut counter = start;
    block.chunks_exact(8).all(|pair| {
        let ok = pair == [d, o, s, counter, d, o, s, counter];
        counter = counter.wrapping_add(2);
        ok
    })
}

/// Blocks 0–1: the dostype, and nothing else — as AmigaDOS's `Format` writes
/// them. Not the checksum, which would make the disk bootable (BUG-023), and
/// not the rootblock pointer, which `Format` leaves zero and readers must not
/// trust anyway (C-007).
fn write_bootblock(sink: &mut impl Sink, geometry: Geometry, dostype: Dostype) {
    if let Some(block) = sink.block(0, geometry.block_size() as usize) {
        let _ = put_u32(block, 0, dostype.raw());
    }
}

/// The rootblock, per SPEC §Rootblock.
fn write_rootblock(
    sink: &mut impl Sink,
    geometry: Geometry,
    name: &[u8],
    created: Stamp,
    root: u64,
    (bitmap, extension): (&[u64], Option<u64>),
    cache: Option<u64>,
) {
    let bsize = geometry.block_size() as usize;
    let Some(block) = sink.block(root, bsize) else {
        return;
    };

    let _ = put_u32(block, 0x00, 2); // T_HEADER
    // ht_size is BSIZE/4 - 56, which is 72 for a 512-byte block.
    let ht_size = (geometry.block_size() / 4).saturating_sub(56);
    let _ = put_u32(block, 0x0c, ht_size);
    // The hash table is left as zeros: an empty directory has no entries, and
    // zero is "no entry" rather than a block number.

    let end = bsize;
    let _ = put_u32(block, end.saturating_sub(200), u32::MAX); // bm_flag = -1
    // Every bitmap block, not just the first: `bm_pages` is an array of 25,
    // and a volume that names one of its five bitmap blocks describes an
    // eighth of its own free space. Past 25, the rest are in the `bm_ext`
    // chain, whose first block the rootblock names.
    if let Some(extension) = extension {
        let _ = put_u32(
            block,
            end.saturating_sub(96),
            u32::try_from(extension).unwrap_or(0),
        );
    }
    for (index, block_number) in bitmap.iter().enumerate() {
        let offset = end
            .saturating_sub(196)
            .saturating_add(index.saturating_mul(4));
        let _ = put_u32(block, offset, u32::try_from(*block_number).unwrap_or(0));
    }

    // All three datestamps are the format date on a fresh disk: nothing has
    // changed since it was made, because nothing has happened to it.
    for offset in [92usize, 40, 28] {
        let base = end.saturating_sub(offset);
        let _ = put_u32(block, base, created.days);
        let _ = put_u32(block, base.saturating_add(4), created.mins);
        let _ = put_u32(block, base.saturating_add(8), created.ticks);
    }

    let bytes = name;
    // A byte at a time: `ade-endian` writes multi-byte integers, and a name
    // is neither an integer nor byte-order-dependent.
    if let Some(slot) = block.get_mut(end.saturating_sub(80)) {
        *slot = u8::try_from(bytes.len()).unwrap_or(0);
    }
    for (i, byte) in bytes.iter().take(MAX_NAME).enumerate() {
        if let Some(slot) = block.get_mut(end.saturating_sub(79).saturating_add(i)) {
            *slot = *byte;
        }
    }

    // `extension`: the root's cache chain, on a dircache volume. On any
    // other, Workbench 3.1's `Format` names the first bitmap page here —
    // measured in FS-UAE on OFS and FFS floppies (881) and on a 1 KB-block
    // FFS partition (4097) — so ADE does too (BUG-031). Nothing reads it
    // there, but a disk ADE formats should not be told from one `Format` made.
    if let Some(first) = cache.or_else(|| bitmap.first().copied()) {
        let _ = put_u32(
            block,
            end.saturating_sub(8),
            u32::try_from(first).unwrap_or(0),
        );
    }
    let _ = put_u32(block, end.saturating_sub(4), 1); // ST_ROOT
    if let Some(sum) = checksum::normal_at(block, 0x14) {
        let _ = put_u32(block, 0x14, sum);
    }
}

/// An empty dircache block for the directory at `owner`, as `Format
/// DIRCACHE` writes the root's: type 33, its own number, its parent, no
/// records, no next block, sealed (SPEC §Directory cache blocks).
fn write_empty_cache(sink: &mut impl Sink, geometry: Geometry, block: u64, owner: u64) {
    let bsize = geometry.block_size() as usize;
    let Some(raw) = sink.block(block, bsize) else {
        return;
    };
    let _ = put_u32(raw, 0x00, crate::dircache::T_DIRCACHE);
    let _ = put_u32(raw, 0x04, u32::try_from(block).unwrap_or(0));
    let _ = put_u32(raw, 0x08, u32::try_from(owner).unwrap_or(0));
    if let Some(sum) = checksum::normal_at(raw, 0x14) {
        let _ = put_u32(raw, 0x14, sum);
    }
}

/// The bitmap, per SPEC §Bitmap.
///
/// **A set bit means the block is free.** That is the opposite of the usual
/// convention and the single easiest thing to get backwards here: inverted, a
/// fresh disk would report itself completely full and every write to it would
/// fail for want of space.
fn write_bitmap(
    sink: &mut impl Sink,
    geometry: Geometry,
    root: u64,
    bitmap: &[u64],
    also_used: &[u64],
) {
    let bsize = geometry.block_size() as usize;
    let reserved = u64::from(geometry.reserved());
    // Looked up once per block, so a set: a 4 GB volume has 8 million blocks
    // and over two thousand bitmap blocks.
    let occupied: std::collections::HashSet<u64> = bitmap
        .iter()
        .chain(also_used)
        .copied()
        .chain(core::iter::once(root))
        .collect();
    let mapped = geometry.total_blocks().saturating_sub(reserved);
    let per_block = bits_per_bitmap_block(geometry.block_size());

    for (page, block_number) in bitmap.iter().enumerate() {
        let Some(block) = sink.block(*block_number, bsize) else {
            return;
        };

        // The map begins at the first block after the reserved area, so bit 0
        // of page 0 is block `reserved`, not block 0 — and bit 0 of page 1 is
        // 4064 blocks after that.
        let first = (page as u64).saturating_mul(per_block);
        for bit in 0..per_block {
            let index = first.saturating_add(bit);
            if index >= mapped {
                break;
            }
            let block_index = index.saturating_add(reserved);
            // Everything is free except the blocks this filesystem occupies:
            // the rootblock, every bitmap block, every `bm_ext` block, and on
            // a dircache volume the root's cache.
            if occupied.contains(&block_index) {
                continue;
            }
            let long = usize::try_from(bit / 32).unwrap_or(0);
            let offset = 4usize.saturating_add(long.saturating_mul(4));
            let Ok(current) = ade_endian::u32_at(block, offset) else {
                break;
            };
            let _ = put_u32(block, offset, current | (1u32 << (bit % 32)));
        }

        // The bitmap block is the one exception to block layout: its checksum
        // sits at offset 0, where every other block keeps it at 20 (BUG-004).
        if let Some(sum) = checksum::normal_at(block, 0x00) {
            let _ = put_u32(block, 0x00, sum);
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, reason = "tests build their own buffers")]
mod tests {
    use super::is_format_fill;

    /// The fill as `Format` writes it, from its parts.
    fn fill(prefix: [u8; 3], start: u8) -> Vec<u8> {
        let mut block = Vec::with_capacity(512);
        let mut counter = start;
        for _ in 0..64 {
            for _ in 0..2 {
                block.extend_from_slice(&prefix);
                block.push(counter);
            }
            counter = counter.wrapping_add(2);
        }
        block
    }

    #[test]
    fn the_bitmap_is_laid_out_as_amigados_format_lays_it_out() {
        // Measured in FS-UAE: a 500 MB hardfile, 252 bitmap blocks. Root at
        // 512000; pages 512001–512025; extension 512026 listing
        // 512027–512153; extension 512154 listing 512155–512254.
        let layout = super::lay_out_bitmap(512_001, 252, 512);
        assert_eq!(layout.pages.len(), 252);
        assert_eq!(
            layout.pages[..25],
            (512_001..512_026).collect::<Vec<_>>()[..]
        );
        assert_eq!(layout.extensions.len(), 2);
        assert_eq!(layout.extensions[0].0, 512_026);
        assert_eq!(
            layout.extensions[0].1,
            (512_027..512_154).collect::<Vec<_>>()
        );
        assert_eq!(layout.extensions[1].0, 512_154);
        assert_eq!(
            layout.extensions[1].1,
            (512_155..512_255).collect::<Vec<_>>()
        );
        assert_eq!(layout.end, 512_255);
        // And at 100 MB: 51 pages, one extension at 102426.
        let layout = super::lay_out_bitmap(102_401, 51, 512);
        assert_eq!(layout.extensions.len(), 1);
        assert_eq!(layout.extensions[0].0, 102_426);
        assert_eq!(layout.end, 102_453);
        // A floppy needs none.
        assert_eq!(super::lay_out_bitmap(881, 1, 512).extensions.len(), 0);
    }

    #[test]
    fn every_prefix_a_format_writes_is_fill() {
        // The twelve prefixes Workbench 3.1's `Format` wrote across one DD
        // disk in FS-UAE, at both starting counts.
        for o in [0x4F, 0x5F, 0x6F, 0x7F] {
            for s in [0x53, 0x57, 0x5B] {
                for start in [1, 129] {
                    assert!(
                        is_format_fill(&fill([b'D', o, s,], start)),
                        "{o:x} {s:x} {start}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_block_that_only_resembles_the_fill_is_not_fill() {
        let good = fill(*b"DOS", 1);
        assert!(is_format_fill(&good));

        // One counter wrong, one long unpaired, one prefix byte changed.
        let mut off = good.clone();
        off[300] ^= 2;
        assert!(!is_format_fill(&off), "a counter out of step");
        let mut unpaired = good.clone();
        unpaired[4..8].copy_from_slice(b"DOS\x03");
        assert!(!is_format_fill(&unpaired), "a long without its twin");
        let mut prefix = good.clone();
        prefix[100] = b'X';
        assert!(!is_format_fill(&prefix), "a prefix that changes mid-block");

        // Prefixes and starts the format never writes.
        assert!(!is_format_fill(&fill(*b"DOT", 1)));
        assert!(!is_format_fill(&fill(*b"DAS", 1)));
        assert!(!is_format_fill(&fill(*b"DOS", 3)));
        assert!(!is_format_fill(&fill([b'D', 0x8F, b'S'], 1)));

        // Neither zeros, nor a block of the wrong size.
        assert!(!is_format_fill(&[0u8; 512]));
        assert!(!is_format_fill(&good[..256]));
        let mut longer = good;
        longer.extend_from_slice(&fill(*b"DOS", 129));
        assert!(!is_format_fill(&longer));
    }
}
