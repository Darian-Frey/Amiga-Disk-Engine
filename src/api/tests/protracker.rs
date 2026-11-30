//! ProTracker's own replay routine as the song player's oracle (IMP-033).
//!
//! libopenmpt and libxmp are players written since, and where a module
//! leans on a quirk they disagree with each other. What settles a quirk is
//! the code that defined it: ProTracker 2.1A's vertical-blank replay
//! routine, `PT-Play_2.1a.s`, as ProTracker's own disk ships it
//! (`Protracker/Docs` on *ProTracker v3.61*'s disk in the corpus). The
//! routine is cut out of that source at run time, never kept here, and
//! assembled with vasm into a program that calls it once a tick and logs
//! what it told Paula (`protracker/driver.s`); Workbench runs the programs in
//! FS-UAE; and each log is compared, tick by tick, with what ADE's player
//! says each channel is doing. Nothing of the routine is changed but where
//! its writes to Paula's registers and the filter's port go, and its wait
//! for the DMA, which only makes the hardware ready.
//!
//! Its loop registers go to their own shadow, so a note's start and its loop
//! can both be read: the two writes `mt_DoRetrig` makes after a restart are
//! sent there — the second, a long, also writes the period register, as its
//! low word is `n_period`, so it is made as the two writes it is — and
//! `mt_SetDMA`'s `LEA $DFF000,A5`, which writes nothing else.
//!
//! The vertical-blank routine reads `Fxx` as speed whatever its value; the
//! tempo of `F20`–`FFF` is the CIA version's. Modules that set a tempo are
//! left out, since the routine would play them at another speed.
//!
//! Needs the corpus, vasm (`ADE_VASM`, or `vasmm68k_mot` on the path) and
//! the emulator (`emulator`); skips without any of them.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test scaffolding"
)]

mod emulator;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ade_core::layers::object::replay::{Player, Voice};
use ade_core::layers::object::tracker;
use emulator::{run, setup};

/// The most ticks compared of one song: two minutes at 50 a second.
const MAX_TICKS: usize = 6000;

/// Ticks the routine plays before its first row: it starts its counter at
/// 0 and reads a row when the counter reaches the speed, 6.
const LEAD: usize = 5;

/// Programs run in one Workbench.
const BATCH: usize = 40;

/// Bytes of the log a tick takes (`driver.s`).
const RECORD: usize = 68;

fn vasm() -> Option<String> {
    let candidate = std::env::var("ADE_VASM").unwrap_or_else(|_| "vasmm68k_mot".to_owned());
    Command::new(&candidate)
        .arg("-v")
        .output()
        .ok()
        .map(|_| candidate)
}

/// ProTracker 2.1A's replay routine, from ProTracker's own disk, with its
/// writes to Paula's registers and the filter's port sent to `shadow`, its
/// loop registers to `loopshadow`, and its DMA wait set to nothing.
fn replay_routine() -> Option<String> {
    let disk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../disks/ProTracker v3.61 (1996-08-22)(Cryptoburners - RD10)(PD)[a][68000 version].adf",
    );
    let image = ade_core::Image::open(&disk).ok()?;
    let volume = image.volume().ok()?;
    let entry = volume.lookup("Protracker/Docs/PT-Play_2.1a.s").ok()?;
    let source: String = volume
        .read_file(&entry)
        .ok()?
        .into_bytes()
        .iter()
        .map(|&b| if b == b'\r' { '\n' } else { char::from(b) })
        .collect();
    let from = source.find("DMAWait = 300")?;
    let to = source.find(";/* End of File */")?;
    let mut routine = source[from..to].replacen("DMAWait = 300", "DMAWait = 0", 1);
    // Every one of these must be found, or the routine is not the one this
    // was written for.
    for (write, to_loop) in [
        ("LEA\t$DFF000,A5", "LEA\tloopshadow,A5"),
        (
            "MOVE.L\tn_loopstart(A6),(A5)",
            "MOVE.L\tn_loopstart(A6),(loopshadow-shadow,A5)",
        ),
        (
            "MOVE.L\tn_replen(A6),4(A5)",
            "MOVE.W\tn_replen(A6),(loopshadow-shadow+4,A5)\n\tMOVE.W\tn_period(A6),6(A5)",
        ),
    ] {
        if routine.matches(write).count() != 1 {
            eprintln!("PT-Play_2.1a.s: {write} is not there once");
            return None;
        }
        routine = routine.replace(write, to_loop);
    }
    for (hardware, shadow) in [("$BFE001", "shadow+$200"), ("$DFF", "shadow+$")] {
        // The source writes these in either case.
        for variant in [hardware.to_owned(), hardware.to_lowercase()] {
            routine = routine.replace(&variant, shadow);
        }
    }
    Some(routine)
}

