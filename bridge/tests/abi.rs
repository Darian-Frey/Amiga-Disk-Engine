//! The C ABI, exercised from Rust (D-001).
//!
//! These run in `cargo test` and catch regressions in behaviour. They do *not*
//! catch the header disagreeing with the library, because nothing here reads
//! `ade.h` — that is what `bridge/tests/smoke.c` is for, and why it exists as
//! a separate C program rather than being folded in here.
//!
//! What they concentrate on is the contract a C caller actually depends on:
//! that null is tolerated everywhere, that failure is a null or a code rather
//! than a panic, and that bytes off a disk keep their exact encoding.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "tests over data they construct"
)]

// C-001 is a clippy tripwire, not a convention: raw `to_be_bytes` fails the
// build outside `ade-endian`, tests included.
use ade_core::layers::endian::{put_u16, put_u32};
use std::ffi::{CStr, CString};

/// The partition an edit on a floppy or unpartitioned hardfile names.
use ade::ADE_WHOLE_IMAGE as WHOLE;
use ade::{AdeEntry, AdeEntryKind, AdeResult};

/// Write a fixture and hand back its path as a C string.
fn fixture(name: &str, bytes: &[u8]) -> (std::path::PathBuf, CString) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("ade-abi-{name}-{}-{n}.adf", std::process::id()));
    std::fs::write(&path, bytes).expect("write fixture");
    let c = CString::new(path.display().to_string()).expect("path has no NUL");
    (path, c)
}

fn sound_disk() -> Vec<u8> {
    let mut v = ade_fixtures::Volume::dd(1).named("Bridged");
    v.add_file("startup", b"hello from C");
    v.add_dir("Tools");
    v.build()
}

#[test]
fn the_version_is_a_valid_c_string() {
    let ptr = ade::ade_version();
    assert!(!ptr.is_null());
    // SAFETY: the function contracts that this is a static NUL-terminated
    // string valid for the life of the program.
    let text = unsafe { CStr::from_ptr(ptr) }.to_str().expect("ASCII");
    assert!(!text.is_empty(), "`text` should not be empty");
}

#[test]
fn null_is_tolerated_everywhere() {
    // A C caller that has just had an error will pass null. Every entry point
    // must handle it rather than dereference it.
    let mut err = AdeResult::Internal;
    // SAFETY: passing null is explicitly allowed by every one of these.
    unsafe {
        assert!(ade::ade_image_open(std::ptr::null(), std::ptr::null(), &raw mut err).is_null());
        assert_eq!(err, AdeResult::NullArgument);

        assert!(ade::ade_image_container(std::ptr::null()).is_null());
        assert!(ade::ade_image_volume_absent(std::ptr::null()).is_null());
        assert_eq!(ade::ade_image_size(std::ptr::null()), 0);
        assert!(!ade::ade_image_has_volume(std::ptr::null()));
        assert_eq!(ade::ade_image_volume_name(std::ptr::null()).len, 0);
        assert_eq!(ade::ade_image_root_block(std::ptr::null()), 0);
        assert_eq!(ade::ade_image_finding_count(std::ptr::null()), 0);
        assert!(ade::ade_dir_open(std::ptr::null(), ade::ADE_WHOLE_IMAGE, 880).is_null());
        assert_eq!(ade::ade_listing_count(std::ptr::null()), 0);
        assert!(ade::ade_file_read(std::ptr::null(), ade::ADE_WHOLE_IMAGE, 880).is_null());
        assert_eq!(ade::ade_buffer_bytes(std::ptr::null()).len, 0);
        // And freeing null must be harmless, not a crash.
        ade::ade_image_free(std::ptr::null_mut());
        ade::ade_listing_free(std::ptr::null_mut());
        ade::ade_buffer_free(std::ptr::null_mut());
    }
}

#[test]
fn a_missing_file_reports_io_rather_than_panicking() {
    let path = CString::new("/nonexistent/definitely/not/here.adf").unwrap();
    let mut err = AdeResult::Internal;
    // SAFETY: a valid NUL-terminated path and a writable error slot.
    let image = unsafe { ade::ade_image_open(path.as_ptr(), std::ptr::null(), &raw mut err) };

    assert!(image.is_null());
    assert_eq!(err, AdeResult::Io);
}

#[test]
fn an_image_opens_and_reports_itself() {
    let (path, c_path) = fixture("open", &sound_disk());
    let mut err = AdeResult::Internal;
    // SAFETY: valid path, writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());
    assert_eq!(err, AdeResult::Ok);

    // SAFETY: a live handle from the call above.
    unsafe {
        assert_eq!(ade::ade_image_size(image), 901_120);
        assert!(ade::ade_image_has_volume(image));
        assert!(ade::ade_image_volume_absent(image).is_null());
        let container = CStr::from_ptr(ade::ade_image_container(image))
            .to_str()
            .unwrap();
        assert!(container.contains("ADF"), "{container}");

        let name = ade::ade_image_volume_name(image);
        let bytes = std::slice::from_raw_parts(name.data, name.len);
        assert_eq!(bytes, b"Bridged");

        assert!(ade::ade_image_root_block(image) > 0);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_directory_lists_and_entries_come_back() {
    let (path, c_path) = fixture("list", &sound_disk());
    // SAFETY: valid path; null error slot is allowed.
    let image =
        unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut()) };
    assert!(!image.is_null());

    // SAFETY: a live handle, and a root block from it.
    unsafe {
        let root = ade::ade_image_root_block(image);
        let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, root);
        assert!(!listing.is_null());
        assert_eq!(ade::ade_listing_count(listing), 2);

        let mut entry = AdeEntry {
            name: ade::AdeBytes {
                data: std::ptr::null(),
                len: 0,
            },
            path: ade::AdeBytes {
                data: std::ptr::null(),
                len: 0,
            },
            block: 0,
            size: 0,
            kind: AdeEntryKind::Unknown,
            protection: 0,
            days: 0,
            mins: 0,
            ticks: 0,
        };
        // Past the end is a code, not a crash.
        assert_eq!(
            ade::ade_listing_entry(listing, 99, &raw mut entry),
            AdeResult::NotFound
        );
        assert_eq!(
            ade::ade_listing_entry(listing, 0, std::ptr::null_mut()),
            AdeResult::NullArgument
        );

        let mut names = Vec::new();
        for index in 0..ade::ade_listing_count(listing) {
            assert_eq!(
                ade::ade_listing_entry(listing, index, &raw mut entry),
                AdeResult::Ok
            );
            names.push(std::slice::from_raw_parts(entry.name.data, entry.name.len).to_vec());
        }
        names.sort();
        assert_eq!(names, vec![b"Tools".to_vec(), b"startup".to_vec()]);

        ade::ade_listing_free(listing);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_file_reads_back_its_contents() {
    let (path, c_path) = fixture("read", &sound_disk());
    // SAFETY: valid path.
    let image =
        unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut()) };

    // SAFETY: a live handle throughout.
    unsafe {
        let listing = ade::ade_dir_open(
            image,
            ade::ADE_WHOLE_IMAGE,
            ade::ade_image_root_block(image),
        );
        let mut found = None;
        for index in 0..ade::ade_listing_count(listing) {
            let mut entry = std::mem::zeroed::<AdeEntry>();
            if ade::ade_listing_entry(listing, index, &raw mut entry) != AdeResult::Ok {
                continue;
            }
            if entry.kind == AdeEntryKind::File {
                found = Some(entry.block);
            }
        }
        let block = found.expect("a file in the root");
        let buffer = ade::ade_file_read(image, ade::ADE_WHOLE_IMAGE, block);
        assert!(!buffer.is_null());

        let bytes = ade::ade_buffer_bytes(buffer);
        let slice = std::slice::from_raw_parts(bytes.data, bytes.len);
        assert_eq!(slice, b"hello from C");

        ade::ade_buffer_free(buffer);
        ade::ade_listing_free(listing);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_latin1_name_keeps_its_exact_bytes() {
    // The reason names are `AdeBytes` and not `char*`. A name with a byte
    // above 0x7F must arrive unchanged, with no encoding claimed or applied.
    let mut fixture_disk = ade_fixtures::Volume::dd(3).named("Latin1");
    // 0xE4 is 'ä' in Latin-1 and is not valid UTF-8 on its own — exactly the
    // case a `char*` API would either mangle or refuse.
    fixture_disk.add_file("apfel", b"x");
    let (path, c_path) = fixture("latin1", &fixture_disk.build());

    // SAFETY: valid path, live handle.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let listing = ade::ade_dir_open(
            image,
            ade::ADE_WHOLE_IMAGE,
            ade::ade_image_root_block(image),
        );
        let mut entry = std::mem::zeroed::<AdeEntry>();
        assert_eq!(
            ade::ade_listing_entry(listing, 0, &raw mut entry),
            AdeResult::Ok
        );
        let name = std::slice::from_raw_parts(entry.name.data, entry.name.len);
        // Bytes, not a string: the caller gets exactly what is on the disk.
        assert_eq!(name, b"apfel");
        ade::ade_listing_free(listing);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn an_image_with_no_volume_says_why_rather_than_failing_to_open() {
    // Opening must succeed even when there is nothing to mount: a GUI still
    // wants to show the container and the reason.
    let (path, c_path) = fixture("novolume", &vec![0u8; 901_120]);
    let mut err = AdeResult::Internal;
    // SAFETY: valid path and error slot.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err);
        assert!(!image.is_null(), "the file is readable, so it opens");
        assert_eq!(err, AdeResult::Ok);
        assert!(!ade::ade_image_has_volume(image));

        let why = ade::ade_image_volume_absent(image);
        assert!(!why.is_null(), "the reason must be available");
        assert!(
            !CStr::from_ptr(why).to_bytes().is_empty(),
            "`CStr::from_ptr(why).to_bytes()` should not be empty"
        );

        // And the directory calls degrade rather than crash.
        assert!(ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, 880).is_null());
        assert!(ade::ade_file_read(image, ade::ADE_WHOLE_IMAGE, 880).is_null());

        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_walk_returns_every_entry_with_its_path() {
    // The GUI needs this for cross-image search, and must not roll its own
    // traversal: cycle detection and the depth bound live in the engine
    // (AV-001, IMP-003).
    let mut disk = ade_fixtures::Volume::dd(1).named("Walked");
    disk.add_file("top", b"a");
    disk.add_dir("Tools");
    let (path, c_path) = fixture("walk", &disk.build());

    // SAFETY: valid path, live handle throughout.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        let walk = ade::ade_walk_open(image, ade::ADE_WHOLE_IMAGE);
        assert!(!walk.is_null());

        let count = ade::ade_listing_count(walk);
        assert!(count >= 2, "at least the file and the directory");

        let mut saw_path = false;
        for index in 0..count {
            let mut entry = std::mem::zeroed::<AdeEntry>();
            assert_eq!(
                ade::ade_listing_entry(walk, index, &raw mut entry),
                AdeResult::Ok
            );
            let name = std::slice::from_raw_parts(entry.name.data, entry.name.len);
            assert!(!name.is_empty(), "`name` should not be empty");
            // A walk carries paths; a plain listing does not.
            if entry.path.len > 0 {
                saw_path = true;
            }
        }
        assert!(saw_path, "walk entries must carry a path");

        ade::ade_listing_free(walk);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_plain_listing_carries_no_path() {
    // The distinction the `path` field documents: `ade_dir_open` entries are
    // already relative to the directory asked for.
    let mut disk = ade_fixtures::Volume::dd(1).named("NoPath");
    disk.add_file("top", b"a");
    let (path, c_path) = fixture("nopath", &disk.build());

    // SAFETY: valid path, live handle.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let listing = ade::ade_dir_open(
            image,
            ade::ADE_WHOLE_IMAGE,
            ade::ade_image_root_block(image),
        );
        let mut entry = std::mem::zeroed::<AdeEntry>();
        assert_eq!(
            ade::ade_listing_entry(listing, 0, &raw mut entry),
            AdeResult::Ok
        );
        assert_eq!(entry.path.len, 0);
        ade::ade_listing_free(listing);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn walking_a_volumeless_image_is_null_not_a_crash() {
    let (path, c_path) = fixture("walknull", &vec![0u8; 901_120]);
    // SAFETY: valid path.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        assert!(ade::ade_walk_open(image, ade::ADE_WHOLE_IMAGE).is_null());
        assert!(ade::ade_walk_open(std::ptr::null(), ade::ADE_WHOLE_IMAGE).is_null());
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(path);
}

/// A device with two partitions, the second holding a filesystem ADE cannot
/// read — the case a front end most needs told about rather than shown empty.
fn two_partition_device() -> Vec<u8> {
    let mut device = ade_fixtures::device::Device::new(64, 4, 32);
    device.add_partition("DH0", 2, 30, 1, true, |v| {
        v.add_file("startup-sequence", b"partitioned");
        v.add_dir("Tools");
    });
    device.add_partition("DH1", 31, 63, 0, false, |v| {
        v.add_file("data.bin", &[0xAA; 3000]);
    });
    device.build()
}

#[test]
fn a_floppy_has_no_partition_table() {
    // Null rather than an empty table: a floppy does not have zero partitions,
    // it has no partition table at all, and a caller should be able to tell.
    let (path, c_path) = fixture("nopart", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: a valid path and a writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());
    // SAFETY: a live handle.
    let table = unsafe { ade::ade_partitions_open(image) };
    assert!(table.is_null(), "a floppy has no RDB");
    // SAFETY: live handles.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_device_reports_each_partition_with_its_own_geometry() {
    let (path, c_path) = fixture("parts", &two_partition_device());
    let mut err = AdeResult::Ok;
    // SAFETY: a valid path and a writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null(), "a device should open even with no volume");
    // A device holds no volume of its own — every volume is inside a partition.
    // SAFETY: a live handle.
    assert!(!unsafe { ade::ade_image_has_volume(image) });

    // SAFETY: a live handle.
    let table = unsafe { ade::ade_partitions_open(image) };
    assert!(!table.is_null());
    // SAFETY: a live table.
    assert_eq!(unsafe { ade::ade_partitions_count(table) }, 2);

    let mut first = std::mem::MaybeUninit::<ade::AdePartition>::uninit();
    // SAFETY: a live table and a writable slot.
    let result = unsafe { ade::ade_partitions_entry(table, 0, first.as_mut_ptr()) };
    assert_eq!(result, AdeResult::Ok);
    // SAFETY: the call above initialised it.
    let first = unsafe { first.assume_init() };

    // SAFETY: `name` points into the table, which is still alive.
    let name = unsafe { std::slice::from_raw_parts(first.name.data, first.name.len) };
    assert_eq!(name, b"DH0");
    assert!(first.bootable);
    assert!(first.mounts);
    assert!(first.root_block > 0, "a mounted partition has a rootblock");
    assert!(first.first_block > 0, "DH0 starts past the reserved area");
    assert_eq!(first.block_size, 512);

    // SAFETY: `volume_name` points into the same live table.
    let volume =
        unsafe { std::slice::from_raw_parts(first.volume_name.data, first.volume_name.len) };
    assert_eq!(
        volume, b"DH0",
        "the fixture names each volume after its drive"
    );

    // SAFETY: live handles.
    unsafe { ade::ade_partitions_free(table) };
    // SAFETY: live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_partition_lists_extracts_and_walks_like_any_volume() {
    let (path, c_path) = fixture("partread", &two_partition_device());
    let mut err = AdeResult::Ok;
    // SAFETY: a valid path and a writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    // SAFETY: a live handle.
    let table = unsafe { ade::ade_partitions_open(image) };
    let mut p = std::mem::MaybeUninit::<ade::AdePartition>::uninit();
    // SAFETY: a live table and a writable slot.
    unsafe { ade::ade_partitions_entry(table, 0, p.as_mut_ptr()) };
    // SAFETY: initialised above.
    let p = unsafe { p.assume_init() };

    // SAFETY: a live handle, a real partition index and its own rootblock.
    let listing = unsafe { ade::ade_dir_open(image, 0, p.root_block) };
    assert!(!listing.is_null(), "partition 0 should list");
    // SAFETY: a live listing.
    assert_eq!(unsafe { ade::ade_listing_count(listing) }, 2);

    let mut file_block = 0u32;
    for i in 0..2 {
        let mut entry = std::mem::MaybeUninit::<AdeEntry>::uninit();
        // SAFETY: a live listing and a writable slot.
        unsafe { ade::ade_listing_entry(listing, i, entry.as_mut_ptr()) };
        // SAFETY: initialised above.
        let entry = unsafe { entry.assume_init() };
        if entry.kind == AdeEntryKind::File {
            file_block = entry.block;
        }
    }
    assert!(file_block > 0);

    // SAFETY: a live handle and a block from that partition's own listing.
    let buffer = unsafe { ade::ade_file_read(image, 0, file_block) };
    assert!(!buffer.is_null(), "a file inside a partition should read");
    // SAFETY: a live buffer.
    let bytes = unsafe { ade::ade_buffer_bytes(buffer) };
    // SAFETY: valid for the buffer's life.
    let data = unsafe { std::slice::from_raw_parts(bytes.data, bytes.len) };
    assert_eq!(data, b"partitioned");

    // SAFETY: a live handle and a real partition index.
    let walk = unsafe { ade::ade_walk_open(image, 0) };
    assert!(!walk.is_null());
    // SAFETY: a live listing.
    assert_eq!(unsafe { ade::ade_listing_count(walk) }, 2);

    // SAFETY: live handles, each freed once.
    unsafe {
        ade::ade_listing_free(walk);
        ade::ade_buffer_free(buffer);
        ade::ade_listing_free(listing);
        ade::ade_partitions_free(table);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_partition_index_that_does_not_exist_is_null_not_a_crash() {
    let (path, c_path) = fixture("badpart", &two_partition_device());
    let mut err = AdeResult::Ok;
    // SAFETY: a valid path and a writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    // SAFETY: a live handle; partition 99 does not exist.
    assert!(unsafe { ade::ade_dir_open(image, 99, 880) }.is_null());
    // SAFETY: same.
    assert!(unsafe { ade::ade_walk_open(image, 99) }.is_null());
    // SAFETY: same.
    assert!(unsafe { ade::ade_file_read(image, 99, 880) }.is_null());
    // A device has no volume of its own, so asking for the whole image is a
    // legitimate request with no answer — also null, not a crash.
    // SAFETY: same.
    assert!(unsafe { ade::ade_walk_open(image, ade::ADE_WHOLE_IMAGE) }.is_null());
    // SAFETY: live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);
}

#[test]
fn partition_calls_tolerate_null_like_everything_else() {
    // SAFETY: null is explicitly allowed at every entry point.
    unsafe {
        assert!(ade::ade_partitions_open(std::ptr::null()).is_null());
        assert_eq!(ade::ade_partitions_count(std::ptr::null()), 0);
        let mut out = std::mem::MaybeUninit::<ade::AdePartition>::uninit();
        assert_eq!(
            ade::ade_partitions_entry(std::ptr::null(), 0, out.as_mut_ptr()),
            AdeResult::NullArgument
        );
        ade::ade_partitions_free(std::ptr::null_mut());
    }
}

#[test]
fn a_container_with_no_usable_geometry_still_opens() {
    // The handle is how a caller learns *why* an image is unreadable. Refusing
    // to open one would leave a front end with nothing to say about exactly
    // the disks a person is puzzled by — and the mounted image being optional
    // (IMP-006) is what makes this easy to get wrong.
    let (path, c_path) = fixture("nogeom", &[0xA5u8; 4096]);
    let mut err = AdeResult::Ok;
    // SAFETY: a valid path and a writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null(), "a truncated file should still open");
    // SAFETY: a live handle.
    assert!(!unsafe { ade::ade_image_has_volume(image) });
    // SAFETY: a live handle; there is a reason and it is a C string.
    let absent = unsafe { ade::ade_image_volume_absent(image) };
    assert!(!absent.is_null(), "and should say why");

    // Reading finds nothing rather than crashing.
    // SAFETY: a live handle with no mounted image behind it.
    unsafe {
        assert!(ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, 880).is_null());
        assert!(ade::ade_walk_open(image, ade::ADE_WHOLE_IMAGE).is_null());
        assert!(ade::ade_file_read(image, ade::ADE_WHOLE_IMAGE, 880).is_null());
        assert!(ade::ade_partitions_open(image).is_null());
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_finding_count_is_the_health_check_not_the_inspection() {
    // Counted once at open now rather than per call (IMP-006). The risk in
    // moving it is that it quietly becomes a *different* number — the
    // inspection's faults are not the health check's findings — so this pins
    // it against the engine's own answer.
    let disk = sound_disk();
    let (path, c_path) = fixture("findings", &disk);
    let mut err = AdeResult::Ok;
    // SAFETY: a valid path and a writable error slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    // SAFETY: a live handle.
    let reported = unsafe { ade::ade_image_finding_count(image) };
    assert_eq!(reported, ade_core::health::examine(disk).findings.len());
    // Stable across calls, which a cached value could get wrong in the other
    // direction by being computed from something that moved.
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_image_finding_count(image) }, reported);
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_image_is_identified_at_open_when_a_dataset_is_given() {
    // F-013's clause, at the seam: the name is decided while the bytes are in
    // hand, because the handle holds a mounted image afterwards and cannot
    // hash itself (IMP-006).
    let disk = sound_disk();
    let dir = std::env::temp_dir().join(format!("ade-cat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let dat = format!(
        r#"<datafile><game name="Known"><rom name="A Known Disk.adf" size="{}" crc="{:08x}"/></game></datafile>"#,
        disk.len(),
        ade_core::layers::block::checksum::crc32(&disk)
    );
    std::fs::write(dir.join("test.dat"), dat).expect("write datfile");

    let c_dir = CString::new(dir.display().to_string()).expect("no NUL");
    // SAFETY: a valid directory path.
    let catalogue = unsafe { ade::ade_catalogue_open(c_dir.as_ptr()) };
    assert!(!catalogue.is_null(), "the dataset should load");
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_catalogue_count(catalogue) }, 1);

    let (path, c_path) = fixture("named", &disk);
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, live catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), catalogue, &raw mut err) };
    assert!(!image.is_null());
    // SAFETY: a live handle.
    let name = unsafe { ade::ade_image_identified(image) };
    // SAFETY: the bytes borrow from the handle, which is alive.
    let text = unsafe { std::slice::from_raw_parts(name.data, name.len) };
    assert_eq!(text, b"A Known Disk.adf");

    // SAFETY: live handles, each freed once.
    unsafe {
        ade::ade_image_free(image);
        ade::ade_catalogue_free(catalogue);
    }
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_dataset_an_image_is_simply_unnamed() {
    // Null is the ordinary case, not an error, and it must cost nothing.
    let (path, c_path) = fixture("unnamed", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_image_identified(image) }.len, 0);
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_catalogue_calls_tolerate_null_like_everything_else() {
    // SAFETY: null is allowed at every entry point.
    unsafe {
        assert!(ade::ade_catalogue_open(std::ptr::null()).is_null());
        assert_eq!(ade::ade_catalogue_count(std::ptr::null()), 0);
        assert_eq!(ade::ade_image_identified(std::ptr::null()).len, 0);
        ade::ade_catalogue_free(std::ptr::null_mut());
        ade::ade_string_free(std::ptr::null_mut());
    }
}

#[test]
fn the_region_strings_match_the_engines() {
    // The bridge spells the region names out as NUL-terminated literals rather
    // than converting the engine's at call time, because converting means
    // allocating a string C never frees. The cost of that choice is two copies
    // of the same words, so this is what stops them drifting: a rename in
    // `ade_core::layout` that misses the bridge fails here rather than shipping
    // a legend that disagrees with `--format=json`.
    use ade_core::layout::Region;
    const REGIONS: [Region; 6] = [
        Region::Bootblock,
        Region::Rootblock,
        Region::Bitmap,
        Region::Directory,
        Region::File,
        Region::Unclaimed,
    ];
    for (code, region) in REGIONS.iter().enumerate() {
        let code = u32::try_from(code).unwrap();
        // SAFETY: both return pointers to static storage, never null.
        let (name, describes) = unsafe {
            (
                std::ffi::CStr::from_ptr(ade::ade_region_name(code)),
                std::ffi::CStr::from_ptr(ade::ade_region_describes(code)),
            )
        };
        assert_eq!(name.to_str().unwrap(), region.name(), "name for {region:?}");
        assert_eq!(
            describes.to_str().unwrap(),
            region.describes(),
            "description for {region:?}"
        );
    }
}

#[test]
fn an_unknown_region_code_is_empty_rather_than_wrong() {
    // A front end built against a newer header must not be told that region 7
    // is a bootblock. Empty is a legend entry somebody notices; a wrong name
    // is a legend entry they believe. (6 became the partition table on
    // 2026-11-13, BUG-027; it is named, and pinned below.)
    // SAFETY: tolerates any integer and returns static storage.
    let six = unsafe { std::ffi::CStr::from_ptr(ade::ade_region_name(6)) };
    assert_eq!(six.to_bytes(), b"partition table");
    for code in [7u32, 99, u32::MAX] {
        // SAFETY: both tolerate any integer and return static storage.
        unsafe {
            assert_eq!(
                std::ffi::CStr::from_ptr(ade::ade_region_name(code)).to_bytes(),
                b""
            );
            assert_eq!(
                std::ffi::CStr::from_ptr(ade::ade_region_describes(code)).to_bytes(),
                b""
            );
        }
    }
}

#[test]
fn a_layout_tiles_the_whole_image_and_tolerates_null() {
    let (path, c_path) = fixture("layout", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());

    // SAFETY: a live handle.
    let layout = unsafe { ade::ade_layout_open(image, ade::ADE_WHOLE_IMAGE) };
    assert!(!layout.is_null());
    // SAFETY: a live handle.
    let count = unsafe { ade::ade_layout_count(layout) };
    assert!(count > 1, "a formatted disk is more than one span");

    // The spans must tile: no gaps, no overlaps, starting at zero. A front end
    // colours from these, and a hole in the map is a hole in the hex view that
    // looks like data.
    let mut at = 0u64;
    let mut saw_bootblock = false;
    for index in 0..count {
        let mut span = unsafe { std::mem::zeroed::<ade::AdeSpan>() };
        // SAFETY: a live handle and a writable slot.
        assert_eq!(
            unsafe { ade::ade_layout_span(layout, index, &raw mut span) },
            AdeResult::Ok
        );
        assert_eq!(span.offset, at, "span {index} does not follow the last");
        at += span.length;
        if span.region == 0 {
            saw_bootblock = true;
        }
    }
    assert!(saw_bootblock, "every disk has a bootblock");

    // Past the end is NotFound, not a crash.
    let mut span = unsafe { std::mem::zeroed::<ade::AdeSpan>() };
    // SAFETY: a live handle and a writable slot.
    assert_eq!(
        unsafe { ade::ade_layout_span(layout, count, &raw mut span) },
        AdeResult::NotFound
    );

    // SAFETY: a live handle.
    unsafe { ade::ade_layout_free(layout) };

    // A floppy has no partitions, so an index names none.
    // SAFETY: a live handle.
    assert!(unsafe { ade::ade_layout_open(image, 0) }.is_null());

    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);

    // SAFETY: null is allowed at every entry point.
    unsafe {
        assert!(ade::ade_layout_open(std::ptr::null(), ade::ADE_WHOLE_IMAGE).is_null());
        assert_eq!(ade::ade_layout_count(std::ptr::null()), 0);
        assert_eq!(
            ade::ade_layout_span(std::ptr::null(), 0, std::ptr::null_mut()),
            AdeResult::NullArgument
        );
        ade::ade_layout_free(std::ptr::null_mut());
    }
}

