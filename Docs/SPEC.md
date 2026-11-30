> **Status:** Active
> **Provenance:** Claude (research pass against primary sources, 2026-08-22)
> **Last reviewed:** 2026-08-22
> **Why this status:** Filled in from primary documentation for Phase 1. Sections marked *Unverified* are deferred to the phase that needs them.

# Spec — Amiga disk & filesystem formats

The authoritative technical reference for the formats ADE reads and writes. This is the **how it works** (structures, constants, layouts); the **what it does** is [FEATURES.md](FEATURES.md) and the **why** is [DECISIONS.md](DECISIONS.md).

## Sources

Cited inline by key. These are ground truth; this document records ADE's working understanding of them.

| Key | Source |
|---|---|
| **[FAQ]** | Laurent Clévy, *The .ADF (Amiga Disk File) format FAQ* — <http://lclevy.free.fr/adflib/adf_info.html>. Section numbers refer to that document. |
| **[AFFS]** | Linux kernel AFFS driver documentation — <https://www.kernel.org/doc/html/latest/filesystems/affs.html> |
| **[AOS-LNFS]** | *DCFS and LNFS Low Level Data Structures*, AmigaOS Documentation Wiki — <https://wiki.amigaos.net/wiki/DCFS_and_LNFS_Low_Level_Data_Structures> |
| **[MDFS]** | *Amiga disk format*, mdfs.net — <https://mdfs.net/Docs/Comp/Disk/Format/Amiga>. MFM sector layout. |
| **[SCP]** | Jim Drew, *SuperCard Pro Image File Specification v2.5* — <https://www.cbmstuff.com/downloads/scp/scp_image_specs.txt> |
| **[AMIGAWIKI]** | *Filesystem*, amiga-wiki — <https://www.amigawiki.org/doku.php?id=en:system:filesystem>. Dostype table. |
| **[DISKTYPE]** | `disktype`, `amiga.c` — the filesystem-identifier table of a working detector, consulted as a second opinion on the registry. Read as data, never as an implementation to copy (D-002 applies to it as it does to ADFlib). |
| **[HYPERION-FS]** | *list of all FS indentificators*, Hyperion Entertainment forums — <https://forum.hyperion-entertainment.com/viewtopic.php?t=2343>. Community-assembled; treated as a lead, not as ground truth. |
| **[RKRM]** | *Amiga ROM Kernel Reference Manual: Devices*, Appendix C — MFM track format. Not yet consulted; Phase 4. |
| **[CORPUS]** | Direct survey of 4288 TOSEC Amiga ADF images held locally, 2026-08-22. **Observation, not specification** — it records what real images do, which is frequently not what the documentation says. See §Corpus observations. |

**ADFlib's source is deliberately absent.** Under D-002 it is a black-box differential-test oracle, run as a separate binary and diffed against. Reading it to inform this document would muddy provenance and forfeit the licence freedom that decision preserves.

## Conventions

