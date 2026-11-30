# Improvements

Catalogue of code-quality improvements, refactors, and architectural changes proposed during development. Per Maintenance Rule 8, improvements are logged here when noticed, not silently applied. The author decides whether to apply, defer, or decline.

This is the dual of [BUGS.md](BUGS.md): bugs are broken; improvements work but could be better.

Status vocabulary: suggested | applied | declined | deferred.
Effort vocabulary: trivial | small | medium | large.

> First entry logged 2026-08-22. Use `IMP-001`, `IMP-002`, … sequentially. Every entry needs a **Trade-offs** field, or it is a feature request, not an improvement candidate.

## Suggested

## Applied

### IMP-033 The song player's edge cases rest on ProTracker's source as recalled, not on ProTracker
**Status:** applied
**Effort:** large
**Found:** 2026-11-29, measuring the song player (F-033) against libopenmpt and libxmp.

**Where:** [src/object/src/replay.rs](../src/object/src/replay.rs) — the note lookup in `tuned` and `note_of`, and the effects it does not play.

**What it does.** Where a reading has to be chosen, the player follows ProTracker 2.3's replay routine as it is recalled here, which no oracle on hand runs: a note whose period is not in the table is played as the first table period at or below it (124 as 120), and an arpeggio after a fine slide starts from the note that rule finds (C-1 slid to 855 arpeggiates from D-1). libopenmpt and libxmp both turn periods into notes when they load a module, taking the nearest (124 as 127), and on the one corpus module that leans on these — Flashback's `music/desinteg`, a sound effect — the three players disagree with each other, ADE's spectra agreeing with libopenmpt's at 0.75 where every other module agrees at 0.95 or better. Not played at all: `E3x` glissando and `EFx` funk repeat, which no corpus module was measured using; and Paula's shortest period, below which the hardware cannot fetch samples fast enough, is not modelled.

**What would be better.** ProTracker itself as the oracle, as AmigaDOS is for the filesystem (D-023): ProTracker 2.3 playing a built module in FS-UAE, its output recorded, and compared with ADE's on the cases above — which would settle each of them by the program that defined them, not by either library.

**Trade-offs.** FS-UAE would have to record what Paula plays, which the harness does not yet do, and ProTracker driven without a person — loading a module and pressing play from a script. Every disagreement found is on files that lean on a quirk, which are few; music that sticks to table notes and ordinary effects already agrees with libopenmpt at a median of 0.999 in loudness and in spectra.

**Applied 2026-11-30, and better than proposed.** No recording was needed, nor ProTracker driven by hand: the corpus holds ProTracker 2.1A's replay routine itself — `PT-Play_2.1a.s`, "Protracker V2.1A Playroutine", Peter Hanning 1992, in `Protracker/Docs` on *ProTracker v3.61*'s disk. `src/api/tests/protracker.rs` cuts it out at run time, sends its writes to Paula's registers into memory, assembles it with vasm into a program that calls it once a tick and logs what it told Paula (`protracker/driver.s`), runs the programs on Workbench in FS-UAE, and compares each log with ADE's player tick by tick: every channel's period and volume registers, every note's start, position and length, and its loop. The routine settled the readings this entry named — a period between notes plays as the next table period at or below it, 124 as 120, as ADE had it and libopenmpt and libxmp do not; an arpeggio after a fine slide arpeggiates from the note that finds — and found four bugs: the period tables themselves (BUG-038), registers rewritten where ProTracker keeps them (BUG-039), samples not played as Paula plays them (BUG-040), and the remaining edge readings (BUG-041), all fixed. With them, **all 302 corpus modules that set no tempo agree with the routine on every tick**, as do ten modules built for every effect and quirk; and breaking a table entry, the period kept through an `E` command, or a loop from 0 each fails the built modules.

A game's copy came first: *Roton*'s disk ships its source with an earlier ProTracker 2 routine in it. Its tone portamento searches its table from an address left over from the effect number — odd on a 68000 — which ProTracker cannot have done; *Arazmax*'s deleted blocks hold the same. A copy is evidence of what that copy does; the program's own disk is the reference.

Left as the routine has it, and said in `replay.rs`: 2.1A's tone portamento steps 37 periods a finetune through tables of 36, and its first slide after starting moves by nothing — later versions changed both. Not modelled: what an arpeggio reads past the last table (the routine's own variables), and Paula's shortest period. Tempo (`F20`–`FFF`) is the CIA routine's; the routine here, the vertical-blank one, reads every `Fxx` as a speed, so modules that set a tempo are left out of the comparison.


### IMP-032 A partition that holds no AmigaDOS volume cannot be formatted, from any surface
**Status:** applied
**Effort:** small
**Found:** 2026-11-29, surveying what the window does on partitions (ROADMAP §Phase 6, The window).

**Where:** [src/api/src/edit.rs](../src/api/src/edit.rs) `Session::format` and `format_as`, which require a volume; the window's `updateEditActions`, which greys Format on such a partition.

**What it does.** A `PFS\0` or `SFS\0` partition, or one never formatted, is refused: `ade format --partition=DH1 [--type=ffs]` says *partition DH1 holds no volume ADE can mount*, and the window offers no Format on its row. The same is true of a floppy ADE cannot mount. Delete partition and Add partition in its cylinders reach the same place, as two steps and with the drive's other fields reset.

**What would be better.** Formatting writes a volume and reads none, so it could be offered wherever the table says a partition is — making an AmigaDOS volume of a partition HDToolBox left empty, or of one another filesystem had, in one step, keeping its table entry but for the dostype.

**Trade-offs.** It is the one edit that would be kept without the health report's before-and-after: there is no *before* to compare. The table's checks and the new volume's own report would have to stand in, as they do for Add partition. And a partition of a filesystem ADE cannot read holds data nothing here can see, so the confirmation must say so plainly.

**Applied 2026-11-29.** A partition with no volume ADE can mount is selected like any other; every file edit there is refused naming it (*partition DH1 holds no volume ADE can mount; format it*), and Format makes a volume of it. Nothing is read from the partition: the filesystem is the one asked for, or the one its table entry names when ADE writes that one — a `PFS\0` partition is refused until one is named — and the volume is named after the drive unless a name is given. The table entry is given the dostype with the bootblock, and the edit is the table edit Add partition makes: kept only if the table passes its checks and the new volume examines clean, and one step for Undo. From the command line, `ade format --partition=P [--type=T]`, which says the old contents are nothing ADE can read rather than that `carve` can find them; in the window, Format… on such a partition's row, its dialog saying ADE cannot read what is there and what its table names, and offering *the one its table names* only when that is a filesystem ADE writes. Checked by `a_partition_ade_cannot_read_is_formatted_and_nothing_else_is_done_there` and `aPartitionADECannotReadIsFormattedFromTheWindow`, both of which fail with the new path removed.


### IMP-031 The emulator tests leave every run behind, passed or failed
**Status:** applied
**Effort:** small
**Found:** 2026-11-24, clearing `/tmp`: 333 folders, 7.1 GB, all left by tests.

**Where:** [src/api/tests/amigados.rs](../src/api/tests/amigados.rs) `run_with` and `scratch`, and [cli/tests/find.rs](../cli/tests/find.rs) `disk`.

**What it did.** Each emulator run extracts Workbench into a folder of its own, and each test writes its disks into another; neither was ever removed, so a full run left some 30 folders and a few hundred megabytes, and every run more — 267 of the 333. `find`'s CLI tests cleared their folder only before using it, leaving one per test: 48. The other tests remove theirs at the end, which a failure skips, so what they leave is what a failure needs looked at — the reshape and in-place ones, during their own development.

**Applied 2026-11-28.** Both folders are held by a guard that removes them when the test passes and keeps them when it fails, printing where. A run that never leaves its marker returns no outcome, so its folder — the screenshot is in it — is kept as before. The other tests already behave so and are unchanged.

**Trade-offs.** The output of a passing run is gone; it was never read. A failure still keeps everything.

### IMP-030 The emulator sometimes stalls part-way through a large write to a partitioned hardfile
**Status:** applied
**Effort:** medium
**Found:** 2026-11-24: `amigados_reads_and_fills_partitions_ade_has_grown` timed out in a full run, and again in 1 of 8 runs alone.

**Where:** [src/api/tests/amigados.rs](../src/api/tests/amigados.rs), or FS-UAE beneath it.

**What happens.** The script runs — earlier files are copied out — and then stops inside a copy of 3 MB, with no requester, for as long as it is given. The bitmap of the volume being written is left flagged invalid, as any interrupted write leaves it. Measured with the same two copies on a 32 MB partitioned disk, 20 runs each: volumes ADE grew, 4 stalls; volumes ADE created at that size, 0; **volumes AmigaDOS's own `Format` made, 5**. So it does not need anything ADE wrote into the volumes; what the runs share is the table and the emulator. 0 of 20 against 4 and 5 may be chance or may be a clue, and the stalls were not shown to be at the same place.

**"Can't find SYS:Locale" is not a symptom.** It is on the screen of every run, since the Workbench disk has no `Locale` drawer. IMP-028 and the entry for it read it as the sign of booting the wrong disk; a screen showing only that says the script started, and nothing more.

**What would be better.** Know where it stalls: have the script write a marker after each command, and find whether it is the emulator's hardfile thread (uncached, or a different controller) or AmigaDOS. Until then a retry would hide a real failure, so there is none.

**Trade-offs.** Time in FS-UAE, for a fault in the test rig rather than in ADE; but D-024 part 2 makes this oracle the one partitioned writes rest on, and its reversal condition names a flaky harness.

**Applied 2026-11-24.** Reproduced outside the suite with a step file after each command, the emulator sampled and its threads traced at each stall. The Amiga is idle and the emulator alive — the screen refreshes, at a few per cent of a core — while its `filesys`, `hardfile` and `ide` threads all wait for work: a reply has gone missing somewhere between them and AmigaDOS. Every stall of the first kind was in a copy to or from the OFS partition, which makes the most separate transfers. With eight such copies a run, on volumes ADE made and never grew, 16 runs a side:

| | stalls |
|---|---|
| as the harness was | 4 of 16 |
| a background process that writes a file and waits, in a loop | 0 of 16 |
| a background process that only waits, in a loop | 0 of 16 |
| the hardfile on FS-UAE's IDE controller | 1 of 16, and twice as slow |

So growing had nothing to do with it, and the 0 of 20 above was chance. The harness starts the third: `S:awake`, which touches no disk, so it cannot make a write succeed that would have failed. **Why it works is not known** — FS-UAE's package here has no symbols, and it was not debugged further; a lost wake-up that any later task switch makes good would fit. It may be the cause of the older intermittent failure IMP-028 describes; that failure left nothing to tell.

### IMP-029 Reading a large image holds it whole, two or three times over
**Status:** applied
**Effort:** medium
**Found:** 2026-11-24, taking up what IMP-005 left: that entry stopped the window *keeping* the bytes of every open image, but every command, and the opening itself, still read them.

**Where:** [src/api/src/inspect.rs](../src/api/src/inspect.rs), [src/api/src/health.rs](../src/api/src/health.rs), the CLI's reading commands, the bridge's `ade_image_open`.

**What it did.** Inspecting or examining an image looks at a few blocks, but took the image as a `Vec`. On 500 MB every reading command peaked at 515 MB — `ls`, `info`, `extract` of one file — and `scan`, `find`, `specs` and `diff` at 1.03 GB, as did the window's open.

