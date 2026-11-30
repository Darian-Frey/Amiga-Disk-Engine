# Bugs

Catalogue of bugs discovered during development. Per Maintenance Rule 8, bugs are logged here when found, not silently fixed. The author decides whether to fix immediately, defer, or leave alone.

Status vocabulary: open | fixed | wontfix | deferred.
Severity vocabulary: low | medium | high.

> First entries logged 2026-08-22, from the SPEC research pass rather than from testing. Use `BUG-001`, `BUG-002`, … sequentially; reference from commits, CHANGELOG `### Fixed`, and ATTACK_VECTORS where a bug pattern warrants a new vector.


## Open

## Fixed

### BUG-042 Workbench 1.x's drawer records were named as icons
**Severity:** low
**Status:** fixed
**Found:** 2026-11-30, writing up F-040 Stage 2, by SPEC's own line on the format. **Fixed** the same day.
**Where:** [src/api/src/decode.rs](../src/api/src/decode.rs) `named_beyond_data`.

**What is wrong.** Stage 1 named every `$F34C` file called `.info` "a Workbench 1.x icon", of the icon kind — 1,727 corpus files. SPEC §What each file is already said what they are: Workbench 1.x's record of a drawer, a file called `.info` in it listing its files' names after a header (`ReadMe`, `10_10_Dinos` …). The survey and the plan read the magic and the name and did not read the line.

**What it costs.** 1,727 files shown with the icon kind's theme icon and called icons, which they are not; and the window tried to decode each as one for the tree, which failed quietly.

**Correct behaviour.** Data, as nothing else, but said in words: "a Workbench 1.x drawer record".

**The fix.** The kind is data and the words say what it is, in the tree and the Decoded tab; only a file called `.info` — not `Disk.info` — is one. `kinds.rs` holds the icon count at 12,826, every icon ADE decodes.

### BUG-041 The song player's readings of ProTracker's edge cases were wrong or missing
**Severity:** low
**Status:** fixed
**Found:** 2026-11-30, by ProTracker 2.1A's own replay routine run in FS-UAE (IMP-033). **Fixed** the same day.
**Where:** [src/object/src/replay.rs](../src/object/src/replay.rs).

**What is wrong.** Where F-033's player had to choose a reading it followed ProTracker's source as recalled, and some recollections were wrong or absent: an arpeggio past the last note held at B-3, where ProTracker reads on into the next finetune's table (C-2 arpeggiated up from period 120 plays 802 and 637); tone portamento found its note in its own finetune's table, where 2.1A steps 37 periods a finetune through tables of 36, and one note lower for a negative finetune; the song's first slide moved, where 2.1A's slide mask starts at 0 and moves it by nothing; `E9x` on a row's first tick with no note did not retrigger; and `E3x` glissando and `EFx` invert loop were not played at all.

**What it costs.** Pitch and timbre a little off on modules that lean on these — few, and mostly sound effects.

**Correct behaviour.** As ProTracker 2.1A's routine does each.

**The fix.** Each is now the routine's, and each is a case in `protracker.rs`'s built modules, compared with the routine tick by tick. 2.1A's portamento stride and first slide are its own and are kept; later versions changed them (IMP-033).

### BUG-040 The song player's samples did not play as Paula plays them
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-30, by ProTracker 2.1A's own replay routine run in FS-UAE (IMP-033). **Fixed** the same day.
**Where:** [src/object/src/replay.rs](../src/object/src/replay.rs) — how a channel moves through its sample.

**What is wrong.** A looping sample played to its loop's end and then its loop. That is right for a loop that starts later in the sample; a loop that starts at 0 makes ProTracker play the whole sample first, then the loop. An instrument given without a note did nothing until the next note, where Paula takes its loop when the sample now sounding next runs out, since the routine writes every channel's loop registers on every row. A sample offset past the sample's end stopped the note, where ProTracker plays a word of it. And the routine clears each sample's first four bytes when it starts — which is how a one-shot falls silent, looping on them — where the player kept them.

**What it costs.** Samples with a loop from 0 cut short on their first pass — common in modules — and swapped instruments heard late; both audible.

**Correct behaviour.** Paula's: a note starts the sample for its length, and when that runs out it reloads whatever location and length are in its registers.

**The fix.** Each channel now plays a block and reloads from its registers, and the routine's writes to those registers are made where it makes them. The module is held as the routine holds it in memory, each sample's first long cleared. Checked tick by tick: every note's start and length and every channel's loop registers agree with the routine.

### BUG-039 The song player rewrote Paula's period and volume where ProTracker leaves them
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-30, by ProTracker 2.1A's own replay routine run in FS-UAE (IMP-033). **Fixed** the same day.
**Where:** [src/object/src/replay.rs](../src/object/src/replay.rs) `begin_row` and `tick_effects`, which reset the period and volume played on every row and tick.

**What is wrong.** ProTracker writes Paula's period and volume registers only in some places, and a register keeps what was last written. The player reset both to the channel's own on every row and tick, so a vibrato's last swing was lost on a row of `E` commands (ProTracker holds 417 where the player played 428), and a tremolo's last level on a row with no effect (5 where the player played 32). And on an arpeggio's third tick it looked the period up in the note table, where ProTracker writes the period itself — after a fine slide, 808 where ProTracker plays 855.

**What it costs.** Notes held at the wrong pitch or volume for a row after vibrato, tremolo or arpeggio — audible on many modules.

**Correct behaviour.** Each register written where the routine writes it, and kept otherwise.

**The fix.** The player keeps both registers apart from the channel's period and volume and writes them only where the routine does. Checked by the routine itself, tick by tick, on the built modules and the corpus.

### BUG-038 Notes on any finetune but 0 played a period or two off
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-30, comparing the song player's period tables with ProTracker's own (IMP-033). **Fixed** the same day.
**Where:** [src/object/src/replay.rs](../src/object/src/replay.rs) `Player::new`, which computed the tables.

**What is wrong.** The player computed the periods for finetunes −8 to 7 by dividing finetune 0's by 2 to the power of an eighth of a semitone and rounding, and its documentation said ProTracker's tables round the same way. They do not: 229 of the 576 periods differ by one or two — ProTracker's were not made from finetune 0's rounded periods.

**What it costs.** Every note of a finetuned sample slightly out of tune, by up to a fortieth of a semitone; and every slide and arpeggio from it measured against the wrong table.

**Correct behaviour.** ProTracker's tables.

**The fix.** The player holds ProTracker's tables, in the order its routine does — finetune 0 to 7, then −8 to −1, one after another, as BUG-041's arpeggio needs. `protracker.rs`'s built modules play 448 of the 576 periods through the routine and compare each.

### BUG-037 A partitioned disk's finding count in the window covers only its first partition
**Severity:** low
**Status:** fixed
**Found:** 2026-11-29, planning Phase 7 Stage 2's health badges. **Fixed** the same day.
**Where:** [bridge/src/lib.rs](../bridge/src/lib.rs) `ade_image_open` and `refresh`, which examine the image with no partition named; the window's disk row and status bar, which show the count.

**What is wrong.** Examining a partitioned disk with no partition named examines the first partition whose volume mounts — `ade check two.hdf` reports *volume "Work" on partition DH0* and nothing of DH1. The handle keeps that report's finding count as the disk's, and the window shows it on the disk's row as *N findings*. Damage in any other partition is not counted, and a disk whose only damage is in DH1 shows none.

**What it costs.** The one place the window summarises a disk's health understates it, on exactly the disks with most to summarise.

**Correct behaviour.** A partitioned disk's count is every partition's, and each partition's row says its own.

**The fix.** A partitioned disk's count is every partition's added together, at open and after each edit (`whole_findings` in the bridge, `health::severity_counts` in the engine), and each partition's row carries its own badge. Checked by `a_disks_findings_are_every_partitions_and_each_partitions_its_own`, with damage in DH1 alone, and by `theTreeBadgesHealthAndBarsSpace`.


### BUG-033 `ade create --help` makes a blank floppy called `--help`
**Severity:** low
**Status:** fixed
**Found:** 2026-11-29, measuring Scale: a disk named `--help` was left in the repository root. **Fixed** the same day.
**Where:** [cli/src/main.rs](../cli/src/main.rs), argument parsing; every command but `ade --help` itself.

**What is wrong.** No command knows `--help` or `-h`. `ade create --help` and `ade create -h` take it as the output path and write an 880 KB blank disk of that name, exit 0. The reading commands take it as the image: `ade ls --help` and `ade info --help` say *--help: No such file or directory* and exit 3, and `ade put --help` exits 2 with its usage. Only a bare `ade --help` prints help.

**What it costs.** A file the person did not ask for, named so that `rm --help` will not remove it, in whatever folder they were in. Nothing is overwritten: `create` refuses a path that exists.

**Correct behaviour.** `--help` and `-h` after any command print that command's usage and exit 0, and are never taken as a path; a path that begins with `-` is given as `./-name`, or after `--`.

**The fix.** `--help` and `-h` anywhere after a command print that command's lines of the usage and the options, exit 0, and write nothing; for a command `ade` does not have, the whole usage. `--` ends the options, so `ade create -- -h` still makes a disk called `-h`. Checked by `cli/tests/create.rs`, which fails with the old handling restored.


### BUG-036 `ade info` gives a partition of larger blocks four, eight or sixteen times its size
**Severity:** low
**Status:** fixed
**Found:** 2026-11-29, checking BUG-035. **Fixed** the same day.
**Where:** [cli/src/main.rs](../cli/src/main.rs), the partition lines of `info`.

**What is wrong.** Each partition is printed as `block F + N x B bytes`, where `N` is its length in the device's 512-byte blocks and `B` its filesystem's block size. For 512-byte blocks the two agree. A 4 MB partition of 2 KB blocks prints `block 64 + 8192 x 2048 bytes`, which is 16 MB; it holds 2,048 of them. The window's partition rows did the same until C-005's window change. `--format=json` is right: `blocks` is documented as device blocks.

**Correct behaviour.** Print the partition's own blocks beside its own block size.

**The fix.** Each partition's line prints its own blocks — `block 64 + 2048 x 2048 bytes` for that 4 MB partition. Checked by `cli/tests/create.rs`.

### BUG-035 The whole-disk Map and damage place a partition of larger blocks as if its blocks were 512 bytes
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-29, surveying what the window does on partitions. **Fixed** the same day.
**Where:** [src/api/src/layout.rs](../src/api/src/layout.rs) `attribute_area`, [src/api/src/health.rs](../src/api/src/health.rs) `image_damage`.