/// A module to compare, by a name and its bytes.
struct Case {
    name: String,
    bytes: Vec<u8>,
}

/// One cell: (row, channel, period, sample, effect, parameter).
type Cell = (usize, usize, u16, u8, u8, u8);

/// A four-channel module of one pattern holding `cells`, and two samples:
/// 1, 1,000 bytes of a ramp, not looping; and 2, 64 bytes, looping whole.
fn built(name: &str, cells: &[Cell]) -> Case {
    let mut m = vec![0u8; 1084];
    m[..name.len().min(20)].copy_from_slice(&name.as_bytes()[..name.len().min(20)]);
    for (at, words, repeat) in [(20usize, 500u16, 1u16), (50, 32, 32)] {
        m[at + 22] = (words >> 8) as u8;
        m[at + 23] = words as u8;
        m[at + 25] = 64;
        m[at + 28] = (repeat >> 8) as u8;
        m[at + 29] = repeat as u8;
    }
    m[950] = 1;
    m[1080..1084].copy_from_slice(b"M.K.");
    let mut pattern = vec![0u8; 1024];
    for &(row, ch, period, sample, effect, param) in cells {
        let at = row * 16 + ch * 4;
        pattern[at] = (sample & 0xF0) | (period >> 8) as u8;
        pattern[at + 1] = period as u8;
        pattern[at + 2] = ((sample & 0x0F) << 4) | effect;
        pattern[at + 3] = param;
    }
    m.extend(pattern);
    m.extend((0..1000u32).map(|i| (i * 7 % 256) as u8));
    m.extend((0..64u32).map(|i| if i < 32 { 0x40 } else { 0xC0 }));
    Case {
        name: name.to_owned(),
        bytes: m,
    }
}

