//! An edit session's image: held, or left in its file with the blocks edits
//! changed laid over it (ROADMAP §Scale).
//!
//! An edit on a floppy holds the floppy, as ADE always has. An edit on a
//! hardfile of gigabytes touches a few blocks of it, and holding the rest was
//! the one copy of the image an edit still made after IMP-023. Left in its
//! file, the image costs what the edits wrote; a save streams the file
//! through, with those blocks in place of the file's own.
//!
//! The file is then live, as [`crate::Input`]'s is: a file changed by
//! something else while a session reads it is read as it changes. The
//! session checks it is unchanged before every save, so what is saved is
//! never a mixture.

use std::collections::BTreeMap;
use std::io::{self, Write};

use ade_block::{BlockError, BlockIndex, BlockSource, Geometry, ValidBlock};
use ade_container::bytes::ByteSource;
use ade_container::file::FileBytes;

/// The unit changes are kept in: a device block.
const SECTOR: u64 = 512;

/// How much a save or a digest reads at a time.
const PIECE: usize = 1 << 20;

/// The bytes an edit session edits.
pub(crate) struct Store {
    base: Base,
    /// For an image left in its file, every sector an edit has written, by
    /// sector number: what the image holds there now.
    changed: BTreeMap<u64, Box<[u8]>>,
}

enum Base {
    Held(Vec<u8>),
    File(FileBytes),
}

impl Store {
    /// An image held whole.
    pub(crate) const fn held(bytes: Vec<u8>) -> Self {
        Self {
            base: Base::Held(bytes),
            changed: BTreeMap::new(),
        }
    }

    /// An image read from its file.
    pub(crate) const fn file(file: FileBytes) -> Self {
        Self {
            base: Base::File(file),
            changed: BTreeMap::new(),
        }
    }

    /// Its length in bytes.
    pub(crate) fn len(&self) -> u64 {
        match &self.base {
            Base::Held(bytes) => bytes.len() as u64,
            Base::File(file) => file.size(),
        }
    }

    /// The bytes, where they are held.
    pub(crate) fn held_bytes(&self) -> Option<&[u8]> {
        match &self.base {
            Base::Held(bytes) => Some(bytes),
            Base::File(_) => None,
        }
    }

    /// Whether it is read from its file.
    pub(crate) const fn in_place(&self) -> bool {
        matches!(self.base, Base::File(_))
    }

    /// The bytes edits have written over the file, which is what an image
    /// left in it costs.
    pub(crate) fn changed_bytes(&self) -> usize {
        self.changed.len().saturating_mul(512)
    }

    /// Overwrite `data.len()` bytes from `offset`; false, writing nothing, if
    /// they are not all inside the image.
    pub(crate) fn write(&mut self, offset: u64, data: &[u8]) -> bool {
        let Some(end) = offset.checked_add(data.len() as u64) else {
            return false;
        };
        if end > self.len() {
            return false;
        }
        if let Base::Held(bytes) = &mut self.base {
            let (Ok(start), Ok(end)) = (usize::try_from(offset), usize::try_from(end)) else {
                return false;
            };
            return bytes.get_mut(start..end).is_some_and(|there| {
                there.copy_from_slice(data);
                true
            });
        }
        let mut at = offset;
        while at < end {
            let sector = at / SECTOR;
            let start = sector.saturating_mul(SECTOR);
            let stop = start.saturating_add(SECTOR).min(self.len());
            let mut now = vec![0u8; usize::try_from(stop.saturating_sub(start)).unwrap_or(0)];
            let whole = at == start && end >= stop;
            if !whole && !self.read_at(start, &mut now) {
                return false;
            }
            let from = usize::try_from(at.saturating_sub(offset)).unwrap_or(0);
            let upto = usize::try_from(end.min(stop).saturating_sub(offset)).unwrap_or(0);
            let into = usize::try_from(at.saturating_sub(start)).unwrap_or(0);
            if let (Some(src), Some(dst)) = (
                data.get(from..upto),
                now.get_mut(into..into.saturating_add(upto.saturating_sub(from))),
            ) {
                dst.copy_from_slice(src);
            }
            self.changed.insert(sector, now.into_boxed_slice());
            at = stop;
        }
        true
    }

    /// Exchange `whole` with the held image. Only a held image can change
    /// length, and none in a session does.
    pub(crate) fn swap_whole(&mut self, whole: &mut Vec<u8>) {
        if let Base::Held(bytes) = &mut self.base {
            std::mem::swap(bytes, whole);
        }
    }