**What is wrong.** A device's map is in its 512-byte blocks, and each partition's structures are entered at the partition's first block plus their own block number — unscaled. On a partition of 2 KB blocks starting at device block 64, the rootblock at its block 1024 is mapped at 1088 where it is at 4160, its two reserved blocks colour two device blocks of the eight they span, and every file is drawn a quarter of the way into the partition and a quarter of its size. `image_damage` adds damaged blocks the same way. `ade layout` without `--partition`, and the window's Map and its damage, show it so; `ade layout --partition` maps the partition alone in its own blocks, and is right.

**What it costs.** On such a disk the Map is wrong about where everything is: a block it calls a file's holds something else, and the damage drawn is on blocks that are not damaged. C-005 (2026-11-28) made these partitions; they were read before then only when made elsewhere.

**Correct behaviour.** Place a partition's block `b` at device block `first + b × (block size / 512)`, covering that many device blocks.

**The fix.** Each block of a partition is entered at `first + b × (block size / 512)` and covers that many of the device's blocks, in the map and in its damage; carving the whole disk, which reads the same map to tell lost from live, scales its lookups the same way; and `find`, which names a match's file from it, names it on such a partition — checked by hand, a match in a file of a 2 KB-block partition named `DH1:note.txt`. Checked by `src/api/tests/larger_blocks.rs`, which requires the whole disk's map to say of every device block what each partition's own map says of the block holding it, damage to cover all of a damaged block's device blocks, and carving to find exactly a file deleted from a partition of 4 KB blocks; each half fails with its scaling removed.

### BUG-034 On a partitioned disk, selecting a file highlights files in other partitions on the Map
**Severity:** low
**Status:** fixed
**Found:** 2026-11-29, surveying what the window does on partitions (ROADMAP §Phase 6, The window). **Fixed** the same day.
**Where:** [gui/src/MapView.cpp](../gui/src/MapView.cpp) `highlightOwner`, [gui/src/MainWindow.cpp](../gui/src/MainWindow.cpp) where a selection sets it; `AdeSpan.owner_block` in [bridge/include/ade.h](../bridge/include/ade.h).

**What is wrong.** The Map picks a selected file's blocks out by matching each span's `owner_block` with the entry's block. On a partitioned disk the map covers every partition, and `owner_block` is numbered within the owner's own partition, with nothing to say which. Every span in any partition whose owner has that block number is highlighted. Two partitions formatted alike put their roots, and often their first entries, at the same numbers.

**What it costs.** The Map shows a file living in two partitions at once, which is the one thing it exists to show correctly — where a file is.

**Correct behaviour.** Highlight only the spans inside the selected entry's partition.

**The fix.** Anything selected inside a partition is shown on that partition's own map, in its own blocks and numbering (`ade_layout_open` and `ade_image_damage` now take a partition index), so a block number names one entry. The disk's own row keeps the whole disk's map. Checked by `aPartitionIsShownAndMappedOnItsOwn`: two partitions formatted alike, a folder in each at the same block, and the one selected is picked out once.

### BUG-032 Growing an empty volume leaves its old rootblock and bitmap in free blocks, and the health report then calls them a game's data
**Severity:** low
**Status:** fixed
**Found:** 2026-11-28, writing BUG-031's grow test. **Fixed** the same day.
**Where:** [src/filesystem/src/grow.rs](../src/filesystem/src/grow.rs) `grow_writes`.

**What is wrong.** Growing frees the old rootblock and bitmap pages but leaves their bytes. On a volume with files nothing notices. On one with none, `free-blocks-hold-data` fires: a 6 MB FFS partition grown to the rest of a 24 MB disk reports 5 free blocks holding data (the old root at 6144 and its four bitmap pages), one of them "listed by a deleted file's header" — the old rootblock read as one. Present before BUG-031's fix as well.

**What it costs.** A blank partition, once grown, reads as a game behind an empty volume, and the edit guard asks before writing to it. No data is at risk.

**Correct behaviour.** Clear the blocks growing frees, as `Format` leaves them, so a grown blank volume reads as blank.

**The fix.** Growing writes zeros over the old rootblock, bitmap pages and bitmap extension blocks the new volume does not reuse. Unlike the blocks other edits free, these were the volume's own structures, so nothing — a game's loader included — can be keeping data in them; and a stale rootblock is a header a carver would offer back. A grown blank OFS, FFS or dircache partition now has no findings at all, and Undo restores the blocks.


### BUG-031 ADE's format leaves 0 where AmigaDOS's names the first bitmap page, on a volume with no directory cache
**Severity:** low
**Status:** fixed
**Found:** 2026-11-28, comparing AmigaDOS's blank 1 KB-block volume with ADE's (C-005). **Fixed** the same day.
**Where:** [src/filesystem/src/format.rs](../src/filesystem/src/format.rs), the rootblock it writes; [src/filesystem/src/grow.rs](../src/filesystem/src/grow.rs), the rootblock it moves.

**What is wrong.** The rootblock's long at `BSIZE-8` is where a `DOS\4`/`DOS\5` volume keeps its first cache block. On every other volume Workbench 3.1's `Format` writes the first bitmap page there — measured in FS-UAE on DD floppies formatted `FFS` and `OFS` (881) and on a 1 KB-block FFS partition (4097). ADE writes 0. The corpus is split — of FFS floppies without a cache, 216 have the page there and 74 have 0; of OFS, 386 and 2,832 — so other formatters leave 0 too.

**What it costs.** Nothing found yet: AmigaDOS mounts, reads and writes ADE's volumes, and nothing ADE knows of reads the field on a volume without a cache. It is a difference from `Format`, which ADE's format is meant to have none of, and a disk ADE formats can be told from one AmigaDOS formatted.

**Correct behaviour.** Write the first bitmap page there, as `Format` does, on volumes with no cache — and decide what an edit that moves the bitmap (growing a volume) does with it.

**The fix.** Format writes the first bitmap page at `BSIZE-8` on every volume without a cache, at every block size; a dircache volume keeps its cache there. Growing a volume keeps what the field held: where it named the old first page it names the new one, and 0 stays 0, since other formatters leave it so. Checked against AmigaDOS: the FS-UAE comparison of a blank 1 KB-block volume no longer exempts the field, and passes.


### BUG-030 Opening an image lazily read the whole file anyway
**Severity:** low
**Status:** fixed
**Found:** 2026-11-24, measuring what still held a large image whole. **Fixed** the same day, as part of IMP-029.
**Where:** [src/api/src/inspect.rs](../src/api/src/inspect.rs) `Image::open_lazy`.

**What is wrong.** To decide whether a volume is smaller than its file (BUG-009), `open_lazy` read the file into memory, all of it, and dropped it. Its comment said a few hundred bytes, *only when the file's own geometry does not already work*; neither was true. What stayed resident was still a file handle, so IMP-005's measurement did not see it — but the peak was the file, on every open.

**The fix.** The candidate rootblocks are read by position.

### BUG-029 An edit that left the volume unmountable would have been kept
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-13, writing a test for IMP-023 that hands the edit session's `commit` writes of noise over the rootblock: the session kept them. **Fixed** the same day.
**Where:** [src/api/src/edit.rs](../src/api/src/edit.rs), the check every edit passes before it is kept — `keep` until IMP-023, `judge` after.

**What is wrong.** An edit is kept only if the health report finds no warning or error the disk did not already have. A volume that no longer mounts is reported as `no-volume`, which is *information* — a quarter of real disks have no AmigaDOS volume, and saying so is not a fault — so an edit that destroyed the volume outright passed the check. No edit ADE plans has done this, which is why nothing caught it; the check exists for the day one does.

**The fix.** A session opens only a disk whose volume mounts (`Session::from_bytes` refuses any other), so a result with no volume is one the edit destroyed: refused as `WouldDamage`, naming why the volume does not mount, and put back. `a_refused_write_is_put_back_exactly_with_no_copy_kept` writes noise over the rootblock and requires the refusal, the image back byte for byte, and nothing on the history.


### BUG-028 `--partition` is accepted and ignored by `find`, `scan`, `layout`, `specs` and `carve` — even a partition that does not exist
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-13, the same audit: each of the five prints exactly the same with `--partition=0` as without it, and `--partition=9` on a one-partition disk exits 0. **Fixed** 2026-11-13.
**Where:** [cli/src/main.rs](../cli/src/main.rs): the five commands never read `args.partition`, and the argument parser takes the flag for every command.

**What is wrong.** A flag a command does not honour, accepted silently, is BUG-007's shape: a script cannot tell an ignored option from one that worked, and here the ignored option is the one that decides which volume the answer is about. A partition that does not exist should be an error on every command, as it is on `ls` and `extract`.

**Correct behaviour.** Each command either honours `--partition` — which is BUG-027's fix — or refuses it with the reason; never accepts it and does something else.

**The fix.** `find`, `scan`, `layout` and `carve` honour `--partition`: each answers for that partition alone, in its own numbering — block 0 its first, files by their paths within it — as for a floppy (`Search::of_partition`, `Image::partition_bytes`, `Layout::of_partition`, `carve_partition`, through one resolver, `Image::area`, with the same name-or-index rules and the same message as `ls`). Without `--partition` they cover every partition of a device (BUG-027). Every other command refuses the flag before it runs, exit 2, saying why — the edits because ADE does not edit inside a partition yet, `specs`, `info`, `convert` and the like because they work on the image as a whole. A partition that is not there is exit 2 with *no partition "DH9"; this device has DH0, DH1* on every command that takes the flag but `check`, which by design reports it in the health report as `no-such-partition` and exits non-zero. `--help` lists the commands that take it. `cli/tests/partitions.rs` holds both halves; removing the refusal fails it.

### BUG-027 On a partitioned disk, `carve` and Recover lost files call every live file lost, and `find` and `layout` see no volume
**Severity:** high
**Status:** fixed
**Found:** 2026-11-13, auditing Phase 6's commands against Amiga Forever's `workbench-135.hdf`, a sound RDB disk with one partition: `ade carve` reports **367 orphaned headers** — `AmigaBASIC`, `c/Dir` and every other file `ade ls` lists — and `carve --all` would write all of them out as recovered. **Fixed** 2026-11-13.
**Where:** [src/api/src/carve.rs](../src/api/src/carve.rs) and [src/api/src/layout.rs](../src/api/src/layout.rs), which work over "the volume" of an image; `ade_carve_open`, which takes no partition; the window's Disk ▸ Recover lost files, which calls it; and `ade find`, whose region attribution comes from the layout.

