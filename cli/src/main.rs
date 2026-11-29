//! `ade` — the command-line front-end.
//!
//! Deliberately thin: every capability lives behind [`ade_core`] so the CLI and
//! the GUI share one engine (F-002). Nothing here parses a disk; this file
//! decides what to print, in which format, and with which exit code.
//!
//! # Output formats (F-015)
//!
//! `--format=text` (default) is for people and may be reworded freely.
//! `--format=json` is the scriptable surface and is a **commitment**: field
//! names and fault codes do not change once released. `ls` emits JSON Lines,
//! one object per entry, so a large directory streams; `info` emits a single
//! object.
//!
//! Text output is explicitly *not* parseable — Amiga filenames routinely
//! contain spaces, so no column layout can be split reliably. That was IMP-001,
//! and the fix is this flag rather than a cleverer layout.
//!
//! # Exit codes (F-015)
//!
//! Part of the scriptable surface from the first command, not an afterthought.
//! They distinguish *the tool failed* from *the image has problems*, because a
//! batch run over thousands of images needs to tell those apart.
//!
//! | Code | Meaning |
//! |---|---|
//! | 0 | Inspected; an AmigaDOS volume was found and has no faults |
//! | 1 | Inspected; the volume has faults |
//! | 2 | Usage error |
//! | 3 | The image could not be read at all |
//! | 4 | Inspected; no AmigaDOS volume found |
//!
//! 4 is separate from both 0 and 1 deliberately. Reporting "clean" for an image
//! whose filesystem could not be read would be misleading, and calling it a
//! fault would be wrong — 1054 of 4288 real images have no rootblock where one
//! should be, and many are simply not AmigaDOS disks.

use std::collections::BTreeSet;
use std::{
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use ade_core::{
    Health, Image, Input, Inspection, Severity, conversion,
    layers::{
        container::Window,
        filesystem::{rdb::Partition, volume::Volume},
    },
};

/// No faults found.
const EXIT_CLEAN: u8 = 0;
/// The image was read, and has faults.
const EXIT_FAULTS: u8 = 1;
/// The command line was wrong.
const EXIT_USAGE: u8 = 2;
/// The image could not be read.
const EXIT_UNREADABLE: u8 = 3;
/// The image was read, but holds no AmigaDOS volume.
const EXIT_NO_VOLUME: u8 = 4;
/// `check` found something that would lose or corrupt data.
///
/// Distinct from 1 because the difference between "this disk is odd" and "do
/// not write to this disk" is the one a batch run most needs to act on.
const EXIT_DATA_AT_RISK: u8 = 5;

/// Write one line to stdout, reporting whether the stream is still open.
///
/// A closed pipe is how `| head` ends a command: ordinary, not an error. But
/// `println!` **panics** on it, which for a tool designed to be piped is
/// unacceptable — and restoring the default `SIGPIPE` disposition needs a
/// `libc` call behind `unsafe`, which the workspace forbids (D-001). So every
/// line of output goes through here, and a closed pipe simply stops the loop.
///
/// # This was a claim before it was true (BUG-008)
///
/// "Every line of output goes through here" was written when `info` and `ls`
/// were the only commands there were (IMP-001). Six arms added afterwards —
/// `--help`, `--version`, `convert`, `formats`, `diff` and `consolidate` —
/// each wrote with `println!`, and `ade formats | head` panicked. A rule that
/// lives only in a doc comment is one every later contributor has to
/// rediscover, so [`emit_lines`] now exists for the common case of a block of
/// output, and `cli/tests/pipes.rs` runs commands into a reader that stops.
fn emit(out: &mut impl Write, line: &str) -> bool {
    match writeln!(out, "{line}") {
        Ok(()) => true,
        // Broken pipe or anything else: stop writing. There is nowhere left to
        // report the failure to.
        Err(e) => {
            debug_assert!(
                e.kind() == ErrorKind::BrokenPipe,
                "unexpected stdout failure: {e}"
            );
            false
        }
    }
}

/// Write one JSON document, stamped with the schema version (F-015, D-015).
///
/// **The single point where JSON reaches stdout.** Every command's machine
/// output goes through here, so the version cannot be forgotten by a command
/// added later — which is precisely how `--format=json` came to be silently
/// ignored by four commands (BUG-007) and how six commands came to panic on a
/// closed pipe (BUG-008). The same mistake twice is a design signal.
fn emit_json(out: &mut impl Write, value: ade_core::json::Value) -> bool {
    emit(out, &value.versioned().to_json())
}

/// Write a block of lines, stopping early if the stream closes.
fn emit_lines(out: &mut impl Write, lines: &[String]) {
    for line in lines {
        if !emit(out, line) {
            return;
        }
    }
    let _ = out.flush();
}

/// How to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// For people. Layout may change; do not parse it.
    Text,
    /// For machines. Field names and fault codes are stable.
    Json,
}

/// The command line, after parsing.
#[allow(
    clippy::struct_excessive_bools,
    reason = "a command line's flags are bools; grouping them into sub-structs \
              would put a shape on the parser that the arguments do not have"
)]
struct Args {
    command: String,
    /// `--help` or `-h` was given: print the command's usage and do nothing
    /// else (BUG-033).
    help: bool,
    positional: Vec<String>,
    format: Format,
    /// Which partition of a hard disk to act on, by name or index.
    partition: Option<String>,
    /// Every `--partition` given, in order: `create` takes one per partition
    /// to make; every other command takes at most one.
    partitions: Vec<String>,
    /// Where `consolidate` should write its merged image, if anywhere.
    output: Option<PathBuf>,
    /// A directory of TOSEC datfiles, for identification (F-013).
    datfiles: Option<PathBuf>,
    /// `create` makes a 5.25" DD disk.
    dd525: bool,

    /// `create` makes a hard disk of this many megabytes.
    size: Option<u64>,
    /// `create --partition` and `partition add` format with blocks of this
    /// many bytes (C-005).
    block_size: Option<u32>,
    /// `extract` takes the whole disk rather than one path.
    all: bool,
    /// `repair` frees blocks the bitmap marks used that nothing reaches.
    free_orphans: bool,
    /// `put`, `mkdir` and `wipe --free` may write over free blocks that hold
    /// data on a volume with no files (IMP-019).
    overwrite_free_data: bool,
    /// `wipe` zeroes the slack after each file's last byte.
    slack: bool,
    /// `wipe` zeroes every free block.
    free: bool,
    /// `find` reads its pattern as text even if it looks like hex.
    text: bool,
    /// `find` matches ASCII letters in either case.
    ignore_case: bool,
    /// The volume name `create` gives a new disk; or, for `annotate`, the
    /// name to give a place.
    volume_name: Option<String>,
    /// `annotate`'s comment for a place.
    comment: Option<String>,
    /// The filesystem `create` formats with: `ofs` or `ffs`.
    volume_type: Option<String>,
    /// `create` makes a high-density disk rather than double-density.
    hd: bool,
    /// Bulk-convert every image in a batch to this container code.
    convert_to: Option<String>,
    /// Compute SHA-1 content hashes and include them in the output.
    ///
    /// Off by default and deliberately so: hashing runs at 349 MB/s, about
    /// twelve seconds over a 4.2 GB corpus, and a health pass has no use for
    /// the field. A cataloguer does — it is the key a catalogue finds
    /// duplicates with (see VOCABULARY.md).
    hash: bool,
    /// Write tracks as raw MFM rather than as sectors.
    ///
    /// A flag rather than an output extension because an extended ADF is also
    /// called `.adf`: the format has no distinct one, and inventing a
    /// convention would be presumptuous.
    raw: bool,
    /// `disasm` shows one of the views beside the listing (D-021).
    view: Option<ade_core::disasm::View>,
}

/// The `disasm` view a flag asks for (D-021).
fn view_flag(arg: &str) -> Option<ade_core::disasm::View> {
    use ade_core::disasm::View;
    match arg {
        "--export" => Some(View::Source),
        "--functions" => Some(View::Functions),
        "--xrefs" => Some(View::References),
        "--call-graph" => Some(View::CallGraph),
        "--call-graph=dot" => Some(View::CallGraphDot),
        "--strings" => Some(View::Strings),
        "--variables" => Some(View::Variables),
        _ => None,
    }
}

/// Take `arg` as a `disasm` view if it is one; `Ok(false)` if it is not.
///
/// # Errors
/// A second, different view: `disasm` shows one at a time.
/// `--partition=P`, which may be given more than once: `create` takes one
/// per partition to make.
fn take_partition(arg: &str, partitions: &mut Vec<String>) -> bool {
    let Some(value) = arg.strip_prefix("--partition=") else {
        return false;
    };
    partitions.push(value.to_owned());
    true
}

/// `--block-size=B`, the bytes a partition's blocks are to be (C-005).
fn take_block_size(arg: &str, block_size: &mut Option<u32>) -> Result<bool, String> {
    let Some(text) = arg.strip_prefix("--block-size=") else {
        return Ok(false);
    };
    *block_size = Some(
        text.parse()
            .map_err(|_| format!("--block-size={text}: a number of bytes"))?,
    );
    Ok(true)
}

/// `--format=text|json`, or `--json`.
fn take_format(arg: &str, format: &mut Format) -> Result<bool, String> {
    *format = match arg {
        "--format=json" | "--json" => Format::Json,
        "--format=text" => Format::Text,
        other if other.starts_with("--format=") => {
            return Err(format!(
                "unknown format: {}",
                other.trim_start_matches("--format=")
            ));
        }
        _ => return Ok(false),
    };
    Ok(true)
}

fn take_view(arg: &str, view: &mut Option<ade_core::disasm::View>) -> Result<bool, String> {
    let Some(wanted) = view_flag(arg) else {
        return Ok(false);
    };
    if view.is_some_and(|v| v != wanted) {
        return Err("disasm shows one view at a time".to_owned());
    }
    *view = Some(wanted);
    Ok(true)
}

/// Take `arg` as one of the options that carry text, `--name=` and the
/// like, into the slot its prefix names; whether it was one.
fn text_option<const N: usize>(arg: &str, slots: [(&str, &mut Option<String>); N]) -> bool {
    for (prefix, slot) in slots {
        if let Some(value) = arg.strip_prefix(prefix) {
            *slot = Some(value.to_owned());
            return true;
        }
    }
    false
}

/// The arguments before `--` but `--help` and `-h`; those after it, which
/// are names however they begin — how a file called `-h` is named; and
/// whether help was asked for. Help is never a path: `ade create --help`
/// made a disk called `--help` (BUG-033).
fn split_names(mut raw: Vec<String>) -> (Vec<String>, Vec<String>, bool) {
    let names = match raw.iter().position(|a| a == "--") {
        Some(at) => {
            let names = raw.split_off(at.saturating_add(1));
            raw.pop();
            names
        }
        None => Vec::new(),
    };
    let before = raw.len();
    raw.retain(|a| a != "--help" && a != "-h");
    let help = raw.len() != before;
    (raw, names, help)
}

fn parse_args(raw: Vec<String>) -> Result<Args, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut format = Format::Text;
    let mut hash = false;
    let mut convert_to: Option<String> = None;
    let mut volume_name: Option<String> = None;
    let mut comment: Option<String> = None;
    let mut volume_type: Option<String> = None;
    let mut hd = false;
    let mut all = false;
    let mut free_orphans = false;
    let mut overwrite_free_data = false;
    let mut slack = false;
    let mut free = false;
    let mut dd525 = false;
    let mut size: Option<u64> = None;
    let mut block_size: Option<u32> = None;
    let mut text = false;
    let mut ignore_case = false;
    let mut partitions: Vec<String> = Vec::new();
    let mut raw_output = false;
    let mut output: Option<PathBuf> = None;
    let mut datfiles: Option<PathBuf> = None;
    let mut view: Option<ade_core::disasm::View> = None;
    let (raw, names, help) = split_names(raw);
    for arg in raw {
        if take_view(&arg, &mut view)?
            || take_partition(&arg, &mut partitions)
            || take_block_size(&arg, &mut block_size)?
        {
            continue;
        }
        match arg.as_str() {
            "--raw" => raw_output = true,
            "--hash" => hash = true,
            "--hd" => hd = true,
            "--all" => all = true,
            "--free-orphans" => free_orphans = true,
            "--overwrite-free-data" => overwrite_free_data = true,
            "--slack" => slack = true,
            "--free" => free = true,
            "--dd525" | "--525" => dd525 = true,
            _ if arg.starts_with("--size=") => size = arg.replacen("--size=", "", 1).parse().ok(),
            "--text" => text = true,
            "--ignore-case" | "-i" => ignore_case = true,
            _ if text_option(
                &arg,
                [
                    ("--comment=", &mut comment),
                    ("--name=", &mut volume_name),
                    ("--type=", &mut volume_type),
                    ("--convert=", &mut convert_to),
                ],
            ) => {}
            _ if take_format(&arg, &mut format)? => {}
            other if other.starts_with("--datfiles=") => {
                datfiles = Some(PathBuf::from(other.trim_start_matches("--datfiles=")));
            }
            other if other.starts_with("--output=") => {
                output = Some(PathBuf::from(other.trim_start_matches("--output=")));
            }
            "--version" | "-V" => positional.push(arg),
            other if other.starts_with("--") => return Err(format!("unknown option: {other}")),
            _ => positional.push(arg),
        }
    }
    positional.extend(names);
    let command = if positional.is_empty() {
        String::new()
    } else {
        positional.remove(0)
    };
    Ok(Args {
        command,
        help,
        positional,
        format,
        hash,
        convert_to,
        volume_name,
        comment,
        volume_type,
        hd,
        all,
        free_orphans,
        overwrite_free_data,
        slack,
        free,
        dd525,
        size,
        block_size,
        text,
        ignore_case,
        partition: partitions.last().cloned(),
        partitions,
        raw: raw_output,
        output,
        datfiles,
        view,
    })
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1).collect()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("ade: {e}");
            usage();
            return ExitCode::from(EXIT_USAGE);
        }
    };
    if args.help {
        command_usage(&args.command);
        return ExitCode::from(EXIT_CLEAN);
    }
    if let Some(refused) = refuse_standard_output(&args) {
        return refused;
    }
    if let Some(refused) = refuse_partition(&args) {
        return refused;
    }
    dispatch(&args)
}

/// Run the command `args` names, once it has passed every refusal.
fn dispatch(args: &Args) -> ExitCode {
    let p = |n: usize| args.positional.get(n).map_or("", String::as_str);

    match (args.command.as_str(), args.positional.len()) {
        ("info", 1) => info(Path::new(p(0)), args.format, args.datfiles.as_deref()),
        ("check", 1) => check(
            Path::new(p(0)),
            args.format,
            args.partition.as_deref(),
            args.datfiles.as_deref(),
        ),
        ("ls", 1) => list(
            Path::new(p(0)),
            None,
            args.format,
            args.partition.as_deref(),
            args.hash,
        ),
        ("ls", 2) => list(
            Path::new(p(0)),
            Some(p(1)),
            args.format,
            args.partition.as_deref(),
            args.hash,
        ),
        // Before the one-path arm, not after: match arms are tried in order,
        // and `("extract", 2)` matches both shapes — without this first,
        // `--all` was silently ignored and the destination folder was read as
        // a path on the disk ("no such entry: tmp").
        ("extract", 2) if args.all => unpack(
            Path::new(p(0)),
            Path::new(p(1)),
            args.format,
            args.partition.as_deref(),
        ),
        ("extract", 2 | 3) => extract(args),
        ("convert", 2) => convert(args),
        ("create", 1) => create(args),
        ("partition", _) => partition_command(args),
        (
            "mkdir" | "put" | "rm" | "undelete" | "link" | "rename" | "repair" | "mv" | "format"
            | "wipe",
            _,
        ) => edit_command(args),
        ("disasm", 1 | 2) => disasm(args),
        ("annotate", 2 | 3) => annotate(args),
        ("decode", 2) => decode(args),
        ("scan", 1) => scan(Path::new(p(0)), args.format, args.partition.as_deref()),
        ("find", 2) => find(
            Path::new(p(0)),
            p(1),
            args.format,
            (args.text, args.ignore_case),
            args.partition.as_deref(),
        ),
        ("layout", 1) => layout(Path::new(p(0)), args.format, args.partition.as_deref()),
        ("specs", 1) => specs(Path::new(p(0)), args.format, args.partition.as_deref()),
        ("surface", 1) => surface(Path::new(p(0)), args.format),
        ("carve", 1) => carve(
            Path::new(p(0)),
            args.format,
            None,
            args.partition.as_deref(),
        ),
        ("carve", 2) if args.all => carve(
            Path::new(p(0)),
            args.format,
            Some(Path::new(p(1))),
            args.partition.as_deref(),
        ),
        ("formats", 0) => formats(args.format),
        ("batch", n) if n >= 1 => batch(
            &args.positional,
            args.format,
            args.datfiles.as_deref(),
            args.hash,
            args.convert_to.as_deref(),
            args.output.as_deref(),
        ),
        ("identify", n) if n >= 1 => {
            identify(&args.positional, args.datfiles.as_deref(), args.format)
        }
        ("diff", 2) => diff_images(Path::new(p(0)), Path::new(p(1)), args.format),
        ("consolidate", n) if n >= 2 => {
            consolidate_images(&args.positional, args.output.as_deref(), args.format)
        }
        ("--version" | "-V", 0) => {
            let mut out = std::io::stdout().lock();
            emit(&mut out, &format!("ade {}", ade_core::version()));
            let _ = out.flush();
            ExitCode::from(EXIT_CLEAN)
        }
        _ => {
            usage();
            ExitCode::from(EXIT_USAGE)
        }
    }
}

