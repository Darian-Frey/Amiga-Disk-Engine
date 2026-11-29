//! Workbench icons in the Decoded view (F-033), across the corpus.
//!
//! The layout is AROS's `icon.library` reader's; the unit tests in
//! `ade_object::icon` build icons to it. What the corpus adds is the check a
//! hand-built icon cannot make: that the order and the conditions are right
//! on icons real Workbenches saved, which shows as the parts accounting for
//! every byte of the file. Local only; skips without the corpus.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "test scaffolding; an icon built by hand, byte by byte"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use ade_core::layers::object::icon;

#[test]
fn every_corpus_icon_decodes_and_accounts_for_its_bytes() {
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks");
    let Ok(read) = std::fs::read_dir(&corpus) else {
        eprintln!("skipping: no corpus");
        return;
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();

    let (mut icons, mut decoded, mut whole, mut failed) = (0usize, 0usize, 0usize, Vec::new());
    let mut thumbnails = 0usize;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for path in &paths {
        let Ok(image) = ade_core::Image::open(path) else {
            continue;
        };
        let Ok(volume) = image.volume() else { continue };
        let Ok(walk) = volume.walk(volume.root()) else {
            continue;
        };
        for (name, entry) in walk.entries.iter().filter(|(_, e)| e.kind.is_file()) {
            let Ok(contents) = volume.read_file(entry) else {
                continue;
            };
            let intact = contents.is_complete() && contents.faults.is_empty();
            let bytes = contents.into_bytes();
            if !icon::is_icon(&bytes) {
                continue;
            }
            icons += 1;
            // Through the view's own entry point, as the window and the CLI
            // reach it.
            match ade_core::decode::file(&entry.name, &bytes) {
                Ok(d) => {
                    decoded += 1;
                    assert!(d.title.starts_with("Workbench icon"), "{}", d.title);
                    let i = icon::parse(&bytes).unwrap();
                    *kinds.entry(i.kind.describe()).or_default() += 1;
                    if i.trailing == 0 {
                        whole += 1;
                    }
                    if let Some(p) = d.picture {
                        assert_eq!(p.argb.len(), p.width * p.height);
                    }
                    // The tree's thumbnail (F-039): the normal image alone,
                    // pen 0 transparent and every other pen opaque.
                    if let Some(normal) = i.image.as_ref() {
                        let t = ade_core::decode::icon_thumbnail(&bytes).unwrap();
                        assert_eq!((t.width, t.height), (normal.width, normal.height));
                        for (px, &pen) in t.argb.iter().zip(&normal.pens) {
                            assert_eq!(*px >> 24 == 0, pen == 0, "{name}");
                        }
                        thumbnails += 1;
                    }
                }
                Err(e) if intact => failed.push(format!(
                    "{}: {name}: {e}",
                    path.file_name().unwrap().to_string_lossy()
                )),
                Err(_) => {}
            }
        }
    }
    eprintln!(
        "{icons} icons: {decoded} decoded, {whole} with every byte accounted for, {thumbnails} \
         thumbnails; {} intact files refused; {kinds:?}",
        failed.len()
    );
    for f in &failed {
        eprintln!("  {f}");
    }
    // Measured 2026-10-26: 12,826 icons, 12,817 decoded, 5 intact files
    // refused — each ends partway through a part the header says follows.
    assert!(icons > 12_000, "{icons}");
    assert!(decoded * 1000 >= icons * 999, "{decoded} of {icons}");
    assert!(whole * 1000 >= decoded * 999, "{whole} of {decoded}");
    assert!(failed.len() <= 10, "{failed:?}");
}

/// A minimal icon, by hand: a 16 × 2 image of 2 planes — plane 0's top-left
/// pixel and plane 1's bottom-right set — for a Workbench 2 or later
/// (`revision`), as `ade_object::icon`'s own tests build one.
fn built(revision: u8) -> Vec<u8> {
    let mut b = vec![0u8; 78];
    b[0..2].copy_from_slice(&[0xE3, 0x10]);
    b[3] = 1; // do_Version
    b[17] = 4; // GFLG_GADGIMAGE
    b[22..26].copy_from_slice(&[0, 0, 0, 1]); // GadgetRender
    b[47] = revision; // do_Gadget.UserData's low byte
    b[48] = 3; // WBTOOL
    b[58..62].copy_from_slice(&[0x80, 0, 0, 0]); // no position
    let mut img = vec![0u8; 20];
    img[5] = 16; // width
    img[7] = 2; // height
    img[9] = 2; // depth
    img[14] = 3; // PlanePick
    b.extend_from_slice(&img);
    b.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 1]);
    b
}

#[test]
fn an_icons_thumbnail_is_its_normal_image_with_pen_0_transparent() {
    let t = ade_core::decode::icon_thumbnail(&built(1)).unwrap();
    assert_eq!((t.width, t.height, t.pixel_shape), (16, 2, (1, 2)));
    assert_eq!(
        t.argb.iter().filter(|&&p| p >> 24 != 0).count(),
        2,
        "two pens set"
    );
    // Pens 1 and 2 in Workbench 2's colours: black, then white.
    assert_eq!(t.argb[0], 0xFF00_0000);
    assert_eq!(t.argb[31], 0xFFFF_FFFF);
    assert_eq!(t.argb[1], 0, "pen 0 is transparent");
    assert!(ade_core::decode::icon_thumbnail(b"not an icon").is_none());
}