**What is wrong.** A partitioned device has no volume of its own — its volumes are in its partitions (CLAUDE.md: "a device has no volume of its own"). These analyses look for the image's volume, find none, and treat every block as unclaimed: so every live file header is "orphaned", every search hit is "unclaimed", and `ade layout` names the RDB and nothing else. On a floppy or an unpartitioned hardfile, where the image *is* the volume, none of this happens, which is why nothing caught it: the corpus has one RDB disk, and only `check`, `ls`, `extract` and `disasm` had been taught partitions.

**Correct behaviour.** Each works on a partition the way it works on a floppy: carving finds only what that partition's tree does not reach, a search hit is attributed to the file in that partition that holds it, and the layout covers the RDB blocks and each partition's regions. Until then, run on a device without a partition chosen, each should say it needs one rather than report a disk with nothing on it.

**The fix.** `Image::areas` lists every place on an image that can hold a volume — the image itself, or each partition of a device through its window — and the analyses go through it. The layout maps each partition's volume at its place on the device, names owners with their partition and marks the RDB's own blocks as a new region, `partition table` (code 6, so the six before it keep their numbers); `find`'s attribution comes from that map. `carve` reads each partition through its own numbering and records the partition, which the text, the JSON (schema 1.20 → 1.21), `ade_carve_partition` and the window show, and a recovered file's name carries. `image_damage` and `image_block_counts` examine every partition and place its damage at its offset — the Map had also been drawing the first partition's damage at block numbers counted from the device's start. On `workbench-135.hdf`: 367 orphaned headers become 2, both genuinely deleted editor backups.

**How it is tested.** `partition_reads.rs`, on a two-partition device the fixture generator builds: a sound device carves nothing; the layout names `DH0:startup`, `DH0:Tools` and `DH1:data.bin`, both rootblocks at their own midpoints and the partition table; a search hit is the file it is in; a file lost from `DH1` is carved from `DH1`, self-evident, with its bytes; and damage inside `DH1` lands inside `DH1` on the device. Treating every image as one volume again fails four of the five; dropping the partition offset from the damage fails the fifth. In the window, `aPartitionedDisksMapShowsItsPartitions` requires the Map's legend to name files, rootblocks, the bitmap and the partition table.

**Not here:** BUG-028 — these commands still accept `--partition` and ignore it — is its own entry; they now cover every partition instead of the device's absent volume, which is right when no partition is named.


### BUG-026 A path through a hard link to a directory finds nothing: `ade ls disk dirlink` lists an empty directory
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-12, writing hard links (ROADMAP §Links): a test reading `dirlink/other.bin` through a directory link ADE had made got *no such entry*, while AmigaDOS, in FS-UAE, copied the same file through the same link. On a disk AmigaDOS's own `MakeLink … HARD FORCE` wrote, `ade ls OFS.adf dirlink` prints *0 entries* where AmigaDOS lists two files. **Fixed** 2026-11-12.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), `lookup_traced`, which every path-taking command, the ABI and the window go through.

**What is wrong.** A directory link's header holds no hash table; it names the directory it stands for in `real_entry`. The lookup moves on to the link's own block, finds an empty table, and reports either nothing in it or no such entry. The tree walk follows such links already — `ade ls -r`, the health report and the window's tree all see through them — so only a path that runs through one fails, which is why nothing caught it: the corpus has no links, and ADFlib leaves them out of its listings.

**Correct behaviour.** A path component that is a directory link continues from the directory it names, as AmigaDOS does. One hop is enough, since a link cannot name a link (`MakeLink` refuses, and so does ADE).

**The fix.** `Volume::list` lists a directory link's block as the directory it names, one hop, refusing a link that names anything but a directory; and `lookup_traced` carries on from `real_entry` past a directory-link component. Between them every path — `ls`, `extract`, the ABI's `ade_dir_open`, and opening the link in the window — sees through. `ade ls OFS.adf dirlink` on AmigaDOS's disk now lists the two files AmigaDOS lists. `a_directory_link_lists_and_resolves_as_its_directory` lists the link's block and reads a file through it; `links_are_made_read_through_and_deleted_on_every_type` reads through one on all six dostypes; the AmigaDOS test `hard_links_ade_makes_are_ones_amigados_reads_and_deletes` reads the same files through ADE's link in FS-UAE.

### BUG-025 On a dircache disk ADE leaves directories without a cache block, and AmigaDOS's filesystem crashes writing into them
**Severity:** high
**Status:** fixed
**Found:** 2026-11-11, measuring what AmigaDOS's `Delete` leaves for F-012 in FS-UAE (D-023). Copying a file onto a blank `ade create --type=ffs-dc` disk stopped the machine with *DF1 — Program failed (error #80000006)*, an address error inside the disk's filesystem; the same copy onto `--type=ffs` succeeded. **Fixed** 2026-11-11.
**Where:** [src/filesystem/src/format.rs](../src/filesystem/src/format.rs), which writes a `DOS\4`/`DOS\5` root with no cache; and [src/filesystem/src/edit.rs](../src/filesystem/src/edit.rs), whose `make_dir` gives a new directory none and whose cache rewrite frees a directory's cache when its last record goes ("No records means no cache at all, as a new directory has").

**What is wrong.** On a dircache volume AmigaDOS gives **every** directory a cache chain, empty or not, and its filesystem relies on it being there. Measured in FS-UAE under Kickstart 3.1:

| | Root's `extension` (cache) | Bitmap |
|---|---|---|
| `Format … FFS DIRCACHE` | 881, a cache block | 882 |
| `ade create --type=ffs-dc` | 0 | 881 |

and `MakeDir` on a `Format`ted dircache disk made a directory at 883 whose `extension` is 884, a block of type 33 (`T_DIRCACHE`); `ade mkdir` makes one whose `extension` is 0. Writing into a directory with no cache crashed the filesystem both times it was tried — the blank root, and a directory `ade mkdir` made on a disk AmigaDOS had formatted (where `ade mkdir` *did* give the root a cache, because it had a record to put in it). Reading such disks works; it is writing into them that fails, so the disks look sound until somebody uses them on an Amiga.

**How it was missed.** `a_blank_dircache_volume_needs_no_cache_block` and the project notes rest on ADFlib mounting a blank `DOS\5` with a zero pointer, and on `unadf -c` listing ADE's caches. ADFlib is a reader and is lenient here; nothing checked what AmigaDOS's own filesystem expects of a directory it will write into.

**Correct behaviour.** Every directory on a `DOS\4`/`DOS\5` volume has a cache chain of at least one block, as AmigaDOS makes it: the root from formatting (in-place formatting too), every directory from `mkdir`, and a directory whose last entry is deleted keeps an empty block rather than none. Disks ADE has already written are read correctly as they are; `ade repair` could give a directory its missing block, a separate question.

**The fix.** The formatter gives a `DOS\4`/`DOS\5` root an empty cache block at the block after it and moves the bitmap one on — 881 and 882 on a DD floppy, as `Format` has them — and formatting in place writes that block too. `make_dir` allocates an empty cache block for each new directory and points its `extension` at it. Rewriting a cache always leaves at least one block, so a directory whose last entry is deleted keeps an empty one; deleting the directory itself still frees its chain.