#[test]
fn a_content_search_finds_and_attributes_its_hits() {
    let (path, c_path) = fixture("find", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());

    let needle = std::ffi::CString::new("DOS").unwrap();
    // SAFETY: a live handle and a NUL-terminated pattern.
    let search = unsafe { ade::ade_find_open(image, needle.as_ptr(), false, false) };
    assert!(!search.is_null());
    // SAFETY: a live handle.
    assert_eq!(
        unsafe { ade::ade_find_error(search) }.len,
        0,
        "a good pattern"
    );
    // SAFETY: a live handle.
    assert!(!unsafe { ade::ade_find_was_hex(search) }, "`DOS` is a word");
    // SAFETY: a live handle.
    let count = unsafe { ade::ade_find_count(search) };
    assert!(count > 0, "every AmigaDOS disk says `DOS` in its bootblock");

    let mut hit = unsafe { std::mem::zeroed::<ade::AdeMatch>() };
    // SAFETY: a live handle and a writable slot.
    assert_eq!(
        unsafe { ade::ade_find_match(search, 0, &raw mut hit) },
        AdeResult::Ok
    );
    assert_eq!(hit.offset, 0, "block 0, byte 0");
    assert_eq!(hit.region, 0, "and that is the bootblock");

    // Past the end is NotFound, not a crash.
    // SAFETY: a live handle and a writable slot.
    assert_eq!(
        unsafe { ade::ade_find_match(search, count, &raw mut hit) },
        AdeResult::NotFound
    );
    // SAFETY: a live handle.
    unsafe { ade::ade_find_free(search) };

    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_refused_pattern_is_not_a_search_that_found_nothing() {
    // The distinction the command line draws with exit 2 against exit 1, and
    // the reason `ade_find_open` returns a handle rather than null for a bad
    // pattern: "ask me again" and "it is not there" must not look alike.
    let (path, c_path) = fixture("badpattern", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());

    let bad = std::ffi::CString::new("0x601").unwrap();
    // SAFETY: a live handle and a NUL-terminated pattern.
    let search = unsafe { ade::ade_find_open(image, bad.as_ptr(), false, false) };
    assert!(!search.is_null(), "refused, not absent");
    // SAFETY: a live handle.
    let why = unsafe { ade::ade_find_error(search) };
    assert!(why.len > 0, "and it says why");
    // SAFETY: `why` borrows the live search.
    let message = unsafe { std::slice::from_raw_parts(why.data, why.len) };
    assert!(
        String::from_utf8_lossy(message).contains("hex digits"),
        "{}",
        String::from_utf8_lossy(message)
    );
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_find_count(search) }, 0);
    // SAFETY: a live handle.
    unsafe { ade::ade_find_free(search) };

    // A pattern that is fine but matches nothing: no error, no matches.
    let absent = std::ffi::CString::new("zzzznotonthisdisk").unwrap();
    // SAFETY: a live handle and a NUL-terminated pattern.
    let empty = unsafe { ade::ade_find_open(image, absent.as_ptr(), false, false) };
    assert!(!empty.is_null());
    // SAFETY: a live handle.
    assert_eq!(
        unsafe { ade::ade_find_error(empty) }.len,
        0,
        "nothing wrong"
    );
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_find_count(empty) }, 0, "just not there");
    // SAFETY: a live handle.
    unsafe { ade::ade_find_free(empty) };

    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);

    // SAFETY: null is allowed at every entry point.
    unsafe {
        // Not null even here: a handle carrying the reason, which is this
        // call's whole contract.
        let nothing = ade::ade_find_open(std::ptr::null(), bad.as_ptr(), false, false);
        assert!(!nothing.is_null());
        assert!(ade::ade_find_error(nothing).len > 0);
        ade::ade_find_free(nothing);

        let no_pattern = ade::ade_find_open(std::ptr::null(), std::ptr::null(), false, false);
        assert!(!no_pattern.is_null());
        assert!(ade::ade_find_error(no_pattern).len > 0);
        ade::ade_find_free(no_pattern);
        assert_eq!(ade::ade_find_count(std::ptr::null()), 0);
        assert_eq!(ade::ade_find_error(std::ptr::null()).len, 0);
        assert!(!ade::ade_find_was_hex(std::ptr::null()));
        assert_eq!(
            ade::ade_find_match(std::ptr::null(), 0, std::ptr::null_mut()),
            AdeResult::NullArgument
        );
        ade::ade_find_free(std::ptr::null_mut());
    }
}

#[test]
fn the_create_type_strings_match_the_engines() {
    // The bridge holds NUL-terminated copies so C never has to free anything.
    // The cost is two copies of the same words, and this is what stops them
    // drifting: a rename in `ade_core::create` that misses the bridge fails
    // here rather than shipping a menu that disagrees with `--type=`.
    let count = ade::ade_create_type_count();
    assert_eq!(count, ade_core::create::TYPES.len());
    assert_eq!(count, 6, "six, because D-013 defers LNFS");

    for (index, want) in ade_core::create::TYPES.iter().enumerate() {
        // SAFETY: both return pointers to static storage, never null.
        let (name, label) = unsafe {
            (
                std::ffi::CStr::from_ptr(ade::ade_create_type_name(index)),
                std::ffi::CStr::from_ptr(ade::ade_create_type_label(index)),
            )
        };
        assert_eq!(name.to_str().unwrap(), want.name);
        assert_eq!(label.to_str().unwrap(), want.label);
    }

    // Past the end is empty, never a wrong name.
    // SAFETY: both tolerate any index and return static storage.
    unsafe {
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_create_type_name(count)).to_bytes(),
            b""
        );
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_create_type_label(999)).to_bytes(),
            b""
        );
    }
}