/// `-` where ADE would write a disk image or a folder, refused rather than
/// taken as a file called `-` (IMP-021).
///
/// `-` is the Unix spelling of standard output, and a script passing it
/// expects the bytes on its pipe; taken literally, it got nothing and a stray
/// file appeared where it ran. Only `extract <image> <path> -` can honour it,
/// and does. An image is saved whole to a temporary file and renamed into
/// place (D-018), and a folder is many files, so neither can be a stream: the
/// honest answer for those is a refusal. A file really called `-` is still
/// reachable as `./-`, as with every tool that reads `-` this way.
fn refuse_standard_output(args: &Args) -> Option<ExitCode> {
    let dash = |n: usize| args.positional.get(n).is_some_and(|p| p == "-");
    let what = if args.output.as_deref() == Some(Path::new("-")) {
        "--output names a disk image or a folder, written whole"
    } else {
        match args.command.as_str() {
            "extract" | "carve" if args.all && dash(1) => "--all writes a folder of files",
            "convert" if dash(1) => "convert writes a disk image, saved whole",
            "create" if dash(0) => "create writes a disk image, saved whole",
            _ => return None,
        }
    };
    eprintln!(
        "ade: `-` means standard output, and {what}, which cannot go there; name a file or \
         folder (`./-` for one called -)"
    );
    Some(ExitCode::from(EXIT_USAGE))
}

/// `--partition` on a command that would not honour it, refused rather than
/// taken and ignored (BUG-028): a script must be able to tell an option that
/// did nothing from one that chose the volume its answer is about.
fn refuse_partition(args: &Args) -> Option<ExitCode> {
    // `--block-size` makes partitions, so only what makes them takes it.
    let makes = (args.command == "create" && !args.partitions.is_empty())
        || (args.command == "partition" && args.positional.first().is_some_and(|p| p == "add"));
    if args.block_size.is_some() && !makes {
        eprintln!(
            "ade: --block-size is for the partitions `create --partition` and `partition add` \
             make; a hardfile with no partition table has nowhere to say its block size"
        );
        return Some(ExitCode::from(EXIT_USAGE));
    }
    args.partition.as_ref()?;
    if args.command == "create" {
        return None;
    }
    if args.partitions.len() > 1 {
        eprintln!(
            "ade: {} takes one --partition; only create takes several, one per partition to make",
            args.command
        );
        return Some(ExitCode::from(EXIT_USAGE));
    }
    let why = match args.command.as_str() {
        "check" | "ls" | "extract" | "disasm" | "annotate" | "decode" | "find" | "scan"
        | "layout" | "carve" | "mkdir" | "put" | "rm" | "undelete" | "link" | "rename" | "mv"
        | "repair" | "format" | "wipe" | "convert" | "specs" => return None,
        "surface" | "info" | "identify" | "diff" | "consolidate" => {
            "it describes or works on the image as a whole"
        }
        _ => "it takes no partition",
    };
    eprintln!("ade: {} does not take --partition: {why}", args.command);
    Some(ExitCode::from(EXIT_USAGE))
}

fn usage() {
    let mut lines = vec![
        format!("ade {} — Amiga Disk Engine", ade_core::version()),
        String::new(),
        "USAGE:".to_owned(),
    ];
    lines.extend(usage_entries());
    lines.extend(options());
    emit_lines(&mut std::io::stdout().lock(), &lines);
}

/// The usage of one command — its lines of [`usage`] and the options — or
/// all of it for no command or one `ade` does not have.
fn command_usage(command: &str) {
    let own = format!("    ade {command} ");
    let entries: Vec<String> = usage_entries()
        .into_iter()
        .filter(|line| !command.is_empty() && line.starts_with(&own))
        .collect();
    if entries.is_empty() {
        usage();
        return;
    }
    let mut lines = vec![
        format!("ade {} — Amiga Disk Engine", ade_core::version()),
        String::new(),
        "USAGE:".to_owned(),
    ];
    lines.extend(entries);
    lines.extend(options());
    emit_lines(&mut std::io::stdout().lock(), &lines);
}

/// One line a command, as `ade --help` lists them.
fn usage_entries() -> Vec<String> {
    vec![
        "    ade info <image>                   inspect a disk image".to_owned(),
        "    ade check <image>                  full health report (F-010)".to_owned(),
        "    ade ls <image> [path]              list a directory".to_owned(),
        "    ade extract <image> <path> [dest]  extract a file; no dest, or -, is stdout"
            .to_owned(),
        "    ade extract <image> --all <dir>    extract every file into a folder (F-024)"
            .to_owned(),
        "    ade convert <in> <out>             convert between containers (F-016)".to_owned(),
        "    ade convert <in> <out.hdf|.hdz> --partition=NAME  a partition out to a hardfile, or a \
         volume into a new partitioned disk (F-038)"
            .to_owned(),
        "    ade create <out.adf>               make a blank formatted disk (F-019)".to_owned(),
        "    ade create <out.hdf> --size=N --partition=NAME:SIZE[:TYPE[:VOLUME]]...  a partitioned \
         hard disk, one --partition each; SIZE in MB or rest (F-038)"
            .to_owned(),
        "    ade mkdir <image> <path> --output=<new>     make a directory, saved as a new image"
            .to_owned(),
        "    ade put <image> <file> [path] --output=<new> add a file, saved as a new image"
            .to_owned(),
        "    ade rm <image> <path> [--all] --output=<new>  delete a file or empty folder; --all \
         a whole folder"
            .to_owned(),
        "    ade link <image> <target> <path> --output=<new>  make a hard link at path to target"
            .to_owned(),
        "    ade undelete <image> <block|name> --output=<new>  put a deleted file or folder back \
         (F-012); `ade carve` lists them"
            .to_owned(),
        "    ade rename <image> <path> <name> --output=<new> rename an entry in its folder"
            .to_owned(),
        "    ade repair <image> [--free-orphans] --output=<new> fix the bitmap and misfiled \
         entries"
            .to_owned(),
        "    ade mv <image> <path> <folder> --output=<new>  move an entry into another folder"
            .to_owned(),
        "    ade format <image> [--name=NAME] [--type=T] --output=<new>  quick-format it in place; \
         --type for another filesystem"
            .to_owned(),
        "    ade partition add|import|delete|rename|boot|grow <image> ... --output=<new>  edit a hard disk's \
         partition table (F-038)"
            .to_owned(),
        "    ade wipe <image> --slack|--free --output=<new>  zero file slack, or free blocks too"
            .to_owned(),
        "    ade disasm <image> [path]          a program's 68000 code; no path: the bootblock"
            .to_owned(),
        "    ade annotate <image> [path] <place>  name a place in a program, or comment on it"
            .to_owned(),
        "    ade decode <image> <path>          what a file says, in words (F-033)".to_owned(),
        "    ade scan <image>                   find known content by its magic (F-020)".to_owned(),
        "    ade find <image> <pattern>         search the image for text or hex (F-021)"
            .to_owned(),
        "    ade layout <image>                 map what occupies each block (F-022)".to_owned(),
        "    ade specs <image> [--partition=P]  what the disk needs, and what it cannot say"
            .to_owned(),
        "    ade surface <image>                what came off each track (F-029)".to_owned(),
        "    ade carve <image> [--all <dir>]    recover files nothing points at (F-030)".to_owned(),
        "    ade formats                        what converts to what, and what it costs"
            .to_owned(),
        "    ade batch <dir|image>...           verify a whole corpus (F-014)".to_owned(),
        "    ade identify <image>...            name images from TOSEC datfiles (F-013)".to_owned(),
        "    ade diff <a> <b>                   where two dumps of a disk differ (F-009)"
            .to_owned(),
        "    ade consolidate <a> <b> [...]      what several dumps agree on (F-008)".to_owned(),
        "    ade --version".to_owned(),
    ]
}

/// The help's options and exit codes.
fn options() -> Vec<String> {
    vec![
        String::new(),
        "OPTIONS:".to_owned(),
        "    --help, -h      after a command, that command's usage alone".to_owned(),
        "    --              what follows is a name, even one beginning with -".to_owned(),
        "    --format=text   human-readable (default); layout is not stable".to_owned(),
        "    --format=json   machine-readable; field names and fault codes are stable".to_owned(),
        "    --partition=P   which partition of a hard disk, by name (DH0) or index (0):"
            .to_owned(),
        "                    check, ls, extract, disasm, annotate, decode, find, scan, layout"
            .to_owned(),
        "                    specs and carve, and every edit, which needs it on a partitioned disk;"
            .to_owned(),
        "                    create takes one per partition to make (NAME:SIZE[:TYPE[:VOLUME]]);"
            .to_owned(),
        "                    any other command refuses it".to_owned(),
        "    --raw           convert writes raw MFM tracks (an extended ADF)".to_owned(),
        "                    disasm decodes a file that is not a program, as a guess".to_owned(),
        "    --functions     disasm: the functions found by following the code (D-021)".to_owned(),
        "    --xrefs         disasm: every place the code refers to, and from where".to_owned(),
        "    --call-graph    disasm: who calls whom; --call-graph=dot for Graphviz".to_owned(),
        "    --export        disasm: source that assembles back to the program".to_owned(),
        "    --strings       disasm: the program's strings, and what refers to each".to_owned(),
        "    --variables     disasm: what the code reads and writes by name".to_owned(),
        "    --comment=TEXT  annotate: a comment on the place; --name=N names it instead"
            .to_owned(),
        "                    (empty clears; kept per program in ~/.local/share/ade/projects)"
            .to_owned(),
        "    --hash          include SHA-1 content hashes (not free; see VOCABULARY.md)".to_owned(),
        "    --name=NAME     create: the volume name (default \"Empty\"); format: a new one"
            .to_owned(),
        "    --type=T        create: ofs, ffs, ofs-intl, ffs-intl, ofs-dc, ffs-dc".to_owned(),
        "                    (default ffs-intl; DOS\\6 and DOS\\7 are deferred by D-013)"
            .to_owned(),
        "    --dd525         create: a 5.25\" DD disk, 40 cylinders (440 KB)".to_owned(),
        "    --block-size=B  create --partition and partition add: blocks of B bytes, 512 (the"
            .to_owned(),
        "                    default), 1024, 2048 or 4096 (C-005)".to_owned(),
        "    --size=N        create: a hard disk of N megabytes, unpartitioned unless".to_owned(),
        "                    --partition is given, once for each partition to make".to_owned(),
        "    --hd            create: a 1.76 MB high-density disk instead of 880 KB".to_owned(),
        "    --all           extract: take every file on the disk, not one path".to_owned(),
        "    --slack         wipe: zero the bytes after each file's last, in its last block"
            .to_owned(),
        "    --free          wipe: zero every free block too — nothing deleted can be carved"
            .to_owned(),
        "                    after, and a game reading blocks directly may lose data".to_owned(),
        "    --free-orphans  repair: free blocks marked used that nothing reaches, as".to_owned(),
        "                    AmigaDOS's validator does; a trackloader's data is lost".to_owned(),
        "    --overwrite-free-data  put, mkdir, wipe --free: write on a disk with no files"
            .to_owned(),
        "                    whose free blocks hold data — usually a game's own".to_owned(),
        "                    loader reads them, and the game is lost".to_owned(),
        "    --text          find: read the pattern as text even if it looks like hex".to_owned(),
        "    --ignore-case   find: match ASCII letters in either case".to_owned(),
        "    --convert=CODE  batch: convert every image to CODE (adf, hdf, extended-adf)"
            .to_owned(),
        "                    into --output=DIR; refusals are reported, never fatal".to_owned(),
        "    --output=P      consolidate writes the merged image to P; mkdir and put".to_owned(),
        "                    save the edited disk to P, which must not exist (D-018)".to_owned(),
        "    --datfiles=D    directory of TOSEC .dat files, for identify".to_owned(),
        String::new(),
        "EXIT CODES:".to_owned(),
        "    0  clean   1  faults   2  usage   3  unreadable   4  no volume".to_owned(),
        String::new(),
        "`check` exits 1 on any warning, and 5 when an error would lose data.".to_owned(),
    ]
}

/// Split `A/B/Name` into the directory part and the last component.
fn split_last(path: &str) -> (&str, &str) {
    let path = path.trim_end_matches('/');
    path.rsplit_once('/').unwrap_or(("", path))
}

/// Report a refused edit and choose its exit code: an unreadable file is 3,
/// anything ADE declined to do is a usage error, as `create` reports it.
fn edit_failed(context: &str, e: &ade_core::edit::EditError) -> ExitCode {
    if matches!(e, ade_core::edit::EditError::FreeBlocksHoldData(_)) {
        eprintln!("ade: {context}: {e} (--overwrite-free-data)");
    } else {
        eprintln!("ade: {context}: {e}");
    }
    ExitCode::from(match e {
        ade_core::edit::EditError::Io(_) => EXIT_UNREADABLE,
        _ => EXIT_USAGE,
    })
}

/// Where an edit goes: the new image it is saved to, and on a partitioned
/// hard disk the partition it is made in.
#[derive(Clone, Copy)]
struct Dest<'a> {
    output: Option<&'a Path>,
    partition: Option<&'a str>,
}

/// Open `image` for editing, in `partition` on a partitioned hard disk.
///
/// A device needs `--partition`: unlike a read, which may sensibly default to
/// the first partition, an edit that quietly picked one would write to a
/// volume nobody named. One given for an image without partitions is refused
/// the same way, rather than ignored (BUG-028).
fn open_for_editing(
    image: &Path,
    partition: Option<&str>,
) -> Result<ade_core::edit::Session, ExitCode> {
    let mut session = ade_core::edit::Session::open(image)
        .map_err(|e| edit_failed(&image.display().to_string(), &e))?;
    let names: Vec<String> = session.partitions().into_iter().map(|(n, _)| n).collect();
    match partition {
        Some(wanted) => session
            .select_partition(wanted)
            .map_err(|e| edit_failed(&image.display().to_string(), &e))?,
        None if !names.is_empty() => {
            eprintln!(
                "ade: {} is a partitioned hard disk; say which partition to edit with \
                 --partition (it has {})",
                image.display(),
                names.join(", ")
            );
            return Err(ExitCode::from(EXIT_USAGE));
        }
        None => {}
    }
    Ok(session)
}

/// A table edit to make on an open session, saying what it did.
type TableChange =
    Box<dyn FnOnce(&mut ade_core::edit::Session) -> Result<String, ade_core::edit::EditError>>;

/// `ade partition add|import|delete|rename|boot|grow <image> …`: edit a partitioned
/// disk's table (F-038, D-024 part 5), saved to `--output` as every edit is.
fn partition_command(args: &Args) -> ExitCode {
    if args.format == Format::Json {
        eprintln!("ade: partition has no JSON output; it reports in text only");
        return ExitCode::from(EXIT_USAGE);
    }
    let change = match partition_change(args) {
        Ok(change) => change,
        Err(code) => return code,
    };
    let image = Path::new(args.positional.get(1).map_or("", String::as_str));
    let Some(output) = args.output.as_deref() else {
        eprintln!(
            "ade: --output=<new image> is required; ADE never writes into the image it \
             opened (D-018)"
        );
        return ExitCode::from(EXIT_USAGE);
    };
    let mut session = match ade_core::edit::Session::open(image) {
        Ok(s) => s,
        Err(e) => return edit_failed(&image.display().to_string(), &e),
    };
    if !session.is_partitioned() {
        eprintln!(
            "ade: {} has no partition table; `ade create --partition` makes a disk with one",
            image.display()
        );
        return ExitCode::from(EXIT_USAGE);
    }
    let done = match change(&mut session) {
        Ok(done) => done,
        Err(e) => return edit_failed(&image.display().to_string(), &e),
    };
    if let Err(e) = session.save_as(output) {
        return edit_failed(&output.display().to_string(), &e);
    }
    emit_lines(
        &mut std::io::stdout().lock(),
        &[done, format!("  saved to {}", output.display())],
    );
    ExitCode::from(EXIT_CLEAN)
}