**How it is tested.** Against AmigaDOS in FS-UAE (D-023): `amigados_writes_into_every_directory_ade_makes_on_a_dircache_disk` has AmigaDOS copy files into the root of a blank ADE `DOS\5` disk, a directory `ade mkdir` made, one ADE emptied by deleting, and a directory AmigaDOS makes inside ADE's, and ADE reads every file back with no fault; undoing either half of the edit fix — no cache from `make_dir`, or none kept when emptied — leaves AmigaDOS hung with no marker. `a_blank_dircache_disk_is_laid_out_as_format_lays_it_out` requires ADE's blank `DOS\5` to use the same blocks as `Format … DIRCACHE QUICK`, with block 0 and the cache identical, the rootblock identical but for its datestamps and checksum, and every bitmap bit for a block on the volume the same (AmigaDOS sets the bits past the end, and leaves stale memory in the block's unused tail). Where CI can see them: `a_blank_dircache_volume_has_an_empty_cache_for_its_root` (which replaces `a_blank_dircache_volume_needs_no_cache_block`) and `every_directory_ade_makes_has_a_cache_and_keeps_it_when_emptied`. Tests that assumed the bitmap is always at 881 read it from the rootblock instead.

### BUG-024 A blank disk formatted by AmigaDOS reads as a game behind an empty volume, and writes to it are held back
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-11, by the first AmigaDOS oracle tests (D-023): `a_disk_amigados_has_only_formatted_reads_as_blank` has Workbench 3.1's `Format` initialise a zeroed image and nothing else, and `ade check` then says *free-blocks-hold-data: the volume holds no files, but 1756 blocks the bitmap marks free hold data … usually a game its own loader reads, and writing to the volume would overwrite it*. **Fixed** 2026-11-11.
**Where:** the free-data finding in the health report (IMP-019), and through it F-035's disk kind and F-031's edit guard.

**What is wrong.** A full format does not leave free blocks empty. It writes a fill into every block on the disk — each long `DO` or `Do`, a byte, and a counter, each long twice, the counter rising by two — and then the rootblock and bitmap over it. ADE reads that fill as data a loader might need, so the one disk a person most obviously means to write to is called a game, and adding a file or a folder waits for `--overwrite-free-data`. A quick format, or a disk made by ADE, is zeros and is not affected. Neither is a disk with files on it, since the finding only speaks about empty volumes.

**How much of the corpus.** 83 of 4,638 DD ADFs carry some of the fill, 6 of them in 100 blocks or more — mastered disks are mostly written over zeros, which is why IMP-019's measurements never met it. A person's own disks, formatted on an Amiga, carry it everywhere they have not been written.

**Correct behaviour.** Blocks holding exactly the format fill have never been written since formatting, and count as empty, as zeros do. The fill is self-describing, so it can be recognised rather than guessed at — but its rule should be read off real formats first (the third byte varies by track: `S`, `W`, `[` in the samples so far), and tested against blocks that only resemble it.

**The fix.** `ade_filesystem::format::is_format_fill` recognises the fill by its exact rule — 64 pairs of equal longs, `D`, `O` plus 0–`0x30`, `S` plus 0, 4 or 8, and a counter from 1 or 129 rising by two — read off the whole formatted disk, where every block but the rootblock and bitmap matched it with twelve prefixes, and agreeing with all 71 corpus disks carrying it (SPEC §What a full format leaves). The free-data check skips a block of fill as it skips zeros. Unit tests take every prefix and start, and refuse blocks that only resemble it — a counter out of step, a long without its twin, a prefix changing mid-block, prefixes and starts the format never writes. `a_disk_amigados_has_only_formatted_reads_as_blank` runs unignored and passes: the disk is *blank*, with no warning. **Nothing else moved:** over the whole corpus no image's findings change, and none of the 87 volumes the check warns about counts a block fewer.

### BUG-023 Every disk ADE formats carries a valid boot checksum over zeroed code, so an Amiga that boots with it in the drive runs the zeros and resets forever
**Severity:** high
**Status:** fixed
**Found:** 2026-11-11, proving that FS-UAE can be driven from a script: a blank disk from `ade create` in DF0 sent Kickstart 3.1 into a reset loop, the log reading `Illegal instruction: 49fe` straight after boot and then `Reset at 00F80DC8`, 82 times in 90 seconds. The same machine with no disk in the drive booted once and ran its script. **Fixed** 2026-11-11.
**Where:** [src/filesystem/src/format.rs](../src/filesystem/src/format.rs), `write_bootblock`, which serves `ade create`, `ade format`, `ade_edit_format` and the window's new-disk and format commands. `c-ofs`, `c-ffs` and `c-hd` from `create`, and `format` in place, all write `DOS\x`, a valid checksum and a rootblock pointer.

**What is wrong.** A valid bootblock checksum is what *makes* a disk bootable: Kickstart checks the dostype and the checksum, and then jumps to offset 12. Over zeros, that is `ori.b #0,d0` repeated until the code runs into something illegal, and the machine resets and boots the same disk again. The comment above the checksum says the disk "is not bootable and does not pretend to be (AV-002)" — the checksum is exactly the pretence. ROADMAP repeats the claim, saying `ade create` leaves boot code zeroed "exactly as AmigaDOS's own `format` does without `install`". It does not.

**What AmigaDOS writes.** Measured the same day, by having Workbench 3.1's own `Format DRIVE DF0: NAME Real FFS NOICONS` initialise a zeroed image in FS-UAE: block 0 is `444f5301` and then zeros — **checksum 0 and rootblock pointer 0**. Not bootable, so Kickstart moves on to the next device. *Corrected the same day:* only the first 16 bytes were looked at then. Block 1 is not zeros — a full format fills every block on the disk with `DOS` and a counter (BUG-024), and block 1 keeps that fill. It is not boot code either way: the checksum is 0, so nothing runs.

**Correct behaviour.** Write the dostype and leave the rest of both boot blocks zero — block 0 as `Format` writes it, and block 1 zeroed rather than filled, which a blank image already is. Whether to keep the rootblock pointer is a separate question (C-007 says readers must not trust it, and `Format` does not write it); it does not make the disk bootable either way. `ade repair` does not reseal boot checksums (F-034), so it neither causes nor fixes this. Disks already written by ADE stay bootable-and-broken until formatted again.

**How it was missed.** Every test of `create` reads its output with ADE or ADFlib, and neither boots anything; AV-002 rightly keeps ADE from executing code, so nothing in the suite could see what a disk does when it boots. Only a machine that runs the bootblock finds this.

**The fix.** `write_bootblock` writes the dostype and nothing else: no checksum, and no rootblock pointer, since `Format` writes none and C-007 already says readers must not trust it. Formatting in place goes through the same function and overwrites both boot blocks, so it is covered too. `a_blank_disk_is_not_bootable_its_bootblock_is_the_dostype_alone` requires blocks 0–1 to be `DOS\x` and zeros for all six types at DD and HD, and that the checksum does not validate; putting the old sealing back fails it. In FS-UAE, a disk from the fixed `ade create` in DF0 at the default boot priority now starts the machine once, with no illegal instruction, and Kickstart passes over it to the next device, which then reads its file.

### BUG-022 The map was empty until the disk's own row had been selected, and could show another disk's
**Severity:** low
**Status:** fixed
**Found:** 2026-11-10, from screenshots: open *Zzzep*, select `PARADISE`, then the Map tab — empty; select the disk's row, and the map appears, and the file can then be picked out on it. **Fixed** 2026-11-10.
**Where:** [gui/src/MainWindow.cpp](../gui/src/MainWindow.cpp): the map was drawn only by `showWholeDisk`, which only selecting a disk's row calls.

**What is wrong.** The map belongs to the disk, and selecting a file picks its blocks out on it — but nothing drew the map when a file was selected. So a file selected first had no map to be picked out on. And with two disks open, the map stayed on whichever disk's row was selected last, so a file on the other disk lit up its block numbers on the wrong disk's map, which looks deliberate and is not.

**Correct behaviour.** Selecting anything on a disk — a file, a folder, or the disk — shows that disk's map, with the selection picked out.

**The fix.** The window remembers which image the map shows; selecting a file or a folder on another image, or on one whose map has not been drawn, draws that image's map first. An edit draws its disk's map again, since it moves blocks, and Close All forgets it, since image numbers start again. `aFileSelectedFirstStillHasItsDisksMap` opens two disks, selects a file first, then the other disk, then the file again; without the fix it finds no map.

### BUG-021 The map's unclaimed blocks read as empty page in a dark theme, and its legend's outlines were never drawn
**Severity:** low
**Status:** fixed
**Found:** 2026-11-10, from a screenshot of the Map tab on *Zzzep*. **Fixed** 2026-11-10.
**Where:** [gui/src/MapView.cpp](../gui/src/MapView.cpp) `colourFor`, and the map's legend in [gui/src/MainWindow.cpp](../gui/src/MainWindow.cpp) `showMapLegend`.

**What is wrong.** Two things. Unclaimed blocks were a 72% wash towards the page in both themes: contrast 1.39 against a dark page, chosen by number and, on screen, the same grey as the page beneath it (60,60,63 on 36,36,36). And each legend swatch was given an outline — `border:1px solid` on a `<span>` — with a comment saying it kept `unclaimed` visible on the window background. Qt's rich text draws no border on a span, so no outline was ever shown, and the unclaimed swatch (60,60,63) sat invisible on the window (62,62,62).

**Correct behaviour.** Unclaimed space is recessive but visibly cells, in both themes, and every swatch in the legend can be seen.

**The fix.** On a dark page unclaimed is a 45% wash: 2.00 against the page and 1.96 from files, midway between them. The light theme keeps 72%: its files are only 2.27 against the page, and 45% there would leave unclaimed and file 1.10 apart. The legend is a one-row table whose swatches are cells with a border, which Qt does draw, in a colour midway between the window and its text — checked by rendering it offscreen in the screenshot's palette.

### BUG-020 The export dropped relocations that its own round trip could not see
**Severity:** medium
**Status:** fixed
**Found:** 2026-11-08, assembling F-036's export with vasm for IMP-020. **Fixed** 2026-11-08.
**Where:** [src/object/src/export.rs](../src/object/src/export.rs): `code`, `instruction` and the end of each hunk in `executable`.

**What is wrong.** The export is meant to rebuild the program, relocations included, but four kinds of relocated long came out as plain numbers:
- **one running across two decoded instructions** — `$e` in a font's code hunk starts inside a four-byte instruction at `$c` and ends in the next one — written as two halves of words;
- **one in an instruction's opcode word**, which no operand names;
- **one in the zeroed memory past a hunk's file data**, which the loader also patches (*Legends*: 3,954 relocations into 1.6 MB of a hunk whose file holds 634 KB), swallowed by a `ds.b`;
- **a word or byte immediate whose value matched a relocated long's** — `ori.b #h2_0000,d0`, the long running two bytes past the instruction — named as if it were the long, asking the assembler for a byte relocation no hunk file can hold.

**How it showed.** Not at all in the check it shipped with. That round trip linked every section at address 0, where a relocated long holds exactly the number the file stores, so a lost relocation gave the right bytes. vasm writes an Amiga executable, whose relocation table can be compared, and **1,479 of 3,936 programs** (every 10th of the corpus) lost relocations or could not be assembled. A program rebuilt from such an export runs only if loaded at the address the dropped longs happen to assume.

**Correct behaviour.** Every relocation the original has, the rebuilt program has: a relocated long is written as a `dc.l` of its target's label, or — into a hunk the file lacks, or at an odd offset, where no `dc.l` can go — counted in the source's header as one that will not be rebuilt.

**The fix.** An instruction whose bytes a relocated long overlaps without sitting whole in its extension words becomes data, run on to the long's end, where it is a `dc.l`; only a long operand can be named by a relocation, and an instruction holding the same value relocated in one operand and unrelocated in another is data too; the zeroed tail is written as `ds.b` gaps around a `dc.l` for each relocation in it. The first full-corpus run of the fix found two more things: data run on to a relocated long at an odd offset left the next instruction at an odd address, which an assembler aligns (one damaged dump), so the export now writes bytes until it is even again; and two hacked files carry relocations past the end of their hunk, which no source can hold — now counted in the header with the others a rebuild cannot relocate. The vasm round trip stays, beside GNU's, so that the relocation table is checked on every corpus program from now on. Also: a program none of whose hunks can be read — a file cut off inside its first — is no longer exported, since a source with no sections assembles to something, never to nothing.

### BUG-019 The IFF reader cuts a chunk at the FORM's stated end, losing data a short FORM header leaves out
**Severity:** low
**Status:** fixed
**Found:** 2026-10-29, comparing ACBM pictures with ffmpeg for F-033. **Fixed** 2026-10-29.
**Where:** [src/object/src/ilbm.rs](../src/object/src/ilbm.rs) `chunks`: each chunk's bytes were taken only as far as the end the `FORM` header states.

**What is wrong.** A `FORM` header can state a length shorter than the chunks inside it: *Thromulus*'s title and credit screens and two of *Italy '90 Soccer*'s pictures say 28 to 116 bytes less than their `ABIT` chunk's own length, though every byte is in the file. ADE took the chunk to the `FORM`'s end and so read it short; ffmpeg reads each chunk to its own length and draws the whole picture.

**How it showed.** Seven ACBM pictures were refused as short, or, once a short `ABIT` was drawn, differed from ffmpeg in their last two or three rows. No corpus ILBM is affected — the picture test's counts are the same before and after — so it was latent in the ILBM reader delivered 2026-10-26, and only the new ACBM reading met it.

**Correct behaviour.** Chunks are found within the length the `FORM` states, and each is read to its own length, as far as the file goes.

**The fix.** That, in `chunks`. All 83 corpus ACBM pictures are then identical to ffmpeg's, pixel for pixel; the ILBM corpus test's figures are unchanged. Logged and fixed in the same change, since the fix is one bound in a reader the new format shares.

### BUG-018 The health report says nothing about an entry whose parent field names another directory
**Severity:** low
**Status:** fixed
**Found:** 2026-10-27, moving a file on every corpus disk for F-031. **Fixed** 2026-10-27.
**Where:** [src/api/src/health.rs](../src/api/src/health.rs) `scan_tree`: no check compares an entry's `parent` field with the directory that lists it.

**What is wrong.** Every entry header names its directory (`parent`, `BSIZE-12`), and AmigaDOS uses it — `ParentDir()` follows it, and any edit of the entry finds its directory through it. On 3 of 3,606 corpus volumes, all of them Putty's (disks A, B and C), **18 entries** listed in the root name some other block: `COFFEBAR.BLK` says block 23, which is not a directory; `HOLSZONE.DRV` says 853. `ade check` reports nothing about it.

**How it showed.** Moving `COFFEBAR.BLK` was refused with *block 23 is not a directory ADE can write into*, which blamed the destination for a fault in the entry. Delete and rename would have said the same.

**Correct behaviour.** A warning per directory holding such entries, naming them and the blocks they claim, capped as other per-entry findings are. A new code on the JSON surface: an inventory entry (D-015) and a schema bump.

**Not fixed** in the change that found it (Maintenance Rule 8); the write suite began refusing such an entry there, with the reason, rather than acting through the wrong block.

**The fix.** `ade check` compares every listed entry's `parent` field with the directory listing it and raises **`entry-wrong-parent`**, a warning per entry, capped at twenty as `entry-wrong-slot` is, saying what the named block is: *COFFEBAR.BLK: listed in the root, but its header names block 23 as its directory — NIPP4TO6.SPR, which is not a directory.* The volume's own row (IMP-015) is the root, not an entry, and is left to its own finding. Schema **1.17 → 1.18**.

**What it shows.** Exactly the 18 entries measured, 5, 11 and 2 on Putty's disks A, B and C, all in the root, and **every one names another file's header** — never an unrelated block — which looks like the mastering tool's doing rather than damage. No other corpus disk gains the finding.

**Tests.** `parents.rs` builds both shapes — a root file naming a file's header, a file in a folder naming the root — and checks the words; its corpus half requires the finding on Putty's three disks, 5, 11 and 2, and nowhere else.

### BUG-017 `ade create --name` writes a name outside ASCII as UTF-8, not Latin-1
**Severity:** low
**Status:** fixed
**Found:** 2026-10-27, writing format-in-place for F-031. **Fixed** 2026-10-27.
**Where:** [src/filesystem/src/format.rs](../src/filesystem/src/format.rs) `blank`, which stores `name.as_bytes()`, and its callers: `ade create`, `ade_create`, and the window's New disk.

**What is wrong.** An Amiga name is Latin-1: it is what every reader in ADE decodes names as, and what every other write converts to. `ade create disk.adf --name=Größe` stores the 7 bytes `47 72 C3 B6 C3 9F 65` where AmigaDOS expects the 5 bytes `47 72 F6 DF 65`, so an Amiga shows `GrÃ¶Ãe`, and a name of 16 accented letters is refused as too long at 32 bytes. Every other write — `mkdir`, `put`, `rename` — converts with `amiga_name` first, and refuses a character Latin-1 lacks.

**Correct behaviour.** Convert as `amiga_name` does, refusing what Latin-1 cannot hold, and store the bytes. `format::blank_named`, added for format-in-place, already takes the bytes; `blank` should convert and call it.

**Not fixed** in the change that found it (Maintenance Rule 8).

**The fix.** `blank` converts the name to Latin-1, a character a byte, and calls `blank_named` with the bytes; a character Latin-1 has no byte for is refused with the new `FormatError::NameNotLatin1` — *volume name contains '日', which has no Latin-1 byte, so it cannot be in an Amiga name* — and nothing is written. `Größe` is stored as `47 72 F6 DF 65`, `ade info` reads it back as `Größe`, and ADFlib prints the same five bytes. The 30-character limit now means thirty Latin-1 characters: thirty `é` fit, where they were 60 UTF-8 bytes and refused. One fix covers every caller — `ade create`, `ade_create` and the window's New disk all reach `blank`.

**Tests.** `create.rs` checks the stored bytes, the refusal, the limit, and that ADFlib reads the name; `cli/tests/create.rs` the command end to end, and that a refused name writes no file. Putting the UTF-8 bytes back fails them.

### BUG-015 Bitmap pointers outside the volume are counted as live blocks marked free
**Severity:** low
**Status:** fixed
**Found:** 2026-10-26, measuring the corpus for the repair suite (F-034). **Fixed** 2026-10-26.
**Where:** [src/api/src/health.rs](../src/api/src/health.rs) `cross_check_bitmap`, which adds every pointer in `Bitmap::blocks` to the referenced set before comparing it with the map.

**What is wrong.** `1000 Miglia.adf` has a rootblock of noise: a 159-byte name in a 30-byte field, and bitmap pointers such as 1,840,699 and 50,349,389 on an 1,760-block disk. Those pointers go into the set of blocks in use, the map — which covers only real blocks — has no bit for them, and the report says *24 blocks are in use by files but marked free (1840699, 50349389, …)*. No file uses them, they are not blocks of this volume, and `referenced-but-free` is the finding that means data is about to be lost. It is the only corpus image affected.

**Correct behaviour.** A bitmap pointer outside the volume is its own finding — the bitmap is not where the rootblock says — and is never added to the referenced set.

**Not fixed here** (Maintenance Rule 8). The repair suite does not act on it: it refuses this disk because the rootblock names a bitmap extension chain, and would refuse it again for the out-of-range pointers.

**The fix.** `Bitmap::read` records every bitmap pointer outside the volume in `out_of_range` — page pointers and an extension pointer it could not follow — keeping them in `blocks` too, so the page order still matches the rootblock's. `ade check` counts only in-range bitmap blocks as in use, and reports the rest as **`bitmap-pointer-invalid`**, a warning: *the rootblock names 25 blocks for the bitmap outside the volume (354283552, 2952972431, …)*. On `1000 Miglia` that finding replaces the false `referenced-but-free`; over the corpus no other image's findings changed. Schema **1.16 → 1.17**.

**What it exposed downstream.** With the error gone, the disk no longer counted as unsound, so it opened for editing — and an edit would have allocated through a map whose page pointers are noise. The edit planner now refuses a bitmap with any pointer out of range, as it refuses one that fails its checksum. `ade repair` declines it with the reason, *ADE does not choose where a bitmap goes*, checked before the extension-chain refusal, whose reason was wrong for a `bm_ext` that is noise rather than a chain.

**Tests.** `health.rs` builds a page pointer and an extension pointer out of range and requires the new finding and no `referenced-but-free`; `repair.rs` requires an edit to refuse and a repair to decline, changing nothing. Each fails with its part of the fix reverted, including the extension pointer going unrecorded.

### BUG-016 The health report says nothing about a directory whose hash table points at non-entries
**Severity:** medium
**Status:** fixed
**Found:** 2026-10-26, building the repair suite (F-034). **Fixed** 2026-10-26.
**Where:** [src/api/src/health.rs](../src/api/src/health.rs) `scan_tree`, which walks with `Volume::walk`; and `walk` itself in [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), which keeps each directory's entries and drops its `Listing::faults` and `cycles`.

**What is wrong.** A hash slot pointing outside the volume, or at a block that is not a directory entry, is a fault `ade ls` prints — *block 880: hash slot 46 points outside the volume: 3100038107* — and `ade check` never mentions. The disk is damaged and the health report reads as if the directory were whole. Over the corpus, **11** images show such faults in the root directory alone (subdirectories not counted); among them Football Glory (AGA) Disk 2, Pipe Mania, and the `[m][o][b]` dump of Workbench 1.3.2 Extras.

**How it showed.** The repair suite must not rebuild a bitmap from a walk that missed blocks, so it lists every directory itself and declines when one is not clean. On those three disks it declined for a reason the health report had not given.

**Correct behaviour.** A finding per faulty directory — a warning, since what the walk missed may be live — naming the directory and the first faults, capped as `dircache-disagrees` is. It is a new code on the JSON surface, so it needs an inventory entry (D-015) and a schema bump. `Walk` should carry the faults rather than every caller listing again.

**Not fixed** in the change that found it (Maintenance Rule 8); the repair suite listed every directory itself meanwhile.

**The fix.** `Walk` now carries a `DamagedDirectory` for each directory it could not list cleanly — its block, its path, and its faults, loops and merges — and `ade check` raises **`directory-damaged`**, a warning, per directory, capped at twenty: *the root directory: 1 hash-table pointer leads to no entry (block 912: not a directory entry: type 0x0, secondary 0x0)*. Schema **1.15 → 1.16**.

**What measuring it found.** `Volume::list` kept one visited set across every slot, so a chain running into one another slot had already listed — a **merge**, which loses nothing — was reported as a hash chain that *loops*. They are now told apart, with a set per chain beside the shared one: `Listing::merges` holds the merges, `cycles` only real loops, and the finding names each for what it is. And a pointer is range-checked *before* the loop and merge checks: Xenon 2's root holds the same out-of-range number in three slots, which read as one fault and two merges "at block 808464432". Corpus: **29 directories on 22 of 3,606 volumes** — 22 pointing at non-entries or outside the volume (3 with merges as well), and **7 real loops**, all crack-group directory art: a README whose chain points at itself, in a directory named for the group, so listing it never ends. No other finding changed on any corpus image.

**The repair suite** now reads `Walk::damaged` rather than listing every directory again, and declines a bitmap repair only for damage that may hide entries — a fault or a loop. A merged chain does not stop it; writing into a directory with merged chains stays refused.

**Tests.** `damaged_directories.rs` builds each kind — a slot outside the volume in a subdirectory, a self-loop, a merge, two slots outside the volume — and requires the right words; its corpus half requires a finding for every directory the walk records, and counts the loops. `traverse.rs` checks a merge is not a loop and that a walk keeps what each directory lost; `repair.rs` that a merge does not stop a repair and a loop does. Each was shown to fail with its fix reverted: merges counted as loops, the range check after the merge check, and a loop not counted as loss.

### BUG-014 The health report missed a cross-link between two entries of one name
**Severity:** low
**Status:** fixed
**Found:** 2026-10-25, renaming files across the corpus for F-031. **Fixed** 2026-10-25.
**Where:** [src/api/src/health.rs](../src/api/src/health.rs) `scan_file`, which records each block's owner by **path** and reports `cross-linked-block` only when a second, *different* path claims it.

**What is wrong.** Two entries of one name in one directory have one path. When they share blocks — Typhoon's two `tubes` headers, 968 and 957, share a data chain — the second claim looks like the first file again, and nothing is reported. The disk is cross-linked and `ade check` says nothing about it.

**How it showed.** Renaming header 968 to `ADE-renamed` gave the two entries different paths, and the cross-link that was always there appeared as a *new* finding, so the session refused the rename as damage it had caused (D-018 part 4). The refusal is safe — nothing was written — but it is wrong about whose damage it is, and it makes the stale copy impossible to rename.

**Correct behaviour.** Key the owner map by the entry's header block, not its path, so two entries are two owners whatever they are called; name both in the finding by path, and by block when the paths are equal. The corpus rename test (`corpus_files_rename_and_delete_and_the_disk_stays_sound`) accepts this one refusal, on a disk that already reports `duplicate-name`, and should stop accepting it when this is fixed.

**The fix.** The owner map is keyed by header block; when the two paths are equal, the finding names both headers — *block shared by tubes (header 968) and tubes (header 957)*. Over the corpus it changes one disk: Typhoon now reports the **40** blocks its two `tubes` headers share, which were always shared. TeleEpic II, Xenon 2, 1869 and Valhalla, the other disks holding a name twice, share no blocks between their copies. A built test (`duplicate_names.rs`) gives two byte-identical names one data block and fails with the path-keyed map; and the corpus rename test no longer excuses Typhoon, whose stale copy now renames and deletes like any other file — 3,062 of each.

### BUG-013 A path lookup took the first matching name in listing order, not the entry AmigaDOS opens
**Severity:** medium
**Status:** fixed
**Found:** 2026-10-25, measuring IMP-016 over the corpus. **Fixed** 2026-10-25.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs) `Volume::lookup`, and everything that resolves a path through it: `ade extract`, `ade disasm`, `ade decode`, `ade ls <dir>`, the destination of `mkdir` and `put`, and the disk-description file `inspect` reads. (The C ABI resolves no paths; it is handed blocks.)