/// Modules made for the questions IMP-033 asks, and for every effect.
fn built_cases() -> Vec<Case> {
    vec![
        // Periods that are no note: between table entries, and past them.
        built(
            "off-table periods",
            &[
                (0, 0, 124, 2, 0, 0),
                (4, 0, 115, 2, 0, 0),
                (8, 0, 430, 2, 0, 0),
                (12, 0, 900, 2, 0, 0),
                (16, 0, 124, 2, 0, 0x37),
                (20, 0, 430, 2, 0x1, 0x02),
            ],
        ),
        // Arpeggio from a period a fine slide moved off its note.
        built(
            "arpeggio after slides",
            &[
                (0, 0, 856, 2, 0xE, 0x11),
                (1, 0, 0, 0, 0x0, 0x01),
                (2, 0, 0, 0, 0x0, 0x37),
                (4, 1, 339, 2, 0xE, 0x21),
                (5, 1, 0, 0, 0x0, 0x05),
                (8, 2, 428, 2, 0x2, 0x03),
                (9, 2, 0, 0, 0x0, 0x47),
                (12, 3, 113, 2, 0x0, 0x0C),
            ],
        ),
        built(
            "slides and portamento",
            &[
                (0, 0, 428, 2, 0x1, 0x04),
                (1, 0, 0, 0, 0x2, 0x08),
                (2, 0, 214, 0, 0x3, 0x10),
                (3, 0, 0, 0, 0x3, 0x00),
                (4, 0, 0, 0, 0x5, 0x02),
                (5, 0, 856, 2, 0x3, 0x40),
                (6, 0, 0, 0, 0xE, 0x34),
                (7, 0, 400, 0, 0x3, 0x08),
                (8, 1, 120, 2, 0x1, 0x20),
                (9, 1, 0, 0, 0x2, 0xFF),
                (10, 1, 0, 0, 0x2, 0xFF),
            ],
        ),
        built(
            "vibrato and tremolo",
            &[
                (0, 0, 428, 2, 0x4, 0x48),
                (1, 0, 0, 0, 0x4, 0x00),
                (2, 0, 0, 0, 0x6, 0x02),
                (3, 0, 0, 0, 0xE, 0x41),
                (4, 0, 428, 2, 0x4, 0x8F),
                (5, 0, 0, 0, 0xE, 0x42),
                (6, 0, 428, 2, 0x4, 0x33),
                (8, 1, 428, 2, 0x7, 0x44),
                (9, 1, 0, 0, 0x7, 0x00),
                (10, 1, 0, 0, 0xE, 0x71),
                (11, 1, 428, 2, 0x7, 0x88),
                (12, 1, 0, 0, 0xC, 0x20),
                (13, 1, 0, 0, 0x7, 0xF8),
            ],
        ),
        built(
            "volume",
            &[
                (0, 0, 428, 2, 0xC, 0x30),
                (1, 0, 0, 0, 0xA, 0x04),
                (2, 0, 0, 0, 0xA, 0x50),
                (3, 0, 0, 0, 0xA, 0x44),
                (4, 0, 0, 0, 0xE, 0xA3),
                (5, 0, 0, 0, 0xE, 0xB9),
                (6, 0, 0, 0, 0xC, 0x50),
                (7, 0, 0, 0, 0xE, 0xC2),
                (8, 0, 428, 2, 0xE, 0xC0),
                (9, 0, 428, 1, 0, 0),
                (10, 0, 0, 2, 0, 0),
            ],
        ),
        built(
            "starts, offsets, retriggers and delays",
            &[
                (0, 0, 428, 1, 0x9, 0x02),
                (1, 0, 428, 1, 0x9, 0x00),
                (2, 0, 428, 1, 0x9, 0x08),
                (3, 0, 428, 2, 0x9, 0x08),
                (4, 1, 428, 1, 0xE, 0x92),
                (5, 1, 428, 1, 0xE, 0xD3),
                (6, 1, 428, 1, 0xE, 0xD9),
                (7, 1, 0, 0, 0xE, 0x93),
                (8, 2, 0, 1, 0, 0),
                (9, 2, 428, 0, 0, 0),
                (10, 2, 214, 2, 0xE, 0x5F),
                (11, 2, 214, 2, 0xE, 0x58),
            ],
        ),
        built(
            "speed, delays, loops and breaks",
            &[
                (0, 0, 428, 2, 0xF, 0x03),
                (2, 0, 0, 0, 0xE, 0x60),
                (4, 0, 0, 0, 0xE, 0x62),
                (5, 1, 0, 0, 0xE, 0xE2),
                (6, 1, 0, 0, 0xF, 0x01),
                (7, 1, 0, 0, 0xF, 0x00),
                (8, 2, 0, 0, 0xF, 0x09),
                (10, 3, 0, 0, 0xD, 0x00),
            ],
        ),
        finetunes(),
        built(
            "finetuned portamento",
            &[
                (0, 0, 428, 2, 0xE, 0x53),
                (1, 0, 214, 0, 0x3, 0x10),
                (2, 0, 0, 0, 0x3, 0x00),
                (3, 0, 0, 0, 0x3, 0x00),
                (8, 1, 428, 2, 0xE, 0x5B),
                (9, 1, 300, 0, 0x3, 0x10),
                (10, 1, 0, 0, 0x3, 0x00),
                (11, 1, 0, 0, 0x3, 0x00),
                (16, 2, 214, 2, 0xE, 0x5F),
                (17, 2, 856, 0, 0x5, 0x40),
                (18, 2, 0, 0, 0x3, 0x00),
                (24, 3, 640, 2, 0xE, 0x57),
                (25, 3, 113, 0, 0x3, 0xFF),
                (26, 3, 0, 0, 0x3, 0x00),
            ],
        ),
        built(
            "glissando and funk",
            &[
                (0, 0, 428, 2, 0xE, 0x31),
                (1, 0, 214, 0, 0x3, 0x08),
                (2, 0, 0, 0, 0x3, 0x00),
                (4, 1, 428, 2, 0xE, 0xF8),
                (5, 1, 0, 0, 0xE, 0xFF),
            ],
        ),
    ]
}