/// `ade partition add`: a new partition, formatted, from NAME:SIZE[:TYPE[:VOLUME]].
fn add_change(args: &Args, text: &str) -> Result<TableChange, ExitCode> {
    use ade_core::create::{self, PartitionSpec};
    let spec = match PartitionSpec::parse(text) {
        Ok(spec) => spec,
        Err(why) => {
            eprintln!("ade: {why}");
            return Err(ExitCode::from(EXIT_USAGE));
        }
    };
    let kind = spec
        .type_name
        .clone()
        .or_else(|| args.volume_type.clone())
        .unwrap_or_else(|| create::DEFAULT_TYPE.to_owned());
    let Some(filesystem) = create::dostype(&kind) else {
        eprintln!("ade: {}", create::CreateError::UnknownType(kind));
        return Err(ExitCode::from(EXIT_USAGE));
    };
    let block_size = args.block_size.unwrap_or(512);
    Ok(Box::new(move |s| {
        s.add_partition_with(
            &spec.name,
            spec.size,
            filesystem,
            spec.volume.as_deref(),
            block_size,
        )?;
        Ok(format!(
            "added {} ({}), volume \"{}\"; not bootable",
            spec.name,
            kind.to_ascii_lowercase(),
            spec.volume.as_deref().unwrap_or(&spec.name)
        ))
    }))
}

/// `ade partition import`: a volume as a new partition, byte for byte.
fn import_change(name: &str, volume: &str) -> TableChange {
    let (name, volume) = (name.to_owned(), PathBuf::from(volume));
    Box::new(move |s| {
        let made = s.import_partition(&name, &volume)?;
        let mut said = format!(
            "added {name}, holding volume \"{}\" byte for byte; not bootable",
            made.volume
        );
        if let Some(note) = made.note {
            said.push_str("\n  ");
            said.push_str(&note);
        }
        Ok(said)
    })
}

/// The table edit `ade partition` was asked for, or why it cannot be.
fn partition_change(args: &Args) -> Result<TableChange, ExitCode> {
    use ade_core::create;
    let p = |n: usize| args.positional.get(n).map_or("", String::as_str);
    let usage_error = || {
        eprintln!(
            "ade: partition add <image> NAME:SIZE[:TYPE[:VOLUME]] | import <image> NAME \
             <volume.hdf> | delete <image> NAME | rename <image> NAME NEW | boot <image> NAME <PRIORITY|off> | grow <image> \
             NAME <SIZE|rest>, with --output=<new>"
        );
        ExitCode::from(EXIT_USAGE)
    };
    let change: TableChange = match (p(0), args.positional.len()) {
        ("add", 3) => add_change(args, p(2))?,
        ("import", 4) => import_change(p(2), p(3)),
        ("grow", 4) => {
            let name = p(2).to_owned();
            let size = if p(3).eq_ignore_ascii_case("rest") {
                create::PartitionSize::Rest
            } else if let Some(m) = p(3).parse::<u32>().ok().filter(|m| *m > 0) {
                create::PartitionSize::Megabytes(m)
            } else {
                eprintln!("ade: grow takes the new size in megabytes, or rest");
                return Err(ExitCode::from(EXIT_USAGE));
            };
            Box::new(move |s| {
                s.grow_partition(&name, size)?;
                Ok(format!(
                    "grew {name} and its volume; its rootblock moved to the middle of the \
                     larger partition, as AmigaDOS expects"
                ))
            })
        }
        ("delete", 3) => {
            let name = p(2).to_owned();
            Box::new(move |s| {
                s.delete_partition(&name)?;
                Ok(format!(
                    "deleted {name} and its volume; its blocks are left as they were \
                         until something is written over them"
                ))
            })
        }
        ("rename", 4) => {
            let (from, to) = (p(2).to_owned(), p(3).to_owned());
            Box::new(move |s| {
                s.rename_partition(&from, &to)?;
                Ok(format!("renamed {from} to {to}"))
            })
        }
        ("boot", 4) => {
            let name = p(2).to_owned();
            let priority = if p(3).eq_ignore_ascii_case("off") {
                None
            } else if let Ok(n) = p(3).parse::<i32>() {
                Some(n)
            } else {
                eprintln!("ade: boot takes a priority, -128 to 127, or off");
                return Err(ExitCode::from(EXIT_USAGE));
            };
            if priority.is_some_and(|n| !(-128..=127).contains(&n)) {
                eprintln!("ade: boot takes a priority, -128 to 127, or off");
                return Err(ExitCode::from(EXIT_USAGE));
            }
            Box::new(move |s| {
                s.set_partition_boot(&name, priority)?;
                Ok(priority.map_or_else(
                    || format!("{name} is not bootable"),
                    |n| format!("{name} is bootable, at priority {n}"),
                ))
            })
        }
        _ => return Err(usage_error()),
    };
    Ok(change)
}

/// Open `image` for editing, apply `change`, and save to `output` (D-018).
///
/// There is no in-place form: `--output` is required and must not exist, and
/// is never the image itself. That is D-018's consequence for the CLI — a
/// command that can overwrite its input is one typo from destroying it.
fn edit_and_save(
    image: &Path,
    output: Dest<'_>,
    change: impl FnOnce(&mut ade_core::edit::Session) -> Result<String, ade_core::edit::EditError>,
) -> ExitCode {
    let Dest { output, partition } = output;
    let Some(output) = output else {
        eprintln!(
            "ade: --output=<new image> is required; ADE never writes into the image it \
             opened (D-018)"
        );
        return ExitCode::from(EXIT_USAGE);
    };
    let mut session = match open_for_editing(image, partition) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let done = match change(&mut session) {
        Ok(done) => done,
        Err(e) => return edit_failed(&image.display().to_string(), &e),
    };
    if let Err(e) = session.save_as(output) {
        return edit_failed(&output.display().to_string(), &e);
    }
    emit_lines(
        &mut std::io::stdout().lock(),
        &[done, format!("  saved to {}", output.display())],
    );
    ExitCode::from(EXIT_CLEAN)
}

/// `mkdir`, `put`, `rm`, `rename`, `mv`, `repair`, `format` and `wipe`, the
/// commands that write into a disk (D-018).
fn edit_command(args: &Args) -> ExitCode {
    // Refused rather than ignored: a script passing the flag must be able to
    // tell an unsupported command from a successful one (BUG-007).
    if args.format == Format::Json {
        eprintln!(
            "ade: {} has no JSON output; it reports in text only",
            args.command
        );
        return ExitCode::from(EXIT_USAGE);
    }
    let p = |n: usize| args.positional.get(n).map_or("", String::as_str);
    let output = Dest {
        output: args.output.as_deref(),
        partition: args.partition.as_deref(),
    };
    match (args.command.as_str(), args.positional.len()) {
        ("mkdir", 2) => make_dir(Path::new(p(0)), p(1), args.overwrite_free_data, output),
        ("rm", 2) => remove(Path::new(p(0)), p(1), args.all, output),
        ("undelete", 2) => undelete(Path::new(p(0)), p(1), output),
        ("link", 3) => make_link(
            Path::new(p(0)),
            p(1),
            p(2),
            args.overwrite_free_data,
            output,
        ),
        ("rename", 3) => rename(Path::new(p(0)), p(1), p(2), output),
        ("repair", 1) => repair(Path::new(p(0)), args.free_orphans, output),
        ("mv", 3) => move_entry(Path::new(p(0)), p(1), p(2), output),
        ("format", 1) => format_in_place(
            Path::new(p(0)),
            args.volume_name.as_deref(),
            args.volume_type.as_deref(),
            output,
        ),
        ("wipe", 1) => wipe(
            Path::new(p(0)),
            args.slack,
            args.free,
            args.overwrite_free_data,
            output,
        ),
        ("put", 2 | 3) => put(
            Path::new(p(0)),
            Path::new(p(1)),
            args.positional.get(2).map(String::as_str),
            args.overwrite_free_data,
            output,
        ),
        _ => {
            usage();
            ExitCode::from(EXIT_USAGE)
        }
    }
}

/// `ade rm`: delete a file, a soft link or an empty directory; with `all`, a
/// directory and everything in it. The blocks are freed and left as they
/// were, as AmigaDOS leaves them, so `ade carve` can still find the file.
fn remove(image: &Path, path: &str, all: bool, output: Dest<'_>) -> ExitCode {
    edit_and_save(image, output, |session| {
        let block = session.entry(path)?;
        let what = path.trim_end_matches('/');
        if all {
            let n = session.delete_tree(block)?;
            Ok(format!(
                "deleted {what} ({n} {})",
                if n == 1 { "entry" } else { "entries" }
            ))
        } else {
            session.delete(block)?;
            Ok(format!("deleted {what}"))
        }
    })
}

/// `ade undelete`: put a deleted entry back (F-012), named by its header's
/// block as `ade carve` lists it, or by its name when only one deleted entry
/// has it.
fn undelete(image: &Path, which: &str, output: Dest<'_>) -> ExitCode {
    use ade_core::edit::EditError;
    use ade_core::layers::filesystem::edit::EditError as FsEditError;
    let refuse = |why: String| EditError::Refused(FsEditError::NotRestorable(why));
    edit_and_save(image, output, |session| {
        let found = session.deleted();
        let carved = if let Ok(block) = which.parse::<u32>() {
            found
                .into_iter()
                .find(|c| c.block == block)
                .ok_or_else(|| {
                    refuse(format!(
                        "block {block} holds no deleted entry; `ade carve` lists the ones there are"
                    ))
                })?
        } else {
            let mut named: Vec<_> = found
                .into_iter()
                .filter(|c| c.name.eq_ignore_ascii_case(which))
                .collect();
            match named.len() {
                1 => named.remove(0),
                0 => {
                    return Err(refuse(format!(
                        "no deleted entry is called {which}; `ade carve` lists the ones there are"
                    )));
                }
                n => {
                    let blocks: Vec<String> = named.iter().map(|c| c.block.to_string()).collect();
                    return Err(refuse(format!(
                        "{n} deleted entries are called {which}, at blocks {}; name one by its \
                         block",
                        blocks.join(", ")
                    )));
                }
            }
        };
        session.undelete(carved.block)?;
        let trust = match carved.evidence {
            ade_core::carve::Evidence::SelfEvident => "every data block names it and checksums",
            _ if carved.kind == ade_core::layers::filesystem::entry::EntryKind::Directory => {
                "a directory, empty"
            }
            _ => "its contents are unconfirmed: FFS data blocks carry nothing to check them by",
        };
        Ok(format!(
            "put back {} (block {}) — {trust}",
            carved.name, carved.block
        ))
    })
}

/// `ade repair`: rebuild the bitmap and refile misplaced entries, saving to
/// `output` only when something changed. Exits 1 when something that needed
/// repair was left, as `check` does for a fault.
fn repair(image: &Path, free_orphans: bool, output: Dest<'_>) -> ExitCode {
    let Dest { output, partition } = output;
    let Some(output) = output else {
        eprintln!(
            "ade: --output=<new image> is required; ADE never writes into the image it \
             opened (D-018)"
        );
        return ExitCode::from(EXIT_USAGE);
    };
    let mut session = match open_for_editing(image, partition) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let done = match session.repair(free_orphans) {
        Ok(done) => done,
        Err(e) => return edit_failed(&image.display().to_string(), &e),
    };
    let mut lines = done.lines();
    if done.orphans_kept > 0 && !free_orphans {
        lines.push(format!(
            "left {} marked in use that nothing reaches (--free-orphans frees them)",
            if done.orphans_kept == 1 {
                "1 block".to_owned()
            } else {
                format!("{} blocks", done.orphans_kept)
            }
        ));
    }
    if done.is_empty() {
        lines.push("  nothing saved".to_owned());
    } else {
        if let Err(e) = session.save_as(output) {
            return edit_failed(&output.display().to_string(), &e);
        }
        lines.push(format!("  saved to {}", output.display()));
    }
    emit_lines(&mut std::io::stdout().lock(), &lines);
    ExitCode::from(if done.declined.is_empty() {
        EXIT_CLEAN
    } else {
        EXIT_FAULTS
    })
}

/// `ade mv`: move an entry into another directory, keeping its name.
fn move_entry(image: &Path, path: &str, folder: &str, output: Dest<'_>) -> ExitCode {
    edit_and_save(image, output, |session| {
        let block = session.entry(path)?;
        let to = session.directory(folder)?;
        session.move_entry(block, to)?;
        let folder = folder.trim_matches('/');
        Ok(format!(
            "moved {} into {}",
            path.trim_end_matches('/'),
            if folder.is_empty() {
                "the root"
            } else {
                folder
            }
        ))
    })
}

/// `ade format`: a quick format in place, keeping the name unless given one.
fn format_in_place(
    image: &Path,
    name: Option<&str>,
    kind: Option<&str>,
    output: Dest<'_>,
) -> ExitCode {
    let amiga = match name.map(ade_core::edit::amiga_name).transpose() {
        Ok(a) => a,
        Err(c) => {
            eprintln!("ade: {c:?} has no Latin-1 byte, so it cannot be in an Amiga name");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    // --type reformats with another filesystem; on a partitioned disk the
    // table entry changes with the bootblock (F-038).
    let filesystem = match kind.map(|k| (k, ade_core::create::dostype(k))) {
        None => None,
        Some((_, Some(d))) => Some(d),
        Some((k, None)) => {
            eprintln!(
                "ade: {}",
                ade_core::create::CreateError::UnknownType(k.to_owned())
            );
            return ExitCode::from(EXIT_USAGE);
        }
    };
    edit_and_save(image, output, |session| {
        let readable = session.has_volume();
        session.format_as(amiga.as_deref(), filesystem)?;
        Ok(if readable {
            "formatted: an empty volume; the old blocks are free and left as they were, so \
            `ade carve` can still find what was on it"
                .to_owned()
        } else {
            // What was there was nothing ADE could read: carving will not
            // find it either (IMP-032).
            "formatted: an AmigaDOS volume where ADE could read none; what was there is in \
            its free blocks, which ADE cannot read either"
                .to_owned()
        })
    })
}

/// `ade wipe`: zero file slack, and with `--free` every free block.
fn wipe(
    image: &Path,
    slack: bool,
    free: bool,
    overwrite_free_data: bool,
    output: Dest<'_>,
) -> ExitCode {
    if !slack && !free {
        eprintln!("ade: wipe needs --slack, --free or both, to say what to zero");
        return ExitCode::from(EXIT_USAGE);
    }
    edit_and_save(image, output, |session| {
        if overwrite_free_data {
            session.allow_overwriting_free_data();
        }
        Ok(session.wipe(slack, free)?.lines().join("\n"))
    })
}

/// `ade rename`: give an entry a new name in the directory it is in.
fn rename(image: &Path, path: &str, name: &str, output: Dest<'_>) -> ExitCode {
    let Ok(amiga) = ade_core::edit::amiga_name(name) else {
        eprintln!("ade: {name:?}: an Amiga name is Latin-1, and this has a character outside it");
        return ExitCode::from(EXIT_USAGE);
    };
    edit_and_save(image, output, |session| {
        let block = session.entry(path)?;
        session.rename(block, &amiga)?;
        Ok(format!("renamed {} to {name}", path.trim_end_matches('/')))
    })
}

/// `ade mkdir`: make one directory, whose parent must already exist.
fn make_dir(image: &Path, path: &str, overwrite_free_data: bool, output: Dest<'_>) -> ExitCode {
    let (parent, name) = split_last(path);
    let Ok(amiga) = ade_core::edit::amiga_name(name) else {
        eprintln!("ade: {name:?}: an Amiga name is Latin-1, and this has a character outside it");
        return ExitCode::from(EXIT_USAGE);
    };
    edit_and_save(image, output, |session| {
        if overwrite_free_data {
            session.allow_overwriting_free_data();
        }
        let dir = session.directory(parent)?;
        let block = session.make_dir(dir, &amiga)?;
        Ok(format!(
            "made directory {} (block {block})",
            path.trim_end_matches('/')
        ))
    })
}

/// `ade link`: make a hard link at `path` to the file or directory at
/// `target`, as AmigaDOS's `MakeLink … HARD` does.
fn make_link(
    image: &Path,
    target: &str,
    path: &str,
    overwrite_free_data: bool,
    output: Dest<'_>,
) -> ExitCode {
    let (parent, name) = split_last(path);
    let Ok(amiga) = ade_core::edit::amiga_name(name) else {
        eprintln!("ade: {name:?}: an Amiga name is Latin-1, and this has a character outside it");
        return ExitCode::from(EXIT_USAGE);
    };
    edit_and_save(image, output, |session| {
        if overwrite_free_data {
            session.allow_overwriting_free_data();
        }
        let object = session.entry(target)?;
        let dir = session.directory(parent)?;
        let block = session.make_link(object, dir, &amiga)?;
        Ok(format!(
            "linked {} to {} (block {block})",
            path.trim_end_matches('/'),
            target.trim_end_matches('/')
        ))
    })
}

/// `ade put`: add a host file to the disk.
///
/// `dest` is where it goes: an existing directory to put it in under its own
/// name, or a path whose last component is the name to give it. Absent, it
/// goes in the root under its own name.
fn put(
    image: &Path,
    file: &Path,
    dest: Option<&str>,
    overwrite_free_data: bool,
    output: Dest<'_>,
) -> ExitCode {
    let data = match std::fs::read(file) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ade: {}: {e}", file.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let host_name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    edit_and_save(image, output, |session| {
        if overwrite_free_data {
            session.allow_overwriting_free_data();
        }
        let dest = dest.unwrap_or("");
        // An existing directory takes the file under its own name; otherwise
        // the last component is the new name.
        let (dir, name) = if let Ok(dir) = session.directory(dest) {
            (dir, host_name.as_str())
        } else {
            let (parent, name) = split_last(dest);
            (session.directory(parent)?, name)
        };
        let amiga = ade_core::edit::amiga_name(name).map_err(|c| {
            ade_core::edit::EditError::NotEditable(format!(
                "{name:?}: {c:?} has no Latin-1 byte, so it cannot be in an Amiga name"
            ))
        })?;
        let block = session.add_file(dir, &amiga, &data)?;
        Ok(format!(
            "added {name} ({} bytes, block {block})",
            data.len()
        ))
    })
}