**What was wrong.** `lookup` listed the whole directory and returned the first entry whose name matched, in hash-table order. AmigaDOS hashes the name and walks **one** slot's chain. With one entry per name the two agree. With two entries of one name — which disks carry — they can disagree, and then ADE read a different file from the one an Amiga opens. Over 3,606 corpus volumes, 9 of the 11 duplicate-name groups resolved differently: Typhoon's `tubes` (AmigaDOS opens header 957, ADE took 968), and 8 where AmigaDOS reaches none of the copies and ADE returned the first it listed.

**A correction to the evidence first given.** When this was logged, `unadf -p` returning different bytes from `ade extract` on Typhoon's `tubes` was cited as confirmation. **It was not:** headers 957 and 968 share one data chain, so ADE reads identical bytes from either, and the difference from ADFlib is in how each reads that chain where it is damaged — ADE stops at a block claiming another owner and reports the file short, ADFlib reads on. The bug was real (the hash arithmetic and the corpus scan show it); that comparison did not show it. The confirmation now is a built disk whose two same-named copies hold **different** contents, where ADFlib's lookup by name and ADE's must agree (`oracle_fixtures.rs`, `a_name_held_twice_opens_the_copy_adflib_opens`).

**The fix**, with the open question decided by the author: each component is resolved **the way AmigaDOS does** — hash it, walk that chain, first match — by the same code `ade check` uses to name the copy AmigaDOS opens (`reached_by_name`), so the report and the lookup cannot disagree. Only when no lookup reaches the name is the directory walked instead, so a file `ls` lists can still be read; `Volume::lookup_traced` says which components were found that way, and `extract`, `disasm` and `decode` warn on stderr: *found T_____________ by walking its directory; AmigaDOS cannot open it by name, because it is filed under the wrong hash slot.* When the bootblock gives no dostype, both hash functions are tried before walking.