**Applied 2026-11-24.** Inspection and the health check borrow a `ByteSource` — bytes read by position — instead of owning a `Vec`, so the same code reads memory or a file. `Input` opens a file and chooses: up to 16 MB it is held, as before, and past that it is left in place if its blocks are its bytes; a compressed or flux container, or a pipe, is still held. `scan`, `find`, `specs` and `diff` read a megabyte at a time, overlapped so that nothing across a boundary is missed.

| 500 MB hardfile | before | after |
|---|---|---|
| `info`, `ls`, `extract`, `layout`, `disasm` | 515–518 MB, 0.23 s | 3–6 MB, 0.00–0.01 s |
| `check`, `batch` | 518 MB, 0.23 s | 7 MB, 0.01 s |
| `carve` | 516 MB, 0.58 s | 4 MB, 0.58 s |
| `scan` | 1,027 MB, 3.8 s | 4 MB, 3.2 s |
| `find` | 1,028 MB, 1.5 s | 5 MB, 1.1 s |
| `specs` | 1,027 MB, 6.9 s | 4 MB, 5.8 s |
| `diff` of two | 1,027 MB, 0.57 s | 5 MB, 0.25 s |
| `ade_image_open` | 1,039 MB | 15 MB, 11 of it the process measuring |

A 4,000 MB hardfile opens, lists, checks and scans in 3–4 MB. Checking an *empty* volume reads every free block to say whether it is a blank or a loader's, and block by block from the file that is a little slower than from memory: 0.57 s against 0.51 on 500 MB, 4.5 s on 4,000.

**Trade-offs.** A large image is a window, not a snapshot: changed while it is read, it is read as it changes, which is what IMP-005 accepted for the window. `scan`, `find`, `specs`' mount and `diff` fail rather than answer for part of a file. Small files keep the snapshot.

**Not part of it.** An edit still holds one copy of the disk — it checks its result before it is kept, and a saved image is written whole — and so do `convert`, `consolidate` and hashing, which need every byte. `image_damage` and `image_block_counts` now take an `Image`.

**How it is checked.** `src/api/tests/in_place.rs` asks everything of the same file held and in place — plain, partitioned, oversized, and every tenth corpus image with the three hardfiles — and at every alignment across a boundary. It was also run against the previous build's output, text and JSON, on three 500 MB hardfiles and the three Workbench ones: identical.

### IMP-028 The AmigaDOS harness locks hardfiles by unit number, which a script can repeat and a partitioned disk need not have
**Status:** applied
**Effort:** small
**Found:** 2026-11-18, growing partitions (F-038): a run hung on *Volume Grown is write protected*, which looked like a fault in ADE's dircache format until it was traced, by probing, to the script.

**Where:** [src/api/tests/amigados.rs](../src/api/tests/amigados.rs) `run_with`, which appends `C:Lock DH<n>: ON` for each hardfile after the script's commands, and the boot folder's FS-UAE entry.

**What it does.** Three traps, each met:
- **A drive locked twice hangs the Amiga** on a *write protected* requester — on OFS and FFS alike, though intermittently, so an early pass looked like evidence. A script that locks `DH1:` itself, as one naturally does after writing there, collides with the harness's own lock.
- **On a partitioned disk the harness's names are a guess.** It locks `DH1:` for the first hardfile; a disk whose partitions are named otherwise has no `DH1:`, and AmigaDOS asks for the volume — another requester, another hang.
- **A bootable partition at priority 0 ties with the boot folder**, and which Kickstart boots is not fixed: booting the partition runs nothing, and the run times out showing *Can't find SYS:Locale*. `ade create` makes the first partition bootable at 0, as HDToolBox does, so every test that boots such a disk depends on the tie-break; the table-editing and growing tests lower it to -5, and `amigados_mounts_and_fills_a_partitioned_disk_ade_creates` does not.

**What would be better.** `run_with` locks only drives the script has not, and for a partitioned hardfile by its partitions' own drive names, read from the table; and the boot folder is given a boot priority above any partition (`hard_drive_0_priority`), so no disk under test can win.

**Trade-offs.** The harness learns to read a partition table — ADE's own reader, which is the thing under test; the names it needs could instead be passed in by each test.

**Applied 2026-11-24, with the names passed in.** Each test gives `run_with` a hardfile and the drives AmigaDOS makes of it, rather than the harness reading them with the reader under test; every one is locked once, including second partitions the harness used not to know of, and a script that calls `C:Lock` itself is refused before the emulator starts. The boot folder has `hard_drive_0_priority = 4`: above any partition a test makes bootable, below DF0's 5 so that BUG-023's floppy is still offered first. The growing test no longer lowers `DH1`, and the table-editing test raises it to 3, so the guard does not rest on a tie falling well: with the priority line removed that test times out, and with it passes. `amigados_mounts_and_fills_a_partitioned_disk_ade_creates`, which failed intermittently, passed eight runs in eight; that its failures were the tie is inferred, not seen. *Corrected the same day: they may not have been. "Can't find SYS:Locale" is on every run's screen, and a stall that has nothing to do with booting was found (IMP-030). The priority is still needed — a partition above the boot folder does take the boot — but it is not shown to have fixed that failure.*

### IMP-027 A format, and an added partition, build a blank copy of the whole volume to read its blocks off
**Status:** applied
**Effort:** small
**Found:** 2026-11-17, sharing `format`'s block list with adding a partition (F-038).

**Where:** [src/api/src/edit.rs](../src/api/src/edit.rs) `quick_format_writes`, used by `Session::format_as` and `Session::add_partition`.

**What it does.** To know which blocks a quick format writes, and what goes in them, it formats a fresh volume of the same size in memory — `format::blank_named`, a `Vec` of the volume's full size — and copies the dozen or so blocks out. On a 1 GB partition that is 1 GB allocated for a few kilobytes of result, on top of the session's copy of the disk: the one-copy peak IMP-023 reached does not hold for a format.

**What would be better.** The formatter already knows its layout before it writes (`lay_out_bitmap`, the rootblock and cache positions): it could return the blocks it would write as a map rather than a whole image, and `blank_named` become that map laid into zeros.

**Trade-offs.** Two forms of one layout to keep in step; the test that a format lays out what `Format` does would need to cover both, or the map form would have to be the only one.