/// `ade disasm`: a program's code, or the bootblock's (F-032).
///
/// Only an AmigaDOS executable is disassembled unless `--raw` says otherwise,
/// because decoding anything else from its first byte is a guess — and the
/// listing says so when asked for one.
fn disasm(args: &Args) -> ExitCode {
    use ade_core::disasm::{self, Mode};
    let path = Path::new(args.positional.first().map_or("", String::as_str));
    let inner = args.positional.get(1).map(String::as_str);
    let (raw, format, partition) = (args.raw, args.format, args.partition.as_deref());
    // Refused rather than ignored (BUG-007).
    if format == Format::Json {
        eprintln!("ade: disasm has no JSON output; it reports in text only");
        return ExitCode::from(EXIT_USAGE);
    }
    // A view follows the code from where it starts, which a guess at where
    // code is cannot give it.
    if raw && args.view.is_some() {
        eprintln!("ade: --raw lists bytes as a guess; the other views need a program or boot code");
        return ExitCode::from(EXIT_USAGE);
    }
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let listing = match inner {
        None => match args.view {
            Some(view) => disasm::bootblock_view(&image, view),
            None => disasm::bootblock(&image).map(|l| listing_lines(&l)),
        },
        Some(inner) => {
            let window = match select_partition(&image, partition) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("ade: {}: {e}", path.display());
                    return ExitCode::from(EXIT_NO_VOLUME);
                }
            };
            let mounted = match &window {
                Some(w) => Volume::mount(w),
                None => image.volume(),
            };
            let volume = match mounted {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("ade: {}: {e}", path.display());
                    return ExitCode::from(EXIT_NO_VOLUME);
                }
            };
            let bytes = match lookup(&volume, inner).and_then(|e| volume.read_file(&e)) {
                Ok(d) => d.into_bytes(),
                Err(e) => {
                    eprintln!("ade: {inner}: {e}");
                    return ExitCode::from(EXIT_FAULTS);
                }
            };
            match args.view {
                Some(view) => disasm::file_view(&bytes, view),
                None => disasm::file(&bytes, if raw { Mode::Raw } else { Mode::Auto })
                    .map(|l| listing_lines(&l)),
            }
        }
    };
    match listing {
        Ok(lines) => {
            emit_lines(&mut std::io::stdout().lock(), &lines);
            ExitCode::from(EXIT_CLEAN)
        }
        Err(e) => {
            eprintln!("ade: {e}");
            if inner.is_some() && !raw && args.view.is_none() {
                eprintln!("ade: --raw decodes it anyway, from its first byte");
            }
            ExitCode::from(EXIT_FAULTS)
        }
    }
}

/// A listing's lines, each with its explanation.
fn listing_lines(l: &ade_core::disasm::Listing) -> Vec<String> {
    l.lines
        .iter()
        .map(ade_core::disasm::Line::with_comment)
        .collect()
}

/// `ade annotate`: name a place in a program, or comment on it (D-022).
///
/// The notes are the user's, kept per program in the projects folder, never
/// in the image. An empty `--name=` or `--comment=` clears it.
fn annotate(args: &Args) -> ExitCode {
    use ade_core::project::{self, Change};
    // Refused rather than ignored (BUG-007).
    if args.format == Format::Json {
        eprintln!("ade: annotate has no JSON output; it reports in text only");
        return ExitCode::from(EXIT_USAGE);
    }
    let path = Path::new(args.positional.first().map_or("", String::as_str));
    let (inner, place) = match args.positional.as_slice() {
        [_, place] => (None, place.as_str()),
        [_, inner, place] => (Some(inner.as_str()), place.as_str()),
        _ => return ExitCode::from(EXIT_USAGE),
    };
    let change = match (&args.volume_name, &args.comment) {
        (Some(n), None) => Change::Name((!n.is_empty()).then_some(n.as_str())),
        (None, Some(c)) => Change::Comment((!c.is_empty()).then_some(c.as_str())),
        _ => {
            eprintln!("ade: annotate takes one of --name= and --comment=");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let (program, boot) = match inner {
        None => (image.read_range(0, 1024), true),
        Some(inner) => {
            let window = match select_partition(&image, args.partition.as_deref()) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("ade: {}: {e}", path.display());
                    return ExitCode::from(EXIT_NO_VOLUME);
                }
            };
            let mounted = match &window {
                Some(w) => Volume::mount(w),
                None => image.volume(),
            };
            let volume = match mounted {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("ade: {}: {e}", path.display());
                    return ExitCode::from(EXIT_NO_VOLUME);
                }
            };
            match lookup(&volume, inner).and_then(|e| volume.read_file(&e)) {
                Ok(d) => (d.into_bytes(), false),
                Err(e) => {
                    eprintln!("ade: {inner}: {e}");
                    return ExitCode::from(EXIT_FAULTS);
                }
            }
        }
    };
    // A place by its label, or by the name it has been given.
    let (notes, _) = project::load(&program);
    let found = ade_object_place(place).or_else(|| {
        notes
            .names
            .iter()
            .find(|(_, n)| n.as_str() == place)
            .map(|(p, _)| *p)
    });
    let Some(found) = found else {
        eprintln!("ade: {place}: not a place like h0_0042, nor a name given to one");
        return ExitCode::from(EXIT_USAGE);
    };
    match project::change(&program, boot, found, change) {
        Ok(file) => {
            println!("{}", file.display());
            ExitCode::from(EXIT_CLEAN)
        }
        Err(why) => {
            eprintln!("ade: {why}");
            ExitCode::from(EXIT_FAULTS)
        }
    }
}

/// A place written as the export labels it.
fn ade_object_place(text: &str) -> Option<ade_core::disasm::Place> {
    ade_core::layers::object::annotations::parse_place(text)
}

/// `ade decode`: what a file says, in words (F-033).
fn decode(args: &Args) -> ExitCode {
    let path = Path::new(args.positional.first().map_or("", String::as_str));
    let inner = args.positional.get(1).map_or("", String::as_str);
    // Refused rather than ignored (BUG-007), as `disasm` does.
    if args.format == Format::Json {
        eprintln!("ade: decode has no JSON output; it reports in text only");
        return ExitCode::from(EXIT_USAGE);
    }
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let window = match select_partition(&image, args.partition.as_deref()) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };
    let mounted = match &window {
        Some(w) => Volume::mount(w),
        None => image.volume(),
    };
    let volume = match mounted {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };
    let found = lookup(&volume, inner)
        .and_then(|e| volume.read_file(&e).map(|data| (e.name.clone(), data)));
    let (name, bytes) = match found {
        Ok((name, data)) => (name, data.into_bytes()),
        Err(e) => {
            eprintln!("ade: {inner}: {e}");
            return ExitCode::from(EXIT_FAULTS);
        }
    };
    match ade_core::decode::file(&name, &bytes) {
        Ok(decoded) => {
            emit_lines(&mut std::io::stdout().lock(), &decoded.lines());
            ExitCode::from(EXIT_CLEAN)
        }
        Err(e) => {
            eprintln!("ade: {inner}: {e}");
            ExitCode::from(EXIT_FAULTS)
        }
    }
}

/// Load the dataset a caller configured, if any (F-013).
///
/// `None` when nothing is configured — the ordinary case, and not an error.
/// A configured directory that cannot be read *is* reported, because someone
/// who set `ADE_DATFILES` meant it.
fn configured_catalogue(explicit: Option<&Path>) -> Option<ade_core::layers::catalogue::Catalogue> {
    let dir = ade_core::datfiles_location(explicit)?;
    match ade_core::layers::catalogue::Catalogue::load_dir(&dir) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("ade: {}: {e}", dir.display());
            None
        }
    }
}

