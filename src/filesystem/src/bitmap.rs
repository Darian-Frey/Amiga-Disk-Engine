//! The allocation bitmap.
//!
//! One bit per block: **set means free, cleared means allocated** — the
//! opposite of the usual convention, and an easy inversion to make that would
//! mis-report every block on every disk (ADF FAQ §4.3).
//!
//! The map does not start at block 0. Reserved blocks — the boot blocks — are
//! excluded, so the bit for block *n* is at index `n - reserved`.
//!
//! # The valid flag is advisory (AV-003)
//!
//! `bm_flag` in the rootblock is -1 when the bitmap is trustworthy. The Linux
//! AFFS documentation warns it "may not be accurate when the system crashes
//! while an affs partition is mounted", so a cleared flag is routine rather
//! than sinister — 260 of 4652 real images have one. ADE treats it as an
//! observation and can check the bitmap against reality instead of believing
//! either answer.

use std::collections::HashSet;

use ade_block::{BlockIndex, BlockSource, Geometry, checksum, read_at};
use ade_endian::u32_at;

use crate::{rootblock::Rootblock, volume::FsError};

/// Bitmap pointers stored directly in the rootblock.
pub const ROOT_BITMAP_POINTERS: usize = 25;

/// What [`Bitmap::usage`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// Blocks the bitmap covers: the volume's, less its reserved blocks.
    pub covered: u64,
    /// Of those, the ones it marks in use.
    pub used: u64,
}

/// The bitmap's page pointers, in order, and its extension blocks.
struct Pages {
    pointers: Vec<u32>,
    extensions: Vec<u32>,
    /// An extension pointer outside the volume, which stopped the chain.
    bad_extension: Option<u32>,
}

/// The rootblock's 25 direct page pointers and then the `bm_ext` chain's,
/// carrying a visited set: an extension chain loops as readily as any other
/// (AV-001), and bitmap extension blocks carry no checksum to catch it.
fn pages(source: &dyn BlockSource, geometry: &Geometry, root: &Rootblock) -> Pages {
    let bsize = geometry.block_size() as usize;
    let mut pointers: Vec<u32> = root
        .bitmap_pages
        .iter()
        .copied()
        .filter(|&p| p != 0)
        .collect();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut next_ext = root.bitmap_extension;
    let mut buf = vec![0u8; bsize];
    let mut bad_extension: Option<u32> = None;
    let mut extensions: Vec<u32> = Vec::new();
    while next_ext != 0 && seen.insert(next_ext) {
        if geometry.validate(BlockIndex(u64::from(next_ext))).is_err() {
            bad_extension = Some(next_ext);
            break;
        }
        if read_at(source, BlockIndex(u64::from(next_ext)), &mut buf).is_err() {
            break;
        }
        extensions.push(next_ext);
        let slots = bsize.saturating_div(4).saturating_sub(1);
        for i in 0..slots {
            if let Ok(p) = u32_at(&buf, i.saturating_mul(4))
                && p != 0
            {
                pointers.push(p);
            }
        }
        // Bitmap extension blocks carry no checksum, so a corrupt `next` is
        // only caught by the visited set and the bounds check.
        next_ext = u32_at(&buf, bsize.saturating_sub(4)).unwrap_or(0);
    }
    Pages {
        pointers,
        extensions,
        bad_extension,
    }
}

/// The allocation bitmap, as read from disk.
#[derive(Debug, Clone)]
pub struct Bitmap {
    /// Blocks the bitmap says are in use.
    allocated: HashSet<u32>,
    /// Blocks covered by the map at all.
    covered: u32,
    /// The bitmap blocks themselves, in order.
    pub blocks: Vec<u32>,
    /// The `bm_ext` blocks the map's pointers past the rootblock's 25 were
    /// read from, in chain order. Blocks the volume uses like the bitmap's
    /// own, which nothing else reaches: a health report that left them out
    /// would call every large hardfile's chain orphaned.
    pub extensions: Vec<u32>,
    /// [`Self::blocks`] and [`Self::extensions`] together, for
    /// [`Self::is_own_block`]: asked once per block of the volume, which on a
    /// large hardfile is millions of times over hundreds of bitmap blocks.
    own: HashSet<u32>,
    /// Bitmap blocks whose checksum did not verify.
    pub bad_checksums: Vec<u32>,
    /// Pointers the rootblock or an extension block gives for the bitmap
    /// that are outside the volume, in the order met: page pointers, then
    /// the extension pointer that could not be followed (BUG-015). Kept in
    /// [`Self::blocks`] too, so its order still matches the rootblock's.
    pub out_of_range: Vec<u32>,
    /// Whether the rootblock's `bm_flag` said the map is valid.
    pub flagged_valid: bool,
    /// Whether the map ran out before covering the volume.
    pub incomplete: bool,
}

