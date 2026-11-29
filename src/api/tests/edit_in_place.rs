//! Editing an image left in its file (ROADMAP §Scale).
//!
//! Past [`ade_core::input::WHOLE_UP_TO`] a session reads the image where it
//! is and holds only what its edits wrote. Every edit must then do exactly
//! what it does on the image held: here each is made on both, on a floppy, a
//! hardfile and a partitioned disk — `Session::open_over` with a limit of 0
//! leaves even a floppy in place — and the two images must agree after every
//! step, through Undo and Redo, refusals, and saves.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::panic,
    reason = "test scaffolding: a failure to set up is a test failure"
)]

use std::path::{Path, PathBuf};

use ade_core::create::{self, PartitionSize, PartitionSpec};
use ade_core::edit::{EditError, Session};
use ade_core::layers::block::Geometry;
use ade_core::layers::filesystem::dostype::Dostype;
use ade_core::layers::filesystem::format::{self, Stamp};

const WHEN: Stamp = Stamp {
    days: 1,
    mins: 60,
    ticks: 0,
};

/// A folder for one test, removed when it passes.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("ade-in-place-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn ffs() -> Dostype {
    Dostype::from_raw(0x444F_5301).unwrap()
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed) ^ (i >> 8) as u8)
        .collect()
}

/// The image at `path`, opened held and opened in place.
fn both(path: &Path) -> (Session, Session) {
    let mut held = Session::open_over(path, u64::MAX).unwrap();
    let mut kept = Session::open_over(path, 0).unwrap();
    assert!(!held.reads_in_place());
    assert!(kept.reads_in_place());
    held.set_clock(Some(WHEN));
    kept.set_clock(Some(WHEN));
    (held, kept)
}

/// Make the same edit on both and require the same outcome and image.
fn same<T: std::fmt::Debug + PartialEq>(
    held: &mut Session,
    kept: &mut Session,
    what: &str,
    edit: impl Fn(&mut Session) -> Result<T, EditError>,
) -> Option<T> {
    let a = edit(held);
    let b = edit(kept);
    match (&a, &b) {
        (Ok(x), Ok(y)) => assert_eq!(x, y, "{what}: the same result"),
        (Err(x), Err(y)) => assert_eq!(x.to_string(), y.to_string(), "{what}: the same refusal"),
        _ => panic!("{what}: held gave {a:?}, in place {b:?}"),
    }
    assert!(*held.bytes() == *kept.bytes(), "{what}: the same image");
    a.ok()
}

fn file_edits(held: &mut Session, kept: &mut Session) {
    let root = held.root();
    let dir = same(held, kept, "mkdir", |s| s.make_dir(root, b"Box")).unwrap();
    let big = pattern(300_000, 3);
    let file = same(held, kept, "put", |s| s.add_file(dir, b"big", &big)).unwrap();
    same(held, kept, "put accented", |s| {
        s.add_file(root, "für".as_bytes(), b"a small one")
    });
    same(held, kept, "link", |s| s.make_link(file, root, b"to-big"));
    same(held, kept, "rename", |s| s.rename(file, b"bigger"));
    let other = same(held, kept, "mkdir 2", |s| s.make_dir(root, b"Other")).unwrap();
    same(held, kept, "move", |s| s.move_entry(file, other));
    let gone = same(held, kept, "put to delete", |s| {
        s.add_file(root, b"gone", &pattern(40_000, 9))
    })
    .unwrap();
    same(held, kept, "delete", |s| s.delete(gone));
    same(held, kept, "undelete", |s| s.undelete(gone));
    same(held, kept, "a name already taken", |s| {
        s.add_file(root, b"gone", b"again")
    });
    same(held, kept, "too large to fit", |s| {
        s.add_file(root, b"huge", &vec![7; 40_000_000])
    });
    same(held, kept, "undo", |s| Ok::<_, EditError>(s.undo()));
    same(held, kept, "undo again", |s| Ok::<_, EditError>(s.undo()));
    same(held, kept, "redo", |s| Ok::<_, EditError>(s.redo()));
    same(held, kept, "repair", |s| s.repair(false).map(|_| ()));
    same(held, kept, "wipe", |s| s.wipe(true, true).map(|_| ()));
    same(held, kept, "delete tree", |s| s.delete_tree(other));
    same(held, kept, "format", |s| s.format(Some(b"Fresh")));
    same(held, kept, "undo the format", |s| {
        Ok::<_, EditError>(s.undo())
    });
    assert!(
        held.history_bytes() == kept.history_bytes(),
        "the same history"
    );
}

