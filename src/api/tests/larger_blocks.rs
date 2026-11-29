//! Partitions whose filesystem blocks are larger than the disk's (C-005).
//!
//! A partition says it in one of two fields of its environment vector:
//! `SectorPerBlock`, which ADE writes, leaving its geometry in the disk's
//! 512-byte blocks; or `SizeBlock`, in longs, which makes the geometry count
//! in the larger unit. Both were measured on volumes AmigaDOS's own `Format`
//! made in FS-UAE — where the extent ends, which blocks are reserved, where
//! the rootblock is — and the numbers here are those. AmigaDOS reading and
//! writing what ADE makes is in `amigados.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    clippy::manual_assert_eq,
    clippy::cast_possible_truncation,
    clippy::needless_range_loop,
    reason = "test scaffolding; block numbers are small, a device block is indexed by number; contents are compared with assert!, since assert_eq! would \\
              print megabytes"
)]

use ade_core::create::{self, PartitionSize, PartitionSpec};
use ade_core::edit::Session;
use ade_core::health::Severity;
use ade_core::layers::endian::put_u32;
use ade_core::layers::filesystem::dostype::Dostype;
use ade_core::layers::filesystem::format::Stamp;
use ade_core::layers::filesystem::rdb::{self, Partition};
use ade_core::{Image, inspect_bytes};

const WHEN: Stamp = Stamp {
    days: 17_000,
    mins: 1,
    ticks: 0,
};

fn spec(name: &str, megabytes: u32, kind: &str) -> PartitionSpec {
    PartitionSpec {
        name: name.to_owned(),
        size: PartitionSize::Megabytes(megabytes),
        type_name: Some(kind.to_owned()),
        volume: None,
    }
}

/// A disk with the partitions given, its filesystems in blocks of
/// `block_size`, as bytes.
fn disk(megabytes: u32, specs: &[PartitionSpec], block_size: u32) -> Vec<u8> {
    // One name per disk: the tests run side by side.
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("ade-larger-blocks-{}-{n}.hdf", std::process::id()));
    let _ = std::fs::remove_file(&path);
    create::partitioned_with(&path, megabytes, specs, "ffs-intl", block_size, WHEN).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    bytes
}

fn faults(bytes: &[u8], partition: &str) -> Vec<String> {
    ade_core::examine_partition(bytes.to_vec(), Some(partition))
        .findings
        .iter()
        .filter(|f| f.severity >= Severity::Warning)
        .map(|f| format!("{}: {}", f.code, f.message))
        .collect()
}

/// A `PART` block of cylinders 2 to 513 of a one-head, 32-sector disk, with
/// these fields.
fn part(size_block: u32, sector_per_block: u32, per_track: u32, reserved: u32) -> Partition {
    let new = rdb::NewPartition {
        name: b"DH0".to_vec(),
        low_cylinder: 2,
        high_cylinder: 513,
        dostype: 0x444F_5301,
        bootable: false,
        boot_priority: 0,
        block_size: 512,
    };
    let mut raw = rdb::part_block(1, 32, &new, rdb::END_OF_LIST);
    put_u32(&mut raw, 0x84, size_block).unwrap();
    put_u32(&mut raw, 0x90, sector_per_block).unwrap();
    put_u32(&mut raw, 0x94, per_track).unwrap();
    put_u32(&mut raw, 0x98, reserved).unwrap();
    Partition::parse(&raw, 1).unwrap()
}