impl Bitmap {
    /// Read the bitmap for a volume.
    ///
    /// Follows the rootblock's 25 direct pointers and then the `bm_ext` chain,
    /// carrying a visited set: an extension chain loops as readily as any other
    /// (AV-001), and bitmap extension blocks carry **no checksum** to catch it.
    ///
    /// # Errors
    /// A read error. A short, looping or corrupt map is reported through the
    /// returned value rather than as an error — the bitmap being wrong is the
    /// most ordinary finding there is.
    pub fn read(
        source: &dyn BlockSource,
        geometry: &Geometry,
        root: &Rootblock,
    ) -> Result<Self, FsError> {
        let bsize = geometry.block_size() as usize;
        let reserved = geometry.reserved();
        let total = geometry.total_blocks();
        let covered = u32::try_from(total.saturating_sub(u64::from(reserved))).unwrap_or(u32::MAX);
        // Each bitmap block holds (BSIZE/4 - 1) longs of 32 bits.
        let bits_per_block = bsize.saturating_div(4).saturating_sub(1).saturating_mul(32);
        let mut buf = vec![0u8; bsize];
        let Pages {
            pointers,
            extensions,
            bad_extension: bad_ext,
        } = pages(source, geometry, root);

        let mut out_of_range: Vec<u32> = pointers
            .iter()
            .copied()
            .filter(|&p| geometry.validate(BlockIndex(u64::from(p))).is_err())
            .collect();
        out_of_range.extend(bad_ext);
        let mut allocated = HashSet::new();
        let mut bad_checksums = Vec::new();
        let mut bit_base: u64 = 0;
        for &bm in &pointers {
            if geometry.validate(BlockIndex(u64::from(bm))).is_err() {
                continue;
            }
            if read_at(source, BlockIndex(u64::from(bm)), &mut buf).is_err() {
                continue;
            }
            if !checksum::sums_to_zero(&buf) {
                bad_checksums.push(bm);
            }
            for word in 0..bsize.saturating_div(4).saturating_sub(1) {
                let offset = 4usize.saturating_add(word.saturating_mul(4));
                let Ok(bits) = u32_at(&buf, offset) else {
                    continue;
                };
                for bit in 0..32u32 {
                    // Set means FREE. Only cleared bits are recorded.
                    if bits & (1 << bit) != 0 {
                        continue;
                    }
                    let index = bit_base
                        .saturating_add((word as u64).saturating_mul(32))
                        .saturating_add(u64::from(bit));
                    let block = index.saturating_add(u64::from(reserved));
                    if block < total
                        && let Ok(b) = u32::try_from(block)
                    {
                        allocated.insert(b);
                    }
                }
            }
            bit_base = bit_base.saturating_add(bits_per_block as u64);
        }

        Ok(Self {
            allocated,
            covered,
            own: pointers.iter().chain(&extensions).copied().collect(),
            blocks: pointers,
            extensions,
            bad_checksums,
            out_of_range,
            flagged_valid: root.bitmap_flag_valid(),
            incomplete: bit_base < u64::from(covered),
        })
    }

    /// How many blocks the bitmap covers and how many of them it marks used,
    /// counted from its pages without collecting them — what a file tree
    /// shows as a bar on every disk it lists, where [`Self::read`] holds a set
    /// of every block in use (F-039). `None` where the map does not cover the
    /// volume, so the count would be of part of it.
    #[must_use]
    pub fn usage(source: &dyn BlockSource, geometry: &Geometry, root: &Rootblock) -> Option<Usage> {
        let bsize = geometry.block_size() as usize;
        let reserved = u64::from(geometry.reserved());
        let total = geometry.total_blocks();
        let covered = total.saturating_sub(reserved);
        let words = bsize.saturating_div(4).saturating_sub(1);
        let bits_per_block = (words as u64).saturating_mul(32);
        let mut buf = vec![0u8; bsize];
        let mut bit_base: u64 = 0;
        let mut free: u64 = 0;
        for bm in pages(source, geometry, root).pointers {
            if read_at(source, BlockIndex(u64::from(bm)), &mut buf).is_err() {
                return None;
            }
            for word in 0..words {
                let Ok(bits) = u32_at(&buf, 4usize.saturating_add(word.saturating_mul(4))) else {
                    continue;
                };
                let first = bit_base.saturating_add((word as u64).saturating_mul(32));
                if first >= covered {
                    break;
                }
                // Set means free; a word running past the volume's end counts
                // only its bits inside it.
                let inside = covered.saturating_sub(first).min(32);
                let mask = if inside >= 32 {
                    u32::MAX
                } else {
                    (1u32 << inside).saturating_sub(1)
                };
                free = free.saturating_add(u64::from((bits & mask).count_ones()));
            }
            bit_base = bit_base.saturating_add(bits_per_block);
        }
        (bit_base >= covered).then(|| Usage {
            covered,
            used: covered.saturating_sub(free),
        })
    }

    /// Whether `block` is one of the bitmap's own: a bitmap block, or a
    /// `bm_ext` block of its chain.
    #[must_use]
    pub fn is_own_block(&self, block: u32) -> bool {
        self.own.contains(&block)
    }