/// Save both, and the files must be the image they hold.
fn saved_alike(dir: &Scratch, held: &mut Session, kept: &mut Session) {
    let a = dir.join("held.out");
    let b = dir.join("kept.out");
    held.save_as(&a).unwrap();
    kept.save_as(&b).unwrap();
    let saved = std::fs::read(&b).unwrap();
    assert!(std::fs::read(&a).unwrap() == saved, "the same file saved");
    assert!(saved == *kept.bytes(), "the file is the image");
}

#[test]
fn every_edit_on_a_floppy_left_in_its_file_is_the_edit_held() {
    let dir = Scratch::new("floppy");
    let path = dir.join("disk.adf");
    std::fs::write(
        &path,
        format::blank(Geometry::DD_FLOPPY, ffs(), "Kept", WHEN).unwrap(),
    )
    .unwrap();
    let (mut held, mut kept) = both(&path);
    file_edits(&mut held, &mut kept);
    saved_alike(&dir, &mut held, &mut kept);
}

#[test]
fn every_edit_on_a_hardfile_left_in_its_file_is_the_edit_held() {
    let dir = Scratch::new("hardfile");
    let path = dir.join("disk.hdf");
    let geometry = Geometry::new(40_960, 1, 1, 512, 2).unwrap();
    std::fs::write(&path, format::blank(geometry, ffs(), "Hard", WHEN).unwrap()).unwrap();
    let (mut held, mut kept) = both(&path);
    file_edits(&mut held, &mut kept);
    saved_alike(&dir, &mut held, &mut kept);
}

#[test]
fn every_edit_on_a_partitioned_disk_left_in_its_file_is_the_edit_held() {
    let dir = Scratch::new("device");
    let path = dir.join("disk.hdf");
    let specs: Vec<PartitionSpec> = ["DH0:6", "DH1:6:ofs"]
        .iter()
        .map(|s| PartitionSpec::parse(s).unwrap())
        .collect();
    create::partitioned(&path, 32, &specs, "ffs-intl", WHEN).unwrap();
    let (mut held, mut kept) = both(&path);
    file_edits(&mut held, &mut kept);
    same(&mut held, &mut kept, "select", |s| {
        s.select_partition("DH1")
    });
    file_edits(&mut held, &mut kept);
    same(&mut held, &mut kept, "add a partition", |s| {
        s.add_partition("DH2", PartitionSize::Megabytes(4), ffs(), None)
    });
    same(&mut held, &mut kept, "add one of 2 KB blocks", |s| {
        s.add_partition_with("DH3", PartitionSize::Megabytes(4), ffs(), None, 2048)
    });
    same(&mut held, &mut kept, "rename one", |s| {
        s.rename_partition("DH2", "WORK")
    });
    same(&mut held, &mut kept, "delete one", |s| {
        s.delete_partition("DH3")
    });
    same(&mut held, &mut kept, "select", |s| {
        s.select_partition("WORK")
    });
    let root = held.root();
    same(&mut held, &mut kept, "put", |s| {
        s.add_file(root, b"kept", &pattern(90_000, 5))
    });
    same(&mut held, &mut kept, "grow", |s| {
        s.grow_partition("WORK", PartitionSize::Rest)
    });
    same(&mut held, &mut kept, "undo the grow", |s| {
        Ok::<_, EditError>(s.undo())
    });
    same(&mut held, &mut kept, "redo the grow", |s| {
        Ok::<_, EditError>(s.redo())
    });
    saved_alike(&dir, &mut held, &mut kept);
}