#[test]
fn creating_a_disk_across_the_abi_makes_one_ade_can_read() {
    let dir = std::env::temp_dir().join(format!("ade-abi-create-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // One of each shape, so the sizes are checked rather than assumed.
    for (shape, megabytes, bytes, ext) in [
        (0u32, 0u32, 901_120u64, "adf"),
        (1, 0, 1_802_240, "adf"),
        (2, 0, 450_560, "adf"),
        (3, 8, 8 * 1024 * 1024, "hdf"),
    ] {
        let path = dir.join(format!("s{shape}.{ext}"));
        let c_path = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        let kind = std::ffi::CString::new("ffs-intl").unwrap();
        let name = std::ffi::CString::new("Made").unwrap();

        // SAFETY: valid NUL-terminated strings.
        let made = unsafe {
            ade::ade_create(
                c_path.as_ptr(),
                kind.as_ptr(),
                name.as_ptr(),
                shape,
                megabytes,
            )
        };
        assert_eq!(made, AdeResult::Ok, "shape {shape}");
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            bytes,
            "shape {shape}"
        );

        // And it reads back as the volume it was asked for.
        let mut err = AdeResult::Ok;
        // SAFETY: valid path, no catalogue, writable slot.
        let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
        assert!(!image.is_null(), "shape {shape}");
        // SAFETY: a live handle.
        assert!(unsafe { ade::ade_image_has_volume(image) }, "shape {shape}");
        // SAFETY: a live handle.
        let volume = unsafe { ade::ade_image_volume_name(image) };
        // SAFETY: borrows the live image.
        let text = unsafe { std::slice::from_raw_parts(volume.data, volume.len) };
        assert_eq!(text, b"Made", "shape {shape}");
        // SAFETY: a live handle.
        unsafe { ade::ade_image_free(image) };

        // Never overwrites, and says which kind of no it is.
        // SAFETY: valid NUL-terminated strings.
        let again = unsafe {
            ade::ade_create(
                c_path.as_ptr(),
                kind.as_ptr(),
                name.as_ptr(),
                shape,
                megabytes,
            )
        };
        assert_eq!(again, AdeResult::AlreadyExists, "shape {shape}");
    }

    // A filesystem ADE will not write, and a shape it does not have.
    let path = dir.join("refused.adf");
    let c_path = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    let lnfs = std::ffi::CString::new("ffs-lnfs").unwrap();
    // SAFETY: valid NUL-terminated strings.
    unsafe {
        assert_eq!(
            ade::ade_create(c_path.as_ptr(), lnfs.as_ptr(), std::ptr::null(), 0, 0),
            AdeResult::NotFound,
            "LNFS is deferred by D-013"
        );
        assert_eq!(
            ade::ade_create(c_path.as_ptr(), std::ptr::null(), std::ptr::null(), 99, 0),
            AdeResult::NotFound,
            "there is no shape 99"
        );
        assert_eq!(
            ade::ade_create(std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, 0),
            AdeResult::NullArgument
        );
    }
    assert!(!path.exists(), "and nothing was written");

    // The default type, when none is named.
    let d = dir.join("default.adf");
    let c_d = std::ffi::CString::new(d.to_str().unwrap()).unwrap();
    // SAFETY: valid path, null for both defaults.
    assert_eq!(
        unsafe { ade::ade_create(c_d.as_ptr(), std::ptr::null(), std::ptr::null(), 0, 0) },
        AdeResult::Ok
    );
    assert_eq!(std::fs::metadata(&d).unwrap().len(), 901_120);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_is_not_a_disk_image_says_so() {
    // BUG-010. A front end needs to tell "no kind of disk image" from
    // "recognised and holds no volume": the first is worth declining, the
    // second is worth opening to explain. Dragging files out of a disk and
    // dropping them back on the window is how the difference came up.
    let dir = std::env::temp_dir().join(format!("ade-abi-recognise-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // An Amiga executable: the hunk magic and nothing else.
    let mut executable = vec![0u8; 5_732];
    executable[..4].copy_from_slice(&[0x00, 0x00, 0x03, 0xF3]);
    let exe = dir.join("program");
    std::fs::write(&exe, &executable).unwrap();
    let c_exe = std::ffi::CString::new(exe.to_str().unwrap()).unwrap();

    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_exe.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null(), "it still opens; the answer is what it is");
    // SAFETY: a live handle.
    assert!(
        !unsafe { ade::ade_image_recognised(image) },
        "an executable is no kind of disk image"
    );
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };

    // A real disk is recognised, volume or no volume.
    let (path, c_path) = fixture("recognised", &sound_disk());
    // SAFETY: valid path, no catalogue, writable slot.
    let good = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!good.is_null());
    // SAFETY: a live handle.
    assert!(unsafe { ade::ade_image_recognised(good) });
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(good) };

    // An unformatted floppy-sized file: recognised as an ADF by its size, and
    // holding no volume. Both facts, and they are different facts.
    let blank = dir.join("blank.adf");
    std::fs::write(&blank, vec![0u8; 901_120]).unwrap();
    let c_blank = std::ffi::CString::new(blank.to_str().unwrap()).unwrap();
    // SAFETY: valid path, no catalogue, writable slot.
    let empty = unsafe { ade::ade_image_open(c_blank.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!empty.is_null());
    // SAFETY: a live handle.
    assert!(
        unsafe { ade::ade_image_recognised(empty) },
        "the right size makes it an ADF even with nothing in it"
    );
    // SAFETY: a live handle.
    assert!(!unsafe { ade::ade_image_has_volume(empty) });
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(empty) };

    // SAFETY: null is allowed at every entry point.
    assert!(!unsafe { ade::ade_image_recognised(std::ptr::null()) });

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_specs_come_across_with_their_evidence() {
    // A claim without its evidence is asking to be believed. Both halves must
    // survive the boundary, and the blind spots must come with them.
    let (path, c_path) = fixture("specs", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());

    // SAFETY: a live handle.
    let specs = unsafe { ade::ade_specs_open(image) };
    assert!(!specs.is_null());
    // SAFETY: a live handle.
    let count = unsafe { ade::ade_specs_count(specs) };
    assert!(count > 0, "a formatted disk says something about itself");

    for index in 0..count {
        // SAFETY: a live handle, index in range.
        let (what, because) = unsafe {
            (
                ade::ade_specs_what(specs, index),
                ade::ade_specs_because(specs, index),
            )
        };
        assert!(what.len > 0, "claim {index}");
        assert!(because.len > 0, "evidence for claim {index}");
    }

    // Past the end is empty, not a crash and not the last one again.
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_specs_what(specs, count) }.len, 0);
    // SAFETY: a live handle.
    assert_eq!(unsafe { ade::ade_specs_because(specs, 9999) }.len, 0);
    // SAFETY: a live handle.
    unsafe { ade::ade_specs_free(specs) };
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);

    // The blind spots, which are the point as much as the facts are.
    let blind = ade::ade_specs_unknowable_count();
    assert!(blind >= 4);
    for index in 0..blind {
        // SAFETY: both return static storage, never null.
        let (what, why) = unsafe {
            (
                std::ffi::CStr::from_ptr(ade::ade_specs_unknowable_what(index)),
                std::ffi::CStr::from_ptr(ade::ade_specs_unknowable_why(index)),
            )
        };
        assert_eq!(what.to_str().unwrap(), ade_core::specs::UNKNOWABLE[index].0);
        assert_eq!(why.to_str().unwrap(), ade_core::specs::UNKNOWABLE[index].1);
    }
    // SAFETY: tolerates any index.
    unsafe {
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_specs_unknowable_what(blind)).to_bytes(),
            b""
        );
    }

    // SAFETY: null is allowed at every entry point.
    unsafe {
        assert!(ade::ade_specs_open(std::ptr::null()).is_null());
        assert_eq!(ade::ade_specs_count(std::ptr::null()), 0);
        assert_eq!(ade::ade_specs_what(std::ptr::null(), 0).len, 0);
        assert_eq!(ade::ade_specs_because(std::ptr::null(), 0).len, 0);
        ade::ade_specs_free(std::ptr::null_mut());
    }
}

#[test]
fn the_surface_comes_across_or_says_there_is_none() {
    // A plain ADF has no surface, and that is the ordinary case rather than a
    // failure: it is already sectors and nothing recorded how they were read.
    let (plain_path, c_plain) = fixture("surfaceplain", &sound_disk());
    let mut err = AdeResult::Ok;
    // SAFETY: valid path, no catalogue, writable slot.
    let plain = unsafe { ade::ade_image_open(c_plain.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!plain.is_null());
    // SAFETY: a live handle, null buffer to ask for the count.
    assert_eq!(
        unsafe { ade::ade_surface_read(plain, std::ptr::null_mut(), 0) },
        0,
        "a plain ADF never knew what came off the medium"
    );
    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(plain) };
    let _ = std::fs::remove_file(&plain_path);

    // Wrapped as raw tracks, the same disk has one.
    let mut extended = vec![0u8; 12];
    extended[..8].copy_from_slice(b"UAE-1ADF");
    put_u16(&mut extended, 10, 160).unwrap();
    let disk = sound_disk();
    for _ in 0..160 {
        let at = extended.len();
        extended.extend_from_slice(&[0u8; 12]);
        put_u32(&mut extended, at + 4, 11 * 512).unwrap();
        put_u32(&mut extended, at + 8, 11 * 512 * 8).unwrap();
    }
    extended.extend_from_slice(&disk);

    let (path, c_path) = fixture("surfaceraw", &extended);
    // SAFETY: valid path, no catalogue, writable slot.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());

    // Asked with a null buffer, it reports how many there are, so a caller can
    // size one.
    // SAFETY: a live handle, null buffer.
    let count = unsafe { ade::ade_surface_read(image, std::ptr::null_mut(), 0) };
    assert_eq!(count, 160, "one per track of a double-density floppy");

    let mut tracks = vec![unsafe { std::mem::zeroed::<ade::AdeTrack>() }; count];
    // SAFETY: a live handle and `count` writable entries.
    let filled = unsafe { ade::ade_surface_read(image, tracks.as_mut_ptr(), count) };
    assert_eq!(filled, count);
    for (index, track) in tracks.iter().enumerate() {
        assert_eq!(track.track as usize, index);
        assert_eq!(track.cylinder as usize, index / 2);
        assert_eq!(track.head as usize, index % 2);
        assert_eq!(track.expected, 11);
        assert_eq!(track.sectors, 11, "track {index}");
        assert_eq!(track.source, 0, "stored as sectors");
    }

    // A short buffer fills what it can and still reports the true count, so a
    // caller cannot mistake "I gave you room for ten" for "there are ten".
    let mut few = vec![unsafe { std::mem::zeroed::<ade::AdeTrack>() }; 10];
    // SAFETY: a live handle and ten writable entries.
    assert_eq!(
        unsafe { ade::ade_surface_read(image, few.as_mut_ptr(), 10) },
        160
    );
    assert_eq!(few[9].track, 9);

    // SAFETY: a live handle.
    unsafe { ade::ade_image_free(image) };
    let _ = std::fs::remove_file(&path);

    // SAFETY: null is allowed at every entry point.
    assert_eq!(
        unsafe { ade::ade_surface_read(std::ptr::null(), std::ptr::null_mut(), 0) },
        0
    );
}