**Tests.** The ADFlib case above: with the old lookup ADE returns the stale copy and ADFlib the original, so it fails; with the fix both return the original. The corpus scan in `duplicate_names.rs` now asserts that ADE opens what AmigaDOS opens in every group, and finds the unreachable ones by walking, saying so; a built case checks the walked report.

### BUG-012 `create`, `convert` and single-file `extract` accept `--format=json` and ignore it
**Severity:** low
**Status:** fixed
**Found:** 2026-10-11, adding `mkdir` and `put` and checking them against BUG-007.
**Where:** [cli/src/main.rs](../cli/src/main.rs), the `create`, `convert` and two-argument `extract` arms.

**What is wrong.** BUG-007's shape, again: `ade create out.adf --format=json` prints the human summary and exits 0. A script cannot tell the flag was ignored. BUG-007's own entry predicted it — "each command added since simply did not wire it up" — and the three commands here all produce a file rather than a report, which is presumably why nobody thought of their output as a surface.

**Correct behaviour.** BUG-007's honest interim: refuse the flag with exit 2 and say the command reports in text only, which is what `mkdir` and `put` do from the start. Or emit a small document (`{"written": path, "bytes": n}`), with an inventory entry under D-015.

**Not fixed here** because it is outside the change that found it (Maintenance Rule 8). `cli/tests/json_flag.rs` is the place for the test.

**Fixed 2026-10-22, by emitting rather than refusing.** BUG-007 called emitting the better contract and refusing the honest interim; these three have obvious records. `create` reports what it wrote, its type and volume name; `convert` reports the same `from`, `to`, labels and `conversion` fields as a row of `formats`, plus what it wrote — and in JSON the verdict travels inside the document rather than as a prose line before it; `extract` to a file reports the bytes recovered against the declared size, `complete`, and each structural fault with a stable code (`data-block-zeroed`, `-wrong-type`, `-wrong-owner`, `-out-of-sequence`, `-oversized`). `extract` to stdout cannot report, since stdout is the file, and refuses with exit 2. All three are built in the API and inventoried, so IMP-011's trap is not repeated; schema **1.10 → 1.11**.

**The class, not just the instance.** `every_command_either_emits_json_or_refuses_it` reads the command list from `ade --help` and requires each to be classified and to behave as classified, so the next command added without a decision about the flag fails the build. Shown to catch BUG-012 by putting it back.


### BUG-011 A path with an accented name cannot be looked up: `ade extract disk.adf für.txt` finds nothing
**Severity:** medium
**Status:** fixed
**Found:** 2026-10-11, writing `ade put`, which had to avoid it.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), `Volume::lookup`, and every command that resolves a path through it — `extract`, `ls <path>`, the CLI's `--partition` paths.

**What is wrong.** `lookup` takes a `&str` and compares each component's **UTF-8 bytes** against the entry's name, which is **Latin-1**. `ü` is `C3 BC` in one and `FC` in the other, so they never match. Reproduced: a disk holding `für.txt` lists it under `ade ls`, and `ade extract disk.adf für.txt out` says `no such entry: für.txt`.

**Why nothing caught it.** The corpus is overwhelmingly ASCII, and every lookup test uses ASCII names; `ls` without a path and `extract --all` go through the walk, which never compares names.

**Correct behaviour.** Convert each component to Latin-1 before comparing, refusing a character with no Latin-1 byte — what `ade_core::edit::amiga_name` and `Session::directory` already do. That is the fix to lift into `lookup`, or into a byte-taking variant beside it.

**Fixed 2026-10-22.** `lookup` converts each component to Latin-1 before comparing, and a component with no Latin-1 form is not found rather than matched against something. `Session::directory`'s component-by-component workaround from F-031 is gone; it calls `lookup` again. Two regression tests, both shown to fail on the old code: `an_accented_path_is_found_by_name` across all six dostypes — including that accented letters fold case only on an international volume (C-006) — and `a_file_put_under_an_accented_name_extracts_by_that_name` from the command line.


### BUG-010 Any file that was not a floppy was called a hardfile

**Severity:** Medium
**Found:** 2026-09-01, reported from the GUI: dragging three files out of a disk and dropping them back on the window
**Where:** [src/container/src/sniff.rs](../src/container/src/sniff.rs), the sniffing cascade's final fallback.

**What was wrong.** The cascade ends by testing the size against a floppy geometry, and everything that failed that test became `Kind::Hardfile`. A 5,732-byte Amiga executable was therefore opened as a hard disk, reported as `hardfile (raw volume)` and then as damaged — `no rootblock at block 393`. Three of them made three rows in the window, each explaining nothing.

**A hardfile is a raw volume** — bootblock, rootblock, bitmap, exactly like a floppy but larger — so its first three bytes are `DOS` (SPEC §Hardfiles). Size alone is not evidence of anything; it is the *absence* of evidence, and the fallback was treating it as the presence of some.

**Fixed 2026-09-01.** The fallback requires the `DOS` prefix, and yields `Kind::Unknown` otherwise. `Unknown` rather than a refusal, because C-008 keeps the bootblock and the filesystem as separate facts: a file of the right shape with an unrecognised bootblock is still worth opening and describing.

**Measured: the whole corpus is classified identically.** All 7 corpus images detected as hardfiles begin `DOS`, and the container counts across all 4,652 are unchanged — as are 3606 mounted and 2850 sound.

**The window now declines what it cannot recognise.** `ade_image_recognised` is the new ABI predicate, because a front end has to tell "no kind of disk image" from "recognised and holds no volume". A DMS archive or an IPF is the second and is worth opening to say so (IMP-006); an executable is neither and gets one message instead of a permanent row. An unformatted 901,120-byte file stays in the first category: recognised by its size, holding no volume, and worth showing.

### BUG-009 A disk with extra cylinders is unmountable: the rootblock is at 880, not at the midpoint

**Severity:** Medium
**Found:** 2026-08-31, while measuring geometries for F-025 (disk creation)
**Where:** [src/block/src/lib.rs](../src/block/src/lib.rs), `Geometry::root_block`, and everything that mounts through it.

**What is wrong.** ADE computes the rootblock as `(numReserved + highKey) / 2` from the image's **whole** block count, which BUG-002 established as the documented formula. On a disk with extra cylinders that gives the wrong answer: a 1804-block image puts ADE at block 902, where it finds a file header, and reports `no rootblock at block 902`. The volume is unmountable.

**The rootblock is at 880.** Measured across the corpus: of six non-standard floppy-sized images, **five** hold a valid rootblock at 880 and none holds one where ADE looks.

| image | blocks | ADE looks at |
|---|---|---|
| `Account Master v2.0 (1992)(Platt, Martin)[u]` | 1738 | 869 |
| `Chambers of Shaolin_Disk2` | 1804 | 902 |
| `Lingo` | 1782 | 891 |
| `Preis ist Heiss, Der` | 1804 | 902 |
| `Universal Monsters & Superhero` | 1804 | 902 |