#[test]
fn either_field_says_a_larger_block_and_the_extent_is_where_amigados_put_it() {
    // (SizeBlock, SectorPerBlock, BlocksPerTrack, Reserved) → block size,
    // first device block, device blocks, filesystem blocks — as AmigaDOS
    // formatted each (C-005).
    let cases = [
        ((128, 1, 32, 2), (512, 64, 16_384, 16_384)),
        ((128, 2, 32, 2), (1024, 64, 16_384, 8192)),
        ((128, 4, 32, 2), (2048, 64, 16_384, 4096)),
        ((256, 1, 16, 4), (1024, 64, 16_384, 8192)),
        ((1024, 1, 4, 2), (4096, 64, 16_384, 2048)),
        // The geometry counts in SizeBlock's unit: 32 of 1 KB a track is
        // twice the extent, which AmigaDOS mounted as a 16 MB volume.
        ((256, 1, 32, 2), (1024, 128, 32_768, 16_384)),
        // SectorPerBlock 0 is read as 1.
        ((128, 0, 32, 2), (512, 64, 16_384, 16_384)),
    ];
    for ((size, per, track, reserved), (block, first, blocks, volume)) in cases {
        let p = part(size, per, track, reserved);
        assert_eq!(
            (
                p.block_size,
                p.first_block(),
                p.block_count(),
                p.volume_blocks()
            ),
            (block, first, blocks, volume),
            "SizeBlock {size}, SectorPerBlock {per}, {track} a track"
        );
    }
}

#[test]
fn a_volume_of_larger_blocks_is_read_where_its_partition_says() {
    // ADE writes one, then the same bytes are said the other way: its
    // geometry counted in its own unit. Both read the same volume, with its
    // rootblock in the middle of its own blocks and its reserved blocks
    // counted in them.
    for block_size in [1024u32, 2048, 4096] {
        let made = disk(12, &[spec("DH0", 8, "ffs")], block_size);
        let per = block_size / 512;
        let mut other = made.clone();
        let raw = &mut other[512..1024];
        put_u32(raw, 0x84, 128 * per).unwrap();
        put_u32(raw, 0x90, 1).unwrap();
        put_u32(raw, 0x94, 32 / per).unwrap();
        rdb::reseal(raw);
        for bytes in [&made, &other] {
            let inspection = inspect_bytes(bytes.clone());
            let p = &inspection.partitions[0];
            assert_eq!(
                (p.block_size, p.first_block, p.blocks),
                (block_size, 64, 16_384)
            );
            let image = Image::from_bytes(bytes.clone()).unwrap();
            let (parts, _) = image.partitions().unwrap();
            let window = image.partition_window(&parts[0]).unwrap();
            let volume = ade_core::layers::filesystem::volume::Volume::mount(&window).unwrap();
            let blocks = 8 * 1024 * 1024 / block_size;
            assert_eq!(volume.root(), (2 + blocks - 1) / 2, "{block_size}");
            assert_eq!(faults(bytes, "DH0"), Vec::<String>::new());
        }
    }
}

#[test]
fn every_edit_works_on_larger_blocks_and_undoes() {
    for block_size in [1024u32, 2048, 4096] {
        let bytes = disk(
            40,
            &[
                spec("DH0", 8, "ofs"),
                spec("DH1", 8, "ffs"),
                spec("DH2", 8, "ffs-dc"),
            ],
            block_size,
        );
        let mut s = Session::from_bytes(bytes.clone()).unwrap();
        s.set_clock(Some(WHEN));
        let data: Vec<u8> = (0..900_000u32).map(|i| (i * 7 % 251) as u8).collect();
        for name in ["DH0", "DH1", "DH2"] {
            s.select_partition(name).unwrap();
            let root = s.root();
            let folder = s.make_dir(root, b"Box").unwrap();
            let file = s.add_file(folder, b"data.bin", &data).unwrap();
            s.make_link(file, root, b"link").unwrap();
            s.rename(file, b"moved.bin").unwrap();
            let gone = s.add_file(root, b"gone", b"brief").unwrap();
            s.delete(gone).unwrap();
            let back = s.deleted().into_iter().find(|c| c.name == "gone").unwrap();
            s.undelete(back.block).unwrap();
            s.wipe(true, false).unwrap();
            assert!(
                read(&s.bytes(), name, "Box/moved.bin") == Some(data.clone()),
                "{name} at {block_size}"
            );
            assert_eq!(
                read(&s.bytes(), name, "gone").as_deref(),
                Some(&b"brief"[..])
            );
            assert_eq!(faults(&s.bytes(), name), Vec::<String>::new(), "{name}");
        }
        // A partition added at another size, the last grown into the rest.
        s.add_partition_with(
            "DH3",
            PartitionSize::Megabytes(4),
            Dostype::from_raw(0x444F_5303).unwrap(),
            None,
            4096 / (block_size / 512),
        )
        .unwrap();
        s.select_partition("DH3").unwrap();
        let root = s.root();
        s.add_file(root, b"kept", &data).unwrap();
        s.grow_partition("DH3", PartitionSize::Rest).unwrap();
        assert!(read(&s.bytes(), "DH3", "kept") == Some(data.clone()));
        assert_eq!(faults(&s.bytes(), "DH3"), Vec::<String>::new());
        while s.undo() {}
        assert!(s.bytes() == bytes.as_slice(), "undone, at {block_size}");
    }
}

