> **Status:** Active
> **Provenance:** Claude (primary auditor / initial scaffolding, 2026-08-21)
> **Last reviewed:** 2026-11-29
> **Why this status:** ADE reads, verifies, catalogues, converts and writes real floppy and hard-disk images from a CLI, a C ABI and a Qt6 GUI, measured against a 4652-image corpus and checked by AmigaDOS itself in an emulator. Hard disks are first-class as of 2026-11-29 (Phase 6, F-038): partitioned or not, up to 4 GB, with partition tables created and edited. What remains in the other phases is blocked on material or hardware rather than on effort — DMS files, a Greaseweazle board, protected originals — so progress there is paced by what can be obtained rather than by what can be written.

# Amiga Disk Engine (ADE)

A forensic-grade, cross-platform toolkit for reading, validating, cataloguing, and writing Amiga floppy and hard-disk images — the successor to the (now complete) Atari Disk Engine, carrying its lessons forward.

ADE targets the gap no current tool fills. The capable Amiga engines (amitools, ADFlib) are CLI-only and developer-facing; the friendly tools (ADF Opus, the various Greaseweazle GUIs) are narrow, Windows-bound, or abandoned; and none joins flux capture to catalogue in a single application.

## What makes it different

- **A never-crash core.** Every image is untrusted input. No parse path may crash, hang, or allocate unboundedly, however malformed the input — and fuzzing is an acceptance bar from the first phase, not an afterthought. (F-001, D-006)
- **Capture to catalogue in one application.** Flux capture → image → filesystem browse → catalogue → write-back, without a relay race across `gw`, disk-utilities, xDMS, and a browser tab. (F-005)
- **Forensic health reporting.** Bad sectors, weak bits, checksum failures, bitmap validity, and OFS/FFS recoverability surfaced explicitly — never failed silently — with auto-identification against TOSEC / WHDLoad / OpenRetro. (F-010, F-013)
- **Corpus scale.** Bulk verify, convert, catalogue, and report across collections numbering in the thousands, with machine-readable output. (F-014)

## Quick start

```bash
git clone https://github.com/Darian-Frey/Amiga-Disk-Engine
cd Amiga-Disk-Engine
cargo test --workspace

cargo run -p ade-cli -- info    disk.adf     # container, geometry, bootblock, volume
cargo run -p ade-cli -- check   disk.adf     # health report, severity-ranked
cargo run -p ade-cli -- ls      disk.adf     # directory tree
cargo run -p ade-cli -- extract disk.adf Tools/thing out.bin
cargo run -p ade-cli -- batch   disks/       # a whole corpus in one pass
cargo run -p ade-cli -- identify --datfiles=D disk.adf   # name it from TOSEC
cargo run -p ade-cli -- diff a.adf b.adf     # where two dumps differ
cargo run -p ade-cli -- convert in.adz out.adf
cargo run -p ade-cli -- put disk.adf notes.txt Docs --output=edited.adf   # never over disk.adf

# Hard disks: made, partitioned, filled and edited like floppies
cargo run -p ade-cli -- create work.hdf --size=200 --partition=DH0:50 --partition=DH1:100
cargo run -p ade-cli -- put work.hdf notes.txt --partition=DH1 --output=filled.hdf
cargo run -p ade-cli -- partition grow filled.hdf DH1 rest --output=grown.hdf  # into the 50 MB left
cargo run -p ade-cli -- specs filled.hdf --partition=DH1   # what one partition needs
```

The GUI needs Qt6 (with Qt Multimedia) and CMake, which invokes Cargo for the bridge itself:

```bash
cmake -S gui -B gui/build -DCMAKE_BUILD_TYPE=Release && cmake --build gui/build
./gui/build/ade-gui disk1.adf disk2.adf      # several at once; search spans them
```

Add `--format=json` to any of them for machine-readable output; the field names and fault codes are a stability commitment (F-015). On a partitioned hard disk, add `--partition=DH0` — a device holds no volume of its own. `ade <command> --help` gives one command's usage.