**Why.** These are not larger volumes. They are ordinary 80-cylinder AmigaDOS filesystems in files that hold extra tracks — written past cylinder 79 by a drive that could seek there, or, in the `[u]` case, a dump that stopped early. The filesystem is an 880 KB filesystem either way, so its rootblock sits where an 880 KB filesystem puts it. The formula is right about a volume and wrong about a *file that contains* one.

ADFlib agrees and says so more clearly: it reports `adfReadRootBlock : id not found` for such an image, having looked in the standard place.

**Correct behaviour.** `Geometry::root_block` stays correct as the formula. What was wrong is feeding it a block count taken from the *file's* length, when the volume may be smaller than the file that holds it.

**Fixed 2026-08-31.** `volume_geometry` in `inspect.rs` tries the file's own geometry first — so every image that mounted before mounts identically — and only if its rootblock does not validate does it try the standard floppy shapes, **largest first**, adopting one only when the file can satisfy it *and* a real rootblock is actually at its position. It can therefore rescue an image but never invent one. Largest-first matters: tried the other way, an oversized HD image would be read as a DD volume the moment block 880 held something rootblock-shaped, and on an HD disk that block is ordinary data.

Applied at all three places a geometry is built — `inspect_bytes`, `Image::from_bytes` and `Image::open_lazy`. The first attempt fixed only one, and `ade info` still reported no volume.

**Measured across the whole corpus: 5 images began mounting and 0 stopped.** 3601 → 3606 of 4652.

| image | file | now mounts as |
|---|---|---|
| `Chambers of Shaolin_Disk2` | 923,648 | `CHAMBER OF SHAOLIN - QUARTEX` |
| `Lingo` | 912,384 | `LINGO` |
| `Preis ist Heiss, Der` | 923,648 | `Der Preis ist heiss` |
| `Universal Monsters & Superhero` | 923,648 | `THE ONE (B)` |
| `Workbench v1.4a15 rev 36.1 (1989)(Commodore)(alpha)` | 908,323 | `Workbench1.4A15` |

**Checked against the oracle, not just against mounting.** A wrongly adopted geometry can find a rootblock-shaped block and produce confident nonsense, so the rescued images are extracted and diffed against ADFlib: **97 files compared, 97 byte-identical**. ADFlib had the right answer all along and says it plainly — `Volume : Floppy 880 KBytes, "LINGO" between sectors [0-1759]` for a 912,384-byte file.

**The truncated case is deliberately not rescued.** `Account Master v2.0 [u]` is 1738 blocks with its rootblock at 880: the volume it belongs to is a DD floppy and the file cannot cover one. Mounting it would mean claiming an extent the bytes do not have, so ADE still reports no volume — which for a dump TOSEC itself tags as underdumped is the honest answer.

**Not reachable from `ade create`.** Creating such a disk was considered for F-025 and dropped: an extra-cylinder image is an artefact of dumping, not of formatting, and writing one would have produced a file matching no real disk.




### BUG-007 `--format=json` is accepted and silently ignored by four commands
**Severity:** medium
**Status:** fixed
**Found:** 2026-08-28, auditing F-015's status against what the binary does.
**Where:** [cli/src/main.rs](../cli/src/main.rs), the `diff`, `consolidate`, `identify` and `formats` arms.

**What is wrong.** `--format=json` is parsed globally, and `info`, `ls`, `check` and `batch` honour it. The other four accept the flag, print text, and exit 0. `ade --format=json identify --datfiles=… disk.adf` produces a human report with no indication that the flag did nothing.

**Why it matters more than the missing output.** F-015 makes the JSON surface a stability commitment, and a script's normal way to ask "is this supported?" is to pass the flag and check the exit code. Silently ignoring it means a caller cannot tell an unsupported command from a successful one, and the failure surfaces downstream as a parse error against text that was never meant to be parsed. Refusing the flag would be a worse feature but a better contract.

**Correct behaviour.** Either emit JSON from all four — `diff` and `consolidate` have obvious record shapes, and `identify` already has one internally — or reject the flag with exit code 2 (usage) naming the commands that support it. Emitting is preferable; rejecting is the honest interim.

**Not a regression.** The flag has been global since IMP-001 on 2026-08-22, and each command added since simply did not wire it up.

**Fixed 2026-08-28 by emitting, not by rejecting.** All four now honour the flag: `formats` produces the whole conversion matrix, `diff` and `consolidate` a document each, and `identify` one JSON object per image as JSON Lines — the shape `batch` already uses, so a run over thousands of images is readable as it goes rather than only once it ends.

**The new shapes were the part worth thinking about**, because F-015 makes them a commitment the moment they ship, and a field is unconstrained exactly once:

- **The conversion matrix is keyed on codes, not on prose.** `Kind` gained `code()` — `adf`, `extended-adf`, `scp` — because `Display` produces `ADF (DD, 80 cylinders)`, a sentence carrying a geometry that varies between images of one kind. Matching on that is parsing prose. The display strings are alongside as `from_label` / `to_label` for anything rendering the matrix.
- **A conversion separates what it is from why.** `kind` is `lossless` / `lossy` / `not implemented` / `refused`; `reason` is the sentence. F-016 turns on the difference between the last two — refused is a decision that does not expire, not-implemented is a gap with a cause — and they invite opposite follow-up, so a caller must not have to read English to tell them apart.
- **`consolidate` reports `can_vote`.** With two dumps every disagreement ties by definition, so `unresolved_sectors` is arithmetic rather than damage; a caller ranking by it without this field would call every two-dump run the most broken thing it had seen.
- **`diff` lists which sectors moved, not merely how many.** The whole reason to compare two dumps is to act on the answer, and a disk holds 1760 sectors, so the list is bounded by the format rather than by a cap.
- **`identify` returns every match with `ambiguous`.** A caller taking `matches[0]` without checking would be choosing on ADE's behalf. *(The "71 collisions" originally cited here were re-measured on 2026-08-29 and are duplicate content under different names, not collisions; `identify` now says which kind of several a match is.)*

**One inconsistency found and left alone**: `diff`'s sector numbers are absolute while `consolidate`'s are within their track — sector 2 of track 1 is absolute sector 13, and the two commands report it differently. Both are right where they sit, since `consolidate`'s numbers live inside the track object that owns them. It is now stated in the doc comment rather than left for someone to discover by comparing two outputs of the same disk.

**`--output`'s confirmation moved to stderr under JSON only.** Announcing the merged image on stdout would put a line of prose in the middle of a JSON document, which is then not a JSON document. The first attempt moved it for *both* formats and an existing test caught it — fixing the JSON surface is no reason to move a line a text-mode script may already be reading, and "the text output is unchanged" had been asserted a few minutes earlier on the case that happened not to use `--output`.

**Verified**: 400 corpus images through `identify --format=json` gave 400 valid JSON Lines, zero malformed, zero non-ASCII; 50 documents from `diff` and `consolidate` over corpus pairs, zero malformed. Text output for all four commands is byte-identical to before. 12 new tests — 7 on the shapes, 5 on the flag being honoured, the latter checking that the flag *changes what comes out*, since a test asserting only "exit code 0" would have passed throughout the bug's life.

### BUG-008 `ade formats` panics on a closed pipe
**Severity:** low
**Status:** fixed
**Found:** 2026-08-28, running `ade formats | head` while checking what SCP conversion reported.
**Where:** [cli/src/main.rs](../cli/src/main.rs), the `formats` arm.

**What is wrong.** `ade formats | head` panics with `failed printing to stdout: Broken pipe (os error 32)`. The matrix is 70-odd lines, so piping it to `head` or `grep -m1` is the obvious way to read it.

**This is a known defect returning.** IMP-001 fixed exactly this for `info` and `ls` on 2026-08-22: `println!` panics on a closed pipe, `SIGPIPE` cannot be restored without `unsafe`, and all output was routed through an `emit` helper that treats a closed pipe as the ordinary end of a command. `formats` was added afterwards and writes with `println!` directly, so it never got the fix — the helper exists and is simply not used here.

**Correct behaviour.** Route the matrix through `emit` like every other command. Worth checking the other later arms at the same time, since the same omission is available to each of them.

**Fixed 2026-08-28, and it was six commands rather than one.** Checking the other arms found `--help`, `--version`, `convert`, `diff` and `consolidate` doing the same thing — every command written after IMP-001, and none of the ones written before it. The defect is not really "`formats` used `println!`"; it is that the rule lived only in a doc comment, where each new command had to rediscover it.

So three things changed rather than one. The direct writes are gone. `emit_lines` now exists for the common case — a command with a block of output — so the pattern to copy is one call rather than a loop somebody might not write. And `cli/tests/pipes.rs` runs commands into a reader that stops, asserting none exits 101, which is what a panic looks like from outside.

**The test was checked against the bug**, not just against the fix: restoring `println!` in `formats` makes it fail with `` `ade formats` panicked when its output was not read ``. A regression test that has never seen the regression is a guess.

**One consequence worth knowing.** `println!` flushes on every newline; a locked writer flushed once at the end does not. So output now reaches the pipe in one block, which is why `--help` never panicked in practice even before the fix — 1.5 KB fits the 64 KB pipe buffer, and the writer never learns the reader is gone. `formats` panicked because `println!` flushed line by line and met the closed pipe on line two. That also means `cli/tests/pipes.rs` is a net rather than a proof: a small command may pass whether or not it is correct, which is why the deterministic check on `emit_lines` lives in `main.rs`'s own tests against a writer that fails on demand.

**Verified identical.** `formats`, `--help`, `--version`, `diff` and `consolidate` produce byte-identical output before and after.


### BUG-006 The fixture generator panicked on any volume larger than ~2 MB
**Severity:** medium
**Status:** fixed
**Found:** 2026-08-24, on the first attempt to generate a hardfile for Phase 2's RDB work.
**Where:** [tools/fixtures/src/lib.rs](../tools/fixtures/src/lib.rs), `Volume::write_bitmap`.

**What was wrong.** The generator wrote exactly one bitmap block. One 512-byte bitmap block covers `(512/4 - 1) × 32 = 4064` blocks, so any volume above that — anything past about 2 MB — overran it:

```
index out of bounds: the len is 512 but the index is 1024
```

An 8 MB hardfile, the smallest thing worth testing RDB against, needs five bitmap blocks. A real volume of that size stores their pointers in the rootblock's 25 `bm_pages` slots, and past 25 of them in a `bm_ext` chain.

