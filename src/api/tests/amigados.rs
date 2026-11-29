//! AmigaDOS itself as an oracle (D-023).
//!
//! Every other check on what ADE writes is a reader — ADE's health report and
//! ADFlib — and neither boots a disk or is AmigaDOS. Here Workbench 3.1 runs
//! in FS-UAE: ADE extracts the Workbench disk into a folder, FS-UAE mounts it
//! as the boot drive, a startup-sequence runs the commands and writes what
//! they say into that folder, and a marker file tells this harness to stop
//! the emulator.
//!
//! Configured, never found: `ADE_KICKSTART` (a Kickstart 3.1 ROM),
//! `ADE_WORKBENCH` (a Workbench 3.1 disk) and `fs-uae` on the path or named
//! by `ADE_FSUAE`. Without them every test here prints why and passes, so CI
//! and a fresh clone are unaffected. The ROM and Workbench are copyrighted
//! and never enter the repository (D-010).
//!
//! Five things a run must respect, each found by a run that did not:
//! - **A requester waits forever.** "Please insert volume" stalls the script,
//!   so every run has a limit and fails with the emulator's log when the
//!   marker has not appeared.
//! - **AmigaDOS writes lazily.** Stopped at the marker, a floppy is left
//!   half-written; the script locks it and waits before leaving the marker.
//! - **Locking is the harness's, and so is booting.** A drive locked twice, or
//!   one that does not exist, is a requester; a partition that ties with the
//!   boot folder may boot instead (IMP-028).
//! - **The machine must not be idle.** FS-UAE can lose a reply and sleep for
//!   good; a process waiting in the background stops it (IMP-030).
//! - **Scripts are Latin-1**, as AmigaDOS reads them.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::panic,
    clippy::manual_assert_eq,
    reason = "test scaffolding; file contents are compared with assert!, since assert_eq! would \
              print tens of kilobytes of each"
)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ade_core::Image;
use ade_core::edit::Session;
use ade_core::layers::block::Geometry;
use ade_core::layers::filesystem::dostype::Dostype;
use ade_core::layers::filesystem::format::{self, Stamp};
use ade_core::unpack::unpack;

const WHEN: Stamp = Stamp {
    days: 17_000,
    mins: 1,
    ticks: 0,
};

/// One emulator at a time: each is a whole machine, and two windows racing
/// for the screen make a failure harder to read (D-023 part 5).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Setup {
    kickstart: PathBuf,
    workbench: PathBuf,
    fsuae: String,
    /// `xvfb-run`, when installed, so the emulator draws to no screen.
    xvfb: bool,
}

fn setup() -> Option<Setup> {
    let why = |reason: &str| {
        eprintln!("skipping: {reason} (D-023)");
        None
    };
    let Some(kickstart) = std::env::var_os("ADE_KICKSTART").map(PathBuf::from) else {
        return why("ADE_KICKSTART names no Kickstart 3.1 ROM");
    };
    let Some(workbench) = std::env::var_os("ADE_WORKBENCH").map(PathBuf::from) else {
        return why("ADE_WORKBENCH names no Workbench 3.1 disk");
    };
    if !kickstart.is_file() || !workbench.is_file() {
        return why("ADE_KICKSTART or ADE_WORKBENCH is not a file");
    }
    let fsuae = std::env::var("ADE_FSUAE").unwrap_or_else(|_| "fs-uae".to_owned());
    let runs = |program: &str, arg: &str| {
        Command::new(program)
            .arg(arg)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    };
    if !runs(&fsuae, "--version") {
        return why("no fs-uae on the path (set ADE_FSUAE)");
    }
    let xvfb = runs("xvfb-run", "--help");
    if !xvfb && std::env::var_os("DISPLAY").is_none() {
        return why("no display and no xvfb-run");
    }
    Some(Setup {
        kickstart,
        workbench,
        fsuae,
        xvfb,
    })
}

/// What a run left behind.
struct Outcome {
    /// The run's folder, the boot folder and `out` in it: gone when the test
    /// passes. A run that leaves no marker is not an outcome, and its folder
    /// — the screen is in it — stays.
    _run: Scratch,
    /// The boot folder's `out`, where the script wrote.
    out: PathBuf,
    /// Times Kickstart started: 1 for a machine that booted once.
    resets: usize,
    /// Illegal instructions the CPU met — what running zeros comes to.
    illegal: usize,
}

/// The assigns Workbench's own startup-sequence makes that the commands
/// used here need: `Format` will not start without `ENV:`.
const PRELUDE: &str = "C:SetPatch QUIET
FailAt 1000
C:MakeDir RAM:T RAM:ENV RAM:ENV/Sys
Assign ENV: RAM:ENV
Assign T: RAM:T
Assign LOCALE: SYS:Locale
Assign KEYMAPS: DEVS:Keymaps
Run >NIL: <NIL: C:Execute S:awake
";

/// Run in the background for as long as the machine is: a process that does
/// nothing but wait. Without one, FS-UAE now and then stops part-way through
/// a long copy with the Amiga idle and every I/O thread asleep, as if a reply
/// had been lost: 4 runs in 16 of a script made to show it, and 0 in 32 with
/// it (IMP-030). Why it helps is not known. It touches no disk.
const AWAKE: &str = "Lab again\nC:Wait 2\nSkip again BACK\n";

/// Boot Workbench 3.1 with `floppies` in DF0 and DF1, run `commands`, and
/// return when the script says it is done. `inputs` are copied into the boot
/// folder's `in` first, for the script to read as `SYS:in/<name>`.
fn run(
    setup: &Setup,
    name: &str,
    floppies: &[&Path],
    inputs: &[(&str, &[u8])],
    commands: &str,
    limit: Duration,
) -> Result<Outcome, String> {
    run_with(setup, name, (floppies, &[]), inputs, commands, limit)
}

/// A hardfile to mount, and the drives AmigaDOS makes of it: its unit's
/// `DH<n>:` for a raw one, its partitions' own names for a partitioned one.
/// The test says which, since the reader that could is under test.
struct Hardfile<'a> {
    path: &'a Path,
    drives: &'a [&'a str],
}

/// The boot folder's boot priority: above any partition a test makes
/// bootable — a tie at 0 boots either (IMP-028) — and below DF0's 5, so that
/// a floppy is still offered first (BUG-023).
const BOOT_PRIORITY: i32 = 4;

/// The startup-sequence: `commands`, then every drive locked — which flushes
/// it — and the marker.
fn startup(name: &str, commands: &str, floppies: usize, hardfiles: &[Hardfile]) -> String {
    assert!(
        !commands.to_ascii_lowercase().contains("c:lock "),
        "{name}: the harness locks the drives; a second lock hangs the Amiga (IMP-028)"
    );
    let mut script = String::from(PRELUDE);
    script.push_str(commands);
    for drive in 0..floppies {
        let _ = writeln!(script, "C:Lock DF{drive}: ON");
    }
    for drive in hardfiles.iter().flat_map(|h| h.drives) {
        let _ = writeln!(script, "C:Lock {drive}: ON");
    }
    script.push_str("C:Wait 3\nEcho \"done\" >SYS:out/done\nEndCLI\n");
    script
}