fn info(path: &Path, format: Format, datfiles: Option<&Path>) -> ExitCode {
    // Identification on open: the dataset is consulted when one is configured
    // and costs nothing when it is not (F-013).
    let catalogue = configured_catalogue(datfiles);
    let opened = Input::open(path).and_then(|input| {
        let mut inspection = input.inspect();
        if let Some(catalogue) = &catalogue {
            inspection.identified = input.names(catalogue)?;
        }
        Ok(inspection)
    });
    let inspection = match opened {
        Ok(inspection) => inspection,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let mut out = std::io::stdout().lock();
    match format {
        Format::Json => {
            emit_json(&mut out, inspection.to_json());
        }
        Format::Text => report_text(&mut out, path, &inspection),
    }
    let _ = out.flush();

    ExitCode::from(
        if inspection.volume.is_none() && inspection.partitions.is_empty() {
            EXIT_NO_VOLUME
        } else if inspection.faults().is_empty() {
            EXIT_CLEAN
        } else {
            EXIT_FAULTS
        },
    )
}

/// The human rendering.
///
/// Faults come from the engine, so the two output formats cannot drift apart
/// about what is wrong with an image.
/// The device sections of the text report: the Rigid Disk Block, and the
/// partition table it points at.
///
/// Neither appears for a floppy, which is most images — a disk having no
/// partition table is not a fault worth a line.
/// The track-table section: what a raw-track container holds, and how much
/// of it is ordinary.
///
/// A mix of kinds is the signature of copy protection rather than a defect —
/// the raw tracks are what a plain ADF could not have carried.
fn track_lines(lines: &mut Vec<String>, i: &Inspection) {
    if let Some(f) = &i.flux {
        // How the capture was made, before what it holds. These describe the
        // *file* rather than the disk: two captures of one disk can differ in
        // every line here and still hold the same sectors.
        lines.push("  capture".to_owned());
        lines.push(format!(
            "    revolutions {} per track, {} RPM, {} ns resolution",
            f.revolutions, f.rpm, f.tick_ns
        ));
        let mut how = Vec::new();
        how.push(if f.index_aligned {
            "starts at the index pulse"
        } else {
            "starts at an arbitrary point"
        });
        if f.normalised {
            // The one line here a preservationist should read twice.
            how.push("timings normalised, not as captured");
        }
        if f.foreign_creator {
            how.push("written by other hardware, not a SuperCard Pro");
        }
        lines.push(format!("    flux        {}", how.join("; ")));
    }

    if let Some(t) = &i.tracks {
        // A mix of kinds is the signature of copy protection, not a defect:
        // the raw tracks are what a plain ADF could not have carried.
        lines.push(format!("  tracks      {} declared", t.declared));
        lines.push(format!(
            "    sectors     {} ordinary AmigaDOS tracks",
            t.sectors
        ));
        lines.push(format!("    raw MFM     {} tracks", t.raw_mfm));
        if t.empty > 0 {
            lines.push(format!(
                "    empty       {} tracks (unformatted or not captured)",
                t.empty
            ));
        }
        if t.raw_mfm > 0 {
            lines.push(format!(
                "    decoded     {} of {} raw tracks are ordinary, {} sound sectors",
                t.standard_tracks, t.raw_mfm, t.sound_sectors
            ));
            if t.illegally_encoded_sectors > 0 {
                lines.push(format!(
                    "    encoding    {} sectors are not legal MFM",
                    t.illegally_encoded_sectors
                ));
            }
            if t.stray_syncs > 0 {
                // Not a fault: a sync mark with nothing behind it is how a
                // custom loader finds its own data.
                lines.push(format!(
                    "    protection  {} sync marks lead to no sector",
                    t.stray_syncs
                ));
            }
        }
        if t.present < t.declared {
            lines.push(format!(
                "    present     {} of {} — the file does not reach the rest",
                t.present, t.declared
            ));
        }
        for fault in t.faults.iter().take(4) {
            lines.push(format!("    ! {fault}"));
        }
    }
}

/// One partition's lines of the text report.
fn partition_lines(lines: &mut Vec<String>, p: &ade_core::inspect::PartitionInfo) {
    lines.push(format!(
        "    {:<8} cylinders {}..{}, block {} + {} x {} bytes",
        p.name,
        p.low_cylinder,
        p.high_cylinder,
        p.first_block,
        own_blocks(p),
        p.block_size
    ));
    lines.push(format!(
        "             dostype {:#010x}{}{}",
        p.dostype,
        if p.bootable { ", bootable" } else { "" },
        if p.checksum_valid {
            ""
        } else {
            ", PART checksum INVALID"
        }
    ));
    match (&p.volume_name, &p.mount_error) {
        (Some(name), _) => lines.push(format!("             volume {name:?}")),
        (None, Some(why)) => lines.push(format!("             does not mount — {why}")),
        (None, None) => {}
    }
}

/// A partition's own blocks, to print beside its own block size: `blocks`
/// counts the device's 512-byte ones (BUG-036).
fn own_blocks(p: &ade_core::inspect::PartitionInfo) -> u64 {
    p.blocks
        .saturating_mul(512)
        .checked_div(u64::from(p.block_size))
        .unwrap_or(p.blocks)
}

fn device_lines(lines: &mut Vec<String>, i: &Inspection) {
    track_lines(lines, i);

    if let Some(a) = &i.assembly {
        // Said before the volume, not after: anyone reading the listing below
        // needs to know it is a reconstruction with holes in it.
        lines.push("  assembled".to_owned());
        lines.push(format!(
            "    recovered   {} of {} sectors ({}% of a disk)",
            a.sectors_placed,
            a.sectors_total,
            a.percent_complete()
        ));
        lines.push(format!(
            "    from        {} sector tracks, {} decoded from raw MFM",
            a.from_sector_tracks, a.from_raw_tracks
        ));
        // Only when something is actually missing: a complete reconstruction
        // is the disk, and warning about holes it does not have is noise.
        if a.sectors_placed < a.sectors_total {
            lines.push("    note        the volume below is reconstructed; missing".to_owned());
            lines.push("                sectors read as zeros".to_owned());
        }
    }

    if let Some(d) = &i.description {
        // The disk's own words about itself, usually ASCII art from whoever
        // released it. Indented rather than quoted, because the layout is the
        // content.
        lines.push(format!(
            "  description {} ({} bytes)",
            d.file, d.declared_size
        ));
        for line in d.text.lines() {
            lines.push(format!("    | {}", line.trim_end()));
        }
        if d.truncated {
            lines.push("    | ... (truncated)".to_owned());
        }
    }

    if !i.identified.is_empty() {
        // What a dataset calls this disk, which is frequently the only place
        // its real name survives: the file may have been renamed by anyone.
        lines.push("  identified".to_owned());
        for name in &i.identified {
            lines.push(format!("    {name}"));
        }
        if i.identified.len() > 1 {
            lines.push(format!(
                "    ({} names for identical content — every one of them correct)",
                i.identified.len()
            ));
        }
    }

    if !i.boot_text.is_empty() {
        // Shown as found, not interpreted. Some of it is a publisher banner,
        // some a copy-protection notice, some a virus killer's menu — telling
        // them apart is a reader's job, not a scanner's (D-014).
        lines.push("  boot text".to_owned());
        for t in &i.boot_text {
            lines.push(format!("    {:>4}  {:?}", t.offset, t.text));
        }
    }

    if let Some(r) = &i.rdb {
        lines.push("  rigid disk block".to_owned());
        lines.push(format!("    at          block {}", r.block));
        lines.push(format!(
            "    checksum    {}",
            if r.checksum_valid { "valid" } else { "INVALID" }
        ));
        lines.push(format!(
            "    drive       {} cylinders x {} heads x {} sectors x {} bytes",
            r.cylinders, r.heads, r.sectors, r.block_size
        ));
        lines.push(format!("    reserved    up to block {}", r.high_rdsk_block));
        let drive = [r.vendor.as_str(), r.product.as_str(), r.revision.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !drive.is_empty() {
            lines.push(format!("    identity    {drive:?}"));
        }
    }

    if !i.partitions.is_empty() {
        lines.push(format!("  partitions  {}", i.partitions.len()));
        for p in &i.partitions {
            partition_lines(lines, p);
        }
    }
    for f in &i.partition_faults {
        lines.push(format!("    ! partition table: {f}"));
    }
}

/// The bootblock section of the text report.
///
/// Absent on a device, whose block 0 is a Rigid Disk Block rather than a
/// bootblock — parsing one there produces a confident report about nothing.
fn bootblock_lines(lines: &mut Vec<String>, i: &Inspection) {
    if let Some(bb) = &i.bootblock {
        lines.push("  bootblock".to_owned());
        match &bb.dostype {
            Ok(d) => lines.push(format!("    dostype     {d}")),
            Err(e) => lines.push(format!("    dostype     none — {e}")),
        }
        if bb.checksum_valid {
            lines.push("    checksum    valid".to_owned());
        } else {
            lines.push(format!(
                "    checksum    invalid (stored {:#010x}) — normal for a non-bootable disk",
                bb.stored_checksum
            ));
        }
        lines.push(format!(
            "    boot code   {}",
            if bb.has_boot_code {
                "present (never executed)"
            } else {
                "none"
            }
        ));
        if !bb.is_dos() {
            lines.push(format!(
                "    prefix      {:?} — not DOS",
                bb.prefix_display()
            ));
        }
    } else if !i.detection.kind.has_bootblock() {
        // Not a defect: this container does not begin with one.
        lines.push(format!(
            "  bootblock   none — {} has no bootblock at block 0",
            i.detection.kind
        ));
    } else if i.rdb.is_none() {
        lines.push("  bootblock   absent — image too short".to_owned());
    }
}

fn report_text(out: &mut impl Write, path: &Path, i: &Inspection) {
    let mut lines: Vec<String> = vec![
        format!("{}", path.display()),
        format!("  container   {}", i.detection.kind),
        format!("  size        {} bytes", i.size),
    ];
    if let Some(g) = i.geometry {
        if i.rdb.is_some() {
            // A device is addressed linearly; the drive's own cylinder geometry
            // is reported below, where it belongs, since only the partition
            // extents are expressed in it.
            lines.push(format!(
                "  addressing  {} blocks x {} bytes, linear",
                g.total_blocks(),
                g.block_size()
            ));
        } else {
            lines.push(format!(
                "  geometry    {} cylinders x {} heads x {} sectors x {} bytes = {} blocks",
                g.cylinders(),
                g.heads(),
                g.sectors(),
                g.block_size(),
                g.total_blocks()
            ));
        }
    }
    if let Some(c) = &i.compression {
        match (c.decompressed_size, &c.error) {
            (Some(n), _) => lines.push(format!(
                "  compressed  {}, {} bytes on disk -> {n} bytes",
                c.kind, c.compressed_size
            )),
            (None, Some(why)) => lines.push(format!(
                "  compressed  {} — could not be decompressed: {why}",
                c.kind
            )),
            (None, None) => {}
        }
    }
    lines.push("  evidence".to_owned());
    for e in &i.detection.evidence {
        lines.push(format!("    - {e}"));
    }

    bootblock_lines(&mut lines, i);

    device_lines(&mut lines, i);

    if let Some(v) = &i.volume {
        let r = &v.rootblock;
        lines.push("  volume".to_owned());
        lines.push(format!("    name        {:?}", r.name_lossy()));
        lines.push(format!(
            "    rootblock   block {} (computed)",
            v.rootblock_at
        ));
        lines.push(format!(
            "    checksum    {}",
            if r.checksum_valid { "valid" } else { "INVALID" }
        ));
        lines.push(format!(
            "    bitmap      {}",
            if r.bitmap_flag_valid() {
                "flagged valid"
            } else {
                "flagged INVALID"
            }
        ));
        lines.push(format!("    created     {}", r.created));
        lines.push(format!("    modified    {}", r.volume_altered));
    } else if i.partitions.is_empty() {
        lines.push("  volume      none".to_owned());
        if let Some(why) = &i.volume_absent {
            lines.push(format!("              {why}"));
        }
    } else {
        // A partitioned device holds no volume of its own, by design.
        lines.push("  volume      none — the volumes are in the partitions".to_owned());
    }

    let faults = i.faults();
    if faults.is_empty() {
        lines.push("  faults      none".to_owned());
    } else {
        lines.push("  faults".to_owned());
        for f in &faults {
            lines.push(format!("    ! [{}] {f}", f.code));
        }
    }

    for line in &lines {
        if !emit(out, line) {
            return;
        }
    }
}

/// List a directory.
///
/// Faults found while walking are reported but do not stop the listing — a
/// directory with one broken hash chain still has usable entries in its other
/// slots.
/// SHA-1 of one entry's contents, when hashing was asked for.
///
/// Hashing a listing means reading every file in it, which is a full
/// extraction wearing a listing's clothes — so only when asked, and only for
/// files: a directory has no contents to hash, and a hash of nothing would be
/// a real-looking value for a question nobody put (VOCABULARY.md).
fn file_digest(
    volume: &ade_core::layers::filesystem::volume::Volume<'_>,
    entry: &ade_core::layers::filesystem::entry::Entry,
    hash: bool,
) -> Option<String> {
    if !hash || !entry.kind.is_file() {
        return None;
    }
    let contents = volume.read_file(entry).ok()?;
    Some(ade_core::layers::catalogue::sha1::hex(
        &ade_core::layers::catalogue::sha1::sha1(&contents.into_bytes()),
    ))
}

/// The listing as JSON Lines, one document per entry.
fn list_json(
    out: &mut impl Write,
    volume: &ade_core::layers::filesystem::volume::Volume<'_>,
    entries: &[ade_core::layers::filesystem::entry::Entry],
    hash: bool,
) {
    for e in entries {
        let digest = file_digest(volume, e, hash);
        let json = ade_core::entry_to_json_hashed(e, &volume.path_components(e), digest.as_deref());
        if !emit_json(out, json) {
            break;
        }
    }
}

/// The text listing's entry lines. Returns `false` when stdout went away
/// partway, so nothing more is written.
fn list_text(
    out: &mut impl Write,
    volume: &Volume<'_>,
    entries: &[ade_core::layers::filesystem::entry::Entry],
) -> bool {
    for e in entries {
        let size = if e.kind.is_file() {
            format!("{:>9}", e.byte_size)
        } else {
            format!("{:>9}", e.kind.to_string())
        };
        let mut line = format!(
            "{size}  {}  {}  {}",
            e.protection.to_amigados_string(),
            e.altered,
            e.name_lossy()
        );
        if e.kind.is_link() {
            use std::fmt::Write as _;
            match volume.resolve(e) {
                Ok(t) => {
                    let _ = write!(line, "  -> {}", t.name_lossy());
                }
                Err(err) => {
                    let _ = write!(line, "  -> BROKEN ({err})");
                }
            }
        }
        if !e.comment.is_empty() {
            use std::fmt::Write as _;
            let _ = write!(line, "   ; {}", e.comment_lossy());
        }
        if e.kind == ade_core::layers::filesystem::entry::EntryKind::Root {
            // Kept, because it is on the disk; said, because a disk
            // listing itself looks like an accident (IMP-015).
            line.push_str("   <- this volume itself, listed in a hash table");
        }
        if !emit(out, &line) {
            return false;
        }
    }
    true
}

/// Open an image to be read, leaving a large one in its file (IMP-029).
fn open_image(path: &Path) -> Result<Image, ade_core::InspectionError> {
    Input::open(path)?.into_image()
}

/// [`open_image`] for one partition of it to be searched, with the exit code
/// a failure earns.
fn open_for_search(path: &Path) -> Result<Image, (String, u8)> {
    open_image(path).map_err(|e| {
        let code = match &e {
            ade_core::InspectionError::Io(_) => EXIT_UNREADABLE,
            ade_core::InspectionError::Geometry(_) => EXIT_USAGE,
        };
        (e.to_string(), code)
    })
}

/// What the disk at `path` is, from its health report: asked only when a
/// listing has nothing to show, since the report walks the whole disk.
fn kind_of(path: &Path) -> Option<ade_core::DiskKind> {
    Input::open(path).ok().map(|input| input.examine(None).kind)
}

fn list(
    path: &Path,
    dir: Option<&str>,
    format: Format,
    partition: Option<&str>,
    hash: bool,
) -> ExitCode {
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let window = match select_partition(&image, partition) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };
    let mounted = match &window {
        Some(w) => Volume::mount(w),
        None => image.volume(),
    };
    let volume = match mounted {
        Ok(v) => v,
        Err(e) => {
            // "No rootblock" is true of a quarter of real disks and explains
            // none of them; what the disk is does.
            match kind_of(path) {
                Some(kind) => eprintln!("ade: {}: {e} — {}", path.display(), kind.summary()),
                None => eprintln!("ade: {}: {e}", path.display()),
            }
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };

    let start = match dir {
        Some(p) => match volume.lookup(p) {
            Ok(e) if e.kind.is_directory() => e.block,
            Ok(e) => {
                eprintln!("ade: {}: not a directory", e.name_lossy());
                return ExitCode::from(EXIT_FAULTS);
            }
            Err(e) => {
                eprintln!("ade: {e}");
                return ExitCode::from(EXIT_FAULTS);
            }
        },
        None => volume.root(),
    };

    let listing = match volume.list(start) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ade: {e}");
            return ExitCode::from(EXIT_FAULTS);
        }
    };
    let clean = listing.is_clean();
    let mut entries = listing.entries;
    entries.sort_by_key(|e| e.name_lossy().to_lowercase());

    let mut out = std::io::stdout().lock();
    match format {
        Format::Json => list_json(&mut out, &volume, &entries, hash),
        Format::Text => {
            if list_text(&mut out, &volume, &entries) {
                match (entries.is_empty() && dir.is_none() && window.is_none())
                    .then(|| kind_of(path))
                    .flatten()
                {
                    Some(kind) if !kind.has_files() => {
                        emit(&mut out, &format!("0 entries — {}", kind.summary()));
                    }
                    _ => {
                        emit(&mut out, &format!("{} entries", entries.len()));
                    }
                }
            }
        }
    }
    let _ = out.flush();

    // Cycles go to stderr, so they never contaminate JSON on stdout. They are
    // the AV-001 case: on a real disk they mean either a hard link to a
    // directory, or corruption.
    for c in listing.cycles.iter().chain(&listing.faults) {
        eprintln!("  ! {c}");
    }
    for m in &listing.merges {
        eprintln!("  ! two hash chains merge at block {m}");
    }
    ExitCode::from(if clean { EXIT_CLEAN } else { EXIT_FAULTS })
}

/// Resolve a path for a command that reads the file, saying on stderr when
/// part of it was found only by walking a directory (BUG-013).
///
/// A name AmigaDOS cannot open — every copy filed under a wrong hash slot —
/// is still reachable here, because a forensic tool should reach what `ls`
/// lists; but the file is not one an Amiga would have opened by that name,
/// and the person reading it should know.
fn lookup(
    volume: &Volume<'_>,
    path: &str,
) -> Result<ade_core::layers::filesystem::entry::Entry, ade_core::layers::filesystem::volume::FsError>
{
    let found = volume.lookup_traced(path)?;
    for name in &found.walked {
        eprintln!(
            "ade: {path}: found {name} by walking its directory; AmigaDOS cannot open it by \
             name, because it is filed under the wrong hash slot"
        );
    }
    Ok(found.entry)
}

/// Write a file that must not exist yet (IMP-010).
///
/// `create_new`, not a check and then a write: the check leaves a window in
/// which something else can create the file, and the write would then
/// replace it — the one thing every command that writes a file promises not
/// to do. Prints the refusal itself, so every caller says it the same way.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), ExitCode> {
    use std::io::Write as _;
    let file = std::fs::File::create_new(path).and_then(|mut f| {
        f.write_all(bytes)?;
        f.flush()
    });
    match file {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            eprintln!(
                "ade: {}: already exists, refusing to overwrite",
                path.display()
            );
            Err(ExitCode::from(EXIT_USAGE))
        }
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            // A half-written file would be trusted; it is removed.
            let _ = std::fs::remove_file(path);
            Err(ExitCode::from(EXIT_UNREADABLE))
        }
    }
}

/// Extract one file to disk, or to stdout when no destination is given.
///
/// Never over an existing file (IMP-010): every command that writes a file
/// refuses one that is there, and this was the last that did not. Writing to
/// stdout is the way to put it somewhere the shell decides.
fn extract(args: &Args) -> ExitCode {
    let p = |n: usize| args.positional.get(n).map_or("", String::as_str);
    let path = Path::new(p(0));
    let inner = p(1);
    // `-` is standard output, as no destination is, and never a file called
    // `-` (IMP-021).
    let dest = args
        .positional
        .get(2)
        .filter(|d| d.as_str() != "-")
        .map(PathBuf::from);
    let partition = args.partition.as_deref();
    // The file's bytes go to stdout when there is no destination, so there is
    // nowhere for a JSON report to go: refused, not ignored (BUG-012).
    if args.format == Format::Json && dest.is_none() {
        eprintln!(
            "ade: extract writes the file to stdout without a destination; give one for a \
             JSON report"
        );
        return ExitCode::from(EXIT_USAGE);
    }
    // Refused before anything is read, so the answer does not wait on a
    // large file; `write_new` still guards the write itself.
    if let Some(out) = dest.as_ref().filter(|d| d.exists()) {
        eprintln!(
            "ade: {}: already exists, refusing to overwrite",
            out.display()
        );
        return ExitCode::from(EXIT_USAGE);
    }
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let window = match select_partition(&image, partition) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };
    let mounted = match &window {
        Some(w) => Volume::mount(w),
        None => image.volume(),
    };
    let volume = match mounted {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };
    let entry = match lookup(&volume, inner) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ade: {e}");
            return ExitCode::from(EXIT_FAULTS);
        }
    };
    let data = match volume.read_file(&entry) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ade: {inner}: {e}");
            return ExitCode::from(EXIT_FAULTS);
        }
    };
    if !data.is_full_length() {
        eprintln!(
            "ade: {inner}: recovered {} of {} declared bytes — {} short",
            data.bytes.len(),
            data.declared_size,
            data.short_by
        );
    }
    // Structural faults are reported even when the byte count came out right:
    // a file can be exactly its declared length and still have stopped being a
    // file part-way through (IMP-002).
    for fault in &data.faults {
        eprintln!("ade: {inner}: {fault}");
    }
    let incomplete = !data.is_complete();
    let report = dest
        .as_ref()
        .filter(|_| args.format == Format::Json)
        .map(|out| ade_core::unpack::extracted_json(inner, out, &data));
    let data = data.into_bytes();

    if let Some(out) = dest {
        if let Err(code) = write_new(&out, &data) {
            return code;
        }
        match report {
            Some(json) => {
                let mut stdout = std::io::stdout().lock();
                emit_json(&mut stdout, json);
                let _ = stdout.flush();
            }
            None => eprintln!("{} bytes -> {}", data.len(), out.display()),
        }
    } else {
        let mut stdout = std::io::stdout().lock();
        // A closed pipe here is ordinary: `ade extract ... | head -c 100`.
        if stdout.write_all(&data).is_err() {
            return ExitCode::from(EXIT_CLEAN);
        }
        let _ = stdout.flush();
    }
    ExitCode::from(if incomplete { EXIT_FAULTS } else { EXIT_CLEAN })
}

/// Report an image's condition (F-010).
fn check(
    path: &Path,
    format: Format,
    partition: Option<&str>,
    datfiles: Option<&Path>,
) -> ExitCode {
    let catalogue = configured_catalogue(datfiles);
    let opened = Input::open(path).and_then(|input| {
        let identified = catalogue
            .as_ref()
            .map_or(Ok(Vec::new()), |c| input.names(c))?;
        Ok((input, identified))
    });
    let (input, identified) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let mut health = input.examine(partition);
    health.inspection.identified = identified;
    let mut out = std::io::stdout().lock();
    match format {
        Format::Json => {
            emit_json(&mut out, health.to_json());
        }
        Format::Text => report_health(&mut out, path, &health),
    }
    let _ = out.flush();

    ExitCode::from(match health.worst() {
        Some(Severity::Error) => EXIT_DATA_AT_RISK,
        Some(Severity::Warning) => EXIT_FAULTS,
        // A device holds no volume at its own rootblock, so what matters is
        // whether anything was examined, not whether the image itself mounted.
        _ if health.examined.is_none() => EXIT_NO_VOLUME,
        _ => EXIT_CLEAN,
    })
}