/// Every finetune's notes: for each finetune, a note on each channel set
/// to it by `E5x`, then arpeggios stepping up seven notes from it — 445 of
/// the 576 periods ProTracker's tables hold, less the three past the last
/// table's end, where the routine reads its own variables as periods and
/// ADE reads 0 (not modelled; nothing would mean it).
fn finetunes() -> Case {
    const C1_PERIODS: [u16; 4] = [856, 453, 240, 127];
    let mut cells = Vec::new();
    for f in 0..16u8 {
        for (c, &period) in C1_PERIODS.iter().enumerate() {
            let row = usize::from(f) * 4;
            cells.push((row, c, period, 2, 0xE, 0x50 | f));
            if f == 15 && c == 3 {
                continue;
            }
            for (k, arp) in [0x12u8, 0x34, 0x56].into_iter().enumerate() {
                cells.push((row + 1 + k, c, 0, 0, 0x0, arp));
            }
        }
    }
    built("finetunes", &cells)
}

/// Whether any pattern the song plays sets a tempo, which the routine would
/// read as a speed.
fn sets_tempo(bytes: &[u8], m: &tracker::Module) -> bool {
    let row_bytes = m.channels * 4;
    m.orders.iter().any(|&p| {
        let at = 1084 + usize::from(p) * 64 * row_bytes;
        bytes
            .get(at..at + 64 * row_bytes)
            .unwrap_or(&[])
            .chunks_exact(4)
            .any(|c| c[2] & 0x0F == 0x0F && c[3] >= 0x20)
    })
}

/// Every four-channel corpus module whose song sets no tempo, once each.
fn corpus_cases() -> Vec<Case> {
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks");
    let Ok(read) = fs::read_dir(&corpus) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in &paths {
        let Ok(image) = ade_core::Image::open(path) else {
            continue;
        };
        let Ok(volume) = image.volume() else { continue };
        let Ok(walk) = volume.walk(volume.root()) else {
            continue;
        };
        for (name, entry) in walk.entries.iter().filter(|(_, e)| e.kind.is_file()) {
            let Ok(c) = volume.read_file(entry) else {
                continue;
            };
            let bytes = c.into_bytes();
            if !tracker::is_module(&bytes) {
                continue;
            }
            let Ok(m) = tracker::parse(&bytes) else {
                continue;
            };
            if m.channels != 4 || m.orders.is_empty() || sets_tempo(&bytes, &m) {
                continue;
            }
            if !seen.insert(bytes.clone()) {
                continue;
            }
            let disk = path.file_stem().unwrap().to_string_lossy().into_owned();
            out.push(Case {
                name: format!("{disk}: {name}"),
                bytes,
            });
        }
    }
    out
}

/// What ADE's player says of every tick of the song, up to `MAX_TICKS`.
fn ade_ticks(bytes: &[u8]) -> Vec<Vec<Voice>> {
    let m = tracker::parse(bytes).unwrap();
    let mut player = Player::new(bytes, &m, 1000).unwrap();
    let mut ticks = vec![player.voices()];
    while ticks.len() < MAX_TICKS && player.skip_tick() {
        ticks.push(player.voices());
    }
    ticks
}

/// One channel on one tick of the routine's log.
#[derive(Debug, Clone, Copy)]
struct Logged {
    /// Where a note started on this tick, and its length in words.
    started: Option<(u32, u16)>,
    period: u16,
    volume: u16,
    /// The loop: where, and its length in words.
    then: (u32, u16),
}

/// The routine's log, a tick at a time.
struct Tick {
    filter: u8,
    channels: [Logged; 4],
}

fn read_log(log: &[u8]) -> Vec<Tick> {
    let be16 = |b: &[u8]| (u16::from(b[0]) << 8) | u16::from(b[1]);
    let be32 = |b: &[u8]| (u32::from(be16(&b[..2])) << 16) | u32::from(be16(&b[2..4]));
    log.chunks_exact(RECORD)
        .map(|r| {
            let channels = std::array::from_fn(|c| {
                let at = 4 + c * 16;
                let start = be32(&r[at..]);
                Logged {
                    started: (start != u32::MAX).then(|| (start, be16(&r[at + 4..]))),
                    period: be16(&r[at + 6..]),
                    volume: be16(&r[at + 8..]),
                    then: (be32(&r[at + 10..]), be16(&r[at + 14..])),
                }
            });
            Tick {
                filter: r[2],
                channels,
            }
        })
        .collect()
}

/// Where ADE and the routine first part, by what: (what, tick, channel,
/// ADE's value, the routine's).
#[derive(Debug)]
struct Parting {
    what: &'static str,
    tick: usize,
    channel: usize,
    ade: String,
    protracker: String,
}