    /// The whole image as it now stands, in pieces, to `out`.
    ///
    /// # Errors
    /// Whatever writing reports, or reading the file fails.
    pub(crate) fn write_into(&self, out: &mut dyn Write) -> io::Result<()> {
        self.write_digested(out).map(|_| ())
    }

    /// [`Self::write_into`], returning the length and CRC32 of what the
    /// image's file held under the edits — so a save can tell, in the same
    /// pass, whether the file changed since it was read — and of what was
    /// written. For a held image both are of the image.
    ///
    /// # Errors
    /// As [`Self::write_into`].
    pub(crate) fn write_digested(&self, out: &mut dyn Write) -> io::Result<Digests> {
        if let Some(bytes) = self.held_bytes() {
            out.write_all(bytes)?;
            let digest = (bytes.len() as u64, ade_block::checksum::crc32(bytes));
            return Ok(Digests {
                under: digest,
                written: digest,
            });
        }
        let mut piece = vec![0u8; PIECE];
        let (mut under, mut written) = (0u32, 0u32);
        let mut at = 0u64;
        while at < self.len() {
            let want = usize::try_from(self.len().saturating_sub(at))
                .unwrap_or(PIECE)
                .min(PIECE);
            let buf = piece.get_mut(..want).unwrap_or_default();
            if !self.read_base(at, buf) {
                return Err(io::Error::other(
                    "the image could not be read from its file",
                ));
            }
            under = ade_block::checksum::crc32_continue(under, buf);
            self.lay_changes(at, buf);
            written = ade_block::checksum::crc32_continue(written, buf);
            out.write_all(buf)?;
            at = at.saturating_add(want as u64);
        }
        Ok(Digests {
            under: (self.len(), under),
            written: (self.len(), written),
        })
    }

    /// The whole image as it now stands, copied.
    pub(crate) fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let _ = self.write_into(&mut out);
        out
    }

    /// The image's length and CRC32 as it now stands, read in pieces.
    pub(crate) fn digest(&self) -> (u64, u32) {
        digest_of(self)
    }

    /// Read again from `file`, with nothing laid over it: what a save over
    /// the file the image was read from leaves.
    pub(crate) fn reread(&mut self, file: FileBytes) {
        self.base = Base::File(file);
        self.changed.clear();
    }

    /// A copy to read from while this one goes on being edited: a held image
    /// copied, and one in its file a second handle on that file with what
    /// edits wrote copied — not the image.
    ///
    /// # Errors
    /// [`io::Error`] if the file's handle cannot be duplicated.
    pub(crate) fn snapshot(&self) -> io::Result<Self> {
        let base = match &self.base {
            Base::Held(bytes) => Base::Held(bytes.clone()),
            Base::File(file) => Base::File(file.try_clone()?),
        };
        Ok(Self {
            base,
            changed: self.changed.clone(),
        })
    }

    /// Area `geometry` of the image at byte `offset`, as blocks.
    pub(crate) const fn region(&self, offset: u64, geometry: Geometry) -> Region<'_> {
        Region {
            store: self,
            offset,
            geometry,
        }
    }
}

/// The length and CRC32 of everything in `bytes`, read a piece at a time.
pub(crate) fn digest_of(bytes: &dyn ByteSource) -> (u64, u32) {
    let size = bytes.size();
    let mut crc = 0u32;
    let mut piece = vec![0u8; PIECE];
    let mut at = 0u64;
    while at < size {
        let want = usize::try_from(size.saturating_sub(at))
            .unwrap_or(PIECE)
            .min(PIECE);
        let buf = piece.get_mut(..want).unwrap_or_default();
        if !bytes.read_at(at, buf) {
            // An unreadable file has no digest worth comparing; one no file
            // will match says it changed.
            return (u64::MAX, 0);
        }
        crc = ade_block::checksum::crc32_continue(crc, buf);
        at = at.saturating_add(want as u64);
    }
    (size, crc)
}

impl ByteSource for Store {
    fn size(&self) -> u64 {
        self.len()
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> bool {
        if !self.read_base(offset, out) {
            return false;
        }
        self.lay_changes(offset, out);
        true
    }
}

impl Store {
    /// The image's own bytes, without the edits laid over them.
    fn read_base(&self, offset: u64, out: &mut [u8]) -> bool {
        match &self.base {
            Base::Held(bytes) => bytes.as_slice().read_at(offset, out),
            Base::File(file) => file.read_at(offset, out),
        }
    }