ADE writes to an image on stated terms (D-018, D-024). `create` makes a new disk — a floppy, a hardfile up to the 4 GB AmigaDOS can address, or a partitioned hard disk with `--partition=NAME:SIZE` once per partition — and never overwrites (F-019, F-038). Edits — folders, files copied in, deletions, renames, moves, hard links, undelete, `repair`, `format`, `wipe`, and on a hard disk adding, deleting, renaming, growing and reformatting partitions — are planned in full before a byte moves and kept only if ADE's own health check finds nothing new; every one is a step of Undo. The CLI saves only to a new file; the window's Save asks before writing over the disk that was opened and keeps the original beside it as `.orig` (D-020). An image past 16 MB is edited where it is, holding only the blocks its edits wrote — any edit of a 4,000 MB hardfile peaks at 4–9 MB. See [BUILD.md](Docs/BUILD.md).

## Status

**Phases 0, 1 and 6 are complete; Phases 2 to 5 have delivered everything unblocked** (see [ROADMAP.md](Docs/ROADMAP.md)). ADE reads OFS and FFS on DD, HD, 5.25-inch and extra-cylinder floppies, on hardfiles, and on RDB-partitioned hard disks with blocks of 512 bytes to 4 KB — plain or gzip-wrapped, since an ADZ mounts exactly as the ADF inside it. All eight dostypes are identified and hashed correctly, including the international variants, and directory caches (`DOS\4`/`DOS\5`) are read and cross-checked against the directories they describe. It lists, extracts, resolves hard links, and reports volume health including a bitmap cross-check.

On top of that: extended ADFs read *and* write, with raw MFM decoded and the reconstruction always declared; SCP flux captures are read; `batch` verifies a 4652-image corpus in 5.5 seconds at 9 MB; `identify` names 98% of it from TOSEC datfiles; `diff` and `consolidate` compare and merge repeated dumps; `convert` moves between containers and refuses lossy pairs outright; `carve` recovers files nothing points at, graded by what confirms them; and a Qt6 GUI browses several images at once, previews and decodes their files, maps where every block goes, extracts by drag, and searches every one of them. Programs and boot code can be read as 68000 assembly in their own tab, checked against GNU objdump on 31 million real instructions.

**Hard disks are handled as floppies are (Phase 6, F-038).** A hardfile or a partitioned disk is created, filled, edited, repaired, undeleted, carved and converted from the CLI, the ABI and the window; partition tables are created and edited — partitions added, deleted, renamed, given a boot priority, reformatted and grown into unused space with their files — and the window shows a disk's partitions and free space in one table, as HDToolBox does. Partitions out to standalone hardfiles and back, HDZ included.

Measured rather than asserted:

- **4652 real images** read with zero crashes — including 11 that crash ADFlib.
- **99.36%** byte-identical agreement with ADFlib on extracted file contents (3875 of 3900 files). Every difference is attributed to a recorded disagreement (D-012) or to genuine damage on the disk.
- **AmigaDOS itself checks what ADE writes** (D-023): Workbench 3.1 booted in FS-UAE mounts every kind of disk ADE makes and edits — floppies, hardfiles, partitioned disks, larger blocks, grown partitions — reads ADE's files and writes its own, which ADE reads back. A disk Workbench 3.1's own HDToolBox partitioned opens and edits cleanly. It found bugs no reader could, such as a formatted disk that crashed the Amiga that booted it (BUG-023).
- **The fuzz harness** — 15 targets, 257,000 cases by default — runs on every push with zero failures. AV-004 is enforced by the type system, not by discipline: `read_block` takes a `ValidBlock`, which only `Geometry::validate` can construct.

**What is left is blocked on material, not effort.** DMS waits on files to test against (D-009); LNFS on anything that can check it (D-013); virus signatures on a signature set that can be checked at all, which is why ADE reports bootblock text and draws no verdict (D-014); timing-level copy protection on real protected originals; and in-app Greaseweazle capture and write-back on a physical board (F-005, F-006).

The two decisions that gated all implementation were settled on 2026-08-21:

- **D-001 — stack.** Rust core exposing a C-ABI bridge, with a Qt6 GUI over it from Phase 5. Memory safety and the untrusted-input mandate (D-006) are the same decision, and a Cargo workspace makes the "no module spans two layers" invariant a matter of the dependency graph rather than of review.
- **D-002 — ADFlib.** Reimplement OFS/FFS/RDB in Rust rather than wrap the C library, using ADFlib as a **black-box differential-test oracle** — run as a separate binary, never linked, source not read. A segfault inside wrapped C is uncatchable from Rust, so wrapping would make F-001's "zero segfaults across the fuzz corpus" unclaimable. Licence freedom is preserved as a side effect.