**Why it went unnoticed.** Every fixture until now was a floppy: 1760 blocks for DD, 3520 for HD, both comfortably inside one bitmap block. The limit only appears when a volume needs a second one, and nothing before Phase 2 asked for a volume that large.

Loud rather than silent, at least — a panic, not a wrong answer. But it made the whole hardfile and RDB branch of Phase 2 unreachable.

**Fixed 2026-08-24.** `write_bitmap` allocates as many bitmap blocks as the geometry needs, fills the rootblock's `bm_pages`, and chains beyond 25 through `bm_ext` — which `Bitmap::read` already followed, so the reader was ahead of the generator here.

### BUG-005 Reading a hard link returned an empty file, silently
**Severity:** high
**Status:** fixed
**Found:** 2026-08-24, on the first Phase 2 task — before writing link support, checking what the existing code already did with one.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), `Volume::read_file`.

**What was wrong.** `EntryKind::HardLinkFile.is_file()` returns true, and `read_file` accepted anything for which it did. But a hard-link block holds **no data of its own**: its `real_entry` field names the block it stands for (ADF FAQ §4.6). `read_file` therefore read the link block's own — empty — data-block table and returned `Ok("")`.

`real_entry` was parsed into `Entry` and never read by anything.

```
real.txt: kind=file     -> Ok("the actual contents")
link.txt: kind=linkfile -> Ok("")
```

No error, no shortfall, no fault. A caller extracting a hard link got a zero-byte file and nothing to suggest it was wrong — the silent wrong answer this project treats as the worst failure shape, and worse here than a refusal would have been.

**Why nothing caught it.** The corpus contains no links at all — none in 8865 entries sampled — because they are FFS-only and rare on floppies. The fixture generator could not build one either, so neither mechanism had material. It surfaced only because the Phase 2 task was "links" and the first step was to look at what already happened.

**Fixed 2026-08-24** as part of link support: `Volume::resolve` follows `real_entry` with a visited set and a bounds check, `read_file` resolves before reading, and `ade ls` shows link targets. See the Phase 2 entry in CHANGELOG.

### BUG-004 The fixture generator wrote the bitmap checksum into the map
**Severity:** medium
**Status:** fixed
**Found:** 2026-08-24, while building the F-010 health report — generated volumes reported 27 orphaned blocks where real disks reported none.
**Where:** [tools/fixtures/src/lib.rs](../tools/fixtures/src/lib.rs), `Volume::write_bitmap`.

**What was wrong.** The bitmap block is the **one exception** to the usual block layout: its checksum sits at offset 0 and the map runs from offset 4 (ADF FAQ §4.3, SPEC §Bitmap). Every other block type reserves 0 for the primary type and keeps the checksum at 20.

`write_bitmap` wrote it at 20, where the map's fifth word lives, silently overwriting the bits covering blocks 130–161. Fixtures therefore claimed around thirty blocks were allocated that nothing referenced.

**Why it hid.** The normal checksum is defined so the whole block sums to zero, which makes *validation* insensitive to where the field sits: checking against offset 20 succeeds on a block whose checksum is at 0. So the malformed fixtures passed their own checksum test, and ADE's reader — which also validated at offset 20 — agreed with them. The offset only matters for writing, and for not losing the map words it displaces.

**How it surfaced.** Not from a test, but from the disagreement between fixtures and reality: the health report showed 0 orphaned blocks on real disks and 27 on generated ones. That is D-010's two-mechanism design working in the direction I had not anticipated — the argument for the corpus was always that it would catch the *parser* being wrong, and here it caught the *generator*.

**Fixed 2026-08-24.** `normal_checksum_at(block, field)` in the fixtures crate and `checksum::normal_at` in `ade-block`; the bitmap writer uses field 0. `ade-block::checksum` gained `sums_to_zero`, which states the invariant directly and is what `Bitmap::read` now uses, since it is true regardless of layout.

### BUG-003 `read_file` allocated an attacker-controlled amount before reading anything
**Severity:** high
**Status:** fixed
**Found:** 2026-08-24, while applying IMP-003 — by mutation-testing `walk` and finding the 4 GB allocation was not in `walk` at all.
**Where:** [src/filesystem/src/volume.rs](../src/filesystem/src/volume.rs), `Volume::read_file`.

**What was wrong.** `Vec::with_capacity(entry.byte_size as usize)`. `byte_size` is a `u32` read straight off the disk, so a crafted or corrupt file header could claim up to 4,294,967,295 bytes on an 880 KB floppy — and ADE would try to allocate exactly that, before reading a single data block.

```
memory allocation of 4294967295 bytes failed
```

**Why it matters.** This is AV-005 — resource exhaustion from untrusted input — in one line, on the *plain ADF* path rather than in decompression where the vector was originally expected. It is the same failure class as the reference implementation's 29 GB blow-up that SPEC §Corpus observations holds up as the bar ADE clears, which ADE did not in fact clear.

It also passed 900,000 fuzz cases unnoticed. The harness asserts on *output* size, and a `with_capacity` that merely succeeds produces no output and no failure — so a several-hundred-megabyte allocation looked exactly like a clean run. Reserving is invisible to an output-bounds check.

**Fixed 2026-08-24.** The reservation is clamped to the volume's own size: `byte_size` is a hint, and the volume is the bound. A file cannot exceed the medium holding it.

Test `a_file_header_claiming_four_gigabytes_must_not_allocate_it` pins it, and runs under the ordinary suite.

**Follow-up worth noting.** The fuzz harness cannot see allocation that is never used. Catching this class properly needs either an allocator hook — which requires the `unsafe` the workspace forbids (D-001) — or explicit assertions at each point where a length from disk sizes an allocation. The second is tractable and there are few such points; it is not yet done.

### BUG-001 `Dostype::is_international()` is wrong for `DOS\4` and `DOS\5`
**Severity:** high
**Status:** fixed
**Found:** 2026-08-22, during the SPEC.md research pass (not by testing — no fixture exercises it yet).
**Where:** [src/filesystem/src/dostype.rs](../src/filesystem/src/dostype.rs), `Dostype::is_international`.

**What is wrong.** The method returns `flags & FLAG_INTL != 0`. Per [FAQ §4.1], when the dircache bit (2) is set the volume **is** international but the INTL bit (1) is left **clear**. So `DOS\4` and `DOS\5` report `is_international() == false` when they are international. [AOS-LNFS] adds that `DOS\6` and `DOS\7` are always international too.

**Why it matters.** `toupper` is the only difference between the two directory hash functions (SPEC §Directory hashing). Getting it wrong does not produce an error — it produces a hash that misses, so entries are reported "not found" on a structurally perfect disk. A silent wrong answer in the lookup path is the worst failure shape for a forensic tool.

**Correct behaviour.** International hashing applies when bit 1 **or** bit 2 is set, or when the dostype is `DOS\6`/`DOS\7`. See **C-006**.

**Notes.** The existing unit test `decodes_the_documented_bits` asserts the wrong behaviour (`assert!(dostype(2).is_international())` passes, but nothing asserts the `DOS\4` case), so the fix needs a test change, not just a code change. Worth keeping a distinct accessor for the raw flag bit, since a health report may want to say "dircache set, INTL bit clear" as an observation.

**Fixed 2026-08-22.** The fix was larger than "add an OR". `DOS\6` and `DOS\7` are `0b110` and `0b111` — the two combinations the classic encoding never used, *because* dircache implies international, which is exactly why LNFS was able to claim them. They are therefore dostypes rather than bit patterns and cannot be bit-decoded at all: the old `has_dircache()` reported them as dircache volumes, a second wrong answer the original report had not spotted.

Replaced the bit predicates with a `Mode` enum (`Classic` / `DirCache` / `LongNames`) resolved from the whole flags byte, plus `intl_flag_set()` to expose the raw bit separately so a health report can state what the disk says beside what it means. `mode()` matches `6 | 7` on the full byte, so a value that merely ends in `110` is treated as classic-with-unrecognised-bits rather than mistaken for LNFS.

**Verified against the corpus.** Surveying 4288 TOSEC images: 20 are `DOS\5`, every one of which reports `is_international() == true` with the stored INTL bit clear. All 20 would have hashed wrongly before the fix. The survey also found three images with a flags byte of `0x32`, now rendered as `DOS\50 (OFS, INTL, unknown bits 0x30)` rather than silently truncated.

Tests: `matches_the_full_dostype_table` walks all eight dostypes; `dircache_is_international_with_the_intl_bit_clear` and `lnfs_is_not_decoded_as_intl_plus_dircache` pin the two traps; `a_high_bit_does_not_turn_a_byte_into_lnfs` pins the whole-byte match.

### BUG-002 `Geometry::midpoint()` approximates the documented rootblock formula
**Severity:** low
**Status:** fixed
**Found:** 2026-08-22, during the SPEC.md research pass.
**Where:** [src/block/src/lib.rs](../src/block/src/lib.rs), `Geometry::midpoint`.

**What is wrong.** `midpoint()` computes `total_blocks / 2`. The documented location is `rootKey = (numReserved + highKey) / 2` where `highKey = numCyls * numSurfaces * numBlocksPerTrack - 1` [FAQ §4.2]. The two agree for DD and HD floppies with the usual two reserved blocks, and disagree once `numReserved` rises — e.g. four reserved blocks over 1000 total gives 501, not 500.

**Why it is deferred.** Not reachable today: `Geometry` has no `reserved` field and the only constructible geometries are the floppy constants, for which the answer is correct. It becomes live with RDB partitions in Phase 2, where `Reserved` comes from the partition's DOSEnvVec.

**Correct behaviour.** Carry `reserved` in `Geometry` and implement the documented formula. The doc comment should cite [FAQ §4.2] rather than describing the value as "the volume midpoint", which is the coincidence rather than the rule.

**Fixed 2026-08-22**, ahead of its deferral, because the API change was cheapest with almost nothing depending on it. `Geometry` gained a `reserved` field (`FLOPPY_RESERVED = 2` for the floppy constants, a fifth `new()` parameter otherwise), and `midpoint()` was renamed to `root_block()` implementing `(numReserved + highKey) / 2`. The rename matters: "midpoint" named the coincidence, not the rule.

`new()` also now rejects `reserved >= total_blocks` with a new `GeometryError::ReservedExceedsVolume`, since a volume that reserves itself entirely has no addressable blocks.

Test `root_block_follows_the_documented_formula_not_the_midpoint` uses a 1000-block geometry with four reserved, where the formula gives 501 and the old code gave 500, and separately asserts the two still agree for DD and HD.


## Won't Fix

_None._

## Deferred

_None._
