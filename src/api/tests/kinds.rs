//! What the window calls every corpus file (F-040).
//!
//! Every file on every corpus disk is named by `decode::kind`, and the count
//! of each kind is held here exactly as measured. A rule that names more
//! moves files out of data and into its kind and nowhere else, so a change
//! to any other count means a file named before is named differently now —
//! which F-040 promises never happens. When a stage adds a rule, its counts
//! are measured, checked against a file-by-file comparison with the build
//! before it, and written here.
//!
//! Measured 2026-11-30, each stage against the build before it, file by
//! file. Stage 1: 835 of the 164,363 files left data — 600 IFF files of 22
//! types ADE does not read, 177 OctaMED modules and 58 AIFF sounds — and
//! 1,727 Workbench 1.x drawer records are said in words, kind data (first
//! counted as icons: BUG-042). Stage 2: 9,236 more, packed, by 61 tags.
//! Stage 3: 3,928 AMOS banks, bank sets and programs whose lengths add up.
//! In none did a file named before change kind. Local only; skips without the
//! corpus.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test scaffolding"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use ade_core::decode::{FileKind, kind};

/// Each kind's count over the corpus, as measured.
const EXPECTED: [(FileKind, usize); 21] = [
    (FileKind::Empty, 248),
    (FileKind::Program, 27_629),
    (FileKind::Library, 5_566),
    (FileKind::Font, 4_046),
    (FileKind::Keymap, 1_391),
    (FileKind::Printer, 2_173),
    (FileKind::Icon, 12_826),
    (FileKind::Picture, 5_019),
    (FileKind::Animation, 74),
    (FileKind::Sound, 2_660),
    (FileKind::Music, 793),
    (FileKind::Text, 13_226),
    (FileKind::Catalog, 1_860),
    (FileKind::Preferences, 1_927),
    (FileKind::Datatype, 101),
    (FileKind::Packed, 18_254),
    (FileKind::Archive, 41),
    (FileKind::DiskImage, 2),
    (FileKind::Data, 61_999),
    (FileKind::Iff, 600),
    (FileKind::Amos, 3_928),
];

#[test]
fn every_corpus_file_is_named_as_measured() {
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks");
    let Ok(read) = std::fs::read_dir(&corpus) else {
        eprintln!("skipping: no corpus");
        return;
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in &paths {
        let Ok(image) = ade_core::Image::open(path) else {
            continue;
        };
        let Ok(volume) = image.volume() else { continue };
        let Ok(walk) = volume.walk(volume.root()) else {
            continue;
        };
        for (_, entry) in walk.entries.iter().filter(|(_, e)| e.kind.is_file()) {
            let Ok(c) = volume.read_file(entry) else {
                continue;
            };
            let k = kind(&entry.name, &c.into_bytes());
            *counts.entry(format!("{k:?}")).or_default() += 1;
        }
    }
    let expected: BTreeMap<String, usize> = EXPECTED
        .iter()
        .map(|(k, n)| (format!("{k:?}"), *n))
        .collect();
    assert_eq!(
        EXPECTED.len(),
        FileKind::ALL.len(),
        "a kind with no expected count"
    );
    let measured: BTreeMap<String, usize> = expected
        .keys()
        .map(|k| (k.clone(), counts.get(k).copied().unwrap_or(0)))
        .collect();
    assert_eq!(measured, expected);
}