The licence followed from D-002 and is settled: **Apache-2.0** (D-011). D-010 (fixture provenance) is settled too: fixtures are generated, never committed, and the oracle validates the generator as well as the parser. **D-009** (xDMS's role) remains accepted-but-blocked — on test material rather than on a decision. See [DECISIONS.md](Docs/DECISIONS.md) and [ROADMAP.md](Docs/ROADMAP.md).

## Formats

| Layer | Formats | Today |
|---|---|---|
| Floppy images | ADF (DD 880 KB / HD 1.76 MB / 5.25-inch 440 KB, and 81–83-cylinder), ADZ, extended-ADF | reads and writes |
| Hard-disk images | HDF up to 4 GB, HDZ, RDB multi-partition with blocks of 512 bytes to 4 KB | reads and writes, partition tables included |
| Compressed | gzip wrappers (ADZ/HDZ) | reads and writes |
| Compressed | DMS (all modes, including encrypted) | **recognised, not read** — D-009 |
| Flux | SCP | reads |
| Flux | IPF (read-only, optional, licence-gated) | **recognised, not read** — C-003, D-007 |
| Filesystems | OFS and FFS across all eight dostypes, INTL and dircache variants | reads and writes six; `DOS\6`/`DOS\7` below |
| Filesystems | LNFS long filenames (`DOS\6`/`DOS\7`) | **not implemented** — D-013 |

ADE **cannot create IPF** — authoring is closed (SPS-only), so the open flux write path is SCP and extended-ADF (C-003, D-007). Some DMS images are known-bad and will not round-trip; ADE fails loudly rather than emitting a silently-bad ADF (C-004).

## Architecture at a glance

A strict layered pipeline, each layer a separately-testable module behind an interface seam, so that no component can accumulate responsibilities across layers — the god-class failure the Atari Disk Engine suffered (D-003).

```
catalogue / export  →  object model  →  filesystem  →  block  →  track / MFM  →  flux
```

Data flows upward on read and downward on write. A container front-end normalises ADF/ADZ/HDF/HDZ/DMS into the block layer, so the upper layers never see compression or wrapping. One core library API is the single seam both the CLI and the Qt6 GUI consume.

Full detail in [ARCHITECTURE.md](Docs/ARCHITECTURE.md).

## Repository layout

```
Amiga-Disk-Engine/
├── README.md          This file — project landing page.
├── LICENSE            Apache-2.0 (D-011).
├── NOTICE             Attribution; records that ADE has no third-party code.
├── Docs/              Documentation set (see index below).
├── Cargo.toml         Workspace manifest; the lint set encodes the invariants.
├── clippy.toml        C-001 enforcement: byte-order conversion is ade-endian's alone.
├── src/               Core engine, one crate per pipeline layer.
│   ├── endian/        Big-endian ↔ host conversion. The only place it happens (C-001).
│   ├── flux/          SCP, extended-ADF, optional IPF-read, hardware isolation.
│   ├── track/         MFM encode/decode, sync words, gaps.
│   ├── block/         512-byte blocks, checksums, bitmap, bounds-checked access.
│   ├── filesystem/    OFS/FFS mount, dostypes, directory traversal, RDB partitions.
│   ├── object/        Files, directories, links, comments, metadata, salvage.
│   ├── catalogue/     Content hashing, dataset matching, reporting, export.
│   ├── container/     Front-end normalising ADF/ADZ/HDF/HDZ/DMS into the block layer.
│   └── api/           The core library seam consumed by the CLI and GUI.
├── cli/               Command-line front-end.
├── bridge/            The C ABI (ade.h), the only crate that may write `unsafe`.
├── gui/               Qt6 GUI (Phase 5).
├── tests/
│   ├── fixtures/      A manifest only: every disk a test needs is generated (D-010).
│   ├── fuzz/          Fuzz harnesses and malformed-input corpus.
│   ├── unit/          Per-layer tests.
│   └── integration/   Cross-layer and end-to-end tests.
└── tools/             The D-003 layering check, and the fixture generator.
```

Each `src/<layer>/` directory is a crate (`ade-endian`, `ade-block`, …), and the crate dependency graph *is* the architecture: layers depend downward on abstractions only. `ade-block` defines the `BlockSource` seam; `ade-container` and `ade-track` implement it; so `ade-block` depends on neither. `ade-core` is the one crate permitted to know every layer, and the front-ends see only `ade-core`.

Two invariants are enforced by the build rather than by review:

- **C-001** (one byte-order module) — `clippy.toml` disallows `u32::from_be_bytes` and its siblings everywhere except `ade-endian`.
- **D-003** (no module spans two layers) — [`tools/check-layering.py`](tools/check-layering.py) declares each crate's permitted dependencies and fails CI on any deviation, so widening the graph is a deliberate, reviewable edit.

## Building

A Rust core with a Qt6 GUI over a C-ABI bridge — the "Pontus pattern" (D-001). Linux (x86-64) is the primary target; Windows and macOS come later. `cargo build --workspace` builds the core, the CLI and the bridge; the GUI builds with CMake, which runs Cargo for the bridge itself.

Neither oracle is a build dependency. ADFlib, under D-002, is a black-box differential-test oracle run as a separate binary; AmigaDOS in FS-UAE (D-023) needs a Kickstart ROM and Workbench disk you supply. Each suite skips rather than fails without what it needs.

Full commands, the lint set and why each lint is there, in [BUILD.md](Docs/BUILD.md).

## Documentation

| Document | Contents |
|---|---|
| [FEATURES.md](Docs/FEATURES.md) | Capability list F-001…F-041, with priorities and acceptance criteria |
| [ROADMAP.md](Docs/ROADMAP.md) | Phased plan, Phase 0…7, referencing feature IDs |
| [ARCHITECTURE.md](Docs/ARCHITECTURE.md) | Layered pipeline, module responsibilities, invariants |
| [DECISIONS.md](Docs/DECISIONS.md) | Design-decision log D-001…D-024, with reversal conditions |
| [SPEC.md](Docs/SPEC.md) | Disk and filesystem format reference; constraints C-001…C-008 |
| [ATTACK_VECTORS.md](Docs/ATTACK_VECTORS.md) | Failure modes for untrusted input, AV-001…AV-005 |
| [BUILD.md](Docs/BUILD.md) | Environment, toolchain, build commands, and the oracles' setup |
| [BUGS.md](Docs/BUGS.md) · [IMPROVEMENTS.md](Docs/IMPROVEMENTS.md) | In-repo bug and refactor catalogues |
| [CHANGELOG.md](Docs/CHANGELOG.md) | Version history |
| [CLAUDE.md](Docs/CLAUDE.md) | Handoff contract for AI-assisted sessions |

## Scope

ADE is a disk and filesystem tool, not an emulator. It does not emulate the Amiga CPU or chipset, and it **never executes code found on a disk image** — bootblocks included. Use WinUAE or FS-UAE for execution. IPF authoring is out of scope permanently; modern journalling filesystems (SFS, PFS) are a read-support candidate, not a v1 commitment — today ADE names such a partition and can reformat it as AmigaDOS, but does not read it.

## Licence

**Apache-2.0** — see [LICENSE](LICENSE) and [NOTICE](NOTICE).

The choice was coupled to D-002: wrapping ADFlib would have propagated GPL. D-002 landed on reimplementation, so no obligation is inherited and the licence was a free decision — Apache-2.0 was chosen for its explicit patent grant (ADE implements reverse-engineered and in places proprietary formats), its standing with institutional adopters, and the `NOTICE` convention for attribution. Recorded as **D-011**; **D-008**, which deferred the choice, is discharged.

`NOTICE` records that ADE contains no third-party code, and that ADFlib is a black-box test oracle rather than a dependency.

Two licence surfaces sit outside this: the optional CAPS library for IPF-read remains restrictively licensed and compile-time-gated (C-003), and D-009 may reopen the question when DMS is taken up. Separately, **D-010 decides what may be committed: no disk image, ever** — most Amiga images are copyrighted, so every disk a test needs is generated in code, and `.gitignore` refuses disk-image extensions repository-wide.