- **Endianness.** All multi-byte on-disk integers are big-endian (68k "Motorola order"). Values are unsigned unless noted. [FAQ §1.3]
- **`BSIZE`** is the block size in bytes — 512 for floppies, configurable for hard disks (512/1024/2048/4096) [AFFS]. Layouts below are given as `offset` from the block start, with negative offsets written as `BSIZE-n` because many fields are anchored to the block *end*.
- **Block pointers** are block numbers, counting from 0. *Logical* pointers are relative to the start of a volume, *physical* to the start of the media; for floppies they coincide. Within a partition, pointers are relative to the partition's first block. [FAQ §1.3, §6.3]
- A **word**/**short** is 2 bytes, a **long** is 4 bytes.

## Layers

ADE spans six format layers (see [ARCHITECTURE.md](ARCHITECTURE.md) for the module mapping):

1. **Flux** — SCP, extended-ADF (MFM track data), optional IPF-read.
2. **Track / MFM** — MFM encoding, sync words (0x4489), track gaps.
3. **Sector / block** — 512-byte blocks, checksums, the allocation bitmap.
4. **Filesystem** — OFS/FFS, dostypes, RDB partitioning.
5. **Object model** — files, directories, links, comments, metadata.
6. **Catalogue** — content hashes and dataset identity (not a disk format, but the terminal representation).

## Geometry

| | bytes/sector | sectors/track | tracks/cyl | cyls |
|---|---|---|---|---|
| DD floppy | 512 | 11 | 2 | 80 |
| HD floppy | 512 | 22 | 2 | 80 |

Block order is increasing sector, then side, then cylinder. A DD disk holds 1760 blocks (901,120 bytes — the canonical 880 KB ADF); an HD disk holds 3520 (1,802,240 bytes). [FAQ §3]

**80 cylinders is the norm, not the limit.** Drives could generally seek several tracks beyond cylinder 79, and images of 81, 82 and 83 cylinders occur in the wild — exactly `cylinders × 2 × 11 × 512` bytes, so 912,384 / 923,648 / 934,912. Extended-ADFs commonly declare 166 tracks (83 cylinders). Geometry handling must be parameterised on cylinder count rather than assuming 80. See §Corpus observations.

**But such a disk is not a larger volume, and its rootblock is still at 880.** *Measured 2026-08-31.* Of six non-standard floppy-sized corpus images, **five** hold a valid rootblock at block 880 and **none** holds one at `(numReserved + highKey) / 2` of the file's own block count. They are ordinary 80-cylinder AmigaDOS filesystems in files that happen to carry extra tracks — or, in one `[u]`-tagged case, a dump that stopped early. The rootblock formula is right about a *volume* and wrong about a *file that contains* one, and feeding it a block count taken from the file's length was BUG-009, **fixed 2026-08-31**. ADFlib had it right all along and says so plainly: `Volume : Floppy 880 KBytes, "LINGO" between sectors [0-1759]` for a 912,384-byte file.

**A reader must therefore try the file's own geometry and then the standard shapes.** ADE tries the file's first, so nothing that mounted before changes, then the standard floppy geometries largest first — adopting one only when the file can satisfy it and a real rootblock is genuinely at its position. Largest first is not arbitrary: on an HD disk, block 880 is ordinary data, so a DD candidate tried first would claim an oversized HD image the moment that block happened to look like a rootblock. A file **shorter** than any standard geometry is not rescued, because it does not contain a whole volume.

This is also why `ade create` offers no cylinder count. An extra-cylinder image is an artefact of dumping, not of formatting; writing one would produce a file matching no real disk.

### 5.25-inch disks

*Sourced 2026-08-31; no corpus material.*

The A1020 is a 40-track drive, giving **440 KB** through `trackdisk.device` — `40 × 2 × 11 × 512 = 450,560` bytes, 880 blocks, rootblock at `(2 + 879) / 2 = 440`. The layout is the ordinary one at a smaller block count, not a different structure.

**Unverifiable against the oracle.** ADFlib refuses the size outright — `adfMountDev : unknown device type` — before it reaches any filesystem, so it can say nothing about such an image either way. That is a gap in the oracle rather than a disagreement, and it is a different thing from the extra-cylinder case above, where ADFlib mounted the device and then found no rootblock. ADE writes 5.25" disks on the strength of the formula being verified at 1760, 3520 and 16,384 blocks elsewhere, and on the fixture generator agreeing at 880.

### Locating the rootblock

The rootblock sits at the volume midpoint, but **it must be computed, not read from the bootblock** — see C-007. [FAQ §4.2]

```
numCyls = highCyl - lowCyl + 1
highKey = numCyls * numSurfaces * numBlocksPerTrack - 1
rootKey = (numReserved + highKey) / 2        # integer division
```

For a DD floppy: `highKey = 1759`, `numReserved = 2`, so `rootKey = 880`. For HD: `rootKey = 1760`. Note that `(numReserved + highKey) / 2` coincides with `total_blocks / 2` only when `numReserved == 1`; for partitions with other reserved counts the two diverge, so the documented formula is the one to implement.

## Checksums

**Two different algorithms, at two different offsets.** Confusing them is a silent-corruption bug, not a loud one.

### Bootblock checksum — offset 4, add-with-carry then complement

Over the whole bootblock (1024 bytes on floppy; `Bootblocks * BSIZE` on hard disk), with the checksum field zeroed first: [FAQ §4.1]

```
sum = 0
for each big-endian u32 d in block:
    prev = sum
    sum = (sum + d) mod 2^32
    if sum < prev:          # carry out
        sum = sum + 1
sum = NOT sum               # one's complement
```

### Normal block checksum — offset 20, plain sum then negate

Used by every other block type — rootblock, directory, file header, file extension, OFS data, bitmap, dircache, and the RDB family. With the checksum field zeroed first: [FAQ §4.2.3]

```
sum = 0
for each big-endian u32 d in block:
    sum = (sum + d) mod 2^32
sum = -sum                  # two's complement negation
```

## Bootblock

Blocks 0–1 on a floppy. On a hard disk the count comes from `DosEnvVec->Bootblocks`. [FAQ §4.1]

| offset | type | count | name | meaning |
|---|---|---|---|---|
| 0x00 | char | 4 | DiskType | `'D' 'O' 'S'` + flags byte |
| 0x04 | ulong | 1 | Chksum | bootblock checksum (see above) |
| 0x08 | ulong | 1 | Rootblock | **unreliable — see C-007** |
| 0x0c | char | * | boot code | 1012 bytes on floppy |

AmigaDOS executes the boot code when the checksum and DiskType are valid. **ADE never executes it** (AV-002, D-006); the bootblock is parsed, checksummed, and virus-scanned only (F-011).

A bootblock beginning `PFS` indicates the Professional File System, not AmigaDOS. [FAQ §4.1] Other non-`DOS` prefixes exist (`SFS`, `KICK`); ADE reports them rather than guessing.

## Dostypes

The flags byte after the `DOS` prefix. [FAQ §4.1]

| Bit | Set | Clear |
|---|---|---|
| 0 | FFS | OFS |
| 1 | INTL only | no INTL |
| 2 | DIRC **and** INTL | no DIRC, no INTL |

| Value | Name | Filesystem | INTL | DIRC | Linux AFFS |
|---|---|---|---|---|---|
| `DOS\0` | OFS | OFS | no | no | read/write |
| `DOS\1` | FFS | FFS | no | no | read/write |
| `DOS\2` | OFS-INTL | OFS | yes | no | read/write |
| `DOS\3` | FFS-INTL | FFS | yes | no | read/write |
| `DOS\4` | OFS-DC | OFS | **yes** | yes | read-only |
| `DOS\5` | FFS-DC | FFS | **yes** | yes | read-only |
| `DOS\6` | OFS-LNFS | OFS | yes | no | unsupported |
| `DOS\7` | FFS-LNFS | FFS | yes | no | unsupported |

Support column from [AFFS], which documents only `DOS\0`–`DOS\5`.

**Bold INTL means international hashing applies while the stored bit is clear** — true of `DOS\4` and `DOS\5` only. `DOS\6` and `DOS\7` are international *and* carry the bit (6 is `0b110`, 7 is `0b111`), so reading the bit alone gets the hash right on LNFS by luck and wrong on dircache by design. Both are still misclassified by a bit-pattern decoder, which is the separate trap below.

### The wider dostype registry

*Surveyed 2026-08-24 across [AMIGAWIKI], [DISKTYPE], [HYPERION-FS] and [AFFS]; cross-checked against the corpus.*

Two conclusions, and the first closes a question rather than opening one.

**`DOS\0`–`DOS\7` is the complete AmigaDOS set.** No source consulted knows a `DOS\8` or `DOS\9`. The eight above are all of them, so ADE's enumeration is complete and a ninth need not be designed for. One loose end: [HYPERION-FS] lists an `ID_VP255_DOS_DISK` labelled "FFS9", and no source found gives its byte value or says what it is. It is recorded here as a lead, not as a fact — if a `DOS\`-prefixed value outside 0–7 ever turns up, this is the thread to pull.

**AmigaDOS is one family among many, and the rest must be identified and declined.** A dostype is a 4-byte tag, and the AmigaDOS test is `dostype & 0xFFFFFF00 == 0x444F5300` — everything below fails it and none of it is ADE's to mount:

| Family | Values | Filesystem |
|---|---|---|
| muFS | `muFS`, `muF\0`–`muF\5` | MultiUser FFS — the OFS/FFS matrix again, with ownership |
| PFS | `PFS\0`–`PFS\3`, `PDS\2`, `PDS\3`, `muPF` (`0x6D755046`) | Professional File System; `PDS` is the direct-SCSI build |
| SFS | `SFS\0`, `SFS\2`, `SFS\3` | Smart File System. `SFS\1` was a beta and is **format-incompatible** with `SFS\2` |
| AFS | `AFS\0`, `AFS\1`, `AFS\2`, `muAF` (`0x6D754146`) | Ami-File-Safe; `AFS\1` Pro, `AFS\2` User |
| Other Amiga | `CFS\0`, `JXF\4`, `BOX\0` | CFS, JXFS, BoxFS |
| AmigaOS 4 era | `NTFS`, `FAT2`, `FATX`, `EXT\2`, `HFS\0` | host filesystems reached through OS4 handlers |
| Unix | `UNI\0`–`UNI\2` (Amix), `NBR\7`, `NBS\1`, `NBU\7` (NetBSD), `LNX\0`, `MNX\0` | |
| Swap | `SWAP`, `SWP\0` | not a filesystem at all |
| Foreign | `MAC\0`, `MSD\0`, `MSH\0` | HFS, MS-DOS |
| Optical | `CD00`, `CD01`, `CDDA`, `CDFS` | |
| Bootblock only | `KICK`, `BOOU` | a Kickstart disk and a generic boot disk, not filesystems |

`resv` also appears in RDB partition tables, marking space reserved rather than formatted.

**None of this is in the corpus.** Of 4652 images, 4341 begin `DOS` and **not one** carries any other filesystem identifier — the remaining 311 are custom bootblocks (`RNC` copylock loaders, `ATN!`, `NDOS`, and a long tail of one-offs) plus 11 extended ADFs and 100 all-zero blocks. So foreign-dostype handling has no corpus material either. It matters chiefly on RDB devices, where a partition may legitimately carry any of the above and mounting it as AmigaDOS would be actively wrong; `Partition::claims_amigados` is the guard, and SPEC §Partition block already says so.

**Where a bit-pattern decoder goes wrong is not here.** These are distinct 4-byte tags, easy to tell apart. The trap is *within* the `DOS\` family, where the last byte is flags-shaped but is not purely flags — which is the next two sections.

### The dircache trap (C-006)

> "If the dircache is enabled, its flag is set (bit #2), and the international mode is also enabled, but the related flag (bit #1) will stay cleared." — [FAQ §4.1]

So `DOS\4` and `DOS\5` carry the dircache bit with the INTL bit **clear**, yet international hashing applies. Reading bit 1 alone to decide the hash function produces lookups that fail on exactly those disks — and fail *quietly*, as a "file not found" rather than an error. [AOS-LNFS] states LNFS likewise "always uses the international directory entry name hashing operation", so `DOS\6` and `DOS\7` are international too.

**International hashing applies when bit 1 OR bit 2 is set, or when the dostype is `DOS\6`/`DOS\7`.**

### LNFS (`DOS\6`, `DOS\7`)

A later extension from Olaf Barthel's FFS reimplementation (AmigaOS 4 era), raising the 30-character name limit to ~106. Structurally: the separate name and comment fields are replaced by a 112-byte **NaC** ("name and comment") array holding both as consecutive BCPL strings; if they do not fit, the comment moves to a dedicated `TYPE_COMMENT` block referenced by a new `CommentBlock` field. The rootblock gains `NumBlocksUsed` and `FileSystemType`. There is no DCFS variant of LNFS. [AOS-LNFS]

#### Field-level pass

*Done 2026-08-24 against [AOS-LNFS], discharging the open question of the same name.*

[AOS-LNFS] declares its structures in C rather than as an offset table. The offsets below are the declaration order laid out, which is safe here because the structures contain no padding — every member is naturally aligned — and because **both sum to exactly 512 bytes**, which they could not do if a field were missing or misread. Every field from 0x1F0 onward matches the classic layout exactly, which is the second check.

Entry block — the long-name form of the canonical file/directory header:

| offset | type | name | meaning |
|---|---|---|---|
| 0x000 | ulong | Type | `T_HEADER` = 2 |
| 0x004 | ulong | OwnKey | self pointer |
| 0x008 | ulong[3] | Spare1 | must be 0 (a **file** uses these for `HighSeq`, `DataSize`, `FirstData`) |
| 0x014 | ulong | Checksum | normal algorithm |
| 0x018 | ulong[72] | HashTable | hash table, or the data-block table on a file |
| 0x138 | ulong | Spare2 | must be 0 |
| 0x13c | uword | OwnerID | **same as classic** |
| 0x13e | uword | GroupID | **same as classic** |
| 0x140 | ulong | Protection | **same as classic** |
| 0x144 | ulong | Spare3 | must be 0 (a **file** uses this for `ByteSize`, as classic does) |
| 0x148 | char[112] | **NaC** | name and comment, as two consecutive BCPL strings |
| 0x1b8 | ulong | CommentBlock | `TYPE_COMMENT` block, when the comment does not fit |
| 0x1bc | ulong[2] | Spare4 | must be 0 |
| 0x1c4 | ulong[3] | Created | datestamp — **moved** from the classic 0x1a4 |
| 0x1d0 | ulong[2] | Spare5 | must be 0 |
| 0x1d8 | ulong | FirstLink | same offset as the classic `real_entry` |
| 0x1dc | ulong[5] | Spare6 | must be 0 |
| 0x1f0 | ulong | HashChain | **same as classic** |
| 0x1f4 | ulong | Parent | **same as classic** |
| 0x1f8 | ulong | DirList | **same as classic** (the `extension` field) |
| 0x1fc | long | SecondaryType | **same as classic** |

The `NaC` array holds the name then the comment, each a BCPL string — one length byte followed by that many characters, no terminator. `[6]barney[4]fred` is a complete pair; a nameless comment is `[5]wilma[0]`. 112 bytes covers both, so the practical name limit is about 106 characters. When the pair will not fit, the comment moves to a `TYPE_COMMENT` block and `CommentBlock` names it:

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | long | Type | `TYPE_COMMENT` = **64** |
| 0x04 | ulong | OwnKey | self pointer |
| 0x08 | ulong | HeaderKey | the entry block this comment belongs to |
| 0x0c | ulong[2] | Spare1 | must be 0 |
| 0x14 | long | Checksum | normal algorithm |
| 0x18 | char[80] | Comment | BCPL string, 80 bytes including the length byte |
| 0x68 | ulong[102] | Spare2 | must be 0 |

Root block — identical to the classic one but for two fields:

| offset | type | name | meaning |
|---|---|---|---|
| 0x1d4 | ulong | NumBlocksUsed | blocks allocated; **valid only when `BitmapFlag` is -1** |
| 0x1f0 | ulong | FileSystemType | the dostype signature again, or 0 for a non-LNFS filesystem |

Everything else — the hash table, `BitmapFlag` at 0x138, the 25 bitmap keys, `BitmapExtend`, all three datestamps, the 30-character volume name — sits exactly where the classic rootblock puts it. The root directory's name is still capped at 30 characters even on LNFS.

**Hashing does not change.** [AOS-LNFS] is explicit: "No change is made to the hashing algorithm. It is the same that is being used for international mode, only that the names of the files can be longer than 30 characters." So C-006 covers LNFS, and the only difference is how many characters go into the hash.

#### Why the two layouts are dangerous together

The classic and LNFS entry blocks share a primary type, a secondary type, a checksum algorithm and their whole tail. Nothing in the block itself says which layout it is — **only the volume's dostype does**. Read one as the other and:

- The classic **name** field at 0x1b0 lands inside LNFS's `Spare6`, so a classic reader finds an empty name on every LNFS entry.
- The classic **datestamp** at 0x1a4–0x1b0 lands inside the `NaC` array, so a classic reader parses name characters as a date.
- An LNFS reader pointed at a classic block reads the comment field as the name.

Both blocks checksum correctly either way, because the checksum covers the bytes and not their meaning. This is the same class of trap as C-006 and BUG-001, and it is why the dostype must decide the layout before any field is read.

#### The oracle cannot check LNFS — it does not implement it

*Measured 2026-08-24.*

ADFlib decodes the dostype **by bit pattern**, which is exactly the trap C-006 and BUG-001 describe. `DOS\6` is `0b110` and `DOS\7` is `0b111`, so it reports them as `OFS INTL DIRCACHE` and `FFS INTL DIRCACHE` — as classic dircache volumes, which they are not. There is no LNFS mode in it at all.

It acts on that misreading. Asked to list a `DOS\7` volume from its dircache, `unadf -c` looks for cache blocks that LNFS never had:

```
Warning <adfReadDirCBlock : invalid checksum>
Warning <adfReadDirCBlock : T_DIRC not found>
Warning <adfReadDirCBlock : headerKey!=nSect>
Volume : Floppy 880 KBytes, "LongNames" ... FFS INTL DIRCACHE . Filled at 0.4%.

Using dir cache blocks.
```

— and then prints **nothing, exiting 0**. An empty listing reported as success is the worst shape a failure can take in a preservation tool: a caller scripting against the exit code concludes the disk is empty.

Two consequences follow, and the first is the harder one:

- **LNFS has no oracle.** It is absent from the corpus (§Open questions) and unimplemented in ADFlib, so it is the first structure in ADE with *neither* external check. D-010's amendment lets a generated fixture stand in for a real disk because ADFlib validates it independently; here there is nothing to do the validating. Any LNFS reader would be checked against SPEC and against itself, which is the situation D-002 gave up ADFlib's accumulated knowledge to avoid.
- **ADE must not repeat the mistake.** It does not: `Dostype::mode()` matches `6 | 7 => LongNames` *before* testing the dircache bit, so `has_dircache()` is false on an LNFS volume and no cache is looked for. That ordering is BUG-001's fix, and `dostype_lnfs.rs` pins it, because the natural way to write that function is the way ADFlib wrote it.

#### The file header is inferred, not documented

[AOS-LNFS] declares `LongNameUserDirectoryBlock`, the `CommentBlock` and the root block. **It declares no long-name file header.** The table above marks the three file-only fields (`HighSeq`/`DataSize`/`FirstData` at 0x008, `ByteSize` at 0x144) in their classic positions on the reasoning that AmigaDOS has always used one canonical 512-byte shape for both files and directories — they differ only in which overlapping fields are live — and that Hyperion describes the change as "changing the layout of the canonical file/directory header block", singular.

That reasoning is sound but it is **not a citation**. Anything built on it is built on inference, and this paragraph exists so that a future failure is diagnosed in one step rather than rediscovered.

## Rootblock

`BSIZE` bytes at the computed midpoint. [FAQ §4.2]

| offset | type | count | name | meaning |
|---|---|---|---|---|
| 0x00 | ulong | 1 | type | `T_HEADER` = 2 |
| 0x04 | ulong | 1 | header_key | unused (0) |
| 0x08 | ulong | 1 | high_seq | unused (0) |
| 0x0c | ulong | 1 | ht_size | hash table size in longs = `BSIZE/4 - 56` (72 for 512) |
| 0x10 | ulong | 1 | first_data | unused (0) |
| 0x14 | ulong | 1 | chksum | normal checksum |
| 0x18 | ulong | ht_size | ht[] | hash table — entry block numbers |
| BSIZE-200 | ulong | 1 | bm_flag | **-1 means valid** |
| BSIZE-196 | ulong | 25 | bm_pages[] | bitmap block pointers |
| BSIZE-96 | ulong | 1 | bm_ext | first bitmap extension block (hard disk) |
| BSIZE-92 | ulong | 1 | r_days | last root change — days since 1978-01-01 |
| BSIZE-88 | ulong | 1 | r_mins | minutes past midnight |
| BSIZE-84 | ulong | 1 | r_ticks | ticks (1/50 s) past the minute |
| BSIZE-80 | char | 1 | name_len | volume name length |
| BSIZE-79 | char | 30 | diskname[] | volume name |
| BSIZE-40 | ulong | 1 | v_days | last volume change |
| BSIZE-36 | ulong | 1 | v_mins | |
| BSIZE-32 | ulong | 1 | v_ticks | |
| BSIZE-28 | ulong | 1 | c_days | volume creation (format) date |
| BSIZE-24 | ulong | 1 | c_mins | |
| BSIZE-20 | ulong | 1 | c_ticks | |
| BSIZE-8 | ulong | 1 | extension | first dircache block, else 0 |
| BSIZE-4 | ulong | 1 | sec_type | `ST_ROOT` = 1 |

### Datestamps

Days since 1978-01-01, minutes past midnight, ticks at 1/50 s. Constraints: `0 <= mins < 1440`, `0 <= ticks < 3000`. A `days` value of zero is treated as illegal by most Amiga software. [FAQ §4.2] ADE surfaces out-of-range datestamps rather than normalising them.

`r_*` tracks the root directory's last change, `v_*` any change to the volume, `c_*` the format date and never changes afterwards.

## Directory hashing

```c
int HashName(unsigned char *name) {
    unsigned long hash, l;
    hash = l = strlen(name);
    for (int i = 0; i < l; i++) {
        hash = hash * 13;
        hash = hash + toupper(name[i]);
        hash = hash & 0x7ff;
    }
    return hash % ((BSIZE/4) - 56);
}
```

[FAQ §4.2.1] Names are case-insensitive. The `& 0x7ff` inside the loop is load-bearing, not an optimisation.

### The international variant

`toupper` is the *only* difference between international and non-international volumes, and the reason a wrong INTL determination breaks lookups silently: [FAQ §5.4]

```c
int intl_toupper(int c) {
    return (c >= 'a' && c <= 'z') || (c >= 224 && c <= 254 && c != 247)
         ? c - ('a' - 'A') : c;
}
```

The Amiga character set is ISO 8859-1. Codes 192–222 are uppercase accented, 224–254 their lowercase forms; 215 and 247 are the multiply and divide signs and are excluded. Old AmigaDOS `toupper` mishandled codes above 128, which is the bug international mode exists to fix.

### Collision chains

`ht[hash]` holds the block number of the first entry. Further entries with the same hash form a linked list through each entry block's `hash_chain` field (`BSIZE-16`). Under FFS the chain is sorted by block number. [FAQ §4.2.1, §8]

Traversal must detect cycles (AV-001) — and see the note under **Links** below, because cycles are reachable through legitimate on-disk structures, not only corruption.

**A loop and a merge are different damage, and only one loses anything.** A *loop* is a block met twice in one slot's chain: AmigaDOS listing the directory never finishes, and anything past the loop is unreachable. A *merge* is one slot's chain running into a block another slot's chain already reached: every entry is still listed once, but AmigaDOS never writes it, and unlinking an entry from the shared tail through one chain leaves the other pointing at it. ADE once kept one visited set across all slots and called both "loops" (BUG-016). `ade check` reports each damaged directory as `directory-damaged`, naming which; ADE writes into neither. **Corpus, 2026-10-26:** 29 damaged directories on 22 of 3,606 volumes — 22 with pointers to blocks that are not entries or are outside the volume (3 of those with merged chains as well), and 7 loops, every one crack-group directory art: a directory named `* BAMIGA SECTOR ONE *` or `*** THE KENT TEAM ***` holding a README whose `hash_chain` points at itself, on Bomb Busters, Elf, Return to Genesis and ThunderCats. A pointer is range-checked before it is counted as a loop or a merge, so Xenon 2's root, whose slots hold one out-of-range number several times, shows several faults rather than a merge at a block that is not there.

**An entry in the wrong slot is listed but cannot be opened by name.** A reader that walks a directory visits every slot and finds it; a lookup hashes the name and looks in one slot, and does not. Confirmed against ADFlib: `unadf -l` lists such an entry, `unadf -p` cannot fetch it. **Chains can merge** — one chain's `hash_chain` pointing into another's — so the test is whether the entry's *right* slot reaches it, not which slot reached it first. Measured 2026-10-23 over 3,606 corpus volumes: 30 misplaced entries on 6 disks, none of them hashed with the wrong function (C-006); all hand edits or damage. The same measurement found 7 disks whose root hash table points back at the rootblock itself (reported as `root-in-hash-table`; never in the slot the volume's name hashes to), and 5 with two or more entries of one name in a directory (IMP-015, IMP-016). **Only one of a same-named group can be opened by name** — the first match down the slot the name hashes to — and `ade check` reports which (`duplicate-name`); 8 of the corpus's 11 groups are reached by no lookup at all, every copy in a wrong slot.

## User directory block

As the rootblock, minus the bitmap and volume fields, plus a comment. [FAQ §4.5]

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | ulong | type | `T_HEADER` = 2 |
| 0x04 | ulong | header_key | self pointer |
| 0x14 | ulong | chksum | normal checksum |
| 0x18 | ulong[] | ht[] | hash table, `BSIZE/4 - 56` entries |
| BSIZE-196 | ushort | UID | |
| BSIZE-194 | ushort | GID | |
| BSIZE-192 | ulong | protect | protection flags (below) |
| BSIZE-184 | char | comm_len | comment length |
| BSIZE-183 | char[79] | comment[] | |
| BSIZE-92 | ulong | days | last access |
| BSIZE-88 | ulong | mins | |
| BSIZE-84 | ulong | ticks | |
| BSIZE-80 | char | name_len | |
| BSIZE-79 | char[30] | dirname[] | |
| BSIZE-40 | ulong | next_link | hardlink chain (FFS) |
| BSIZE-16 | ulong | hash_chain | next entry with the same hash |
| BSIZE-12 | ulong | parent | parent directory |
| BSIZE-8 | ulong | extension | first dircache block (FFS) |
| BSIZE-4 | ulong | sec_type | `ST_USERDIR` = 2 |

### Protection flags

Bits 0–3 are **inverted** — set means *forbidden*: [FAQ §4.4]

| Bit | Meaning when set |
|---|---|
| 0 | delete forbidden (D) |
| 1 | not executable (E) |
| 2 | not writable (W) |
| 3 | not readable (R) |
| 4 | archived (A) |
| 5 | pure / re-entrant (P) |
| 6 | script (S) |
| 7 | hold (H) |
| 8–11 | group D/E/W/R — set means *permitted* |
| 12–15 | other D/E/W/R — set means *permitted* |
| 31 | SUID (MultiUser FS only) |

The owner bits and the group/other bits have opposite polarity. Rendering them uniformly is wrong.

## Files

### File header block

[FAQ §4.4]

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | ulong | type | `T_HEADER` = 2 |
| 0x04 | ulong | header_key | self pointer |
| 0x08 | ulong | high_seq | number of data-block pointers here |
| 0x0c | ulong | data_size | unused (0) |
| 0x10 | ulong | first_data | first data block pointer |
| 0x14 | ulong | chksum | normal checksum |
| 0x18 | ulong[] | data_blocks[] | `BSIZE/4 - 56` entries, **stored in reverse** |
| BSIZE-196 | ushort | UID | |
| BSIZE-194 | ushort | GID | |
| BSIZE-192 | ulong | protect | as above |
| BSIZE-188 | ulong | byte_size | file size in bytes |
| BSIZE-184 | char | comm_len | |
| BSIZE-183 | char[79] | comment[] | |
| BSIZE-92 | ulong | days | last change |
| BSIZE-88 | ulong | mins | |
| BSIZE-84 | ulong | ticks | |
| BSIZE-80 | char | name_len | |
| BSIZE-79 | char[30] | filename[] | |
| BSIZE-40 | ulong | next_link | hardlink chain |
| BSIZE-16 | ulong | hash_chain | |
| BSIZE-12 | ulong | parent | |
| BSIZE-8 | ulong | extension | first file extension block |
| BSIZE-4 | ulong | sec_type | `ST_FILE` = **-3** |

**`data_blocks[]` runs backwards.** For a 7-block file the first data block is at `data_blocks[71]` and the last at `data_blocks[65]`, with `high_seq == 7`. Iterating forwards reads the file in reverse. [FAQ §4.4]

An empty file is a header alone, `byte_size == 0`, no data-block pointers.

### File extension block

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | ulong | type | `T_LIST` = 16 |
| 0x04 | ulong | header_key | self pointer |
| 0x08 | ulong | high_seq | pointers stored here |
| 0x14 | ulong | chksum | normal checksum |
| 0x18 | ulong[] | data_blocks[] | as above, reversed |
| BSIZE-12 | ulong | parent | file header block |
| BSIZE-8 | ulong | extension | next extension block, 0 for last |
| BSIZE-4 | ulong | sec_type | `ST_FILE` = -3 |

### Data blocks

**OFS** — 24-byte header, `BSIZE-24` payload (488 at BSIZE 512):

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | ulong | type | `T_DATA` = 8 |
| 0x04 | ulong | header_key | pointer to the file header |
| 0x08 | ulong | seq_num | data block number, **first is 1** |
| 0x0c | ulong | data_size | `<= BSIZE-24` |
| 0x10 | ulong | next_data | next data block, 0 for last |
| 0x14 | ulong | chksum | normal checksum |
| 0x18 | uchar[] | data[] | payload |

**FFS** — the full `BSIZE` bytes are payload. No header, no checksum, no chain.

This is C-005, and it has a forensic consequence beyond capacity: **OFS offers two independent paths to a file's contents** — the `data_blocks[]` table, and the `first_data`/`next_data` chain — whereas FFS offers only the table. Under FFS, an unreadable header or extension block orphans its data blocks irrecoverably. OFS is materially more salvageable, which matters to F-012. [FAQ §4.4]

### Deletion

Deleting a file clears only its pointer from the directory hash chain and updates the bitmap. Header, extension, and data blocks are left intact, so undelete is straightforward until the blocks are reused. Reuse is not random: allocation resumes from the first free block searched from the rootblock outward, so freed blocks near the rootblock are reclaimed early. [FAQ §4.4, §8] Salvage tooling should therefore treat recency of deletion as a strong recoverability signal (F-012).

**ADE deletes the same way (F-031), with one difference.** The entry leaves its parent's hash chain and, on `DOS\4`/`DOS\5`, its cache record goes too, the cache being laid out again from the records that remain (and kept as one empty block when none do, as AmigaDOS keeps it — BUG-025); its blocks are marked free and left exactly as they were, which is what lets `ade carve` bring an OFS file back byte for byte. The difference: a block another entry also uses is **not** freed. On a cross-linked disk AmigaDOS would free it and the next write would land in the other file; measured on the corpus (Championship Golf, block 1687).

**What AmigaDOS's `Delete` changes, measured (F-012, 2026-11-12).** In FS-UAE under Workbench 3.1 (D-023), files written to OFS, FFS and `DOS\5` disks in one run and deleted in the next — a small file, one with an extension block, a file in a directory, then the directory — and the disks compared block for block. `Delete` changed **only** the parent directories (hash table and datestamps), the bitmap, and on `DOS\5` the parent's cache. Every deleted header, extension block and data block was byte for byte as before, and so was the deleted directory's header, its hash table already emptied by the file's removal. Two things the measurement turned up:

- **A deleted directory's cache is left as it was, stale.** Deleting the file inside and then the directory left the directory's cache block still listing the file. Undelete therefore writes a restored directory's cache fresh — one empty block, the old one when it is free — rather than reusing what it finds.
- **A file deleted in the session that wrote it can lose its size.** AmigaDOS writes a header when a file is opened and the size when it is closed, into a buffer; a `Delete` straight after, in the same run, left one `DOS\5` file's header on the disk saying 0 bytes. Nothing on the disk can recover the size, so such a file comes back empty. Deleted later, as a person does, the header is whole.

**Undelete is `Delete` run backwards (F-012).** `ade undelete`, `ade_edit_undelete` and the window's Put back on disk return a deleted header to its parent's hash chain (filed as `insert` files any entry), mark its blocks used, rebuild its cache record from the header, and move the parent's datestamps; the header changes only in its hash-chain field. Measured against the disks above, a disk with everything put back is the disk before the deletes but for directory and volume datestamps — the bitmap bit for bit — and on `DOS\5` the order of the root's cache records. **Refused, with the reason:** a block it needs in use again (by a live entry, or marked used); its directory deleted too (put that back first); its name taken in that directory; a hard link part of it; a directory still listing entries (`Delete` empties one first); and an OFS file whose data blocks no longer all name it, which the carver grades *partial* — putting it back would present another file's bytes as its own. **An FFS file is put back but not confirmed**: its data blocks carry no header, so free blocks are the only evidence they are still its own, and every surface says so.

## Bitmap

**A set bit means the block is FREE; a cleared bit means allocated.** [FAQ §4.3] This is the opposite of the common convention and worth a test of its own.

| offset | type | count | name |
|---|---|---|---|
| 0x00 | ulong | 1 | checksum (normal algorithm) |
| 0x04 | ulong | BSIZE/4 - 1 | map |

Each long describes 32 blocks, bit 0 being the lowest-numbered. **The map starts at block 2**, not block 0 — the boot blocks are excluded (or `DosEnvVec->Bootblocks` on a hard disk), so `bit_index = block_number - reserved_blocks`. For a DD floppy the map is 1758 bits: 54 full longs plus 30 bits of the 55th. [FAQ §4.3]

`bm_flag` in the rootblock is -1 when valid. [AFFS] warns it "may not be accurate when the system crashes while an affs partition is mounted" — which is AV-003 confirmed by a second source. ADE treats the flag as advisory and can rebuild the bitmap defensively.

**A bitmap pointer outside the volume names no block.** It is reported as `bitmap-pointer-invalid` and is never counted as a block in use; ADE will not write through such a map, nor repair it, since a repair would have to choose where the bitmap goes. One corpus image has it: `1000 Miglia`, whose rootblock is noise — 24 of 25 page pointers and `bm_ext` out of range, the one in range a block of noise read as a map. Until 2026-10-26 those pointers were counted as live blocks the map marked free, ADE's most serious finding, about blocks that do not exist (BUG-015).

If 25 bitmap pointers are insufficient (hard disks above roughly 50 MB), further pointers live in bitmap extension blocks forming a linked list from `bm_ext`:

| offset | type | count | name |
|---|---|---|---|
| 0x00 | ulong | BSIZE/4 - 1 | bitmap block pointers |
| BSIZE-4 | ulong | 1 | next (0 for last) |

Note this block has **no checksum**.

**Where `Format` puts them, measured (F-038, 2026-11-12).** In FS-UAE, Workbench 3.1's `Format … FFS QUICK` on zeroed 100 MB and 500 MB hardfiles: the 25 bitmap blocks the rootblock names come straight after it, and **each extension block sits directly before the bitmap blocks it lists**, the next extension after those. On 500 MB (1,024,000 blocks, 252 bitmap blocks): root 512000; pages 512001–512025; extension 512026 listing 512027–512153 (127, a full block); extension 512154 listing 512155–512254 and ending the chain — 255 blocks in use, as `Info` reports. 100 MB: 51 pages, one extension at 102426, 53 blocks in use. ADE's formatter lays a volume out the same way: the same blocks in use, every bitmap block and extension block equal byte for byte but the last bitmap block's bits past the volume's end (§Repairing a volume), and the rootblock equal but for its datestamps and one field below.

**One field `Format` writes that ADE does not.** On a volume without the dircache bit, `Format` puts the number of the **first bitmap block** in the root's `extension` (`BSIZE-8`) — 102401 on 100 MB, 512001 on 500 MB, 881 on a floppy — where the field means the dircache chain on `DOS\4`/`DOS\5`. No source consulted says what it means on other volumes; ADE writes 0 there, and AmigaDOS has written to every such ADE volume in every test without complaint. Recorded rather than copied: a value whose meaning is not sourced is not written.

**A raw hardfile in FS-UAE stops a little under 1 GB.** Mounted without an RDB, a hardfile is given 32 sectors and 1 surface, so 65,535 cylinders is its limit; a 1 GB file did not mount at all. Up to 4 GB a volume is the RDB's to describe (Phase 6).

## Directory cache blocks

Chained from the `extension` field of a root or directory block. [FAQ §4.7]

**Every directory has a chain, even an empty one (BUG-025, measured 2026-11-11).** "First dircache block, else 0" reads as if a directory with nothing in it could have none, and ADFlib mounts such a volume. AmigaDOS does not make one and cannot use one: in FS-UAE under Kickstart 3.1, `Format … FFS DIRCACHE` gives the root an empty cache block at 881 (type 33, itself, parent 880, no records) and puts the bitmap at 882; `MakeDir` gives each new directory an empty block of its own; and its filesystem crashed — *Program failed (error #80000006)* — writing into a directory whose `extension` was 0. A directory emptied by `Delete` keeps its block. A reader can still meet a zero pointer on a disk some other tool wrote, and treats it as an empty cache.

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | ulong | type | `DIRCACHE` = 33 (0x21) |
| 0x04 | ulong | header_key | self pointer |
| 0x08 | ulong | parent | parent directory |
| 0x0c | ulong | records_nb | records in this block |
| 0x10 | ulong | next_dirc | next dircache block |
| 0x14 | ulong | chksum | normal checksum |
| 0x18 | uchar[] | records[] | `BSIZE-24` bytes of records |

Record layout, 26–77 bytes, **word-aligned with an optional trailing pad byte**:

| offset | type | name |
|---|---|---|
| 0 | ulong | header — entry block pointer |
| 4 | ulong | size (0 for directory or link) |
| 8 | ulong | protect |
| 12 | ushort | UID |
| 14 | ushort | GID |
| 16 | short | days |
| 18 | short | mins |
| 20 | short | ticks |
| 22 | char | type — secondary type |
| 23 | char | name_len (1–30) |
| 24 | char[] | name |
| 24+nl | char | comm_len (0–22) |
| 25+nl | char[] | comment |
| 25+nl+cl | char | optional padding |

The dircache is a *cache*: it duplicates information held in the entry blocks. ADE should treat disagreement between the two as a health finding (F-010), not silently prefer one.

### Confirmed against real disks

*Verified 2026-08-24 across the corpus's 21 `DOS\5` images — 1252 records in 133 cache blocks over 66 cached directories.*

The layout above reads correctly with no amendment needed, including the awkward parts: records are variable-length, the trailing pad byte appears only when the record length is odd, and `days`/`mins`/`ticks` really are 16-bit here against the entry block's 32-bit fields. Every record matched the entry block it describes on name, size, protection, comment and secondary type — **zero disagreements across all 21 disks**. A byte-level error anywhere in the record walk would have desynchronised the rest of the block and shown up immediately, so this is a strong check on the layout as documented.

Two details worth stating because they are easy to get wrong:

- The **secondary type is one signed byte** here where the entry block holds a 32-bit word. `-3` becomes `0xFFFFFFFD` on widening; comparing the two without sign-extending reports every file on the disk as a mismatch.
- A record **never spans two blocks**. There is no continuation mechanism, so a block simply ends early when the next record will not fit.

### A cache block is a block something must reach

Cache blocks are marked used in the bitmap. A reader that does not follow the chain therefore does not merely miss a feature — it reports the blocks as orphaned, and calls space lost that is not lost. This was live in ADE until 2026-08-24: 19 false orphans on the Workbench 3.1 install disk, 14 on Subwar 2050.

Note also that **`DOS\4` occurs nowhere in the corpus** and `DOS\6`/`DOS\7` do not either (§Open questions). Only `DOS\5` has real material, so OFS-with-dircache rests on generated fixtures and the oracle — `unadf -c` lists from the cache rather than the hash chains, which is what makes it an independent check on a cache ADE wrote.

## What a disk is

*Read from the evidence the disk carries (F-035). Measured 2026-10-28 over 4,652 corpus images.*

A quarter of real disks hold no AmigaDOS files, and "no rootblock at block 880" is true of all of them and explains none. What separates them is evidence ADE already reads:

| Kind | Evidence | Corpus |
|---|---|---|
| its own loader | no volume; a bootblock Kickstart runs — `DOS`, a valid checksum, code | 702 |
| a data disk | no volume; a bootblock that cannot boot — no `DOS`, a bad checksum, or no code | 339 |
| a game behind an empty volume | an empty root, over data in free blocks (IMP-019) or blocks marked used that nothing reaches | 107 |
| custom tracks | a raw-track image (extended ADF, flux) without a volume | 5 |
| blank | an empty root, and nothing in its free space | 13 |
| emptied | an empty root, and only what deleting left | 0 |
| unformatted | no volume, and every byte zero | 0 |
| files / device / unreadable | entries; partitions; no geometry or an unread container | 3,486 / 0 / 0 |

**"Boots" is what Kickstart checks, and no more**: the `DOS` prefix and the bootblock checksum, with code present. Whether the code then loads anything is not knowable without running it (AV-002). **"A data disk" is a claim about the disk, not about which disk reads it**: 322 of the 339 are disk 2 or later of a set by their TOSEC name, and the 16 that are disk 1 belong to sets numbered from 0 — *Heimdall*, *Body Blows Galactic*, *Super SkidMarks* — but the name is the catalogue's, so the words say "usually the first disk of its set". **A raw-track image is checked first**: *Wings of Death* disk B has no track of ordinary sectors and so no geometry, and is a protected disk, not an unreadable file. **Unformatted is checked before a data disk** because an image of zeros has a bootblock that cannot boot and would otherwise be called another disk's data, which nothing supports.

## Writing into a volume

*What ADE does when it adds an entry (F-031), and why each choice is the one it is. Measured 2026-10-11.*

A new directory or file changes more blocks than the one it occupies. For one entry: its own header; for a file, its data blocks and any extension blocks; the parent's hash slot **or** the entry before it in the collision chain; the parent's datestamp; the rootblock's volume datestamp (`v_days`, which on the root is the same block as the parent); one bitmap block per page touched; and on `DOS\4`/`DOS\5`, the parent's cache chain and — if the parent had none — the parent's `extension` field. A real edit on `1000cc Turbo.adf` changed exactly six blocks: the rootblock, the root entry sharing the new directory's slot, the bitmap, the directory, the file header and its one data block.

**Allocation** searches from the rootblock outward, to the end of the volume and then from the first block after the reserved area back to the rootblock, which is the order SPEC §Deletion gives for AmigaDOS. Free means: set in the bitmap, not a bitmap block, not the rootblock.

**Collision chains are kept in block order**, as FFS keeps them (§Collision chains). Readers do not depend on it, but a chain ADE wrote should look like one AmigaDOS wrote.

**The `data_blocks[]` table is written backwards**, first block in the last slot, in the header and in every extension block. `high_seq` is the count stored in that block, not in the file. An empty file has no data blocks, `high_seq == 0` and `first_data == 0`, on both filesystems. OFS data blocks carry `seq_num` from **1**.

**The dircache is laid out again, not patched.** The parent's existing records are kept byte for byte (they are AmigaDOS's description, not ADE's), the new record is appended, and the whole is packed into the existing chain's blocks in order, taking a new block only when one fills. A record never spans two blocks. A new directory gets no cache block of its own: an empty directory needs none, which ADFlib accepts, as it does on a blank volume.

**What makes an edit refuse.** No dostype in the bootblock (how names hash is unknown), LNFS (D-013), a bitmap flagged invalid or failing its checksum or not covering the volume, a parent whose listing or cache is damaged, and — checked by the layer above — a disk on which the bitmap already marks referenced blocks free, which opens but takes no edit until `ade repair` has put the map right (§Repairing a volume, which is also the answer to the flagged-invalid case). Over the corpus, of 4,652 images: 3,023 edited, 1,052 not plain images, 288 full, 255 bitmap flagged invalid, 15 hiding live blocks, 10 without a usable dostype, 9 with a damaged directory.

**The check that matters most cannot be made by walking.** An entry in the wrong hash slot is still listed by every reader that visits every slot — ADE, `ade check`, `unadf -r` — and found by none that looks a name up. Only accented names hash differently between the international and plain functions (C-006), so a test with ASCII names cannot tell them apart either. ADE's writer is tested by reading the slot directly and by asking ADFlib for files by name; IMP-012 records that `ade check` should do the first of those for every disk.

### Moving, formatting and wiping

*The rest of F-031. Measured 2026-10-27.*

**A move is a delete from one directory and an add to another, without the blocks moving.** The entry leaves its old directory's hash chain and cache, its `parent` field (`BSIZE-12`) names the new directory, and it joins that directory's hash chain under the slot its name hashes to there and its cache — the old cache record carried across as it was, not rebuilt. Both directories' datestamps move, and the volume's; the entry's own does not, as a rename keeps its own. A directory moves with everything in it, since its children name it, not its parent. Refused: the root; a directory into itself or anything inside it, found by walking `parent` up from the destination with a visited set; an entry already there; a name the destination has. Both halves are planned on a copy, and the image changes only when both are built. **Corpus:** a root file moved into a new folder on 3,000 disks, found there by name by ADFlib on 2,971.

**Every edit of an entry now checks the entry's `parent` field** names the directory that lists it, since delete, rename and move all find the directory through it. 18 corpus entries, all on Putty's three disks, name another block; they are refused with that reason, and `ade check` reports each as `entry-wrong-parent` (BUG-018). Every one names another file's header: `COFFEBAR.BLK` names block 23, which is `NIPP4TO6.SPR`'s.

**Format in place is AmigaDOS's quick format:** the reserved blocks, the rootblock and the bitmap are written as `ade create` would write them, at the same geometry and with the same dostype, and every other block is left as it was — free, and findable by `carve`. The boot code goes, as it does under AmigaDOS without `Install` (AV-002). The name is kept unless a new one is given; kept as the bytes it was, since it came off the disk. Allowed on a disk too damaged for any other edit.

**Wiping slack** zeroes the bytes after each file's last one, in its last data block — after `data_size` and reseal on OFS, from the size's remainder on FFS. A file is skipped, and said to be, when its tables do not list exactly the blocks its size needs, when its last block is one another file also uses, or — on OFS — when that block does not name the file as its owner, holds a different `data_size`, or fails its checksum. **Wiping free space** zeroes every block the bitmap marks free that nothing in the tree reaches, never the rootblock or the bitmap; refused unless the bitmap is trusted and the tree can be read in full, as the bitmap repair is. Blocks marked used that nothing reaches are left: they are not free, and may be a trackloader's. Neither changes a file — **on every editable corpus disk, 3,600, no file ADE or ADFlib reads changed**; slack held something on 3,420 of them and free space on 1,169. Both together are one step, and if free space is refused the slack is not wiped either.

**What a free-space wipe can destroy that no tool can see:** a game that reads blocks directly may keep data in blocks its bitmap marks free. The command, the ABI and the window all say so before it runs.

**A game behind an empty root (IMP-019, measured 2026-10-28).** Many games read their own tracks and still carry a valid, empty rootblock, so that Workbench shows a named disk. Some mark every block used, and those blocks are orphans the repair keeps (§Repairing a volume). Others leave the game in blocks the bitmap calls free, because the loader never asked AmigaDOS for them, and to every reader of the filesystem the disk is empty and unused: *Paperboy* is "2 blocks marked used, 0% full", and a 20 KB `ade put` wrote over 42 blocks of the game with no finding raised. `ade check` now reports **`free-blocks-hold-data`**, a warning, on a volume with **no entries** whose free blocks hold anything but zeros or one 32-bit word repeated — the fill a formatter writes: `DOS\0` from AmigaDOS's, `0xE5` from a PC's, `0xFF`, `0xAA`. Free blocks holding data beside files are ordinary — deleted files — so the question is asked only of an empty volume.

**What deleting leaves is told apart, and still counted.** A deleted file's or directory's header, its extension blocks, OFS data blocks and dircache blocks keep their type and a valid checksum, and a deleted file's header still lists its data blocks, which on FFS say nothing of themselves. When every free block holding data is one of those, the volume was emptied by deleting, and the report says so as **`free-blocks-hold-deleted-files`**, information, rather than calling it a game: ADE's own delete tests emptied a dircache volume and raised the warning on freed cache blocks. When any block is not, it is the warning, and the finding says how many deleted headers list. **Both count every block**, and both hold the disk for edits, because a game mastered by writing files and clearing the directory leaves its loader reading exactly what deleting left: *Starush* disk 2 holds 1,756 blocks of data, **1,755** of them listed by deleted headers, and *The Light Corridor* 1,724 of 1,734. Excluding them — the first version did — would have left one stray block between those games and an unasked write.

**Over the corpus:** of 120 floppy-sized volumes with no entries, **87** hold such data — every one a game and every one the warning, 86 of them in hundreds of blocks or more, and *Skyfox* in 23. The other 33 are blank, or mark every block used. No volume with entries raises either finding.

**What a full format leaves (BUG-024, measured 2026-11-11).** A full AmigaDOS `Format` is not a quick one: it writes every track, and every block it writes holds a fill, before the rootblock and bitmap go over it. Read off Workbench 3.1's `Format` in FS-UAE (D-023), on a zeroed DD image: every block but the two the filesystem uses is fill, and its rule is exact — **64 pairs of equal longs, each `D`, then `O` plus 0, `0x10`, `0x20` or `0x30`, then `S` plus 0, 4 or 8, then a counter starting at 1 or 129 and rising by two from one pair to the next.** Twelve prefixes occur across the disk. Of the 4,638 DD corpus images, 71 hold blocks matching the rule, using the same prefixes and starts and no others. A block of fill has not been written since the disk was formatted, so the free-data check counts it as empty, as it counts zeros: a freshly formatted disk is blank, not a game. Of the 87 corpus volumes the check warns about, none changes, in verdict or in count — the fill is never all that is there.

**Edits on such a disk wait to be told.** Adding a file or a directory, and wiping free space, are refused with the reason until the caller says writing over the data is meant — `--overwrite-free-data`, `ade_edit_allow_overwriting_free_data`, or a yes in the window, which asks once per open disk. Format, delete, rename, move, repair and a slack wipe write no free block and are not held. The guard is for the disk **as it was opened**: an edit cannot put a loader's data on a disk, so a volume emptied in the session by deleting is not held — though opened again later it is, and a yes costs less than a game — and neither finding is one an edit is refused for raising.

**Hard links are written as AmigaDOS writes them (2026-11-12).** Deferred on verifiability on 2026-10-27 — `unadf` leaves link entries out of its listings and no corpus disk has one (§The oracle cannot check links) — and unblocked by AmigaDOS in FS-UAE (D-023), which made, read and deleted links on OFS, FFS and `DOS\5` disks for comparison. Measured:

- **A link is a header of its own**: type 2, secondary type **-4** for a file and **4** for a directory, holding only its name, its directory, a datestamp and `real_entry` (the object). No size, protection, comment or data. It is filed in its directory's hash chain like any entry; on `DOS\4`/`DOS\5` its cache record has size 0 and type -4 or 4.
- **The chain runs object → newest link → … → oldest → 0** through `next_link`. `MakeLink` puts each new link at its head.
- **Deleting a link unhooks it**: whatever in the chain named it names its successor; its block is freed. Nothing else changes.
- **Deleting a linked object promotes the newest link.** The object's header block stays — so OFS data blocks still name it and the other links still reach it — and moves to where the link was: the link's name, its directory, its slot in that directory's hash chain, and its successor in the chain. The object keeps its own datestamp, protection and comment; the link's block is freed; on `DOS\5` the link's cache record becomes the object's, with the object's size and type. A linked empty directory promotes the same way.

`ade link`, `ade_edit_link` and Edit ▸ Make hard link… make links so, and delete follows the rules above. **Repeating AmigaDOS's own deletes with ADE, from the same disks, gives the same disks** — every header, hash table, chain and bitmap bit — but for directory and volume datestamps and the order of `DOS\5` cache records. Refused, with the reason: a link to a link (`MakeLink` follows nothing either; name what it links to), to the volume, and a directory link inside that directory or below it, which would make the tree a loop. The health report checks every chain (`link-chain-broken`) and every link's object (`link-target-missing`); none of the corpus's 4,652 images has a link, and nothing AmigaDOS wrote in the measurements raises either. **One corpus image raises `link-chain-broken`**: on *Frankenstein*, the directory `s` holds 3,556,246,538 in `next_link` — outside the volume, among a header whose bytes from its name onward are noise. Not a link; but AmigaDOS deleting `s` would try to promote whatever that field names, and ADE refuses to. 33 other corpus headers carry a non-zero `next_link`, every one unreachable from its tree, so never consulted.

### Repairing a volume

*What `ade repair` changes (F-034), and what it will not. Measured 2026-10-26.*

**The bitmap is written from the health report's set of blocks in use**: every header, every block a file's tables name, every dircache block, and the rootblock and the bitmap's own blocks. Only the bits for blocks inside the volume are set; the bits past its end map nothing and are left as found, because writers disagree about them — ADE's formatter clears them, `Bitmap::rebuild` sets them. The block is resealed (checksum at offset 0, BUG-004) and, if `bm_flag` was clear, the rootblock gets -1 there and is resealed.

**Orphans stay allocated by default.** A bit marking a block used that nothing reaches is kept: on a trackloaded disk it is what protects data no file describes. AmigaDOS's validator frees them when it revalidates a disk; `--free-orphans` does the same.

**When the bitmap is left alone**, as the validator leaves it — it fails with *Disk structure corrupt* rather than guess:

- a tree that cannot be read in full: `tree-unreadable`, `walk-capped`, `file-unreadable`, `file-exceeds-volume`, `dircache-chain-broken`, or a `directory-damaged` finding for a pointer to no entry or a loop (BUG-016). A block the walk missed would be marked free. A **merge** of two chains does not stop it: nothing is lost to a walk.
- a bitmap pointer outside the volume, on the rootblock, named twice, or naming a block the tree uses.
- a bitmap that does not cover the volume. A `bm_ext` chain is not a reason, since 2026-11-12: its blocks are held to the checks the pages are and kept marked used, and only the pages are rewritten.
- a clear flag on a rootblock that fails its checksum: setting the flag reseals the block.

**A misfiled entry** (§Writing into a volume, last paragraph) is taken out of whichever chain holds it and put into the chain its name hashes to, in block order. Nothing else moves: no datestamp, no cache record, since the cache lists entries, not slots. It is left where it is when another entry in the directory has the same name — refiling would change which one AmigaDOS opens — or when a block the move reseals already fails its checksum.

**Corpus, 2026-10-26:** of 4,653 images, 3,600 open for editing; 270 needed a repair and took it, with no new warning or error — 259 flags set, 12 maps given back live blocks (Future Wars disk 1: 1,628 of them), 3 bitmap checksums resealed, 1 entry refiled. 9 had something declined. 261 of the 270 then took a file filling their free space, and every file ADE and ADFlib had read in full read the same. *Since IMP-019 (2026-10-28):* 36 of the 270 are games behind an empty root, held from writes and holding no file to lose; 227 of the rest take the fill, ADFlib confirming 226.

## Executables and 68000 code

*For F-032. Measured 2026-10-22 over every executable in the corpus.*

### The hunk format

An AmigaDOS executable begins `000003F3` (`HUNK_HEADER`), then a list of resident-library names ended by a zero length (never used by executables), a table size, the first and last hunk numbers, and one long per hunk: its size in longs in the low 30 bits, its memory requirement in the top two (01 chip, 10 fast, 11 an extra long of attributes follows). Each hunk is then a `HUNK_CODE` (3E9), `HUNK_DATA` (3EA) or `HUNK_BSS` (3EB) block — a long count and that many longs, or for BSS the count alone — followed by any of `HUNK_RELOC32` (3EC: groups of count, target hunk, offsets, ended by a zero count), `HUNK_RELOC32SHORT` (3FC, and 3F7 used for it: the same in words, padded to a long), `HUNK_SYMBOL` (3F0: name length in longs, name, value; ended by zero), `HUNK_DEBUG` (3F1: a count and that many longs), and `HUNK_END` (3F2). A `HUNK_NAME` (3E8) may precede a hunk. Block type longs carry the same memory flags in their top bits, masked off before dispatch. [AmigaDOS Manual 3rd ed., `dos/doshunks.h`]

**Corpus:** 39,368 executables, all but 5 with a readable header; 209 parse with a note — an overlay (3F5, only the root hunks are listed), a block type ADE does not read, or a count running past the end of the file. 226,157 hunks, 131,976 of them code, 405 MB of code.

### Decoding the 68000

The 68000 instruction set from Motorola's *M68000 Family Programmer's Reference Manual*. Three points where the chip is more permissive than the manual's tables, each established against objdump and kept because the 68000 behaves that way:

- **An index extension's scale bits (9–10) are ignored by a 68000.** The instruction runs; a scale other than 1 means the code was written for a 68020, and is shown (`d0.w*8`).
- **A branch byte of `FF` is −1 on a 68000**, not the 68020's 32-bit form. It branches to an odd address and faults, but it is what the chip decodes.
- **A static bit number's high byte is ignored.** Only the low byte numbers the bit.

And one where ADE stays strict while objdump does not: **an index extension with bit 8 set is the 68020's full format** — base and outer displacements, memory indirection — which a 68000 does not have. ADE reports it as a 68020 addressing mode; objdump decodes it regardless of the CPU it was told. **At least 17,043 corpus code hunks contain one** — a lower bound, because the comparison stops each hunk at the first word objdump reads differently. It is evidence of 68020 code rather than proof: data embedded in a code hunk can take the same shape, and telling the two apart needs flow analysis D-019 leaves out.

### The oracle and where it differs on purpose

GNU objdump `-D -z -b binary -m m68k:68000`. `-z` matters: without it objdump silently skips runs of zero bytes, which reads as instructions missing. Words it decodes that a 68000 does not have, and so excluded from comparison: line F (coprocessor), `4AFC`/`4AFD` followed by a word (SVR4's `swbeg`), `SUBQ.B` to an address register (the manual allows word and long only; objdump accepts it for SUBQ and not ADDQ), and the full-format index words above. Its formatting quirks — an 8-bit index displacement in bare hex sign-extended to 64 bits, immediates signed at the instruction's size, register ranges running from `d7` into `a0` — are reproduced by `Instruction::gnu` for the comparison and nowhere else.

### Following the code (D-021)

*For F-036.* A walk starts at byte 0 of hunk 0, where the loader starts a program, or at byte 12 of a bootblock with `a6` = ExecBase, where AmigaDOS enters boot code. It follows `bra`, `Bcc`, `DBcc`, `jmp` and `jsr`/`bsr` wherever the instruction states the target — a branch displacement, a PC-relative operand, or an absolute long the hunk's relocations say points into a hunk. A call target starts a function. A walk stops at `rts`, `rte`, `rtr`, `illegal`, a jump, a word that is not a 68000 instruction, or the end of the hunk's bytes, and counts every call or jump through a register or memory.

**Registers.** Each holds *unknown*, *the base of library L*, or *the address of a place in the program*. Set by: `move.l`/`movea.l` from `($4).w` or an unrelocated `($4).l` (exec); a long move from another register (a copy); `lea` of a PC-relative operand or a relocated absolute, and `move.l #` of a relocated immediate (an address); `exg` (a swap). Cleared by any other write: a destination register, `(an)+` and `-(an)`, every register a `movem` loads, a `DBcc`'s counter, `link`/`unlk`, `trap`. A library call — `jsr d16(a6)` with a6 a known base — clears `d0`, `d1`, `a0` and `a1` only, the system's scratch registers; after exec's `OpenLibrary` (−552) or `OldOpenLibrary` (−408) with `a1` the address of a NUL-ended name the table knows, `d0` is that library's base. A call into the program clears everything. Where paths meet, a register keeps its value only if every path agrees.

### Library vector offsets

A call is `jsr -offset(a6)`, six bytes a slot back from the base: slot *n* is offset −6*n*, slots 1–4 being Open, Close, Expunge and a reserved one. AROS's library descriptions give each function's slot twice, and the table holds 895 functions in 18 libraries on which both agree:

- **The `.conf` function list.** One function per line, in slot order. Lists that begin with the library's own `open`/`OpenLib` count from slot 1; the rest start at slot 5. `.skip N` skips *N* slots; `.version V` applies to the functions after it; `.private` marks the function before it. **A blank line is a reserved slot** — genmodule reads it so, and three libraries (iffparse, locale, commodities) put one in their lists; a reader that skips blank lines puts every later function one slot early. The text after `##begin functionlist` on its own line is not a slot.
- **The C source.** Each function's `AROS_LH` header ends `…, LibBase, slot, Lib)`. Preprocessor lines must be skipped: a file that defines its own `AROS_LH1` macro would otherwise match first.

Left out: functions at version 50 and later, which are AROS's or MorphOS's, and the slots AROS marks private — except exec's `ExitIntr` (−36), `Schedule` (−42), `Switch` (−54), `Dispatch` (−60) and `StackSwap` (−732), which are AmigaOS's own names for those slots. Locale's private slots (−186 to −234) are AROS's internals and stay out.

**Over the corpus, 2026-10-29:** 118,397 calls through a base the code proves, in 39,363 programs; 118,396 at a slot the table names, and the other is intuition's −30, which AmigaOS keeps private. Nearly all are exec's — 2,431 are dos's and 316 intuition's — because a base kept in a variable is not followed. Of 11,640 names `a1` pointed at for `OpenLibrary`, 11,634 are a library's; the other six, an empty buffer and a scrambled one, are filled in when the program runs, and name no library, so no base is taken from them. A call *above* a base, `jsr $3c(a6)`, reaches the library's data and is not a library call: 28 such, all from walks that had followed a branch into data, were named until that was ruled out.

### Source that rebuilds the program (D-021)

*For F-036.* The oracle is GNU `as` in MRI mode — `m68k-linux-gnu-as -M -m68000 --register-prefix-optional` — with each output section linked at address 0 (`--no-check-sections`, an `ld` script placing `hunkN` at 0) and taken out with `objcopy -O binary -j hunkN --set-section-flags hunkN=alloc,load,contents`: an MRI section carries no flags, and objcopy writes only what would be loaded. `SECTION name,CODE` is refused in MRI mode, so the type is dropped for the check; it decides where a loader puts a hunk, not its bytes.

**The second oracle is vasm** (IMP-020): `vasmm68k_mot -Fhunkexe -nosym`, once with `-devpac` and once without, writing an Amiga executable that is compared with the original *as the loader sees it* — each hunk's kind and memory, the bytes it loads (the file's, then zeros to its size) and its 32-bit relocations. Only this sees a relocation: linked at address 0, a relocated long holds the number the file stores, so a dropped one leaves the bytes right (BUG-020).

**The source opens with `OPT O-`**, Devpac's switch for "no optimisation". vasm under `-devpac` optimises nothing anyway; under its defaults it writes `moveq` for `move.l #1,d0`, `addq` for `add.l #1,d0` and `(a0)` for `0(a0)` — though, unlike GNU `as`, it keeps `cmp.l #n` — and `OPT O-` stops it. GNU `as` in MRI mode refuses the line, and its check drops it.

What an assembler writes differently from what a program holds, each found by a round trip and each written as `dc.w` with the instruction as a comment — kept even though `OPT O-` would cover most, so that the bytes do not depend on an assembler honouring it:

| in the program | the assembler writes |
|---|---|
| `move.l #n,dn`, −128 ≤ n ≤ 127 | `moveq` |
| `add`, `sub`, `cmp`, `and`, `or` of an immediate | the `-i` form, or `addq`/`subq` for 1–8 (`adda` and `suba` are kept) |
| `0(an)` | `(an)`, a word shorter |
| a byte immediate, bit number or CCR byte whose word's high byte is not 0 | 0 there — the 68000 ignores it, no source can set it |
| a scaled index (`d0.w*4`) | an error: a 68020 mode |
| a relocated `jsr name` in the same section | `jsr name(pc)`: written `(name).l` |
| `dc.w`/`dc.l` at an odd offset | aligned to even |

**Every relocated long is a `dc.l` of its target's label, or named in an operand that holds it whole.** An instruction the long overlaps without fitting its extension words — the long in the opcode word, or running on into the next instruction — is written as data to the long's end. Only a long-sized operand is named by a relocation; an instruction holding the same value relocated in one operand and unrelocated in another (`addq.w #2,($2).l`) is data, since names go by value. A relocated long in the zeroed memory past a hunk's file data is a `dc.l` between `ds.b` gaps: the loader patches it too. One past the end of its hunk altogether — a damaged or hacked file's, which a loader would let patch memory the hunk does not own — has nowhere to go, and is counted in the source's header with those into missing hunks and at odd offsets. After data run on to an odd offset the export writes single bytes until it is even again, since an assembler aligns an instruction. A program none of whose hunks can be read is not exported.

A label at an offset no line starts — inside a relocated long, past the hunk's bytes, before its start — is an `equ` from the hunk's first label, negative when the offset is past 2³¹. A branch to an odd address faults on a 68000 and is data. A relocation into a hunk the file does not have, or at an odd offset, cannot be a `dc.l` and is written as its number.

**Over the corpus, 2026-10-29:** all 39,363 programs exported and assembled back to their own bytes, every hunk; 106,928,175 instructions written as instructions and 8,949,029 as words. **2026-11-08:** with vasm as well, 39,348 programs — the 15 others have no readable hunk and are not exported — load from vasm's executable exactly as from the original, relocations included, under `-devpac` and under vasm's defaults.

### Strings and variables (F-036)

**A string** is a run of text bytes — `$20`–`$7E`, `$A0`–`$FF`, tab, newline, return, `$1B` and `$9B` (the console's escape and CSI) — none of them part of an instruction a walk reached, with no more than a quarter above `$7F`. It is listed when:

| | in a data hunk | in a code hunk |
|---|---|---|
| referred to | two characters or more | and NUL-ended, with words: three lower-case letters running, or a space between two runs of two letters; or, short (≤ 4), letters and digits only |
| not referred to | four or more, ≥ 70% letters, digits, spaces; NUL-ended or six long | as for a data hunk, and as for a referred-to code-hunk string, with at most one byte above `$7F` |

A place whose address the code takes (`lea`, `pea`, a relocated pointer) starts a string that runs to the NUL, as C reads it, so strings may overlap: `graphics.library` and `.library` inside it. Text before the first such place in a run is a string of its own, ending there. A read or write inside a run starts nothing — programs reuse a name's bytes as storage. A place referred to as data (`lea`, a read, a relocated pointer) that a walk also reached is listed if it reads as a NUL-ended name with words, and marked: a walk that ran on past a `trap` whose handler never returns reads the program's data as code.

**A variable** is a place, not inside a reached instruction, that a reached instruction reads or writes through an operand naming it — a relocated absolute address or a PC-relative one — or, in a data or BSS hunk, whose address it takes, unless a string starts there. A reference's width is the instruction's size; a variable lists every width it is moved at.

**Over the corpus, 2026-11-09:** 39,363 programs, 1,139,647 strings (572,429 referred to), 732,463 variables. Every one of the 11,634 names `OpenLibrary` was given is a string at the place `a1` held, referred to by address; 116 of the 213,689 variables read or written as words or longs sit at odd addresses, where a 68000 would fault, all from walks that ran into data. The segment bar's 2,866,457 runs tile every hunk.

### Names and comments (D-022)

`<sha1>.adeproj` in `$ADE_PROJECTS`, or `$XDG_DATA_HOME/ade/projects`, or `~/.local/share/ade/projects`; the SHA-1 is of the program file's bytes, or of the 1,024-byte bootblock for boot code. UTF-8 text, a line at a time:

```text
# ADE project 1
program <sha1> <length in bytes>
name <place> <name>
comment <place> <text>
```

A place is written as the export labels it, `h<hunk>_<hex offset>`; boot code is hunk 0, its places the bootblock's offsets 12–1023. Blank lines, `#` lines and the `program` line are not read for content. **A name** matches `[A-Za-z_.][A-Za-z0-9_.]*`, at most 64 characters, is not a register (`d0`–`d7`, `a0`–`a7`, `sp`, `pc`, `sr`, `ccr`, `usp`, `ssp`, in any case), not of ADE's own forms (`h<n>_<hex>`, `lab_<hex>`, `_LVO…`), and not another place's name ignoring case. **A comment** is at most 200 characters with no control characters. A file over 1 MB, or a line over 4 KB, is not read. Writing goes to `<file>.<pid>.tmp` in the same folder and is renamed over the file; notes with nothing in them remove it.

### Drawn graphs (F-036)

**A function's control flow:** from its start, every instruction reached by following `Bcc`/`DBcc` (both ways), `bra`/`jmp` (to a target in the hunk, stated by a displacement, a PC-relative operand, or a relocated absolute address into the same hunk) and falling through; `rts`, `rte`, `rtr`, `illegal` and a jump to anywhere else end a path, and a call is not an edge. Blocks begin at the start, at every branch or jump target, and after every conditional branch. Edges: taken, not taken, jump, and *next* where a block falls into one that begins because something else branches there. **The call graph:** F-036's functions, an edge for each call or jump into another function, and one leaf per library function a proved call reaches, named as `exec Forbid`. **Layout**, as Sugiyama's method and Graphviz's `dot`: back edges are those reaching a node still on a depth-first stack from the start; a node's layer is its longest forward path from a node with nothing above it; the order in a layer starts as program order and takes four sweeps to the mean order of each node's neighbours. At most 2,000 nodes. **Over every 10th corpus program:** every forward edge goes down a layer or more, every back edge up or level; 56,458 of 56,631 functions' blocks hold exactly the instructions the walk reached.

### What a file is (F-004)

By content, in this order: empty; a Workbench icon (`$E310`); the IFF forms ADE reads — animation, picture, 8SVX sound, SMUS or a ProTracker module (music), FTXT (text), catalog, preferences, datatype; Intuition's preferences by name and size; a font or its contents file, a keymap, a printer driver; an executable, a library if named `.library`, `.device` or `.resource`; packed, an archive or a disk image by a signature at byte 0 (SPEC §Content signatures); text if nine in ten of the first 4 KB are printable and none is NUL; data. Files over 8 MB are data, unread. **What would be data may still be named (F-040), and nothing named above is renamed by it:** an AMOS bank (`AmBk`, `AmSp`, `AmIc`), bank set (`AmBs`) or program (`AMOS Basic …`, `AMOS Pro…`) whose stated lengths add up to its size exactly — 3,928 corpus files do, 19 do not and stay data (`ade_object::amos`); packed, by a packer tag the corpus bears out (§Packer tags); music and pictures the signature list knows — MED and OctaMED, AHX, PNG, GIF, and JPEG when its next marker is a segment's; an IFF `FORM` of any other type, well formed — its length within the file, its type four printable characters with no leading space — as IFF of that type, `AIFF` as a sound. The older `$F34C` `.info` — Workbench 1.x's record of a drawer, listing its files' names after a header — stays data, said as "a Workbench 1.x drawer record" (BUG-042).

## Links

Hard links are FFS-only and chain through `next_link`. Soft links were broken and support was removed in AmigaDOS 3.0. [FAQ §4.6]

> "Hard links are seen as files, and hard links to directories are allowed, which opens the way to endless recursion..." — [FAQ §4.6]

**This extends AV-001.** Directory traversal can cycle on a structurally valid, non-corrupt disk, because AmigaDOS permits hard links to directories. Cycle detection is therefore a correctness requirement for ordinary images, not merely a defence against hostile input — a visited-set over block numbers, not a depth limit.

### Link block layout

A link block holds **no data of its own**. It is shaped like a file header, but the fields that would describe content are unused and `real_entry` names the block it stands for.

| offset | field | meaning |
|---|---|---|
| BSIZE-44 | real_entry | the file or directory this link points at |
| BSIZE-40 | next_link | on a target, the newest link pointing at it; on a link, the next in that chain |
| BSIZE-4 | sec_type | `ST_LINKFILE` (-4) or `ST_LINKDIR` (4) |

Reading a link's own data-block table therefore yields nothing — the mistake ADE made until BUG-005. A reader must follow `real_entry`, bounds-checking it like any other pointer off the disk (AV-004) and carrying a visited set, since a looping `real_entry` would otherwise not terminate.

### The oracle cannot check links

`unadf` **omits link entries from its listings entirely**: given a generated volume with four entries of which two are links, it reports two. The link blocks match the layout above field for field, so this is a limitation of ADFlib — the FAQ calls the whole link implementation "a mess" — not a fault in the fixtures.

Link support is therefore validated against this specification alone. There is no independent implementation checking it and no link anywhere in the 4652-image corpus, which makes it the one area of Phase 2 where D-010's two mechanisms both come up empty.

## Hard disks — RDB

The Rigid Disk Block must lie within the first 16 blocks of the media. It is 256 bytes regardless of `BSIZE`. [FAQ §6.1]

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | char[4] | id | `'RDSK'` |
| 0x04 | ulong | size | in longs, == 64 |
| 0x08 | long | checksum | normal algorithm |
| 0x0c | ulong | hostID | SCSI target (7 for IDE/ZIP) |
| 0x10 | ulong | block size | typically 512, any power of 2 |
| 0x14 | ulong | flags | |
| 0x18 | ulong | BadBlockList | block pointer, -1 = none |
| 0x1c | ulong | PartitionList | block pointer, -1 = none |
| 0x20 | ulong | FileSysHdrList | block pointer, -1 = none |
| 0x24 | ulong | DriveInit | optional init code |
| 0x40 | ulong | cylinders | |
| 0x44 | ulong | sectors | per track |
| 0x48 | ulong | heads | |
| 0x80 | ulong | RDB_BlockLo | reserved range low |
| 0x84 | ulong | RDB_BlockHi | reserved range high |
| 0x88 | ulong | LoCylinder | partitionable area low |
| 0x8c | ulong | HiCylinder | partitionable area high |
| 0x90 | ulong | CylBlocks | == heads × sectors |
| 0x98 | ulong | HighRSDKBlock | highest block used by RDSK |
| 0xa0 | char[8] | DiskVendor | |
| 0xa8 | char[16] | DiskProduct | |
| 0xb8 | char[4] | DiskRevision | |

Note the list terminator is **-1, not 0** — the opposite of the filesystem's linked lists.

### Partition block

256 bytes, chained from `PartitionList`. [FAQ §6.3]

| offset | type | name | meaning |
|---|---|---|---|
| 0x00 | char[4] | id | `'PART'` |
| 0x04 | ulong | size | in longs, == 64 |
| 0x08 | ulong | checksum | normal algorithm |
| 0x0c | ulong | hostID | |
| 0x10 | ulong | next | next partition block |
| 0x14 | ulong | Flags | bit 0 bootable, bit 1 no automount |
| 0x24 | char | DriveName len | |
| 0x25 | char[31] | DriveName | e.g. `DH0` |
| | | *DOSEnvVec* | |
| 0x80 | ulong | size of vector | == 16 longs, minimum 11 |
| 0x84 | ulong | SizeBlock | block size **in longs** (128 for BSIZE 512) |
| 0x8c | ulong | Surfaces | heads |
| 0x90 | ulong | sectors/block | == 1 |
| 0x94 | ulong | blocks/track | |
| 0x98 | ulong | Reserved | DOS reserved blocks at partition start, usually 2 |
| 0x9c | ulong | PreAlloc | reserved at end, normally 0 |
| 0xa4 | ulong | LowCyl | first cylinder, inclusive |
| 0xa8 | ulong | HighCyl | last cylinder, inclusive |
| 0xb4 | ulong | Mask | often 0xFFFFFFFE |
| 0xbc | ulong | BootPri | |
| 0xc0 | char[4] | DosType | `DOS` + flags; also `UNI\0`, `UNI\1`, `UNI\2`, `resv` |
| 0xcc | ulong | Bootblocks | boot blocks to load (KS 2.0+) |

`SizeBlock` is in **longs**, not bytes — multiply by 4. `LowCyl`/`HighCyl` are inclusive.

> "The first two blocks of a partition contain a Bootblock. You have to use it to determine the correct file system... **Don't rely only on the PART and FSHD 'DosType' field.**" — [FAQ §6.3]

That is a direct instruction: mount from the partition's own bootblock, cross-check against the RDB's claim, and report disagreement as a health finding.

Non-AmigaDOS dostypes (`UNI\*`, `resv`) must be recognised and skipped rather than mounted.

### Filesystem header block

256 bytes, chained from `FileSysHdrList`, id `'FSHD'`, with `DosType` at 0x20 and `Version` at 0x24 (e.g. 0x0027001b == 39.27). Carries the filesystem driver itself in `LSEG` blocks. ADE parses these for reporting; it does not execute them. [FAQ §6.4, §6.5]

### Bad block block

Id `'BADB'`, chained from `BadBlockList`, holding block-remap pairs. [FAQ §6.2]

### The oracle is stricter than the format here

*Observed 2026-08-24, building the RDB fixture generator.*

FAQ §6.5 says the `LSEG` chain "isn't needed to reach partitions", and it is not: the partition list is reachable from `PartitionList` alone, and ADE mounts a device that has no `FileSysHdrList` at all. **ADFlib will not.** A device whose `FileSysHdrList` is `-1`, or whose `FSHD` names no valid `LSEG`, is rejected with a repeated `ReadLSEGblock : LSEG id not found` and no volume is reported.

This is a divergence in *strictness*, not in reading — ADFlib demands a driver it never runs. It matters twice over:

- A fixture built to the specification alone cannot be checked against the oracle, so the generator emits a minimal `FSHD` + `LSEG` pair. `Device::without_filesystem_driver()` builds the spec-legal-but-ADFlib-unmountable shape deliberately, so the difference stays visible rather than being quietly designed around.
- A real device written by a tool that omits the driver would read in ADE and not in ADFlib. Which behaviour is *right* is not ours to settle; per D-012 the disagreement is recorded, not resolved in the oracle's favour.

A second, narrower divergence: on a partition whose bitmap spans more than one block, ADFlib reports a fill percentage that direct byte inspection contradicts (94% for a partition with five blocks in use). Listing and extraction are unaffected, so this appears to be a display artefact in ADFlib rather than a disagreement about the disk. Recorded because it will otherwise be rediscovered as a suspected ADE bug.

### What `ade create` writes (F-038, 2026-11-17)

`ade create --size=N --partition=NAME:SIZE[:TYPE[:VOLUME]]…` makes a partitioned disk ADE's own way, every choice here checked by AmigaDOS in FS-UAE mounting, writing and reading both an FFS and an OFS partition (`amigados.rs`):

- **Shape:** one head, 32 sectors, so 64 cylinders a megabyte and a partition's size in megabytes is whole cylinders — the shape of ADE's unpartitioned hardfiles. Up to 4 GB; past that an image needs the 64-bit device commands C-002 has not settled.
- **The table:** `RDSK` at block 0, a `PART` for each partition in blocks 1, 2, … chained in order, in two cylinders kept for it (`LoCylinder` 2, `RDB_BlockHi` 63, `HiCylinder` the last), as HDToolBox keeps two; room for 63 partitions. Flags `0x17` — the only drive, its vendor strings valid (`ADE`, `HARDFILE`, `1.0`). **No `FSHD`/`LSEG`** (D-024 part 4): each partition names its dostype and Kickstart 2.0 and later mount it with the FFS in ROM. ADFlib refuses such a disk (above); AmigaDOS does not.
- **Each partition:** the DOSEnvVec HDToolBox writes — `SizeBlock` 128, two reserved blocks, 30 buffers, `MaxTransfer` 0x1FE00 and `Mask` 0x7FFFFFFE, safe for any controller — its cylinders in order from cylinder 2, and quick-formatted with its own filesystem (default `--type`) and volume name (default the drive name). The first is bootable at priority 0, as HDToolBox makes it; the rest are not. Space the partitions leave is left unpartitioned.

### How ADE edits a table (F-038, 2026-11-17)

A table is never regenerated: a real disk's RDB may carry a filesystem (`FSHD` and its `LSEG` chain), a bad-block list, the drive's own strings and the controller values HDToolBox chose, and rewriting the table from what ADE understands would lose them. Each edit changes the fields it is about and reseals the blocks it touched, over each block's own `SummedLongs`:

- **Rename:** the `PART`'s DriveName BSTR (0x24, 32 bytes). Drive names stay unique, ignoring case.
- **Boot:** bit 0 of the `PART`'s Flags, and `BootPri` (0xbc) — only where the DOSEnvVec is long enough to hold it (TableSize ≥ 15).
- **Delete:** whatever pointed at the `PART` — the RDSK's `PartitionList` or the previous `PART`'s `next` — points past it; the `PART` block is zeroed. The volume's blocks are left as they were.
- **Add:** the first run of whole cylinders between `LoCylinder` and `HiCylinder` that no partition uses and that holds the size; a `PART` in the first block from the RDSK to `RDBBlocksHi`, before the partition cylinders, that no list (`PART`, `FSHD`, `LSEG`, `BADB`) occupies; chained at the end; `HighRDSKBlock` raised to it; the volume quick-formatted. Not bootable.
- **Another filesystem:** a reformat, writing the new dostype into the partition's bootblock and the `PART`'s `DosType` (0xc0) together — never the table alone, which would leave the two disagreeing (FAQ §6.3).

- **Grow:** the `PART`'s `HighCyl` raised into unused cylinders straight after it, and its volume grown to match — see below.

Every edit is kept only if the table still passes the checks an edit session opens with (D-024 part 3), and a partition it formatted examines clean.

### Blocks larger than the disk's

A partition's filesystem can have blocks of 1, 2 or 4 KB on a disk of 512-byte ones, and its environment vector can say so in either of two fields. *Measured 2026-11-28 in FS-UAE under Workbench 3.1 (D-023): partitions so described, formatted by AmigaDOS's own `Format` and written by `Copy`, then read block by block.*

- **`SectorPerBlock`** (`0x90`), times `SizeBlock` × 4: the filesystem's block. With `SizeBlock` 128 and `SectorPerBlock` 2, a 1 KB block, and the geometry still counts the disk's 512-byte blocks.
- **`SizeBlock`** (`0x84`, in longs) is the unit the geometry counts in: blocks per track are of that size. With `SizeBlock` 256, 32 blocks a track is 32 KB a track — a partition meant to be 8 MB became 16 MB, past the end of its 12 MB disk, and AmigaDOS mounted it so. 16 a track is the same partition as `SectorPerBlock` 2.
- **Reserved blocks are the filesystem's**: 4 reserved at 1 KB left 8188K of 8192K, and 2 at 4 KB left 8184K.
- **The rootblock is the middle of the filesystem's blocks**, `(reserved + blocks − 1) / 2` in them: 4097 of 8192 with 4 reserved, 2048 of 4096, 1024 of 2048. Its hash table is `BSIZE/4 − 56` entries: 200, 456, 968.
- The bitmap follows the rootblock as at 512 bytes, a page mapping `(BSIZE − 4) × 8` blocks; OFS data blocks carry `BSIZE − 24` bytes.

ADE writes `SectorPerBlock`, keeping a partition's cylinders the disk's, and reads both. A partition of larger blocks cannot be copied out as a standalone hardfile, which has nowhere to say its block size.

### A volume moved between a partition and a hardfile

A standalone hardfile is a partition's blocks and nothing else, so a volume needs no change to go from one to the other *provided the block count is the same*: the rootblock's place is computed from it (C-007). A partition is a whole number of cylinders, and a hardfile need not be. Each `PART` block carries its own `Surfaces` and `BlocksPerTrack`, and AmigaDOS computes the partition's first block and length from those, not from the `RDSK` block's; so a volume that is not a whole number of the disk's cylinders is given one head and the greatest common divisor of the two as its sectors. *Verified in FS-UAE, Workbench 3.1, 2026-11-24:* volumes of 8192, 8200 and 8195 blocks beside one another on a disk of 32-block cylinders — the last with cylinders of one block — and one of 6001 alone on its disk, each read and written by AmigaDOS and sound afterwards.

What a hardfile has nowhere to say: the reserved count and block size (read as 2 and 512), the drive name, the boot settings, and a filesystem stored in the table.

### Growing a volume (F-038, 2026-11-18)

AmigaDOS keeps no pointer to a volume's rootblock: it computes it from the partition's size, as the middle block (C-007). A grown partition's rootblock is therefore somewhere else, and what names the old one must follow. On an AmigaDOS volume that is short:

- **The rootblock**, copied to its new block, naming the new bitmap and marked valid. The old one is left as it was, free.
- **Each entry directly in the root**, whose header's `parent` (BSIZE−12) names the rootblock; reached through the root's hash chains.
- **The root's directory-cache blocks** on a `DOS\4`/`DOS\5` volume, whose `parent` (offset 8) names it too.
- **The bitmap**, grown to map the new blocks: the pages the larger volume needs, and a `bm_ext` chain past 25, written in blocks nothing uses — after the new rootblock first, as `Format` puts it — with every block in use before still marked used (orphans included: a game may keep data there), the old rootblock and pages freed, and the bits past the volume's end cleared as a format leaves them.

Nothing else on the volume refers to the root. Where the new rootblock would land on a block a file or directory uses, growing is refused, naming the block, rather than moving the file out of the way; so is growing a volume that is not sound. AmigaDOS in FS-UAE reads the files of grown OFS and dircache FFS partitions — those in the root, which name the moved rootblock, and those in folders — and writes a 3 MB file into each grown volume.

## Hardfiles (HDF)

A hardfile is a raw volume dump with no RDB — bootblock, rootblock, bitmap, exactly like a floppy but larger. Its first three bytes are therefore `'DOS'`. Typical UAE geometry is `heads = 1, sectors = 32`, cylinders derived from size. [FAQ §7]

So **HDF covers two distinct layouts**: RDB-partitioned whole-disk images, and unpartitioned single-volume dumps. The container layer must distinguish them by looking for `RDSK` within the first 16 blocks and falling back to a bootblock at block 0.

### A raw volume has no geometry

An unpartitioned hardfile records no cylinders, heads or sectors anywhere. Those are a convention of whatever created it, not a property of the bytes, and nothing above the block layer depends on them: what a reader needs is the **block count**, because that is what fixes the rootblock's position (C-007).

ADFlib takes exactly this view, reporting an 8 MB hardfile as "Cylinders = 16384, Heads = 1, Sectors = 1" — a shape invented to reach the right total. ADE does the same, and the two agree on the resulting volume.

Large volumes also need **more than one bitmap block**: a 512-byte bitmap block covers `(512/4 - 1) × 32 = 4064` blocks, so an 8 MB hardfile needs five, their pointers filling the rootblock's `bm_pages` and, past 25, a `bm_ext` chain.

## Containers & compression

| Format | Magic | Offset | Verified |
|---|---|---|---|
| ADF | **none** | — | [FAQ §3] |
| Extended-ADF | `UAE-1ADF` | 0 | [CORPUS] |
| HDF (unpartitioned) | `DOS` | 0 | [FAQ §7] |
| HDF (RDB) | `RDSK` | within first 16 blocks | [FAQ §6.1] |
| ADZ / HDZ | `1F 8B` (gzip) | 0 | [RFC 1952], implemented |
| SCP | `SCP` + version byte | 0 | [SCP] |
| DMS | `DMS!` *(unverified)* | 0 | Phase 3 |
| IPF | `CAPS` *(unverified)* | 0 | Phase 4 |
| FDI | `FDI` *(unverified)* | 0 | not scheduled — see below |

### ADZ and HDZ (gzip)

An ADZ is a gzip-wrapped ADF and an HDZ a gzip-wrapped HDF. There is no Amiga-specific structure at all: the wrapper is ordinary gzip ([RFC 1952]) around ordinary DEFLATE ([RFC 1951]), and what comes out is the image.

| offset | field | meaning |
|---|---|---|
| 0x00 | ID1, ID2 | `1F 8B` |
| 0x02 | CM | compression method; **8** is DEFLATE and the only one gzip defines |
| 0x03 | FLG | bit 1 FHCRC, bit 2 FEXTRA, bit 3 FNAME, bit 4 FCOMMENT |
| 0x04 | MTIME | modification time, little-endian |
| 0x08 | XFL, OS | compression hint and source OS |
| 0x0a | *optional fields* | FEXTRA (length-prefixed), then FNAME and FCOMMENT (NUL-terminated), then FHCRC |
| … | DEFLATE stream | |
| end−8 | CRC32 | of the **uncompressed** data |
| end−4 | ISIZE | uncompressed length, modulo 2³² |

Note gzip's framing is **little-endian**, unlike everything on an Amiga disk. C-001 governs disk data and routes it through `ade-endian`; the gzip header is not disk data and is read directly, which is a deliberate exception rather than an oversight.

**The trailer is a verification, not a size hint.** `ISIZE` states the decompressed length, and reserving it before decompressing would be BUG-003 again with the attacker holding the pen. Both fields are checked *after* the fact: a caller gets bytes that provably match what was compressed, or an error.

### Decompression is the AV-005 surface

DEFLATE is where a few kilobytes of input legitimately becomes gigabytes of output — that is the format working, not a corruption. Three rules follow, and they are the reason the inflater is written the way it is:

- **The output cap is checked before every write, never after.** A limit tested afterwards has already allocated. Measured: a 970 KB stream expanding to 1 GB is refused with a peak RSS of 515 MB against a 512 MiB cap, rather than being decompressed and then complained about.
- **Nothing is sized from a declared length.** Every length in the stream is the input's, including `ISIZE`.
- **A back-reference before the start of the output is an error**, not a wrap or a clamp. This is AV-004's equivalent inside the decompressor, and it is what stops a crafted stream reading memory it should not. Measured on a corrupted real ADZ: `back-reference 27392 bytes back, with only 6569 bytes decompressed`.

The cap is **policy, not format**: `MAX_DECOMPRESSED` is 512 MiB because everything here reads whole images into memory, so an unbounded expansion is an OOM kill rather than a slow read. A legitimate image larger than that would be refused, which is why the error names the limit rather than calling the file corrupt.

### The oracle for gzip is stronger than the one for ADF

D-002's ADF oracle compares two *interpretations* of a disk, so a disagreement needs adjudicating (D-012). gzip has no such gap: the system `gzip` compresses, ADE decompresses, and the result is either byte-identical to the input or wrong. Every image in the corpus is therefore a test case with an unambiguous answer, and `compressed.rs` runs a deterministic sample of them.

That also makes the *absence* of DMS material sting less than it might: ADZ/HDZ is the compressed path that can be verified completely, and it is done. DMS remains blocked on test data (D-009).

[RFC 1951]: https://www.rfc-editor.org/rfc/rfc1951
[RFC 1952]: https://www.rfc-editor.org/rfc/rfc1952

### Conversion is mostly a question about loss

Containers divide into two kinds, and the division is what makes a conversion matrix worth having.

**Sector containers** — ADF, HDF, a whole-device image — are the same thing: a flat run of sectors distinguished by naming convention rather than structure (§A raw volume has no geometry). Converting between them is a byte copy and can lose nothing. ADZ and HDZ are these wrapped in gzip, so unwrapping is also lossless, and provably so.

**Flux and raw-MFM containers** — extended ADF, SCP, IPF — hold what a sector image cannot: track timings, weak bits, and the deliberate irregularities that constitute copy protection. Flattening one into a sector image is not a conversion so much as a discard, and it is silent: the output is a perfectly valid ADF, and nothing about it records that the protection is gone.

That silence is what F-016 addresses. ADE's matrix gives every pair an answer with a reason attached, and separates two things that look alike from outside:

- **Refused** is a decision that does not expire. IPF output is refused because authoring is SPS-only (C-003), and no amount of future work changes that.
- **Not implemented** is a gap with a cause. DMS input waits on test material (D-009), flux writing on Phase 4 (D-005).

Reporting them identically would tell a user to wait for something that is never coming, or to give up on something that is merely pending.

**Lossy conversions are refused rather than warned about.** The loss is not recoverable and a warning nobody reads is precisely how it occurs.

### FDI is the licence-free flux format

*Found 2026-08-24 surveying formats.*

FDI ("Formatted Disk Image", Vincent Joguin, 2000) stores raw low-level track data of the kind copy protection needs, and — unlike IPF — **the specification is public and the access tools are open source**. Most Amiga emulators read it.

That matters because C-003 gates IPF behind a licence and forbids ADE from ever *emitting* it, which leaves Phase 4 able to read the dominant preservation format but not write it. FDI and SCP are the two flux formats ADE could support without a licensing constraint, and SCP (D-007) is already the chosen capture format. FDI is worth considering as a read/write interchange target alongside it; it is not currently on the roadmap, and this note exists so the option is visible when Phase 4 is planned rather than discovered afterwards.

Not verified: the magic bytes above are asserted, not confirmed against a file or the specification. Do that before writing a sniffer arm.

### The sniffing problem (F-003)

F-003 commits to dispatch "by content sniffing, not extension". **A plain ADF has no magic number** — it is raw block data beginning at the bootblock. Neither does an unpartitioned HDF, beyond the `DOS` prefix it shares with every ADF.

Content sniffing must therefore be a cascade, not a lookup:

1. Test the unambiguous magics: gzip, `SCP`, `DMS!`, `CAPS`.
2. Test `RDSK` within the first 16 blocks → RDB-partitioned image.
3. Test for `DOS`/`PFS` at offset 0 → a raw volume. Distinguish ADF from HDF by size against known floppy geometries (901,120 / 1,802,240), treating anything else as a hardfile.
4. Validate the bootblock checksum and rootblock plausibility as corroboration, **not** as an accept/reject test — measured against 4288 images, only 74% of `DOS` images have a valid bootblock checksum, 19% of them have no rootblock at all, and some non-`DOS` images mount perfectly. See §Corpus observations and C-008.

Step 3 also cannot require a `DOS` prefix: 7% of the survey corpus begins with something else — 144 distinct custom bootloaders — and ten of those still hold mountable volumes. The prefix is evidence, not a gate.

Size alone cannot be decisive either: a truncated or padded ADF is exactly the sort of thing ADE must diagnose rather than misclassify. The open path should report *what it decided and why*, so a misidentification is visible in the health report (F-010).

## Extended-ADF (`UAE-1ADF`)

Carries raw MFM track data for non-standard and protected disks, which plain ADF cannot. Layout below was **derived empirically** from the eleven extended ADFs in the corpus — there is no published specification — and re-verified by implementation on 2026-08-25.

**Correction (2026-08-25).** This section previously claimed that `12 + tracks × 12 + Σ space` equals the file size for all eleven. It does not: it holds for ten, and `Demolition.adf` is **25,732 bytes short**, ending inside track 163 of a declared 166. The arithmetic is still the right check — it is what found the truncation — but it is a test the file can fail, not an invariant. A reader must treat a short file as a fault and keep the tracks that are present; 163 good tracks are not worth discarding.

| offset | type | count | name | meaning |
|---|---|---|---|---|
| 0x00 | char | 8 | magic | `UAE-1ADF` |
| 0x08 | ushort | 1 | reserved | 0 in every observed image |
| 0x0a | ushort | 1 | tracks | number of track entries following |

Then `tracks` track headers of 12 bytes each, from 0x0c:

| offset | type | name | meaning |
|---|---|---|---|
| +0 | ushort | reserved | 0 |
| +2 | ushort | type | **0** = standard AmigaDOS sector data, **1** = raw MFM |
| +4 | ulong | space | bytes allocated for this track in the file |
| +8 | ulong | length | track length in **bits** |

Track data follows the header array in track order, each occupying its `space` bytes.

**`space` is the file allocation; `length` is the meaningful extent, in bits.** Measured across all 428 type-0 tracks in the corpus, `length` is **45056 in every one** — 5632 bytes, one standard DD track of 11 × 512. `space` for those same tracks is 5632, 12650 or 12668 depending on the writer, so a reader that takes `space` as the data size reads up to seven kilobytes of padding as sectors.

That correction matters more than it sounds: the earlier note here said "a type-0 track reads `space = 5632`", which is true of only one writer in three. Advance through the file by `space`; read data by `length`.

**A track may hold nothing.** 154 observed type-1 tracks have `space` and `length` both zero — an unformatted or never-captured track, which is a fact about the disk rather than damage to the file. `Terrorpods` has 69 such tracks and `Deep Space` 55.

Mixed track types within one image are normal and are the signature of copy protection: *Deep Space* carries one type-0 track and 110 raw MFM ones. A reader that assumes a uniform track type across the image will mis-parse the common case.

### The sector tracks really are sectors

*Verified 2026-08-25.* Assembling the type-0 tracks of an extended ADF into a plain ADF, at their track positions with the rest zeroed, produces a mountable volume where enough of the disk is ordinary:

| Image | type-0 tracks | reconstructed volume |
|---|---|---|
| `Demolition` | 160 of 166 | mounts as `Demolition` |
| `Realm of the Trolls` | 80 of 166 | mounts as `REALM OF THE TROLLS` |
| `Champ, The` | 159 of 160 | no volume — the one raw track is where the rootblock would be |
| `Deep Space` | 1 of 166 | no volume, as expected |

This is what confirms the layout rather than merely fitting it: the arithmetic could be satisfied by a wrong reading, but a wrong reading does not produce a rootblock with a legible name at block 880. It also shows what the type mix means in practice — `Champ` is a disk protected by making exactly the track that matters unreadable to a plain reader.

## Packer tags

*Measured across the corpus on 2026-11-30 (F-040 Stage 2).* `ade_object::signature::PACKER_TAGS`: 61 four-byte tags packed files begin with, kept apart from the signatures below because they were measured as the first bytes of files, not as hits in a raw image. **A tag is listed when** at least 20 corpus files that would otherwise be data begin with it; it starts with a letter and is otherwise letters, digits, `!` or `-`, or three of those and a version byte; and its files do not compress — over up to 40 of them, zlib (level 9) on all but the first 16 bytes saves less than 15% at the median. Byte entropy was tried first and does not separate: byte-oriented LZ packers (`TPWM`, `LZNP`) sit at 6.7–7.0 bits a byte, and a rule that also accepted "declares a larger length near its start" admitted AMOS banks, whose headers are full of lengths. Compression does separate: the listed tags save 0–12%; the next tag down saves 17%, and every unpacked format the corpus holds — sprite banks, maps, MIDI, instruments, scripts — saves 25–95%. AMOS's `Am…` tags are left to Stage 3: a bank is its own kind, and many hold compacted pictures (`AmBk` saves 2%).

**Named only where an independent source names the tag** — temisu's *ancient* decompressor, its README and sources read 2026-11-30: `CrM!` Crunch-Mania, `CrM2` Crunch-Mania's LZH mode; `ICE!` Pack-Ice 2.31 or later, `Ice!` Pack-Ice 2.0 to 2.20; `S300` StoneCracker 3.00, `S404` StoneCracker 4.10; `CHFI`, `PARA` and `ATN!` Imploder clones; `Vic2` and `Vice` the Vice compressor; `LSD!` JAM Packer; `DXS9` a PowerPacker variant; and `RNC\x02` RNC ProPack's method 2, beside the method 1 below. *ancient* also reads `TSM!` as Pack-Ice; the corpus's 147 `TSM!` files compress by 27%, so the tag is not listed. Every other tag is shown as itself — "packed (`TPWM`)": that it is packed is measured, whose packer is not.

| tag | files | named |
|---|---|---|
| `CrM2` | 1,016 | Crunch-Mania, LZH mode |
| `LZNP` | 832 | — |
| `TPWM` | 828 | — |
| `RNC\x02` | 674 | RNC ProPack, method 2 |
| `CrM!` | 310 | Crunch-Mania |
| `PCRH` | 282 | — |
| `PACK`, `PAC\x01`, `Dtpk`, `Vic2`, `ICE!`, `CHFI`, `CRUN`, `PQ20`, `MCP\x14` … | 228–189 each | as above where named |

9,236 files in all, which the cascade called data before.

## Content signatures

*Measured across all 4,652 corpus images on 2026-08-29, in 24 seconds (F-020).*

What a directory entry calls a file and what the file *is* often disagree on a thirty-year-old disk, and the interesting bytes are frequently in space nothing points at any more. ADE scans the whole image for magic bytes and reports the block each hit falls in.

| signature | hits | images | notes |
|---|---|---|---|
| Amiga hunk executable (`00 00 03 F3`) | 7445 | 677 | the loadable-file header |
| IFF (`FORM`) | 3889 | 231 | type follows at offset 8 |
| Amiga icon (`E3 10 00 01`) | 3844 | 194 | `DiskObject.do_Magic` |
| RNC ProPack (`RNC\x01`) | 2972 | 127 | followed by packed/unpacked lengths |
| ProTracker `M.K.` | 1686 | 679 | **1,080 bytes into a module**, never block-aligned |
| PowerPacker `PP20` | 1385 | 61 | efficiency table follows; 91 on one disk is normal |
| Imploder (`IMP!`) | 429 | 32 | |
| AmigaGuide (`@database`) | 143 | 16 | |
| Startrekker (`FLT4`) | 119 | 58 | |
| gzip | 32 | 30 | |
| LZX / ZIP / OctaMED / XPK / JPEG | 25 / 41 / 23 / 21 / 9 | ≤11 each | present but lightly tested |
| Amiga hunk object (`00 00 03 E7`) | 11 | 11 | |
| DMS archive (`DMS!`) | 3 | 2 | see below |
| **xDMS failure filler** | 8 | 8 | see below |
| **xDMS version filler** | 1 | 1 | see below |

Untested: `PP11`, `M!K!` (16 hits, 4 images), `THX`/`AHX`, `RNC\x02`, PNG, GIF, SCP and `UAE-1ADF` inside an ADF. Present in the table because they are documented; absent from the corpus because it is 4,652 game and application floppies, not a format sampler.

### Three rules the corpus taught, each correcting a wrong answer

**Anchoring.** Most magics sit at the head of a file, and an Amiga file's data begins on a block boundary — so requiring block alignment removes almost every coincidental match a four-byte substring search would produce. The exceptions are markers *inside* a file: a ProTracker module's `M.K.` is 1,080 bytes in, past a title and 31 sample headers. Those are searched for anywhere and their rate measured rather than assumed. At 1,686 hits over 4.2 GB they are real: chance alone would give about one.

**The most specific match wins.** `DMS!!ERR` and `DMS!` match the same bytes at the same offset.

**A pattern repeating across consecutive blocks is filler, not files.** Before this rule the scan reported 91 "DMS archives" and 88 of them were one damaged disk; after it, 3 archives in 2 images and the damage reported as what it is. `Powerstyx.adf` carries `DMS!1.52` across 88 consecutive blocks. No file header repeats like that.

### xDMS filler: nine corpus images were never fully unpacked

`DMS!!ERR` and `DMS!1.52` are not archives. They are what **xDMS writes over a track it could not decompress** — so an ADF carrying either was produced from a DMS that failed partway, and the affected blocks hold filler where data should be.

Nine images carry it: three Cannon Fodder 2 disks, `Crystal Dragon_Disk1`, `Heimdall 2 (AGA)_Disk1`, `Lemmings_Disk2`, `Super Tennis Champs`, `Powerstyx`, and `Workbench v1.1 rev 31.334 (1986)(Commodore)(Disk 1 of 2)`.

**The last one is already TOSEC-tagged `[b errdms]`** — bad, errdms — which is an independent confirmation of the detection from the people who catalogued the collection. The other eight carry no such tag, so the scan found damage the naming had missed. That is the case for scanning content rather than trusting names, made by the corpus itself.

## What a disk says it needs

*Measured across all 4,651 mappable corpus images on 2026-09-01 (F-028).*

An ADF is a dump of magnetic media and carries no manifest, so most of what "the hardware this needs" means is **not in the bytes**. What is derivable is derivable from named evidence, and the rest has to be admitted to rather than omitted.

| Derivable | From |
|---|---|
| The drive — 3.5" DD, 3.5" HD, 5.25" DD | the geometry; only HD needs a drive not every Amiga has |
| Whether it starts through AmigaDOS | the bootblock's first three bytes |
| The filesystem | the dostype |
| A hard disk rather than a floppy | an `RDSK` in the reserved area |
| **At least Kickstart 2.0** | a library Release 2 introduced |

**Not derivable, and listed as such**: memory (no Amiga disk format records one), processor (68000 against 68020+ is decided by the instructions used), chipset (OCS/ECS/AGA is told apart by which chip registers a program writes — the `(AGA)` in a TOSEC name is the *catalogue's* claim, not the disk's), and video standard. All four need a disassembler ADE does not have, and AV-002 makes that structural rather than incidental.

### Libraries that date a disk

*Sourced 2026-09-01 from the Amiga ROM Kernel Reference Manual via [AMIGAWIKI]: several libraries introduced in Release 2 use version 36.*

`asl.library`, `gadtools.library`, `iffparse.library`, `utility.library`, `commodities.library`, `rexxsyslib.library`. A disk that opens one of these cannot run on 1.3. **312 of 4,651 corpus images do**, the commonest evidence being `utility.library` (214), `asl.library` (206) and `gadtools.library` (166).

The claim is always a **lower bound**. A disk needing `asl.library` may need far more than 2.0, and nothing on the disk would say so.

**Two leads, deliberately unused.** `locale.library` (14 of 400 sampled) and `datatypes.library` (6) are believed later than Release 2, but no source consulted gives their introduction version — the AmigaOS wiki's own pages for them carry no version history. They are recorded here so the table can grow when somebody sources them, and are **not** used to make a claim. Same rule as F-020's signature table: an entry with nothing behind it is recorded as untested rather than quietly trusted.

**A name needs a word boundary.** Scanning 400 images without one reported `udos.library`, `ugraphics.library` and `uintuition.library`, none of which exists — they were the real names with whatever byte preceded them. The byte before a match must not be a name character.

### The corpus, by what it admits to

| | images |
|---|---|
| 3.5" DD | 4646 |
| non-standard size | 5 |
| AmigaDOS bootblock | 4341 |
| not an AmigaDOS bootblock | 213 |
| no boot code at all | 97 |
| needs at least Kickstart 2.0 | 312 |

**A bootblock that is not AmigaDOS's is not "self-booting".** It is *either* a custom loader that takes the machine over *or* an AmigaDOS bootblock that has been damaged, and nothing short of running the code separates them — `Abandoned Places_Disk2` begins `\x00OS\x00`, which is the second. Both readings are reported and neither is chosen, which is C-008's rule applied to one field rather than two.

## Where a match lands

*Measured across all 4,652 corpus images on 2026-08-29 (F-021).*

A byte offset is not an answer. `ade find` attributes every hit to a region of the disk, because the same offset means something different depending on what occupies it:

| region | what it is | why it is separate |
|---|---|---|
| `bootblock` | the reserved blocks a disk boots from | where protection lives; **not** unallocated space |
| `rootblock` | the volume's root | its name and datestamps |
| `bitmap` | an allocation-bitmap block | a match here is almost always coincidence |
| `directory` | a directory's header block | where a directory's name is stored |
| `file` | a file's header or data | the owning path is reported with it |
| `unclaimed` | inside the volume, and nothing reaches it | deleted, hidden, or damage |

**The distinction was forced by a measurement.** `Copylock` appears on **103 of the 4,652 corpus images**, and the region separates four different facts about the same six bytes:

| region | images | what the hit actually is |
|---|---|---|
| `bootblock` | 86 | the protection itself, and the trackloader it starts |
| `rootblock` | 10 | the volume's **name** — these disks are called `Copylock(tm) Amiga` |
| `unclaimed` | 11 | in the volume, reached by nothing |
| `file` | 5 | inside a file, with its path reported |

Protection is bootblock and trackloader, exactly the region no directory entry points at, so an implementation reporting "no owning file" as *unallocated* is wrong on the search this tool is best at — and would also call ten volume names unallocated space.

**A note on how this was measured.** The first pass used the alphabetically first 500 images and concluded that *every* hit is in block 0. That is true of those 500 and false of the corpus, which has 51 hits elsewhere. The rootblock cluster — the most interesting result here — is entirely outside the short sample. A partial measurement that agrees with the design is the easiest one to stop early.

**The bootblock is named even when the volume does not mount.** C-008 keeps the bootblock and the filesystem as independent facts, and this is where that matters most: a protected disk is both the one that fails to mount and the one whose hits are all in block 0. A **device** is the exception — its block 0 is an `RDSK`, not a bootblock, and calling it one is a mistake this project has already made twice.

**Region frequency is counted by image, not by occurrence.** `DOS` matches 7,833,991 times across the corpus, of which 207,159 are one image — `A-Term (19xx)(MegaSoft)[v Byte Bandit]`, filled end to end with `DOS\0`. Counted by image it appears on **4,450 of 4,652**:

| region | images |
|---|---|
| `bootblock` | 4359 |
| `file` | 1317 |
| `unclaimed` | 840 |
| `directory` | 55 |
| `rootblock` | 37 |
| `bitmap` | 14 |

**On a partitioned hard disk, every partition (BUG-027, 2026-11-13).** A device has no volume of its own, and the map once looked for one, found none, and called every block past the partition table unclaimed. It now maps each partition's volume at its place on the device — boot blocks, rootblock, bitmap and its `bm_ext` chain, directories and files — and names each owner with its partition (`DH0:c/Dir`), so a hit in a live file is that file. The `RDSK` block and each partition's `PART` entry are a seventh region, **`partition table`** — code 6, after the six a floppy has, so the codes before it keep their numbers across the ABI. Blocks outside every partition, such as the rest of the RDB's reserved cylinders, stay `unclaimed`. On Amiga Forever's `workbench-135.hdf`: 3,277 file blocks, 30 directory headers, a rootblock, a bitmap block, two boot blocks, two partition-table blocks. Measured the same day on the same disk, `find Workbench` attributed its first hit to *unclaimed* before and to `DH0:Utilities/ClockPtr` after.

## What can be carved back

An orphaned header is a `T_HEADER` block with a valid checksum sitting in space
no directory entry reaches. It is what a deleted file leaves behind — AmigaDOS
unlinks the hash-table entry and does not erase the blocks — and what a damaged
directory tree leaves behind for every file below the damage.

**OFS data blocks are self-describing, and that is what makes carving
checkable.** Each carries `T_DATA` (8) at offset 0, the block number of the
file header that owns it at offset 4, its sequence number at 8, its payload
length at 12, and its own checksum at 20. A carved file is therefore confirmed
without reference to anything outside the disk: the header lists the chain, and
every block in the chain names the header back.

**FFS data blocks have no header.** The whole 512 bytes are payload. An FFS
carve recovers the name, the size and the block list from the header and can
confirm nothing about the contents.

Corpus, all 4,652 images (2026-09-01), 8.5 seconds:

| | count |
|---|---|
| images holding orphaned headers | 402 |
| orphaned headers | 4,627 |
| — files | 4,240 |
| — directories | 387 |
| file headers fully self-evidencing | 2,626 |
| file headers partly confirmed | 695 |
| file headers confirming nothing | 919 |
| content recoverable with every byte confirmed | 16.2 MB |

Directories are header-only by construction: a directory header has no data
blocks to agree with it.

**On a partitioned hard disk, each partition through its own numbering (BUG-027, 2026-11-13).** A header inside a partition names blocks counted from the partition's start, so carving reads each partition through its own window, takes only what that partition's tree does not reach, and reports the partition with each find — `DH0 block 1280` in the text, `partition` in the JSON (schema **1.20 → 1.21**), `ade_carve_partition` in the ABI, the Block column in the window — and a recovered file's name begins with it (`DH0-01280-…`). Read as one disk, every live file had looked lost: **367** orphaned headers on Amiga Forever's sound `workbench-135.hdf`, which now has **2** — `TxEd.Backup_1` and `TxEd.Backup_2`, an editor's deleted backups, the first real deleted material on a hard disk ADE has seen; `workbench-211.hdf` has the same two, both self-evident, and `workbench-311.hdf` one.

## Intuition Preferences (`devs/system-configuration`)

The file the Kickstart 1.x Preferences tool saves and Intuition loads from `DEVS:` at boot: one `struct Preferences` from `intuition/preferences.h`, **232 bytes**, big-endian, no header and no magic number. ADE decodes it in the Decoded view and `ade decode` (F-033). The offsets were laid out from the declaration and checked field by field against AROS's transcription of the same header (`compiler/include/intuition/preferences.h`, read locally, not committed); `POINTERSIZE` is (1 + 16 + 1) × 2 words, so the structure sums to 232 with no padding, which it could not do with a field misplaced.

| Offset | Field | Notes |
|---|---|---|
| 0 | `FontHeight` | 8 = Topaz 8 (80 columns), 9 = Topaz 9 (60) |
| 1 | `PrinterPort` | 0 parallel, 1 serial |
| 2 | `BaudRate` | index: 110, 300, 1200, 2400, 4800, 9600, 19200, MIDI |
| 4, 12, 20 | `KeyRptSpeed`, `KeyRptDelay`, `DoubleClick` | `struct timeval`: seconds, then microseconds |
| 28 | `PointerMatrix[36]` | sprite words: position/control, 16 rows of two bitplanes, terminator |
| 100, 101 | `XOffset`, `YOffset` | signed; where the image sits from the pointer's position |
| 102–106 | `color17`–`color19` | the pointer's colours, `$0RGB` |
| 108 | `PointerTicks` | mouse speed; 1 is fastest |
| 110–116 | `color0`–`color3` | the Workbench screen's colours |
| 118–123 | `ViewXOffset`, `ViewYOffset`, `ViewInitX`, `ViewInitY` | screen centring; the corpus's `ViewInit` is 129, 44 everywhere |
| 124 | `EnableCLI` | a BOOL on 1.x; 2.0 keeps `SCREEN_DRAG` (bit 14) and `MOUSE_ACCEL` (bit 15) in it |
| 126 | `PrinterType` | 0 = custom, the driver named at 128; 1–12 a built-in list |
| 128 | `PrinterFilename[30]` | the printer driver's name |
| 158–181 | print pitch, quality, spacing, margins, image, aspect, shade, threshold, paper size, length, type | |
| 182–184 | `SerRWBits`, `SerStopBuf`, `SerParShk` | six nibbles: 8 − read bits, 8 − write bits, stop bits − 1, buffer index, parity, handshake |
| 185 | `LaceWB` | bit 0: interlaced Workbench |
| 186 | 30 bytes | **1.x: one name. 2.0: `Pad[12]`, `PrtDevName[16]`, `DefaultPrtUnit`, `DefaultSerUnit`** — see below |
| 216, 217 | `RowSizeChange`, `ColumnSizeChange` | signed |
| 218–225 | `PrintFlags`, `PrintMaxWidth`, `PrintMaxHeight`, `PrintDensity`, `PrintXOffset` | sizes in tenths of an inch |
| 226–230 | `wb_Width`, `wb_Height`, `wb_Depth` | 0 = default |
| 231 | `ext_size` | extension size in 64-byte blocks; 0 in every corpus file |

**The thirty bytes at 186 are read one way or the other, never both.** 1.x declared them as one 30-byte name, 2.0 split them. Corpus files show 1.x text crossing the 2.0 boundary — `canon_pw1080` continuing as what 2.0 would call a device name `l_LowRes` — so ADE reads them as 2.0 fields only when the twelve padding bytes are all zero, and as the 1.x name otherwise.

**Recognised by name and exact size.** With no magic number there is nothing else. Measured 2026-10-25 over the whole corpus: 1,111 of 4,653 disks hold a `devs/system-configuration`; 1,109 are 232 bytes and decode, two (696 and 256 bytes) are refused with their size. Every field's value across the 1,109 decodes to a named setting except one disk's font height of 0, reported as unknown.

**Not decoded: the hot spot as a pixel.** `XOffset`/`YOffset` are reported as stored. Whether they count sprite pixels or the screen's high-resolution pixels decides where in the image the tip is, and the file does not say.

## Workbench icons (`.info`)

*For F-033. Measured 2026-10-26 over every icon in the corpus.*

An icon is the `struct DiskObject` `icon.library` writes, followed by what its pointers pointed at. The structures are `workbench/workbench.h` and `intuition/intuition.h`; **the order is not in any header** and is taken from AROS's reader, `workbench/libs/icon/diskobjio.c` (read locally, not committed). A pointer in the file is only ever a flag: non-zero means "it follows".

| Offset | Field | Notes |
|---|---|---|
| 0 | `do_Magic` | `$E310` |
| 2 | `do_Version` | 1 on all 12,826 corpus icons |
| 4 | `do_Gadget` | 44 bytes: size at 12/14, `Flags` at 16, `GadgetRender` 22, `SelectRender` 26, `UserData` 44 |
| 48 | `do_Type` | 1 disk, 2 drawer, 3 tool, 4 project, 5 trashcan, 6 device, 7 Kickstart, 8 AppIcon |
| 50, 54 | `do_DefaultTool`, `do_ToolTypes` | flags |
| 58, 62 | `do_CurrentX`, `do_CurrentY` | `$80000000` (`NO_ICON_POSITION`): Workbench places it |
| 66, 70 | `do_DrawerData`, `do_ToolWindow` | flags |
| 74 | `do_StackSize` | |

Then, each only when the header says so: the drawer's window, 56 bytes (a `NewWindow` and two scroll offsets), when `do_DrawerData` is set; the image — a 20-byte `struct Image` and its bitplanes, rows padded to 16 bits, plane after plane — when `GadgetRender` is set or the gadget has `GFLG_GADGIMAGE`; a second, selected image when `SelectRender` is set or the highlight bits are `GFLG_GADGHIMAGE`; the default tool, the tool types (a pointer-array size, `(n + 1) × 4`, then each string) and the tool window, each string a length counting its NUL; then six bytes of drawer settings (`dd_Flags`, `dd_ViewModes`) on a revision-1 icon with a drawer.

**`UserData & $FF` is the revision**: 0 on 6,200 corpus icons (Workbench 1.x), 1 on 6,550 (2.0 and later, `WB_DISKREVISION`), and noise on four. It is the best evidence of the palette an icon was drawn for.

**The six drawer-settings bytes are optional in practice.** 62 revision-1 icons with a drawer end exactly where they would start — Workbench saved and read them — so a missing extension is read as absent, not as damage.

**An icon holds pens, not colours.** Pens 0–3 are the Workbench screen's first four colours, taken from the `devs/system-configuration` of real Workbench disks rather than from memory: 1.2 and 1.3 give `$05a $fff $002 $f80`, 2.05 and 3.1 give `$aaa $000 $fff $68b`. A revision-0 icon is drawn in the first, a revision-1 icon in the second. Pens 4 and up — 464 icons have more than two planes — depend on the screen, and are drawn in greys and said to be.

**A Workbench screen's pixels are twice as tall as wide** (high resolution, not interlaced), so the view draws an icon's pixels 1 × 2, and an icon drawn square looks flattened. The CLI's character picture needs no correction: a character cell is already about twice as tall as wide.

**Bounded (D-006).** An image of depth 0 stores no bitplanes, so a 20-byte header could ask for 65,535 × 65,535 pens from nothing; images over 1,024 on a side or 8 planes deep are refused. The corpus's widest icon is about 330 pixels. 300,000 fuzz cases, and the fuzz target is shown to find the unbounded allocation when the bound is removed.

**Corpus, 2026-10-26:** 12,826 icons on 1,777 disks; **12,817 decode** — 106 of them from files ADE reads as damaged — and **12,807 account for every byte** of their file. The five intact files refused each end partway through a part their header says follows. No icon carries OS 3.5 colour data (`FORM ICON`); 9 carry a NewIcons image in their tool types, which is counted and not drawn. The 1,727 `.info` files that start `$F34C0012` are a different, older format — a datestamp, then names separated by newlines — with no independent source, and are named as not decoded.

## IFF ILBM pictures

*For F-033. Measured 2026-10-26 over every ILBM in the corpus.*

A `FORM ILBM` of chunks, each an ID, a 32-bit length and the bytes, padded to an even length. Read from AROS's `ilbm.datatype` (`workbench/classes/datatypes/ilbm/ilbmclass.c`) and `datatypes/pictureclass.h`, read locally and not committed.

| Chunk | What ADE reads |
|---|---|
| `BMHD` | width, height (0, 2); depth (8); masking (9): 0 none, 1 a mask plane, 2 a transparent colour, 3 lasso; compression (10): 0 none, 1 ByteRun1; transparent colour (12); pixel aspect (14, 15); page size (16, 18) |
| `CMAP` | colours, three bytes each; a map whose every low nibble is zero is a 4-bit map and is widened, `$F0` to `$FF`, as AROS widens it |
| `CAMG` | display mode: bit 2 interlace, 5 super-high resolution, 7 extra-half-brite, 11 hold-and-modify, 15 high resolution |
| `BODY` | each row's planes in turn, rows padded to 16 bits, a mask plane after them under masking 1; ByteRun1 unpacked a row at a time |

**ByteRun1:** a byte *n* from 0 to 127 copies the next *n* + 1 bytes; −1 to −127 repeats the next byte 1 − *n* times; −128 does nothing. **Extra-half-brite** (depth 6): pens 32–63 are pens 0–31 at half brightness. **Hold-and-modify** (depth 6 or 8): the top two planes say what the rest are — a colour from the map, or a new blue, red or green with the other two kept from the pixel before. HAM6's 4 bits are widened to 8 by repetition; HAM8's 6 keep the old low 2. **A hold-and-modify line starts from colour 0**, the background, as the hardware does; AROS starts from black. They differ on 36 corpus pictures, whose colour 0 is not black. **Depth 24** is true colour, planes 0–7 red, 8–15 green, 16–23 blue.

**A transparent colour is drawn as its colour.** Deluxe Paint marks colour 0 transparent on 2,590 of 4,670 corpus pictures, full-screen ones included, for when a picture is pasted as a brush; drawing it as a hole would chequer most backgrounds. The view says which colour it is.

**Pixel shape** comes from the file's own aspect bytes, or failing those its display mode: 147 corpus pictures have pixels twice as tall as wide (high resolution), 30 twice as wide (low resolution, interlaced).

**A colour map with no picture is a palette.** Deluxe Paint's `.col` files and preferences' `palette.ilbm` are a `BMHD` of nothing and a `CMAP`: 102 in the corpus, decoded as their colours.

**What a picture does not say.** `10 out of 10 – Dinosaurs`'s `Trex_Screen` decodes to solid green: its `BODY` holds a full drawing, but every one of its 32 map entries is `$509000`. The program sets the real colours when it shows the screen. ADE draws what the file says.

**Bounded (D-006).** Sides over 4,096 are refused, and so is a `BODY` too short to fill the picture even at ByteRun1's best (64 times); otherwise a header claiming 4,096 × 4,096 reserves 64 MB on the strength of a few bytes. Found by the fuzz target; 300,000 cases.

**Corpus, 2026-10-26:** 4,927 intact ILBM files; **4,664 pictures** decode — 4,383 indexed, 187 extra-half-brite, 94 hold-and-modify — and **4,637 use their `BODY` to the byte**, which a misread row length, plane count or ByteRun1 rule could not survive across thousands of files. 161 are refused, all game formats wearing an ILBM header: other compression numbers (Day of the Pharaoh's 4, RoboSport's 86), no `BMHD`, or a `BODY` packed some other way (Die Stadt der Löwen's pictures claim no compression in bodies too short to be uncompressed). `ANIM` files hold ILBMs inside another `FORM` and are not decoded.

**ACBM**, AmigaBASIC's and some games' form of the same picture (2026-10-29), keeps its planes whole, one after another and uncompressed, in an `ABIT` chunk where an ILBM has `BODY`. AROS does not read it; ffmpeg does. ADE lays the planes out as rows and draws them as an ILBM. Two corpus files claim ByteRun1 over an `ABIT` exactly the size of its planes uncompressed, and the claim is ignored, as ffmpeg ignores it. An `ABIT` short of its planes within the last plane is drawn with the rest as zero, and says how much was missing. **Corpus:** all 83 ACBMs identical to ffmpeg's, pixel for pixel, once each chunk is read to its own length past a short `FORM` (BUG-019) — *Thromulus* and *Italy '90 Soccer* state a `FORM` 28 to 116 bytes short of the chunks inside it.

## Bitmap fonts

*For F-033. Measured 2026-10-27 over every font in the corpus.*

A font is two kinds of file. **The contents file**, `FONTS:name.font`: an ID — `$0F00`, `$0F02` when the entries carry tags, `$0F03` for an outline font — a count, and that many 260-byte `FontContents` entries: a file name relative to `FONTS:` (`ruby/12`), a height, a style and flags. **Each size** is then a hunk executable whose one hunk begins `MOVEQ #-1,D0; RTS`, so running it does nothing, followed by a `DiskFontHeader` and the `TextFont` inside it. Layouts from `diskfont/diskfont.h` and `graphics/text.h`; the reading follows AROS's `diskfont_io.c`, read locally and not committed.

| Hunk offset | Field | Notes |
|---|---|---|
| 0 | `MOVEQ #-1,D0; RTS` | `70FF 4E75` |
| 18 | `dfh_FileID` | `$0F80` |
| 26 | `dfh_Name[32]` | often empty: AmigaDOS fills it in |
| 58 | `dfh_TF` | the `TextFont`, its 20-byte `Message` first |
| 78, 80, 81 | `tf_YSize`, `tf_Style`, `tf_Flags` | flags: `TALLDOT` 8, `WIDEDOT` 16, `PROPORTIONAL` 32, `DESIGNED` 64 |
| 82, 84, 86 | `tf_XSize`, `tf_Baseline`, `tf_BoldSmear` | |
| 90, 91 | `tf_LoChar`, `tf_HiChar` | |
| 92, 96 | `tf_CharData`, `tf_Modulo` | the bitmap: `YSize` rows of `Modulo` bytes |
| 98, 102, 106 | `tf_CharLoc`, `tf_CharSpace`, `tf_CharKern` | `HiChar − LoChar + 2` entries: one per character and one for any other |

**The pointers are offsets into the hunk**, which `HUNK_RELOC32` turns into addresses on loading. A location entry is a bit offset into the bitmap's row in its high 16 bits and a width in its low 16. **`Text()` sets a character** by adding its kerning to the pen before drawing the glyph, and its spacing — or `XSize` when there is no spacing table — after (AROS's `rom/graphics/text.c`). A character outside `LoChar`..`HiChar` draws the last glyph.

**The contents file and the size file check each other.** Both state the size's height, written separately: across the corpus **2,552 of 2,561** agree, which a misplaced field in either reading could not survive. The nine that do not are the files' own disagreements — First Shapes lists 19 for a 16-pixel font.

**Tables cut short.** 21 size files end a few bytes before their last table does — the entry for the "any other character" glyph, usually, the file padded to a whole long and the Amiga reading on past it. ADE reads a table as far as the file goes and takes the rest as zero, and says so.

**Corpus, 2026-10-27:** 1,426 contents files listing 2,856 sizes, 293 of them not on the disk; **2,575 size files, every one decoded**, 2,574 drawn as a three-line specimen — the other is a colour font, whose glyphs are in planes ADE does not read. 1,883 are proportional, 2,116 carry kerning, 37 were drawn for high-resolution screens' tall pixels and 7 for interlaced screens' wide ones, which the picture honours. 55 have glyphs reaching past their bitmap's row; they are drawn as the Amiga drew them, from the bytes that follow. The 57 outline fonts (`$0F03`) list no bitmap sizes, and are decoded as what they are.

## IFF 8SVX sounds

*For F-033. Measured 2026-10-27 over every 8SVX in the corpus.*

A `FORM 8SVX`. `VHDR` (`datatypes/soundclass.h`): samples that play once in the highest octave, samples that then repeat, samples per cycle, the rate, the number of octaves, the compression and the volume in 16.16 fixed point. `BODY`: signed 8-bit samples, the first octave then each next one twice as long; `CHAN` 2 left, 4 right, 6 stereo — the left channel's samples, then the right's. `NAME`, `AUTH`, `ANNO`, `(c) ` say what it is. The reading follows AROS's `8svx.datatype`, read locally and not committed.

**The header says how long the body is:** first octave × (2^octaves − 1), twice for stereo. Across the corpus **2,525 of 2,599** bodies are exactly that long; most of the rest are shorter, files cut off. ADE says when they differ.

**Not decoded: Fibonacci-delta compression**, on 6 corpus files. AROS's datatype refuses it too, and there is no second statement of the encoding here to check a decoder against; the fields say so and there is no waveform.

**The picture is the first octave's waveform**, of the first channel: 128 columns of 32 rows, each column the reach above and below silence of the samples it covers, the repeating part in orange.

**Corpus, 2026-10-27:** 2,599 sounds on 300 disks, every one decoded; 2,588 drawn — the 6 compressed and 5 with an empty body are not. 88 are marked left, 64 right and 3 stereo; 71 hold more than one octave.

## Keymaps

*For F-033. Read from AROS's `devices/keymap.h` and `rom/keymap` (`MapRawKey()`, `MapANSI()`, `GetKeyInfo()`), locally and not committed. Measured 2026-10-29 over every keymap in the corpus.*

A keymap file is a loadable executable whose one hunk begins with a `KeyMapNode`: an exec `Node` — `ln_Name` at byte 10 — then a `KeyMap` of eight pointers from byte 14: types, mappings, capsable bits and repeatable bits for the low keys `$00`–`$3F` (64 each; 8 bytes of bits), then for the high keys `$40`–`$77` (56; 7 bytes). Every pointer is an offset into the hunk with a `HUNK_RELOC32` entry, which is how a keymap is recognised: the name and all eight tables relocated at those offsets.

**A key's type** is `KCF_SHIFT` 1, `KCF_ALT` 2, `KCF_CONTROL` 4, `KCF_DEAD` `$20`, `KCF_STRING` `$40`, `KCF_NOP` `$80`. **A plain key** holds up to four characters in its long, **lowest byte first**, for the qualifier combinations its type's low three bits name, in `MapANSI()`'s order: none; Shift; Alt; Shift+Alt — or with Control in place of whichever is missing. A zero byte types nothing. **A string or dead key's long points at descriptor pairs**, one per combination, up to eight for a key with all three bits: none, Shift, Alt, Shift+Alt, Control, Control+Shift, Control+Alt, all three. A string's pair is a length and an offset from the descriptors. A dead-key pair is a type and a value: 0 types the value; `DPF_DEAD` (8) makes the key a dead key, its index in the low nibble; `DPF_MOD` (1) makes it one a dead key changes, the value an offset to a table of the key alone and then after each dead key in turn. The table holds one entry per dead key the keymap has, so it is trimmed to that count; what follows is the next table.

**Keys are named by where they sit on a US keyboard**, from AROS's `rawkeycodes.txt` drawing of the Amiga's: the key a German keymap gives `ü` is still the key right of P. **Corpus, 2026-10-29:** 1,391 keymaps on 296 disks, all read; 31 outside `DEVS:Keymaps`; the 195 Commodore keymaps on Workbench disks type what their keyboards do, and every dead key changes some key.

## ProTracker modules

*For F-033. Measured 2026-10-29 over every module in the corpus, against libopenmpt through `ffprobe`.*

| Offset | Size | Field |
|---|---|---|
| 0 | 20 | title |
| 20 | 31 × 30 | samples: name 22, length in words 2, finetune nibble 1, volume 1, loop start in words 2, loop length in words 2 |
| 950 | 1 | song length, in positions |
| 951 | 1 | restart byte |
| 952 | 128 | order list |
| 1080 | 4 | channel tag: `M.K.` `M!K!` `FLT4` `4CHN` four, `6CHN` six, `8CHN` eight |
| 1084 | | patterns, then each sample's signed 8-bit data in order |

**Patterns** are 64 rows of four bytes per channel; the file holds as many as the highest pattern in **all 128** order entries names, played or not. Byte 2's low nibble is the effect and byte 3 its parameter. A loop of two bytes or less is no loop. A name stops at its first NUL.

**How long it plays** is the patterns walked without sound: a row lasts `speed` ticks of 2.5 / tempo seconds, from speed 6 and tempo 125. `Fxx` below `$20` sets the speed and from `$20` the tempo, and `F00` is passed over, as libopenmpt passes it over; `Bxx` jumps to position xx; `Dxy` breaks to row x×10+y of the next position — **two decimal digits, not a byte**; `E60` marks a loop start per channel and `E6x` plays back to it x times; `EEx` plays its row x more times. The song ends past its last position, or when it meets a row again outside a pattern loop. **Corpus:** 359 modules on 191 disks, 315 `M.K.` and 44 `FLT4`; every title, every sample-name list and every playing time agrees with libopenmpt, the largest difference 0.01 seconds.

## IFF preferences

*For F-033. Read from AROS's `prefs/*.h`, `libraries/locale.h` and `graphics/modeid.h`, locally and not committed. Measured 2026-10-29 over every preference file in the corpus.*

A `FORM PREF`: a `PRHD` header, then a chunk per setting, each a fixed structure. Every one is read only when its chunk is exactly its structure's size — and across the corpus every one is: `CTRY` 504, `LCLE` 860, `SCRM` 28, `SOND` 284, `INPT` 44 (as Workbench writes it; AROS's is longer), `FONT` 156, `OSCN` 36, `SERL` 34, `PTXT` 64, `PUNT` 56, `PGFX` 38, `PSPD` 124; `PNTR`'s fields are read and the image after them is not. A display mode ID names its monitor from `ID & $FFFF1000` and, on the default, NTSC and PAL monitors, its resolution, interlace, extra-half-brite, hold-and-modify and dual playfield from the low bits. A locale's time zone is **minutes west** of Greenwich, so Denmark's −60 is GMT+1.

**A `.country` file is a `CTRY`**, and states facts about its country. **Corpus:** 501 preference files, 403 of them countries, every telephone code its country's real one and every measuring system right — British for Great Britain and the United Kingdom, American for the United States, metric elsewhere. Commodore's `new_zealand.country` is a copy of Australia's, code `AUS` and telephone code 61, and is reported as it is. Not read: `WBCF`, Workbench's own `wbconfig.prefs` (69 files), in no independent source; and *ToolManager*'s chunks.

## Printer drivers

*For F-033. Read from AROS's `devices/prtbase.h`, locally and not committed. Measured 2026-10-29.*

A driver's first hunk is a `PrinterSegment` as it sits in memory, the loader's link to the next segment coming before the hunk: `ps_runAlert` (`MOVEQ #n,D0; RTS`) at 0, version and revision at 4, then `PrinterExtendedData` at 8 — the printer's name pointer, four function pointers, class, colour class, columns, character sets, head rows, the most dots across and down, and the resolution at offsets 34 and 36 within it. **Recognised by relocations**: the name and all four functions relocated where the structure puts them, and no `RomTag` (`$4AFC`) where the version goes, since a library opens with the same `MOVEQ`/`RTS`. The name string is read to its first NUL or control character other than a line break; Commodore Frankfurt's drivers follow the name with `\r\n© Commodore Ffm.` and then code, so the first line is the name and a second is kept as a note. **Corpus:** 2,173 drivers, 479 of them outside `DEVS:Printers` (Workbench 2.1's `Storage/Printers`), every one read; **2,154 name the printer their file is named for**, the rest renamed copies, third-party drivers and one test build. 16 drivers in printer drawers are not recognised: damaged files on a bad Workbench 1.3.2 dump, and *The Last Inca*'s code of its own named `Generic`.

## Locale catalogs

*For F-033. Read from AROS's `OpenCatalogA()`, locally and not committed. Measured 2026-10-29.*

A `FORM CTLG`: `FVER` (a `$VER:` string), `LANG` (at most 30 bytes), `CSET` (32 bytes, the code set first) and `STRS` — entries of an ID, a length and the bytes, each **padded to even and then to four**. A string is a C string: its NUL may be inside its length (54,985 corpus strings) or in the padding after (156,115). **Corpus:** 1,860 catalogs, 211,100 strings in eleven languages, every `STRS` chunk used to the byte — a padding rule read wrong desynchronises every entry after the first odd one. The same catalog in different languages does **not** carry the same IDs: translators left strings out, and programs fall back to their built-in English.

## IFF ANIM animations

*For F-033. Read from the ANIM document as the AmigaOS wiki publishes it, with its appendix on DPaint III's Anim Brushes. Measured 2026-10-29.*

A `FORM ANIM` of `FORM ILBM`s: a whole picture, then frames of `ANHD` (operation, mask, size, position, absolute and relative time in sixtieths of a second, **interleave at 18**, bits at 20) and `DLTA`. Every corpus animation uses **operation 5, byte vertical delta**: sixteen plane offsets, then per plane and byte-wide column a count of operations — below `$80` skips rows, `$80` and up copies that many less `$80` bytes down the column, zero repeats the byte after the count. A plane whose operations run out stops; the others still apply. **Two kinds, which the document distinguishes**: an ordinary animation stores its changes into the frame two back (interleave 0, for double buffering); a **DPaint Anim Brush XORs its changes into the frame before** (interleave 1, and the XOR bit at bit 1, or bit 2 as DPaint writes it), so that it can play backwards, and its last change brings back its first frame. A frame may bring a `CMAP`, which holds from then on, and operation 0 is a whole new `BODY`. **Corpus:** 74 animations. The 29 ordinary ones are identical to ffmpeg's in every frame. The 45 brushes **ffmpeg does not play right** — it stores where they XOR, as the document says every player of its day did, and its frames are garbled — so they are checked as the document describes them instead: all 45 end on their first frame. Read as stores into the frame two back, as ffmpeg reads them, 7 of the 74 animations do.

## IFF SMUS scores

*For F-033. Read from the SMUS document as the AmigaOS wiki publishes it. Measured 2026-10-29.*

A `FORM SMUS`: `SHDR` (tempo in 128ths of a quarter note a minute, volume, track count), `NAME`/`AUTH`/`(c) `/`ANNO`, an `INS1` per instrument register (register, type, MIDI channel and preset, name), and a `TRAK` per track of two-byte events. A note's ID is its MIDI tone; its data byte is chord, tie, tuplet (none, 3, 5, 7), dot and a division of a whole note. Rests are 128; 129 sets the instrument, 130 the time signature (beats + 1, beat 2^n), 131 the key (0 to 14, C major to C♭ major). **Durations are counted exactly**, in units of 1/26,880 of a quarter note — 2⁷ × 2 × 3 × 5 × 7 — so every division, dot and tuplet is a whole number; only the last note of a chord moves time on. **Corpus:** 257 scores, every one read; of the 245 with more than one track, **171 have every track the same length to the unit** — tracks of one piece play together — and the rest stop a track early instead of writing its last rests. Reading dots wrong leaves 57, triplets wrong 128.

## IFF FTXT text and datatype descriptors

*For F-033. FTXT from the FTXT document as the AmigaOS wiki publishes it; datatypes from AROS's `datatypes/datatypes.h` and `ObtainDataTypeA()`. Measured 2026-10-29.*

**FTXT** is read as the document's "stripping" reader reads it: `CHRS` chunks run together, printable characters and line feeds kept, ESC and CSI control sequences skipped, other control characters dropped. 8 corpus files, clipboard units and a TextCraft document.

**A datatype descriptor** is a `FORM DTYP`: `NAME`, `FVER` and `DTHD`, a `DataTypeHeader` whose name, base name, pattern and mask are offsets into the chunk, followed by the group and ID, the mask's length, flags and priority. The mask is a word per byte a file starts with; **a negative word matches any byte**, and the comparison ignores case unless `DTF_CASE` is set. **Corpus:** 101 descriptors in six groups, and the 70 IFF ones each **spell their own form type** — `FORM`, four of any byte, then the ID in capitals — which they do only if the mask's offset, length and words are read right.

## Flux formats

- **Extended-ADF** — see above.
- **SCP** — the open, documented flux container and ADE's write target (D-007). Header magic `SCP` at 0x00 with a version byte at 0x03; track data headers carry `TRK`. [SCP] Confirmed 2026-08-27: a generated file opens `53 43 50 00`, and ADE's sniffer already identifies it. Read since 2026-08-28 — see §SCP structure and §SCP has material and an oracle.
- **IPF** — stores flux-transition timings. Reading requires the closed CAPS library; creation is SPS-only. Read-only, optional, licence-gated; ADE **cannot emit IPF** (C-003). Independently corroborated 2026-08-27: Greaseweazle, which writes SCP and HFE happily, refuses IPF as an output format.

### SCP structure

*Written from [SCP] on 2026-08-28 and verified field by field against a Greaseweazle-generated capture of `1000cc Turbo.adf`.*

An SCP holds neither sectors nor bits. It holds **intervals between magnetic flux transitions** — one list per revolution, per track. Everything above that is inferred by deciding where the bit cells fall, which is what makes flux a preservation format and a sector image a summary of one.

#### File header, 16 bytes

| Offset | Size | Field | Notes |
|---|---|---|---|
| 0x00 | 3 | `SCP` | the signature |
| 0x03 | 1 | version | `(version << 4) \| revision`; 0x25 is v2.5. **Greaseweazle writes 0x00** |
| 0x04 | 1 | disk type | manufacturer in the upper nibble, subclass below |
| 0x05 | 1 | revolutions | stored per track, 1–5 |
| 0x06 | 1 | start track | first slot used |
| 0x07 | 1 | end track | last slot used |
| 0x08 | 1 | FLAGS | see below |
| 0x09 | 1 | bit-cell width | 0 means the default of 16 bits |
| 0x0A | 1 | heads | 0 = both, 1 = side 0, 2 = side 1 |
| 0x0B | 1 | resolution | multiplier of 25 ns; 0 *is* 25 ns, not zero |
| 0x0C | 4 | checksum | over everything from 0x10 to EOF |

FLAGS, bit 0 upward: index-aligned, 96 TPI, 360 RPM, normalised, read/write, footer present, extended mode, foreign creator. The generated capture reads `0b0010_0011` — index-aligned, 96 TPI, footer present.

#### Track offset table

168 little-endian longwords at **0x10** (at 0x80 when the extended-mode flag is set), each an **absolute file offset** to a track data header, or zero for a track that is absent. The slot index is the *physical* track: cylinder doubled, plus the head.

#### Track data header

`TRK`, then the track number as one byte, then twelve bytes per stored revolution: duration in ticks (index to index), the number of flux values, and the offset to them **relative to the track data header**, not to the file. The generated capture's first track has two revolutions at 8,000,000 ticks each — 200 ms, which is 300 RPM — of 41,975 flux values, the first starting 28 bytes into the header, exactly after two revolution entries.

#### Flux values, and the trap

Each value is a **16-bit big-endian** count of ticks — in a file whose every other field is little-endian.

This is the one thing a reader must not get wrong, and getting it wrong does not fail: the capture's first values are `009e`, which is **158** read big-endian and **40448** read little-endian. 158 ticks is 3,950 ns, one 4 µs MFM interval at 250 kbit/s. 40448 ticks is a millisecond, which is not an interval any drive produces — but nothing would report an error, and the decode would simply find no sectors anywhere.

A value of **zero is not an interval**. It means no transition occurred within the 16-bit range, so 65,536 ticks are accumulated and the next value continues the same interval. Treating zero as a transition manufactures a stream of impossible ones; the long gaps it stands for are how an erased or unformatted region reads.

#### The disk-type byte cannot be used for detection

The specification assigns 0x04 to Commodore Amiga. **Greaseweazle writes 0x80 — "other" — for a disk it has just encoded as AmigaDOS MFM.** A reader dispatching on this byte would refuse a file the standard tool had made. ADE reports it and decides nothing from it, which is the same lesson C-008 taught about the `DOS` prefix: what a container *says* it holds is evidence, never a verdict.

#### What ADE does not parse

The extension footer (creator strings, drive model, timestamps) and the file checksum. The footer is provenance metadata with no bearing on what the disk says; the checksum covers everything from 0x10 to EOF, so verifying it means reading 30 MB to answer a question no caller has asked. Both are recorded rather than silently skipped.

### Flux is not bits: the cell-width problem

A flux image says *when* the magnetisation reversed. Recovering bits means deciding how many bit cells each interval spans, and no field in the file states the cell width — the drive that wrote the disk and the drive that read it did not agree on speed, and neither ran at exactly its nominal rate.

At 250 kbit/s a cell is 2 µs, which is 80 ticks. Legal MFM intervals are two, three or four cells; a transition is a `1` and the cells that pass without one are zeros, so an interval of *n* cells decodes to a `1` followed by *n−1* zeros.

**A fixed divisor is not enough.** Motor speed drifts by a percent or two within a single revolution, and a fixed divisor accumulates that drift until intervals land on the boundary between two and three cells, where one rounding error becomes a wrong bit and every sector after it is lost. So the cell width is tracked: each interval is measured against the current estimate and the estimate is nudged toward what the interval implies, slowly, because a fast loop chases noise and one weak bit would drag it off the data rate entirely.

Two findings from implementing that, both from tests rather than from reasoning:

**The correction must be carried in fixed point.** A drive running 2% slow implies a cell one tick wider than nominal; one sixteenth of one tick is zero in integer arithmetic, so the loop never moves. It does not look broken — the drift stays at zero, which a naive check reads as a *perfect* lock. The estimate is therefore carried at 64× so sub-tick corrections accumulate.

**A lock check must count what it rejected.** Flux at a data rate nothing like MFM produces intervals that are all out of range, so the estimate is never corrected, never drifts, and a drift-only check again pronounces total failure a perfect lock. A loop that never ran is not a loop that succeeded, so "locked" also requires that under 5% of intervals fell outside two-to-four cells.

### Reading SCP, measured

*2026-08-28.*

| check | result |
|---|---|
| Generated fixture → SCP → decoded, byte-for-byte | identical |
| 20 corpus disks → SCP → decoded, listings | 20 of 20 identical |
| 3 corpus disks → SCP → decoded, byte-for-byte | 3 of 3 identical |
| Sectors recovered per disk | **1760 of 1760, every disk** |
| Intervals rejected as out of range | 1 per track — the partial cell after the index pulse |
| `ade info` on a 30 MB capture | 0.4 s |

**Several revolutions are merged, not chosen between.** An SCP normally stores two or more revolutions of each track, and they are not duplicates: a marginal or weak-bit region reads differently each time, which is *why* the format stores several. Each is decoded, and any sound sector still missing is taken from it. That is F-008's merge applied within one file, and it is the concrete reason reading flux beats reading a sector image of the same disk — the sector image already discarded the second opinion.

**What this does not establish.** Everything flux exists for. `gw` encodes an ordinary AmigaDOS disk, so these captures hold no weak bits, no long tracks and no deliberate illegality. "ADE reads a clean capture correctly" is necessary and nowhere near sufficient; only a real protected disk closes that gap, and that needs the hardware F-006 waits on.

### SCP has material and an oracle

*Established 2026-08-27, and it reverses an earlier judgement.*

SCP was recorded as blocked on material, on the grounds that not one `.scp` file existed here. That is no longer true. The **Greaseweazle host tools** (`gw`, installed from the project's own releases — it is not on PyPI) convert a plain sector image into real SCP, so every one of the 4652 corpus ADFs is potential material.

More usefully, `gw` is an **independent implementation**, which makes it an oracle in exactly the sense D-002 and D-010 mean: run as a separate binary, source not read, disagreements adjudicated rather than assumed. Measured:

| check | result |
|---|---|
| ADF → SCP → ADF, five varied disks | **5 of 5 byte-identical** |
| ADF → HFE → ADF | byte-identical |
| IPF as an output format | refused |
| ADE's sniffer on a generated SCP | identified as `SCP flux` |

That is the same footing gzip put ADZ on, and it is what made ADZ shippable.

#### Two caveats that matter

**SCP generation is not deterministic.** Converting one ADF twice produces two different SCP files: flux timings carry jitter, which is the point of the format. So an SCP fixture cannot be committed and compared byte for byte — it must be generated at test time, and the invariant to assert is the **round trip**, not the bytes. This suits D-010 anyway, which commits no binaries.

**`gw` does not understand extended ADF.** Given `Wings of Death_DiskB.adf` — a 2,004,560-byte `UAE-1ADF` container — it read the first 901,120 bytes of the *file* as though they were sectors, header included, and reported "Found 1760 sectors of 1760 (100%)". The output decodes back to exactly those bytes, so the round trip is self-consistent and the input reading is nonsense.

That is worth knowing before trusting it: `gw` is an oracle for **plain sector images only**. Pointed at a raw-track container it will silently agree with itself about the wrong data, and its confidence percentage describes its own encode rather than anything about the disk.

## MFM

*Written 2026-08-25, implementing it. Derived from [FAQ §2] and [MDFS], then **confirmed against the corpus's 1235 raw tracks** — see §The decode is self-evidencing.*

A raw track is what the drive actually read: a continuous **bit** stream carrying data bits interleaved with clock bits, punctuated by sync marks. Decoding it is what turns a protected disk's capture back into data, and — just as usefully — shows where it cannot be turned back, because that is where the protection is.

### Sector layout

One sector is **1088 MFM bytes**. Eleven of them plus a gap is 12668 bytes, which is exactly the per-track allocation observed in the corpus (§Extended-ADF) — a satisfying independent check on both structures.

| offset | MFM bytes | decoded | field |
|---|---|---|---|
| 0x000 | 4 | 2 | two sync words, `0x4489 0x4489` |
| 0x004 | 8 | 4 | info: `0xFF`, track, sector, sectors-to-gap |
| 0x00c | 32 | 16 | sector label — zero in practice |
| 0x02c | 8 | 4 | header checksum |
| 0x034 | 8 | 4 | data checksum |
| 0x03c | 1024 | 512 | data |

Offsets are from the start of the sync words. The header checksum covers the 40 MFM bytes of info and label; the data checksum covers the 1024 MFM bytes of data. Both are the **XOR of the big-endian longs, masked with `0x55555555`** — computed over the *encoded* bytes, with clock bits excluded by the mask rather than by decoding first.

### The odd/even split

Each MFM byte carries four data bits in its even positions. A field of *n* decoded bytes occupies *2n* MFM bytes: **the odd half first, then the even half**.

```
decoded[i] = ((odd[i] & 0x55) << 1) | (even[i] & 0x55)
```

**Which half comes first is not agreed between sources.** [MDFS] says even first; other descriptions say odd. Rather than choose, both were tried against a real track and only one produced agreeing checksums — odd first. This is recorded because the wrong choice does not fail loudly: it yields plausible-looking bytes and a silently wrong disk.

### A track is a bit stream, not a byte stream

**Sectors do not begin on byte boundaries.** There is no reason they should: the Amiga writes a track continuously, and where a sync happens to land in the file that stores it is arbitrary. Measured across the corpus, most do not — in one `Realm of the Trolls` track every sync sits at bit offset ≡ 7 (mod 8).

A byte-aligned scan therefore finds nothing at all on most tracks. The first implementation here did exactly that and decoded 8% of the corpus's sectors, which looked like a disappointing disk rather than a broken reader. Sync must be searched at **bit** granularity and the sector read from that bit offset.

### Sync marks are not sector marks

Two sync words is the norm; **three occurs throughout the corpus**, and the body begins after the last of them. Miscounting lands in the gap, which decodes to a header claiming format `0xAA` and track 168 — nonsense that a reader must not report as a sector.

More importantly, **a sync mark need not have a sector behind it**. Writing sync marks into the gap is how a custom loader finds its own data: the hardware syncs to them and a standard reader finds nothing. Every raw track in `Wings of Death` and `Realm of the Trolls` is like this — three sync words followed by gap.

A run of gap decodes to all zeros, and **zero satisfies its own checksum**, so a checksum test cannot distinguish a gap from a sector. The format byte `0xFF` is the only reliable marker, and is what ADE requires before reporting a sector at all.

### The decode is self-evidencing

Every sector carries two checksums of its own, so a correct decode needs no oracle: it produces sectors whose own arithmetic agrees, and an incorrect one does not. Measured across the corpus's 1235 raw tracks:

| | count |
|---|---|
| sectors decoding with **both** checksums agreeing | 2095 |
| raw tracks that are fully ordinary (11 sectors, 0–10) | 95 |
| sync marks leading to no sector | 38573 |

Two thousand sectors agreeing on two independent checksums is not something a wrong decoder reaches by accident. The reading was confirmed a third way as well: `Superman - The Man of Steel_Disk2` track 80 decodes as ten sectors that all say **track 80**, matching their physical position.

That third check matters because two disks do *not* do this — every raw track in `Deep Space` and `Terrorpods` claims to be track 0, with checksums fully valid. That is a property of those disks, not a decoding error, and it is why reconstructing an ADF by physical position fails on them.

### Clock bits and the encoding rule

*Verified 2026-08-25.* In MFM each data bit is preceded by a clock bit, and the clock is set **only when both the previous and the current data bit are zero** — its job is to keep a run of zeros from losing its timing. In the Amiga's byte layout the clock bits are the odd positions (`0xAA`) and the data bits the even ones (`0x55`).

Measured on a real Terrorpods sector, the rule holds exactly:

| region | clock bits wrong |
|---|---|
| data (1024 MFM bytes) | **0** of 4095 |
| header (40 MFM bytes) | **0** of 1279 |
| the two sync words | **2** of 191 |

The last row is the point. `0x4489` is *deliberately* illegal MFM — one violation per sync word — and that is exactly what makes it findable in a stream where ordinary data cannot produce it.

**The clock/data phase is only knowable from a sync word.** A track's byte boundaries say nothing about where its bit pairs begin, so a track with no sync at all cannot be checked; ADE reports that rather than guessing a phase.

Across the corpus, **every one of the 2095 sound sectors is legally encoded**. There is no illegal MFM inside sectors in this material: these disks protect themselves structurally — sync marks in the gaps, non-standard sector layouts — rather than by encoding bytes a drive could not write.

### A violation count is not a protection score

It is tempting to subtract the sync-word count from a track's total violations and call the remainder deliberate illegal MFM. **That was tried and it does not work.** A sync word does not contribute exactly one violation: the transitions into and out of a sync region contribute their own, so a known-good Terrorpods track has 22 sync words and 27 violations.

Counting the baseline two different ways produced two contradictory pictures of which disks were protected — the first made the *most* heavily protected ones look cleanest. ADE therefore reports the raw counts, which are facts, and derives no score from their difference. Isolating deliberate illegal MFM needs the sync boundaries modelled properly, and that is not done.

### What this decoder still does not check

Track length and bit-cell timing are not considered. Long tracks, variable-rate tracks and weak bits are all protection techniques that live in the *timing* rather than in the data, and reading them needs flux rather than MFM — which is what SCP and IPF carry and extended ADF does not.

## Corpus observations

Everything in this section is **measurement, not specification**: a survey of TOSEC Amiga ADF images, first taken on 2026-08-22 over 4288 images and recounted on 2026-08-24 over 4652. It is recorded here because the gap between the documented format and real images is precisely what D-002 gave up when it declined to inherit ADFlib's accumulated knowledge, and measuring it back is how that knowledge is recovered.

### Leading magic

*Recounted 2026-08-24 over 4652 images; the 2026-08-22 figures for 4288 are in brackets where they differ.*

| Count | Leading bytes |
|---|---|
| 4025 [3794] | `DOS\0` |
| 300 | *no recognised magic* |
| 212 [139] | `DOS\1` |
| 79 [20] | `DOS\3` |
| 21 [20] | `DOS\5` |
| 11 | `UAE-1ADF` (extended-ADF) |
| 3 | `DOS` + `0x32` |
| 1 | `DOS\2` |

Every one of the 364 images added since the first survey is `DOS`-prefixed: the unrecognised count and the extended-ADF count are both unchanged. The proportion of AmigaDOS disks rose from 93% to 93.3%, which is to say the shape of the corpus did not move.

Absent entirely: `DOS\4`, `DOS\6`, `DOS\7`. Their absence from one corpus is not evidence they do not matter — `DOS\5` appears twenty-one times and is the case that exposed BUG-001 — but it does mean this corpus cannot validate LNFS handling. `DOS\4` is now covered by generated fixtures under the oracle (§Confirmed against real disks); LNFS is not, which is D-013.

**No corpus image carries a non-AmigaDOS filesystem.** Checked 2026-08-24 against the full registry in §The wider dostype registry — no muFS, PFS, SFS, AFS, CFS, JXFS, `KICK`, or any Unix, swap or CD type. The 300 unrecognised images are custom bootblocks, not other filesystems: `RNC` (Rob Northen copylock), `ATN!`, `NDOS`, `DSK`, and a long tail of one-offs, plus 100 images whose block 0 is entirely zero. So the foreign-dostype path has no corpus material; it matters on RDB devices rather than floppies.

The three `DOS` + `0x32` images — `Shadowlands_Disk2`, `Shadoworlds_Disk2`, `F.1 Manager_Disk2` — carry a flags byte outside the documented three bits (`0x32` = `0b0011_0010`, and in ASCII the bootblock simply reads `DOS2`). ADE decodes what it can — bit 1 set, so international — and reports `0x30` as unrecognised rather than discarding it, then finds no rootblock at 880. Reporting the bits and declining to guess is the correct outcome, and is what C-008 asks for.

### 7% of images have no `DOS` bootblock

The 300 unrecognised images span **144 distinct leading words**, i.e. custom bootloaders rather than any one alternative format:

| Count | Leading bytes | |
|---|---|---|
| 97 | `00000000` | zeroed first block |
| 10 | `ATN!` | |
| 7 | `NDOS` | |
| 6 | `RNC\x01` | RNC ProPack compressed |
| 5 | `FORM` | IFF |
| 4 | `trak` | |
| 3 | `LDOS` | |

A sniffing cascade that required a `DOS` prefix would reject one image in fourteen.

### The bootblock is a poor witness in both directions

| Measurement | Result |
|---|---|
| `DOS` images with a **valid bootblock checksum** | 2947 / 3976 — **74.1%** |
| `DOS` images with a **valid rootblock** at block 880 | 3226 / 3976 — 81% |
| **non-`DOS`** images with a valid rootblock at 880 | **10 / 300** |

Three findings follow, all of which bear on F-003 and F-010:

1. **A bootblock checksum cannot gate acceptance.** A quarter of perfectly ordinary images fail it, because only bootable disks need a valid one. It is a signal for the health report, never an accept/reject test.
2. **A `DOS` magic does not imply a mountable filesystem.** 750 images carry one yet have no rootblock at 880 — and this is not an artefact of a strict test: 658 have neither the right primary nor secondary type there, 28 have a zeroed block, and only **3** fail on checksum alone. These are custom-format disks wearing a partial AmigaDOS bootblock.
3. **A non-`DOS` magic does not imply an unmountable one.** Ten of the 300 mount cleanly, with volume names intact — several bearing cracker-group signatures such as `CHAMBER OF SHAOLIN - QUARTEX` and `ACCESSION!`.

Bootblock and filesystem must therefore be probed **independently**, and the result reported as two facts rather than collapsed into one verdict.

### Plain ADFs are not a fixed size

| Count | Size | Interpretation |
|---|---|---|
| 4270 | 901,120 | canonical, 80 cylinders |
| 3 | 923,648 | 82 cylinders |
| 1 | 912,384 | 81 cylinders |
| 1 | 934,912 | 83 cylinders |
| 1 | 901,121 | canonical **+ 1 byte** |
| 1 | 90,112 | 8 cylinders — truncated |

Extra-cylinder images are exact: 81, 82 and 83 cylinders land precisely on `cylinders × 2 × 11 × 512`. Drives could usually seek a few tracks past 80, and both protection schemes and ordinary "extra capacity" formats used them. Ten of the eleven extended-ADFs likewise declare 166 tracks — 83 cylinders.

So the ADF size test is **`size % 11264 == 0` with a plausible cylinder count**, not `size == 901120`. The 901,121-byte image is a byte of trailing junk on an otherwise canonical image; the 90,112-byte one is a truncation. Both should be diagnosed and reported, not silently accepted or rejected — a truncated image is exactly the condition a forensic tool exists to name.

### No corpus image carries an RDB

*Measured 2026-08-24 across 4652 images.*

The `RDSK` signature appears in the first 16 blocks of **0** of them. Every image held is a floppy, which is what makes the RDB search cheap — it never matches, and it never has to read past block 15 to find that out — and also what makes the RDB path the one area of Phase 2 with **no corpus material at all**. Its only external check is the D-002 oracle over generated devices (`oracle_fixtures.rs`), which is exactly the situation D-010's amendment was written to cover.

The practical consequence: RDB reading is verified against the specification and against ADFlib, not against reality. Where real devices differ from both — as real floppies differ from the FAQ in seven documented ways above — that difference has not been measured and cannot be, until there is a device to measure.

**One real device, 2026-10-25.** Amiga Forever ships three hardfiles for FS-UAE, found on the development machine. `workbench-135.hdf` (3 MB) is an RDB device: `RDSK` at block 0, reserved to block 27, one `DOS\1` partition DH0 at blocks 2020–6059, 512-byte blocks; `workbench-211.hdf` and `workbench-311.hdf` (5 MB each) are raw OFS and FFS hardfiles. ADE and ADFlib agree on all three: the same partition range, the same 365-entry tree on DH0, and **1,427 files byte-identical** across the three volumes, with no `ade check` finding on any (`src/api/tests/hardfiles.rs`, which reads `ADE_HARDFILES` or `disks/hardfiles` and skips without them). One device is not a survey — it is one HDToolBox's idea of a layout — but it is the first time the RDB path has met a disk ADE did not make. Its blocks are 512 bytes, so it says nothing about larger ones.

### The reference implementation is not a safety benchmark

Running ADFlib's `unadf` over all 4288 images, each capped at 512 MB and 10 s:

| | |
|---|---|
| extracted normally | 3210 |
| declined to mount | 1063 |
| **crashed (SIGSEGV / SIGABRT)** | **15** |

Uncapped, `Bomb Busters_Disk1.adf` drove it to **29 GB** and the kernel OOM killer took down the whole session. That disk is unremarkable: 901,120 bytes, `DOS\0`, valid bootblock checksum, a volume named `BOMBER` that ADE mounts and lists without complaint in 2.8 MB of memory.

ADE crashed on none of the 4288.

This is the concrete form of what F-001 set as its bar and what D-002 predicted: a fault inside wrapped C is not a `Result` and cannot be caught. It is also why the differential oracle runs under hard resource caps — see D-002 and AV-005.

## Format constraints (C-NNN)

Stable, append-only IDs; referenced from [ARCHITECTURE.md](ARCHITECTURE.md), [DECISIONS.md](DECISIONS.md), and [ATTACK_VECTORS.md](ATTACK_VECTORS.md).

- **C-001 — Endianness.** All on-disk data is 68k **big-endian**; the host is little-endian. Every conversion routes through one byte-order module. (ARCHITECTURE invariant 2.)
- **C-002 — FFS 32-bit limit.** FFS addresses ~4 GB max; TD64 and NSD are mutually incompatible 64-bit extensions — NSD being the official one and TD64 a third-party hack [FAQ §3]. HDF handling must detect which scheme an image uses.
- **C-003 — No IPF creation.** IPF authoring is closed (SPS-only) and the CAPS read library is restrictively licensed. ADE reads IPF (optional) but never writes it. (D-007.)
- **C-004 — DMS is buggy.** Some DMS images will not round-trip; over 200 TOSEC entries are tagged `errdms`. ADE surfaces this honestly rather than producing a silently-bad ADF.
- **C-005 — OFS/FFS payload difference.** OFS data blocks carry 488 usable bytes (24-byte header including a checksum and chain pointer); FFS uses the full 512. The block layer is parameterised on this. The OFS header also provides a second, independent recovery path that FFS lacks.
- **C-006 — Dircache and LNFS imply international hashing.** `DOS\4` and `DOS\5` set the dircache bit and leave the INTL bit clear, but are international; `DOS\6` and `DOS\7` are always international. Deciding the hash function from bit 1 alone breaks directory lookup on those volumes, and breaks it *silently* — as "not found" rather than as an error. Recorded 2026-08-22 from [FAQ §4.1] and [AOS-LNFS].
- **C-007 — The bootblock rootblock pointer is unreliable.** The bootblock's `Rootblock` field at offset 8 "is 880 for DD **and HD**" [FAQ §4.1], while an HD volume's rootblock is actually at 1760. The field must not be trusted; the rootblock location is computed as `(numReserved + highKey) / 2` [FAQ §4.2]. Recorded 2026-08-22.

- **C-008 — ADF identification is heuristic and must be reported as such.** A plain ADF has no magic number, is not a fixed size (81–83-cylinder images occur), need not carry a valid bootblock checksum (26% of surveyed images do not), and a `DOS` prefix neither implies a mountable filesystem (19% of surveyed `DOS` images have no rootblock) nor is required for one (10 surveyed non-`DOS` images mount). Format detection is therefore a cascade of weighted evidence, not a test. ADE must record *what it decided and why* so a misidentification is visible in the health report (F-010) rather than silently wrong. Recorded 2026-08-22 from [CORPUS].

## Open questions

Deliberately unresolved, each deferred to the phase that needs it:

- **DMS and IPF magic bytes** — asserted from memory in the table above, not yet confirmed against a primary source. Phase 3 and Phase 4 respectively.
- ~~**LNFS block layout**~~ — **done 2026-08-24** (§Field-level pass). The entry block, `TYPE_COMMENT` block and root block are now at field level. What replaces this question is narrower and harder: [AOS-LNFS] declares **no long-name file header**, so the three file-only fields are placed by inference from the canonical block shape (§The file header is inferred, not documented), and LNFS has no oracle to check that inference against (§The oracle cannot check LNFS).
- ~~**MFM track and sector framing**~~ — **done 2026-08-25** (§MFM), from [FAQ §2] and [MDFS] and confirmed against 1235 real raw tracks. [RKRM] Appendix C was not needed and remains unconsulted. What replaces this question is narrower: **clock bits are masked off, not verified**, so MFM encoding violations — a real protection technique — cannot currently be detected.
- **muFS (MultiUser FS) variants** — [AFFS] says they are supported by the Linux driver; ADE's position is undecided. The `protect` field's bits 8–15 and 31 are muFS-related. The 2026-08-24 survey pinned down the identifiers (`muFS`, `muF\0`–`muF\5` — the OFS/FFS matrix again with ownership added), so what remains undecided is scope, not identification. None occur in the corpus.
- ~~**5.25" DD geometry**~~ — **answered 2026-08-31.** [FAQ §3] documents only 3.5" DD and HD, but the A1020 is a 40-track drive giving 440 KB through `trackdisk.device`, which is `40 × 2 × 11 × 512 = 450,560` bytes. See §5.25-inch disks, which also records that no oracle can check it.
- **`DOS\6` and `DOS\7` fixtures.** The survey contains neither, so both LNFS variants cannot be validated against real material. `DOS\5` appears twenty-one times and was the case that exposed BUG-001, so the absent ones are not safely assumed unimportant — they need sourcing separately (D-010). **`DOS\4` is resolved rather than sourced**: it is absent from the corpus too, but the generator builds it and `unadf -c` validates it (§Confirmed against real disks), which is the shape D-010's amendment describes.
- **The 750 `DOS`-magic images with no rootblock at 880.** Custom formats wearing an AmigaDOS bootblock, unexamined so far. Worth a pass: some may place a rootblock elsewhere, and the distribution of what they *do* contain would sharpen the F-003 cascade.
- **Non-`DOS` prefixes** — `PFS`, `SFS`, `KICK`. Detection and honest reporting are in scope; mounting is not, for v1.