    /// Build the bitmap a volume *should* have, from the blocks its tree
    /// actually reaches.
    ///
    /// Returns the corrected contents for each bitmap block, paired with the
    /// block number it belongs in — **in memory**. Nothing is written.
    ///
    /// # Why this stops short of applying
    ///
    /// D-004 ships every write path only after its read path is proven, and is
    /// marked never-reversible within v1. AV-003 asks for a rebuild to be
    /// *offered*, which is this. The separation is not bureaucratic — a bitmap
    /// rebuilt from a misread tree, written to the only copy of a disk,
    /// destroys exactly what the tool exists to preserve. What *is* written
    /// to a disk is [`crate::repair::rebuild_bitmap`] (F-034), under D-018's
    /// terms, and it differs from this in two ways: it keeps blocks marked
    /// used that nothing reaches unless asked, and it leaves the bits past
    /// the volume's end as it found them, where this sets them.
    ///
    /// The result is still checkable without writing anything: feed it back
    /// through [`Self::read`] and it must describe the set it was built from.
    #[must_use]
    pub fn rebuild(
        allocated: &HashSet<u32>,
        geometry: &Geometry,
        bitmap_blocks: &[u32],
    ) -> Vec<(u32, Vec<u8>)> {
        let bsize = geometry.block_size() as usize;
        let reserved = geometry.reserved();
        let words = bsize.saturating_div(4).saturating_sub(1);
        let bits_per_block = words.saturating_mul(32);

        let mut out = Vec::with_capacity(bitmap_blocks.len());
        for (i, &bm) in bitmap_blocks.iter().enumerate() {
            let mut buf = vec![0u8; bsize];
            // A SET bit means FREE, so start with everything free and clear
            // the bits for blocks in use. Getting this inverted would mark
            // every disk entirely full.
            if let Some(map) = buf.get_mut(4..) {
                map.fill(0xFF);
            }
            let base = i.saturating_mul(bits_per_block);
            for word in 0..words {
                let mut bits: u32 = 0xFFFF_FFFF;
                for bit in 0..32usize {
                    let index = base
                        .saturating_add(word.saturating_mul(32))
                        .saturating_add(bit);
                    let Ok(index) = u32::try_from(index) else {
                        continue;
                    };
                    let Some(block) = index.checked_add(reserved) else {
                        continue;
                    };
                    if allocated.contains(&block) {
                        bits &= !(1u32 << bit);
                    }
                }
                let offset = 4usize.saturating_add(word.saturating_mul(4));
                let _ = ade_endian::put_u32(&mut buf, offset, bits);
            }
            // The bitmap block is the one exception to block layout: checksum
            // at 0, map from 4 (BUG-004).
            if let Some(ck) = checksum::normal_at(&buf, checksum::BITMAP_OFFSET) {
                let _ = ade_endian::put_u32(&mut buf, checksum::BITMAP_OFFSET, ck);
            }
            out.push((bm, buf));
        }
        out
    }

    /// Blocks the bitmap marks used that the tree does not reach.
    ///
    /// Lost space, or deleted files whose blocks were never freed.
    #[must_use]
    pub fn orphaned(&self, reachable: &HashSet<u32>) -> Vec<u32> {
        let mut v: Vec<u32> = self
            .allocated
            .iter()
            .filter(|b| !reachable.contains(b))
            .copied()
            .collect();
        v.sort_unstable();
        v
    }

    /// Blocks the tree reaches that the bitmap marks free.
    ///
    /// The dangerous direction: the next write would put something else there.
    #[must_use]
    pub fn referenced_but_free(&self, reachable: &HashSet<u32>) -> Vec<u32> {
        let mut v: Vec<u32> = reachable
            .iter()
            .filter(|b| !self.allocated.contains(b))
            .copied()
            .collect();
        v.sort_unstable();
        v
    }

    /// Whether the bitmap says this block is in use.
    #[must_use]
    pub fn is_allocated(&self, block: u32) -> bool {
        self.allocated.contains(&block)
    }

    /// Every block the bitmap says is in use.
    #[must_use]
    pub fn allocated(&self) -> &HashSet<u32> {
        &self.allocated
    }

    /// How many blocks are marked in use.
    #[must_use]
    pub fn used_count(&self) -> usize {
        self.allocated.len()
    }

    /// How many blocks the map covers.
    #[must_use]
    pub const fn covered(&self) -> u32 {
        self.covered
    }

    /// Proportion of the volume in use, 0.0 to 1.0.
    #[must_use]
    pub fn fill_ratio(&self) -> f64 {
        if self.covered == 0 {
            return 0.0;
        }
        // A block count cannot exceed u32, so the conversion is exact.
        let used = u32::try_from(self.allocated.len()).unwrap_or(u32::MAX);
        f64::from(used) / f64::from(self.covered)
    }
}
