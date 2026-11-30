//! The emulator harness: Workbench 3.1 booted in FS-UAE, a script run, and
//! what it wrote read back (D-023). Shared by every test that asks the
//! Amiga itself: `amigados` (AmigaDOS reading and writing disks) and
//! `protracker` (ProTracker's own replay routine, IMP-033).
//!
//! Configured, never found: `ADE_KICKSTART` (a Kickstart 3.1 ROM),
//! `ADE_WORKBENCH` (a Workbench 3.1 disk) and `fs-uae` on the path or named
//! by `ADE_FSUAE`. Without them [`setup`] says why and gives nothing, and a
//! test passes, so CI and a fresh clone are unaffected.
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
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test scaffolding, each test using the parts it needs"
)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ade_core::Image;
use ade_core::unpack::unpack;

/// One emulator at a time: each is a whole machine, and two windows racing
/// for the screen make a failure harder to read (D-023 part 5).
pub(crate) static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub(crate) struct Setup {
    pub(crate) kickstart: PathBuf,
    pub(crate) workbench: PathBuf,
    pub(crate) fsuae: String,
    /// `xvfb-run`, when installed, so the emulator draws to no screen.
    pub(crate) xvfb: bool,
}

pub(crate) fn setup() -> Option<Setup> {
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
pub(crate) struct Outcome {
    /// The run's folder, the boot folder and `out` in it: gone when the test
    /// passes. A run that leaves no marker is not an outcome, and its folder
    /// — the screen is in it — stays.
    _run: Scratch,
    /// The boot folder's `out`, where the script wrote.
    pub(crate) out: PathBuf,
    /// Times Kickstart started: 1 for a machine that booted once.
    pub(crate) resets: usize,
    /// Illegal instructions the CPU met — what running zeros comes to.
    pub(crate) illegal: usize,
}

/// The assigns Workbench's own startup-sequence makes that the commands
/// used here need: `Format` will not start without `ENV:`.
pub(crate) const PRELUDE: &str = "C:SetPatch QUIET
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
pub(crate) const AWAKE: &str = "Lab again\nC:Wait 2\nSkip again BACK\n";

/// Boot Workbench 3.1 with `floppies` in DF0 and DF1, run `commands`, and
/// return when the script says it is done. `inputs` are copied into the boot
/// folder's `in` first, for the script to read as `SYS:in/<name>`.
pub(crate) fn run(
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
pub(crate) struct Hardfile<'a> {
    pub(crate) path: &'a Path,
    pub(crate) drives: &'a [&'a str],
}

/// The boot folder's boot priority: above any partition a test makes
/// bootable — a tie at 0 boots either (IMP-028) — and below DF0's 5, so that
/// a floppy is still offered first (BUG-023).
pub(crate) const BOOT_PRIORITY: i32 = 4;

/// The startup-sequence: `commands`, then every drive locked — which flushes
/// it — and the marker.
pub(crate) fn startup(
    name: &str,
    commands: &str,
    floppies: usize,
    hardfiles: &[Hardfile],
) -> String {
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
pub(crate) fn run_with(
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
pub(crate) fn stop(child: &mut std::process::Child) {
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
pub(crate) fn screenshot(dir: &Path) -> Option<PathBuf> {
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
pub(crate) fn latin1(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(u32::from(c)).expect("a script must be Latin-1"))
        .collect()
}

/// A scratch folder, removed when the test that made it passes and kept when
/// it fails, its path said, so a failure can be looked at (IMP-031).
pub(crate) struct Scratch(pub(crate) PathBuf);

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