#[test]
fn an_image_left_in_its_file_holds_only_what_its_edits_wrote() {
    let dir = Scratch::new("held");
    let path = dir.join("disk.hdf");
    let geometry = Geometry::new(204_800, 1, 1, 512, 2).unwrap();
    std::fs::write(&path, format::blank(geometry, ffs(), "Big", WHEN).unwrap()).unwrap();
    let mut s = Session::open_over(&path, 0).unwrap();
    s.set_clock(Some(WHEN));
    assert_eq!(s.image_len(), 100 * 1024 * 1024);
    assert_eq!(s.held(), 0, "nothing written, nothing held");
    s.add_file(s.root(), b"small", b"a few bytes").unwrap();
    assert!(
        s.held() <= 8 * 512,
        "{} bytes held for one small file",
        s.held()
    );
    // Past 16 MB that is what opening does; below it, the image is held.
    assert!(Session::open(&path).unwrap().reads_in_place());
    let held = Session::open_over(&path, u64::MAX).unwrap();
    assert!(!held.reads_in_place());
    assert_eq!(held.held(), 100 * 1024 * 1024);
    let floppy = dir.join("disk.adf");
    std::fs::write(
        &floppy,
        format::blank(Geometry::DD_FLOPPY, ffs(), "Small", WHEN).unwrap(),
    )
    .unwrap();
    assert!(!Session::open(&floppy).unwrap().reads_in_place());
}

#[test]
fn saving_over_a_file_read_in_place_reads_the_new_one_and_keeps_editing() {
    let dir = Scratch::new("over");
    let path = dir.join("disk.adf");
    let blank = format::blank(Geometry::DD_FLOPPY, ffs(), "Over", WHEN).unwrap();
    std::fs::write(&path, &blank).unwrap();
    let mut s = Session::open_over(&path, 0).unwrap();
    s.set_clock(Some(WHEN));
    s.add_file(s.root(), b"one", &pattern(20_000, 1)).unwrap();
    let backup = s.save_over_original(true).unwrap().unwrap();
    assert!(
        std::fs::read(&backup).unwrap() == blank,
        "the backup is the original"
    );
    assert!(
        std::fs::read(&path).unwrap() == *s.bytes(),
        "the file holds the edit"
    );
    assert_eq!(s.held(), 0, "read again from the file it saved");

    s.add_file(s.root(), b"two", &pattern(20_000, 2)).unwrap();
    s.save_over_original(true).unwrap();
    assert!(
        std::fs::read(&path).unwrap() == *s.bytes(),
        "the second save"
    );
    assert!(s.undo() && s.undo(), "history survives the saves");
    assert!(*s.bytes() == blank, "both undone");
    s.save_over_original(true).unwrap();
    assert!(std::fs::read(&path).unwrap() == blank, "saved undone");
}

#[test]
fn a_file_read_in_place_that_changes_underneath_is_not_saved() {
    let dir = Scratch::new("changed");
    let path = dir.join("disk.adf");
    std::fs::write(
        &path,
        format::blank(Geometry::DD_FLOPPY, ffs(), "Live", WHEN).unwrap(),
    )
    .unwrap();
    let mut s = Session::open_over(&path, 0).unwrap();
    s.set_clock(Some(WHEN));
    s.add_file(s.root(), b"mine", b"an edit").unwrap();
    // Something else writes into the file the session reads from.
    let mut theirs = std::fs::read(&path).unwrap();
    theirs[2000] = 0xEE;
    std::fs::write(&path, &theirs).unwrap();
    let out = dir.join("out.adf");
    assert!(matches!(s.save_as(&out), Err(EditError::ChangedOnDisk)));
    assert!(!out.exists(), "nothing saved");
    assert!(matches!(
        s.save_over_original(false),
        Err(EditError::ChangedOnDisk)
    ));
    // Found changed while it is copied to a backup: no backup is left, and
    // the file is untouched.
    assert!(matches!(
        s.save_over_original(true),
        Err(EditError::ChangedOnDisk)
    ));
    assert!(!dir.join("disk.adf.orig").exists(), "no backup left");
    assert!(std::fs::read(&path).unwrap() == theirs, "theirs, untouched");
    // Held, the session has its own copy, and Save As is as safe as ever.
    let mut held = Session::open(&path).unwrap();
    std::fs::write(&path, b"replaced").unwrap();
    held.save_as(&out).unwrap();
}
