//! What the window's file tree says about its rows (F-039, Phase 7 Stage 2):
//! how full a volume is, counted from its bitmap; its findings by severity,
//! every partition's for a disk (BUG-037); where a link leads; and how many
//! blocks an entry uses.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test scaffolding: a failure to set up is a test failure"
)]

use ade_core::Image;
use ade_core::create::{self, PartitionSize, PartitionSpec};
use ade_core::edit::Session;
use ade_core::layers::block::Geometry;
use ade_core::layers::filesystem::bitmap::Bitmap;
use ade_core::layers::filesystem::dostype::Dostype;
use ade_core::layers::filesystem::format::{self, Stamp};
use ade_core::layers::filesystem::volume::Volume;
use ade_core::tree;

const WHEN: Stamp = Stamp {
    days: 17_000,
    mins: 1,
    ticks: 0,
};

fn dostype(flags: u8) -> Dostype {
    Dostype::from_raw(0x444F_5300 | u32::from(flags)).unwrap()
}

/// A partitioned disk with the partitions given, as bytes.
fn device(megabytes: u32, specs: &[(&str, u32, &str)], block_size: u32) -> Vec<u8> {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("ade-tree-rows-{}-{n}.hdf", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let specs: Vec<PartitionSpec> = specs
        .iter()
        .map(|(name, mb, kind)| PartitionSpec {
            name: (*name).to_owned(),
            size: PartitionSize::Megabytes(*mb),
            type_name: Some((*kind).to_owned()),
            volume: None,
        })
        .collect();
    create::partitioned_with(&path, megabytes, &specs, "ffs", block_size, WHEN).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    bytes
}

/// What the full bitmap reader says is used, counted.
fn read_used(source: &dyn ade_core::layers::block::BlockSource) -> (u64, u64) {
    let volume = Volume::mount(source).unwrap();
    let bitmap = Bitmap::read(source, volume.geometry(), volume.rootblock()).unwrap();
    let covered = volume.geometry().total_blocks() - u64::from(volume.geometry().reserved());
    (covered, bitmap.allocated().len() as u64)
}

#[test]
fn a_volumes_usage_is_counted_as_the_full_bitmap_reader_counts_it() {
    // Floppies of each filesystem, filled a little; a hardfile large enough
    // to need a bitmap extension chain; and partitions of 512-byte and 2 KB
    // blocks — each counted without collecting, and agreeing with the reader
    // that collects.
    let mut images = Vec::new();
    for flags in [0u8, 1, 4] {
        let mut s = Session::from_bytes(
            format::blank(Geometry::DD_FLOPPY, dostype(flags), "U", WHEN).unwrap(),
        )
        .unwrap();
        s.set_clock(Some(WHEN));
        s.add_file(s.root(), b"some", &vec![7u8; 40_000]).unwrap();
        images.push(s.bytes().to_vec());
    }
    // A bitmap whose bits past the volume's end are set, as AmigaDOS may
    // leave them: they are not the volume's, free or used.
    {
        let mut bytes = format::blank(Geometry::DD_FLOPPY, dostype(1), "Past", WHEN).unwrap();
        let page =
            ade_core::layers::endian::u32_at(&bytes, 880 * 512 + 512 - 196).unwrap() as usize;
        let block = &mut bytes[page * 512..page * 512 + 512];
        // 1,758 blocks are mapped; every long from the one holding the last
        // of them on is set, its bits past the end with it.
        for word in 1758 / 32..127 {
            block[4 + word * 4..8 + word * 4].fill(0xFF);
        }
        block[..4].fill(0);
        let sum = ade_core::layers::block::checksum::normal_at(block, 0).unwrap();
        ade_core::layers::endian::put_u32(block, 0, sum).unwrap();
        images.push(bytes);
    }
    let big = Geometry::new(60 * 2048, 1, 1, 512, 2).unwrap();
    let mut s = Session::from_bytes(format::blank(big, dostype(1), "Big", WHEN).unwrap()).unwrap();
    s.set_clock(Some(WHEN));
    s.add_file(s.root(), b"big", &vec![1u8; 2_000_000]).unwrap();
    images.push(s.bytes().to_vec());
    for bytes in images {
        let image = Image::from_bytes(bytes.clone()).unwrap();
        let usage = tree::volume_usage(&image, None).unwrap();
        let source = ade_core::layers::filesystem::edit::Draft::new(&bytes, *image.geometry());
        assert_eq!((usage.covered, usage.used), read_used(&source));
        assert!(usage.used >= 2, "the rootblock and bitmap at least");
    }

    let bytes = device(24, &[("DH0", 6, "ffs"), ("DH1", 6, "ofs")], 2048);
    let image = Image::from_bytes(bytes).unwrap();
    let (parts, _) = image.partitions().unwrap();
    let mut sum = (0, 0);
    for (i, p) in parts.iter().enumerate() {
        let window = image.partition_window(p).unwrap();
        let usage = tree::volume_usage(&image, Some(&i.to_string())).unwrap();
        assert_eq!((usage.covered, usage.used), read_used(&window), "{i}");
        assert_eq!(
            usage.covered,
            6 * 512 - 2,
            "6 MB of 2 KB blocks, less two reserved"
        );
        sum = (sum.0 + usage.covered, sum.1 + usage.used);
    }
    let whole = tree::volume_usage(&image, None).unwrap();
    assert_eq!(
        (whole.covered, whole.used),
        sum,
        "a disk's is its partitions' together"
    );
}

#[test]
fn a_disks_findings_are_every_partitions_and_each_partitions_its_own() {
    // BUG-037: damage only in DH1. Examined with no partition named, a
    // partitioned disk is examined in its first partition, DH0, and says
    // nothing; counted as the tree counts, DH1's error is found, and is DH1's.
    let bytes = device(24, &[("DH0", 6, "ffs"), ("DH1", 6, "ffs")], 512);
    let mut s = Session::from_bytes(bytes).unwrap();
    s.set_clock(Some(WHEN));
    s.select_partition("DH1").unwrap();
    let file = s.add_file(s.root(), b"hurt", &vec![3u8; 9000]).unwrap();
    let parts = ade_core::inspect_bytes(s.bytes().to_vec()).partitions;
    let first = parts[1].first_block as usize;
    let mut bytes = s.bytes().to_vec();
    bytes[(first + file as usize) * 512 + 20] ^= 0xFF; // the header's checksum

    assert!(
        ade_core::examine(bytes.clone())
            .findings
            .iter()
            .all(|f| f.severity < ade_core::Severity::Warning),
        "the old count: DH0 alone"
    );
    let image = Image::from_bytes(bytes).unwrap();
    let all = ade_core::severity_counts(&image, None).unwrap();
    let dh0 = ade_core::severity_counts(&image, Some("DH0")).unwrap();
    let dh1 = ade_core::severity_counts(&image, Some("DH1")).unwrap();
    // A header whose checksum fails is graded a warning.
    assert_eq!((dh0.errors, dh0.warnings), (0, 0));
    assert!(dh1.errors + dh1.warnings > 0, "{dh1:?}");
    assert_eq!(all.errors, dh0.errors + dh1.errors);
    assert_eq!(all.warnings, dh0.warnings + dh1.warnings);
    assert!(ade_core::severity_counts(&image, Some("DH9")).is_none());
}

#[test]
fn a_link_says_where_it_leads_and_an_entry_how_many_blocks_it_uses() {
    let mut s =
        Session::from_bytes(format::blank(Geometry::DD_FLOPPY, dostype(0), "L", WHEN).unwrap())
            .unwrap();
    s.set_clock(Some(WHEN));
    let root = s.root();
    let box_ = s.make_dir(root, b"Box").unwrap();
    // OFS keeps 488 bytes of data a block: 3000 bytes is 7 blocks and a header.
    let target = s
        .add_file(box_, "für".as_bytes(), &vec![9u8; 3000])
        .unwrap();
    let hard = s.make_link(target, root, b"to-it").unwrap();
    let doomed = s.add_file(root, b"soft", b"x").unwrap();
    let mut bytes = s.bytes().to_vec();
    // A soft link, by hand: ADE makes none. Its secondary type, and the path
    // where a directory keeps its hash table; resealed.
    {
        let block = &mut bytes[doomed as usize * 512..doomed as usize * 512 + 512];
        ade_core::layers::endian::put_u32(block, 512 - 4, 3).unwrap();
        block[24..24 + 12].copy_from_slice(b"Work:Tools\0\0");
        block[20..24].fill(0);
        let sum = ade_core::layers::block::checksum::normal_at(block, 20).unwrap();
        ade_core::layers::endian::put_u32(block, 20, sum).unwrap();
    }
    let image = Image::from_bytes(bytes).unwrap();
    assert_eq!(
        tree::link_target(&image, None, hard).as_deref(),
        Some("Box/für".as_bytes()),
        "a hard link's target, as a path"
    );
    assert_eq!(
        tree::link_target(&image, None, doomed).as_deref(),
        Some(&b"Work:Tools"[..]),
        "a soft link's path, as stored"
    );
    assert_eq!(tree::link_target(&image, None, target), None, "not a link");
    assert_eq!(tree::entry_blocks(&image, None, target), Some(8));
    assert_eq!(tree::entry_blocks(&image, None, box_), Some(1));
    assert_eq!(tree::entry_blocks(&image, None, hard), Some(1));
}

#[test]
fn a_deleted_entry_records_the_folder_it_was_in() {
    // F-039: deleted files are shown in their folders, so carving keeps the
    // parent each header names — on a floppy, and in a partition, numbered
    // there.
    let mut s =
        Session::from_bytes(format::blank(Geometry::DD_FLOPPY, dostype(0), "D", WHEN).unwrap())
            .unwrap();
    s.set_clock(Some(WHEN));
    let root = s.root();
    let box_ = s.make_dir(root, b"Box").unwrap();
    let inside = s.add_file(box_, b"inside", &vec![4u8; 2000]).unwrap();
    let top = s.add_file(root, b"top", &vec![5u8; 600]).unwrap();
    s.delete(inside).unwrap();
    s.delete(top).unwrap();
    let found = ade_core::carve::carve(&Image::from_bytes(s.bytes().to_vec()).unwrap());
    let parent_of = |block: u32| found.iter().find(|c| c.block == block).map(|c| c.parent);
    assert_eq!(parent_of(inside), Some(box_));
    assert_eq!(parent_of(top), Some(root));

    let bytes = device(24, &[("DH0", 6, "ffs"), ("DH1", 6, "ofs")], 512);
    let mut s = Session::from_bytes(bytes).unwrap();
    s.set_clock(Some(WHEN));
    s.select_partition("DH1").unwrap();
    let folder = s.make_dir(s.root(), b"Work").unwrap();
    let gone = s.add_file(folder, b"gone", &vec![6u8; 1500]).unwrap();
    s.delete(gone).unwrap();
    let found = ade_core::carve::carve(&Image::from_bytes(s.bytes().to_vec()).unwrap());
    let c = found
        .iter()
        .find(|c| c.block == gone && c.partition.as_deref() == Some("DH1"))
        .unwrap();
    assert_eq!(c.parent, folder, "numbered in its partition");
}