fn compare(ade: &[Vec<Voice>], log: &[Tick]) -> Vec<Parting> {
    let mut first: Vec<Parting> = Vec::new();
    let mut note = |p: Parting| {
        if !first.iter().any(|f| f.what == p.what) {
            first.push(p);
        }
    };
    for (t, voices) in ade.iter().enumerate() {
        let Some(tick) = log.get(t + LEAD) else {
            break;
        };
        for (c, v) in voices.iter().enumerate().take(4) {
            let pt = tick.channels[c];
            let part = |what, ade: String, pt: String| Parting {
                what,
                tick: t,
                channel: c + 1,
                ade,
                protracker: pt,
            };
            if v.period != pt.period {
                note(part("period", v.period.to_string(), pt.period.to_string()));
            }
            if u16::from(v.volume) != pt.volume {
                note(part("volume", v.volume.to_string(), pt.volume.to_string()));
            }
            let ours = v
                .started
                .then(|| v.start.map(|(at, len)| (at as u32, len)))
                .flatten();
            if ours != pt.started {
                note(part(
                    "a note's start",
                    format!("{ours:?}"),
                    format!("{:?}", pt.started),
                ));
            }
            let then = (v.then.0 as u32, v.then.1);
            if then != pt.then {
                note(part(
                    "the loop",
                    format!("{then:?}"),
                    format!("{:?}", pt.then),
                ));
            }
        }
    }
    first
}