fn report_health(out: &mut impl Write, path: &Path, h: &Health) {
    let mut lines = vec![
        format!("{}", path.display()),
        format!("  container   {}", h.inspection.detection.kind),
    ];
    // What the disk is, before anything about its volume: on a quarter of
    // real images there is no volume, and this line is the reason.
    if !h.kind.has_files() {
        lines.push(format!("  kind        {}", h.kind.summary()));
    }
    if let Some(name) = h.inspection.identified.first() {
        // The dataset's name, near the top where a person looks first: on a
        // renamed file it is the only place the real title survives.
        lines.push(format!("  identified  {name}"));
    }
    if let Some(e) = &h.examined {
        // On a device this names the partition, so a report cannot be mistaken
        // for one covering the whole disk.
        match &e.partition {
            Some(p) => lines.push(format!(
                "  volume      {:?} on partition {p}  (rootblock {})",
                e.volume, e.rootblock
            )),
            None => lines.push(format!(
                "  volume      {:?}  (rootblock {})",
                e.volume, e.rootblock
            )),
        }
        lines.push(format!(
            "  contents    {} files, {} directories, {} bytes recovered",
            h.files, h.directories, h.bytes_recovered
        ));
    } else {
        lines.push("  volume      none".to_owned());
    }

    if let Some(d) = &h.dircache {
        // Stated even when it finds nothing: "compared and matched" is a
        // different fact from "not checked", and only one of them is reassuring.
        lines.push("  dircache".to_owned());
        lines.push(format!(
            "    cached      {} records in {} blocks across {} directories",
            d.records, d.blocks, d.directories
        ));
        lines.push(format!(
            "    cross-check {}",
            if d.disagreements == 0 {
                "agrees with the directory entries".to_owned()
            } else {
                format!(
                    "{} DISAGREEMENTS with the directory entries",
                    d.disagreements
                )
            }
        ));
    }

    if let Some(b) = &h.bitmap {
        lines.push("  bitmap".to_owned());
        lines.push(format!(
            "    flag        {}",
            if b.flagged_valid {
                "valid"
            } else {
                "CLEAR — may be stale"
            }
        ));
        let percent = (b.marked_used as u64)
            .saturating_mul(100)
            .checked_div(u64::from(b.covered))
            .unwrap_or(0);
        lines.push(format!(
            "    usage       {} blocks marked used, {} reachable, {percent}% full",
            b.marked_used, b.actually_used
        ));
        if b.orphaned > 0 {
            lines.push(format!("    orphaned    {} blocks", b.orphaned));
        }
        if b.referenced_but_free > 0 {
            lines.push(format!(
                "    AT RISK     {} blocks in use but marked free",
                b.referenced_but_free
            ));
        }
    }

    let (info, warning, error) = h.counts();
    if h.findings.is_empty() {
        lines.push("  findings    none".to_owned());
    } else {
        lines.push(format!(
            "  findings    {error} error, {warning} warning, {info} info"
        ));
        for f in &h.findings {
            let mark = match f.severity {
                Severity::Error => "!!",
                Severity::Warning => " !",
                Severity::Info => "  ",
            };
            let at = f
                .block
                .map_or_else(String::new, |b| format!(" [block {b}]"));
            lines.push(format!("    {mark} [{}] {}{at}", f.code, f.message));
        }
    }

    for line in &lines {
        if !emit(out, line) {
            return;
        }
    }
}

/// Resolve `--partition` against a device's partition table.
///
/// `None` means the image is a single volume, so nothing is selected. Naming a
/// partition on an image with no table is an error rather than a silent
/// fallback: the caller asked for something that does not exist.
fn select_partition<'a>(
    image: &'a Image,
    wanted: Option<&str>,
) -> Result<Option<Window<'a>>, String> {
    let (parts, faults) = image.partitions().map_err(|e| e.to_string())?;
    for f in &faults {
        eprintln!("ade: partition table: {f}");
    }
    let Some(wanted) = wanted else {
        // No selection: use the first partition if the device has one, since a
        // partitioned device has no volume of its own.
        if parts.is_empty() {
            return Ok(None);
        }
        let first = parts.first().ok_or("no partitions")?;
        return image
            .partition_window(first)
            .map(Some)
            .map_err(|e| e.to_string());
    };
    if parts.is_empty() {
        return Err(format!("no partition table, so no partition {wanted:?}"));
    }
    let found = parts
        .iter()
        .find(|p| p.name_lossy().eq_ignore_ascii_case(wanted))
        .or_else(|| wanted.parse::<usize>().ok().and_then(|i| parts.get(i)))
        .ok_or_else(|| {
            let names: Vec<String> = parts.iter().map(Partition::name_lossy).collect();
            format!(
                "no partition {wanted:?}; this device has {}",
                names.join(", ")
            )
        })?;
    image
        .partition_window(found)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// Guess the container a path names, from its extension.
///
/// Only used for the **output**, which does not exist yet and so cannot be
/// sniffed. Inputs are always identified by their content — an extension is a
/// claim, and C-008's habit of trusting evidence over labels applies here too.
/// The container a `--convert=` code names.
///
/// Codes rather than extensions, because `.adf` is ambiguous — a plain ADF and
/// an extended one share it — and a bulk conversion has no output filename to
/// take a hint from. These are `Kind::code()`'s own strings (F-015).
fn kind_from_code(code: &str) -> Option<ade_core::layers::container::Kind> {
    use ade_core::layers::container::Kind;
    match code {
        "adf" => Some(Kind::Adf {
            cylinders: 80,
            sectors: 11,
        }),
        "extended-adf" => Some(Kind::ExtendedAdf { tracks: 0 }),
        "hardfile" | "hdf" => Some(Kind::Hardfile),
        _ => None,
    }
}

fn kind_from_extension(path: &Path) -> Option<ade_core::layers::container::Kind> {
    use ade_core::layers::container::Kind;
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "adf" => Some(Kind::Adf {
            cylinders: 80,
            sectors: 11,
        }),
        "hdf" | "hda" => Some(Kind::Hardfile),
        "adz" | "hdz" | "gz" => Some(Kind::Gzip),
        "dms" => Some(Kind::Dms),
        "scp" => Some(Kind::Scp),
        "ipf" => Some(Kind::Ipf),
        _ => None,
    }
}

/// `ade convert --partition=NAME`: a partition out to a hardfile, or a volume
/// into a new partitioned disk, whichever the input is not (F-038).
fn convert_partition(input: &Path, output: &Path, partition: &str, args: &Args) -> ExitCode {
    use ade_core::layers::container::Kind;
    use ade_core::reshape::ReshapeError;
    if args.raw {
        eprintln!("ade: --raw writes floppy tracks and --partition a hard disk; give one");
        return ExitCode::from(EXIT_USAGE);
    }
    let compressed = match kind_from_extension(output) {
        Some(Kind::Hardfile) => false,
        Some(Kind::Gzip) => true,
        _ => {
            eprintln!(
                "ade: {}: --partition writes a hard disk image — use .hdf or .hdz",
                output.display()
            );
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let made = match ade_core::reshape::convert(input, partition, output, compressed) {
        Ok(made) => made,
        Err(e) => {
            let (path, code) = match &e {
                ReshapeError::Refused(_) => (input, EXIT_USAGE),
                ReshapeError::Exists => (output, EXIT_USAGE),
                ReshapeError::Io(_) => (input, EXIT_UNREADABLE),
            };
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(code);
        }
    };
    let mut stdout = std::io::stdout().lock();
    if args.format == Format::Json {
        emit_json(&mut stdout, made.to_json(output));
        let _ = stdout.flush();
        return ExitCode::from(EXIT_CLEAN);
    }
    let volume = made
        .volume
        .as_ref()
        .map_or_else(|| "no volume".to_owned(), |v| format!("volume \"{v}\""));
    let what = if made.from == Kind::RigidDisk {
        format!("partition {} ({volume})  ->  hardfile", made.partition)
    } else {
        format!("{volume}  ->  partitioned disk with {}", made.partition)
    };
    let mut lines = vec![what];
    lines.extend(made.notes.iter().map(|n| format!("  {n}")));
    lines.push(format!(
        "  wrote {} bytes to {}",
        made.bytes,
        output.display()
    ));
    emit_lines(&mut stdout, &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// Convert one container into another, refusing anything that would lose data
/// silently (F-016).
fn convert(args: &Args) -> ExitCode {
    let p = |n: usize| args.positional.get(n).map_or("", String::as_str);
    let (input, output) = (Path::new(p(0)), Path::new(p(1)));
    let (raw, format) = (args.raw, args.format);
    if let Some(partition) = args.partition.as_deref() {
        return convert_partition(input, output, partition, args);
    }
    let bytes = match std::fs::read(input) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("ade: {}: {e}", input.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };

    // The input is identified by content; only the output is taken on trust,
    // because it does not exist yet.
    let from = ade_core::layers::container::sniff(
        bytes.get(..bytes.len().min(512 * 16)).unwrap_or(&[]),
        bytes.len() as u64,
    )
    .kind;
    // An extended ADF is also called `.adf`, so the extension cannot say which
    // was meant; `--raw` does.
    let Some(to) = (if raw {
        Some(ade_core::layers::container::Kind::ExtendedAdf { tracks: 0 })
    } else {
        kind_from_extension(output)
    }) else {
        eprintln!(
            "ade: {}: cannot tell what format to write from that name — \
             use .adf, .hdf, .adz or .hdz",
            output.display()
        );
        return ExitCode::from(EXIT_USAGE);
    };

    let verdict = conversion(from, to);
    let target = if raw {
        "extended ADF (raw MFM tracks)".to_owned()
    } else {
        to.to_string()
    };
    // In JSON the verdict travels in the one document written at the end;
    // printed here as well it would be a second, unversioned line of output.
    if format == Format::Text {
        emit_lines(
            &mut std::io::stdout().lock(),
            &[format!("{from}  ->  {target}"), format!("  {verdict}")],
        );
    }

    // The verdict above is printed for a person; the engine decides again
    // below and is the one that governs. Two computations of one cheap answer,
    // and the alternative — trusting a front end's reading of the matrix — is
    // how a UI comes to permit something the engine refuses.
    let out_bytes = match ade_core::convert::convert_bytes(bytes, to) {
        Ok(b) => b,
        Err(e) => {
            // Refused rather than warned. A lossy conversion that runs anyway
            // is exactly the silence F-016 exists to break, and the loss is
            // not recoverable afterwards.
            eprintln!("ade: {}: {e}", input.display());
            if matches!(e, ade_core::convert::ConvertError::Failed { .. }) {
                return ExitCode::from(EXIT_UNREADABLE);
            }
            eprintln!("ade: no flag enables a conversion ADE has refused");
            return ExitCode::from(EXIT_USAGE);
        }
    };

    // Never overwrite. A conversion that silently replaces a source image is
    // the irreversible damage D-004 is about.
    if let Err(code) = write_new(output, &out_bytes) {
        return code;
    }
    let mut stdout = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(
            &mut stdout,
            ade_core::convert::converted_json(from, to, raw, output, out_bytes.len() as u64),
        );
        let _ = stdout.flush();
    } else {
        emit_lines(
            &mut stdout,
            &[format!(
                "  wrote {} bytes to {}",
                out_bytes.len(),
                output.display()
            )],
        );
    }
    ExitCode::from(EXIT_CLEAN)
}

/// Make a blank formatted disk (F-019).
///
/// The first write path ADE ships, and the safest one there is: it produces a
/// new file and touches nothing that exists, which is the irreversible damage
/// D-004 is about. Refuses to overwrite, like `convert`.
fn create(args: &Args) -> ExitCode {
    use ade_core::create::{self, Shape};
    let output = Path::new(args.positional.first().map_or("", String::as_str));
    let (name, kind) = (args.volume_name.as_deref(), args.volume_type.as_deref());
    let (hd, dd525, size) = (args.hd, args.dd525, args.size);

    // Which filesystems exist and what each disk shape is are the engine's to
    // know, not a front end's: the GUI asks the same questions and two front
    // ends answering separately is two chances to disagree (IMP-007).
    let shape = match (size, hd, dd525) {
        (Some(_), true, _) | (Some(_), _, true) => {
            eprintln!("ade: --size makes a hard disk, which has no floppy geometry");
            return ExitCode::from(EXIT_USAGE);
        }
        (Some(megabytes), _, _) => {
            let Ok(m) = u32::try_from(megabytes) else {
                eprintln!("ade: --size={megabytes}: too large");
                return ExitCode::from(EXIT_USAGE);
            };
            Shape::Hard(m)
        }
        (None, true, true) => {
            eprintln!("ade: --hd and --dd525 are different disks");
            return ExitCode::from(EXIT_USAGE);
        }
        (None, true, false) => Shape::Hd,
        (None, false, true) => Shape::Dd525,
        (None, false, false) => Shape::Dd,
    };

    let type_name = kind.unwrap_or(create::DEFAULT_TYPE);
    if !args.partitions.is_empty() {
        return create_partitioned(args, output, shape, type_name);
    }
    let volume = name.unwrap_or(ade_core::layers::filesystem::format::DEFAULT_NAME);

    // The clock, because "created" means when the disk was made and a tool
    // that lies about that is worse than one that omits it. The default of
    // zero is *illegal*: SPEC records that Amiga software treats day 0 as
    // unset, and ADE's own health check says so — the first disk this command
    // produced reported three `datestamp-day-zero` findings against itself.
    // The library still takes an explicit stamp, so tests stay deterministic.
    if let Err(e) = create::blank(output, type_name, volume, shape, create::now()) {
        eprintln!("ade: {e}");
        if matches!(e, ade_core::create::CreateError::UnknownType(_)) {
            eprintln!("ade: DOS\\6 and DOS\\7 (LNFS) are deferred by D-013, on verifiability");
        }
        return ExitCode::from(match e {
            ade_core::create::CreateError::Io(_) => EXIT_UNREADABLE,
            _ => EXIT_USAGE,
        });
    }

    let size = std::fs::metadata(output).map_or(0, |m| m.len());
    let mut stdout = std::io::stdout().lock();
    if args.format == Format::Json {
        emit_json(
            &mut stdout,
            create::created_json(output, type_name, volume, size),
        );
        let _ = stdout.flush();
    } else {
        emit_lines(
            &mut stdout,
            &[
                format!("{type_name}  ->  {}", output.display()),
                format!("  {size} bytes, volume \"{volume}\""),
            ],
        );
    }
    ExitCode::from(EXIT_CLEAN)
}

/// `ade create` with `--partition`s: a partitioned hard disk (F-038).
fn create_partitioned(
    args: &Args,
    output: &Path,
    shape: ade_core::create::Shape,
    type_name: &str,
) -> ExitCode {
    use ade_core::create::{self, PartitionSpec, Shape};
    let Shape::Hard(megabytes) = shape else {
        eprintln!(
            "ade: a partitioned disk is a hard disk: give its size with --size=N (megabytes)"
        );
        return ExitCode::from(EXIT_USAGE);
    };
    if args.volume_name.is_some() {
        eprintln!("ade: --name names one volume; give each partition's as NAME:SIZE:TYPE:VOLUME");
        return ExitCode::from(EXIT_USAGE);
    }
    let mut specs = Vec::with_capacity(args.partitions.len());
    for text in &args.partitions {
        match PartitionSpec::parse(text) {
            Ok(spec) => specs.push(spec),
            Err(why) => {
                eprintln!("ade: --partition={why}");
                return ExitCode::from(EXIT_USAGE);
            }
        }
    }
    let block_size = args.block_size.unwrap_or(512);
    let made = match create::partitioned_with(
        output,
        megabytes,
        &specs,
        type_name,
        block_size,
        create::now(),
    ) {
        Ok(made) => made,
        Err(e) => {
            eprintln!("ade: {e}");
            return ExitCode::from(match e {
                create::CreateError::Io(_) => EXIT_UNREADABLE,
                _ => EXIT_USAGE,
            });
        }
    };
    let size = std::fs::metadata(output).map_or(0, |m| m.len());
    let mut stdout = std::io::stdout().lock();
    if args.format == Format::Json {
        emit_json(&mut stdout, create::partitioned_json(output, size, &made));
        let _ = stdout.flush();
        return ExitCode::from(EXIT_CLEAN);
    }
    let mut lines = vec![
        format!("partitioned  ->  {}", output.display()),
        format!(
            "  {size} bytes, {} partition{}; no filesystem in the RDB, so Kickstart 2.0 or \
             later mounts it from ROM",
            made.len(),
            if made.len() == 1 { "" } else { "s" }
        ),
    ];
    for p in &made {
        // Tenths of a megabyte: the last partition takes what is left after
        // the table's 32 KB, which whole megabytes would round away.
        let tenths = p.blocks.saturating_mul(512).saturating_mul(10) >> 20;
        lines.push(format!(
            "  {:<6} {:>4}.{} MB  {:<9} \"{}\"{}",
            p.name,
            tenths / 10,
            tenths % 10,
            p.type_name,
            p.volume,
            if p.bootable { "  bootable" } else { "" }
        ));
    }
    emit_lines(&mut stdout, &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// Find recognisable content anywhere in an image (F-020).
///
/// The whole image, not just its files: what a directory entry calls a thing
/// and what the bytes are do not always agree, and on a damaged disk the
/// interesting content is frequently in space nothing points at any more.
fn scan(path: &Path, format: Format, partition: Option<&str>) -> ExitCode {
    // One partition's bytes alone, offsets from its start, when one is named
    // (BUG-028).
    let found = match partition {
        None => Input::open(path)
            .and_then(|input| input.scan())
            .map_err(|e| (e.to_string(), EXIT_UNREADABLE)),
        Some(wanted) => open_for_search(path).and_then(|image| {
            ade_core::scan::Scan::of_partition(&image, wanted).map_err(|e| (e, EXIT_USAGE))
        }),
    };
    let found = match found {
        Ok(found) => found,
        Err((e, code)) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(code);
        }
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, found.to_json());
        return ExitCode::from(EXIT_CLEAN);
    }

    let mut lines = vec![path.display().to_string()];
    if found.is_empty() {
        lines.push("  nothing recognised".to_owned());
    }
    for hit in &found.hits {
        // A run of blocks is filler, not a file, and saying which is the whole
        // value of the distinction.
        let extent = if hit.run > 1 {
            format!("  ({} blocks)", hit.run)
        } else {
            String::new()
        };
        lines.push(format!(
            "  block {:>5}  offset {:>9}  {:<12} {}{extent}",
            hit.block,
            hit.offset,
            hit.category.code(),
            hit.name
        ));
    }
    emit_lines(&mut out, &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// How many matches the text output shows before summarising the rest.
const SHOWN: usize = 20;

/// Write every file on an image into a folder (F-024).
fn unpack(path: &Path, dest: &Path, format: Format, partition: Option<&str>) -> ExitCode {
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let window = match select_partition(&image, partition) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };
    let mounted = match &window {
        Some(w) => Volume::mount(w),
        None => image.volume(),
    };
    let volume = match mounted {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_NO_VOLUME);
        }
    };

    let done = match ade_core::unpack::unpack(&volume, dest) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ade: {}: {e}", dest.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, done.to_json());
    } else {
        let mut lines = vec![format!(
            "{} files, {} directories, {} bytes -> {}",
            done.files,
            done.directories,
            done.bytes,
            dest.display()
        )];
        // Every skip named, not counted. A run that says "3 skipped" has told
        // somebody they are missing something without telling them what.
        for skip in &done.skipped {
            lines.push(format!("  skipped {}: {}", skip.path, skip.reason));
        }
        emit_lines(&mut out, &lines);
    }

    // Anything skipped is a partial recovery, and a script must be able to see
    // that without parsing the output.
    ExitCode::from(if done.skipped.is_empty() {
        EXIT_CLEAN
    } else {
        EXIT_FAULTS
    })
}

/// Recover files nothing in the directory tree points at (F-030).
fn carve(path: &Path, format: Format, dest: Option<&Path>, partition: Option<&str>) -> ExitCode {
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    // One partition alone when one is named (BUG-028); otherwise every
    // partition of a device, each in its own numbering (BUG-027).
    let found = match partition {
        None => ade_core::carve::carve(&image),
        Some(wanted) => match ade_core::carve::carve_partition(&image, wanted) {
            Ok(found) => found,
            Err(e) => {
                eprintln!("ade: {}: {e}", path.display());
                return ExitCode::from(EXIT_USAGE);
            }
        },
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, ade_core::carve::to_json(&found));
    } else {
        let mut lines = vec![format!(
            "{}  {} orphaned header{}",
            path.display(),
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        )];
        for c in &found {
            // On a hard disk the block counts from its partition's start,
            // and says which partition that is.
            let at = c.partition.as_ref().map_or_else(
                || format!("block {:>5}", c.block),
                |p| format!("{p} block {:>5}", c.block),
            );
            lines.push(format!(
                "  {at}  {:<12} {:>9}  {:<12} {}",
                c.evidence.name(),
                c.size,
                ade_core::carve::kind_name(c.kind),
                c.name
            ));
        }
        if !found.is_empty() {
            lines.push(String::new());
            // Said every time, because the difference is the whole point. A
            // self-evident carve is confirmed by the disk; a header-only one
            // is a name and a size with nothing behind them.
            lines.push(
                "  self-evident: every data block names this header back and checksums".to_owned(),
            );
            lines.push(
                "  header only:  the name and size are sound; nothing confirms the contents"
                    .to_owned(),
            );
        }
        emit_lines(&mut out, &lines);
    }

    if let Some(dir) = dest {
        return write_carved(&image, &found, dir);
    }
    // Nothing found is not an error, but a script wants to branch on it.
    ExitCode::from(if found.is_empty() {
        EXIT_FAULTS
    } else {
        EXIT_CLEAN
    })
}