**Measured before applying, 2026-11-18: the premise was half right.** On Linux the blank volume never cost resident memory — a zeroed allocation is mapped lazily, and only the dozen blocks a format writes are ever touched — so `ade format` on a 500 MB hardfile peaked at 516 MB, one copy of the disk, and adding a partition on 600 MB at 618 MB. What it did cost was address space: under a 900 MB cap (`ulimit -v`, roughly what strict overcommit enforces, and what Windows' commit limit charges), the same format failed with *memory allocation of 524288000 bytes failed*. Applied anyway, by decision, for that.

**Applied 2026-11-18, as proposed.** The formatter writes through a sink — the whole volume for `blank_named` and `blank_into`, which `create` needs, or a map of only the blocks a format writes for the new `format::blank_blocks` — and `quick_format_writes` takes its blocks from `blank_blocks` instead of mounting a blank volume built for the purpose, so the two cannot disagree. Every reserved block is in the map, zeroed, so a format still clears the old boot area. `src/filesystem/tests/format_blocks.rs` lays the map over zeros and requires the whole format byte for byte, for all six filesystems on floppies, odd sizes and a 100 MB hard disk with a `bm_ext` chain. Under the 900 MB cap the format now succeeds, as does adding a partition under 1 GB; resident memory is unchanged at 516 MB.

### IMP-026 The partition-table check at open does not hold partitions to the cylinders the RDB reserves for them
**Status:** applied
**Effort:** small
**Found:** 2026-11-13, implementing D-024 part 3's table checks.

**Where:** [src/api/src/edit.rs](../src/api/src/edit.rs) `table_faults`.

**What it does.** A partitioned disk opens for editing only if its table is sound: checksums, each partition inside the disk and past the table's own blocks, no overlaps, unique names, and the chain faults the reader already reports. D-024 part 3 also names *inside the cylinders the RDB reserves for partitions* — the `RDSK` block's `LoCylinder`/`HiCylinder` — which `RdbInfo` does not carry, so it is not checked.

**What would be better.** Read the two fields into `RdbInfo` and check every partition against them.

**Trade-offs.** None worth the name; edits cannot write outside a partition in any case, so this guards against opening a table that is wrong, not against writing one. It matters more when ADE edits tables.

**Applied 2026-11-13, as proposed.** The RDSK reader takes `LoCylinder` and `HiCylinder` (offsets 0x88 and 0x8C), carried in `RigidDiskBlock` and `RdbInfo` with `CylBlocks`, and the table check refuses a partition lying outside those cylinders — measured in blocks, from the RDB's own `CylBlocks`, since a partition's cylinders are counted in its own geometry, which may differ — and a range that is none (`HiCylinder` below `LoCylinder`, or no blocks per cylinder). The JSON is unchanged. The one real partitioned disk on hand, Amiga Forever's `workbench-135.hdf` (cylinders 2–5), passes and opens for editing, and so does every generated device; a `HiCylinder` short of a partition's end, a `LoCylinder` past its start and a range that is none are each refused, in `partition_edits.rs`, and removing the check fails it.

### IMP-025 After every edit, the ABI handle copies the whole image three times
**Status:** applied
**Effort:** small
**Found:** 2026-11-13, reading `refresh` while making the ABI's edits take a partition.

**Where:** [bridge/src/lib.rs](../bridge/src/lib.rs) `refresh`.

**What it does.** To re-read the edited disk, `refresh` copies the session's bytes (`to_vec`), then clones that copy for the health report and again for the inspection, and keeps the first as the handle's `Image`. The session itself peaks at one copy since IMP-023; the window, through this, holds four for a moment after each edit — 4 GB at its 1 GB limit.

**What would be better.** The `_returning` forms the session uses (`examine_returning`, `inspect_returning`) lend the bytes and hand them back, so one copy for the handle's `Image` would do; or the handle could read through the session instead of keeping its own.

**Trade-offs.** The handle's `Image` is borrowed by volumes the window holds between calls (IMP-006), so it cannot simply borrow the session's bytes without a lifetime the ABI cannot express.

**Applied 2026-11-13, the first way.** `refresh` makes one copy of the session's bytes and lends it to the health report and then the inspection — `health::examine_returning` and `inspect_returning`, now public — each handing it back, and keeps it as the handle's `Image`. It also lets go of the handle's previous `Image` before building the new one, which had been a further copy held for nothing. Should either hand back bytes of a different length, which a session's plain image never gives them reason to, the session's own are copied again rather than the handle keeping something else. **Measured through the C ABI, one `ade_edit_mkdir` on a 300 MB hardfile: 925 MB peak before, 618 MB after**, steady over two runs. 618 MB is the session's copy and the handle's own, both already held when the edit begins — so an edit no longer raises the peak. Making those two one is the trade-off above, and stays open.

### IMP-024 On a partitioned disk, the window asks about free blocks holding data for the partition last edited, not the one about to be
**Status:** applied
**Effort:** small
**Found:** 2026-11-13, making edits inside partitions (F-038).

**Where:** [bridge/src/lib.rs](../bridge/src/lib.rs) `ade_image_free_blocks_holding_data` and `ade_edit_allow_overwriting_free_data`, which take no partition; [gui/src/MainWindow.cpp](../gui/src/MainWindow.cpp) `mayOverwriteFreeData`, which asks before an edit.

**What it does.** The session keeps the free-data guard (IMP-019) per partition, and both calls answer for the partition the last edit went to. The window asks *before* an edit, so on a hard disk where one partition is an emptied game disk and the edit goes to another, it can ask about the wrong one — or not ask. Nothing is lost: the engine still refuses the edit, and the refusal is shown, but the person gets an error where they should have had the question.

**What would be better.** Both calls take the partition selector, as every other call does since F-038.

**Trade-offs.** Two more signature changes to the ABI. The case needs a hard disk with a partition holding free data behind an empty root, which is rare on hard disks and absent from the material on hand.

**Applied 2026-11-13, as proposed.** `ade_image_free_blocks_holding_data` and `ade_edit_allow_overwriting_free_data` take the partition selector — an ABI change — and the session answers for any partition without selecting it (`Session::free_blocks_holding_data_in`, `allow_overwriting_free_data_in`), examining a partition the first time it is asked about and keeping the answer for when it is edited. The handle remembers which partitions were allowed and hands each to the session whenever an edit selects it, so consent given before the first edit still counts, and only where it was given. The window asks about the partition it is about to write to, names it (`DH1 on disk.hdf`), and remembers each answer per partition. On a partitioned disk, `ADE_WHOLE_IMAGE` counts 0 and is refused to allow, since it is no volume. `free_data_is_asked_about_and_allowed_per_partition` in `bridge/tests/abi.rs` holds it, on a device whose second partition is an emptied volume with data in free blocks; answering for the last-edited partition, as before, fails it, and so does consent for one partition reaching another.

### IMP-023 An edit still copies the whole image once, to be able to refuse itself
**Status:** applied
**Effort:** medium
**Found:** 2026-11-13, implementing D-024 part 7. History now keeps the blocks each edit changed, and the health check borrows the image instead of copying it — a `put` on a 500 MB hardfile went from 2.05 GB peak to 1.03 GB. What is left is one copy: the session makes each edit on `next`, a copy of the image, so that an edit the health check objects to leaves the session untouched.

**Where:** [src/api/src/edit.rs](../src/api/src/edit.rs) `Session::edit` and its siblings, and every function in [src/filesystem/src/edit.rs](../src/filesystem/src/edit.rs), which writes its planned blocks into the image it is given.

**What it does.** Two copies of the image at peak: the session's and `next`. For the window's 1 GB limit that is 2 GB; for a 4 GB hardfile from the command line, 8 GB.

**What would be better.** Every filesystem edit already plans its writes in full before placing any (`Plan::finish` returns them). If each returned that plan instead of applying it, the session could save the blocks it is about to overwrite, apply the writes in place, examine, and on a refusal put the saved blocks back — the history step and the rollback would be the same list. One copy of the image, whatever its size.

**Trade-offs.** Touches every edit function, including the two that work on a scratch copy internally (`move_entry`, deleting a linked object), which would need their two plans merged into one. The health check would examine the image in place, so a refusal has to restore it before anything else reads it — which is true of the session today only because nothing else holds it.

**Applied 2026-11-13, as proposed.** Every filesystem edit plans on a **`Draft`** — the image's bytes, borrowed, with the writes planned so far laid over them — and returns those writes; the session makes them in place, keeping the blocks they replace, examines the result, and on a refusal puts those blocks back. The kept blocks are the edit's step of history, so rollback and Undo are one list and nothing is diffed. A two-directory edit (a move, deleting a linked object) and a repair's chain of refiles plan their later steps on the same draft, which shows the earlier ones' writes — the scratch copies they made are gone. Each `…_in` function takes a draft; the old names remain as wrappers that draft and then write, so no caller changed meaning. Lookups mount the volume on the session's own bytes through an empty draft instead of an `Image` copied for the purpose, and undelete carves in place (`Session::deleted`, `carve_source`, `carve_one`). **On a 500 MB hardfile every edit command — `put`, `mkdir`, `rm`, `undelete`, `rename`, `mv`, `link`, `repair`, `format`, `wipe` — now peaks at 516 MB, one copy, where a `put` took 2.05 GB this morning; a `put` takes 1.7 s where it took 2.9.** Outputs match the previous build's but for datestamps. Writing a test for the refusal path found **BUG-029** — an edit leaving the volume unmountable would have been kept — fixed with it.

### IMP-022 An AmigaDOS run that times out says only that it did; the screen that would say why is gone
**Status:** applied
**Effort:** small
**Found:** 2026-11-12. `what_amigados_deletes_ade_puts_back_and_amigados_reads_again` hung in its first run — AmigaDOS writing files onto three floppies — twice in about eight runs, and passed every other time, including twice straight after with screenshots being taken, so the screen at the moment of the hang has never been seen. The other emulator tests have not hung since FS-UAE was stopped with TERM rather than KILL.

**Where:** [src/api/tests/amigados.rs](../src/api/tests/amigados.rs), `run`.

**What it does.** On a timeout the harness stops the emulator and fails with the last lines of FS-UAE's log, which say nothing about the Amiga's screen. Every hang met so far was a requester or a crash on that screen — *Please insert volume*, *Program failed* — and was diagnosed only by rerunning by hand and taking a screenshot, which an intermittent hang does not allow.

**What would be better.** Before stopping a run that has timed out, capture the FS-UAE window (`import -window`, when ImageMagick is installed; FS-UAE's own screenshot key otherwise) into the run's folder, and name the file in the failure. Kept with the run, so the next hang explains itself.

**Trade-offs.** One more optional tool, used only on a failure and skipped without it. **Not a retry**: a hang is how BUG-023 and BUG-025 showed themselves, and retrying a timed-out run would hide the next one. D-023's reversal condition — flaky runs make the tests opt-in — stays the remedy if the hangs turn out to be FS-UAE's and not ADE's.

**Applied 2026-11-12.** On a timeout, before the emulator is stopped, `run` finds the FS-UAE window by its title with `xwininfo` and saves it with ImageMagick's `import` as `timeout.png` in the run's folder; the failure names the file, or says why there is none — the tools missing, or `xvfb-run` drawing to a display nothing can see. Only the emulator's window is taken, never the screen. `a_run_that_times_out_keeps_a_screenshot_of_the_amiga` runs a script that waits ten minutes under a 25-second limit and requires a PNG named in the failure; the one it took showed the Amiga's shell mid-`Wait`, and a harmless *Can't find SYS:Locale* from the harness's assigns, which the Workbench disk has no folder for. The undelete test that had hung then passed five runs in five, so the screen of that hang is still unseen — the next one will leave it.

### IMP-021 `ade extract <image> <path> -` writes a file called `-` rather than to standard output
**Status:** applied
**Effort:** trivial
**Found:** 2026-11-12, writing F-012's CLI test: `ade extract back.adf Kept -` exited 0, printed nothing, and left a 24-byte file named `-` in the working directory — `cli/-`, which then went into commit 879d9e8 unnoticed and was removed the next commit.

**Where:** [cli/src/main.rs](../cli/src/main.rs), `extract`, which takes the third positional argument as a destination path without looking at it.

**What it does.** With no destination, `extract` already writes the file's bytes to standard output. Given `-`, the Unix spelling of "standard output" that `tar`, `gzip -c` and most tools a script writer knows accept, it treats it as a filename and creates `-` in the current directory, with exit 0. A script that expects the bytes on its pipe gets nothing, and a stray file appears wherever it ran.

**What would be better.** Read `-` as standard output, the same as no destination — including refusing `--format=json` with it, as that case already is refused. The other commands that take an output path (`--output=`, `extract --all <dir>`, `carve --all <dir>`, `convert <out>`) should get the same look: either `-` means standard output where a single stream makes sense, or it is refused with the reason, never taken as a filename.

**Trade-offs.** A file genuinely named `-` could no longer be written by passing `-`; it would need `./-`, which is the convention every tool that reads `-` already imposes. Commands whose output is an image (`--output=`) have no use for standard output, since D-018's atomic save renames a temporary file into place, so for those the honest answer is a refusal rather than a new meaning.

**Applied 2026-11-12.** `ade extract <image> <path> -` writes to standard output, as no destination does, `--format=json` with it refused as before. `-` anywhere ADE would write a disk image or a folder is refused before anything runs, exit 2, with the reason — `--output=-` on every command that takes it (the edits, `consolidate`, `batch`), `extract --all -`, `carve --all -`, `convert <in> -` and `create -` — since a saved image is written whole and renamed into place (D-018) and a folder is many files. `./-` still names a file called `-`. `cli/tests/dash.rs` runs each case with a scratch folder as the working directory and requires no file called `-` to appear; undoing either half of the change fails it.

### IMP-020 The export is written in Devpac's syntax, and has been assembled only by GNU `as`
**Status:** applied
**Effort:** small
**Found:** 2026-10-29, building F-036's export.

**Where:** [src/object/src/export.rs](../src/object/src/export.rs) and its corpus test, [src/api/tests/export.rs](../src/api/tests/export.rs).

**What it does.** `ade disasm --export` writes a `SECTION` per hunk typed `CODE`, `DATA` or `BSS` with `_C` or `_F` for chip or fast memory, `dc`/`ds`, `equ`, labels with colons and `$` hex — Devpac's dialect, which an Amiga programmer would reach for. The round trip that proves it rebuilds the program uses GNU `as` in MRI mode, because that is the assembler installed, and drops each `SECTION`'s type first, since MRI mode refuses `SECTION name,CODE`. So the bytes are checked on every corpus program, but nothing has checked that Devpac or vasm accept the source as written, nor that they make the same choices as GNU `as` — whether vasm shortens `move.l #1,d0` to `moveq` by default, aligns a `dc.l`, or reads `0(a0)` as `(a0)`. A rule GNU `as` did not need could be one vasm does.

**What would be better.** The same round trip with `vasmm68k_mot -Fhunk -devpac`, linking nothing — vasm writes an Amiga executable directly — and comparing its hunks with the original's. That also checks the section types and memory flags, which the GNU round trip cannot see.

**Trade-offs.** vasm is a new test-only tool to install, as objdump and GNU `as` are (D-002's bargain; neither is linked). Its optimisations are switched by options (`-no-opt`, `-opt-*`), so the test would fix the options it runs with, and the export's header would name them — a user with other options could get other bytes. Devpac itself runs only on an Amiga or under an emulator, and is not a candidate for an automated test.

**Applied 2026-11-08.** vasm 1.8i, built from its author's source (`http://www.ibaug.de/vasm/vasm.tar.gz`; the old `sun.hasenbraten.de` address is gone) as `vasmm68k_mot`, test-only like the other oracles. `every_exported_program_rebuilds_with_vasm` assembles each export straight to an executable and compares it with the original as the loader sees it — each hunk's kind, memory, the bytes it loads (the file's, then zeros to its size) and its relocations — twice: with `-devpac`, and with vasm's defaults. It skips without vasm (`ADE_VASM` or the path). **What it found:**
- **The export lost relocations** that the GNU round trip, linking every section at address 0, could not see: **1,479 of 3,936 programs** at first. Logged and fixed as **BUG-020**.
- **vasm optimises by default, Devpac's mode does not**: given `move.l #1,d0`, `add.l #1,d0` and `0(a0)`, vasm writes `moveq`, `addq` and `(a0)` unless told otherwise — though not `cmpi` for `cmp.l #`, which GNU `as` does. The export now starts with Devpac's **`OPT O-`**, so the source itself says to write every instruction as given; removing it fails 3,581 of 3,934 programs under vasm's defaults. GNU `as` in MRI mode refuses the line, and its test drops it, as it drops the `SECTION` type.
- **The section types and memory flags are right**: every `CODE`, `DATA`, `BSS`, `_C` and `_F` comes back as the hunk it came from. A hunk asking for both flags and an extra attribute long (`Memory::Extended`) is rebuilt as one for any memory, which the source cannot say otherwise.
- **Over the whole corpus, 2026-11-08:** all **39,348** exportable programs load from vasm's executable exactly as from the original, under both option sets, and still rebuild byte for byte under GNU `as`. Fifteen fewer than before: files none of whose hunks can be read, which are no longer exported.

Devpac itself is still untried; it runs only on an Amiga or under emulation.



### IMP-019 An empty volume whose free blocks hold a trackloaded game reads as an empty disk, and accepts writes over the game
**Status:** applied
**Effort:** small
**Found:** 2026-10-28, answering why some disks show no files.

**Where:** [src/api/src/health.rs](../src/api/src/health.rs), and the edits that allocate — `Session::add_file`, `make_dir` and `wipe` in [src/api/src/edit.rs](../src/api/src/edit.rs), with `wipe::free_space` in [src/filesystem/src/wipe.rs](../src/filesystem/src/wipe.rs).

**What it does.** Many games never use AmigaDOS: the bootblock starts a loader that reads tracks directly. Some of them still carry a valid, empty root directory, so that Workbench shows a named disk. Of the corpus's 4,653 images, 121 mount a volume with no entries. **On 86 of the 120 standard-size ones, 100 or more of the blocks the bitmap marks free hold data**. On 68 of those it is more than 1,000, and on several it is all 1,756. What the loader reads, it never asked AmigaDOS for. `ade check` calls such a disk empty and nearly unused — *Paperboy* (volume "3") is "2 blocks marked used, 0% full", with no warning.

The disks whose bitmap marks every block used are protected: ADE reports the blocks as orphaned and keeps them allocated (F-034). The disks whose bitmap marks the game free are not. **`ade put` of a 20 KB file onto *Paperboy* succeeded and overwrote 42 blocks of game data, and the health report afterwards was clean** — `Session::keep` refuses only *new* findings, and there was none to raise. `ade wipe --free` would zero the whole game, since the bitmap is trusted and nothing in the tree reaches the data.

**What would be better.** A finding — say `free-blocks-hold-data`, raised only on a volume with no entries — that counts the blocks marked free that hold something other than zeros, and says they are probably read by a trackloader. The edits that allocate or wipe free space would refuse on such a disk, or in the window ask first, with the finding's sentence as the reason.

**Trade-offs.** Free blocks holding data is normal: on 1,169 editable corpus disks, free space held something, mostly deleted files. Hence the condition "no entries". An empty volume can still be a user's disk whose files were all deleted, where writing is fine and the data is a forensic interest rather than a game. Telling the two apart — deleted file headers with valid checksums in the free blocks mean deletion; a bootblock with non-standard boot code means a loader — makes the finding more right and the rule longer. Refusing outright costs the user who knowingly reuses an old game disk as a blank, who can format it first. A new finding code is a schema bump (F-015). The threshold (how many blocks, which counts as data) wants measuring on the corpus before it is fixed, as IMP-012's did.

**Applied 2026-10-28, as proposed, with the trade-offs settled by measuring.** `free-blocks-hold-data`, a **warning** — as `orphaned-blocks` is for the games that mark their blocks used — on a volume with no entries; schema **1.18 → 1.19**, with `free_holding_data` in the bitmap object. **The threshold is one block**: what counts is not zeros and not one 32-bit word repeated, which is how formatters fill a disk (`DOS\0` on 46 corpus disks, `0xE5`, `0xFF`, `0xAA` and others), and with that excluded no empty corpus volume falls between none and 23. **Deleted files are told apart by what deleting leaves**, not by the bootblock, which did not separate them — *Starush* and *Hook* boot through the standard AmigaDOS code: a free block that is a header, extension, OFS data or dircache block with a valid checksum, or that a deleted file's header lists. When every block is one of those the report says so as `free-blocks-hold-deleted-files`, information. **They are told apart, not excluded**: the first version left them out of the count, and *Starush* disk 2 fell from 1,756 blocks to 7 — 1,755 of its blocks are what deleting left, a game mastered as files and then cleared — one stray block from losing its protection. Every block counts in both findings, and both hold the disk for edits. **Refused until told, not refused outright**: `--overwrite-free-data`, `ade_edit_allow_overwriting_free_data`, and a question in the window asked once per open disk. The guard covers the disk as opened, so a volume emptied by deleting in the session is never held. Over the corpus: **87 volumes, every one a game**, and the count unchanged by the deleted-file rule. Writing the tests found the deleted-file rule was needed: ADE's own delete tests emptied a dircache volume and raised the warning on the freed cache blocks. The walk through a deleted header's table and extension chain reads blocks nothing vouches for, so it carries a visited set and a cap, and `fuzz_free_blocks_left_by_deleting` plants checksummed headers with hostile tables and looping chains: 300,000 cases, no failure. `src/api/tests/free_data.rs`; SPEC §Writing into a volume.

### IMP-010 Half of ADE's write paths refuse to overwrite and half do not
**Status:** applied
**Effort:** small
**Found:** 2026-09-01.

**Where:** `cli/src/main.rs` — `convert` and `extract`, against `create` and `unpack`.

**What is inconsistent.** Measured 2026-09-01:

| command | writing over an existing file |
|---|---|
| `ade create out.adf` | **refuses** — "already exists, refusing to overwrite" |
| `ade extract img --all dir` | **skips** the file and reports it |
| `ade batch --convert --output=dir` | **skips** existing outputs |
| `ade convert in.adf out.adf` | **overwrites**, silently |
| `ade extract img path dest` | **overwrites**, silently |

The split is not random and there is a defensible rule inside it — a command that *generates* its target names should not clobber, and a command *given* a destination is being told where to write, as `cp` is. But `ade create out.adf` is given its destination too and refuses, so the rule as implemented does not hold.

**Trade-offs.** Making the two refuse costs a flag (`--force`) for anybody scripting a repeated conversion, and breaks any existing script that relies on overwriting. Making `create` overwrite is the wrong direction for a tool whose users are preserving disks. The third option — leave it, and document the rule as "explicit destination overwrites, generated name does not", with `create` as a deliberate exception because a blank disk is cheap to re-make and a wrong overwrite is not — is defensible but is a rule with an exception in it, which is how inconsistencies get justified rather than fixed.

**Why it matters now.** [[D-018]] settles the overwrite question for the write suite, and cites this entry: the suite's rule was chosen to be coherent with the *majority* of these paths rather than with all of them, because they do not agree with each other. Whatever is decided here should be decided for all five at once.

**Applied 2026-10-25 — every command that writes a file now refuses one that exists.** Measured again first, and the table above had gone stale:

| command | writing over an existing file, 2026-10-25 |
|---|---|
| `create`, `convert`, `mkdir --output`, `put --output`, `consolidate --output` | **refuses** |
| `extract --all`, `batch --convert`, `carve --all` | **skips** and reports |
| `extract img path dest` | **overwrote, silently** |

`convert` had moved to refusing with the write suite (b0fb2e1, 2026-10-12) without this entry being updated, which left single-file `extract` the only exception. Decided with the author: it **refuses** like the rest, exit 2 and *already exists, refusing to overwrite*, with **no `--force`** — it would be the first in ADE and would then be expected everywhere. To re-extract over a file, delete it first, or write to stdout (`ade extract disk.adf path > dest`), where the shell decides. The rule is now one sentence: *a command given a destination refuses one that exists; a command that generates its names skips and reports.*

`extract` and `convert` now write through `File::create_new`, not a check followed by a write — the check left a window in which something else could create the file, and the write would then replace it. `extract` also refuses before reading anything, so the answer does not wait on a large file. Tested in `cli/tests/edit.rs`: the existing file survives, a new name and stdout still work, and removing either guard fails the test.


### IMP-011 Three JSON documents are built in the CLI, where D-015's inventory cannot see them
**Status:** applied
**Effort:** small
**Found:** 2026-09-01, adding `carve`.

**Where:** `cli/src/main.rs` — `unpack` (F-024), `surface` (F-029) and `specs` (F-028) assemble `json::Value` inline. Every other document is built by the API (`layout::to_json`, `find`, `scan`, `health`, `inspect`, …) and inventoried in `src/api/tests/schema.rs`.

**Why it matters.** D-015's whole claim is that the JSON surface cannot change *quietly*: field names are inventoried, and altering the output fails a test that can only be silenced by editing the inventory and moving `json::SCHEMA` in the same commit. A document assembled in a front end is outside that mechanism entirely — its fields can be renamed with nothing failing. The three above were added without a schema bump, which is the visible symptom: the version says the surface did not grow, and it did.

Found 2026-09-01 while adding `carve`, which was written the same way and moved into `ade_core::carve::to_json` before it shipped, with an inventory entry and a bump to 1.10. The fix for the other three is the same move, three times.

**Trade-offs.** The pull is that a document with one caller looks like it belongs beside that caller, and moving it puts formatting concerns in the API crate. Against: the inventory is the only thing making F-015's stability promise real, and a mechanism with three exceptions is a mechanism people stop trusting. Moving them also changes no output, so it is verifiable by diffing the JSON before and after.

**Applied 2026-10-25.** The three documents are built by the API now — `Unpacked::to_json` (F-024), `Assembly::surface_json` (F-029) and `Specs::to_json` (F-028) — and each has its inventory test in `src/api/tests/schema.rs`, with input that fills every array so the element fields are listed too. The CLI builds no JSON of its own any more; `emit_json` is the only place it touches a `Value`. **No output changed:** `surface` on an extended ADF, `specs` on two disks and `extract --all` run twice (so the skipped list is filled) give byte-identical documents before and after, apart from the version. Renaming one field in the moved code fails its inventory test as a major change, which is the point. Schema **1.14 → 1.15**: no field moved, but the version now covers three documents it did not, which is the growth that went unrecorded when they were added.


### IMP-015 A root listed in its own hash table appears as an entry, and is not reported
**Status:** applied
**Effort:** small
**Found:** 2026-10-23, measuring IMP-012.

**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs) `list`, and [src/api/src/health.rs](../src/api/src/health.rs).

**What happens.** Found 2026-10-23 measuring IMP-012: on 8 corpus disks a slot of the root's hash table points back at the rootblock (block 880) — Billiards Simulator, Two-Up, Amiga Poker, Baby Bug, SkyChase, Mach 3, Oo-Topos and one more. The names involved are volume names like `Billiard from NightMaster` and `ACKERLIGHT 'The French Light'`, which reads as a cracker's signature: the volume shows up as an entry inside itself in a directory listing. ADE's `ls` does exactly that — a row of kind `volume` among the files — and `ade check` says nothing. Traversal is safe: the walk marks the root visited and does not descend (AV-001).

**What would be better.** `check` reports it once as `root-in-own-table` (info: it is a curiosity that breaks nothing ADE can see), and `ls` either omits the row or marks it for what it is, so the listing does not look like a disk containing itself by accident.

**Trade-offs.** Omitting the row hides something genuinely on the disk, which a forensic tool should not do quietly; marking it keeps the truth and costs a word. Measuring whether AmigaDOS's own `dir` shows it would settle what users of the time saw, and needs an emulator, which is out of scope.

**Applied 2026-10-25.** Measured again over every directory of the whole corpus: **7 of 3,606 volumes**, the seven named above — the entry's count of eight had no eighth disk behind it. Every one is the root's own table, never a subdirectory's, the root filed in slot 0 on five disks and 4 and 15 on the others — never the slot its name hashes to, so no lookup by name reaches it either.

- **`ade check`** reports **`root-in-hash-table`** (information), once per directory, naming the slot: *slot 0 of the root's own hash table leads to the rootblock, so the volume is listed as an entry of itself.* Named for the general case rather than `root-in-own-table`, because the check looks at every directory's table, though only the root's has one in the corpus. Schema **1.13 → 1.14** for the new code.
- **`ade ls` keeps the row and says what it is**: `volume … Come In Spinner   <- this volume itself, listed in a hash table`. Kept, because a forensic tool should not quietly hide something on the disk; marked, so it does not read as an accident. The JSON row was already `"kind":"volume"` and is unchanged.
- **The window had it as a folder.** The C ABI mapped a root entry to `ADE_ENTRY_DIRECTORY`, so the tree gave the row an expander, and opening it listed the disk inside itself — one level deeper on every click. It is now **`ADE_ENTRY_VOLUME`**, appended so no existing value moves; the row shows *volume* in its size column, a tooltip saying what it is, and no expander.

Tests: built cases for the finding and the listing, an ABI test for the kind, a GUI test for the row, and the corpus measurement held as a regression check. Mapping the root back to a directory fails both the ABI and the GUI test.


### IMP-016 Two entries with the same name in one directory are not reported
**Status:** applied
**Effort:** small
**Found:** 2026-10-23, measuring IMP-012.

**Where:** [src/api/src/health.rs](../src/api/src/health.rs).

**What is missing.** AmigaDOS cannot create two entries with one name in a directory — a name is how it finds them — but disks carry them. Found 2026-10-23 measuring IMP-012: 1869, Typhoon and Valhalla each hold a correctly filed file and a stale misplaced one of the same name (one of them 508 bytes against 536, so they differ), and TeleEpic II holds four entries named `T_____________`. Only one same-named entry can be opened by name; the rest are listed and unreachable, and nothing says which is which. IMP-012's check reports the misplaced ones; a duplicate filed in its *right* slot, behind another of the same name in the same chain, is reported by nothing.

**What would be better.** For each directory, group the listing by name under the volume's case folding (`names_match`), and report each group of two or more as `duplicate-name` (warning), naming the blocks and which one a lookup by name would reach — the first in its right slot's chain.

**Trade-offs.** One more pass over each listing, which the walk has already read. The value is that "which `startup-sequence` runs?" has an answer only ADE can give, and the stale one is often the interesting one.

**Applied 2026-10-25.** `ade check` reports **`duplicate-name`** (warning) for every group of two or more entries in a directory whose names match under the volume's case folding, naming the blocks and the one AmigaDOS opens — the first match down the slot the name hashes to, found the way AmigaDOS finds it, not by walking. When no copy is down that chain the finding says AmigaDOS can open none of them. Capped at 20 a disk with a summary line, like `entry-wrong-slot`. Schema **1.12 → 1.13** for the new code.

**Measured over the whole corpus first:** 11 groups on 5 of 3,606 volumes — the five disks this entry named. Three are a correctly filed file beside a stale misplaced copy: Typhoon's `tubes` (AmigaDOS opens header 957, not 968), 1869's `s/Startup-sequence.bak` (743, not 713) and Valhalla and the Lord of Action's `T/Command-0-T01` (388, not 219). The other eight — TeleEpic II's seven groups of placeholder names and Xenon 2's NUL-padded name — are reached by **no** lookup: every copy sits in a wrong slot, so `entry-wrong-slot` reports each copy and `duplicate-name` says they share a name. `Volume::duplicates` does the grouping in `ade-filesystem`; `src/api/tests/duplicate_names.rs` holds the measurement as a regression check and three built cases CI runs (a pair down the right chain, a pair in wrong slots, one entry reached from two slots). Mutation-checked: a lookup that never matches fails the first.

**It found a bug in ADE.** ADE's own path lookup took the first matching name in listing order, not what AmigaDOS opens, so `ade extract disks/Typhoon.adf tubes` read header 968 where an Amiga opens 957. Logged as **BUG-013**, and fixed the same day. *(Corrected 2026-10-25: this said the bug was confirmed by `unadf -p` returning different bytes. It was not — the two headers share one data chain, and the bytes differ because ADE and ADFlib read that damaged chain differently. BUG-013 records the real confirmation.)*


### IMP-017 Selecting a disk lays out its whole hex dump: 400 ms a click
**Status:** applied
**Effort:** medium
**Found:** 2026-10-23, measuring IMP-009.

**Where:** [gui/src/HexView.h](../gui/src/HexView.h) `HexPane`, and `MainWindow::fillVisiblePreview`.

**What happens.** Measured 2026-10-23 with IMP-009 applied: selecting a disk's own row with the Hex tab in front costs **401 ms**, nearly all of it `setPlainText` laying out a 56,000-line dump of an 880 KB floppy and the region highlighter colouring every line of it. A hard disk is capped at 4 MB of dump, about 1.4 s. A file costs 5.4 ms for the same reason at a sixty-fourth of the size.

**What would be better.** IMP-009's second half: a pane that formats and highlights only the lines on screen, from the bytes, as it scrolls — a `QAbstractScrollArea` painting rows on demand rather than a `QPlainTextEdit` holding a finished string. The cost becomes a screenful, whatever the disk.

**Trade-offs.** The current pane is a plain text document, and a great deal relies on that: selection that stays within one field (hex or ASCII), copying exactly what is highlighted, marking the characters a hex selection spells, the scroll-follow that marks the file on screen, the region tints. Each is tested, and each would need reimplementing in the new widget — which is why this is medium rather than small, and why it was split from IMP-009 rather than done with it. It also removes the 4 MB cap, which exists only because layout is slow.

**Applied 2026-10-25.** `HexPane` is now a `QAbstractScrollArea` that holds the bytes, or for a whole disk a reader over the image, and paints only the lines on screen: one engine read per paint, formatted and coloured as it is drawn. The scrollbar still counts lines, so the scroll-follow is unchanged. Measured with one harness over the same 30 corpus disks and their 455 root files, before and after:

| Selecting… | before | after |
|---|---|---|
| a disk's own row, Hex in front | 368 ms | **3.9 ms** |
| a file | 6.6 ms | **1.4 ms** |

The **4 MB cap is gone** for the hex view: a whole hard disk is shown to its last byte, up to the 4 GiB that eight offset digits can name. The text pane is still a `QPlainTextEdit`, so it keeps the cap, and now reads the disk only when its tab is shown. Everything the trade-offs listed was carried over and stays tested — field-clamped selection, copying, the mirror mark, null dimming, region tints, the scroll-follow — and a drag held past the edge keeps scrolling, which `QPlainTextEdit` had done for free. The GUI suite runs in 1.3 s instead of about 10.

**Two things the new pane needed that the old one had for free.** *Alignment:* a line is drawn in runs of one colour, and placed as strings the runs drifted off the character grid by however the font rounds its advances — 2 to 4 px by the end of a line, so the `|` of a line of nulls and of a line of data did not line up. Found in a screenshot, not by a test; glyphs are now placed on their columns explicitly, and a pixel test checks the columns of differently coloured lines agree (it fails against the string drawing). *A copy limit:* Select All on a whole hard disk is gigabytes, five times that as dump text. A copy takes the first 4 MB — what the view used to stop at, so no copy that worked before is cut — and the status bar says when it has cut one.


### IMP-018 The Amiga hardware names have not been reviewed one by one, as the instructions were
**Status:** applied
**Effort:** small
**Found:** 2026-10-23, asked whether the instruction review had covered everything.

**Where:** [src/object/src/hardware.rs](../src/object/src/hardware.rs) — `custom`, `cia`, `port_bit`, `vector`, `base`.

**What is missing.** The Assembly view's explanations (F-032) are checked two ways: an audit over every opcode word, and a reference table, `src/object/tests/m68k_explanations.txt`, of all 1,931 instruction forms reviewed line by line against the *M68000 Programmer's Reference Manual*. The hardware names those explanations quote are not. The reference table holds one example per instruction *form*, so it exercises a handful of addresses, not the tables; `hardware.rs`'s own two tests check about twenty addresses — DMACON, INTENA, the first and last colour, audio, bitplane and sprite registers, a few CIA registers, two port bits, ExecBase and two vectors — and the boundaries (odd offsets, the wrong CIA half, past `$1fe`). Every other custom-chip register name and meaning, the ECS/AGA markings, all thirty-two CIA registers' meanings, the sixteen port-bit meanings and the vector table were written from the *Hardware Reference Manual* and never checked against it entry by entry. A wrong name there is worse than none: the column states it as fact beside the code.

**What would be better.** The same mechanism the instructions have. A generated table, `src/object/tests/hardware_names.txt`, listing every address `hardware::name` answers for — each custom offset `$000`–`$1fe`, each CIA register on both chips, each vector and ExecBase — with its name and meaning, plus every `port_bit` and `base` answer; a test that fails when the table and the code disagree, regenerated with `ADE_BLESS=1`; and one review of the table against the *Hardware Reference Manual*'s Appendix A (register summary by address), its CIA chapter for the port bits, and the *M68000 PRM* for the vectors. A second, independent source is available without committing it: the NDK's `hardware/custom.i` and `hardware/cia.i` give each register's offset by name, so a local test (as the corpus tests are, D-010) can check every *name* against its *offset* mechanically, leaving only the meanings to read.

**Trade-offs.** The table is a few hundred lines to read once, and a second file to regenerate when a name is added. The NDK check covers names and offsets only — the plain-English meanings and the active-low port bits still need a person with the manual — and the NDK cannot be committed, so that half runs only where it is installed, like the corpus. Against: these are the explanations most likely to be read as authoritative, because they are the ones a reader cannot work out from the instruction.

**Applied 2026-10-25.** `src/object/tests/hardware_names.txt` lists every answer the tables give — all 256 custom offsets `$000`–`$1fe` including the 26 with no name, so a gap is reviewed as well as a name; all 32 CIA registers; the low kilobyte's vectors; the 16 port bits and the three bases — and `every_hardware_name_is_as_reviewed` fails when the code and the table differ (`ADE_BLESS=1` regenerates it). The NDK is not on this machine; **AROS's `hardware/custom.h` and `cia.h`**, an independent open-source transcription of the same structures, served instead, read locally and not committed. Every custom-register name agrees with AROS's offset for it, 229 of 229 that AROS names; the one AROS leaves as padding, `SPRHDAT` at `$078`, is in the HRM's ECS table. The CIA register order agrees exactly. Reading the meanings against the HRM corrected six: `STREQU` and `STRVBL` are strobes for horizontal sync *during* vertical blank (and equalisation), not "short frame vertical blank"; `BLTDDAT` and `DSKDATR` are DMA-only dummy addresses, not registers the processor reads; `VPOSR` also carries the long-frame bit; CIA-A's event counter counts 50/60 Hz ticks, which are not always vertical blanks; and bitplanes 7 and 8's pointers and data registers were not marked AGA. The port bits and vectors were right.

**Left unnamed, deliberately.** The HRM's ECS table also lists UHRES registers AROS pads over (`BPLHDAT` `$07a`, `BPLHMOD` `$1e6`, `SPRHPTH`/`L` `$1e8`, `BPLHPTH`/`L` `$1ec`). No program on a floppy uses them and nothing independent confirms them here, and an unnamed address shows as a number, which is never wrong.


### IMP-009 Previewing a file builds a 64 KB hex dump nobody can see
**Status:** applied
**Effort:** small
**Found:** 2026-08-29, separating the two halves of IMP-008's measurement.
**Where:** [gui/src/MainWindow.cpp](../gui/src/MainWindow.cpp), `showEntry` and `hexDump`.

**What works today.** Clicking a file fills the hex and text views. Correct, and at one click it is imperceptible.

**Why it could be better.** Measured over 30 images, selecting a **directory** takes 0.01 ms and selecting a **file** takes **3.6 ms** — three hundred and fifty times more. The engine read is under 0.05 ms of that, so essentially all of it is building the preview: `hexDump` formats up to 64 KB into roughly four thousand lines and three hundred kilobytes of `QString`, and **both** views are filled whether or not their tab is showing.

Two cheap halves suggest themselves before anything ambitious: fill only the visible tab, and format only what fits on screen rather than the whole 64 KB. The second is the real fix and needs the view to render on demand as it scrolls, which is a different widget rather than a smaller function.

**Trade-offs.** Rendering on demand means the preview is no longer a plain `QPlainTextEdit` holding a finished string, which is the simplest thing that can work and has been right so far. Filling only the visible tab is nearly free but means switching tabs does work that used to be already done — imperceptible either way at these sizes, which is rather the point.

**Not urgent, and the number is misleading on its own.** 3.6 ms is a click, not a corpus: it took selecting 1,478 files in a loop to make it visible at all. Unlike [[imp-008]], which compounded into 35 seconds because it was quadratic in the whole tree, this is linear and bounded by what one person can click. It is recorded because it was measured, not because it hurts.

**Applied 2026-10-23: the first half, and the measurement had grown.** Re-measured before changing anything, over 30 corpus disks and their 222 top-level files: a file selection had become **8.6 ms**, not 3.6 — the window has gained the map, the Assembly tab and the edit actions since — and almost all of it was still the preview: 3.3 ms setting the hex pane, 3.0 setting the text pane, 1.8 formatting the dump. Selecting a disk's own row was worse and unrecorded: **542 ms**, 382 of it the whole-disk hex pane and 131 the text pane, rebuilt on every click whichever tab was showing.

The hex and text panes now fill only when their tab is in front, and the other waits until it is brought forward. Same 30 disks, before → after:

| tab in front | file selection | disk-row selection |
|---|---|---|
| Hex | 8.64 → **5.44 ms** | 542 → **401 ms** |
| Map | 7.87 → **0.04 ms** | 542 → **1.1 ms** |

One ordering bug it exposed and fixed: a content-search hit scrolled the hex pane *before* switching to its tab, which with lazy filling scrolled an empty document. Three tests assumed a hidden pane held content and were changed to bring it forward first, as a person must; one now asserts the hidden pane is *not* built. They had also been naming the panes by position in `findChildren`, which does not keep creation order once widgets move into layouts; they now name them by type. The GUI suite runs in 10 seconds instead of 27 as a side effect. The second half — formatting only what is on screen — is what remains of the 401 ms, and is IMP-017.



### IMP-012 The health report does not check that each entry sits in the hash slot its name hashes to
**Status:** applied
**Effort:** small

**Where:** [src/api/src/health.rs](../src/api/src/health.rs).

**What is missing.** An entry filed under the wrong slot is invisible to every reader that *walks* a directory — ADE's listing, `ade check`, and `unadf -r` all visit every slot — and unreachable by every reader that *looks a name up*, which is AmigaDOS itself. Found 2026-10-11 by mutation: F-031's writer with its hash function inverted passed every test, including the health report, until the test learned to read the slot directly and to ask ADFlib for files by name.

**What would be better.** For each entry reached in a listing, check that `hash_name(name, ht, mode)` is the slot it was found under, and report `entry-wrong-slot` (warning) where it is not. It is the same check C-006 is about, applied to what is on the disk rather than to how ADE reads it.

**Trade-offs.** A new finding code is a JSON surface change (F-015) and a schema bump. It is also a finding that real disks may carry — written by tools with the dircache trap (C-006) — so the corpus should be measured before deciding its severity, and a non-zero count is an interesting result rather than noise.

**Applied 2026-10-23, measured first, and the measurement changed the story.** The entry guessed that writers with the dircache trap (C-006) would have left entries hashed with the wrong function. Over all 3,606 mounted corpus volumes and 180,761 entries: **30 misplaced entries on 6 disks, and not one fits the other hash function.** What they are instead is hand edits and damage — a stale duplicate left behind by a rename (1869, Typhoon, Valhalla), directory-art entries named `T_____________` (TeleEpic II, 22 of them), names full of NUL bytes (Xenon 2), and two singletons. ADFlib confirms the premise on a disk built for it: a file moved to a wrong slot is listed by `unadf -l` and cannot be fetched by name with `unadf -p`.
**`entry-wrong-slot`, a warning**: nothing is lost — ADE still reads the file — but on a real Amiga it is listed and cannot be opened. Reported with its path, its slot and the slot it should be in, and the C-006 sentence when the other function fits; capped at 20 a disk with a summary line. Schema **1.11 → 1.12** for the new code.
**The first version had a false positive, caught by checking a corpus hit against ADFlib.** Emetic Skimmer's `title.ilbm` was flagged as unopenable, and ADFlib opened it: slot 3's chain runs into slot 38's, so the entry sits in a wrong slot *and* down its right one, and a lookup finds it. The check now asks whether the entry's right slot reaches it, not which slot reached it first; a built test puts the duplicate in a lower slot, the order that fooled it, and fails on the old version.
**Two structures the measurement turned up are not this, and are logged separately**: a root listed in its own hash table (IMP-015) and duplicate names in one directory (IMP-016). `tests/hash_slots.rs` keeps the corpus measurement as a regression check — no C-006 mistakes, and misplacement under 0.1% of entries.


### IMP-014 A drop of twenty files is twenty undo steps
**Status:** applied
**Effort:** small

**Where:** `gui/src/MainWindow.cpp`, `addFiles`, over `ade_core::edit::Session`.

**What it does.** Each file or folder a drop copies is its own edit, so undoing a drop of twenty files takes twenty presses of Undo — and a drop that partly failed leaves the successful part as that many separate steps. Found 2026-10-11 writing F-031.

**What would be better.** A session-level group: `begin_group` / `end_group`, collapsing the snapshots taken in between into one undo step, exposed through the ABI. The window wraps each drop in one.

**Trade-offs.** One more piece of state in the session and two more calls in the ABI, for something a person meets only on multi-file drops. Against: a person who drops a folder by mistake expects one Undo to take it back, and twenty is how a tool teaches people not to trust its undo.

**Applied 2026-10-23, as proposed.** `Session::begin_group` / `end_group` (and `grouped` for Rust callers), `ade_edit_group_begin` / `ade_edit_group_end` in the ABI, and the window wraps each drop in one. Inside a group only the first successful edit saves an undo snapshot, so the step is "before the whole group". Three rules the tests pin: groups nest and only the outermost counts; a group in which nothing succeeded leaves nothing to undo, so a drop that was entirely refused is not a step; and undo or redo closes any open group, because a group left open would fold the next edit into the step just undone. A group can be opened before the handle's first edit creates its session; the handle carries the depth until then. Removing the window's grouping fails `oneDropIsOneUndo`.


### IMP-013 `cargo doc --workspace` writes two crates called `ade` into the same place
**Status:** applied
**Effort:** trivial

**Where:** `cli/Cargo.toml` (binary `ade`) and `bridge/Cargo.toml` (library `ade`).

**What happens.** `cargo doc --workspace --no-deps` warns `output filename collision at target/doc/ade/index.html`; one crate's documentation overwrites the other's, and under `RUSTDOCFLAGS="-D warnings"`, or a parallel build, it fails outright with a missing-file race. Present on `main` before F-031 — measured 2026-10-11 by documenting a clean checkout. CI does not deny doc warnings, which is why it passes.

**What would be better.** `doc = false` on the CLI's `[[bin]]` — a binary's rustdoc is never read, and the bridge's is the one that documents an API.

**Trade-offs.** None worth the name; the CLI's internal docs remain in its source.

**Applied 2026-10-22, after it broke CI.** The race fired on GitHub Actions for `f97aa6c`: `cargo doc` failed with `failed to remove directory target/doc/ade`. It had been passing by luck of timing, which is why the warning sat unlogged until this register entry and then sat suggested. `doc = false` on the CLI's `[[bin]]`; six cold runs of the CI doc step pass with no collision warning, and `target/doc/ade` is the bridge's API. **A warning that names a race is a failure that has not happened yet** — this one was printed on every CI run since the bridge was added.


### IMP-008 A directory expansion costs 9 ms, and it is not the bytes
**Status:** applied
**Effort:** medium
**Found:** 2026-08-29, measuring IMP-005 and needing a baseline to compare against.
**Where:** [bridge/src/lib.rs](../bridge/src/lib.rs) `with_volume`, and `Volume::mount` beneath it.

**What works today.** Expanding a drawer in the GUI lists a directory correctly and fast enough that nobody has complained.

**Why it could be better.** At scale it is not fast. Over 60 images and 3,827 rows, expanding every one takes **35 seconds** — about 9 ms each — and selecting every row takes 12 seconds. Neither figure moved when the image stopped being held in memory (IMP-005: 35.1 s against 35.5 s), so the cost is not the bytes and not the file.

What it is, most likely, is that every call through the ABI mounts a fresh `Volume`: `with_volume` re-reads the bootblock and rootblock, and the filesystem re-derives whatever it derives, once per directory listed and once per file previewed. IMP-006 removed the *container* rebuild from that path; the volume mount is what is left.

**Trade-offs.** Caching a mounted `Volume` on the handle means it borrows the `Image` in the same struct — self-reference, which is the thing IMP-006 was pleased to avoid.

**Applied 2026-08-29, and the guess was wrong.** Measuring first is what the entry said to do, and doing it found the cause somewhere else entirely.

| | |
|---|---|
| `Volume::mount` | **0.002 ms** |
| mount + `list(root)` | **0.017 ms** |
| one GUI expansion | **9.3 ms** |

The engine is five hundred times faster than the symptom. Nor was it the measurement harness: expanding with and without `processEvents` between rows gave 9.35 ms and 9.31 ms.

**It was one line of Qt.** The three fixed-width columns used `QHeaderView::ResizeToContents`, added on 2026-08-27 to stop the Modified column truncating to `1990-09-20 17:…`. That mode re-measures **every row in the tree on every insertion**, so the cost of expanding one drawer grows with the whole tree: quadratic, and invisible until there are thousands of rows.

| expanding 3,827 rows over 60 images | |
|---|---|
| `ResizeToContents` | **35,648 ms** |
| widths measured once from the content shape | **247 ms** |

**144× faster, with the column widths unchanged** — a datestamp is always nineteen characters, protection always eight, and a size on an 880 KB disk never exceeds seven digits, so the shape can be measured once with `QFontMetrics` instead of re-measured forever. Verified by looking: full timestamps, all eight flags, nothing truncated.

**The regression test is the widths, not the timing.** A timing assertion cannot catch this at fixture scale — 48 rows is far too few for a quadratic to show, and reintroducing the mode leaves it passing. The widths test fails, because `ResizeToContents` sizes to the content actually present and a fixture's short names are narrower than the widest value the column must fit. Both were checked by putting the bad mode back; the timing test was deleted rather than left to imply a guard it does not give.

**What this says about the entry.** It named a symptom and guessed at a cause, and said so. The guess was wrong in the most useful direction: the suspected fix — caching a mounted volume, with the self-reference that implies — would have bought two microseconds and cost a design.


### IMP-005 An open image is held whole in memory, so the GUI scales with images open
**Status:** applied
**Effort:** medium
**Found:** 2026-08-27, measuring the GUI's cross-image search against 400 corpus images.
**Where:** [bridge/src/lib.rs](../bridge/src/lib.rs) `ade_image_open`, and the `ade-core` open path beneath it.

**What works today.** Opening reads the file into memory and keeps it there for the lifetime of the handle. 400 floppy images opened in 580 ms and searched in 79 ms — but at **400 MB resident**, almost exactly the sum of their sizes. The CLI never notices, because `ade batch` reads one image, examines it and drops it; that is how a 4652-image corpus runs at 9 MB peak. The GUI does notice, because the whole point of the multi-image model is that every image stays open.

**Why it could be better.** A person cataloguing a collection may reasonably drop a few hundred floppies in, and a hardfile is not 880 KB — one 500 MB HDF is larger than the entire floppy corpus opened at once. The ceiling is not a floppy count, it is total bytes, and nothing currently reports approaching it.

**Trade-offs.** Memory-mapping or a windowed reader would cut resident size to what is actually touched, but both break the current guarantee that a decompressed container (ADZ, HDZ) and a plain one behave identically — a gzip stream has no seekable backing file, so one of them must stay materialised. It would also put I/O errors on paths that today cannot fail, which is a change to every signature that reads a block. The honest interim measure is far cheaper: report the total resident cost in the GUI and let a person see it climb.

**Partly addressed 2026-08-28 by IMP-006.** What is held is now the *assembled* image rather than the file, so a flux capture costs its 880 KB volume instead of its 30 MB of timings, and a compressed container costs what it decompresses to. Four captures fell from 153.6 MB resident to 36.8 MB. A plain ADF is unchanged, since assembled and raw are the same bytes — so the 400-floppy figure above still stands, and this entry with it.

**Not urgent.** 400 images is well beyond what the acceptance criteria ask for, and the failure mode is a slow machine rather than a wrong answer.

**Applied 2026-08-29.** `ade-container::FileSource` is a `BlockSource` that reads each block from the file when it is asked for, and `Image::open_lazy` uses it. The bridge opens that way, because a front end holds every image it opens; the CLI still opens eagerly, because it holds one and exits.

| 400 plain ADFs held open | before | after |
|---|---|---|
| resident | 364 MB | **12.9 MB** |
| on disk | 344 MB | 344 MB |

**28× less**, and now far below the images' own size rather than slightly above it: what remains is a file handle and an `Inspection` each, about 32 KB per image. What the operating system caches is its own affair, reclaimable and shared with every other reader of the file.

**It cost 1–3% of time, measured rather than assumed.** Over 60 images and 3,827 rows: expanding 35.1 s → 35.5 s, selecting 11.6 s → 11.9 s, searching 19 ms → 23 ms. The first figure looked alarming until it was compared — 9 ms per directory expansion is **pre-existing** and has nothing to do with where the bytes live. It is now [[imp-008]].

**No `unsafe` and no dependency.** Memory-mapping is the obvious answer and is unavailable twice over: D-006 forbids `unsafe` and the workspace has no dependencies, so every mmap crate is one or the other. Positional reads — `read_at` on Unix, `seek_read` on Windows — are safe, in `std`, and enough.

**The trade this entry predicted is real and is now tested.** An eagerly opened image is a snapshot; a lazily opened one is a *window*, and the file underneath it can be truncated or replaced. `src/api/tests/lazy.rs` pins both halves: the same answers while the file is whole, an error or an empty listing rather than stale content when it is not, and `Image::open` still indifferent to the file vanishing. That is why lazy is a separate call rather than the default — a front end holding many images wants it, and a command holding one does not.

**The entry's other prediction was wrong in a useful way.** It expected this to "break the current guarantee that a decompressed container and a plain one behave identically". It does not: `open_lazy` sniffs the container and falls back to reading whole for anything whose blocks are not its file — gzip wrappers, flux captures, reconstructions. The guarantee holds because the fallback is inside the call rather than left to the caller.


### IMP-007 Conversion logic lives in the CLI, where F-002 says it must not
**Status:** applied
**Effort:** small
**Found:** 2026-08-29, starting F-014's bulk-convert clause and discovering there was nothing for `batch` to call.
**Where:** [cli/src/main.rs](../cli/src/main.rs), `convert` and `encode_raw_mfm`.

**What works today.** `ade convert` reads the image, decides the target, checks the verdict, decompresses a gzip wrapper, encodes raw MFM where `--raw` is given, and writes the result — all inside the CLI. It is correct and it has worked since F-016 landed on 2026-08-25.

**Why it could be better.** `encode_raw_mfm` is sixty lines that derive a geometry, split an image into tracks, call `encode_track` per track and assemble an extended ADF. That is engine work, and **F-002's acceptance says in terms that no engine logic may live in UI code.** The layering check cannot see it: `ade-cli` is allowed to depend on `ade-core`, and this is a function *inside the CLI* using `ade-core`'s layers directly, which is a different thing from a cross-crate edge.

It became visible the moment a second caller wanted it. `ade batch` cannot convert a corpus without either calling into the CLI — impossible — or duplicating sixty lines of track encoding, which is how two implementations of one algorithm start.

**Trade-offs.** None worth the name: the move is mechanical, and `ade-core::convert` already owns the *decision* half of conversion (the matrix). Splitting the decision from the doing is the odd arrangement, not joining them.

**Applied 2026-08-29** as part of F-014's bulk-convert clause rather than separately, because the clause cannot be built without it. Recorded here rather than fixed silently (Maintenance Rule 8) — the point of the rule is that the change is visible, not that it must wait.


### IMP-006 The C ABI rebuilds the whole image on every call that reads it
**Status:** applied
**Effort:** small
**Found:** 2026-08-28, extending the bridge with partition support and reading the code it would sit beside. **Measured the same day**, and the measurement changed the entry — see below.
**Where:** [bridge/src/lib.rs](../bridge/src/lib.rs), `ade_dir_open`, `ade_walk_open`, `ade_file_read`, and `with_volume` beneath all three.

**What works today.** Each call that reads a volume does `Image::from_bytes(image.bytes.clone())`, because `AdeImage` stores the bytes while `Volume` borrows from an `Image`. It is correct.

**The clone is the smaller half.** `Image::from_bytes` also runs `assemble_container`, so what repeats per call is not a memcpy but the **whole container reconstruction**: an SCP has its 160 tracks of flux decoded again, an ADZ is decompressed again, an extended ADF is reassembled again. Every directory expansion, every file preview, every drag.

**Measured in the GUI, offscreen, on this machine:**

| set | per interaction |
|---|---|
| plain ADFs (880 KB) | ~16 ms to expand a drawer, ~20 ms to select a row |
| with 30 MB SCP captures | **~103 ms to expand, ~131 ms to select** |

That is the difference between a window that feels instant and one that does not, and it grows with the image. A 500 MB hardfile would copy 500 MB per click.

**When I logged this I wrote that it was "invisible on a floppy: 880 KB copied per directory expansion".** That was true and it was the wrong measurement — it accounted for the copy and not for the decode, which is the part that scales with how interesting the image is. Flux and compressed containers are exactly the images someone opens a *browser* for.

**Trade-offs.** The fix looks like storing an `Image` in `AdeImage` rather than a `Vec<u8>` — `Image::from_bytes` takes ownership, nothing else needs the raw bytes, so no self-reference is involved and no signature changes. What needs checking first is whether anything depends on the bytes outliving a mounted volume, and whether `Inspection` and `Image` can be held side by side without the borrow checker forcing one into an `Rc`. If it does force that, the cure is worse: a reference count in the one crate that writes `unsafe` is a lifetime question moved rather than answered.

**Deliberately not fixed inline** (Maintenance Rule 8). It was noticed while adding code next to it, which is when a cleanup is most tempting and least reviewed.

**Applied 2026-08-28.** `AdeImage` holds the mounted `Image` instead of the raw bytes, and the health count is computed once at open rather than per call. Nothing borrowed had to become reference-counted, which was the trade-off this entry was worried about: `Inspection` and `Image` are independent values and sit side by side without complaint.

| with two 30 MB flux captures open | before | after |
|---|---|---|
| expand 84 drawers | 8681 ms | **63 ms** |
| select 84 rows | 11023 ms | **1115 ms** |
| search across them | 839 ms | **1 ms** |
| drag out 12 files | 1276 ms | **0 ms** |

**And it cut memory rather than trading for it**, which is the opposite of what caching usually costs. Four 30 MB captures held 153.6 MB resident before and **36.8 MB** after — below the on-disk size, because what is now kept is the *assembled* 880 KB volume rather than the flux it came from. That improves [[imp-005]]'s figures for every container that is not already a plain ADF.

**The mounted image had to become optional**, and that is the part worth remembering. A container ADE cannot mount — a truncated file, an unrecognised format — still opens, because the container and the reason are exactly what a person wants from such a file, and a quarter of real images hold no AmigaDOS volume. The first version returned null there and would have made the GUI refuse to describe the very disks someone is puzzled by. `bridge/tests/abi.rs` pins it.

**The finding count is now cached**, so a second risk appeared: a cached number can quietly become a *different* number. The test checks it against `examine`'s own answer rather than against itself.


### IMP-004 The fixture generator cannot build file extension blocks
**Status:** applied
**Effort:** small
**Found:** 2026-08-24, writing a hardfile test whose file needed 82 data blocks.
**Where:** [tools/fixtures/src/lib.rs](../tools/fixtures/src/lib.rs), `Volume::add_file`.

**What works today.** Files up to 72 data blocks — about 35 KB on OFS, 36 KB on FFS — which covers every fixture written so far. Beyond that the generator asserts and says so, loudly:

```
fixture files must fit one header block; extension blocks are not built yet
```

**Why it could be better.** A larger file stores the overflow pointers in *file extension blocks*, chained from the header's `extension` field (SPEC §Files). ADE **reads** that chain — it is how `taterm1` on the Amigan Radio disk was recovered, following an extension block to seven more data pointers — but nothing can **generate** one.

So the extension-chain path in `read_file` is exercised only by real corpus disks. It has no fixture, which means no test on a fresh clone and, more importantly, **no oracle**: D-010's amendment turns on ADFlib being able to read what we generate, and we cannot generate this at all. The visited set guarding that chain against loops (AV-001) is likewise untested by fixture.

It also caps what can be tested on hardfiles, where multi-megabyte files are the normal case rather than an edge one.

**Suggested fix.** Allocate extension blocks in `add_file` when the data-block count exceeds the hash-table size: `T_LIST` primary type, `parent` naming the file header, the reversed pointer table as in the header, and `extension` chaining onward. Then generate a file spanning several and cross-check it against `unadf`.

**Trade-offs.** More generator surface to keep correct, and the generator is already the thing BUG-004 and BUG-006 were found in — each new structure is somewhere else a fixture can be quietly wrong. Against that: it is the only way to bring the extension path under the oracle, and a reader path validated by neither fixture nor independent implementation is exactly what D-010 exists to prevent.

**Related.** D-010, AV-001, SPEC §Files.

**Applied 2026-08-24.** `add_file` allocates one extension block per group of pointers beyond the header's table, chains them through `extension`, and numbers `seq_num` and `next_data` across the whole file rather than per header block — the file-wide numbering being what `read_file` already assumed.

**Validated against ADFlib.** A 200 KB file spans six extension blocks past the header's 72 pointers, and both readers extract it byte-identically, for OFS and FFS alike. The oracle test now covers eleven generated volumes and four content round-trips, two of them across extension chains.

**What it unlocked.** The visited set guarding the extension chain against loops (AV-001) had never been exercised by a fixture — only by whatever real disks happened to contain. Now `corrupt::extension_chain_loop` and `extension_chain_cycle` build both shapes, and the tests confirm each terminates with a reported cycle rather than spinning. Wild `extension` pointers (AV-004) and a chain block claiming the wrong primary type are covered too.

The two-block cycle matters separately from the self-loop: a "next != self" check catches the first and misses the second, which is the same reasoning that shaped the hash-chain tests.


### IMP-003 `walk` and `read_file` are bounded only by their visited sets
**Status:** applied
**Effort:** small
**Found:** 2026-08-23, by mutation-testing the fuzz harness — deliberately removing the visited set from `Volume::walk` to confirm the fuzzer would notice.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), `Volume::walk` and `Volume::read_file`.

**What works today.** Both terminate correctly on every input tried: 900,000 fuzz cases and a 4652-image corpus, with no runaway. The visited sets are right, and D-006 is satisfied.

**Why it could be better.** `walk` accumulates into an unbounded `Vec`, and its boundedness depends *entirely* on one `HashSet::insert` returning false. There is no second line of defence on the invariant AV-001 exists to protect. Removing that single call makes ADE allocate **28.8 GB** and take the host down with it — the same failure shape as ADFlib's 29 GB blow-up recorded in SPEC §Corpus observations, from ADE's own code.

`read_file` is bounded more loosely than it looks: extension-chain length × 72 pointers × block size, which on a floppy permits roughly 64 MB for a file that cannot exceed 880 KB.

Two consequences beyond tidiness. A genuine regression in the cycle detection would not fail CI, it would **exhaust the runner's memory** — the fuzz harness asserts on `walked.len()` after the call returns, which is exactly what would never happen. And the invariant cannot be mutation-tested without risking the developer's machine, which is how this was found.

**Suggested fix.** Give both a hard structural cap that does not depend on the visited set being right:

- `walk` stops at the volume's block count. A volume cannot contain more entries than it has blocks.
- `read_file` stops at the volume's total bytes. A file cannot exceed the volume that holds it.

Hitting either cap is a **fault to report**, not a silent truncation — it means the visited set failed, which is a finding in itself. `FileContents` already has somewhere to say so; `walk` would need a result type rather than a bare `Vec`.

**Trade-offs.** A redundant check is dead weight while the primary defence holds, and two mechanisms enforcing one invariant can rot apart — the cap could drift wrong and nobody would notice, because the visited set gets there first. Against that: the cap is two comparisons, it converts a host-killing failure into a test failure, and it is the difference between an invariant that is *tested* and one that is *asserted*. D-006 forbids unbounded allocation on a parse path; resting that on a single line, for the specific vector rated Critical, is thinner than the decision intends.

**Related.** AV-001, D-006, F-001, and SPEC §Corpus observations for the reference implementation doing exactly this.

**Applied 2026-08-24.** `walk` returns a `Walk` struct rather than a bare `Vec`, carrying `hit_limit`, and stops at three structural bounds that do not consult the visited set: entry count, pending-directory count, and **depth**. `read_file` stops at the volume's total bytes.

Depth was not in the original plan and turned out to be the one that mattered. Bounding the entry count is not enough: each path is built from its parent's, so a cycle makes the *strings* grow without bound — `a/b/a/b/a/b/…` — while the count stays comfortably inside its cap. The first version of this fix still reached 4 GB.

**It found a real vulnerability.** Chasing that remaining 4 GB showed it was not in `walk` at all: `read_file` reserved `Vec::with_capacity(byte_size)` from a `u32` read off the disk, so a crafted header made ADE allocate 4 GB before reading anything. Logged and fixed as **BUG-003**. The improvement was hardening; the bug it uncovered was live.

**Verified by mutation.** Removing the visited set now produces a clean test failure in one second, naming the seed:

```
seed 1: the structural cap fired on a deliberately hostile image
        — the visited set should have stopped it first (IMP-003)
```

Previously the same mutation allocated 28.8 GB and the kernel killed the session. That is the whole point: the invariant is now *tested* rather than *asserted*.

The fuzz harness asserts `!hit_limit` on mutated and hostile images, so the cap firing is itself a failure — it is a backstop, not a mechanism, and a walk stopped by the backstop means cycle detection broke.


### IMP-002 OFS data blocks are read without validating their headers
**Status:** applied
**Effort:** small
**Found:** 2026-08-23, from an oracle disagreement on a corpus of 4652 images.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), `Volume::read_file`.

**What was wrong.** For OFS, `read_file` took each data block's `data_size`, clamped it to the 488-byte payload, and copied from offset 24 — never checking that the block *was* a data block. An OFS data block carries `type == T_DATA (8)`, a `header_key` pointing back at its file header, and a `seq_num` counting from 1; none was examined.

On `A500+A2000 Systest v9.1 …[cr A-Ha].adf`, the file `instruments/thriller2.ss` has table entries past index 38 pointing at blocks holding raw audio: `type`, `seq_num` and `data_size` all read `0x6db66db6`. ADE clamped the absurd length to 488 and copied sample data as payload, silently, producing plausible output with no sign the structure had stopped making sense a third of the way in.

**Applied 2026-08-24.** `read_file` now checks each OFS data block against what the table claimed of it, and records what it finds in `FileContents::faults`.

Nothing is refused. The bytes are read regardless, because refusing to recover data is the one thing a forensic tool must not do (D-012); an oversized `data_size` is still clamped rather than trusted. What changes is that the doubt is visible.

Faults are **summarised by kind**, not enumerated — one real file has 18 zeroed blocks in a row, and eighteen identical lines would bury the finding. Coalescing is on the fault's discriminant rather than on equality, so twenty blocks each naming a *different* wrong owner still report as one cross-linking finding.

`is_complete()` now means full-length **and** structurally sound; `is_full_length()` preserves the old meaning, because the two are genuinely different questions.

**What it caught immediately**, on the two disks that prompted the entry:

```
taterm1: recovered 29768 of 38320 declared bytes — 8552 short
taterm1: data block is entirely zero (18 blocks, first at 1749)

instruments/thriller2.ss: not a data block: type 0x6db66db6, expected 8 (22 blocks, first at 33)
```

The first now explains *why* it came up short. The second was previously **silent** — it returned exactly its declared length and looked like a clean read.

**The noise worry was unfounded.** Across a 388-disk sample and 4128 extracted files: 20 files carry a structural fault (0.48%), on 10 disks. All four kinds occur in the wild, including cross-linked blocks and out-of-sequence numbering. Rare enough to be a finding rather than a flood.

FFS reports nothing here, having no data-block header to check — C-005's forensic asymmetry showing up in the tooling.

**Trade-offs (as recorded before applying).** Strictness risks rejecting data a lenient reader would recover, so these are reports and never refusals. The noise cost was the other worry, and measurement settled it.

**Related.** F-010, D-006, C-005, D-012.


### IMP-001 `ade ls` output is not machine-parseable
**Status:** applied
**Effort:** small
**Found:** 2026-08-22, while validating extraction across the corpus.
**Where:** [cli/src/main.rs](../cli/src/main.rs), `list`.

**What works today.** The listing is readable and correct: size, protection bits, datestamp, name, optional comment, aligned in columns.

**Why it could be better.** The columns are whitespace-separated and two fields contain spaces — the datestamp (`1990-09-20 17:10:20`) and, more awkwardly, Amiga filenames, which routinely contain spaces. Splitting on whitespace therefore cannot recover the name. I hit this writing a validation script and misread 4283 files as extraction failures before realising the parser, not the tool, was wrong.

F-015 commits to "a documented, versioned CLI and library binding suitable for automation, with stable exit codes and **structured output**". The exit codes are done; the structured output is not.

**Suggested fix.** A `--format` flag offering at least a machine-readable mode. Tab-separated with the name last is the cheap option; JSON Lines is the more useful one for F-014's batch reporting, and would suit `ade info` equally, whose evidence list and fault list are currently prose.

**Trade-offs.** A second output path is a second thing to keep correct, and committing to a schema early risks having to break it — which for a stability promise is worse than not having made it. Against that: the schema is easier to design now, while the only consumers are ADE's own tests, than after F-014 has scripts depending on the human format. Doing nothing means the scriptable surface F-015 promises does not exist, and anyone automating ADE will parse the human output and be broken by the first column change.

**Related.** F-014 (batch reporting needs machine-readable summaries), F-015 (the promise itself).

**Applied 2026-08-22.** A `--format=json` flag on `ade info` and `ade ls`, with `--format=text` remaining the default and explicitly documented as unstable.

`ls` emits JSON Lines — one object per entry, so a large directory streams rather than buffering. `info` emits a single object carrying its evidence and fault lists as real arrays instead of prose. Names are written as `\uXXXX` escapes, so output is **pure ASCII** and a Latin-1 filename round-trips losslessly: a name is a sequence of bytes on the disk, not text, and a consumer must be able to get the original bytes back.

Written with an internal `ade_core::json` writer rather than `serde`, keeping the workspace at zero dependencies. The scope is narrow — ADE emits JSON and never parses it — so the whole escaping surface is one function.

**Two things came out of doing it.**

Fault computation moved from the CLI into `Inspection::faults()`, with a typed `Fault` carrying a **stable code** alongside its message. The message is for people and may be reworded; the code is the contract. That also means the human and JSON outputs cannot drift apart about what is wrong with an image, and a future GUI inherits the same list.

It exposed a genuine bug: `ade ls --format=json disk.adf | head` **panicked**, because `println!` panics on a closed pipe. For a tool designed to be piped that is unacceptable. Restoring the default `SIGPIPE` disposition needs a `libc` call behind `unsafe`, which the workspace forbids, so all output now goes through an `emit` helper that treats a closed pipe as the ordinary end of a command.

**Verified** across all 4288 corpus images: 4288 `info` objects and 68,961 JSON Lines, every one parsing, zero non-ASCII bytes, zero malformed output.


## Declined

_None._

## Deferred

_None._