#[test]
fn a_block_size_ade_does_not_write_is_refused() {
    let path =
        std::env::temp_dir().join(format!("ade-larger-blocks-{}-no.hdf", std::process::id()));
    for size in [0u32, 256, 1000, 8192] {
        let made = create::partitioned_with(&path, 8, &[spec("DH0", 4, "ffs")], "ffs", size, WHEN);
        assert!(matches!(made, Err(create::CreateError::Shape(_))), "{size}");
        assert!(!path.exists());
    }
    let bytes = disk(12, &[spec("DH0", 4, "ffs")], 512);
    let mut s = Session::from_bytes(bytes.clone()).unwrap();
    let ffs = Dostype::from_raw(0x444F_5301).unwrap();
    assert!(
        s.add_partition_with("DH1", PartitionSize::Rest, ffs, None, 3000)
            .is_err()
    );
    assert!(s.bytes() == bytes.as_slice());
}

fn read(bytes: &[u8], name: &str, path: &str) -> Option<Vec<u8>> {
    let image = Image::from_bytes(bytes.to_vec()).unwrap();
    let (parts, _) = image.partitions().unwrap();
    let p = parts.iter().find(|p| p.name_lossy() == name)?;
    let window = image.partition_window(p).unwrap();
    let volume = ade_core::layers::filesystem::volume::Volume::mount(&window).ok()?;
    let entry = volume.lookup(path).ok()?;
    Some(volume.read_file(&volume.resolve(&entry).ok()?).ok()?.bytes)
}

#[test]
fn a_partition_whose_geometry_counts_in_its_own_blocks_grows() {
    // SizeBlock 256: a cylinder of 32 device blocks is 16 of its own. Growing
    // must count the unused space after it in device blocks all the same.
    let bytes = disk(24, &[spec("DH0", 4, "ffs")], 1024);
    let mut other = bytes.clone();
    let raw = &mut other[512..1024];
    put_u32(raw, 0x84, 256).unwrap();
    put_u32(raw, 0x90, 1).unwrap();
    put_u32(raw, 0x94, 16).unwrap();
    rdb::reseal(raw);
    let mut s = Session::from_bytes(other).unwrap();
    s.set_clock(Some(WHEN));
    s.select_partition("DH0").unwrap();
    let root = s.root();
    s.add_file(root, b"kept", b"before growing").unwrap();
    s.grow_partition("DH0", PartitionSize::Megabytes(12))
        .unwrap();
    let p = inspect_bytes(s.bytes().to_vec()).partitions[0].clone();
    assert_eq!(
        (p.first_block, p.blocks, p.block_size),
        (64, 12 * 2048, 1024)
    );
    assert_eq!(
        read(&s.bytes(), "DH0", "kept").as_deref(),
        Some(&b"before growing"[..])
    );
    assert_eq!(faults(&s.bytes(), "DH0"), Vec::<String>::new());
}

/// What the map says of each of its blocks: region and owner.
fn per_block(map: &ade_core::layout::Layout) -> Vec<(ade_core::layout::Region, Option<String>)> {
    let mut out = Vec::new();
    for span in &map.spans {
        for _ in 0..span.blocks {
            out.push((span.region, span.owner.clone()));
        }
    }
    out
}