/// Write what was carved into a folder, never overwriting.
fn write_carved(image: &Image, found: &[ade_core::carve::Carved], dir: &Path) -> ExitCode {
    use ade_core::carve::Evidence;

    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("ade: {}: {e}", dir.display());
        return ExitCode::from(EXIT_UNREADABLE);
    }
    let mut written = 0usize;
    let mut skipped = 0usize;
    let mut partial = 0usize;

    for c in found {
        // Header-only carves are not written. There is nothing to write: the
        // name and size are sound and the contents are unconfirmed, and a file
        // on disk with the right name and the wrong bytes is worse than no
        // file — somebody will believe it.
        // Header-only carves are not written, and the engine decides that,
        // not this front end.
        if !ade_core::carve::is_recoverable(c) {
            skipped = skipped.saturating_add(1);
            continue;
        }
        let bytes = ade_core::carve::contents(image, c);
        let target = dir.join(ade_core::carve::recovered_name(c));
        if target.exists() {
            skipped = skipped.saturating_add(1);
            continue;
        }
        if std::fs::write(&target, &bytes).is_ok() {
            written = written.saturating_add(1);
            if matches!(c.evidence, Evidence::Partial { .. }) {
                partial = partial.saturating_add(1);
            }
        } else {
            skipped = skipped.saturating_add(1);
        }
    }

    let mut out = std::io::stdout().lock();
    let mut lines = vec![format!(
        "  {written} written to {}, {skipped} not written",
        dir.display()
    )];
    if partial > 0 {
        lines.push(format!(
            "  {partial} of them incomplete, and named .partial for it"
        ));
    }
    emit_lines(&mut out, &lines);
    // A partial recovery is not a clean run. A script needs to tell "everything
    // came back whole" from "some of it came back with holes", and the second
    // is the case where somebody has to go and look.
    ExitCode::from(if skipped > 0 || partial > 0 {
        EXIT_FAULTS
    } else {
        EXIT_CLEAN
    })
}

/// What was recovered from each track of the medium (F-029).
fn surface(path: &Path, format: Format) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    let Some(assembly) = ade_core::assemble::of_bytes(&bytes) else {
        // Not a failure. A plain ADF is already sectors: every one is present
        // by construction and nothing recorded how it was read, so there is no
        // surface to show. Saying so beats drawing 160 full tracks and
        // implying they were measured.
        eprintln!(
            "ade: {}: this container carries no track-level information",
            path.display()
        );
        eprintln!("ade: only an extended ADF or a flux capture records what came off each track");
        return ExitCode::from(EXIT_NO_VOLUME);
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, assembly.surface_json());
        return ExitCode::from(EXIT_CLEAN);
    }

    let mut lines = vec![
        format!("{}", path.display()),
        format!(
            "  {} of {} sectors recovered ({}%)",
            assembly.sectors_placed,
            assembly.sectors_total,
            assembly.percent_complete()
        ),
        String::new(),
    ];
    // A ruler exactly as wide as the disk. Written out by hand it was 100
    // columns for 80 cylinders, which invites counting to the wrong track.
    let mut tens = String::from("  cyl     ");
    let mut units = String::from("          ");
    for cylinder in 0..80usize {
        let tens_digit = u32::try_from(cylinder / 10).unwrap_or(0);
        let units_digit = u32::try_from(cylinder % 10).unwrap_or(0);
        tens.push(if cylinder % 10 == 0 {
            char::from_digit(tens_digit, 10).unwrap_or(' ')
        } else {
            ' '
        });
        units.push(char::from_digit(units_digit, 10).unwrap_or(' '));
    }
    lines.push(tens);
    lines.push(units);
    // Two rows, one per head, because that is the shape of the medium: the
    // same cylinder on side 0 and side 1 are different tracks and fail
    // independently.
    for head in 0..2usize {
        let mut row = format!("  head {head}   ");
        for cylinder in 0..80usize {
            let index = cylinder.saturating_mul(2).saturating_add(head);
            let state = assembly.tracks.get(index);
            row.push(match state {
                None => ' ',
                Some(t) if t.source == ade_core::assemble::TrackSource::Absent => '.',
                Some(t) if t.sectors == 0 => 'x',
                Some(t) if t.sectors >= t.expected => '#',
                Some(_) => '-',
            });
        }
        lines.push(row);
    }
    lines.push(String::new());
    lines.push("  # whole   - partial   x nothing decoded   . not in the container".to_owned());
    emit_lines(&mut out, &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// What a disk says it needs, with the evidence (F-028).
fn specs(path: &Path, format: Format, partition: Option<&str>) -> ExitCode {
    let specs = if let Some(wanted) = partition {
        // One partition: its own boot blocks, filesystem and files.
        let image = match open_image(path) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("ade: {}: {e}", path.display());
                return ExitCode::from(EXIT_UNREADABLE);
            }
        };
        match ade_core::specs::Specs::of_partition(&image, wanted) {
            Ok(specs) => specs,
            Err(e) => {
                eprintln!("ade: {}: {e}", path.display());
                return ExitCode::from(EXIT_USAGE);
            }
        }
    } else {
        let opened = Input::open(path)
            .map_err(ade_core::InspectionError::from)
            .and_then(Input::specs);
        match opened {
            Ok(specs) => specs,
            Err(e) => {
                eprintln!("ade: {}: {e}", path.display());
                return ExitCode::from(EXIT_UNREADABLE);
            }
        }
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, specs.to_json());
        return ExitCode::from(EXIT_CLEAN);
    }

    let mut lines = vec![format!("{}", path.display()), String::new()];
    for fact in &specs.facts {
        lines.push(format!("  {}", fact.what));
        lines.push(format!("      because {}", fact.because));
    }
    // The blind spots are printed, not omitted. A report that simply stops is
    // read as "there is nothing more to know", and somebody will infer from
    // the silence that the disk runs on anything.
    lines.push(String::new());
    lines.push("  Not on the disk, and not inferable from it:".to_owned());
    for (what, why) in ade_core::specs::UNKNOWABLE {
        lines.push(format!("      {what:<16} {why}"));
    }
    emit_lines(&mut out, &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// Map what occupies each block of an image (F-022).
fn layout(path: &Path, format: Format, partition: Option<&str>) -> ExitCode {
    let image = match open_image(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    // One partition alone, in its own numbering, when one is named (BUG-028).
    let map = match partition {
        None => ade_core::layout::Layout::of(&image),
        Some(wanted) => match ade_core::layout::Layout::of_partition(&image, wanted) {
            Ok(map) => map,
            Err(e) => {
                eprintln!("ade: {}: {e}", path.display());
                return ExitCode::from(EXIT_USAGE);
            }
        },
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, map.to_json());
        return ExitCode::from(EXIT_CLEAN);
    }

    let mut lines = vec![
        format!("{}", path.display()),
        format!(
            "  {} blocks of {} bytes{}",
            map.blocks,
            map.block_size,
            if map.mounted {
                ""
            } else {
                " - no volume mounted, so only the bootblock is named"
            }
        ),
        String::new(),
    ];
    for (region, blocks) in map.totals() {
        lines.push(format!(
            "  {:>15}  {:>6} blocks  {}",
            region.name(),
            blocks,
            region.describes()
        ));
    }
    lines.push(String::new());

    // The runs themselves. A floppy has a few hundred; a hard disk has as many
    // as it has files, which is still a page rather than a dump of every
    // block - that is the whole point of coalescing them.
    for span in &map.spans {
        let owner = span.owner.as_deref().unwrap_or("");
        lines.push(format!(
            "  {:>9}  {:>6}+{:<5} {:<10} {owner}",
            span.start,
            span.block,
            span.blocks,
            span.region.name()
        ));
    }
    emit_lines(&mut out, &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// Search an image for text or hex, and say what owns each hit (F-021).
fn find(
    path: &Path,
    pattern: &str,
    format: Format,
    (text, ignore_case): (bool, bool),
    partition: Option<&str>,
) -> ExitCode {
    use ade_core::layers::object::find::Pattern;

    let pattern = match Pattern::parse(pattern, text, ignore_case) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ade: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    // One partition alone, in its own numbering, when one is named
    // (BUG-028); otherwise the whole image, every partition of a device.
    let found = match partition {
        None => Input::open(path)
            .and_then(|input| input.search(&pattern))
            .map_err(|e| (e.to_string(), EXIT_UNREADABLE)),
        Some(wanted) => open_for_search(path).and_then(|image| {
            ade_core::find::Search::of_partition(&image, wanted, &pattern)
                .map_err(|e| (e, EXIT_USAGE))
        }),
    };
    let found = match found {
        Ok(found) => found,
        Err((e, code)) => {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(code);
        }
    };

    let mut out = std::io::stdout().lock();
    if format == Format::Json {
        emit_json(&mut out, found.to_json());
        return ExitCode::from(if found.matches.is_empty() {
            EXIT_FAULTS
        } else {
            EXIT_CLEAN
        });
    }

    let mut lines = vec![format!(
        "{}  {} {}",
        path.display(),
        found.matches.len(),
        if found.matches.len() == 1 {
            "match"
        } else {
            "matches"
        }
    )];
    // A repeating pattern can match hundreds of times — 704 for the xDMS
    // filler on one damaged disk — and a screen of near-identical lines
    // obscures the answer rather than giving it. The text view shows the first
    // few and says how many more; `--format=json` still carries every one.
    for m in found.matches.iter().take(SHOWN) {
        // Naming where a hit landed is the whole point: "offset 322205" sends
        // someone to a hex view, "in s/startup-sequence" ends the question,
        // and "in the bootblock" is the answer for most protection searches —
        // 103 corpus images carry `Copylock`, 86 of them in block 0.
        let owner = m
            .owner
            .as_deref()
            .map_or_else(|| format!("({})", m.region.name()), str::to_owned);
        lines.push(format!(
            "  block {:>5}  offset {:>9}  {owner}",
            m.at.block, m.at.offset
        ));
    }
    if found.matches.len() > SHOWN {
        lines.push(format!(
            "  ... and {} more (--format=json for all of them)",
            found.matches.len().saturating_sub(SHOWN)
        ));
    }
    emit_lines(&mut out, &lines);
    // Nothing found is not an error, but a script wants to branch on it — the
    // same convention `grep` uses.
    ExitCode::from(if found.matches.is_empty() {
        EXIT_FAULTS
    } else {
        EXIT_CLEAN
    })
}

/// Print the conversion matrix (F-016).
fn formats(format: Format) -> ExitCode {
    if format == Format::Json {
        let mut out = std::io::stdout().lock();
        emit_json(&mut out, ade_core::convert::matrix_json());
        let _ = out.flush();
        return ExitCode::from(EXIT_CLEAN);
    }
    let kinds = ade_core::convert::known_formats();
    let mut lines = vec![
        "What ADE can convert, and what it would cost.".to_owned(),
        String::new(),
    ];
    for from in &kinds {
        lines.push(format!("  from {from}:"));
        for to in &kinds {
            // A format to itself is a copy; saying so for every row is noise.
            if std::mem::discriminant(from) == std::mem::discriminant(to) {
                continue;
            }
            let verdict = conversion(*from, *to);
            lines.push(format!("    -> {:<32} {verdict}", to.to_string()));
        }
        lines.push(String::new());
    }
    lines.push("Lossy conversions are refused outright, not warned about: the loss".to_owned());
    lines.push("is not recoverable, and a warning nobody reads is how it happens.".to_owned());
    emit_lines(&mut std::io::stdout().lock(), &lines);
    ExitCode::from(EXIT_CLEAN)
}

/// Read several images, reporting any that cannot be read.
fn read_all(paths: &[String]) -> Result<Vec<Vec<u8>>, ExitCode> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        match std::fs::read(path) {
            Ok(bytes) => out.push(bytes),
            Err(e) => {
                eprintln!("ade: {path}: {e}");
                return Err(ExitCode::from(EXIT_UNREADABLE));
            }
        }
    }
    Ok(out)
}

/// Report where two dumps of a disk differ (F-009).
fn diff_images(a: &Path, b: &Path, format: Format) -> ExitCode {
    let mut opened = Vec::with_capacity(2);
    for path in [a, b] {
        match Input::open(path) {
            Ok(input) => opened.push(input),
            Err(e) => {
                eprintln!("ade: {}: {e}", path.display());
                return ExitCode::from(EXIT_UNREADABLE);
            }
        }
    }
    let [left, right] = opened.as_slice() else {
        return ExitCode::from(EXIT_UNREADABLE);
    };
    let report = match ade_core::consolidate::diff_in_place(&*left.bytes(), &*right.bytes()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ade: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };

    if format == Format::Json {
        let mut out = std::io::stdout().lock();
        emit_json(&mut out, report.to_json());
        let _ = out.flush();
        return ExitCode::from(if report.is_identical() {
            EXIT_CLEAN
        } else {
            EXIT_FAULTS
        });
    }

    let mut lines = vec![a.display().to_string(), b.display().to_string()];
    if report.is_identical() {
        lines.push(format!(
            "  identical — {} sectors compared",
            report.sectors_total
        ));
        emit_lines(&mut std::io::stdout().lock(), &lines);
        return ExitCode::from(EXIT_CLEAN);
    }
    lines.push(format!(
        "  {} of {} sectors differ, {} bytes",
        report.sectors.len(),
        report.sectors_total,
        report.bytes_differing
    ));
    lines.push(format!("  tracks  {}", summarise(&report.tracks)));
    emit_lines(&mut std::io::stdout().lock(), &lines);
    ExitCode::from(EXIT_FAULTS)
}

/// Report what several dumps of a disk agree on (F-008).
fn consolidate_images(paths: &[String], output: Option<&Path>, format: Format) -> ExitCode {
    let images = match read_all(paths) {
        Ok(i) => i,
        Err(code) => return code,
    };
    let report = match ade_core::consolidate(&images) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ade: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };

    if format == Format::Json {
        let mut out = std::io::stdout().lock();
        emit_json(&mut out, report.to_json());
        let _ = out.flush();
        // The merged image still goes to `--output` if asked for: JSON is the
        // report, not the disk.
        return write_merged(&report, output, format);
    }

    let mut lines = vec![
        format!(
            "{} dumps, {} sectors each",
            report.sources,
            report.total_sectors()
        ),
        format!("  agreed      {} sectors", report.unanimous_sectors),
        format!(
            "  resolved    {} sectors by plurality",
            report.resolved_sectors
        ),
        format!(
            "  unresolved  {} sectors with no majority",
            report.unresolved_sectors
        ),
    ];
    if report.sources == 2 && report.unresolved_sectors > 0 {
        // Worth saying plainly: with two dumps every disagreement is a tie by
        // definition, so "unresolved" here is arithmetic, not damage.
        lines.push("              (two dumps cannot vote — every difference ties)".to_owned());
    }

    if !report.tracks.is_empty() {
        lines.push("  tracks that disagree".to_owned());
        for track in report.tracks.iter().take(12) {
            let unresolved = if track.unresolved.is_empty() {
                String::new()
            } else {
                format!(", {} unresolved", track.unresolved.len())
            };
            lines.push(format!(
                "    {:3}  sectors {:?}{unresolved}",
                track.track, track.disputed
            ));
        }
        if report.tracks.len() > 12 {
            lines.push(format!(
                "    ... and {} more tracks",
                report.tracks.len().saturating_sub(12)
            ));
        }
    }

    // Agreement is not correctness: these may be dumps of different physical
    // copies, so a plurality says what most dumps hold, not what is right.
    lines.push(String::new());
    lines.push("This reports agreement between dumps, not which dump is correct.".to_owned());
    emit_lines(&mut std::io::stdout().lock(), &lines);

    write_merged(&report, output, format)
}