/// As [`run`], with `hardfiles` mounted as units 1, 2 … beside the floppies.
/// Every drive named is locked when the script ends, and by nothing else: a
/// drive locked twice hangs on a requester (IMP-028). A raw hardfile is given FS-UAE's default geometry — 32 sectors,
/// 1 surface, 2 reserved blocks — which is the shape ADE writes, and which
/// stops at 65,535 cylinders: a little under 1 GB.
fn run_with(
    setup: &Setup,
    name: &str,
    (floppies, hardfiles): (&[&Path], &[Hardfile]),
    inputs: &[(&str, &[u8])],
    commands: &str,
    limit: Duration,
) -> Result<Outcome, String> {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = std::env::temp_dir().join(format!("ade-amigados-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let boot = dir.join("boot");
    fs::create_dir_all(&boot).unwrap();

    let workbench = Image::from_bytes(fs::read(&setup.workbench).unwrap()).unwrap();
    unpack(&workbench.volume().unwrap(), &boot).unwrap();
    let out = boot.join("out");
    fs::create_dir_all(&out).unwrap();
    fs::create_dir_all(boot.join("in")).unwrap();
    for (file, bytes) in inputs {
        fs::write(boot.join("in").join(file), bytes).unwrap();
    }
    fs::write(boot.join("S/cr"), b"\n").unwrap();
    fs::write(boot.join("S/awake"), AWAKE).unwrap();

    let script = startup(name, commands, floppies.len(), hardfiles);
    fs::write(boot.join("S/Startup-Sequence"), latin1(&script)).unwrap();

    let mut config = format!(
        "[fs-uae]\namiga_model = A1200\nkickstart_file = {}\n\
         hard_drive_0 = {}\nhard_drive_0_label = Boot\n\
         hard_drive_0_priority = {BOOT_PRIORITY}\n\
         writable_floppy_images = 1\nfloppy_drive_speed = 0\n\
         fullscreen = 0\nuae_sound_output = none\nbase_dir = {}\n",
        setup.kickstart.display(),
        boot.display(),
        dir.join("base").display(),
    );
    for (drive, floppy) in floppies.iter().enumerate() {
        let _ = writeln!(config, "floppy_drive_{drive} = {}", floppy.display());
    }
    for (unit, hardfile) in hardfiles.iter().enumerate() {
        let _ = writeln!(
            config,
            "hard_drive_{} = {}",
            unit + 1,
            hardfile.path.display()
        );
    }
    let cfg = dir.join("run.fs-uae");
    fs::write(&cfg, config).unwrap();

    let mut command = if setup.xvfb {
        let mut c = Command::new("xvfb-run");
        c.args(["-a", &setup.fsuae]);
        c
    } else {
        Command::new(&setup.fsuae)
    };
    // Its own process group, so stopping it stops xvfb-run's children too.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .arg(&cfg)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("starting fs-uae: {e}"))?;

    let done = out.join("done");
    let start = Instant::now();
    while !done.exists() && start.elapsed() < limit {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    // A run that left no marker is stuck on something only the screen shows
    // — every hang so far was a requester or a crash there (IMP-022) — so
    // the screen is kept before the emulator goes.
    let screen = if done.exists() || setup.xvfb {
        None
    } else {
        screenshot(&dir)
    };
    stop(&mut child);

    let log = fs::read_to_string(dir.join("base/Cache/Logs/fs-uae.log.txt")).unwrap_or_default();
    let resets = log.matches("Reset at").count();
    let illegal = log.matches("Illegal instruction").count();
    if !done.exists() {
        let tail: Vec<&str> = log.lines().rev().take(25).collect();
        let seen = screen.map_or_else(
            || {
                "no screenshot (needs xwininfo and ImageMagick's import, and a visible \
                display)"
                    .to_owned()
            },
            |p| format!("the screen is in {}", p.display()),
        );
        return Err(format!(
            "{name}: no marker after {:?}: {resets} resets, {illegal} illegal instructions; \
             {seen}; the log ends\n{}",
            start.elapsed(),
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    Ok(Outcome {
        _run: Scratch(dir),
        out,
        resets,
        illegal,
    })
}

/// Stop the emulator and everything it started.
fn stop(child: &mut std::process::Child) {
    // Asked to quit first, and given time to: FS-UAE keeps written floppy
    // tracks in memory and writes them back to the image when it quits. A
    // KILL straight after the marker intermittently left disks half-written
    // — a link deleted from its directory but still named by its object's
    // chain, blocks marked used that nothing reached — states AmigaDOS
    // never wrote, failing tests that passed when the same steps ran again.
    let group = format!("-{}", child.id());
    let _ = Command::new("kill").args(["-TERM", "--", &group]).status();
    let quitting = Instant::now();
    while quitting.elapsed() < Duration::from_secs(15) {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
    // And the child itself, should the group kill not have reached it: a
    // harness that waits on a live emulator never returns.
    let _ = child.kill();
    let _ = child.wait();
}

/// The FS-UAE window, saved as `timeout.png` in `dir`, if the tools to take
/// it are installed (IMP-022). Only the emulator's window, found by its
/// title — never the whole screen, which is somebody's desktop. A window
/// partly covered by another may show what covers it.
fn screenshot(dir: &Path) -> Option<PathBuf> {
    let tree = Command::new("xwininfo")
        .args(["-root", "-tree"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let listing = String::from_utf8_lossy(&tree.stdout);
    let id = listing
        .lines()
        .find(|l| l.contains("\"FS-UAE"))?
        .split_whitespace()
        .next()?
        .to_owned();
    let path = dir.join("timeout.png");
    let taken = Command::new("import")
        .args(["-window", &id])
        .arg(&path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?
        .success();
    (taken && path.is_file()).then_some(path)
}

/// AmigaDOS reads a script as Latin-1; every character here must be one.
fn latin1(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(u32::from(c)).expect("a script must be Latin-1"))
        .collect()
}

fn dostype(flags: u8) -> Dostype {
    Dostype::from_raw(0x444F_5300 | u32::from(flags)).unwrap()
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed) ^ (i >> 8) as u8)
        .collect()
}

fn floppy(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn scratch(name: &str) -> Scratch {
    Scratch(std::env::temp_dir().join(format!("ade-amigados-disks-{}-{name}", std::process::id())))
}

/// A scratch folder, removed when the test that made it passes and kept when
/// it fails, its path said, so a failure can be looked at (IMP-031).
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("kept for a look: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[test]
fn a_disk_ade_formats_does_not_boot_and_kickstart_passes_over_it() {
    // BUG-023's regression. A valid boot checksum over zeroed code made
    // Kickstart run the zeros and reset forever; with the folder at the
    // default boot priority, the floppy is offered first, so a disk that
    // boots would never let the script run.
    let Some(setup) = setup() else { return };
    let blank = format::blank(Geometry::DD_FLOPPY, dostype(1), "Blank", WHEN).unwrap();
    let dir = scratch("boot");

    let disk = floppy(&dir, "blank.adf", &blank);

    let outcome = run(
        &setup,
        "boot",
        &[&disk],
        &[],
        "C:Info DF0: >SYS:out/info.txt\n",
        Duration::from_secs(60),
    )
    .unwrap();
    assert_eq!(
        outcome.illegal, 0,
        "the CPU ran something it should not have"
    );
    assert_eq!(outcome.resets, 1, "the machine started more than once");
    let info = fs::read(outcome.out.join("info.txt")).unwrap();
    assert!(
        String::from_utf8_lossy(&info).contains("Blank"),
        "AmigaDOS mounted the disk: {}",
        String::from_utf8_lossy(&info)
    );
}

#[test]
fn amigados_finds_and_reads_what_ade_writes_by_name() {
    // Walking a directory cannot see a wrong hash slot (CLAUDE.md, F-031):
    // `Copy` with a path makes AmigaDOS hash each name and walk that one
    // chain. Accented names, on an international volume and on one hashed
    // the old way, because the two hash `ü` differently.
    let Some(setup) = setup() else { return };
    let dir = scratch("read");
    let mut disks = Vec::new();
    let mut wanted = Vec::new();
    for (drive, (flags, label)) in [(3u8, "Intl"), (0u8, "Plain")].into_iter().enumerate() {
        let blank = format::blank(Geometry::DD_FLOPPY, dostype(flags), label, WHEN).unwrap();
        let mut s = Session::from_bytes(blank).unwrap();
        s.set_clock(Some(WHEN));
        let folder = s.make_dir(s.root(), b"St\xfcff").unwrap();
        // Long enough to need an extension block on OFS: 72 data blocks.
        let data = pattern(40_000 + drive * 777, flags);
        s.add_file(folder, b"f\xfcr.bin", &data).unwrap();
        disks.push(floppy(&dir, &format!("{label}.adf"), &s.bytes()));
        wanted.push((label, data));
    }

    let commands = "C:Copy \"Intl:Stüff/für.bin\" SYS:out/intl.bin\n\
                    C:Copy \"Plain:Stüff/für.bin\" SYS:out/plain.bin\n";
    let paths: Vec<&Path> = disks.iter().map(PathBuf::as_path).collect();
    let outcome = run(
        &setup,
        "read",
        &paths,
        &[],
        commands,
        Duration::from_secs(60),
    )
    .unwrap();
    for (label, data) in wanted {
        let got = fs::read(outcome.out.join(format!("{}.bin", label.to_lowercase())))
            .unwrap_or_else(|_| panic!("{label}: AmigaDOS did not find the file by name"));
        assert!(got == data, "{label}: AmigaDOS read different bytes");
    }
}

#[test]
fn ade_reads_what_amigados_formats_and_writes() {
    // The other direction, from a disk ADE never touched until the end:
    // Workbench's own `Format` on a zeroed image, a folder, and a file copied
    // on. ADE must find no fault, and read the file back byte for byte.
    let Some(setup) = setup() else { return };
    let dir = scratch("write");

    let disk = floppy(&dir, "zeros.adf", &vec![0u8; 901_120]);
    let data = pattern(30_000, 7);
    let commands = "SYS:System/Format DRIVE DF0: NAME Real FFS NOICONS <S:cr >NIL:\n\
                    C:MakeDir Real:Dätä\n\
                    C:Copy SYS:in/data.bin Real:Dätä/ünïcode.bin\n";
    let outcome = run(
        &setup,
        "write",
        &[&disk],
        &[("data.bin", &data)],
        commands,
        Duration::from_secs(120),
    );
    outcome.unwrap();

    let bytes = fs::read(&disk).unwrap();
    // What `Format` writes in block 0 is what ADE's formatter writes
    // (BUG-023): the dostype, then zeros. Block 1 is not compared: a full
    // format fills every block on the disk with `DOS`-and-a-counter, and
    // leaves that in block 1.
    let ours = format::blank(Geometry::DD_FLOPPY, dostype(1), "Real", WHEN).unwrap();
    assert_eq!(bytes[..512], ours[..512], "block 0 differs");

    let health = ade_core::health::examine(bytes.clone());
    let faults: Vec<String> = health
        .findings
        .iter()
        .filter(|f| f.severity >= ade_core::Severity::Warning)
        .map(|f| format!("{}: {}", f.code, f.message))
        .collect();
    assert!(faults.is_empty(), "{faults:?}");
    let image = Image::from_bytes(bytes).unwrap();
    let volume = image.volume().unwrap();
    let entry = volume.lookup("Dätä/ünïcode.bin").unwrap();
    assert!(volume.read_file(&entry).unwrap().bytes == data);
}

#[test]
fn a_disk_amigados_has_only_formatted_reads_as_blank() {
    // A full `Format` writes a fill — `DOS` and a counter — into every block
    // on the disk, then the rootblock and bitmap over it. Nothing has been
    // put on the disk, so nothing on it is data.
    let Some(setup) = setup() else { return };
    let dir = scratch("fresh");

    let disk = floppy(&dir, "zeros.adf", &vec![0u8; 901_120]);
    run(
        &setup,
        "fresh",
        &[&disk],
        &[],
        "SYS:System/Format DRIVE DF0: NAME Fresh FFS NOICONS <S:cr >NIL:\n",
        Duration::from_secs(120),
    )
    .unwrap();

    let health = ade_core::health::examine(fs::read(&disk).unwrap());
    let faults: Vec<String> = health
        .findings
        .iter()
        .filter(|f| f.severity >= ade_core::Severity::Warning)
        .map(|f| format!("{}: {}", f.code, f.message))
        .collect();
    assert!(faults.is_empty(), "{faults:?}");
}

#[test]
fn amigados_writes_into_every_directory_ade_makes_on_a_dircache_disk() {
    // BUG-025. AmigaDOS's filesystem crashed writing into a directory with
    // no cache chain — the root of a blank `DOS\5` disk, and a directory
    // `ade mkdir` made. Every directory ADE makes now has one, and one
    // emptied by deleting keeps an empty block rather than none.
    let Some(setup) = setup() else { return };
    let blank = format::blank(Geometry::DD_FLOPPY, dostype(5), "Cached", WHEN).unwrap();
    let mut s = Session::from_bytes(blank).unwrap();
    s.set_clock(Some(WHEN));
    let root = s.root();
    s.make_dir(root, b"Made").unwrap();
    let emptied = s.make_dir(root, b"Emptied").unwrap();
    let file = s.add_file(emptied, b"gone", b"soon deleted").unwrap();
    s.delete(file).unwrap();
    let dir = scratch("cached");

    let disk = floppy(&dir, "cached.adf", &s.bytes());

    let data = pattern(5_000, 3);
    let commands = "C:Copy SYS:in/data.bin Cached:top.bin\n\
                    C:Copy SYS:in/data.bin Cached:Made/inner.bin\n\
                    C:Copy SYS:in/data.bin Cached:Emptied/again.bin\n\
                    C:MakeDir Cached:Made/Deeper\n\
                    C:Copy SYS:in/data.bin Cached:Made/Deeper/deep.bin\n";
    let outcome = run(
        &setup,
        "cached",
        &[&disk],
        &[("data.bin", &data)],
        commands,
        Duration::from_secs(60),
    );
    outcome.unwrap();

    let bytes = fs::read(&disk).unwrap();
    let health = ade_core::health::examine(bytes.clone());
    let faults: Vec<String> = health
        .findings
        .iter()
        .filter(|f| f.severity >= ade_core::Severity::Warning)
        .map(|f| format!("{}: {}", f.code, f.message))
        .collect();
    assert!(faults.is_empty(), "{faults:?}");
    let image = Image::from_bytes(bytes).unwrap();
    let volume = image.volume().unwrap();
    for path in [
        "top.bin",
        "Made/inner.bin",
        "Emptied/again.bin",
        "Made/Deeper/deep.bin",
    ] {
        let entry = volume
            .lookup(path)
            .unwrap_or_else(|e| panic!("{path}: AmigaDOS did not write it: {e}"));
        assert!(volume.read_file(&entry).unwrap().bytes == data, "{path}");
    }
}

#[test]
fn a_blank_dircache_disk_is_laid_out_as_format_lays_it_out() {
    // `Format … FFS DIRCACHE QUICK` on a zeroed image writes block 0, the
    // rootblock at 880, the root's empty cache at 881 and the bitmap at 882,
    // and nothing else. ADE's blank `DOS\5` must use the same blocks, with
    // the cache and bitmap identical; the rootblock differs only in its
    // datestamps, so those are compared field by field instead.
    let Some(setup) = setup() else { return };
    let dir = scratch("dcformat");

    let disk = floppy(&dir, "zeros.adf", &vec![0u8; 901_120]);
    run(
        &setup,
        "dcformat",
        &[&disk],
        &[],
        "SYS:System/Format DRIVE DF0: NAME Same FFS DIRCACHE NOICONS QUICK <S:cr >NIL:\n",
        Duration::from_secs(60),
    )
    .unwrap();
    let theirs = fs::read(&disk).unwrap();
    let ours = format::blank(Geometry::DD_FLOPPY, dostype(5), "Same", WHEN).unwrap();

    let used = |image: &[u8]| -> Vec<usize> {
        (0..1760)
            .filter(|b| image[b * 512..(b + 1) * 512].iter().any(|&x| x != 0))
            .collect()
    };
    assert_eq!(used(&theirs), used(&ours), "the blocks a blank disk uses");
    for block in [0usize, 881] {
        assert_eq!(
            theirs[block * 512..(block + 1) * 512],
            ours[block * 512..(block + 1) * 512],
            "block {block}"
        );
    }
    // The bitmap by its map bits for blocks 2–1759, set meaning free. Not
    // byte for byte: AmigaDOS sets the bits past the volume's end, which
    // ADE's formatter clears (SPEC §Repairing a volume), and leaves whatever
    // was in memory in the block's unused tail — code and colour tables, on
    // the run that measured it.
    let free = |image: &[u8], block: usize| {
        let index = block - 2;
        let at = 882 * 512 + 4 + (index / 32) * 4;
        let word = u32::from(image[at]) << 24
            | u32::from(image[at + 1]) << 16
            | u32::from(image[at + 2]) << 8
            | u32::from(image[at + 3]);
        word & (1 << (index % 32)) != 0
    };
    for block in 2..1760 {
        assert_eq!(
            free(&theirs, block),
            free(&ours, block),
            "bitmap bit for block {block}"
        );
    }
    // The rootblock, but for its checksum and its three datestamps.
    let mut a = theirs[880 * 512..881 * 512].to_vec();
    let mut b = ours[880 * 512..881 * 512].to_vec();
    for raw in [&mut a, &mut b] {
        raw[20..24].fill(0);
        for back in [92usize, 40, 28] {
            raw[512 - back..512 - back + 12].fill(0);
        }
    }
    assert_eq!(a, b, "the rootblock, datestamps aside");
}

#[test]
fn what_amigados_deletes_ade_puts_back_and_amigados_reads_again() {
    // F-012 against the filesystem that did the deleting. AmigaDOS writes
    // files onto OFS, FFS and dircache disks and deletes them — a file, one
    // big enough for an extension block, a file in a directory, and then the
    // directory — and ADE puts each back, directory first. AmigaDOS must then
    // find every file by name with its bytes, and write into the restored
    // directory.
    let Some(setup) = setup() else { return };
    let dir = scratch("undelete");
    let small = pattern(700, 1);
    let big = pattern(40_000, 2);
    let inner = pattern(1_500, 3);
    let mut disks = Vec::new();
    for (flags, label) in [(0u8, "OFS"), (1, "FFS"), (5, "DC")] {
        let blank = format::blank(Geometry::DD_FLOPPY, dostype(flags), label, WHEN).unwrap();
        disks.push(floppy(&dir, &format!("{label}.adf"), &blank));
    }
    let paths: Vec<&Path> = disks.iter().map(PathBuf::as_path).collect();
    let inputs: [(&str, &[u8]); 3] = [("small", &small), ("big", &big), ("inner", &inner)];
    // Written and deleted in separate runs, as a person does. Deleted in the
    // same run, a dircache file's header reached the disk still saying 0
    // bytes: AmigaDOS writes a header when the file is opened and its size
    // when it is closed, into a buffer that a `Delete` straight after throws
    // away (SPEC §Deletion).
    let mut written = String::new();
    let mut deleted = String::new();
    for v in ["OFS", "FFS", "DC"] {
        let _ = write!(
            written,
            "C:Copy SYS:in/small {v}:small.bin\nC:Copy SYS:in/big {v}:big.bin\n\
             C:MakeDir {v}:Drawer\nC:Copy SYS:in/inner {v}:Drawer/inner.bin\n\
             C:Copy SYS:in/small {v}:keep.bin\n"
        );
        let _ = write!(
            deleted,
            "C:Delete {v}:small.bin\nC:Delete {v}:big.bin\n\
             C:Delete {v}:Drawer/inner.bin\nC:Delete {v}:Drawer\n"
        );
    }
    for (step, commands) in [("undelete-1", &written), ("undelete-2", &deleted)] {
        run(
            &setup,
            step,
            &paths,
            &inputs,
            commands,
            Duration::from_secs(90),
        )
        .unwrap();
    }

    for disk in &disks {
        let mut s = Session::from_bytes(fs::read(disk).unwrap()).unwrap();
        s.set_clock(Some(WHEN));
        let found = ade_core::carve::carve(&Image::from_bytes(s.bytes().to_vec()).unwrap());
        let block = |name: &str| found.iter().find(|c| c.name == name).unwrap().block;
        let drawer = block("Drawer");
        let inner_block = block("inner.bin");
        // The file cannot come back before the directory it was in.
        assert!(s.undelete(inner_block).is_err(), "{}", disk.display());
        for b in [drawer, inner_block, block("big.bin"), block("small.bin")] {
            s.undelete(b)
                .unwrap_or_else(|e| panic!("{}: block {b}: {e}", disk.display()));
        }
        fs::write(disk, s.bytes()).unwrap();
    }

    let mut commands = String::new();
    for v in ["OFS", "FFS", "DC"] {
        let _ = write!(
            commands,
            "C:Copy {v}:small.bin SYS:out/{v}-small\nC:Copy {v}:big.bin SYS:out/{v}-big\n\
             C:Copy {v}:Drawer/inner.bin SYS:out/{v}-inner\n\
             C:Copy SYS:in/small {v}:Drawer/again.bin\n"
        );
    }
    let outcome = run(
        &setup,
        "undelete-3",
        &paths,
        &inputs,
        &commands,
        Duration::from_secs(90),
    )
    .unwrap();
    for v in ["OFS", "FFS", "DC"] {
        for (name, data) in [("small", &small), ("big", &big), ("inner", &inner)] {
            let got = fs::read(outcome.out.join(format!("{v}-{name}")))
                .unwrap_or_else(|_| panic!("{v}: AmigaDOS did not find {name} after undelete"));
            assert!(&got == data, "{v}: {name} came back with different bytes");
        }
    }
    for (disk, v) in disks.iter().zip(["OFS", "FFS", "DC"]) {
        let bytes = fs::read(disk).unwrap();
        let health = ade_core::health::examine(bytes.clone());
        let faults: Vec<String> = health
            .findings
            .iter()
            .filter(|f| f.severity >= ade_core::Severity::Warning)
            .map(|f| format!("{}: {}", f.code, f.message))
            .collect();
        assert!(faults.is_empty(), "{v}: {faults:?}");
        let image = Image::from_bytes(bytes).unwrap();
        let volume = image.volume().unwrap();
        let again = volume.lookup("Drawer/again.bin").unwrap();
        assert!(volume.read_file(&again).unwrap().bytes == small, "{v}");
    }
}

/// Faults the health report finds on `disk`, warnings and worse.
fn faults_on(disk: &Path) -> Vec<String> {
    ade_core::health::examine(fs::read(disk).unwrap())
        .findings
        .iter()
        .filter(|f| f.severity >= ade_core::Severity::Warning)
        .map(|f| format!("{}: {}", f.code, f.message))
        .collect()
}

#[test]
fn hard_links_ade_makes_are_ones_amigados_reads_and_deletes() {
    // ADE links to a file from the root, from a directory and under an
    // accented name, and to a directory. AmigaDOS reads through every one,
    // then deletes the file — promoting the newest link, in a chain ADE
    // wrote — a link, and the directory link. ADE then finds nothing wrong
    // and reads what is left.
    let Some(setup) = setup() else { return };
    let dir = scratch("links-ade");
    let target = pattern(3_000, 9);
    let other = pattern(400, 10);
    let mut disks = Vec::new();
    for (flags, label) in [(0u8, "OFS"), (1, "FFS"), (5, "DC")] {
        let blank = format::blank(Geometry::DD_FLOPPY, dostype(flags), label, WHEN).unwrap();
        let mut s = Session::from_bytes(blank).unwrap();
        s.set_clock(Some(WHEN));
        let root = s.root();
        let file = s.add_file(root, b"target.bin", &target).unwrap();
        let sub = s.make_dir(root, b"Sub").unwrap();
        s.add_file(sub, b"other.bin", &other).unwrap();
        s.make_link(file, root, b"link.bin").unwrap();
        s.make_link(file, sub, b"deep.bin").unwrap();
        s.make_link(sub, root, b"dirlink").unwrap();
        // Made last, so the newest: the one AmigaDOS promotes.
        s.make_link(file, root, b"l\xefnk.bin").unwrap();
        disks.push(floppy(&dir, &format!("{label}.adf"), &s.bytes()));
    }
    let paths: Vec<&Path> = disks.iter().map(PathBuf::as_path).collect();
    let mut commands = String::new();
    for v in ["OFS", "FFS", "DC"] {
        let _ = write!(
            commands,
            "C:Copy {v}:link.bin SYS:out/{v}-link\nC:Copy {v}:Sub/deep.bin SYS:out/{v}-deep\n\
             C:Copy \"{v}:lïnk.bin\" SYS:out/{v}-accent\nC:Copy {v}:dirlink/other.bin SYS:out/{v}-other\n\
             C:Delete {v}:target.bin\nC:Delete {v}:link.bin\nC:Delete {v}:dirlink\n"
        );
    }
    let outcome = run(
        &setup,
        "links-ade",
        &paths,
        &[],
        &commands,
        Duration::from_secs(90),
    )
    .unwrap();
    for v in ["OFS", "FFS", "DC"] {
        for (name, want) in [
            ("link", &target),
            ("deep", &target),
            ("accent", &target),
            ("other", &other),
        ] {
            let got = fs::read(outcome.out.join(format!("{v}-{name}")))
                .unwrap_or_else(|_| panic!("{v}: AmigaDOS could not read through {name}"));
            assert!(&got == want, "{v}: {name} read different bytes");
        }
    }
    for (disk, v) in disks.iter().zip(["OFS", "FFS", "DC"]) {
        assert!(faults_on(disk).is_empty(), "{v}: {:?}", faults_on(disk));
        let image = Image::from_bytes(fs::read(disk).unwrap()).unwrap();
        let volume = image.volume().unwrap();
        // The newest link took the file's place; the other still reaches it.
        for path in ["lïnk.bin", "Sub/deep.bin"] {
            let entry = volume
                .lookup(path)
                .unwrap_or_else(|e| panic!("{v}: {path}: {e}"));
            assert!(
                volume.read_file(&entry).unwrap().bytes == target,
                "{v}: {path}"
            );
        }
        assert!(volume.lookup("target.bin").is_err() && volume.lookup("dirlink").is_err());
    }
}

#[test]
fn hard_links_amigados_makes_are_ones_ade_deletes_as_amigados_would() {
    // AmigaDOS links; ADE deletes the file, promoting the newest link, and an
    // older link; AmigaDOS must then read the promoted file by name and write
    // beside it, and ADE find nothing wrong.
    let Some(setup) = setup() else { return };
    let dir = scratch("links-amiga");
    let target = pattern(3_000, 11);
    let mut disks = Vec::new();
    for (flags, label) in [(0u8, "OFS"), (1, "FFS"), (5, "DC")] {
        let blank = format::blank(Geometry::DD_FLOPPY, dostype(flags), label, WHEN).unwrap();
        disks.push(floppy(&dir, &format!("{label}.adf"), &blank));
    }
    let paths: Vec<&Path> = disks.iter().map(PathBuf::as_path).collect();
    let mut made = String::new();
    for v in ["OFS", "FFS", "DC"] {
        let _ = write!(
            made,
            "C:Copy SYS:in/target {v}:target.bin\nC:MakeDir {v}:Sub\n\
             C:MakeLink {v}:link.bin {v}:target.bin HARD\n\
             C:MakeLink {v}:Sub/deep.bin {v}:target.bin HARD\n"
        );
    }
    let inputs: [(&str, &[u8]); 1] = [("target", &target)];
    run(
        &setup,
        "links-amiga-1",
        &paths,
        &inputs,
        &made,
        Duration::from_secs(90),
    )
    .unwrap();

    for disk in &disks {
        let mut s = Session::from_bytes(fs::read(disk).unwrap()).unwrap();
        s.set_clock(Some(WHEN));
        // `deep.bin` is the newest, so it takes the file's place.
        let file = s.entry("target.bin").unwrap();
        s.delete(file)
            .unwrap_or_else(|e| panic!("{}: {e}", disk.display()));
        let link = s.entry("link.bin").unwrap();
        s.delete(link)
            .unwrap_or_else(|e| panic!("{}: {e}", disk.display()));
        fs::write(disk, s.bytes()).unwrap();
    }

    let mut read = String::new();
    for v in ["OFS", "FFS", "DC"] {
        let _ = write!(
            read,
            "C:Copy {v}:Sub/deep.bin SYS:out/{v}-deep\nC:Copy SYS:in/target {v}:Sub/beside.bin\n"
        );
    }
    let outcome = run(
        &setup,
        "links-amiga-2",
        &paths,
        &inputs,
        &read,
        Duration::from_secs(90),
    )
    .unwrap();
    for (disk, v) in disks.iter().zip(["OFS", "FFS", "DC"]) {
        let got = fs::read(outcome.out.join(format!("{v}-deep")))
            .unwrap_or_else(|_| panic!("{v}: AmigaDOS did not find the promoted file"));
        assert!(
            got == target,
            "{v}: the promoted file reads different bytes"
        );
        assert!(faults_on(disk).is_empty(), "{v}: {:?}", faults_on(disk));
    }
}

#[test]
fn a_run_that_times_out_keeps_a_screenshot_of_the_amiga() {
    // IMP-022: a script that never leaves its marker, bounded tightly. The
    // failure must name a screenshot of the emulator's window when the tools
    // to take one are there, and say why not when they are not.
    let Some(setup) = setup() else { return };
    let failed = run(
        &setup,
        "timeout",
        &[],
        &[],
        "C:Wait 600\n",
        Duration::from_secs(25),
    )
    .err()
    .expect("a script that waits ten minutes cannot finish in 25 seconds");
    assert!(failed.contains("no marker"), "{failed}");
    let tools = ["xwininfo", "import"].iter().all(|t| {
        Command::new(t)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    });
    if tools && !setup.xvfb {
        let path = failed
            .split("the screen is in ")
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .unwrap_or_else(|| panic!("no screenshot named: {failed}"));
        let png = fs::read(path).unwrap();
        assert!(png.starts_with(b"\x89PNG"), "{path} is not a PNG");
    } else {
        assert!(failed.contains("no screenshot"), "{failed}");
    }
    // Failing was the point, so what a failure keeps is not wanted.
    let _ = fs::remove_dir_all(
        std::env::temp_dir().join(format!("ade-amigados-{}-timeout", std::process::id())),
    );
}

#[test]
fn large_hardfiles_need_a_bitmap_chain_and_amigados_reads_and_writes_both_ways() {
    // Past 25 bitmap blocks — a hard disk above about 50 MB — the rest are
    // listed in a `bm_ext` chain, which ADE now writes. A 330 MB hardfile has
    // 167 bitmap blocks and two extension blocks; the blocks around the
    // rootblock, where both AmigaDOS and ADE allocate first, are mapped by
    // pages only the chain lists. ADE makes it and writes a file; AmigaDOS
    // reads it and writes its own. AmigaDOS formats a 100 MB one; ADE writes
    // a file onto it; AmigaDOS reads that.
    let Some(setup) = setup() else { return };
    let dir = scratch("bighd");
    fs::create_dir_all(&dir).unwrap();
    let payload = pattern(300_000, 12);
    let theirs = pattern(200_000, 13);

    let shape = ade_core::create::Shape::Hard(330);
    let geometry = shape.geometry().unwrap();
    let blank = format::blank(geometry, dostype(1), "BigF", WHEN).unwrap();
    let mut s = Session::from_bytes(blank).unwrap();
    s.set_clock(Some(WHEN));
    let root = s.root();
    let sub = s.make_dir(root, b"Dir").unwrap();
    s.add_file(sub, b"payload.bin", &payload).unwrap();
    let ade_made = dir.join("ade330.hdf");
    fs::write(&ade_made, s.bytes()).unwrap();
    drop(s);
    let zeros = dir.join("zeros100.hdf");
    fs::File::create(&zeros)
        .unwrap()
        .set_len(100 * 1024 * 1024)
        .unwrap();

    let commands = "SYS:System/Format DRIVE DH2: NAME Fmt FFS NOICONS QUICK <S:cr >NIL:\n\
                    C:Copy BigF:Dir/payload.bin SYS:out/payload\n\
                    C:Copy SYS:in/theirs BigF:theirs.bin\n\
                    C:MakeDir BigF:Theirs\n";
    let outcome = run_with(
        &setup,
        "bighd-1",
        (
            &[],
            &[
                Hardfile {
                    path: &ade_made,
                    drives: &["DH1"],
                },
                Hardfile {
                    path: &zeros,
                    drives: &["DH2"],
                },
            ],
        ),
        &[("theirs", &theirs)],
        commands,
        Duration::from_secs(120),
    )
    .unwrap();
    let got = fs::read(outcome.out.join("payload")).unwrap();
    assert!(
        got == payload,
        "AmigaDOS read different bytes from ADE's 330 MB hardfile"
    );
    assert!(
        faults_on(&ade_made).is_empty(),
        "{:?}",
        faults_on(&ade_made)
    );
    let image = Image::from_bytes(fs::read(&ade_made).unwrap()).unwrap();
    let volume = image.volume().unwrap();
    let entry = volume.lookup("theirs.bin").unwrap();
    assert!(volume.read_file(&entry).unwrap().bytes == theirs);
    assert!(volume.lookup("Theirs").is_ok());
    drop(image);

    // AmigaDOS's own 100 MB volume: ADE finds it sound, writes a file onto
    // it, and AmigaDOS reads that back.
    assert!(faults_on(&zeros).is_empty(), "{:?}", faults_on(&zeros));
    let mut s = Session::from_bytes(fs::read(&zeros).unwrap()).unwrap();
    s.set_clock(Some(WHEN));
    let root = s.root();
    s.add_file(root, b"from-ade.bin", &payload).unwrap();
    fs::write(&zeros, s.bytes()).unwrap();
    drop(s);
    let outcome = run_with(
        &setup,
        "bighd-2",
        (
            &[],
            &[
                Hardfile {
                    path: &ade_made,
                    drives: &["DH1"],
                },
                Hardfile {
                    path: &zeros,
                    drives: &["DH2"],
                },
            ],
        ),
        &[],
        "C:Copy Fmt:from-ade.bin SYS:out/from-ade\n",
        Duration::from_secs(90),
    )
    .unwrap();
    let got = fs::read(outcome.out.join("from-ade")).unwrap();
    assert!(
        got == payload,
        "AmigaDOS read different bytes from its own volume after ADE wrote"
    );
    assert!(faults_on(&zeros).is_empty(), "{:?}", faults_on(&zeros));
}

/// A file's bytes in partition `name` of a device, as ADE reads it.
fn read_in_partition(bytes: &[u8], name: &str, path: &str) -> Option<Vec<u8>> {
    let image = Image::from_bytes(bytes.to_vec()).unwrap();
    let (parts, _) = image.partitions().unwrap();
    let p = parts.iter().find(|p| p.name_lossy() == name)?;
    let window = image.partition_window(p).unwrap();
    let volume = ade_core::layers::filesystem::volume::Volume::mount(&window).ok()?;
    let entry = volume.lookup(path).ok()?;
    if entry.kind.is_directory() {
        return Some(Vec::new());
    }
    Some(volume.read_file(&entry).unwrap().bytes)
}

fn partition_faults(bytes: &[u8], name: &str) -> Vec<String> {
    ade_core::health::examine_partition(bytes.to_vec(), Some(name))
        .findings
        .iter()
        .filter(|f| f.severity >= ade_core::Severity::Warning)
        .map(|f| format!("{}: {}", f.code, f.message))
        .collect()
}

#[test]
fn amigados_reads_and_writes_the_partitions_ade_edits_on_a_partitioned_disk() {
    // F-038, D-024: ADE edits inside each partition of an RDB disk; AmigaDOS
    // mounts the partitions from the table and reads what ADE wrote, then
    // writes its own, which ADE reads. The disk is the fixture generator's
    // (D-010), without its placeholder filesystem driver, so the Amiga mounts
    // the partitions with the FFS in its ROM. The partitions are DH1 and DH2
    // because the boot folder is DH0.
    let Some(setup) = setup() else { return };
    let dir = scratch("rdb");
    fs::create_dir_all(&dir).unwrap();
    let mut device = ade_fixtures::device::Device::new(200, 4, 32).without_filesystem_driver();
    device.add_partition("DH1", 2, 99, 1, false, |v| {
        v.add_file("hello", b"from the fixture");
    });
    device.add_partition("DH2", 100, 199, 0, false, |v| {
        v.add_file("data.bin", &[0xAA; 3000]);
    });
    let built = device.build();

    let ffs_payload = pattern(150_000, 21);
    let ofs_payload = pattern(40_000, 22);
    let theirs = pattern(60_000, 23);
    let mut s = Session::from_bytes(built.clone()).unwrap();
    s.set_clock(Some(WHEN));
    s.select_partition("DH2").unwrap();
    let root = s.root();
    let sub = s.make_dir(root, b"Dir").unwrap();
    s.add_file(sub, b"payload.bin", &ofs_payload).unwrap();
    s.select_partition("DH1").unwrap();
    let root = s.root();
    s.add_file(root, b"payload.bin", &ffs_payload).unwrap();
    s.rename(s.entry("hello").unwrap(), b"hello.txt").unwrap();
    let disk = dir.join("rdb.hdf");
    fs::write(&disk, s.bytes()).unwrap();
    drop(s);

    let commands = "C:Copy DH1:payload.bin SYS:out/ffs\n\
                    C:Copy DH2:Dir/payload.bin SYS:out/ofs\n\
                    C:Copy DH1:hello.txt SYS:out/hello\n\
                    C:Copy SYS:in/theirs DH2:theirs.bin\n\
                    C:MakeDir DH1:Theirs\n";
    let outcome = run_with(
        &setup,
        "rdb",
        (
            &[],
            &[Hardfile {
                path: &disk,
                drives: &["DH1", "DH2"],
            }],
        ),
        &[("theirs", &theirs)],
        commands,
        Duration::from_secs(120),
    )
    .unwrap();
    let got = |name: &str| fs::read(outcome.out.join(name)).ok();
    assert!(
        got("ffs").as_deref() == Some(ffs_payload.as_slice()),
        "AmigaDOS read different bytes from DH1 (FFS)"
    );
    assert!(
        got("ofs").as_deref() == Some(ofs_payload.as_slice()),
        "AmigaDOS read different bytes from DH2 (OFS)"
    );
    assert_eq!(got("hello").as_deref(), Some(&b"from the fixture"[..]));

    // What AmigaDOS wrote, ADE reads; both partitions sound, and the table
    // still one ADE will edit.
    let after = fs::read(&disk).unwrap();
    assert!(read_in_partition(&after, "DH2", "theirs.bin") == Some(theirs));
    assert!(read_in_partition(&after, "DH1", "Theirs").is_some());
    for name in ["DH1", "DH2"] {
        assert!(
            partition_faults(&after, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&after, name)
        );
    }
    assert!(Session::from_bytes(after).is_ok());
}

#[test]
fn amigados_mounts_and_fills_a_partitioned_disk_ade_creates() {
    // F-038, D-024 part 2: a disk `ade create` partitions — an RDB with no
    // filesystem in it (part 4), FFS and OFS partitions, the first bootable —
    // mounts under AmigaDOS from the FFS in Kickstart's ROM; AmigaDOS writes
    // into both partitions and reads back, and ADE reads what it wrote.
    use ade_core::create::{self, PartitionSize, PartitionSpec};
    let Some(setup) = setup() else { return };
    let dir = scratch("rdbmade");
    fs::create_dir_all(&dir).unwrap();
    let disk = dir.join("made.hdf");
    let spec = |name: &str, size, type_name: &str, volume: &str| PartitionSpec {
        name: name.to_owned(),
        size,
        type_name: Some(type_name.to_owned()),
        volume: Some(volume.to_owned()),
    };
    // DH1 and DH2, since the boot folder is DH0.
    create::partitioned(
        &disk,
        24,
        &[
            spec("DH1", PartitionSize::Megabytes(10), "ffs-intl", "Fast"),
            spec("DH2", PartitionSize::Rest, "ofs", "Old"),
        ],
        "ffs-intl",
        WHEN,
    )
    .unwrap();

    let theirs = pattern(80_000, 31);
    let commands = "C:Copy SYS:in/theirs Fast:theirs.bin\n\
                    C:MakeDir Old:Box\n\
                    C:Copy SYS:in/theirs Old:Box/theirs.bin\n\
                    C:Copy Fast:theirs.bin SYS:out/fast\n\
                    C:Copy Old:Box/theirs.bin SYS:out/old\n\
                    C:Info >SYS:out/info\n";
    let outcome = run_with(
        &setup,
        "rdbmade",
        (
            &[],
            &[Hardfile {
                path: &disk,
                drives: &["DH1", "DH2"],
            }],
        ),
        &[("theirs", &theirs)],
        commands,
        Duration::from_secs(120),
    )
    .unwrap();
    let info = fs::read_to_string(outcome.out.join("info")).unwrap_or_default();
    assert!(
        fs::read(outcome.out.join("fast")).ok().as_deref() == Some(theirs.as_slice()),
        "AmigaDOS could not write and read back the FFS partition ADE made\n{info}"
    );
    assert!(
        fs::read(outcome.out.join("old")).ok().as_deref() == Some(theirs.as_slice()),
        "AmigaDOS could not write and read back the OFS partition ADE made\n{info}"
    );
    assert_eq!(outcome.resets, 1, "the Amiga booted once\n{info}");

    let after = fs::read(&disk).unwrap();
    assert!(read_in_partition(&after, "DH1", "theirs.bin") == Some(theirs.clone()));
    assert!(read_in_partition(&after, "DH2", "Box/theirs.bin") == Some(theirs));
    for name in ["DH1", "DH2"] {
        assert!(
            partition_faults(&after, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&after, name)
        );
    }
    assert!(Session::from_bytes(after).is_ok());
}

#[test]
fn amigados_mounts_a_partition_table_ade_has_edited() {
    // F-038, D-024 part 5: a table changed by every edit ADE makes to one —
    // a partition deleted and another added in its place, one added in the
    // rest of the disk, a drive renamed, a boot priority raised, a partition
    // reformatted as another filesystem — mounts under AmigaDOS, which
    // writes into each partition and reads back; ADE reads what it wrote.
    use ade_core::create::{self, PartitionSize, PartitionSpec};
    let Some(setup) = setup() else { return };
    let dir = scratch("rdbedit");
    fs::create_dir_all(&dir).unwrap();
    let made = dir.join("made.hdf");
    let spec = |name: &str, size, type_name: &str, volume: &str| PartitionSpec {
        name: name.to_owned(),
        size,
        type_name: Some(type_name.to_owned()),
        volume: Some(volume.to_owned()),
    };
    create::partitioned(
        &made,
        32,
        &[
            spec("DH1", PartitionSize::Megabytes(8), "ffs-intl", "One"),
            spec("DH2", PartitionSize::Rest, "ofs", "Gone"),
        ],
        "ffs-intl",
        WHEN,
    )
    .unwrap();
    let ofs = Dostype::from_raw(0x444F_5300).unwrap();
    let mut s = Session::from_bytes(fs::read(&made).unwrap()).unwrap();
    s.set_clock(Some(WHEN));
    s.delete_partition("DH2").unwrap();
    s.add_partition("DH2", PartitionSize::Megabytes(8), ofs, Some("Two"))
        .unwrap();
    s.add_partition("DH3", PartitionSize::Rest, dostype(5), Some("Three"))
        .unwrap();
    s.rename_partition("DH3", "DH5").unwrap();
    // Above 0, where a tie might pass by luck: only the boot folder's own
    // priority keeps DH1 from booting instead, and running nothing.
    s.set_partition_boot("DH1", Some(BOOT_PRIORITY - 1))
        .unwrap();
    s.select_partition("DH2").unwrap();
    s.format_as(Some(b"TwoFFS"), Some(dostype(1))).unwrap();
    let disk = dir.join("edited.hdf");
    fs::write(&disk, s.bytes()).unwrap();
    drop(s);

    let theirs = pattern(50_000, 41);
    let commands = "C:Copy SYS:in/theirs One:a.bin\n\
                    C:Copy SYS:in/theirs TwoFFS:b.bin\n\
                    C:Copy SYS:in/theirs Three:c.bin\n\
                    C:Copy DH1:a.bin SYS:out/one\n\
                    C:Copy DH2:b.bin SYS:out/two\n\
                    C:Copy DH5:c.bin SYS:out/three\n\
                    C:Info >SYS:out/info\n";
    let outcome = run_with(
        &setup,
        "rdbedit",
        (
            &[],
            &[Hardfile {
                path: &disk,
                drives: &["DH1", "DH2", "DH5"],
            }],
        ),
        &[("theirs", &theirs)],
        commands,
        Duration::from_secs(120),
    )
    .unwrap();
    let info = fs::read_to_string(outcome.out.join("info")).unwrap_or_default();
    for name in ["one", "two", "three"] {
        assert!(
            fs::read(outcome.out.join(name)).ok().as_deref() == Some(theirs.as_slice()),
            "AmigaDOS did not write and read back {name}\n{info}"
        );
    }
    assert_eq!(outcome.resets, 1, "the Amiga booted once\n{info}");

    let after = fs::read(&disk).unwrap();
    for (partition, file) in [("DH1", "a.bin"), ("DH2", "b.bin"), ("DH5", "c.bin")] {
        assert!(
            read_in_partition(&after, partition, file) == Some(theirs.clone()),
            "{partition}"
        );
        assert!(
            partition_faults(&after, partition).is_empty(),
            "{partition}: {:?}",
            partition_faults(&after, partition)
        );
    }
    assert!(Session::from_bytes(after).is_ok());
}

#[test]
fn amigados_reads_and_fills_partitions_ade_has_grown() {
    // F-038, D-024 part 5: growing a partition moves its volume's rootblock
    // to the middle of the larger partition, since AmigaDOS computes it from
    // the partition's size; the root's entries, its cache and the bitmap
    // follow. AmigaDOS must find the files that were there, write a large
    // one into the grown space, and read it back.
    use ade_core::create::{self, PartitionSize, PartitionSpec};
    let Some(setup) = setup() else { return };
    let dir = scratch("rdbgrow");
    fs::create_dir_all(&dir).unwrap();
    let made = dir.join("made.hdf");
    let spec = |name: &str, megabytes, type_name: &str, volume: &str| PartitionSpec {
        name: name.to_owned(),
        size: PartitionSize::Megabytes(megabytes),
        type_name: Some(type_name.to_owned()),
        volume: Some(volume.to_owned()),
    };
    // DH1, a dircache FFS; a spacer, deleted to leave 6 MB unused after DH1;
    // DH2, OFS, with the rest of the disk unused after it.
    create::partitioned(
        &made,
        32,
        &[
            spec("DH1", 6, "ffs-dc", "Grown"),
            spec("GAP", 6, "ffs", "Gap"),
            spec("DH2", 6, "ofs", "Small"),
        ],
        "ffs-intl",
        WHEN,
    )
    .unwrap();
    let mut s = Session::from_bytes(fs::read(&made).unwrap()).unwrap();
    s.set_clock(Some(WHEN));
    s.delete_partition("GAP").unwrap();
    let kept = pattern(120_000, 51);
    for partition in ["DH1", "DH2"] {
        s.select_partition(partition).unwrap();
        let root = s.root();
        let folder = s.make_dir(root, b"Box").unwrap();
        s.add_file(folder, b"kept.bin", &kept).unwrap();
        s.add_file(root, b"top.txt", b"in the root").unwrap();
    }
    s.grow_partition("DH1", PartitionSize::Rest).unwrap();
    s.grow_partition("DH2", PartitionSize::Rest).unwrap();
    let disk = dir.join("grown.hdf");
    fs::write(&disk, s.bytes()).unwrap();
    drop(s);

    let big = pattern(3_000_000, 52);
    let commands = "C:Copy Grown:Box/kept.bin SYS:out/dh1-kept\n\
                    C:Copy Grown:top.txt SYS:out/dh1-top\n\
                    C:Copy Small:Box/kept.bin SYS:out/dh2-kept\n\
                    C:Copy Small:top.txt SYS:out/dh2-top\n\
                    C:Copy SYS:in/big Grown:big.bin\n\
                    C:Copy SYS:in/big Small:big.bin\n\
                    C:Copy Grown:big.bin SYS:out/dh1-big\n\
                    C:Copy Small:big.bin SYS:out/dh2-big\n\
                    C:Info >SYS:out/info\n";
    let outcome = run_with(
        &setup,
        "rdbgrow",
        (
            &[],
            &[Hardfile {
                path: &disk,
                drives: &["DH1", "DH2"],
            }],
        ),
        &[("big", &big)],
        commands,
        Duration::from_secs(150),
    )
    .unwrap();
    let info = fs::read_to_string(outcome.out.join("info")).unwrap_or_default();
    let got = |name: &str| fs::read(outcome.out.join(name)).ok();
    for (partition, kind) in [("dh1", "dircache FFS"), ("dh2", "OFS")] {
        assert!(
            got(&format!("{partition}-kept")) == Some(kept.clone()),
            "{kind}: a file in a folder, after growing\n{info}"
        );
        assert_eq!(
            got(&format!("{partition}-top")).as_deref(),
            Some(&b"in the root"[..]),
            "{kind}: a file in the root, which names the moved rootblock\n{info}"
        );
        assert!(
            got(&format!("{partition}-big")) == Some(big.clone()),
            "{kind}: a large file in the grown space\n{info}"
        );
    }

    let after = fs::read(&disk).unwrap();
    for name in ["DH1", "DH2"] {
        assert!(
            read_in_partition(&after, name, "big.bin") == Some(big.clone()),
            "{name}"
        );
        assert!(
            read_in_partition(&after, name, "Box/kept.bin") == Some(kept.clone()),
            "{name}"
        );
        assert!(
            partition_faults(&after, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&after, name)
        );
    }
}

/// A hardfile of exactly `blocks` in `dir`, holding `kept` at `Box/kept.bin`.
fn volume_file(dir: &Path, name: &str, blocks: u32, flags: u8, kept: &[u8]) -> PathBuf {
    let geometry = Geometry::new(blocks, 1, 1, 512, 2).unwrap();
    let blank = format::blank(geometry, dostype(flags), name, WHEN).unwrap();
    let mut s = Session::from_bytes(blank).unwrap();
    s.set_clock(Some(WHEN));
    let root = s.root();
    let folder = s.make_dir(root, b"Box").unwrap();
    s.add_file(folder, b"kept.bin", kept).unwrap();
    let path = dir.join(format!("{name}.hdf"));
    fs::write(&path, s.bytes()).unwrap();
    path
}

#[test]
fn amigados_mounts_volumes_converted_into_partitions_and_out_of_them() {
    // F-038: a volume copied byte for byte into a partition, in an existing
    // disk and in a new one, and a partition copied out as a hardfile. The
    // volumes are the sizes that matter: whole cylinders of the disk; not, so
    // that the partition has its own cylinders; and an odd number of blocks,
    // whose only cylinder is one block. AmigaDOS computes each rootblock from
    // the partition's size, so it mounts only if that is exact.
    use ade_core::create::{self, PartitionSize, PartitionSpec};
    use ade_core::reshape;
    let Some(setup) = setup() else { return };
    let dir = scratch("reshape");
    fs::create_dir_all(&dir).unwrap();
    let kept = pattern(70_000, 61);
    let volume = |name: &str, blocks, flags| volume_file(&dir, name, blocks, flags, &kept);
    let base = dir.join("base.hdf");
    let first = PartitionSpec {
        name: "DH1".to_owned(),
        size: PartitionSize::Megabytes(4),
        type_name: Some("ffs".to_owned()),
        volume: Some("First".to_owned()),
    };
    create::partitioned(&base, 24, &[first], "ffs", WHEN).unwrap();
    let mut s = Session::from_bytes(fs::read(&base).unwrap()).unwrap();
    s.import_partition("DH2", &volume("Whole", 8192, 5))
        .unwrap();
    s.import_partition("DH3", &volume("Part", 8200, 1)).unwrap();
    s.import_partition("DH4", &volume("Odd", 8195, 0)).unwrap();
    let disk = dir.join("disk.hdf");
    fs::write(&disk, s.bytes()).unwrap();
    drop(s);
    let new = dir.join("new.hdf");
    reshape::convert(&volume("Newly", 6001, 1), "DH8", &new, false).unwrap();
    // In and out again, from a disk that is not mounted: two volumes of one
    // name are one to AmigaDOS.
    let between = dir.join("between.hdf");
    reshape::convert(&volume("Lone", 8192, 3), "DH0", &between, false).unwrap();
    let lone = dir.join("out.hdf");
    reshape::convert(&between, "DH0", &lone, false).unwrap();

    let theirs = pattern(50_000, 62);
    let volumes = ["Whole", "Part", "Odd", "Newly", "Lone"];
    let mut commands = String::new();
    for v in volumes {
        let _ = write!(
            commands,
            "C:Copy {v}:Box/kept.bin SYS:out/{v}-kept\nC:Copy SYS:in/theirs {v}:theirs.bin\n\
             C:Copy {v}:theirs.bin SYS:out/{v}-theirs\n"
        );
    }
    commands.push_str("C:Info >SYS:out/info\n");
    let outcome = run_with(
        &setup,
        "reshape",
        (
            &[],
            &[
                Hardfile {
                    path: &disk,
                    drives: &["DH1", "DH2", "DH3", "DH4"],
                },
                Hardfile {
                    path: &new,
                    drives: &["DH8"],
                },
                Hardfile {
                    path: &lone,
                    drives: &["Lone"],
                },
            ],
        ),
        &[("theirs", &theirs)],
        &commands,
        Duration::from_secs(150),
    )
    .unwrap();
    let info = fs::read_to_string(outcome.out.join("info")).unwrap_or_default();
    for v in volumes {
        let got = |what: &str| fs::read(outcome.out.join(format!("{v}-{what}"))).ok();
        assert!(got("kept") == Some(kept.clone()), "{v}: read\n{info}");
        assert!(
            got("theirs") == Some(theirs.clone()),
            "{v}: written\n{info}"
        );
    }
    assert_eq!(outcome.resets, 1, "the Amiga booted once\n{info}");
    for (path, name) in [
        (&disk, "DH1"),
        (&disk, "DH2"),
        (&disk, "DH3"),
        (&disk, "DH4"),
        (&new, "DH8"),
    ] {
        let after = fs::read(path).unwrap();
        assert!(
            partition_faults(&after, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&after, name)
        );
    }
    assert!(faults_on(&lone).is_empty(), "{:?}", faults_on(&lone));
}

/// The bytes of partition `name` of a device.
fn partition_slice<'a>(bytes: &'a [u8], name: &str) -> &'a [u8] {
    let inspection = ade_core::inspect_bytes(bytes.to_vec());
    let p = inspection
        .partitions
        .iter()
        .find(|p| p.name == name)
        .unwrap();
    let at = p.first_block as usize * 512;
    &bytes[at..at + p.blocks as usize * 512]
}

/// The disk the larger-block test starts from (C-005): partitions of 1, 2
/// and 4 KB blocks ADE formatted, as `SectorPerBlock` says them; DH4, of
/// 1 KB, left zeroed for AmigaDOS to format; and DH5, its geometry counted in
/// 1 KB units — `SizeBlock` 256, the other way a partition says it — left
/// zeroed too, with room after it to grow.
fn larger_block_disk(path: &Path) {
    use ade_core::create::{self, PartitionSize, PartitionSpec};
    let spec = PartitionSpec {
        name: "DH1".to_owned(),
        size: PartitionSize::Megabytes(8),
        type_name: Some("ffs-intl".to_owned()),
        volume: None,
    };
    create::partitioned_with(path, 48, &[spec], "ffs-intl", 1024, WHEN).unwrap();
    let mut s = Session::from_bytes(fs::read(path).unwrap()).unwrap();
    s.set_clock(Some(WHEN));
    let eight = PartitionSize::Megabytes(8);
    s.add_partition_with("DH2", eight, dostype(0), None, 2048)
        .unwrap();
    s.add_partition_with("DH3", eight, dostype(5), None, 4096)
        .unwrap();
    s.add_partition_with("DH4", eight, dostype(1), None, 1024)
        .unwrap();
    s.add_partition_with("DH5", eight, dostype(1), None, 512)
        .unwrap();
    s.set_partition_boot("DH1", None).unwrap();
    let mut bytes = s.bytes().to_vec();
    drop(s);
    let inspection = ade_core::inspect_bytes(bytes.clone());
    for p in inspection
        .partitions
        .iter()
        .filter(|p| p.name.as_str() >= "DH4")
    {
        let at = p.first_block as usize * 512;
        bytes[at..at + p.blocks as usize * 512].fill(0);
    }
    // DH5's PART: the same extent, counted in units of 1 KB.
    let (parts, _) = Image::from_bytes(bytes.clone())
        .unwrap()
        .partitions()
        .unwrap();
    let part = parts
        .iter()
        .find(|p| p.name_lossy() == "DH5")
        .unwrap()
        .block as usize
        * 512;
    let block = &mut bytes[part..part + 512];
    ade_core::layers::endian::put_u32(block, 0x84, 256).unwrap();
    ade_core::layers::endian::put_u32(block, 0x94, 16).unwrap();
    ade_core::layers::filesystem::rdb::reseal(block);
    fs::write(path, bytes).unwrap();
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "two runs and what ADE does between them, which each depend on the last"
)]
fn amigados_and_ade_read_and_write_each_others_larger_blocks() {
    // C-005: volumes of 1, 2 and 4 KB blocks, as either field says them —
    // `SectorPerBlock`, as ADE writes, or `SizeBlock`, whose geometry then
    // counts in the larger unit. AmigaDOS formats two, and its blank one is
    // laid out as ADE lays out the same; it writes into all; ADE reads what
    // it wrote, undeletes what it deleted, edits each and grows one; and
    // AmigaDOS reads and writes the result.
    let Some(setup) = setup() else { return };
    let dir = scratch("blocks");
    fs::create_dir_all(&dir).unwrap();
    let disk = dir.join("blocks.hdf");
    larger_block_disk(&disk);
    let names = ["DH1", "DH2", "DH3", "DH4", "DH5"];
    let volumes = ["DH1", "DH2", "DH3", "Fmt", "Sized"];
    let hardfile = [Hardfile {
        path: &disk,
        drives: &names,
    }];

    let big = pattern(1_200_000, 71);
    let small = pattern(40_000, 72);
    let mut commands = String::from(
        "SYS:System/Format DRIVE DH4: NAME Fmt FFS NOICONS QUICK <S:cr >NIL:\n\
         SYS:System/Format DRIVE DH5: NAME Sized FFS NOICONS QUICK <S:cr >NIL:\n",
    );
    for v in ["DH1", "DH2", "DH3", "Sized"] {
        let _ = write!(
            commands,
            "C:MakeDir {v}:Box\nC:Copy SYS:in/big {v}:Box/big.bin\n\
             C:Copy SYS:in/small {v}:gone.bin\nC:Delete {v}:gone.bin QUIET\n"
        );
    }
    run_with(
        &setup,
        "blocks-1",
        (&[], &hardfile),
        &[("big", &big), ("small", &small)],
        &commands,
        Duration::from_secs(150),
    )
    .unwrap();
    let after = fs::read(&disk).unwrap();

    // AmigaDOS's blank 1 KB volume, against ADE's of the same size: the same
    // blocks used, the boot block and bitmap the same, the rootblock the same
    // but for its datestamps and checksum — BSIZE-8 included, which names
    // the first bitmap page on both (BUG-031).
    let theirs = partition_slice(&after, "DH4");
    let geometry = Geometry::new(8192, 1, 1, 1024, 2).unwrap();
    let ours = format::blank(geometry, dostype(1), "Fmt", WHEN).unwrap();
    let used = |image: &[u8]| -> Vec<usize> {
        (0..8192)
            .filter(|b| image[b * 1024..(b + 1) * 1024].iter().any(|&x| x != 0))
            .collect()
    };
    assert_eq!(used(theirs), used(&ours), "the blocks a blank volume uses");
    assert_eq!(theirs[..1024], ours[..1024], "the boot block");
    let root = 4096 * 1024;
    let mut a = theirs[root..root + 1024].to_vec();
    let mut b = ours[root..root + 1024].to_vec();
    for raw in [&mut a, &mut b] {
        raw[20..24].fill(0);
        for back in [92usize, 40, 28] {
            raw[1024 - back..1024 - back + 12].fill(0);
        }
    }
    assert_eq!(a, b, "the rootblock, datestamps aside");
    // The bitmap by its map bits, set meaning free: each 1 KB page maps
    // 8,160 blocks from block 2, its pages straight after the rootblock.
    // AmigaDOS's bits past the volume's end may differ (SPEC §Repairing a
    // volume), so only blocks of the volume are compared.
    let free = |image: &[u8], block: usize| {
        let index = block - 2;
        let page = 4097 + index / 8160;
        let at = page * 1024 + 4 + (index % 8160 / 32) * 4;
        let word = ade_core::layers::endian::u32_at(image, at).unwrap();
        word & (1 << (index % 32)) != 0
    };
    for block in 2..8192 {
        assert_eq!(
            free(theirs, block),
            free(&ours, block),
            "bitmap bit for block {block}"
        );
    }

    // What AmigaDOS wrote, ADE reads; what it deleted, ADE puts back.
    let mut s = Session::from_bytes(after).unwrap();
    s.set_clock(Some(WHEN));
    let ours_file = pattern(70_000, 73);
    for (name, volume) in names.iter().zip(volumes) {
        s.select_partition(name).unwrap();
        if volume != "Fmt" {
            assert!(
                read_in_partition(&s.bytes(), name, "Box/big.bin") == Some(big.clone()),
                "{volume}"
            );
            let gone = s
                .deleted()
                .into_iter()
                .find(|c| c.name == "gone.bin")
                .unwrap_or_else(|| panic!("{volume}: the deleted file"));
            s.undelete(gone.block).unwrap();
            let moved = s.entry("Box/big.bin").unwrap();
            s.rename(moved, b"moved.bin").unwrap();
            let link = s.entry("Box/moved.bin").unwrap();
            let root = s.root();
            s.make_link(link, root, b"linked.bin").unwrap();
        }
        let root = s.root();
        let folder = s.make_dir(root, b"New").unwrap();
        s.add_file(folder, b"ours.bin", &ours_file).unwrap();
    }
    s.grow_partition("DH5", ade_core::create::PartitionSize::Rest)
        .unwrap();
    fs::write(&disk, s.bytes()).unwrap();
    drop(s);

    let theirs_file = pattern(90_000, 74);
    let mut commands = String::new();
    for v in volumes {
        let _ = write!(
            commands,
            "C:Copy {v}:New/ours.bin SYS:out/{v}-ours\nC:Copy SYS:in/theirs {v}:New/theirs.bin\n"
        );
        if v != "Fmt" {
            let _ = write!(
                commands,
                "C:Copy {v}:gone.bin SYS:out/{v}-gone\nC:Copy {v}:linked.bin SYS:out/{v}-linked\n"
            );
        }
    }
    commands.push_str("C:Info >SYS:out/info\n");
    let outcome = run_with(
        &setup,
        "blocks-2",
        (&[], &hardfile),
        &[("theirs", &theirs_file)],
        &commands,
        Duration::from_secs(150),
    )
    .unwrap();
    let info = fs::read_to_string(outcome.out.join("info")).unwrap_or_default();
    let got = |name: String| fs::read(outcome.out.join(name)).ok();
    for v in volumes {
        assert!(
            got(format!("{v}-ours")) == Some(ours_file.clone()),
            "{v}\n{info}"
        );
        if v != "Fmt" {
            assert!(
                got(format!("{v}-gone")) == Some(small.clone()),
                "{v} undeleted\n{info}"
            );
            assert!(
                got(format!("{v}-linked")) == Some(big.clone()),
                "{v} linked\n{info}"
            );
        }
    }
    let after = fs::read(&disk).unwrap();
    for (name, volume) in names.iter().zip(volumes) {
        assert!(
            read_in_partition(&after, name, "New/theirs.bin") == Some(theirs_file.clone()),
            "{volume}"
        );
        assert!(
            partition_faults(&after, name).is_empty(),
            "{volume}: {:?}",
            partition_faults(&after, name)
        );
    }
    assert!(info.contains("Sized"), "{info}");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "two runs and what ADE does between them, which each depend on the last"
)]
fn a_disk_hdtoolbox_partitioned_opens_and_edits_in_ade() {
    // F-038's acceptance: HDToolBox's own disks open and edit cleanly in
    // ADE. A disk HDToolBox partitioned cannot be made by script — it is
    // GUI-only, with no ARexx port in 3.1 — so one made by hand is named by
    // ADE_HDTOOLBOX, and the test skips without it. Made in FS-UAE as an
    // A1200 IDE drive: 64 MB, Read Configuration (520 cylinders of 4 heads
    // and 63 sectors, 252 blocks each, where ADE's own have 32), its two
    // proposed partitions UDH0 and UDH1, saved and left unformatted.
    use ade_core::create::PartitionSize;
    let Some(setup) = setup() else { return };
    let Some(made) = std::env::var_os("ADE_HDTOOLBOX").map(PathBuf::from) else {
        eprintln!("skipping: ADE_HDTOOLBOX names no disk HDToolBox partitioned (D-023)");
        return;
    };
    let dir = scratch("hdtoolbox");
    fs::create_dir_all(&dir).unwrap();
    let disk = dir.join("hdtoolbox.hdf");
    fs::copy(&made, &disk).unwrap();

    // ADE reads HDToolBox's table and finds nothing wrong with it.
    let inspection = ade_core::inspect_bytes(fs::read(&disk).unwrap());
    assert!(
        inspection.partition_faults.is_empty(),
        "{:?}",
        inspection.partition_faults
    );
    let names: Vec<&str> = inspection
        .partitions
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["UDH0", "UDH1"]);

    // AmigaDOS formats both and writes into them; ADE reads what it wrote.
    let theirs = pattern(300_000, 81);
    let hardfile = [Hardfile {
        path: &disk,
        drives: &["UDH0", "UDH1"],
    }];
    run_with(
        &setup,
        "hdtoolbox-1",
        (&[], &hardfile),
        &[("theirs", &theirs)],
        "SYS:System/Format DRIVE UDH0: NAME Work FFS INTL NOICONS QUICK <S:cr >NIL:\n\
         SYS:System/Format DRIVE UDH1: NAME Data FFS INTL NOICONS QUICK <S:cr >NIL:\n\
         C:MakeDir Work:Theirs\nC:Copy SYS:in/theirs Work:Theirs/theirs.bin\n\
         C:Copy SYS:in/theirs Data:theirs.bin\n",
        Duration::from_secs(150),
    )
    .unwrap();
    let after = fs::read(&disk).unwrap();
    for (name, path) in [("UDH0", "Theirs/theirs.bin"), ("UDH1", "theirs.bin")] {
        assert!(
            read_in_partition(&after, name, path) == Some(theirs.clone()),
            "{name}"
        );
        assert!(
            partition_faults(&after, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&after, name)
        );
    }

    // ADE edits it, read where it is: files into both, then the table on
    // HDToolBox's cylinders — UDH1 deleted, UDH0 grown into its space, and a
    // partition of ADE's own in the rest.
    let ours = pattern(200_000, 82);
    let mut s = Session::open(&disk).unwrap();
    s.set_clock(Some(WHEN));
    for name in ["UDH0", "UDH1"] {
        s.select_partition(name).unwrap();
        let folder = s.make_dir(s.root(), b"Ours").unwrap();
        s.add_file(folder, b"ours.bin", &ours).unwrap();
    }
    s.delete_partition("UDH1").unwrap();
    s.grow_partition("UDH0", PartitionSize::Megabytes(40))
        .unwrap();
    s.add_partition("DH2", PartitionSize::Rest, dostype(3), Some("Fresh"))
        .unwrap();
    s.select_partition("DH2").unwrap();
    // Made where UDH1's files were, its free blocks hold them: an empty
    // volume whose free blocks hold data is asked about before they are
    // written over, as a game's would be (IMP-019) — the window asks; here,
    // the answer.
    s.allow_overwriting_free_data();
    s.add_file(s.root(), b"ours.bin", &ours).unwrap();
    let edited = dir.join("edited.hdf");
    s.save_as(&edited).unwrap();
    let bytes = fs::read(&edited).unwrap();
    let inspection = ade_core::inspect_bytes(bytes.clone());
    assert!(
        inspection.partition_faults.is_empty(),
        "{:?}",
        inspection.partition_faults
    );
    let table: Vec<(&str, u32, u32)> = inspection
        .partitions
        .iter()
        .map(|p| (p.name.as_str(), p.low_cylinder, p.high_cylinder))
        .collect();
    // 40 MB of 252-block cylinders is 326 of them, from cylinder 2.
    assert_eq!(table, [("UDH0", 2, 327), ("DH2", 328, 519)]);
    for name in ["UDH0", "DH2"] {
        assert!(
            partition_faults(&bytes, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&bytes, name)
        );
    }

    // AmigaDOS mounts what ADE left, reads ADE's files and its own, and
    // writes; ADE reads that back.
    let again = pattern(70_000, 83);
    let hardfile = [Hardfile {
        path: &edited,
        drives: &["UDH0", "DH2"],
    }];
    let outcome = run_with(
        &setup,
        "hdtoolbox-2",
        (&[], &hardfile),
        &[("again", &again)],
        "C:Copy Work:Ours/ours.bin SYS:out/work-ours\n\
         C:Copy Work:Theirs/theirs.bin SYS:out/work-theirs\n\
         C:Copy Fresh:ours.bin SYS:out/fresh-ours\n\
         C:Copy SYS:in/again Work:again.bin\nC:Copy SYS:in/again Fresh:again.bin\n\
         C:Info >SYS:out/info\n",
        Duration::from_secs(150),
    )
    .unwrap();
    let info = fs::read_to_string(outcome.out.join("info")).unwrap_or_default();
    let got = |name: &str| fs::read(outcome.out.join(name)).ok();
    assert!(
        got("work-ours") == Some(ours.clone()),
        "ADE's file in UDH0\n{info}"
    );
    assert!(
        got("work-theirs") == Some(theirs.clone()),
        "its own, after the grow\n{info}"
    );
    assert!(
        got("fresh-ours") == Some(ours.clone()),
        "ADE's partition\n{info}"
    );
    let last = fs::read(&edited).unwrap();
    for name in ["UDH0", "DH2"] {
        assert!(
            read_in_partition(&last, name, "again.bin") == Some(again.clone()),
            "{name}"
        );
        assert!(
            partition_faults(&last, name).is_empty(),
            "{name}: {:?}",
            partition_faults(&last, name)
        );
    }
}