#[test]
fn the_whole_disks_map_places_a_partitions_larger_blocks_where_they_are() {
    // BUG-035: a device is mapped in its 512-byte blocks, and a partition's
    // block of 2 or 4 KB is four or eight of them, at its place on the
    // device. Each partition mapped alone, in its own blocks, says what each
    // is; the whole disk's map must say the same of every device block.
    let bytes = disk(
        24,
        &[
            spec("DH0", 4, "ffs"),
            spec("DH1", 4, "ofs"),
            spec("DH2", 4, "ffs"),
        ],
        512,
    );
    let mut s = Session::from_bytes(bytes).unwrap();
    s.set_clock(Some(WHEN));
    for (name, size) in [("DH3", 2048u32), ("DH4", 4096)] {
        s.add_partition_with(
            name,
            PartitionSize::Megabytes(4),
            Dostype::from_raw(0x444F_5301).unwrap(),
            None,
            size,
        )
        .unwrap();
    }
    for name in ["DH0", "DH3", "DH4"] {
        s.select_partition(name).unwrap();
        let dir = s.make_dir(s.root(), b"Box").unwrap();
        s.add_file(dir, b"data", &vec![0x5A; 30_000]).unwrap();
    }
    let image = Image::from_bytes(s.bytes().to_vec()).unwrap();
    let whole = per_block(&ade_core::layout::Layout::of(&image));
    let parts = inspect_bytes(s.bytes().to_vec()).partitions;
    for p in &parts {
        let alone = per_block(&ade_core::layout::Layout::of_partition(&image, &p.name).unwrap());
        let per = (p.block_size / 512) as usize;
        let first = p.first_block as usize;
        for (b, (region, owner)) in alone.iter().enumerate() {
            let named = owner.as_ref().map(|o| format!("{}:{o}", p.name));
            for d in first + b * per..first + (b + 1) * per {
                assert_eq!(
                    whole[d],
                    (*region, named.clone()),
                    "{}: its block {b} is device block {d}",
                    p.name
                );
            }
        }
    }

    // Carving the whole disk reads the same map: nothing live is lost, and a
    // file deleted in a partition of 4 KB blocks is found there.
    assert!(
        ade_core::carve::carve(&image).is_empty(),
        "{:?}",
        ade_core::carve::carve(&image)
    );
    {
        let mut gone = Session::from_bytes(s.bytes().to_vec()).unwrap();
        gone.set_clock(Some(WHEN));
        gone.select_partition("DH4").unwrap();
        let file = gone.entry("Box/data").unwrap();
        gone.delete(file).unwrap();
        let found = ade_core::carve::carve(&Image::from_bytes(gone.bytes().to_vec()).unwrap());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].partition.as_deref(), found[0].block),
            (Some("DH4"), file)
        );
    }

    // And damage is drawn on every device block of the block it is in.
    let p = parts.iter().find(|p| p.name == "DH4").unwrap();
    let header = ade_core::layout::Layout::of_partition(&image, "DH4")
        .unwrap()
        .spans
        .iter()
        .find(|s| s.owner.as_deref() == Some("Box/data"))
        .and_then(|s| s.owner_block)
        .unwrap() as usize;
    let mut broken = s.bytes().to_vec();
    let at = p.first_block as usize * 512 + header * 4096;
    broken[at + 20] ^= 0xFF; // the file header's checksum
    let damaged = ade_core::image_damage(&Image::from_bytes(broken).unwrap());
    let blocks: Vec<u32> = damaged.iter().map(|(b, _)| *b).collect();
    let first = (p.first_block as usize + header * 8) as u32;
    for d in first..first + 8 {
        assert!(
            blocks.contains(&d),
            "device block {d} of the header: {blocks:?}"
        );
    }
    assert!(
        !blocks.contains(&(p.first_block as u32 + header as u32)),
        "not where it is not"
    );
}