/// Write the merged image if `--output` asked for one, and report the outcome.
///
/// Shared by both output formats: the merge is the same work whether the
/// report that accompanies it is prose or JSON, and having one copy is what
/// keeps the two from disagreeing about whether a file was written.
///
/// # Where the confirmation goes depends on the format
///
/// Under JSON it goes to stderr, because a line of prose in the middle of a
/// JSON document means it is no longer one. Under text it stays on stdout,
/// where it has always been — fixing the JSON surface is no reason to move a
/// line a text-mode script may already be reading. A test caught this being
/// moved for both.
fn write_merged(
    report: &ade_core::Consolidation,
    output: Option<&Path>,
    format: Format,
) -> ExitCode {
    if let Some(path) = output {
        if path.exists() {
            eprintln!(
                "ade: {}: already exists, refusing to overwrite",
                path.display()
            );
            return ExitCode::from(EXIT_USAGE);
        }
        if let Err(e) = std::fs::write(path, &report.bytes) {
            eprintln!("ade: {}: {e}", path.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
        let line = format!("wrote {} bytes to {}", report.bytes.len(), path.display());
        if format == Format::Json {
            eprintln!("{line}");
        } else {
            emit_lines(&mut std::io::stdout().lock(), &[line]);
        }
    }

    ExitCode::from(if report.is_unanimous() {
        EXIT_CLEAN
    } else {
        EXIT_FAULTS
    })
}

/// Render a list of track numbers as ranges, so a long run reads as one.
fn summarise(tracks: &[usize]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0usize;
    while let Some(&start) = tracks.get(index) {
        let mut end = start;
        while tracks.get(index.saturating_add(1)) == Some(&end.saturating_add(1)) {
            index = index.saturating_add(1);
            end = end.saturating_add(1);
        }
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        });
        index = index.saturating_add(1);
    }
    parts.join(", ")
}

/// Verify a whole corpus and summarise it (F-014).
///
/// Progress goes to stderr and the summary to stdout, so the machine-readable
/// output stays clean when a run is piped — a progress bar interleaved with
/// JSON is worse than no progress bar.
fn batch(
    paths: &[String],
    format: Format,
    datfiles: Option<&Path>,
    hash: bool,
    convert_to: Option<&str>,
    into: Option<&Path>,
) -> ExitCode {
    // Both halves are needed or neither: a target with nowhere to write is a
    // request ADE cannot honour, and a destination with no target is one it
    // cannot interpret.
    let convert = match (convert_to, into) {
        (None, _) => None,
        (Some(code), None) => {
            eprintln!("ade: --convert={code} also needs --output=<directory>");
            return ExitCode::from(EXIT_USAGE);
        }
        (Some(code), Some(dir)) => {
            let Some(to) = kind_from_code(code) else {
                eprintln!("ade: --convert={code}: not a container ADE can write");
                eprintln!("ade: try adf, extended-adf, or hdf");
                return ExitCode::from(EXIT_USAGE);
            };
            Some(ade_core::batch::ConvertRequest {
                to,
                into: dir.to_path_buf(),
            })
        }
    };

    let inputs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let show_progress = std::io::IsTerminal::is_terminal(&std::io::stderr());

    // Optional: a corpus run that also names every disk is F-013 and F-014
    // doing their jobs together.
    let catalogue = match datfiles {
        Some(dir) => match ade_core::layers::catalogue::Catalogue::load_dir(dir) {
            Ok(c) => {
                eprintln!("loaded {} entries from {} datfiles", c.len(), c.files());
                Some(c)
            }
            Err(e) => {
                eprintln!("ade: {}: {e}", dir.display());
                return ExitCode::from(EXIT_UNREADABLE);
            }
        },
        None => None,
    };

    let summary = ade_core::batch::run_converting(
        &inputs,
        catalogue.as_ref(),
        hash,
        convert.as_ref(),
        |done, total| {
            if show_progress && (done % 25 == 0 || done == total) {
                eprint!("\r  {done} of {total} examined");
                let _ = std::io::stderr().flush();
            }
        },
    );
    if show_progress {
        eprintln!();
    }

    if summary.examined == 0 {
        eprintln!("ade: nothing to examine");
        return ExitCode::from(EXIT_USAGE);
    }

    let mut out = std::io::stdout().lock();
    match format {
        Format::Json => {
            // Records first as JSON Lines, then the summary object, so a
            // consumer can stream the former and still get the latter.
            for record in &summary.records {
                if !emit_json(&mut out, record.to_json()) {
                    return ExitCode::from(EXIT_CLEAN);
                }
            }
            emit_json(&mut out, summary.to_json());
        }
        Format::Text => report_batch(&mut out, &summary),
    }
    let _ = out.flush();

    ExitCode::from(if summary.unreadable > 0 || !summary.at_risk().is_empty() {
        EXIT_DATA_AT_RISK
    } else if summary.sound < summary.mounted {
        EXIT_FAULTS
    } else {
        EXIT_CLEAN
    })
}

/// The human-readable batch summary.
fn report_batch(out: &mut impl Write, summary: &ade_core::Summary) {
    let mut lines = vec![
        format!("{} images examined", summary.examined),
        format!(
            "  mounted     {} ({}%)",
            summary.mounted,
            percent(summary.mounted, summary.examined)
        ),
        format!(
            "  sound       {} ({}%)",
            summary.sound,
            percent(summary.sound, summary.examined)
        ),
        format!("  unreadable  {}", summary.unreadable),
        format!("  recovered   {} bytes", summary.bytes_recovered),
    ];
    if summary.identified > 0 {
        lines.push(format!(
            "  identified  {} ({}%) named from the dataset",
            summary.identified,
            percent(summary.identified, summary.examined)
        ));
    }

    lines.push("  containers".to_owned());
    let mut containers: Vec<(&String, &usize)> = summary.containers.iter().collect();
    containers.sort_by(|a, b| b.1.cmp(a.1));
    for (name, count) in containers.iter().take(10) {
        lines.push(format!("    {count:>6}  {name}"));
    }

    if summary.findings.is_empty() {
        lines.push("  findings    none".to_owned());
    } else {
        lines.push("  findings".to_owned());
        let mut findings: Vec<(&&str, &usize)> = summary.findings.iter().collect();
        findings.sort_by(|a, b| b.1.cmp(a.1));
        for (code, count) in findings {
            lines.push(format!("    {count:>6}  {code}"));
        }
    }

    if !summary.conversions.is_empty() {
        // Converted first, then everything that did not: a bulk conversion's
        // useful output is the list of what it declined and why, since the
        // successes are already sitting in the output directory.
        lines.push("  converted".to_owned());
        let mut outcomes: Vec<(&&str, &usize)> = summary.conversions.iter().collect();
        outcomes.sort_by(|a, b| b.1.cmp(a.1));
        for (code, count) in outcomes {
            lines.push(format!("    {count:>6}  {code}"));
        }
        // One example of each refusal, because "412 refused" without a reason
        // sends a person back to run the command again per image.
        let mut shown: BTreeSet<&str> = BTreeSet::new();
        for record in &summary.records {
            let Some(outcome) = &record.conversion else {
                continue;
            };
            if outcome.wrote() || !shown.insert(outcome.code) {
                continue;
            }
            if let Some(reason) = &outcome.reason {
                lines.push(format!("      {}: {reason}", outcome.code));
            }
        }
    }

    let at_risk = summary.at_risk();
    if !at_risk.is_empty() {
        lines.push(format!("  at risk      {} images", at_risk.len()));
        for record in at_risk.iter().take(10) {
            lines.push(format!("    {}", record.path.display()));
        }
        if at_risk.len() > 10 {
            lines.push(format!(
                "    ... and {} more",
                at_risk.len().saturating_sub(10)
            ));
        }
    }

    for line in &lines {
        if !emit(out, line) {
            return;
        }
    }
}

/// An integer percentage, because a proportion of a disk count is not a float.
fn percent(part: usize, whole: usize) -> usize {
    part.saturating_mul(100).checked_div(whole).unwrap_or(0)
}

/// Name images by content hash against a dataset (F-013).
fn identify(paths: &[String], datfiles: Option<&Path>, format: Format) -> ExitCode {
    let Some(dir) = datfiles else {
        eprintln!("ade: identify needs --datfiles=<directory of .dat files>");
        return ExitCode::from(EXIT_USAGE);
    };
    let catalogue = match ade_core::layers::catalogue::Catalogue::load_dir(dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ade: {}: {e}", dir.display());
            return ExitCode::from(EXIT_UNREADABLE);
        }
    };
    eprintln!(
        "loaded {} entries from {} datfiles",
        catalogue.len(),
        catalogue.files()
    );

    let mut named = 0usize;
    let mut unknown = 0usize;
    let mut out = std::io::stdout().lock();

    for path in paths {
        let identified = Input::open(Path::new(path)).and_then(|i| i.identify(&catalogue));
        let found = match identified {
            Ok(found) => found,
            Err(e) => {
                eprintln!("ade: {path}: {e}");
                unknown = unknown.saturating_add(1);
                continue;
            }
        };
        let matches = found.entries;
        if found.kind.is_named() {
            named = named.saturating_add(1);
        } else {
            unknown = unknown.saturating_add(1);
        }

        if format == Format::Json {
            // One object per image, as JSON Lines — the same shape `batch`
            // uses, and for the same reason: a run over four thousand images
            // should be readable as it goes rather than only once it ends.
            if !emit_json(
                &mut out,
                ade_core::batch::identification_json(path, &matches, found.kind),
            ) {
                return ExitCode::from(EXIT_CLEAN);
            }
            continue;
        }

        if !found.kind.is_named() && matches.is_empty() {
            if !emit(&mut out, &format!("{path}\n  unknown — not in the dataset")) {
                return ExitCode::from(EXIT_CLEAN);
            }
            continue;
        }
        let mut lines = vec![path.clone()];
        for entry in &matches {
            lines.push(format!("  {}", entry.name));
            lines.push(format!("    from {}", entry.source));
        }
        match found.kind {
            // The common several-matches case, and not a problem: the dataset
            // holds one file under more than one name, and both are right.
            ade_core::layers::catalogue::Match::Duplicated => lines.push(format!(
                "    ({} names for identical content — every one of them correct)",
                matches.len()
            )),
            // The alarming one. Different content claims this hash, so the
            // disk in hand is not any of them.
            ade_core::layers::catalogue::Match::Collision => lines.push(format!(
                "    ! {} different files share this CRC32 and size — this disk is none of them",
                matches.len()
            )),
            // Neither, because the dataset gives nothing to check against.
            ade_core::layers::catalogue::Match::Unverified => lines.push(format!(
                "    ! {} entries share this hash and the dataset carries no SHA-1 to separate them",
                matches.len()
            )),
            _ => {}
        }
        for line in &lines {
            if !emit(&mut out, line) {
                return ExitCode::from(EXIT_CLEAN);
            }
        }
    }

    let _ = out.flush();
    eprintln!("{named} identified, {unknown} unknown");
    ExitCode::from(if unknown > 0 { EXIT_FAULTS } else { EXIT_CLEAN })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test scaffolding: a failure to set up is a test failure"
)]
mod tests {
    use super::{emit, emit_lines};
    use std::io::{Error, ErrorKind, Write};

    /// A writer that accepts whole lines until `allow` of them have gone
    /// through, then reports a closed pipe — which is what `| head -1` does to
    /// whatever is on the left of it.
    ///
    /// Counting lines rather than writes, because `writeln!` does not make one
    /// write per line: it writes the text and the newline separately, so a
    /// write counter would cut a line in half and prove nothing about output.
    struct ClosingPipe {
        allow: usize,
        buf: String,
    }

    impl ClosingPipe {
        fn new(allow: usize) -> Self {
            Self {
                allow,
                buf: String::new(),
            }
        }

        fn lines(&self) -> Vec<&str> {
            self.buf.lines().collect()
        }
    }

    impl Write for ClosingPipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.buf.matches('\n').count() >= self.allow {
                return Err(Error::new(ErrorKind::BrokenPipe, "closed"));
            }
            self.buf.push_str(&String::from_utf8_lossy(buf));
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_closed_pipe_stops_the_output_rather_than_failing() {
        let mut pipe = ClosingPipe::new(0);
        assert!(!emit(&mut pipe, "anything"));
    }

    #[test]
    fn emit_lines_stops_at_the_line_the_pipe_closed_on() {
        // The behaviour that matters is not "does not panic" but "writes what
        // it can and stops". A loop that kept going would spend the rest of a
        // corpus run writing into a pipe nobody is reading.
        let lines: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
        let mut pipe = ClosingPipe::new(3);
        emit_lines(&mut pipe, &lines);
        assert_eq!(pipe.lines(), vec!["line 0", "line 1", "line 2"]);
    }

    #[test]
    fn output_that_fits_is_written_in_full() {
        let lines: Vec<String> = (0..5).map(|i| format!("line {i}")).collect();
        let mut pipe = ClosingPipe::new(usize::MAX);
        emit_lines(&mut pipe, &lines);
        assert_eq!(pipe.lines().len(), 5);
        assert_eq!(pipe.lines()[4], "line 4");
    }
}
