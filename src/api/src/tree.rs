//! What the window's file tree says about each of its rows (F-039): how full
//! a volume is, what a link leads to, how many blocks an entry uses. Each is
//! cheap enough to ask of every row the tree shows; the health counts a
//! badge is drawn from are [`crate::health::severity_counts`].

use ade_filesystem::bitmap::{Bitmap, Usage};
use ade_filesystem::entry::EntryKind;
use ade_filesystem::volume::Volume;

/// How many blocks a volume's bitmap covers and marks used, counted from its
/// pages — one partition's when `partition` names one, and with `None` the
/// image's own volume or every partition's added together. `None` when no
/// volume mounts or a bitmap does not cover its volume.
#[must_use]
pub fn volume_usage(image: &crate::Image, partition: Option<&str>) -> Option<Usage> {
    let count = |source: &dyn ade_block::BlockSource| {
        let volume = Volume::mount(source).ok()?;
        Bitmap::usage(source, volume.geometry(), volume.rootblock())
    };
    if let Some(wanted) = partition {
        let area = image.area(wanted).ok()?;
        return count(area.source.get());
    }
    let mut total: Option<Usage> = None;
    for area in image.areas() {
        if let Some(u) = count(area.source.get()) {
            let t = total.get_or_insert(Usage {
                covered: 0,
                used: 0,
            });
            t.covered = t.covered.saturating_add(u.covered);
            t.used = t.used.saturating_add(u.used);
        }
    }
    total
}

/// Run `then` on the volume of `partition` — one partition's by drive name or
/// index, or the image's own for `None`.
fn with_volume<T>(
    image: &crate::Image,
    partition: Option<&str>,
    then: impl FnOnce(&Volume<'_>) -> Option<T>,
) -> Option<T> {
    match partition {
        Some(wanted) => {
            let area = image.area(wanted).ok()?;
            let volume = Volume::mount(area.source.get()).ok()?;
            then(&volume)
        }
        None => then(&image.volume().ok()?),
    }
}

/// What the link at `block` leads to, Latin-1: a hard link's target as a path
/// from the volume's root, a soft link's path as stored. `None` for anything
/// that is not a link, or a link that leads nowhere readable.
#[must_use]
pub fn link_target(image: &crate::Image, partition: Option<&str>, block: u32) -> Option<Vec<u8>> {
    with_volume(image, partition, |volume| {
        let entry = volume.entry_at(block).ok()?;
        match entry.kind {
            EntryKind::SoftLink => volume.soft_link_target(&entry).ok().flatten(),
            EntryKind::HardLinkFile | EntryKind::HardLinkDir => {
                let target = volume.resolve(&entry).ok()?;
                Some(volume.path_components(&target).join(&b'/'))
            }
            _ => None,
        }
    })
}

/// How many blocks the entry at `block` uses: a file its header, extension
/// and data blocks; anything else its header alone. `None` when it cannot be
/// read.
#[must_use]
pub fn entry_blocks(image: &crate::Image, partition: Option<&str>, block: u32) -> Option<usize> {
    with_volume(image, partition, |volume| {
        let entry = volume.entry_at(block).ok()?;
        if entry.kind == EntryKind::File {
            volume.file_blocks(&entry).ok().map(|b| b.len())
        } else {
            Some(1)
        }
    })
}