#[test]
fn protracker_plays_what_ade_plays() {
    let Some(setup) = setup() else { return };
    let Some(vasm) = vasm() else {
        eprintln!("skipping: no vasm (set ADE_VASM)");
        return;
    };
    let Some(routine) = replay_routine() else {
        eprintln!("skipping: no corpus, or no PT-Play_2.1a.s on ProTracker's disk");
        return;
    };
    let mut cases = built_cases();
    let built_count = cases.len();
    if std::env::var_os("ADE_PROTRACKER_CORPUS").is_some() {
        cases.extend(corpus_cases());
    }
    // A tool for looking into one: only the cases whose name holds this.
    if let Ok(only) = std::env::var("ADE_PROTRACKER_ONLY") {
        cases.retain(|c| c.name.contains(&only));
    }
    if let Some(keep) = std::env::var_os("ADE_PROTRACKER_KEEP") {
        fs::create_dir_all(&keep).unwrap();
        let mut names = String::new();
        for (i, c) in cases.iter().enumerate() {
            let _ = writeln!(names, "m{i}\t{}", c.name);
        }
        fs::write(Path::new(&keep).join("names.txt"), names).unwrap();
    }

    let dir = std::env::temp_dir().join(format!("ade-protracker-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("replay.s"), &routine).unwrap();
    fs::write(dir.join("driver.s"), include_str!("protracker/driver.s")).unwrap();
    let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut expected = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let ade = ade_ticks(&case.bytes);
        let ticks = ade.len() + LEAD;
        // A module cut short is padded with zeros to the size its header
        // gives, which ADE reads past the file's end as: else the routine's
        // start, which clears four bytes at each sample's start, writes over
        // whatever follows it in the Amiga's memory.
        let short_by = tracker::parse(&case.bytes).unwrap().short_by;
        fs::write(dir.join(format!("m{i}.mod")), &case.bytes).unwrap();
        fs::write(
            dir.join(format!("m{i}.s")),
            format!(
                "TICKS = {ticks}\n\tinclude \"driver.s\"\n\tsection data,data\n\
                 outname\tdc.b \"SYS:out/m{i}.log\",0\n\teven\nmt_data\tincbin \"m{i}.mod\"\n\
                 \tds.b\t{}\n",
                short_by + 4
            ),
        )
        .unwrap();
        let program = dir.join(format!("m{i}"));
        let out = Command::new(&vasm)
            .current_dir(&dir)
            .args(["-quiet", "-nocase", "-Fhunkexe", "-nosym", "-o"])
            .arg(&program)
            .arg(format!("m{i}.s"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}: vasm says {}",
            case.name,
            String::from_utf8_lossy(&out.stderr)
        );
        inputs.push((format!("m{i}"), fs::read(&program).unwrap()));
        expected.push(ade);
    }
    // In batches, one Workbench each: a minute or so apiece, so a crash or
    // a closed window costs one batch, not the run.
    let mut logs: Vec<Option<Vec<u8>>> = vec![None; cases.len()];
    for (b, batch) in inputs.chunks(BATCH).enumerate() {
        let first = b * BATCH;
        let inputs_ref: Vec<(&str, &[u8])> = batch
            .iter()
            .map(|(n, bytes)| (n.as_str(), bytes.as_slice()))
            .collect();
        let mut script = String::new();
        for i in first..first + batch.len() {
            let _ = writeln!(script, "SYS:in/m{i}");
        }
        let limit = Duration::from_secs(120 + 3 * batch.len() as u64);
        let outcome = run(
            &setup,
            &format!("protracker-{b}"),
            &[],
            &inputs_ref,
            &script,
            limit,
        )
        .unwrap_or_else(|e| panic!("batch {b} (cases {first}–): {e}"));
        for (i, log) in logs.iter_mut().enumerate().skip(first).take(batch.len()) {
            *log = fs::read(outcome.out.join(format!("m{i}.log"))).ok();
        }
    }

    let mut agree = 0usize;
    let mut report = String::new();
    for (i, (case, ade)) in cases.iter().zip(&expected).enumerate() {
        let log = logs[i]
            .take()
            .unwrap_or_else(|| panic!("{}: no log", case.name));
        let log = read_log(&log);
        assert_eq!(
            log.len(),
            ade.len() + LEAD,
            "{}: the log is short",
            case.name
        );
        let partings = compare(ade, &log);
        if let Some(keep) = std::env::var_os("ADE_PROTRACKER_KEEP") {
            write_side_by_side(Path::new(&keep), i, &case.name, ade, &log);
        }
        if partings.is_empty() {
            agree += 1;
        } else {
            let _ = writeln!(
                report,
                "{}{}:",
                if i < built_count { "built " } else { "" },
                case.name
            );
            for p in &partings {
                let _ = writeln!(
                    report,
                    "  {} at tick {} channel {}: ADE {}, ProTracker {}",
                    p.what, p.tick, p.channel, p.ade, p.protracker
                );
            }
        }
        // The filter: E00 on, E01 off, the port's bit 1 set when off.
        let _ = log.iter().map(|t| t.filter).max();
    }
    eprintln!("{agree} of {} agree tick for tick\n{report}", cases.len());
    assert_eq!(agree, cases.len(), "ADE and ProTracker part:\n{report}");
    let _ = fs::remove_dir_all(&dir);
}

/// Both, tick by tick, into `<keep>/m<i>.txt`: a tool for reading a
/// parting, written when `ADE_PROTRACKER_KEEP` names a folder.
fn write_side_by_side(keep: &Path, i: usize, name: &str, ade: &[Vec<Voice>], log: &[Tick]) {
    fs::create_dir_all(keep).unwrap();
    let mut text = format!(
        "{name}\ntick filter; per channel: ADE period/volume start loop | ProTracker the same; * where they part\n"
    );
    for (t, voices) in ade.iter().enumerate() {
        let Some(tick) = log.get(t + LEAD) else { break };
        let _ = write!(text, "{t:5} f{} ", tick.filter);
        for (c, v) in voices.iter().enumerate().take(4) {
            let pt = tick.channels[c];
            let ours = v
                .started
                .then(|| v.start.map(|(a, l)| (a as u32, l)))
                .flatten();
            let then = (v.then.0 as u32, v.then.1);
            let mark = if v.period != pt.period
                || u16::from(v.volume) != pt.volume
                || ours != pt.started
                || then != pt.then
            {
                '*'
            } else {
                ' '
            };
            let show = |s: Option<(u32, u16)>| {
                s.map_or_else(|| "-".to_owned(), |(a, l)| format!("{a}+{l}"))
            };
            let _ = write!(
                text,
                "{mark}{:4}/{:2} {} {}+{} | {:4}/{:2} {} {}+{}  ",
                v.period,
                v.volume,
                show(ours),
                then.0,
                then.1,
                pt.period,
                pt.volume,
                show(pt.started),
                pt.then.0,
                pt.then.1
            );
        }
        text.push('\n');
    }
    fs::write(keep.join(format!("m{i}.txt")), text).unwrap();
}