    /// Lay the edits over `out`, the image's bytes from `offset`.
    fn lay_changes(&self, offset: u64, out: &mut [u8]) {
        if self.changed.is_empty() || out.is_empty() {
            return;
        }
        let end = offset.saturating_add(out.len() as u64);
        let first = offset / SECTOR;
        let last = end.saturating_sub(1) / SECTOR;
        for (&sector, raw) in self.changed.range(first..=last) {
            let start = sector.saturating_mul(SECTOR);
            // The overlap of this sector and the read, in each one's terms.
            let lo = start.max(offset);
            let hi = start.saturating_add(raw.len() as u64).min(end);
            let (Ok(src_lo), Ok(src_hi), Ok(dst_lo)) = (
                usize::try_from(lo.saturating_sub(start)),
                usize::try_from(hi.saturating_sub(start)),
                usize::try_from(lo.saturating_sub(offset)),
            ) else {
                continue;
            };
            if let (Some(src), Some(dst)) = (
                raw.get(src_lo..src_hi),
                out.get_mut(dst_lo..dst_lo.saturating_add(src_hi.saturating_sub(src_lo))),
            ) {
                dst.copy_from_slice(src);
            }
        }
    }
}

/// What [`Store::write_digested`] read and wrote, each as length and CRC32.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Digests {
    /// The image's file under the edits.
    pub(crate) under: (u64, u32),
    /// The image as written.
    pub(crate) written: (u64, u32),
}

/// A [`Store`] owned as blocks, numbered by `geometry` from its start: what a
/// browsed [`crate::Image`] reads from after an edit.
pub(crate) struct Blocks {
    pub(crate) store: Store,
    pub(crate) geometry: Geometry,
}

impl BlockSource for Blocks {
    fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    fn read_block(&self, block: ValidBlock, out: &mut [u8]) -> Result<(), BlockError> {
        self.store.region(0, self.geometry).read_block(block, out)
    }
}

/// Part of a [`Store`] as blocks: the image, or one partition of it.
pub(crate) struct Region<'a> {
    store: &'a Store,
    offset: u64,
    geometry: Geometry,
}

impl BlockSource for Region<'_> {
    fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    fn read_block(&self, block: ValidBlock, out: &mut [u8]) -> Result<(), BlockError> {
        let truncated = BlockError::Truncated {
            index: BlockIndex(block.index()),
        };
        let at = block
            .index()
            .checked_mul(u64::from(self.geometry.block_size()))
            .and_then(|b| b.checked_add(self.offset))
            .ok_or_else(|| truncated.clone())?;
        if self.store.read_at(at, out) {
            Ok(())
        } else {
            Err(truncated)
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests may unwrap and index"
)]
mod tests {
    use super::*;

    fn file_of(bytes: &[u8]) -> (tempfile_like::Dir, FileBytes) {
        let dir = tempfile_like::Dir::new();
        let path = dir.path().join("image");
        std::fs::write(&path, bytes).unwrap();
        let file = FileBytes::new(std::fs::File::open(&path).unwrap()).unwrap();
        (dir, file)
    }

    /// The same writes on a held image and one in its file read back alike,
    /// whatever their alignment.
    #[test]
    fn a_file_with_changes_over_it_reads_as_the_same_image_held() {
        let original: Vec<u8> = (0..8192u32).map(|i| (i * 7 % 251) as u8).collect();
        let (_dir, file) = file_of(&original);
        let mut held = Store::held(original.clone());
        let mut kept = Store::file(file);
        let writes: [(u64, Vec<u8>); 5] = [
            (0, vec![1; 512]),
            (1000, vec![2; 30]),
            (1530, vec![3; 1100]),
            (4096, vec![4; 2048]),
            (8191, vec![5; 1]),
        ];
        for (at, data) in &writes {
            assert!(held.write(*at, data));
            assert!(kept.write(*at, data));
        }
        assert!(!kept.write(8190, &[0; 3]), "past the end");
        assert_eq!(kept.to_vec(), held.to_vec());
        for (at, len) in [(0, 8192), (999, 33), (1529, 1200), (511, 2), (8000, 192)] {
            let mut a = vec![0; len];
            let mut b = vec![0; len];
            assert!(held.read_at(at, &mut a));
            assert!(kept.read_at(at, &mut b));
            assert_eq!(a, b, "{at}+{len}");
        }
        assert_eq!(kept.digest(), held.digest());
        assert_eq!(
            held.digest(),
            (8192, ade_block::checksum::crc32(&held.to_vec()))
        );
    }

    /// A scratch directory removed when it goes, without a dependency.
    mod tempfile_like {
        pub(super) struct Dir(std::path::PathBuf);

        impl Dir {
            pub(super) fn new() -> Self {
                static NEXT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let path =
                    std::env::temp_dir().join(format!("ade-store-{}-{n}", std::process::id()));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }

            pub(super) fn path(&self) -> &std::path::Path {
                &self.0
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