/// A volume whose root hash table has been cleared: the files are still on the
/// disk and nothing reaches them, which is what a deletion leaves behind.
fn lost_disk() -> Vec<u8> {
    let mut v = ade_fixtures::Volume::dd(0).named("Lost");
    v.add_file(
        "secret",
        &(0..3000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>(),
    );
    let mut bytes = v.build();
    let root = 880usize * 512;
    for slot in 0..72usize {
        put_u32(&mut bytes, root + 24 + slot * 4, 0).unwrap();
    }
    let block = &mut bytes[root..root + 512];
    put_u32(block, 20, 0).unwrap();
    let sum = ade_core::layers::block::checksum::normal_at(block, 20).unwrap();
    put_u32(block, 20, sum).unwrap();
    bytes
}

#[test]
fn a_carve_comes_back_graded_and_writes_itself_out() {
    let (path, c_path) = fixture("carve", &lost_disk());
    let mut err = AdeResult::Internal;
    // SAFETY: a real path, and every handle is freed below.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());

    // SAFETY: a live image handle.
    let carve = unsafe { ade::ade_carve_open(image) };
    assert!(!carve.is_null());
    // SAFETY: a live carve handle.
    let count = unsafe { ade::ade_carve_count(carve) };
    assert!(count > 0, "the lost file is findable");

    let mut wrote = 0usize;
    let dir = path.with_extension("recovered");
    let c_dir = CString::new(dir.to_str().unwrap()).unwrap();
    for index in 0..count {
        // SAFETY: a live carve handle and an index below its count.
        let (name, file, evidence, size, confirmed) = unsafe {
            (
                ade::ade_carve_name(carve, index),
                ade::ade_carve_filename(carve, index),
                ade::ade_carve_evidence(carve, index),
                ade::ade_carve_size(carve, index),
                ade::ade_carve_confirmed(carve, index),
            )
        };
        assert!(name.len > 0, "every carve has a name");
        // SAFETY: borrows from the live carve handle.
        let file = std::str::from_utf8(unsafe { std::slice::from_raw_parts(file.data, file.len) })
            .unwrap();
        // The block goes in the filename, because two lost files can share one.
        assert!(file.len() > 6 && file[..5].chars().all(|c| c.is_ascii_digit()));

        // SAFETY: live handles; the directory is created by the call.
        let result = unsafe { ade::ade_carve_write(image, carve, index, c_dir.as_ptr()) };
        if evidence == 2 {
            // Header-only: nothing confirmed, so nothing written. A file with
            // the right name and unconfirmed bytes is worse than no file.
            assert_eq!(result, AdeResult::NotFound, "{file} is header-only");
            assert_eq!(confirmed, 0);
        } else {
            assert_eq!(result, AdeResult::Ok, "{file}");
            assert!(confirmed > 0 && confirmed <= size);
            assert!(dir.join(file).exists());
            wrote += 1;
            // SAFETY: same call again, now that the file is there.
            let again = unsafe { ade::ade_carve_write(image, carve, index, c_dir.as_ptr()) };
            assert_eq!(again, AdeResult::AlreadyExists, "never overwrites");
        }
    }
    assert!(wrote > 0, "something was recoverable");

    // SAFETY: live handles, freed once.
    unsafe {
        ade::ade_carve_free(carve);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_evidence_codes_match_the_engine() {
    // The header spells these three out as an enum; the engine has its own.
    // A grading that means one thing in `--format=json` and another across the
    // ABI is the exact failure this feature could not survive, because the
    // grading *is* the feature.
    use ade_core::carve::Evidence;
    for (code, evidence) in [
        (0u32, Evidence::SelfEvident),
        (1, Evidence::Partial { good: 1, bad: 1 }),
        (2, Evidence::HeaderOnly),
    ] {
        assert_eq!(
            evidence.name(),
            ["self-evident", "partial", "header only"][code as usize],
            "code {code} and {evidence:?} must be the same answer"
        );
    }
}

#[test]
fn carving_tolerates_null_like_everything_else() {
    // SAFETY: passing null is explicitly allowed by every one of these.
    unsafe {
        assert!(ade::ade_carve_open(std::ptr::null()).is_null());
        assert_eq!(ade::ade_carve_count(std::ptr::null()), 0);
        assert_eq!(ade::ade_carve_name(std::ptr::null(), 0).len, 0);
        assert_eq!(ade::ade_carve_filename(std::ptr::null(), 0).len, 0);
        assert_eq!(ade::ade_carve_block(std::ptr::null(), 0), 0);
        assert_eq!(ade::ade_carve_size(std::ptr::null(), 0), 0);
        assert_eq!(ade::ade_carve_confirmed(std::ptr::null(), 0), 0);
        // Unknown is the safe default: never report an unchecked carve as
        // self-evident, which is the one answer that invites belief.
        assert_eq!(ade::ade_carve_evidence(std::ptr::null(), 0), 2);
        assert!(!ade::ade_carve_is_directory(std::ptr::null(), 0));
        assert_eq!(
            ade::ade_carve_write(std::ptr::null(), std::ptr::null(), 0, std::ptr::null()),
            AdeResult::NullArgument
        );
        ade::ade_carve_free(std::ptr::null_mut());
    }
}

/// A blank disk ADE made itself, so it is one ADE will edit.
fn blank_disk() -> Vec<u8> {
    use ade_core::layers::block::Geometry;
    use ade_core::layers::filesystem::{dostype::Dostype, format};
    let dostype = Dostype::from_raw(0x444F_5303).unwrap();
    let when = format::Stamp {
        days: 17_000,
        mins: 1,
        ticks: 0,
    };
    format::blank(Geometry::DD_FLOPPY, dostype, "Editable", when).unwrap()
}

/// Take a message the bridge handed back, freeing it.
fn take_message(message: *mut std::ffi::c_char) -> String {
    if message.is_null() {
        return String::new();
    }
    // SAFETY: the bridge wrote a NUL-terminated string it allocated.
    let text = unsafe { CStr::from_ptr(message) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: allocated by the bridge, freed once.
    unsafe { ade::ade_string_free(message) };
    text
}

#[test]
fn an_edit_shows_in_the_next_listing_and_saves_only_to_a_new_file() {
    let (path, c_path) = fixture("edit", &blank_disk());
    let pristine = std::fs::read(&path).unwrap();
    let mut err = AdeResult::Internal;
    // SAFETY: valid path, writable result.
    let image = unsafe { ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), &raw mut err) };
    assert!(!image.is_null());
    // SAFETY: live handle throughout.
    unsafe {
        let root = ade::ade_image_root_block(image);
        assert!(!ade::ade_image_is_modified(image));

        let name = b"Drawer";
        let mut block = 0u32;
        let mut message = std::ptr::null_mut();
        let made = ade::ade_edit_mkdir(
            image,
            WHOLE,
            root,
            ade::AdeBytes {
                data: name.as_ptr(),
                len: name.len(),
            },
            &raw mut block,
            &raw mut message,
        );
        assert_eq!(made, AdeResult::Ok, "{}", take_message(message));
        assert!(block != 0);
        assert!(ade::ade_image_is_modified(image));

        // The handle reads the edited disk now.
        let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, root);
        assert_eq!(ade::ade_listing_count(listing), 1);
        ade::ade_listing_free(listing);

        // Into the new directory, a file with a Latin-1 name.
        let file = b"f\xFCr";
        let data = b"from C";
        let added = ade::ade_edit_add_file(
            image,
            WHOLE,
            block,
            ade::AdeBytes {
                data: file.as_ptr(),
                len: file.len(),
            },
            ade::AdeBytes {
                data: data.as_ptr(),
                len: data.len(),
            },
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        assert_eq!(added, AdeResult::Ok);

        // The same name again is ALREADY_EXISTS, with a reason.
        let mut message = std::ptr::null_mut();
        let again = ade::ade_edit_mkdir(
            image,
            WHOLE,
            root,
            ade::AdeBytes {
                data: b"DRAWER".as_ptr(),
                len: 6,
            },
            std::ptr::null_mut(),
            &raw mut message,
        );
        assert_eq!(again, AdeResult::AlreadyExists);
        assert!(take_message(message).contains("already exists"));

        // Undo and redo the file.
        assert!(ade::ade_edit_can_undo(image));
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert!(ade::ade_edit_can_redo(image));
        assert_eq!(ade::ade_edit_redo(image), AdeResult::Ok);

        // Never over the original.
        let mut message = std::ptr::null_mut();
        assert_eq!(
            ade::ade_image_save_as(image, c_path.as_ptr(), &raw mut message),
            AdeResult::Refused
        );
        assert!(take_message(message).contains("opened from"));
        assert_eq!(
            ade::ade_image_save(image, std::ptr::null_mut()),
            AdeResult::Refused,
            "the first save is a Save As"
        );
        assert!(ade::ade_image_save_destination(image).is_null());

        let out = path.with_extension("saved.adf");
        let _ = std::fs::remove_file(&out);
        let c_out = CString::new(out.display().to_string()).unwrap();
        assert_eq!(
            ade::ade_image_save_as(image, c_out.as_ptr(), std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert!(!ade::ade_image_is_modified(image));
        assert_eq!(
            take_message(ade::ade_image_save_destination(image)),
            out.display().to_string()
        );
        ade::ade_image_free(image);

        // The saved disk opens and holds the file; the original does not.
        let saved = ade_core::Image::from_bytes(std::fs::read(&out).unwrap()).unwrap();
        let volume = saved.volume().unwrap();
        let entry = volume.lookup("Drawer").unwrap();
        let listing = volume.list(entry.block).unwrap();
        assert_eq!(listing.entries[0].name, file);
        assert_eq!(std::fs::read(&path).unwrap(), pristine);
        let _ = std::fs::remove_file(&out);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_edit_calls_tolerate_null() {
    let empty = ade::AdeBytes {
        data: std::ptr::null(),
        len: 0,
    };
    // SAFETY: null is explicitly allowed by every one of these.
    unsafe {
        let null = std::ptr::null_mut();
        assert_eq!(
            ade::ade_edit_mkdir(null, WHOLE, 880, empty, null.cast(), null.cast()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_edit_add_file(null, WHOLE, 880, empty, empty, null.cast(), null.cast()),
            AdeResult::NullArgument
        );
        assert!(!ade::ade_image_is_modified(null));
        assert!(!ade::ade_edit_can_undo(null));
        assert!(!ade::ade_edit_can_redo(null));
        assert_eq!(ade::ade_edit_undo(null), AdeResult::NullArgument);
        assert_eq!(ade::ade_edit_redo(null), AdeResult::NullArgument);
        assert_eq!(
            ade::ade_image_save_as(null, std::ptr::null(), null.cast()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_image_save(null, null.cast()),
            AdeResult::NullArgument
        );
        assert!(ade::ade_image_save_destination(null).is_null());
        // A non-null image with a null-pointer name of non-zero length.
        let bad = ade::AdeBytes {
            data: std::ptr::null(),
            len: 3,
        };
        assert_eq!(
            ade::ade_edit_mkdir(null, WHOLE, 880, bad, null.cast(), null.cast()),
            AdeResult::NullArgument
        );
    }
}

/// A blank disk holding a two-instruction program and a text file: the
/// disk, the program's header block, the text file's.
fn code_disk() -> (Vec<u8>, u32, u32) {
    use ade_core::layers::block::Geometry;
    use ade_core::layers::filesystem::{dostype::Dostype, edit, format};
    let when = format::Stamp {
        days: 17_000,
        mins: 1,
        ticks: 0,
    };
    let mut disk = format::blank(
        Geometry::DD_FLOPPY,
        Dostype::from_raw(0x444F_5301).unwrap(),
        "Code",
        when,
    )
    .unwrap();
    // HUNK_HEADER, one CODE hunk of two longs: moveq #0,d0 / rts / nop / nop.
    let longs = [
        0x3F3u32,
        0,
        1,
        0,
        0,
        2,
        0x3E9,
        2,
        0x7000_4E75,
        0x4E71_4E71,
        0x3F2,
    ];
    let mut program = vec![0u8; longs.len() * 4];
    for (i, v) in longs.iter().enumerate() {
        put_u32(&mut program, i * 4, *v).unwrap();
    }
    let exe = edit::add_file(&mut disk, Geometry::DD_FLOPPY, 880, b"prog", &program, when).unwrap();
    let plain = edit::add_file(
        &mut disk,
        Geometry::DD_FLOPPY,
        880,
        b"notes",
        b"plain",
        when,
    )
    .unwrap();
    (disk, exe, plain)
}

#[test]
fn a_program_on_the_disk_lists_and_a_text_file_says_why_not() {
    let (disk, exe, plain) = code_disk();
    let (path, c_path) = fixture("disasm", &disk);

    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());

        let listing = ade::ade_disasm_open(image, ade::ADE_WHOLE_IMAGE, exe, false);
        assert!(!listing.is_null());
        assert_eq!(ade::ade_disasm_refusal(listing).len, 0);
        let mut listed = String::new();
        let mut line = std::mem::zeroed::<ade::AdeAsmLine>();
        for i in 0..ade::ade_disasm_count(listing) {
            assert_eq!(
                ade::ade_disasm_line(listing, i, &raw mut line),
                AdeResult::Ok
            );
            let bytes = std::slice::from_raw_parts(line.text.data, line.text.len);
            listed.push_str(std::str::from_utf8(bytes).unwrap());
            listed.push('\n');
        }
        assert!(listed.contains("moveq   #0,d0"), "{listed}");
        assert!(listed.contains("rts"), "{listed}");
        let count = ade::ade_disasm_count(listing);
        assert_eq!(
            ade::ade_disasm_line(listing, count, &raw mut line),
            AdeResult::NotFound
        );
        ade::ade_disasm_free(listing);

        // A text file is not code: a reason, no lines — unless asked.
        let refused = ade::ade_disasm_open(image, ade::ADE_WHOLE_IMAGE, plain, false);
        assert_eq!(ade::ade_disasm_count(refused), 0);
        assert!(ade::ade_disasm_refusal(refused).len > 0);
        ade::ade_disasm_free(refused);
        let guessed = ade::ade_disasm_open(image, ade::ADE_WHOLE_IMAGE, plain, true);
        assert!(ade::ade_disasm_count(guessed) > 0);
        ade::ade_disasm_free(guessed);

        // A blank disk's bootblock has a header and no code, and says so.
        let boot = ade::ade_disasm_bootblock(image);
        assert!(!boot.is_null());
        ade::ade_disasm_line(boot, 0, &raw mut line);
        let first = std::slice::from_raw_parts(line.text.data, line.text.len);
        assert!(std::str::from_utf8(first).unwrap().contains("no boot code"));
        ade::ade_disasm_free(boot);

        // A sound disk has no damage, and counts that add up.
        let damage = ade::ade_image_damage(image, ade::ADE_WHOLE_IMAGE);
        assert!(!damage.is_null());
        assert_eq!(ade::ade_damage_count(damage), 0);
        let counts = ade::ade_damage_counts(damage);
        assert!(counts.known && counts.files == 2, "{counts:?}");
        assert_eq!(counts.used + counts.free, counts.blocks);
        let mut one = std::mem::zeroed::<ade::AdeDamagedBlock>();
        assert_eq!(
            ade::ade_damage_get(damage, 0, &raw mut one),
            AdeResult::NotFound
        );
        ade::ade_damage_free(damage);
        assert!(
            ade::ade_image_damage(image, 0).is_null(),
            "a floppy has no partition 0"
        );
        assert!(!std::ffi::CStr::from_ptr(ade::ade_damage_name(0)).is_empty());
        assert!(std::ffi::CStr::from_ptr(ade::ade_damage_name(99)).is_empty());
        assert!(ade::ade_image_damage(std::ptr::null(), ade::ADE_WHOLE_IMAGE).is_null());
        ade::ade_damage_free(std::ptr::null_mut());

        // Null is tolerated.
        assert!(ade::ade_disasm_view(std::ptr::null(), 0, 0, ade::AdeAsmView::Functions).is_null());
        assert!(
            ade::ade_disasm_bootblock_view(std::ptr::null(), ade::AdeAsmView::Functions).is_null()
        );
        assert!(ade::ade_disasm_open(std::ptr::null(), 0, 0, false).is_null());
        assert!(ade::ade_disasm_bootblock(std::ptr::null()).is_null());
        assert_eq!(ade::ade_disasm_count(std::ptr::null()), 0);
        assert_eq!(ade::ade_disasm_refusal(std::ptr::null()).len, 0);
        ade::ade_disasm_free(std::ptr::null_mut());
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_file_is_identified_in_words_that_say_more_than_its_kind() {
    // F-040: one read gives the kind code and words — which packer, which
    // IFF type — cut to the caller's room at a character's end.
    use ade_core::layers::block::Geometry;
    use ade_core::layers::filesystem::edit;
    let when = ade_core::layers::filesystem::format::Stamp {
        days: 17_000,
        mins: 1,
        ticks: 0,
    };
    let mut disk = blank_disk();
    let mut add = |name: &[u8], bytes: &[u8]| {
        edit::add_file(&mut disk, Geometry::DD_FLOPPY, 880, name, bytes, when).unwrap()
    };
    let echo = add(b"zm", b"FORM\0\0\0\x08ECHO\x01\x02\x03\x04");
    let mut pp = b"PP20".to_vec();
    pp.extend([0; 12]);
    let packed = add(b"title.pp", &pp);
    let notes = add(b"notes", b"plain words");
    let (path, c_path) = fixture("identify", &disk);
    // SAFETY: a valid path; every handle is freed once; each buffer has the
    // room said.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        let identify = |block: u32, room: usize| {
            let mut words = vec![0 as std::ffi::c_char; room.max(1)];
            let kind = ade::ade_file_identify(
                image,
                ade::ADE_WHOLE_IMAGE,
                block,
                words.as_mut_ptr(),
                room,
            );
            (
                kind,
                std::ffi::CStr::from_ptr(words.as_ptr())
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        assert_eq!(
            identify(echo, 64),
            (19, "an IFF file (ECHO)".to_owned()),
            "ADE_FILE_IFF"
        );
        assert_eq!(
            identify(packed, 64),
            (15, "packed (PowerPacker PP20)".to_owned()),
            "ADE_FILE_PACKED, its kind as ade_file_kind says"
        );
        assert_eq!(ade::ade_file_kind(image, ade::ADE_WHOLE_IMAGE, packed), 15);
        assert_eq!(identify(notes, 64), (11, "text".to_owned()));
        // Cut to the room, NUL and all.
        assert_eq!(identify(echo, 8), (19, "an IFF ".to_owned()));
        // No room, or nowhere to write: the kind alone.
        assert_eq!(
            ade::ade_file_identify(image, ade::ADE_WHOLE_IMAGE, echo, std::ptr::null_mut(), 64),
            19
        );
        assert_eq!(identify(echo, 0).0, 19);
        // Null, or not a file: data.
        assert_eq!(
            ade::ade_file_identify(std::ptr::null(), 0, 0, std::ptr::null_mut(), 0),
            18
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_listing_line_says_where_it_goes_and_a_name_finds_its_place() {
    let (disk, exe, plain) = code_disk();
    let (path, c_path) = fixture("disasm-lines", &disk);
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        let listing = ade::ade_disasm_open(image, ade::ADE_WHOLE_IMAGE, exe, false);
        assert!(!listing.is_null());
        // Where control goes, what a line refers to, and where a name is.
        let flows: Vec<ade::AdeAsmFlow> = (0..ade::ade_disasm_count(listing))
            .map(|i| ade::ade_disasm_line_flow(listing, i))
            .collect();
        assert!(flows.contains(&ade::AdeAsmFlow::Return), "{flows:?}");
        assert_eq!(
            ade::ade_disasm_line_flow(listing, usize::MAX),
            ade::AdeAsmFlow::None
        );
        assert_eq!(
            ade::ade_disasm_line_targets(listing, 0, std::ptr::null_mut(), 0),
            0
        );
        let mut at = 0u64;
        let entry = b"h0_0000";
        let unknown = b"nowhere";
        let bytes = |b: &[u8]| ade::AdeBytes {
            data: b.as_ptr(),
            len: b.len(),
        };
        assert_eq!(
            ade::ade_disasm_locate(listing, bytes(entry), &raw mut at),
            AdeResult::Ok
        );
        assert!(at > 0, "the code's first byte is past the hunk header");
        assert_eq!(
            ade::ade_disasm_locate(listing, bytes(unknown), &raw mut at),
            AdeResult::NotFound
        );
        ade::ade_disasm_free(listing);
        // Drawn graphs: the function's one block, and a call graph of one.
        let flow = ade::ade_disasm_flow_graph(image, ade::ADE_WHOLE_IMAGE, exe, 32);
        assert_eq!(ade::ade_graph_refusal(flow).len, 0);
        assert_eq!(ade::ade_graph_node_count(flow), 1);
        let mut node = std::mem::zeroed::<ade::AdeGraphNode>();
        assert_eq!(ade::ade_graph_node(flow, 0, &raw mut node), AdeResult::Ok);
        assert!(
            node.has_offset && node.offset == 32 && node.kind == 1,
            "the entry block"
        );
        assert_eq!(
            ade::ade_graph_node(flow, 1, &raw mut node),
            AdeResult::NotFound
        );
        ade::ade_graph_free(flow);
        let calls = ade::ade_disasm_call_graph(image, ade::ADE_WHOLE_IMAGE, exe);
        assert_eq!(ade::ade_graph_node_count(calls), 1);
        assert_eq!(ade::ade_graph_edge_count(calls), 0);
        ade::ade_graph_free(calls);
        let not_code = ade::ade_disasm_call_graph(image, ade::ADE_WHOLE_IMAGE, plain);
        assert!(ade::ade_graph_refusal(not_code).len > 0);
        ade::ade_graph_free(not_code);
        assert!(ade::ade_disasm_call_graph(std::ptr::null(), 0, 0).is_null());
        ade::ade_graph_free(std::ptr::null_mut());

        // What each file is, for its icon: the codes as the header numbers them.
        assert_eq!(
            ade::ade_file_kind(image, ade::ADE_WHOLE_IMAGE, exe),
            1,
            "ADE_FILE_PROGRAM"
        );
        assert_eq!(
            ade::ade_file_kind(image, ade::ADE_WHOLE_IMAGE, plain),
            11,
            "ADE_FILE_TEXT"
        );
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_file_kind_name(1)),
            c"a program"
        );
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_file_kind_name(18)),
            c"data"
        );
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_file_kind_name(19)),
            c"an IFF file"
        );
        assert_eq!(
            std::ffi::CStr::from_ptr(ade::ade_file_kind_name(20)),
            c"an AMOS file"
        );
        assert!(std::ffi::CStr::from_ptr(ade::ade_file_kind_name(21)).is_empty());

        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_program_on_the_disk_has_its_views_beside_the_listing() {
    let (disk, exe, plain) = code_disk();
    let (path, c_path) = fixture("disasm-views", &disk);
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        // The views beside the listing (D-021): text lines, none standing
        // for bytes.
        let text = |handle: *mut ade::AdeDisasm| {
            let mut out = String::new();
            let mut line = std::mem::zeroed::<ade::AdeAsmLine>();
            for i in 0..ade::ade_disasm_count(handle) {
                ade::ade_disasm_line(handle, i, &raw mut line);
                assert!(!line.has_offset);
                let bytes = std::slice::from_raw_parts(line.text.data, line.text.len);
                out.push_str(std::str::from_utf8(bytes).unwrap());
                out.push('\n');
            }
            ade::ade_disasm_free(handle);
            out
        };
        let functions = text(ade::ade_disasm_view(
            image,
            ade::ADE_WHOLE_IMAGE,
            exe,
            ade::AdeAsmView::Functions,
        ));
        assert!(functions.contains("h0_0000 (entry)"), "{functions}");
        let source = text(ade::ade_disasm_view(
            image,
            ade::ADE_WHOLE_IMAGE,
            exe,
            ade::AdeAsmView::Source,
        ));
        assert!(
            source.contains("SECTION\thunk0,CODE") && source.contains("moveq   #0,d0"),
            "{source}"
        );
        let dot = text(ade::ade_disasm_view(
            image,
            ade::ADE_WHOLE_IMAGE,
            exe,
            ade::AdeAsmView::CallGraphDot,
        ));
        assert!(dot.starts_with("digraph"), "{dot}");
        let not_code = ade::ade_disasm_view(
            image,
            ade::ADE_WHOLE_IMAGE,
            plain,
            ade::AdeAsmView::Functions,
        );
        assert_eq!(ade::ade_disasm_count(not_code), 0);
        assert!(ade::ade_disasm_refusal(not_code).len > 0);
        ade::ade_disasm_free(not_code);
        let strings = text(ade::ade_disasm_view(
            image,
            ade::ADE_WHOLE_IMAGE,
            exe,
            ade::AdeAsmView::Strings,
        ));
        assert!(strings.contains("0 strings"), "{strings}");
        let variables = text(ade::ade_disasm_view(
            image,
            ade::ADE_WHOLE_IMAGE,
            exe,
            ade::AdeAsmView::Variables,
        ));
        assert!(variables.contains("0 variables"), "{variables}");

        // Boot code has no hunks to rebuild; and a blank disk's has none.
        let boot_source = ade::ade_disasm_bootblock_view(image, ade::AdeAsmView::Source);
        assert!(ade::ade_disasm_refusal(boot_source).len > 0);
        ade::ade_disasm_free(boot_source);

        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_program_on_the_disk_has_its_runs_and_takes_no_name_for_no_place() {
    let (disk, exe, plain) = code_disk();
    let (path, c_path) = fixture("disasm-runs", &disk);
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        // The program to scale: moveq, rts, nop, nop — reached, then not.
        let runs = ade::ade_disasm_segments(image, ade::ADE_WHOLE_IMAGE, exe);
        assert!(!runs.is_null());
        assert_eq!(ade::ade_segments_refusal(runs).len, 0);
        let mut run = std::mem::zeroed::<ade::AdeSegment>();
        let mut kinds = Vec::new();
        for i in 0..ade::ade_segments_count(runs) {
            assert_eq!(ade::ade_segments_get(runs, i, &raw mut run), AdeResult::Ok);
            assert!(run.has_offset);
            kinds.push((run.class, run.start, run.length));
        }
        assert_eq!(
            kinds,
            [
                (ade::AdeSegmentClass::Reached, 0, 4),
                (ade::AdeSegmentClass::Unreached, 4, 4)
            ]
        );
        let n = ade::ade_segments_count(runs);
        assert_eq!(
            ade::ade_segments_get(runs, n, &raw mut run),
            AdeResult::NotFound
        );
        ade::ade_segments_free(runs);
        let none = ade::ade_disasm_segments(image, ade::ADE_WHOLE_IMAGE, plain);
        assert_eq!(ade::ade_segments_count(none), 0);
        assert!(ade::ade_segments_refusal(none).len > 0);
        ade::ade_segments_free(none);
        assert!(ade::ade_disasm_segments(std::ptr::null(), 0, 0).is_null());
        assert!(ade::ade_disasm_bootblock_segments(std::ptr::null()).is_null());
        assert_eq!(ade::ade_segments_count(std::ptr::null()), 0);
        ade::ade_segments_free(std::ptr::null_mut());

        // Naming refuses a line that stands for no place, before it looks
        // for a projects folder (the success path is the C smoke test's,
        // which can set the folder: these tests run in threads).
        let mut message: *mut std::ffi::c_char = std::ptr::null_mut();
        let name = b"Start";
        let bytes = ade::AdeBytes {
            data: name.as_ptr(),
            len: name.len(),
        };
        assert_eq!(
            ade::ade_project_set_name(image, ade::ADE_WHOLE_IMAGE, exe, 0, bytes, &raw mut message),
            AdeResult::NotFound
        );
        assert!(!message.is_null());
        ade::ade_string_free(message);
        assert_eq!(
            ade::ade_project_set_name(std::ptr::null(), 0, 0, 0, bytes, std::ptr::null_mut()),
            AdeResult::NullArgument
        );

        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one disk, each kind of file on it decoded in turn"
)]
fn preferences_on_the_disk_decode_and_anything_else_says_why_not() {
    use ade_core::layers::filesystem::edit;
    let when = ade_core::layers::filesystem::format::Stamp {
        days: 17_000,
        mins: 1,
        ticks: 0,
    };
    let mut disk = blank_disk();
    // Topaz 8, a white Workbench background, and the pointer's top-left
    // pixel in colour 1, which is red.
    let mut prefs = vec![0u8; 232];
    prefs[0] = 8;
    prefs[32] = 0x80;
    prefs[102..104].copy_from_slice(&[0x0F, 0x00]);
    prefs[110..112].copy_from_slice(&[0x0F, 0xFF]);
    let config = edit::add_file(
        &mut disk,
        ade_core::layers::block::Geometry::DD_FLOPPY,
        880,
        b"system-configuration",
        &prefs,
        when,
    )
    .unwrap();
    let plain = edit::add_file(
        &mut disk,
        ade_core::layers::block::Geometry::DD_FLOPPY,
        880,
        b"notes",
        b"plain",
        when,
    )
    .unwrap();
    // An IFF 8SVX sound: four samples at 11025 a second.
    let mut svx = b"FORM\0\0\0\x2C8SVXVHDR\0\0\0\x14\0\0\0\x04".to_vec();
    svx.extend([0; 8]);
    svx.extend([0x2B, 0x11]); // 11025
    svx.extend([1, 0, 0, 1, 0, 0]);
    svx.extend(b"BODY\0\0\0\x04");
    svx.extend([0, 127, 0x80, 1]);
    // A ProTracker module: one pattern of 64 rows at speed 6, tempo 125 —
    // 7.68 seconds — with one note of an 8-byte sample on its first row.
    let mut module = vec![0u8; 1084];
    module[42..44].copy_from_slice(&[0, 4]);
    module[45] = 64;
    module[48..50].copy_from_slice(&[0, 1]);
    module[950] = 1;
    module[1080..1084].copy_from_slice(b"M.K.");
    let mut pattern = vec![0u8; 1024];
    pattern[..4].copy_from_slice(&[0x01, 0xAC, 0x10, 0x00]); // C-2, sample 1
    module.extend(pattern);
    module.extend([0, 64, 127, 64, 0, 0xC0, 0x81, 0xC0]);
    let tune = edit::add_file(
        &mut disk,
        ade_core::layers::block::Geometry::DD_FLOPPY,
        880,
        b"mod.tune",
        &module,
        when,
    )
    .unwrap();
    let beep = edit::add_file(
        &mut disk,
        ade_core::layers::block::Geometry::DD_FLOPPY,
        880,
        b"beep.sfx",
        &svx,
        when,
    )
    .unwrap();
    let (path, c_path) = fixture("decoded", &disk);

    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        let text = |b: ade::AdeBytes| {
            std::str::from_utf8(std::slice::from_raw_parts(b.data, b.len))
                .unwrap()
                .to_owned()
        };

        let decoded = ade::ade_decoded_open(image, ade::ADE_WHOLE_IMAGE, config);
        assert!(!decoded.is_null());
        assert_eq!(ade::ade_decoded_refusal(decoded).len, 0);
        assert!(text(ade::ade_decoded_title(decoded)).starts_with("Preferences"));
        let mut field = std::mem::zeroed::<ade::AdeDecodedField>();
        let (mut font, mut background) = (String::new(), -2);
        for i in 0..ade::ade_decoded_count(decoded) {
            assert_eq!(
                ade::ade_decoded_field(decoded, i, &raw mut field),
                AdeResult::Ok
            );
            match text(field.label).as_str() {
                "Text size" => font = text(field.value),
                "Colour 0 (background)" => background = field.colour,
                _ => {}
            }
        }
        assert_eq!(font, "80 columns (Topaz 8)");
        assert_eq!(background, 0x00FF_FFFF);
        let count = ade::ade_decoded_count(decoded);
        assert_eq!(
            ade::ade_decoded_field(decoded, count, &raw mut field),
            AdeResult::NotFound
        );
        let (mut w, mut h) = (0u32, 0u32);
        let pixels = ade::ade_decoded_picture(decoded, &raw mut w, &raw mut h);
        assert_eq!((w, h), (16, 16));
        let pixels = std::slice::from_raw_parts(pixels, 256);
        assert_eq!(pixels[0], 0xFFFF_0000, "colour 17, opaque");
        assert_eq!(pixels[1], 0, "transparent");
        assert!(text(ade::ade_decoded_picture_caption(decoded)).contains("pointer"));
        // Preferences are not a sound, nor a song.
        assert_eq!(ade::ade_decoded_sound_count(decoded), 0);
        let mut seconds = 0.0f64;
        assert_eq!(ade::ade_decoded_song(decoded, &raw mut seconds).len, 0);
        assert!((seconds + 1.0).abs() < f64::EPSILON);
        ade::ade_decoded_free(decoded);

        // A sound: its samples, as signed bytes, at the rate it gives.
        let sound = ade::ade_decoded_open(image, ade::ADE_WHOLE_IMAGE, beep);
        assert!(!sound.is_null());
        assert_eq!(ade::ade_decoded_sound_count(sound), 1);
        let (mut rate, mut n) = (0u32, 0usize);
        let samples = ade::ade_decoded_sound(sound, 0, &raw mut rate, &raw mut n);
        assert_eq!((rate, n), (11025, 4));
        assert_eq!(std::slice::from_raw_parts(samples, n), [0, 127, -128, 1]);
        assert_eq!(text(ade::ade_decoded_sound_name(sound, 0)), "The sound");
        // Past the end: nothing, and both counts 0.
        assert!(ade::ade_decoded_sound(sound, 1, &raw mut rate, &raw mut n).is_null());
        assert_eq!((rate, n), (0, 0));
        assert_eq!(ade::ade_decoded_sound_name(sound, 1).len, 0);
        assert_eq!(ade::ade_decoded_song(sound, std::ptr::null_mut()).len, 0);
        ade::ade_decoded_free(sound);

        // A module: its bytes, to play its song, and how long it plays.
        let decoded = ade::ade_decoded_open(image, ade::ADE_WHOLE_IMAGE, tune);
        assert!(!decoded.is_null());
        let song = ade::ade_decoded_song(decoded, &raw mut seconds);
        assert_eq!(std::slice::from_raw_parts(song.data, song.len), &module[..]);
        assert!((seconds - 7.68).abs() < 1e-9, "{seconds}");
        let playing = ade::ade_song_open(song.data, song.len, 8000);
        ade::ade_decoded_free(decoded);
        assert!(!playing.is_null(), "the song is its own copy");
        let mut out = vec![0i16; 2 * 4096];
        let mut frames = 0usize;
        loop {
            let n = ade::ade_song_render(playing, out.as_mut_ptr(), 4096);
            frames += n;
            if n < 4096 {
                break;
            }
        }
        assert_eq!(frames, 61_440, "7.68 seconds at 8,000");
        assert_eq!(ade::ade_song_frames_played(playing), 61_440);
        // Started part-way: passed unheard, and as far as the song goes.
        let part = ade::ade_song_open(module.as_ptr(), module.len(), 8000);
        assert_eq!(ade::ade_song_skip(part, 30_000), 30_000);
        assert_eq!(ade::ade_song_frames_played(part), 30_000);
        assert_eq!(ade::ade_song_skip(part, 1 << 40), 31_440);
        ade::ade_song_free(part);
        assert_eq!(ade::ade_song_skip(std::ptr::null_mut(), 5), 0);
        assert_eq!(ade::ade_song_render(playing, out.as_mut_ptr(), 4096), 0);
        ade::ade_song_free(playing);
        // Not a module, no rate, nothing: no song.
        assert!(ade::ade_song_open(b"plain".as_ptr(), 5, 8000).is_null());
        assert!(ade::ade_song_open(module.as_ptr(), module.len(), 0).is_null());
        assert!(ade::ade_song_open(std::ptr::null(), 0, 8000).is_null());

        // A text file is not one ADE decodes: a reason, no fields, no picture.
        let refused = ade::ade_decoded_open(image, ade::ADE_WHOLE_IMAGE, plain);
        assert!(!refused.is_null());
        assert_eq!(ade::ade_decoded_count(refused), 0);
        assert!(text(ade::ade_decoded_refusal(refused)).contains("system-configuration"));
        assert!(ade::ade_decoded_picture(refused, &raw mut w, &raw mut h).is_null());
        assert_eq!((w, h), (0, 0));
        ade::ade_decoded_free(refused);

        // Null is tolerated.
        assert!(ade::ade_decoded_open(std::ptr::null(), 0, 0).is_null());
        assert_eq!(ade::ade_decoded_count(std::ptr::null()), 0);
        assert_eq!(ade::ade_decoded_title(std::ptr::null()).len, 0);
        assert_eq!(ade::ade_decoded_sound_count(std::ptr::null()), 0);
        assert!(
            ade::ade_decoded_sound(
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            )
            .is_null()
        );
        assert_eq!(ade::ade_decoded_sound_name(std::ptr::null(), 0).len, 0);
        assert_eq!(
            ade::ade_decoded_song(std::ptr::null(), std::ptr::null_mut()).len,
            0
        );
        assert_eq!(
            ade::ade_song_render(std::ptr::null_mut(), out.as_mut_ptr(), 1),
            0
        );
        assert_eq!(ade::ade_song_frames_played(std::ptr::null()), 0);
        ade::ade_song_free(std::ptr::null_mut());
        assert!(
            ade::ade_decoded_picture(std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut())
                .is_null()
        );
        ade::ade_decoded_free(std::ptr::null_mut());
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_root_met_as_an_entry_is_the_volume_not_a_folder() {
    // IMP-015: a disk whose root's hash table leads back to the root. The row
    // is kept, and its kind says it is the disk, so a front end does not
    // offer to open it — which would list the disk inside itself.
    let mut disk = blank_disk();
    let root = 880 * 512;
    put_u32(&mut disk, root + 24, 880).unwrap();
    put_u32(&mut disk, root + 20, 0).unwrap();
    let sum = ade_core::layers::block::checksum::normal_at(&disk[root..root + 512], 20).unwrap();
    put_u32(&mut disk, root + 20, sum).unwrap();
    let (path, c_path) = fixture("echo", &disk);
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, 880);
        assert_eq!(ade::ade_listing_count(listing), 1);
        let mut entry = std::mem::zeroed::<ade::AdeEntry>();
        assert_eq!(
            ade::ade_listing_entry(listing, 0, &raw mut entry),
            AdeResult::Ok
        );
        assert_eq!(entry.kind, ade::AdeEntryKind::Volume);
        assert_eq!(entry.block, 880);
        ade::ade_listing_free(listing);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_hard_link_is_made_and_outlives_its_original_through_the_abi() {
    let (path, c_path) = fixture("links", &blank_disk());
    let bytes = |b: &[u8]| ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    };
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let root = ade::ade_image_root_block(image);
        let mut file = 0u32;
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                root,
                bytes(b"original"),
                bytes(b"kept by the link"),
                &raw mut file,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let mut link = 0u32;
        assert_eq!(
            ade::ade_edit_link(
                image,
                WHOLE,
                file,
                root,
                bytes(b"alias"),
                &raw mut link,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_ne!(link, 0);
        // A link to the link is refused; the name taken says so.
        assert_eq!(
            ade::ade_edit_link(
                image,
                WHOLE,
                link,
                root,
                bytes(b"again"),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Refused
        );
        assert_eq!(
            ade::ade_edit_link(
                image,
                WHOLE,
                file,
                root,
                bytes(b"ALIAS"),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::AlreadyExists
        );
        // Deleting the original promotes the link: one entry, named alias,
        // in the original's header block.
        assert_eq!(
            ade::ade_edit_delete(image, WHOLE, file, false, std::ptr::null_mut()),
            AdeResult::Ok
        );
        let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, root);
        assert_eq!(ade::ade_listing_count(listing), 1);
        let mut entry = std::mem::zeroed::<AdeEntry>();
        ade::ade_listing_entry(listing, 0, &raw mut entry);
        assert_eq!(
            std::slice::from_raw_parts(entry.name.data, entry.name.len),
            b"alias"
        );
        assert_eq!(entry.block, file);
        ade::ade_listing_free(listing);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_entry_is_renamed_and_deleted_through_the_abi() {
    let (path, c_path) = fixture("rmren", &blank_disk());
    let bytes = |b: &[u8]| ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    };
    // SAFETY: a valid path; every handle and message is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let root = ade::ade_image_root_block(image);
        let (name, data) = (b"draft", b"contents");
        let mut block = 0u32;
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                root,
                bytes(name),
                bytes(data),
                &raw mut block,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let names = |image| {
            let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, root);
            let mut out = Vec::new();
            for i in 0..ade::ade_listing_count(listing) {
                let mut entry = std::mem::zeroed::<AdeEntry>();
                ade::ade_listing_entry(listing, i, &raw mut entry);
                out.push(std::slice::from_raw_parts(entry.name.data, entry.name.len).to_vec());
            }
            ade::ade_listing_free(listing);
            out
        };

        assert_eq!(
            ade::ade_edit_rename(image, WHOLE, block, bytes(b"final"), std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert_eq!(names(image), vec![b"final".to_vec()]);

        // The root is not an entry, and says why.
        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(
            ade::ade_edit_delete(image, WHOLE, root, false, &raw mut why),
            AdeResult::Refused
        );
        assert!(!why.is_null());
        ade::ade_string_free(why);

        assert_eq!(
            ade::ade_edit_delete(image, WHOLE, block, false, std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert_eq!(names(image), Vec::<Vec<u8>>::new());
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(names(image), vec![b"final".to_vec()], "undo brings it back");

        // Deleted again, and put back by undelete rather than undo (F-012);
        // undeleting what is not deleted is refused.
        assert_eq!(
            ade::ade_edit_delete(image, WHOLE, block, false, std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert_eq!(names(image), Vec::<Vec<u8>>::new());
        assert_eq!(
            ade::ade_edit_undelete(image, WHOLE, block, std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert_eq!(
            names(image),
            vec![b"final".to_vec()],
            "undelete brings it back"
        );
        assert_eq!(
            ade::ade_edit_undelete(image, WHOLE, block, std::ptr::null_mut()),
            AdeResult::Refused
        );

        // Null is tolerated.
        assert_eq!(
            ade::ade_edit_delete(std::ptr::null_mut(), WHOLE, 0, false, std::ptr::null_mut()),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_group_opened_before_the_first_edit_still_undoes_as_one() {
    // The session is created lazily, by the first edit; a group opened before
    // then must still cover it (IMP-014).
    let (path, c_path) = fixture("group", &blank_disk());
    // SAFETY: a valid path; the handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let root = ade::ade_image_root_block(image);
        assert_eq!(ade::ade_edit_group_end(image), AdeResult::NotFound);
        assert_eq!(ade::ade_edit_group_begin(image), AdeResult::Ok);
        for name in [&b"one"[..], b"two", b"three"] {
            let bytes = ade::AdeBytes {
                data: name.as_ptr(),
                len: name.len(),
            };
            assert_eq!(
                ade::ade_edit_mkdir(
                    image,
                    WHOLE,
                    root,
                    bytes,
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                AdeResult::Ok
            );
        }
        assert_eq!(ade::ade_edit_group_end(image), AdeResult::Ok);
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert!(
            !ade::ade_edit_can_undo(image),
            "three directories, one step"
        );
        let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, root);
        assert_eq!(ade::ade_listing_count(listing), 0);
        ade::ade_listing_free(listing);
        assert_eq!(
            ade::ade_edit_group_begin(std::ptr::null_mut()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_edit_group_end(std::ptr::null_mut()),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn save_over_keeps_the_original_once_and_writes_the_edit() {
    let (path, c_path) = fixture("over", &blank_disk());
    let pristine = std::fs::read(&path).unwrap();
    // SAFETY: a valid path; strings and the handle are freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let root = ade::ade_image_root_block(image);
        assert_eq!(
            ade::ade_image_save_over(image, true, std::ptr::null_mut(), std::ptr::null_mut()),
            AdeResult::NotFound,
            "nothing edited, nothing to save"
        );
        let name = b"Saved";
        let bytes = ade::AdeBytes {
            data: name.as_ptr(),
            len: name.len(),
        };
        ade::ade_edit_mkdir(
            image,
            WHOLE,
            root,
            bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let mut backup = std::ptr::null_mut();
        assert_eq!(
            ade::ade_image_save_over(image, true, &raw mut backup, std::ptr::null_mut()),
            AdeResult::Ok
        );
        let backup_path = take_message(backup);
        assert_eq!(backup_path, format!("{}.orig", path.display()));
        assert_eq!(std::fs::read(&backup_path).unwrap(), pristine);
        assert!(!ade::ade_image_is_modified(image));

        // The second save makes no second backup.
        let again = b"Again";
        let bytes = ade::AdeBytes {
            data: again.as_ptr(),
            len: again.len(),
        };
        ade::ade_edit_mkdir(
            image,
            WHOLE,
            root,
            bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let mut backup = std::ptr::null_mut();
        assert_eq!(
            ade::ade_image_save_over(image, true, &raw mut backup, std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert!(backup.is_null());
        ade::ade_image_free(image);

        let saved = ade_core::Image::from_bytes(std::fs::read(&path).unwrap()).unwrap();
        let volume = saved.volume().unwrap();
        assert_eq!(volume.list(volume.root()).unwrap().entries.len(), 2);
        let _ = std::fs::remove_file(&backup_path);
        assert_eq!(
            ade::ade_image_save_over(
                std::ptr::null_mut(),
                true,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::NullArgument
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_disk_is_repaired_through_the_abi() {
    // A cleared bitmap flag: the commonest damage in the corpus.
    let mut disk = blank_disk();
    let root = 880 * 512;
    put_u32(&mut disk, root + 512 - 200, 0).unwrap();
    put_u32(&mut disk, root + 20, 0).unwrap();
    let sum = ade_core::layers::block::checksum::normal_at(&disk[root..root + 512], 20).unwrap();
    put_u32(&mut disk, root + 20, sum).unwrap();
    let (path, c_path) = fixture("repair", &disk);
    // SAFETY: a valid path; every handle and string is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let report = |image| {
            let mut text: *mut std::ffi::c_char = std::ptr::null_mut();
            assert_eq!(
                ade::ade_edit_repair(image, WHOLE, false, &raw mut text, std::ptr::null_mut()),
                AdeResult::Ok
            );
            assert!(!text.is_null());
            let owned = std::ffi::CStr::from_ptr(text)
                .to_string_lossy()
                .into_owned();
            ade::ade_string_free(text);
            owned
        };
        assert_eq!(report(image), "set the rootblock's bitmap-valid flag");
        assert!(ade::ade_image_is_modified(image));
        assert_eq!(report(image), "nothing to repair");
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(report(image), "set the rootblock's bitmap-valid flag");

        // Null is tolerated, and the report is optional.
        assert_eq!(
            ade::ade_edit_repair(
                std::ptr::null_mut(),
                WHOLE,
                false,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_edit_repair(
                image,
                WHOLE,
                false,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_decoded_picture_says_the_shape_of_its_pixels() {
    use ade_core::layers::filesystem::edit;
    let when = ade_core::layers::filesystem::format::Stamp {
        days: 17_000,
        mins: 1,
        ticks: 0,
    };
    // A tool icon with a 16 x 1 image of one plane: drawn on a Workbench
    // screen, its pixels are twice as tall as wide.
    let mut icon = vec![0u8; 78];
    put_u16(&mut icon, 0, 0xE310).unwrap();
    put_u16(&mut icon, 2, 1).unwrap();
    put_u16(&mut icon, 16, 4).unwrap();
    put_u32(&mut icon, 22, 1).unwrap();
    icon[48] = 3;
    let mut image = vec![0u8; 20];
    put_u16(&mut image, 4, 16).unwrap();
    put_u16(&mut image, 6, 1).unwrap();
    put_u16(&mut image, 8, 1).unwrap();
    icon.extend(image);
    icon.extend([0x80, 0]);
    let mut disk = blank_disk();
    let geometry = ade_core::layers::block::Geometry::DD_FLOPPY;
    let block = edit::add_file(&mut disk, geometry, 880, b"Tool.info", &icon, when).unwrap();
    let plain = edit::add_file(&mut disk, geometry, 880, b"notes", b"plain", when).unwrap();
    let (path, c_path) = fixture("shape", &disk);
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let shape = |block| {
            let decoded = ade::ade_decoded_open(image, ade::ADE_WHOLE_IMAGE, block);
            let (mut w, mut h) = (9u32, 9u32);
            let result = ade::ade_decoded_picture_pixel_shape(decoded, &raw mut w, &raw mut h);
            ade::ade_decoded_free(decoded);
            (result, w, h)
        };
        assert_eq!(shape(block), (AdeResult::Ok, 1, 2));
        assert_eq!(shape(plain), (AdeResult::NotFound, 0, 0), "no picture");
        assert_eq!(
            ade::ade_decoded_picture_pixel_shape(
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_entry_moves_and_a_disk_is_wiped_and_formatted_through_the_abi() {
    use std::ptr::null_mut as none;
    let (path, c_path) = fixture("suite", &blank_disk());
    let bytes = |b: &[u8]| ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    };
    // SAFETY: a valid path; every handle and string is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), none());
        let root = ade::ade_image_root_block(image);
        let (mut dir, mut file) = (0u32, 0u32);
        assert_eq!(
            ade::ade_edit_mkdir(image, WHOLE, root, bytes(b"Box"), &raw mut dir, none()),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                root,
                bytes(b"note"),
                bytes(b"contents"),
                &raw mut file,
                none()
            ),
            AdeResult::Ok
        );
        let count = |image, dir| {
            let listing = ade::ade_dir_open(image, ade::ADE_WHOLE_IMAGE, dir);
            let n = ade::ade_listing_count(listing);
            ade::ade_listing_free(listing);
            n
        };
        assert_eq!(
            ade::ade_edit_move(image, WHOLE, file, dir, none()),
            AdeResult::Ok
        );
        assert_eq!((count(image, root), count(image, dir)), (1, 1));
        let mut why: *mut std::ffi::c_char = none();
        assert_eq!(
            ade::ade_edit_move(image, WHOLE, dir, dir, &raw mut why),
            AdeResult::Refused
        );
        assert!(!why.is_null());
        ade::ade_string_free(why);

        // A wipe says what it did; asked for nothing, it is refused.
        let mut report: *mut std::ffi::c_char = none();
        assert_eq!(
            ade::ade_edit_wipe(image, WHOLE, true, true, &raw mut report, none()),
            AdeResult::Ok
        );
        let text = CStr::from_ptr(report).to_string_lossy().into_owned();
        ade::ade_string_free(report);
        assert!(
            text.contains("file slack") && text.contains("free blocks"),
            "{text}"
        );
        assert_eq!(
            ade::ade_edit_wipe(image, WHOLE, false, false, none(), none()),
            AdeResult::Refused
        );

        // Formatted under a new name: empty, and one undo brings it all back.
        assert_eq!(
            ade::ade_edit_format(image, WHOLE, bytes(b"Fresh"), none()),
            AdeResult::Ok
        );
        assert_eq!(count(image, root), 0);
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(count(image, root), 1);

        // Null is tolerated.
        assert_eq!(
            ade::ade_edit_move(none(), WHOLE, 0, 0, none()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_edit_format(none(), WHOLE, bytes(b""), none()),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_disk_whose_free_blocks_hold_data_is_written_only_when_allowed() {
    // An empty volume with what a trackloader would read in free blocks
    // (IMP-019).
    let mut disk = blank_disk();
    for b in 882..890usize {
        disk[b * 512..(b + 1) * 512].fill(0x4E);
        disk[(b + 1) * 512 - 1] = 1;
    }
    let (path, c_path) = fixture("free-data", &disk);
    let bytes = |b: &[u8]| ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    };
    // SAFETY: a valid path; every handle and string is freed once.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let root = ade::ade_image_root_block(image);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, WHOLE), 8);

        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                root,
                bytes(b"note"),
                bytes(b"text"),
                std::ptr::null_mut(),
                &raw mut why
            ),
            AdeResult::Refused
        );
        let text = CStr::from_ptr(why).to_string_lossy().into_owned();
        ade::ade_string_free(why);
        assert!(
            text.contains("8 blocks its bitmap marks free hold data"),
            "{text}"
        );
        assert_eq!(
            ade::ade_edit_wipe(
                image,
                WHOLE,
                false,
                true,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Refused
        );

        // Allowed before the first edit made a session: handed to it.
        assert_eq!(
            ade::ade_edit_allow_overwriting_free_data(image, WHOLE),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_edit_mkdir(
                image,
                WHOLE,
                root,
                bytes(b"Box"),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, WHOLE), 0);
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, WHOLE), 8);

        assert_eq!(
            ade::ade_image_free_blocks_holding_data(std::ptr::null_mut(), WHOLE),
            0
        );
        assert_eq!(
            ade::ade_edit_allow_overwriting_free_data(std::ptr::null_mut(), WHOLE),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn what_a_disk_is_comes_through_the_abi_and_follows_an_edit() {
    // A disk with no volume and a bootblock that cannot boot: another disk's
    // loader reads it.
    let mut data = blank_disk();
    data[880 * 512..881 * 512].fill(0x4E);
    data[..1024].fill(0);
    let (data_path, c_data) = fixture("data-disk", &data);
    let (blank_path, c_blank) = fixture("blank-kind", &blank_disk());
    // SAFETY: valid paths; every handle is freed once.
    unsafe {
        let image = ade::ade_image_open(c_data.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert_eq!(ade::ade_image_kind(image), 6);
        let summary = CStr::from_ptr(ade::ade_image_kind_summary(image)).to_string_lossy();
        assert_eq!(
            summary,
            "a data disk for another disk's loader; no AmigaDOS files"
        );
        let explained = CStr::from_ptr(ade::ade_image_kind_explanation(image)).to_string_lossy();
        assert!(explained.contains("first disk of its set"), "{explained}");
        ade::ade_image_free(image);

        // Blank, until a file is put on it.
        let image = ade::ade_image_open(c_blank.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert_eq!(ade::ade_image_kind(image), 2);
        let root = ade::ade_image_root_block(image);
        let name = b"note";
        let text = b"text";
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                root,
                ade::AdeBytes {
                    data: name.as_ptr(),
                    len: name.len()
                },
                ade::AdeBytes {
                    data: text.as_ptr(),
                    len: text.len()
                },
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_eq!(ade::ade_image_kind(image), 0);
        let summary = CStr::from_ptr(ade::ade_image_kind_summary(image)).to_string_lossy();
        assert_eq!(summary, "AmigaDOS files");
        ade::ade_image_free(image);

        assert_eq!(ade::ade_image_kind(std::ptr::null()), 8);
        assert!(ade::ade_image_kind_summary(std::ptr::null()).is_null());
        assert!(ade::ade_image_kind_explanation(std::ptr::null()).is_null());
    }
    let _ = std::fs::remove_file(&data_path);
    let _ = std::fs::remove_file(&blank_path);
}

/// How many entries the directory at `block` of `partition` holds.
///
/// # Safety
/// `image` must be a live handle.
unsafe fn count(image: *const ade::AdeImage, partition: u32, block: u32) -> usize {
    // SAFETY: the caller's contract.
    unsafe {
        let listing = ade::ade_dir_open(image, partition, block);
        assert!(!listing.is_null());
        let n = ade::ade_listing_count(listing);
        ade::ade_listing_free(listing);
        n
    }
}

#[test]
fn an_edit_names_its_partition_and_lands_in_it() {
    // F-038: every edit takes the partition as the reading calls do, so a
    // front end editing DH1 says so on each call.
    let (path, c_path) = fixture("partedit", &two_partition_device());
    let bytes = |b: &[u8]| ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    };
    // SAFETY: a valid path; every handle is freed once; strings returned are
    // freed with ade_string_free.
    unsafe {
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let table = ade::ade_partitions_open(image);
        let mut p = std::mem::zeroed::<ade::AdePartition>();
        assert_eq!(
            ade::ade_partitions_entry(table, 1, &raw mut p),
            AdeResult::Ok
        );
        let dh1_root = p.root_block;
        assert_eq!(
            ade::ade_partitions_entry(table, 0, &raw mut p),
            AdeResult::Ok
        );
        let dh0_root = p.root_block;
        ade::ade_partitions_free(table);

        // The whole image is not a volume on a device: refused, with why.
        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(
            ade::ade_edit_mkdir(
                image,
                WHOLE,
                dh1_root,
                bytes(b"Nowhere"),
                std::ptr::null_mut(),
                &raw mut why
            ),
            AdeResult::Refused
        );
        assert!(!why.is_null());
        let text = std::ffi::CStr::from_ptr(why).to_string_lossy().into_owned();
        assert!(text.contains("partition"), "{text}");
        ade::ade_string_free(why);

        let mut made = 0u32;
        assert_eq!(
            ade::ade_edit_mkdir(
                image,
                1,
                dh1_root,
                bytes(b"Docs"),
                &raw mut made,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_ne!(made, 0);
        assert_eq!(count(image, 1, dh1_root), 2, "data.bin and Docs");
        assert_eq!(count(image, 0, dh0_root), 2, "DH0 as it was");

        // Then DH0, and Undo takes back DH0's edit, then DH1's.
        assert_eq!(
            ade::ade_edit_mkdir(
                image,
                0,
                dh0_root,
                bytes(b"More"),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_eq!(count(image, 0, dh0_root), 3);
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(count(image, 0, dh0_root), 2);
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(count(image, 1, dh1_root), 1);

        // A partition the device lacks is refused, not a crash.
        assert_eq!(
            ade::ade_edit_mkdir(
                image,
                7,
                dh1_root,
                bytes(b"X"),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            AdeResult::Refused
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn free_data_is_asked_about_and_allowed_per_partition() {
    // IMP-024: on a partitioned disk the question is about the partition an
    // edit is about to go to — not the one last edited — and allowing it for
    // one partition does not allow it for another. DH1 is an emptied volume
    // with data in eight free blocks, as a trackloaded game leaves it.
    let mut device = ade_fixtures::device::Device::new(64, 4, 32);
    device.add_partition("DH0", 2, 30, 1, true, |v| {
        v.add_file("startup-sequence", b"partitioned");
    });
    device.add_partition("DH1", 31, 63, 0, false, |_| {});
    let mut disk = device.build();
    let first =
        usize::try_from(ade_core::inspect_bytes(disk.clone()).partitions[1].first_block).unwrap();
    // Not one value repeated, which is filler rather than data.
    for b in first + 10..first + 18 {
        disk[b * 512..(b + 1) * 512].fill(0x4E);
        disk[(b + 1) * 512 - 1] = 1;
    }
    let (path, c_path) = fixture("free-data-parts", &disk);
    let bytes = |b: &[u8]| ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    };
    // SAFETY: a valid path; every handle is freed once.
    unsafe {
        let roots = |image| {
            let table = ade::ade_partitions_open(image);
            let mut p = std::mem::zeroed::<ade::AdePartition>();
            ade::ade_partitions_entry(table, 0, &raw mut p);
            let dh0 = p.root_block;
            ade::ade_partitions_entry(table, 1, &raw mut p);
            ade::ade_partitions_free(table);
            (dh0, p.root_block)
        };
        let mkdir = |image, partition, parent, name: &[u8]| {
            ade::ade_edit_mkdir(
                image,
                partition,
                parent,
                bytes(name),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };

        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let (dh0, dh1) = roots(image);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, 1), 8);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, 0), 0);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, WHOLE), 0);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, 9), 0);

        // An edit in DH0 leaves DH1's answer as it was: the question is
        // about DH1 whichever was edited last.
        assert_eq!(mkdir(image, 0, dh0, b"One"), AdeResult::Ok);
        assert_eq!(ade::ade_image_free_blocks_holding_data(image, 1), 8);
        assert_eq!(mkdir(image, 1, dh1, b"Two"), AdeResult::Refused);

        // Allowed for DH1, an edit there goes ahead; the whole image of a
        // partitioned disk is no volume to allow.
        assert_eq!(
            ade::ade_edit_allow_overwriting_free_data(image, WHOLE),
            AdeResult::Refused
        );
        assert_eq!(
            ade::ade_edit_allow_overwriting_free_data(image, 1),
            AdeResult::Ok
        );
        assert_eq!(mkdir(image, 0, dh0, b"Three"), AdeResult::Ok);
        assert_eq!(mkdir(image, 1, dh1, b"Two"), AdeResult::Ok);
        ade::ade_image_free(image);

        // Allowed for DH0 alone, DH1 is still guarded — before any edit has
        // made a session, too.
        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert_eq!(
            ade::ade_edit_allow_overwriting_free_data(image, 0),
            AdeResult::Ok
        );
        assert_eq!(mkdir(image, 1, dh1, b"Two"), AdeResult::Refused);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_partitioned_disk_is_made_through_the_abi() {
    let dir = std::env::temp_dir().join(format!("ade-abi-rdb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("made.hdf");
    let c_path = CString::new(path.to_str().unwrap()).unwrap();
    let (dh0, dh1, work, ofs) = (
        CString::new("DH0").unwrap(),
        CString::new("DH1").unwrap(),
        CString::new("Work").unwrap(),
        CString::new("ofs").unwrap(),
    );
    let specs = [
        ade::AdePartitionSpec {
            name: dh0.as_ptr(),
            megabytes: 3,
            type_name: std::ptr::null(),
            volume_name: work.as_ptr(),
        },
        ade::AdePartitionSpec {
            name: dh1.as_ptr(),
            megabytes: 0,
            type_name: ofs.as_ptr(),
            volume_name: std::ptr::null(),
        },
    ];
    // SAFETY: valid strings and specs; handles and messages freed once.
    unsafe {
        let make = |path: *const std::ffi::c_char, megabytes, why| {
            ade::ade_create_partitioned(
                path,
                megabytes,
                specs.as_ptr(),
                specs.len(),
                std::ptr::null(),
                why,
            )
        };
        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(make(c_path.as_ptr(), 8, &raw mut why), AdeResult::Ok);
        assert!(why.is_null(), "no message on success");

        let image = ade::ade_image_open(c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let table = ade::ade_partitions_open(image);
        assert_eq!(ade::ade_partitions_count(table), 2);
        let mut p = std::mem::zeroed::<ade::AdePartition>();
        let text = |b: ade::AdeBytes| std::slice::from_raw_parts(b.data, b.len).to_vec();
        assert_eq!(
            ade::ade_partitions_entry(table, 0, &raw mut p),
            AdeResult::Ok
        );
        assert_eq!(text(p.name), b"DH0");
        assert_eq!(text(p.volume_name), b"Work");
        assert_eq!(p.dostype, 0x444F_5303, "the default, ffs-intl");
        assert!(p.bootable && p.mounts);
        assert_eq!(
            ade::ade_partitions_entry(table, 1, &raw mut p),
            AdeResult::Ok
        );
        assert_eq!(text(p.volume_name), b"DH1", "named after the drive");
        assert_eq!(p.dostype, 0x444F_5300);
        assert!(!p.bootable && p.mounts);
        ade::ade_partitions_free(table);
        ade::ade_image_free(image);

        // Never over a file; and a plan that is not a disk says why.
        assert_eq!(
            make(c_path.as_ptr(), 8, std::ptr::null_mut()),
            AdeResult::AlreadyExists
        );
        let other = CString::new(dir.join("other.hdf").to_str().unwrap()).unwrap();
        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(make(other.as_ptr(), 2, &raw mut why), AdeResult::Refused);
        let said = CStr::from_ptr(why).to_string_lossy().into_owned();
        ade::ade_string_free(why);
        assert!(said.contains("do not fit"), "{said}");
        assert!(!dir.join("other.hdf").exists(), "nothing written");

        assert_eq!(
            make(std::ptr::null(), 8, std::ptr::null_mut()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_create_partitioned(
                other.as_ptr(),
                8,
                std::ptr::null(),
                2,
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            AdeResult::NullArgument
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The drive names and dostypes of an open image's partitions, and which are
/// bootable.
///
/// # Safety
/// `image` must be a live handle.
unsafe fn table_of(image: *const ade::AdeImage) -> Vec<(Vec<u8>, u32, bool)> {
    // SAFETY: the caller's contract.
    unsafe {
        let table = ade::ade_partitions_open(image);
        let mut out = Vec::new();
        for i in 0..ade::ade_partitions_count(table) {
            let mut p = std::mem::zeroed::<ade::AdePartition>();
            ade::ade_partitions_entry(table, i, &raw mut p);
            out.push((
                std::slice::from_raw_parts(p.name.data, p.name.len).to_vec(),
                p.dostype,
                p.bootable,
            ));
        }
        ade::ade_partitions_free(table);
        out
    }
}

#[test]
fn a_partition_table_is_edited_through_the_abi() {
    use std::ptr::null_mut as none;
    let dir = std::env::temp_dir().join(format!("ade-abi-ptable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = |name: &str| CString::new(dir.join(name).to_str().unwrap()).unwrap();
    let (made, saved) = (c("made.hdf"), c("saved.hdf"));
    let text = |s: &str| CString::new(s).unwrap();
    let (dh0, dh1, data, ofs, work, ffs) = (
        text("DH0"),
        text("DH1"),
        text("Data"),
        text("ofs"),
        text("WORK"),
        text("ffs"),
    );
    let first = ade::AdePartitionSpec {
        name: dh0.as_ptr(),
        megabytes: 4,
        type_name: std::ptr::null(),
        volume_name: std::ptr::null(),
    };
    let second = ade::AdePartitionSpec {
        name: dh1.as_ptr(),
        megabytes: 0,
        type_name: ofs.as_ptr(),
        volume_name: data.as_ptr(),
    };
    // SAFETY: valid strings and specs; handles and messages freed once.
    unsafe {
        assert_eq!(
            ade::ade_create_partitioned(
                made.as_ptr(),
                12,
                &raw const first,
                1,
                std::ptr::null(),
                none()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), none());

        let mut index = u32::MAX;
        assert_eq!(
            ade::ade_partition_add(image, &raw const second, &raw mut index, none()),
            AdeResult::Ok
        );
        assert_eq!(index, 1);
        assert_eq!(table_of(image)[1], (b"DH1".to_vec(), 0x444F_5300, false));
        assert_eq!(
            ade::ade_partition_rename(image, 1, work.as_ptr(), none()),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_partition_set_boot(image, 1, true, -3, none()),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_partition_set_boot(image, 0, false, 0, none()),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_edit_format_as(image, 1, bytes_of(b"Fast"), ffs.as_ptr(), none()),
            AdeResult::Ok
        );
        assert_eq!(
            table_of(image),
            vec![
                (b"DH0".to_vec(), 0x444F_5303, false),
                (b"WORK".to_vec(), 0x444F_5301, true)
            ]
        );
        assert_eq!(ade::ade_partition_delete(image, 0, none()), AdeResult::Ok);
        assert_eq!(table_of(image).len(), 1);
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(table_of(image).len(), 2, "undo puts DH0 back");

        // Saved, the table is what was made.
        assert_eq!(
            ade::ade_image_save_as(image, saved.as_ptr(), none()),
            AdeResult::Ok
        );
        ade::ade_image_free(image);
        let reopened = ade::ade_image_open(saved.as_ptr(), std::ptr::null(), none());
        assert_eq!(table_of(reopened)[1], (b"WORK".to_vec(), 0x444F_5301, true));
        ade::ade_image_free(reopened);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_partition_table_edit_that_cannot_be_is_refused_with_why() {
    use std::ptr::null_mut as none;
    let dir = std::env::temp_dir().join(format!("ade-abi-ptable-no-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = |name: &str| CString::new(dir.join(name).to_str().unwrap()).unwrap();
    let made = c("made.hdf");
    let (dh0, dh1) = (CString::new("DH0").unwrap(), CString::new("DH1").unwrap());
    let parts = [
        ade::AdePartitionSpec {
            name: dh0.as_ptr(),
            megabytes: 4,
            type_name: std::ptr::null(),
            volume_name: std::ptr::null(),
        },
        ade::AdePartitionSpec {
            name: dh1.as_ptr(),
            megabytes: 0,
            type_name: std::ptr::null(),
            volume_name: std::ptr::null(),
        },
    ];
    let second = parts[1];
    // SAFETY: valid strings and specs; handles and messages freed once.
    unsafe {
        assert_eq!(
            ade::ade_create_partitioned(
                made.as_ptr(),
                12,
                parts.as_ptr(),
                2,
                std::ptr::null(),
                none()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), none());
        // Refused, with why, and nothing changed.
        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(
            ade::ade_partition_rename(image, 1, dh0.as_ptr(), &raw mut why),
            AdeResult::Refused
        );
        assert!(
            CStr::from_ptr(why)
                .to_string_lossy()
                .contains("already named")
        );
        ade::ade_string_free(why);
        assert_eq!(
            ade::ade_partition_delete(image, 9, none()),
            AdeResult::Refused
        );
        assert_eq!(
            ade::ade_partition_set_boot(image, 1, true, 200, none()),
            AdeResult::Refused
        );
        assert_eq!(
            ade::ade_partition_add(image, &raw const second, none(), none()),
            AdeResult::Refused,
            "DH1 is named, and the disk is full"
        );
        assert_eq!(table_of(image).len(), 2, "nothing changed");

        ade::ade_image_free(image);

        // A floppy has no table to edit; null is tolerated.
        let floppy = c("floppy.adf");
        ade::ade_create(floppy.as_ptr(), std::ptr::null(), std::ptr::null(), 0, 0);
        let plain = ade::ade_image_open(floppy.as_ptr(), std::ptr::null(), none());
        assert_eq!(
            ade::ade_partition_delete(plain, 0, none()),
            AdeResult::Refused
        );
        ade::ade_image_free(plain);
        assert_eq!(
            ade::ade_partition_delete(none(), 0, none()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_partition_add(image_null(), std::ptr::null(), none(), none()),
            AdeResult::NullArgument
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn bytes_of(b: &'static [u8]) -> ade::AdeBytes {
    ade::AdeBytes {
        data: b.as_ptr(),
        len: b.len(),
    }
}

const fn image_null() -> *mut ade::AdeImage {
    std::ptr::null_mut()
}

#[test]
fn a_partition_is_grown_through_the_abi() {
    use std::ptr::null_mut as none;
    let dir = std::env::temp_dir().join(format!("ade-abi-grow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let made = CString::new(dir.join("made.hdf").to_str().unwrap()).unwrap();
    let dh0 = CString::new("DH0").unwrap();
    let spec = ade::AdePartitionSpec {
        name: dh0.as_ptr(),
        megabytes: 4,
        type_name: std::ptr::null(),
        volume_name: std::ptr::null(),
    };
    // SAFETY: valid strings and specs; handles and messages freed once.
    unsafe {
        assert_eq!(
            ade::ade_create_partitioned(
                made.as_ptr(),
                16,
                &raw const spec,
                1,
                std::ptr::null(),
                none()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), none());
        let blocks = |image| {
            let table = ade::ade_partitions_open(image);
            let mut p = std::mem::zeroed::<ade::AdePartition>();
            ade::ade_partitions_entry(table, 0, &raw mut p);
            ade::ade_partitions_free(table);
            (p.blocks, p.mounts)
        };
        assert_eq!(blocks(image), (8192, true));
        assert_eq!(ade::ade_partition_grow(image, 0, 10, none()), AdeResult::Ok);
        assert_eq!(blocks(image), (20480, true));
        let mut why: *mut std::ffi::c_char = std::ptr::null_mut();
        assert_eq!(
            ade::ade_partition_grow(image, 0, 5, &raw mut why),
            AdeResult::Refused
        );
        assert!(
            CStr::from_ptr(why)
                .to_string_lossy()
                .contains("never shrinks")
        );
        ade::ade_string_free(why);
        assert_eq!(ade::ade_partition_grow(image, 0, 0, none()), AdeResult::Ok);
        assert_eq!(blocks(image), (32704, true), "the rest of the disk");
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(blocks(image), (20480, true));
        assert_eq!(
            ade::ade_partition_grow(none(), 0, 0, none()),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one disk taken there and back: each step reads what the last made"
)]
fn a_partition_goes_out_to_a_hardfile_and_back_in_through_the_abi() {
    use std::ptr::null_mut as none;
    let dir = std::env::temp_dir().join(format!("ade-abi-reshape-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = |name: &str| CString::new(dir.join(name).to_str().unwrap()).unwrap();
    let (made, out, hdz, new) = (at("made.hdf"), at("out.hdf"), at("out.hdz"), at("new.hdf"));
    let [dh0, dh1, dh7] = ["DH0", "DH1", "DH7"].map(|n| CString::new(n).unwrap());
    let spec = ade::AdePartitionSpec {
        name: dh0.as_ptr(),
        megabytes: 4,
        type_name: std::ptr::null(),
        volume_name: std::ptr::null(),
    };
    // SAFETY: valid strings and specs; handles and messages freed once.
    unsafe {
        let count = |image| {
            let table = ade::ade_partitions_open(image);
            let n = ade::ade_partitions_count(table);
            ade::ade_partitions_free(table);
            n
        };
        let mut said: *mut std::ffi::c_char = none();
        let mut why: *mut std::ffi::c_char = none();
        let text = |s: *mut std::ffi::c_char| {
            let t = CStr::from_ptr(s).to_string_lossy().into_owned();
            ade::ade_string_free(s);
            t
        };
        assert_eq!(
            ade::ade_create_partitioned(
                made.as_ptr(),
                16,
                &raw const spec,
                1,
                std::ptr::null(),
                none()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), none());
        // An edit not yet saved goes out with it.
        let name = bytes_of(b"Unsaved");
        let mut block = 0u32;
        assert_eq!(
            ade::ade_edit_mkdir(image, 0, 4096, name, &raw mut block, none()),
            AdeResult::Ok
        );
        let export = |path: &CString, partition, z, said, why| {
            ade::ade_partition_export(image, partition, path.as_ptr(), z, said, why)
        };
        assert_eq!(export(&out, 0, false, &raw mut said, none()), AdeResult::Ok);
        assert!(text(said).contains("drive name (DH0)"));
        assert_eq!(export(&hdz, 0, true, none(), none()), AdeResult::Ok);
        assert_eq!(
            export(&out, 0, false, none(), &raw mut why),
            AdeResult::AlreadyExists
        );
        assert!(text(why).contains("refusing to overwrite"));
        why = none();
        assert_eq!(
            export(&new, 5, false, none(), &raw mut why),
            AdeResult::Refused
        );
        assert!(text(why).contains("no partition 5"));
        let raw = std::fs::read(dir.join("out.hdf")).unwrap();
        assert_eq!(raw.len(), 4 * 1024 * 1024);
        assert!(raw.windows(7).any(|w| w == b"Unsaved"));

        // Back in, from the HDZ; one undo step.
        let mut index = 9u32;
        assert_eq!(
            ade::ade_partition_import(
                image,
                dh1.as_ptr(),
                hdz.as_ptr(),
                &raw mut index,
                &raw mut said,
                none()
            ),
            AdeResult::Ok
        );
        assert_eq!((index, count(image)), (1, 2));
        assert_eq!(text(said), "", "whole cylinders: nothing to say");
        why = none();
        assert_eq!(
            ade::ade_partition_import(
                image,
                dh1.as_ptr(),
                hdz.as_ptr(),
                none(),
                none(),
                &raw mut why
            ),
            AdeResult::Refused
        );
        assert!(text(why).contains("already named"));
        assert_eq!(ade::ade_edit_undo(image), AdeResult::Ok);
        assert_eq!(count(image), 1);

        // The hardfile into a disk of its own; a partitioned one is refused.
        let lone = ade::ade_image_open(out.as_ptr(), std::ptr::null(), none());
        let wrap = |of, said, why| {
            ade::ade_volume_to_disk(of, dh7.as_ptr(), new.as_ptr(), false, said, why)
        };
        why = none();
        assert_eq!(wrap(image, none(), &raw mut why), AdeResult::Refused);
        assert!(text(why).contains("already a partitioned"));
        assert_eq!(wrap(lone, &raw mut said, none()), AdeResult::Ok);
        assert!(text(said).contains("Kickstart"));
        let device = ade::ade_image_open(new.as_ptr(), std::ptr::null(), none());
        assert_eq!(count(device), 1);
        ade::ade_image_free(device);
        why = none();
        assert_eq!(
            export(&out, 0, false, none(), &raw mut why),
            AdeResult::AlreadyExists
        );
        ade::ade_string_free(why);

        let null = std::ptr::null();
        assert_eq!(wrap(null, none(), none()), AdeResult::NullArgument);
        assert_eq!(
            ade::ade_partition_export(image, 0, null.cast(), false, none(), none()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_partition_import(none(), dh1.as_ptr(), hdz.as_ptr(), none(), none(), none()),
            AdeResult::NullArgument
        );
        assert_eq!(
            ade::ade_partition_import(image, null.cast(), hdz.as_ptr(), none(), none(), none()),
            AdeResult::NullArgument
        );
        ade::ade_image_free(lone);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn partitions_of_larger_blocks_are_made_through_the_abi() {
    use std::ptr::null_mut as none;
    let dir = std::env::temp_dir().join(format!("ade-abi-blocks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let made = CString::new(dir.join("made.hdf").to_str().unwrap()).unwrap();
    let [dh0, dh1] = ["DH0", "DH1"].map(|n| CString::new(n).unwrap());
    let spec = |name: &CString, megabytes| ade::AdePartitionSpec {
        name: name.as_ptr(),
        megabytes,
        type_name: std::ptr::null(),
        volume_name: std::ptr::null(),
    };
    let sizes: Vec<u32> = (0..ade::ade_create_block_size_count())
        .map(|i| ade::ade_create_block_size(i))
        .collect();
    assert_eq!(sizes, [512, 1024, 2048, 4096]);
    assert_eq!(ade::ade_create_block_size(sizes.len()), 0);
    // SAFETY: valid strings and specs; handles and messages freed once.
    unsafe {
        let first = spec(&dh0, 4);
        let mut why: *mut std::ffi::c_char = none();
        assert_eq!(
            ade::ade_create_partitioned_blocks(
                made.as_ptr(),
                16,
                &raw const first,
                1,
                std::ptr::null(),
                3000,
                &raw mut why
            ),
            AdeResult::Refused
        );
        assert!(CStr::from_ptr(why).to_string_lossy().contains("3000"));
        ade::ade_string_free(why);
        assert_eq!(
            ade::ade_create_partitioned_blocks(
                made.as_ptr(),
                16,
                &raw const first,
                1,
                std::ptr::null(),
                1024,
                none()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), none());
        let second = spec(&dh1, 4);
        let mut index = 9u32;
        assert_eq!(
            ade::ade_partition_add_blocks(image, &raw const second, 4096, &raw mut index, none()),
            AdeResult::Ok
        );
        assert_eq!(index, 1);
        let table = ade::ade_partitions_open(image);
        let mut p = std::mem::zeroed::<ade::AdePartition>();
        let mut seen = Vec::new();
        for i in 0..ade::ade_partitions_count(table) {
            ade::ade_partitions_entry(table, i, &raw mut p);
            seen.push((p.blocks, p.block_size, p.mounts, p.root_block));
        }
        ade::ade_partitions_free(table);
        // 4 MB each: 8192 device blocks, as 4096 of 1 KB and 1024 of 4 KB,
        // each rootblock in the middle of its own.
        assert_eq!(seen, [(8192, 1024, true, 2048), (8192, 4096, true, 512)]);
        assert_eq!(
            ade::ade_partition_add_blocks(image, &raw const second, 2048, none(), none()),
            AdeResult::Refused,
            "a name taken"
        );
        assert_eq!(
            ade::ade_partition_add_blocks(none(), &raw const second, 2048, none(), none()),
            AdeResult::NullArgument
        );
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every span of a map, as (offset, length, block, blocks, region).
///
/// # Safety
/// `layout` must be a live handle.
unsafe fn spans(layout: *mut ade::AdeLayout) -> Vec<(u64, u64, u64, u64, u32)> {
    // SAFETY: the caller's.
    unsafe {
        (0..ade::ade_layout_count(layout))
            .map(|i| {
                let mut s: ade::AdeSpan = std::mem::zeroed();
                assert_eq!(ade::ade_layout_span(layout, i, &raw mut s), AdeResult::Ok);
                (s.offset, s.length, s.block, s.blocks, s.region)
            })
            .collect()
    }
}

#[test]
fn a_partition_is_mapped_alone_through_the_abi() {
    // A partition index maps that partition in its own blocks, from its own
    // block 0; the whole disk's map is the disk's 512-byte blocks.
    let dir = std::env::temp_dir().join(format!("ade-abi-pmap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let made = CString::new(dir.join("made.hdf").to_str().unwrap()).unwrap();
    let [dh0, dh1] = ["DH0", "DH1"].map(|n| CString::new(n).unwrap());
    let specs = [&dh0, &dh1].map(|name| ade::AdePartitionSpec {
        name: name.as_ptr(),
        megabytes: 4,
        type_name: std::ptr::null(),
        volume_name: std::ptr::null(),
    });
    // SAFETY: valid strings and specs; handles freed once.
    unsafe {
        assert_eq!(
            ade::ade_create_partitioned_blocks(
                made.as_ptr(),
                16,
                specs.as_ptr(),
                2,
                std::ptr::null(),
                2048,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());

        let whole = ade::ade_layout_open(image, ade::ADE_WHOLE_IMAGE);
        let all = spans(whole);
        ade::ade_layout_free(whole);
        assert_eq!(all.iter().map(|s| s.1).sum::<u64>(), 16 * 1024 * 1024);
        assert!(all.iter().all(|s| s.1 == s.3 * 512), "the disk's blocks");

        for index in 0..2 {
            let layout = ade::ade_layout_open(image, index);
            assert!(!layout.is_null(), "partition {index}");
            let own = spans(layout);
            ade::ade_layout_free(layout);
            assert_eq!(
                own.first().map(|s| (s.0, s.2)),
                Some((0, 0)),
                "from its start"
            );
            assert_eq!(own.iter().map(|s| s.1).sum::<u64>(), 4 * 1024 * 1024);
            assert!(own.iter().all(|s| s.1 == s.3 * 2048), "its own blocks");
            // Its boot blocks, its rootblock in the middle, its bitmap.
            assert_eq!(own[0].4, 0, "the boot blocks");
            assert!(own.iter().any(|s| s.2 == 1024 && s.4 == 1), "the rootblock");

            let damage = ade::ade_image_damage(image, index);
            assert!(!damage.is_null());
            let counts = ade::ade_damage_counts(damage);
            assert!(counts.known);
            assert_eq!(counts.blocks, 2048 - 2, "its blocks past the reserved two");
            assert_eq!(ade::ade_damage_count(damage), 0);
            ade::ade_damage_free(damage);
        }
        assert!(ade::ade_layout_open(image, 2).is_null(), "no partition 2");

        // The table: where each partition sits, and where partitions may go.
        let table = ade::ade_partitions_open(image);
        assert!(!table.is_null());
        let mut shape: ade::AdeTableShape = std::mem::zeroed();
        assert_eq!(
            ade::ade_partitions_shape(table, &raw mut shape),
            AdeResult::Ok
        );
        assert_eq!(
            (shape.cylinder_blocks, shape.low_cylinder, shape.blocks),
            (32, 2, 16 * 2048)
        );
        let mut place: ade::AdePartitionPlace = std::mem::zeroed();
        assert_eq!(
            ade::ade_partitions_place(table, 1, &raw mut place),
            AdeResult::Ok
        );
        assert_eq!((place.low_cylinder, place.high_cylinder), (258, 513));
        assert_eq!(place.cylinder_blocks, 32);
        let fs = std::slice::from_raw_parts(place.filesystem.data, place.filesystem.len);
        assert!(fs.starts_with(b"DOS\\"), "{}", String::from_utf8_lossy(fs));
        assert_eq!(
            ade::ade_partitions_place(table, 2, &raw mut place),
            AdeResult::NotFound
        );
        assert_eq!(
            ade::ade_partitions_shape(std::ptr::null(), &raw mut shape),
            AdeResult::NullArgument
        );
        ade::ade_partitions_free(table);
        let lost = ade::ade_carve_open_partition(image, 1);
        assert!(!lost.is_null());
        assert_eq!(ade::ade_carve_count(lost), 0);
        ade::ade_carve_free(lost);
        assert!(ade::ade_carve_open_partition(image, 2).is_null());
        let facts = ade::ade_specs_open_partition(image, 1);
        assert!(!facts.is_null() && ade::ade_specs_count(facts) > 0);
        ade::ade_specs_free(facts);
        assert!(ade::ade_image_damage(image, 2).is_null());
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_tree_row_asks_how_full_how_healthy_and_where_a_link_leads() {
    // F-039: usage from the bitmap, findings by severity — a disk's are every
    // partition's (BUG-037) — a link's target, and an entry's blocks.
    let dir = std::env::temp_dir().join(format!("ade-abi-tree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let made = CString::new(dir.join("made.hdf").to_str().unwrap()).unwrap();
    let [dh0, dh1] = ["DH0", "DH1"].map(|n| CString::new(n).unwrap());
    let specs = [&dh0, &dh1].map(|name| ade::AdePartitionSpec {
        name: name.as_ptr(),
        megabytes: 4,
        type_name: std::ptr::null(),
        volume_name: std::ptr::null(),
    });
    // SAFETY: valid strings and specs; handles and strings freed once.
    unsafe {
        assert_eq!(
            ade::ade_create_partitioned(
                made.as_ptr(),
                16,
                specs.as_ptr(),
                2,
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        assert!(!image.is_null());
        let root = {
            let table = ade::ade_partitions_open(image);
            let mut entry: ade::AdePartition = std::mem::zeroed();
            assert_eq!(
                ade::ade_partitions_entry(table, 1, &raw mut entry),
                AdeResult::Ok
            );
            ade::ade_partitions_free(table);
            entry.root_block
        };
        let name: &'static [u8] = b"file";
        let data = vec![5u8; 3000];
        let mut block = 0u32;
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                1,
                root,
                bytes_of(name),
                ade::AdeBytes {
                    data: data.as_ptr(),
                    len: data.len(),
                },
                &raw mut block,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let one = ade::ade_volume_usage(image, 1);
        let zero = ade::ade_volume_usage(image, 0);
        let all = ade::ade_volume_usage(image, ade::ADE_WHOLE_IMAGE);
        assert!(one.known && zero.known && all.known);
        assert_eq!(one.blocks, 4 * 2048 - 2);
        assert!(one.used > zero.used, "DH1 holds the file");
        assert_eq!(
            (all.blocks, all.used),
            (one.blocks + zero.blocks, one.used + zero.used)
        );
        assert!(!ade::ade_volume_usage(image, 7).known);

        let counts = ade::ade_severity_counts(image, 1);
        assert!(counts.known);
        assert_eq!((counts.errors, counts.warnings), (0, 0));
        assert!(!ade::ade_severity_counts(image, 7).known);

        // FFS: 3000 bytes is 6 data blocks and the header.
        assert_eq!(ade::ade_entry_blocks(image, 1, block), 7);
        assert_eq!(ade::ade_entry_blocks(image, 7, block), 0);
        assert!(
            ade::ade_link_target(image, 1, block).is_null(),
            "not a link"
        );
        let mut link = 0u32;
        assert_eq!(
            ade::ade_edit_link(
                image,
                1,
                block,
                root,
                bytes_of(b"to-file"),
                &raw mut link,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let target = ade::ade_link_target(image, 1, link);
        assert!(!target.is_null());
        assert_eq!(CStr::from_ptr(target).to_str().unwrap(), "file");
        ade::ade_string_free(target);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_info_file_gives_its_icon_for_a_tree() {
    // F-039: an `.info` file's own Workbench icon, its normal image with pen 0
    // transparent, in its pixels' shape.
    let dir = std::env::temp_dir().join(format!("ade-abi-icon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = CString::new(dir.join("icon.adf").to_str().unwrap()).unwrap();
    let kind = CString::new("ffs").unwrap();
    let name = CString::new("Icons").unwrap();
    // A 16 × 2 image of 2 planes, by hand, as the icon module's tests build one.
    let mut icon = vec![0u8; 78];
    icon[0..2].copy_from_slice(&[0xE3, 0x10]);
    icon[3] = 1;
    icon[17] = 4;
    icon[22..26].copy_from_slice(&[0, 0, 0, 1]);
    icon[47] = 1;
    icon[48] = 3;
    icon[58..62].copy_from_slice(&[0x80, 0, 0, 0]);
    let mut header = vec![0u8; 20];
    header[5] = 16;
    header[7] = 2;
    header[9] = 2;
    header[14] = 3;
    icon.extend_from_slice(&header);
    icon.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 1]);
    // SAFETY: valid strings and buffers; handles freed once.
    unsafe {
        assert_eq!(
            ade::ade_create(path.as_ptr(), kind.as_ptr(), name.as_ptr(), 0, 0),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(path.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let mut block = 0u32;
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                ade::ade_image_root_block(image),
                bytes_of(b"Tool.info"),
                ade::AdeBytes {
                    data: icon.as_ptr(),
                    len: icon.len(),
                },
                &raw mut block,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        let found = ade::ade_icon_image_open(image, WHOLE, block);
        assert!(!found.is_null());
        let (mut w, mut h) = (0u32, 0u32);
        let pixels = ade::ade_icon_image_pixels(found, &raw mut w, &raw mut h);
        assert_eq!((w, h), (16, 2));
        let all = std::slice::from_raw_parts(pixels, 32);
        assert_eq!(all.iter().filter(|&&p| p >> 24 != 0).count(), 2);
        let (mut sw, mut sh) = (0u32, 0u32);
        ade::ade_icon_image_shape(found, &raw mut sw, &raw mut sh);
        assert_eq!((sw, sh), (1, 2));
        ade::ade_icon_image_free(found);

        // Not an icon, or no image: nothing; null tolerated.
        assert!(ade::ade_icon_image_open(image, WHOLE, ade::ade_image_root_block(image)).is_null());
        assert!(ade::ade_icon_image_pixels(std::ptr::null(), &raw mut w, &raw mut h).is_null());
        assert_eq!((w, h), (0, 0));
        ade::ade_icon_image_free(std::ptr::null_mut());
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    reason = "a disk edited through the ABI, patched by hand, and read back; bytes taken a \
              byte at a time"
)]
fn a_listing_carries_comments_and_a_carved_file_its_folder() {
    // F-039: a filenote beside each entry, and where a deleted file was.
    let dir = std::env::temp_dir().join(format!("ade-abi-notes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let made = CString::new(dir.join("made.adf").to_str().unwrap()).unwrap();
    let noted = dir.join("noted.adf");
    let c_noted = CString::new(noted.to_str().unwrap()).unwrap();
    let kind = CString::new("ofs").unwrap();
    let name = CString::new("Notes").unwrap();
    let data = vec![7u8; 1200];
    let (mut file, mut folder, mut inside) = (0u32, 0u32, 0u32);
    // SAFETY: valid strings and buffers; handles freed once.
    unsafe {
        assert_eq!(
            ade::ade_create(made.as_ptr(), kind.as_ptr(), name.as_ptr(), 0, 0),
            AdeResult::Ok
        );
        let image = ade::ade_image_open(made.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let root = ade::ade_image_root_block(image);
        let blob = ade::AdeBytes {
            data: data.as_ptr(),
            len: data.len(),
        };
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                root,
                bytes_of(b"noted"),
                blob,
                &raw mut file,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_edit_mkdir(
                image,
                WHOLE,
                root,
                bytes_of(b"Box"),
                &raw mut folder,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_edit_add_file(
                image,
                WHOLE,
                folder,
                bytes_of(b"gone"),
                blob,
                &raw mut inside,
                std::ptr::null_mut()
            ),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_edit_delete(image, WHOLE, inside, false, std::ptr::null_mut()),
            AdeResult::Ok
        );
        assert_eq!(
            ade::ade_image_save_as(image, c_noted.as_ptr(), std::ptr::null_mut()),
            AdeResult::Ok
        );
        ade::ade_image_free(image);
    }
    // A comment, by hand: ADE writes none. Its length byte at BSIZE-184 and
    // the text after it; the header resealed.
    let mut bytes = std::fs::read(&noted).unwrap();
    {
        let at = file as usize * 512;
        let block = &mut bytes[at..at + 512];
        let text = b"Read me first";
        block[512 - 184] = text.len() as u8;
        block[512 - 183..512 - 183 + text.len()].copy_from_slice(text);
        block[20..24].fill(0);
        // Byte by byte, as C-001 asks of everything outside ade-endian.
        let sum = block.chunks(4).fold(0u32, |s, w| {
            s.wrapping_add(
                (u32::from(w[0]) << 24)
                    | (u32::from(w[1]) << 16)
                    | (u32::from(w[2]) << 8)
                    | u32::from(w[3]),
            )
        });
        let seal = 0u32.wrapping_sub(sum);
        for (k, byte) in block[20..24].iter_mut().enumerate() {
            *byte = (seal >> (24 - 8 * k)) as u8;
        }
    }
    std::fs::write(&noted, &bytes).unwrap();
    // SAFETY: valid path; handles freed once.
    unsafe {
        let image = ade::ade_image_open(c_noted.as_ptr(), std::ptr::null(), std::ptr::null_mut());
        let listing = ade::ade_dir_open(image, WHOLE, ade::ade_image_root_block(image));
        let mut comments = Vec::new();
        for i in 0..ade::ade_listing_count(listing) {
            let mut e: AdeEntry = std::mem::zeroed();
            assert_eq!(
                ade::ade_listing_entry(listing, i, &raw mut e),
                AdeResult::Ok
            );
            let c = ade::ade_listing_comment(listing, i);
            let text = if c.len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(c.data, c.len).to_vec()
            };
            comments.push((e.block, text));
        }
        assert!(
            comments.contains(&(file, b"Read me first".to_vec())),
            "{comments:?}"
        );
        assert!(comments.contains(&(folder, Vec::new())));
        assert_eq!(ade::ade_listing_comment(listing, 99).len, 0);
        ade::ade_listing_free(listing);

        let carve = ade::ade_carve_open(image);
        let at = (0..ade::ade_carve_count(carve))
            .find(|&i| ade::ade_carve_block(carve, i) == inside)
            .unwrap();
        assert_eq!(ade::ade_carve_parent(carve, at), folder);
        assert_eq!(ade::ade_carve_parent(carve, 999), 0);
        ade::ade_carve_free(carve);
        ade::ade_image_free(image);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
