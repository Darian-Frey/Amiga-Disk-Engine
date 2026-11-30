/*
 * ade.h — the C ABI over the Amiga Disk Engine core.
 *
 * Written by hand rather than generated. ADE has no dependencies (D-001), and
 * a header is the contract with every future caller: worth reading, worth
 * reviewing, and small enough that generating it would buy nothing.
 *
 * Three things to know before using it:
 *
 *  - Names that came off a disk are AdeBytes, not char*. Amiga filenames are
 *    Latin-1 and routinely hold bytes above 0x7F, so they are handed over as
 *    pointer-and-length and you decide how to decode them. Only ADE's own
 *    diagnostics, which are ASCII by construction, are char*.
 *
 *  - Every pointer is either borrowed from a live handle and valid until that
 *    handle is freed, or owned by you and freed by a named function. Each one
 *    below says which.
 *
 *  - Nothing here panics or unwinds into your stack. Failure is a null
 *    pointer, a zero, or an AdeResult.
 *
 * Licence: Apache-2.0, as the rest of ADE (D-011).
 */

#ifndef ADE_H
#define ADE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* How a call turned out. Part of the ABI once released. */
typedef enum {
    ADE_OK            = 0,
    ADE_NULL_ARGUMENT = 1,
    ADE_IO            = 2,
    ADE_NO_VOLUME     = 3,
    ADE_BAD_ENCODING  = 4,
    ADE_NOT_FOUND     = 5,
    ADE_INTERNAL      = 6,
    ADE_ALREADY_EXISTS = 7,
    ADE_REFUSED       = 8  /* an edit or save ADE declined; a message says why */
} AdeResult;

/* A borrowed run of bytes with no encoding claimed. `data` is NULL when
 * `len` is zero. */
typedef struct {
    const uint8_t *data;
    size_t         len;
} AdeBytes;

/* What a directory entry is. */
typedef enum {
    ADE_ENTRY_FILE      = 0,
    ADE_ENTRY_DIRECTORY = 1,
    ADE_ENTRY_LINK_FILE = 2,
    ADE_ENTRY_LINK_DIR  = 3,
    ADE_ENTRY_SOFT_LINK = 4,
    ADE_ENTRY_UNKNOWN   = 5,
    /* The volume's own rootblock met as an entry: a hash table leads back to
     * it (IMP-015). Not a folder to open; it is the disk itself. */
    ADE_ENTRY_VOLUME    = 6
} AdeEntryKind;

/* One directory entry. `name` borrows from the listing it came from and is
 * Latin-1, not UTF-8. `days`/`mins`/`ticks` are an Amiga datestamp: days since
 * 1978-01-01, minutes past midnight, and ticks at 50 Hz. */
typedef struct {
    AdeBytes     name;
    /* Full path from the volume root, for entries from ade_walk_open. Empty
     * for entries from ade_dir_open, which are already relative to the
     * directory that was asked for. */
    AdeBytes     path;
    uint32_t     block;
    uint32_t     size;
    AdeEntryKind kind;
    uint32_t     protection;
    uint32_t     days;
    uint32_t     mins;
    uint32_t     ticks;
} AdeEntry;

typedef struct AdeImage      AdeImage;      /* an open image        */
typedef struct AdeListing    AdeListing;    /* a directory listing  */
typedef struct AdeBuffer     AdeBuffer;     /* a file's contents    */
typedef struct AdePartitions AdePartitions; /* a device's partitions */
typedef struct AdeLayout     AdeLayout;     /* a map of a whole disk */
typedef struct AdeSearch     AdeSearch;     /* a content search      */
typedef struct AdeSpecs      AdeSpecs;      /* what a disk needs     */
typedef struct AdeCatalogue  AdeCatalogue;  /* a loaded dataset      */
typedef struct AdeCarve      AdeCarve;      /* files nothing claims  */

/* Pass as `partition` to mean "the image's own volume, not a partition".
 *
 * A floppy has one volume and no partition table; a hard disk has a partition
 * table and no volume of its own. One selector covers both, which is why the
 * reading calls take it rather than coming in two families. */
#define ADE_WHOLE_IMAGE ((uint32_t)0xFFFFFFFFu)

/* One partition of a device. Names borrow from the AdePartitions they came
 * from and are valid until it is freed. */
typedef struct {
    AdeBytes name;        /* the drive name, "DH0", Latin-1            */
    AdeBytes volume_name; /* the volume's own name; empty if unmounted */
    uint32_t dostype;
    uint32_t first_block; /* on the device, in its 512-byte blocks     */
    uint32_t blocks;      /* the device's 512-byte blocks it spans     */
    /* Its filesystem's block size: usually 512, and 1, 2 or 4 KB on some
     * hard disks (C-005). Its volume is blocks * 512 / block_size of them. */
    uint32_t block_size;
    uint32_t reserved;    /* blocks at the front; fixes the rootblock  */
    uint32_t root_block;  /* relative to the partition; 0 if unmounted */
    bool     bootable;    /* flagged bootable                          */
    /* Whether an AmigaDOS volume actually mounts. Worth more than `bootable`:
     * a partition can be flagged bootable and hold nothing, or hold a good
     * volume and not be bootable, or be a PFS/SFS partition ADE cannot read. */
    bool     mounts;
} AdePartition;

/* ADE's version. Static; never freed. */
const char *ade_version(void);

/* A dataset of TOSEC-style datfiles, loaded once and used for every image
 * opened afterwards — 88,921 entries take about 140 ms to load, so a front end
 * pays that at startup rather than per disk. NULL if the directory holds none.
 * Free with ade_catalogue_free. */
AdeCatalogue *ade_catalogue_open(const char *dir);
size_t        ade_catalogue_count(const AdeCatalogue *catalogue);
void          ade_catalogue_free(AdeCatalogue *catalogue);

/* Where a dataset lives when the front end was not told: $ADE_DATFILES, then
 * the conventional data directory. NULL when neither exists, which is the
 * ordinary case and not an error. Free the result with ade_string_free. */
char *ade_datfiles_location(void);
void  ade_string_free(char *text);

/* Open an image. Returns NULL on failure and writes the reason to `out_err`
 * unless that is NULL. Free with ade_image_free.
 *
 * `catalogue` may be NULL. When it is not, the image is identified **as it is
 * opened** — the bytes are in hand exactly once, and the handle keeps a
 * mounted image rather than the file afterwards, so it cannot hash itself
 * later. */
AdeImage *ade_image_open(const char *path, const AdeCatalogue *catalogue,
                         AdeResult *out_err);
void      ade_image_free(AdeImage *image);

/* Borrowed from the image; valid until it is freed. */
const char *ade_image_container(const AdeImage *image);
/* Why there is no volume, or NULL if there is one. Borrowed. */
const char *ade_image_volume_absent(const AdeImage *image);

/* What the disk is: above all, why a disk with nothing to list has nothing.
 * Read from the health report at open, and again after each edit. */
typedef enum {
    ADE_KIND_FILES                  = 0, /* an AmigaDOS volume with entries        */
    ADE_KIND_DEVICE                 = 1, /* a hard disk; volumes in partitions     */
    ADE_KIND_BLANK                  = 2, /* an empty volume, nothing in free space */
    ADE_KIND_EMPTIED                = 3, /* empty; free space holds deleted files  */
    ADE_KIND_GAME_BEHIND_EMPTY_ROOT = 4, /* empty volume over a trackloaded game   */
    ADE_KIND_OWN_LOADER             = 5, /* no volume; boots its own loader        */
    ADE_KIND_DATA_DISK              = 6, /* no volume; read by another disk        */
    ADE_KIND_CUSTOM_TRACKS          = 7, /* raw tracks: a custom (protected) format */
    ADE_KIND_UNREADABLE             = 8, /* not readable as a disk; also for NULL  */
    ADE_KIND_UNFORMATTED            = 9  /* no volume, and every byte zero         */
} AdeDiskKind;
AdeDiskKind ade_image_kind(const AdeImage *image);
/* In a few words, and explained in a few sentences. Borrowed; valid until the
 * image is freed or edited. NULL for NULL. */
const char *ade_image_kind_summary(const AdeImage *image);
const char *ade_image_kind_explanation(const AdeImage *image);

uint64_t ade_image_size(const AdeImage *image);
bool     ade_image_has_volume(const AdeImage *image);
/* Latin-1, borrowed from the image. Empty when there is no volume. */
AdeBytes ade_image_volume_name(const AdeImage *image);
/* The root directory's block, for ade_dir_open with ADE_WHOLE_IMAGE. Zero when
 * there is no volume — which is every hard disk, whose volumes are inside its
 * partitions. */
uint32_t ade_image_root_block(const AdeImage *image);
/* What the dataset called this image, or empty. Borrowed from the handle. */
AdeBytes ade_image_identified(const AdeImage *image);
/* How many findings a health check reports — on a partitioned disk, every
 * partition's together (BUG-037). */
size_t   ade_image_finding_count(const AdeImage *image);

/* --- What a file tree shows on its rows (F-039) ------------------------ */

/* How full a volume is, counted from its bitmap without examining it:
 * partition `partition`'s, or with ADE_WHOLE_IMAGE the image's own volume,
 * or every partition's together. `known` is false where no volume mounts or
 * its bitmap does not cover it. */
typedef struct {
    uint64_t blocks; /* the bitmap covers */
    uint64_t used;   /* of those, marked in use */
    bool     known;
} AdeUsage;
AdeUsage ade_volume_usage(const AdeImage *image, uint32_t partition);

/* A volume's health findings by severity, for a badge: partition
 * `partition`'s, or with ADE_WHOLE_IMAGE the image's own volume's, or every
 * partition's together. Examines the volume, so it costs what a health check
 * does. `known` is false when nothing could be examined. */
typedef struct {
    uint32_t errors;   /* would lose or corrupt data */
    uint32_t warnings; /* odd, or a sign of past trouble */
    uint32_t notes;    /* no problem */
    bool     known;
} AdeSeverityCounts;
AdeSeverityCounts ade_severity_counts(const AdeImage *image, uint32_t partition);

/* What the link at `block` leads to, UTF-8: a hard link's target as a path
 * from the volume's root, a soft link's path as stored. NULL for anything
 * else. Free with ade_string_free. */
char     *ade_link_target(const AdeImage *image, uint32_t partition, uint32_t block);
/* How many blocks the entry at `block` uses: a file its header, extension and
 * data blocks; anything else its header alone. 0 when it cannot be read. */
uint32_t  ade_entry_blocks(const AdeImage *image, uint32_t partition, uint32_t block);

/* The Workbench icon in the `.info` file at `block`, as Workbench drew it —
 * its normal image in the screen's colours, pen 0 transparent — for a small
 * picture beside the file. NULL when the file is not an icon with an image.
 * Free with ade_icon_image_free. */
typedef struct AdeIconImage AdeIconImage;
AdeIconImage   *ade_icon_image_open(const AdeImage *image, uint32_t partition, uint32_t block);
/* width * height 0xAARRGGBB pixels, borrowed until the handle is freed. */
const uint32_t *ade_icon_image_pixels(const AdeIconImage *icon, uint32_t *width,
                                      uint32_t *height);
/* The shape of a pixel, width to height: 1x2 on a high-resolution screen —
 * draw it so, or the icon looks flattened. */
void            ade_icon_image_shape(const AdeIconImage *icon, uint32_t *width,
                                     uint32_t *height);
void            ade_icon_image_free(AdeIconImage *icon);

/* A device's partition table, or NULL if it has no Rigid Disk Block — which is
 * most images, and not a fault. Free with ade_partitions_free.
 *
 * Do not take `first_block` and read from there yourself. A partition carries
 * its own block size and its own reserved-block count, and the rootblock is
 * computed from both: a partition with four reserved blocks instead of two
 * puts its rootblock where a caller assuming the usual layout will not find
 * it. Pass the partition's index to the reading calls instead. */
AdePartitions *ade_partitions_open(const AdeImage *image);
size_t         ade_partitions_count(const AdePartitions *partitions);
/* Copies partition `index` into `*out`. ADE_NOT_FOUND past the end. */
AdeResult      ade_partitions_entry(const AdePartitions *partitions, size_t index,
                                    AdePartition *out);

/* Where a partition sits in its table, how the Amiga boots from it, and its
 * filesystem named — what a partition-table view shows beside AdePartition.
 * `filesystem` borrows from the AdePartitions, as the names do: UTF-8, as
 * "DOS\3 (FFS, INTL)", or the tag itself, "PFS\0", for one ADE does not
 * write. */
typedef struct {
    uint32_t low_cylinder;    /* first cylinder, inclusive, its own        */
    uint32_t high_cylinder;   /* last cylinder, inclusive                  */
    /* Its own cylinder in the disk's 512-byte blocks — the disk's, unless the
     * partition was given cylinders of its own (F-038). */
    uint32_t cylinder_blocks;
    int32_t  boot_priority;   /* of bootable partitions, highest first     */
    AdeBytes filesystem;
} AdePartitionPlace;
/* ADE_NOT_FOUND past the end. */
AdeResult      ade_partitions_place(const AdePartitions *partitions, size_t index,
                                    AdePartitionPlace *out);

/* Where partitions may go on the disk. Cylinders below low_cylinder are the
 * table's own; past high_cylinder, or past the disk's blocks, none may go. */
typedef struct {
    uint32_t cylinder_blocks; /* the disk's cylinder, in 512-byte blocks */
    uint32_t low_cylinder;
    uint32_t high_cylinder;
    uint64_t blocks;          /* the disk's 512-byte blocks              */
} AdeTableShape;
AdeResult      ade_partitions_shape(const AdePartitions *partitions, AdeTableShape *out);
void           ade_partitions_free(AdePartitions *partitions);

/* List a directory. `block` is a root block or an entry's block; `partition`
 * is an index from ade_partitions_open, or ADE_WHOLE_IMAGE for an image that
 * holds its own volume. Returns NULL if there is no such volume or the block
 * is not a directory. Free with ade_listing_free. */
AdeListing *ade_dir_open(const AdeImage *image, uint32_t partition, uint32_t block);

/* Every entry on the volume, flattened, with full paths. Use this rather than
 * recursing through ade_dir_open yourself: walking an Amiga volume safely is
 * engine logic, not UI logic. A hard link to a directory makes cycles
 * reachable on an uncorrupted disk, and the engine's walk carries a visited
 * set and a depth bound — a cycle grows the path strings without bound even
 * while the entry count stays inside its cap. Free with ade_listing_free. */
AdeListing *ade_walk_open(const AdeImage *image, uint32_t partition);
size_t      ade_listing_count(const AdeListing *listing);
/* Copies entry `index` into `*out`. ADE_NOT_FOUND past the end. The name in
 * the entry borrows from the listing. */
AdeResult   ade_listing_entry(const AdeListing *listing, size_t index, AdeEntry *out);
/* Entry `index`'s comment (its filenote), Latin-1, borrowed from the listing;
 * empty for none or past the end (F-039). */
AdeBytes    ade_listing_comment(const AdeListing *listing, size_t index);
void        ade_listing_free(AdeListing *listing);

/* What occupies a part of a disk (F-022). Codes, not strings, because a front
 * end colours by them and a switch on an integer is what that wants. */
typedef enum {
    ADE_REGION_BOOTBLOCK = 0, /* boot code and the dostype                */
    ADE_REGION_ROOTBLOCK = 1, /* the volume's name, datestamps, hash table */
    ADE_REGION_BITMAP    = 2, /* which blocks are free                     */
    ADE_REGION_DIRECTORY = 3, /* a directory header, holding its name      */
    ADE_REGION_FILE      = 4, /* a file's header or its data               */
    ADE_REGION_UNCLAIMED = 5, /* nothing points here                       */
    ADE_REGION_PARTITION_TABLE = 6 /* a hard disk's RDSK block and partitions */
} AdeRegion;

/* A run of consecutive blocks that are all the same thing. Owner borrows from
 * the AdeLayout it came from and is valid until that is freed; it is empty for
 * a region no directory entry owns. */
typedef struct {
    uint64_t  offset;   /* first byte                                     */
    uint64_t  length;   /* how many bytes                                 */
    uint64_t  block;    /* first block                                    */
    uint64_t  blocks;   /* how many blocks                                */
    AdeRegion region;
    AdeBytes  owner;    /* the owning path, Latin-1; empty if none        */
    /* The block of the directory entry that owns this run, or 0 for none.
     * Zero is safe as "none": block 0 is a bootblock and never an entry.
     *
     * The path names the owner for a person; this identifies it for a
     * program. A front end showing the disk in a tree already has each
     * entry's block and can match on it exactly, where comparing Latin-1
     * path strings is a comparison that can go wrong in ways a block cannot. */
    uint32_t  owner_block;
} AdeSpan;

/* Map what occupies every block of an image (F-022).
 *
 * The spans tile the image with no gaps and no overlaps, ADE_REGION_UNCLAIMED
 * where nothing else applies, so a front end can colour a whole disk without
 * deciding what to do about a byte the map forgot. Runs rather than blocks: an
 * 880 KB floppy has 1,760 blocks and about ninety spans, and the largest in a
 * 4,652-image corpus has about seven hundred.
 *
 * Works on an image with no mountable volume, which is a quarter of real ones
 * — everything past the reserved blocks is then unclaimed, and the bootblock
 * is still named, because C-008 keeps those two facts separate.
 *
 * With ADE_WHOLE_IMAGE the image is mapped: on a partitioned disk, in the
 * disk's 512-byte blocks, with its partition table and every partition at its
 * place, a partition of larger blocks covering several of the disk's blocks
 * with each of its own. With a partition index, that partition alone, in its
 * own blocks and numbering from its first, as a floppy is — offsets from the
 * partition's start. NULL for an index that names no partition.
 *
 * owner_block is numbered in the owner's partition: on a whole disk's map,
 * two partitions can each have an entry at the same block number, so match it
 * only within the partition's offsets.
 *
 * Free with ade_layout_free. */
AdeLayout *ade_layout_open(const AdeImage *image, uint32_t partition);
size_t     ade_layout_count(const AdeLayout *layout);
/* Copies span `index` into `*out`. ADE_NOT_FOUND past the end. */
AdeResult  ade_layout_span(const AdeLayout *layout, size_t index, AdeSpan *out);
void       ade_layout_free(AdeLayout *layout);

/* A region's short name and its one-line description, for a legend. Static;
 * never freed; empty for a code this build does not know. */
const char *ade_region_name(AdeRegion region);
const char *ade_region_describes(AdeRegion region);

/* What the health report finds wrong with each block, for the map (F-027):
 * each block once, by the worst thing wrong with it, and the counts a legend
 * gives beside the map. Read from the disk as it now stands, edits included.
 * The image's or one partition's, numbered as ade_layout_open numbers the
 * same; NULL for an index that names no partition. Free with
 * ade_damage_free. */
typedef enum {
    ADE_DAMAGE_CROSS_LINKED = 0, /* two files claim the block            */
    ADE_DAMAGE_CHECKSUM     = 1, /* its checksum does not match          */
    ADE_DAMAGE_STRUCTURE    = 2, /* another error names the block        */
    ADE_DAMAGE_AT_RISK      = 3, /* in use, but the bitmap says free     */
    ADE_DAMAGE_ORPHANED     = 4, /* marked in use, nothing reaches it    */
    ADE_DAMAGE_HOLDS_DATA   = 5  /* free, on an empty volume, with data  */
} AdeDamageKind;

typedef struct {
    uint32_t      block;
    AdeDamageKind kind;
} AdeDamagedBlock;

typedef struct {
    uint64_t blocks;    /* the bitmap covers                      */
    uint64_t used;      /* of those, marked in use                */
    uint64_t free;      /* of those, marked free                  */
    uint64_t files;
    uint64_t in_pieces; /* files whose blocks are not one run     */
    bool     known;     /* false with no mounted volume           */
} AdeBlockCounts;

typedef struct AdeDamage AdeDamage;

AdeDamage     *ade_image_damage(const AdeImage *image, uint32_t partition);
size_t         ade_damage_count(const AdeDamage *damage);
/* ADE_NOT_FOUND past the end. */
AdeResult      ade_damage_get(const AdeDamage *damage, size_t index, AdeDamagedBlock *out);
AdeBlockCounts ade_damage_counts(const AdeDamage *damage);
void           ade_damage_free(AdeDamage *damage);
/* A kind's short name and one-line meaning, for a legend. Static; never
 * freed; empty for a code this build does not know. */
const char    *ade_damage_name(AdeDamageKind kind);
const char    *ade_damage_describes(AdeDamageKind kind);

/* What a file is, by its contents (and its name, for a library), for an icon
 * beside it in a tree. ADE_FILE_DATA for a file that cannot be read. */
typedef enum {
    ADE_FILE_EMPTY       = 0,
    ADE_FILE_PROGRAM     = 1,
    ADE_FILE_LIBRARY     = 2,  /* an executable named .library/.device/.resource */
    ADE_FILE_FONT        = 3,
    ADE_FILE_KEYMAP      = 4,
    ADE_FILE_PRINTER     = 5,
    ADE_FILE_ICON        = 6,
    ADE_FILE_PICTURE     = 7,
    ADE_FILE_ANIMATION   = 8,
    ADE_FILE_SOUND       = 9,
    ADE_FILE_MUSIC       = 10, /* a module or an SMUS score */
    ADE_FILE_TEXT        = 11,
    ADE_FILE_CATALOG     = 12,
    ADE_FILE_PREFERENCES = 13,
    ADE_FILE_DATATYPE    = 14,
    ADE_FILE_PACKED      = 15,
    ADE_FILE_ARCHIVE     = 16,
    ADE_FILE_DISK_IMAGE  = 17,
    ADE_FILE_DATA        = 18,
    ADE_FILE_IFF         = 19, /* an IFF file of a type ADE does not read (F-040) */
    ADE_FILE_AMOS        = 20  /* an AMOS bank, bank set or program (F-040) */
} AdeFileKind;

uint32_t    ade_file_kind(const AdeImage *image, uint32_t partition, uint32_t block);
/* "a program", "an IFF picture": static, never freed. */
const char *ade_file_kind_name(uint32_t kind);
/* What the file is (an AdeFileKind), as ade_file_kind says, and in words that
 * may say more than its kind's name — "packed (PowerPacker PP20)", "an IFF
 * file (ECHO)", "music (OctaMED module)" (F-040) — written into `words`,
 * UTF-8 and NUL-terminated, cut to `capacity` bytes. One read of the file for
 * both. `words` may be NULL. */
uint32_t    ade_file_identify(const AdeImage *image, uint32_t partition, uint32_t block,
                              char *words, size_t capacity);

/* What came off one track of the medium (F-029). */
typedef struct {
    uint32_t track;    /* 0-159: cylinder * 2 + head        */
    uint32_t cylinder;
    uint32_t head;
    uint32_t sectors;  /* actually recovered                */
    uint32_t expected; /* a whole track holds this many     */
    uint32_t source;   /* AdeTrackSource                    */
} AdeTrack;

/* Where a track's sectors came from. */
typedef enum {
    ADE_TRACK_SECTORS = 0, /* stored already decoded            */
    ADE_TRACK_RAW_MFM = 1, /* decoded here, out of raw MFM      */
    ADE_TRACK_ABSENT  = 2  /* the container carried nothing     */
} AdeTrackSource;

/* Read what came off each track, for a surface view (F-029).
 *
 * Returns 0 for a container that carries no track-level information — a plain
 * ADF, an ADZ, a hardfile. That is not a failure: those are already sectors,
 * nothing recorded how they were read, and reporting 160 whole tracks would
 * claim a measurement nobody made. Only an extended ADF or a flux capture
 * knows.
 *
 * Fills up to `count` entries and returns how many the disk has, which is 160
 * for a double-density floppy — so a caller can size a buffer by calling with
 * `out` NULL first. Every track is present, including those the container
 * never mentioned: "nothing was recovered here" and "nobody looked here" are
 * the same picture otherwise, and only one is a fact about the disk. */
size_t ade_surface_read(const AdeImage *image, AdeTrack *out, size_t count);

/* Files nothing points at any more, and how far to believe each one (F-030).
 *
 * An orphaned file header sitting in space no directory reaches: what a
 * deletion leaves behind, and what a damaged directory tree leaves behind for
 * everything below the damage.
 *
 * The grading is the point, not a decoration. An OFS data block carries the
 * block of the header that owns it, its sequence number and its own checksum,
 * so a carved file is confirmed by the disk rather than by ADE. An FFS data
 * block carries none of that and can never be better than ADE_EVIDENCE_HEADER
 * — the name and size are sound and nothing at all confirms the contents. A
 * front end that shows those three the same way has thrown away the only
 * reason this feature could be written honestly.
 *
 * Works on disks that do not mount, which are the ones worth carving.
 *
 * Free with ade_carve_free. */
AdeCarve *ade_carve_open(const AdeImage *image);
/* As ade_carve_open, for one partition alone: its lost headers, numbered
 * from its start. ADE_WHOLE_IMAGE is ade_carve_open; NULL for an index that
 * names no partition. */
AdeCarve *ade_carve_open_partition(const AdeImage *image, uint32_t partition);
size_t    ade_carve_count(const AdeCarve *carve);
void      ade_carve_free(AdeCarve *carve);

/* How far the disk itself supports a carved file. */
typedef enum {
    ADE_EVIDENCE_SELF_EVIDENT = 0, /* every data block names this header back */
    ADE_EVIDENCE_PARTIAL      = 1, /* some agree; the file is partly overwritten */
    ADE_EVIDENCE_HEADER       = 2  /* nothing confirms the contents           */
} AdeEvidence;

/* One carved entry. `name` is Latin-1 and borrows from the AdeCarve; `size` is
 * what the header claims, which for a partial recovery is more than comes
 * back. Empty or zero past the end. */
AdeBytes    ade_carve_name(const AdeCarve *carve, size_t index);
/* On a partitioned hard disk, the partition it was found in (DH0), whose
 * start `block` counts from; empty otherwise. Every partition is carved, each
 * through its own numbering. */
AdeBytes    ade_carve_partition(const AdeCarve *carve, size_t index);
uint32_t    ade_carve_block(const AdeCarve *carve, size_t index);
/* The directory its header names as its parent: where it was, and where it
 * would be put back. 0 past the end (F-039). */
uint32_t    ade_carve_parent(const AdeCarve *carve, size_t index);
uint32_t    ade_carve_size(const AdeCarve *carve, size_t index);
uint32_t    ade_carve_confirmed(const AdeCarve *carve, size_t index); /* bytes */
AdeEvidence ade_carve_evidence(const AdeCarve *carve, size_t index);
bool        ade_carve_is_directory(const AdeCarve *carve, size_t index);

/* The filename this should be written under: the header's block, then the
 * Amiga name made safe for the host, then `.partial` if the recovery is
 * incomplete. Two lost files routinely share a name — a deleted file and the
 * one that replaced it usually do — and the block is what makes each answer
 * unique. Borrows from the AdeCarve. */
AdeBytes ade_carve_filename(const AdeCarve *carve, size_t index);

/* Write one carved file into `dir`, under ade_carve_filename.
 *
 * ADE_NOT_FOUND for a header-only carve: there is nothing confirmed to write,
 * and a file on disk with the right name and unconfirmed bytes is worse than
 * no file, because somebody will believe it. ADE_ALREADY_EXISTS rather than
 * overwriting. */
AdeResult ade_carve_write(const AdeImage *image, const AdeCarve *carve,
                          size_t index, const char *dir);

/* What a disk says it needs, with the evidence for each claim (F-028).
 *
 * Facts, not a verdict. An ADF carries no manifest, so most of what somebody
 * means by "the hardware this needs" — memory, processor, OCS against AGA,
 * PAL against NTSC — is not in the bytes and cannot be had without running or
 * disassembling the code, which ADE does not do. Every claim here is a lower
 * bound with its evidence named, and `ade_specs_unknowable_*` lists what is
 * missing and why, because a report that simply stops reads as "there is
 * nothing more to know".
 *
 * Free with ade_specs_free. */
AdeSpecs *ade_specs_open(const AdeImage *image);
/* As ade_specs_open, for one partition of a hard disk: which it is, its size
 * and whether the Amiga starts from it, and its own boot blocks, filesystem
 * and the libraries its files name. ADE_WHOLE_IMAGE is ade_specs_open; NULL
 * for an index that names no partition. */
AdeSpecs *ade_specs_open_partition(const AdeImage *image, uint32_t partition);
size_t    ade_specs_count(const AdeSpecs *specs);
/* The claim, and the evidence for it. Both borrow from the AdeSpecs and are
 * valid until it is freed; empty past the end. */
AdeBytes  ade_specs_what(const AdeSpecs *specs, size_t index);
AdeBytes  ade_specs_because(const AdeSpecs *specs, size_t index);
void      ade_specs_free(AdeSpecs *specs);

/* What an Amiga disk image cannot tell anyone, and why not. Static; never
 * freed; empty past the end. */
size_t      ade_specs_unknowable_count(void);
const char *ade_specs_unknowable_what(size_t index);
const char *ade_specs_unknowable_why(size_t index);

/* Whether the container was recognised at all.
 *
 * False for a file that is no kind of disk image — an executable, a document,
 * anything. Distinct from having no volume: a DMS archive or an IPF is
 * recognised and holds no volume ADE can mount, and is worth opening to say
 * so. An unrecognised file is worth *declining*, which is what a front end
 * should do with one rather than showing a row that explains nothing.
 *
 * This exists because dragging files out of a disk and dropping them back on
 * the window opened three Amiga executables as damaged hard disks (BUG-010). */
bool ade_image_recognised(const AdeImage *image);

/* The shape of a disk to make (F-025). */
typedef enum {
    ADE_DISK_DD = 0,    /* 3.5" double density, 880 KB — the norm  */
    ADE_DISK_HD = 1,    /* 3.5" high density, 1.76 MB              */
    ADE_DISK_DD525 = 2, /* 5.25" double density, 440 KB            */
    ADE_DISK_HARD = 3   /* an unpartitioned hard disk; see megabytes */
} AdeDiskShape;

/* The filesystems ADE will write, for a front end to offer.
 *
 * Six, not eight: DOS and DOS (LNFS) are deferred by D-013 on
 * verifiability, and the forty-odd non-AmigaDOS tags are other people's
 * filesystems. Enumerated here rather than listed in a front end so that two
 * front ends cannot disagree with the engine about which disks exist.
 *
 * `ade_create_type_name` is what ade_create takes ("ffs-intl");
 * `ade_create_type_label` is what a person reads ("FFS, international
 * (DOS)"). Both are static and never freed; empty past the end. */
size_t      ade_create_type_count(void);
const char *ade_create_type_name(size_t index);
const char *ade_create_type_label(size_t index);

/* Make a blank disk at `path` (F-019, F-025).
 *
 * `type_name` is one of ade_create_type_name's; NULL means the default, which
 * is `ffs-intl` because everything since Workbench 2.0 writes the
 * international variant. `volume_name` NULL means ADE's default. `megabytes`
 * is read only for ADE_DISK_HARD.
 *
 * **Never overwrites.** ADE_ALREADY_EXISTS if something is already at `path`:
 * a blank disk is the safest write there is precisely because it makes a new
 * file, and giving that away would be a poor trade. */
AdeResult ade_create(const char *path, const char *type_name, const char *volume_name,
                     AdeDiskShape shape, uint32_t megabytes);

/* One partition of a disk ade_create_partitioned makes (F-038). Strings are
 * UTF-8; a volume name is stored in Latin-1, so one with a character Latin-1
 * lacks is refused. */
typedef struct {
    const char *name;        /* drive name: "DH0"                           */
    uint32_t    megabytes;   /* 0 for the rest of the disk -- the last only */
    const char *type_name;   /* one of ade_create_type_name's; NULL: default */
    const char *volume_name; /* NULL: the drive name                        */
} AdePartitionSpec;

/* Make a partitioned hard disk of `megabytes` at `path`: an RDB with one
 * partition per spec, in order, each formatted with its filesystem and volume
 * name, as `ade create --partition` makes one. The first partition is
 * bootable. No filesystem is written into the RDB (D-024): Kickstart 2.0 and
 * later mount the partitions with the FFS in ROM. Space the partitions leave
 * is left unpartitioned. `default_type` NULL means ffs-intl.
 *
 * **Never overwrites:** ADE_ALREADY_EXISTS. A plan that is not a disk --
 * names repeated or illegal, sizes that do not fit, the rest anywhere but
 * last, more than 4096 MB -- is ADE_REFUSED, with the reason in
 * `*out_message` (if not NULL) to free with ade_string_free; nothing is
 * written. */
AdeResult ade_create_partitioned(const char *path, uint32_t megabytes,
                                 const AdePartitionSpec *specs, size_t count,
                                 const char *default_type, char **out_message);
/* As ade_create_partitioned, every partition's filesystem in blocks of
 * `block_size` bytes, one of ade_create_block_size's (C-005): written as the
 * partition's SectorPerBlock, so its cylinders stay the disk's. Another size
 * is ADE_REFUSED. */
AdeResult ade_create_partitioned_blocks(const char *path, uint32_t megabytes,
                                        const AdePartitionSpec *specs, size_t count,
                                        const char *default_type, uint32_t block_size,
                                        char **out_message);
/* The block sizes a partition can be made with, in bytes: 512 first, then
 * 1024, 2048 and 4096. ade_create_block_size is 0 past the last. */
size_t   ade_create_block_size_count(void);
uint32_t ade_create_block_size(size_t index);

/* Write every file on the image into `dir`, creating it if needed (F-024).
 *
 * Names are mapped to what this host can hold: Latin-1 decoded to UTF-8, and
 * anything that cannot be a filename escaped as %XX of its original byte. The
 * mapping lives in the engine so a front end cannot invent its own — get it
 * wrong and a name is lost while appearing to be preserved.
 *
 * **Nothing is ever overwritten.** A target that already exists is skipped and
 * counted, never replaced. Returns the number of files written and sets
 * `*skipped` to how many were not, so a partial recovery is visible without
 * parsing anything. A run over a damaged disk does not stop at the first bad
 * file: one that did would recover nothing.
 *
 * Returns ADE_NO_VOLUME if the image holds none, ADE_IO if `dir` cannot be
 * made. `written` and `skipped` may be NULL. */
AdeResult ade_unpack(const AdeImage *image, uint32_t partition, const char *dir,
                     uint64_t *written, uint64_t *skipped);

/* One place a pattern was found. Owner borrows from the AdeSearch it came from
 * and is valid until that is freed. */
typedef struct {
    uint64_t  offset;      /* into the mounted image                        */
    uint64_t  block;       /* the block it falls in                         */
    AdeRegion region;      /* what that part of the disk is                 */
    AdeBytes  owner;       /* the owning path, Latin-1; empty if none       */
    uint32_t  owner_block; /* the owning entry's block, or 0 for none       */
} AdeMatch;

/* Search an image for text or hex (F-021).
 *
 * `pattern` is read as bytes when it is entirely hex digits and separators
 * pairing into whole bytes, and as Latin-1 text otherwise — so `60 1A` and
 * `deadbeef` are hex while `Copylock` is text. Pass `text` to force the text
 * reading of a pattern that looks like hex; `ade_find_was_hex` reports which
 * way it went, and a front end should show that, because the guess is only
 * safe while it is visible.
 *
 * **This one does not return NULL.** Every other opening call in this header
 * answers failure with a null pointer; this answers it with a handle carrying
 * the reason, because the reason is the useful part. A search that could not
 * run and a search that found nothing are different answers and must not look
 * alike: the first means "ask me again", the second means "it is not there" —
 * the distinction the command line draws with exit 2 against exit 1. A null
 * pointer would collapse them together and throw away the message.
 *
 * So always check `ade_find_error` first: non-empty means no search happened.
 *
 * Free with ade_find_free. */
AdeSearch *ade_find_open(const AdeImage *image, const char *pattern, bool text,
                         bool ignore_case);
size_t     ade_find_count(const AdeSearch *search);
/* Copies match `index` into `*out`. ADE_NOT_FOUND past the end. */
AdeResult  ade_find_match(const AdeSearch *search, size_t index, AdeMatch *out);
/* Whether the pattern was read as hex rather than as text. */
bool       ade_find_was_hex(const AdeSearch *search);
/* Why the pattern was refused, or an empty string if it was not. Borrows from
 * the search; valid until it is freed. */
AdeBytes   ade_find_error(const AdeSearch *search);
void       ade_find_free(AdeSearch *search);

/* Read raw bytes of the mounted image, for a hex view of the disk itself.
 *
 * Offsets are in the space `ade_layout_open` maps and `ade_image_size` counts:
 * the image as it mounts, not the file as it sits on disk. For an ADZ that is
 * the decompressed disk and for a flux capture the reconstruction, which is
 * the only space in which a span at offset 1024 means anything.
 *
 * A short read at the end is not an error — the returned buffer holds what
 * there was. Past the end returns an empty buffer, never NULL, so a caller
 * scrolling off the bottom gets nothing rather than a failure.
 *
 * Free with ade_buffer_free. */
AdeBuffer *ade_image_read(const AdeImage *image, uint64_t offset, uint64_t length);

/* Read a file by its entry block. NULL if it is not a readable file. Free with
 * ade_buffer_free. */
AdeBuffer *ade_file_read(const AdeImage *image, uint32_t partition, uint32_t block);
/* Borrowed from the buffer; valid until it is freed. */
AdeBytes   ade_buffer_bytes(const AdeBuffer *buffer);
void       ade_buffer_free(AdeBuffer *buffer);

/* --- Disassembly (F-032) ------------------------------------------------
 *
 * A program's 68000 code as Motorola-syntax text. Only an AmigaDOS executable
 * is listed unless `raw` asks otherwise: 68000 instructions are 2-10 bytes
 * long, so decoding from the wrong byte gives plausible nonsense, and only an
 * executable's hunk header says where the code is. Nothing is ever executed.
 *
 * Every call returns a handle, unless the image is NULL or the file cannot be
 * read; a file that is not code gives a handle with no lines and a reason in
 * ade_disasm_refusal. Free with ade_disasm_free. */
typedef enum {
    ADE_ASM_HEADING = 0, /* a hunk, the boot code          */
    ADE_ASM_LABEL   = 1, /* names the next line's address  */
    ADE_ASM_CODE    = 2, /* an instruction                 */
    ADE_ASM_DATA    = 3, /* bytes shown as data            */
    ADE_ASM_NOTE    = 4  /* a remark about the listing     */
} AdeAsmKind;

/* One line. `text` borrows from the listing. `offset` counts from the start
 * of the file, or of the image for boot code, and is meaningful only when
 * `has_offset` is true. */
typedef struct {
    AdeAsmKind kind;
    bool       has_offset;
    uint64_t   offset;
    uint32_t   length;
    AdeBytes   text;
    /* What the line does, in words, UTF-8; empty when there is nothing to
     * explain. Kept apart from `text` so a view can show or hide it. */
    AdeBytes   comment;
} AdeAsmLine;

typedef struct AdeDisasm AdeDisasm;

AdeDisasm *ade_disasm_open(const AdeImage *image, uint32_t partition, uint32_t block,
                           bool raw);
AdeDisasm *ade_disasm_bootblock(const AdeImage *image);
size_t     ade_disasm_count(const AdeDisasm *listing);
/* ADE_NOT_FOUND past the end. */
AdeResult  ade_disasm_line(const AdeDisasm *listing, size_t index, AdeAsmLine *out);
/* Where control goes from line `index`, for colouring it; ADE_FLOW_NONE past
 * the end. */
typedef enum {
    ADE_FLOW_NONE    = 0, /* on to the next line, or not an instruction */
    ADE_FLOW_CALL    = 1, /* bsr, jsr                                   */
    ADE_FLOW_RETURN  = 2, /* rts, rte, rtr                              */
    ADE_FLOW_JUMP    = 3, /* bra, jmp                                   */
    ADE_FLOW_BRANCH  = 4, /* a conditional branch, dbcc                 */
    ADE_FLOW_TRAP    = 5, /* trap, trapv, illegal                       */
    ADE_FLOW_LIBRARY = 6  /* a call through a proved library base       */
} AdeAsmFlow;
AdeAsmFlow ade_disasm_line_flow(const AdeDisasm *listing, size_t index);
/* The offsets line `index` refers to, as lines carry them: up to `capacity`
 * written to `out`; returns how many there are. */
size_t     ade_disasm_line_targets(const AdeDisasm *listing, size_t index, uint64_t *out,
                                   size_t capacity);
/* The offset of the place `name` names — a label, `h1_0042`, a symbol or the
 * user's name. ADE_NOT_FOUND for a name the listing does not know. */
AdeResult  ade_disasm_locate(const AdeDisasm *listing, AdeBytes name, uint64_t *out_offset);
/* Why there is no listing, UTF-8, borrowed; empty when there is one. */
AdeBytes   ade_disasm_refusal(const AdeDisasm *listing);
void       ade_disasm_free(AdeDisasm *listing);

/* The views beside the listing (D-021), found by following the code from
 * where it starts. Each comes back as a listing handle whose lines are the
 * view's text, none standing for bytes; read and free it as above. A library
 * call is named only where the code proves which library's base it calls
 * through. ADE_ASM_SOURCE assembles back to the program's own bytes, and is
 * for executables only: the boot code refuses it. */
typedef enum {
    ADE_ASM_FUNCTIONS      = 0, /* each function: size, callers, calls      */
    ADE_ASM_REFERENCES     = 1, /* each place referred to, and from where   */
    ADE_ASM_CALL_GRAPH     = 2, /* who calls whom, as an indented tree      */
    ADE_ASM_CALL_GRAPH_DOT = 3, /* the same, for Graphviz                   */
    ADE_ASM_SOURCE         = 4, /* source that assembles back to the bytes  */
    ADE_ASM_STRINGS        = 5, /* strings outside the code, and their users */
    ADE_ASM_VARIABLES      = 6  /* what the code reads and writes by name   */
} AdeAsmView;

AdeDisasm *ade_disasm_view(const AdeImage *image, uint32_t partition, uint32_t block,
                           AdeAsmView view);
AdeDisasm *ade_disasm_bootblock_view(const AdeImage *image, AdeAsmView view);

/* A program as runs of bytes by what they are, for a bar beside its listing:
 * code a walk reached, code none reached, strings, other data, and zeroed
 * memory. `offset` is the offset a listing line carries for the run's first
 * byte, meaningful when `has_offset`; zeroed memory has none. A file that is
 * not an executable gives a handle with no runs and a reason. */
typedef enum {
    ADE_SEG_REACHED   = 0, /* instructions a walk reached        */
    ADE_SEG_UNREACHED = 1, /* a code hunk's bytes none reached    */
    ADE_SEG_TEXT      = 2, /* a string                            */
    ADE_SEG_DATA      = 3, /* a data hunk's other bytes           */
    ADE_SEG_BSS       = 4  /* zeroed memory                       */
} AdeSegmentClass;

typedef struct {
    uint32_t        hunk;
    uint32_t        start;
    uint32_t        length;
    AdeSegmentClass class_;
    bool            has_offset;
    uint64_t        offset;
} AdeSegment;

typedef struct AdeSegments AdeSegments;

AdeSegments *ade_disasm_segments(const AdeImage *image, uint32_t partition, uint32_t block);
AdeSegments *ade_disasm_bootblock_segments(const AdeImage *image);
size_t       ade_segments_count(const AdeSegments *segments);
/* ADE_NOT_FOUND past the end. */
AdeResult    ade_segments_get(const AdeSegments *segments, size_t index, AdeSegment *out);
/* Why there are no runs, UTF-8, borrowed; empty when there are. */
AdeBytes     ade_segments_refusal(const AdeSegments *segments);
void         ade_segments_free(AdeSegments *segments);

/* --- Drawn graphs (F-036) ----------------------------------------------
 *
 * A function's control flow — its basic blocks, and the branches, jumps and
 * fall-throughs between them — or the program's call graph, laid out by the
 * engine in layers to draw: a front end scales `layer` and `order` to
 * pixels. Of the file at `block`, or of the boot code for block 0; for a
 * flow graph, of the function the listing line at `offset` is in. A handle
 * with no nodes and a reason for what is not code. Free with
 * ade_graph_free. */
typedef enum {
    ADE_NODE_BLOCK    = 0, /* a basic block                         */
    ADE_NODE_ENTRY    = 1, /* the block a function starts with      */
    ADE_NODE_EXIT     = 2, /* a block that returns or jumps out     */
    ADE_NODE_FUNCTION = 3, /* a function, in a call graph           */
    ADE_NODE_LIBRARY  = 4  /* a library function a call reaches     */
} AdeGraphNodeKind;

typedef enum {
    ADE_EDGE_TAKEN     = 0, /* a conditional branch taken          */
    ADE_EDGE_NOT_TAKEN = 1, /* a conditional branch not taken      */
    ADE_EDGE_JUMP      = 2, /* bra, jmp                            */
    ADE_EDGE_NEXT      = 3, /* falling through into the next block */
    ADE_EDGE_CALL      = 4  /* a call, in a call graph             */
} AdeGraphEdgeKind;

/* `label` borrows from the graph. `offset` and `end` are as listing lines
 * carry offsets, meaningful when `has_offset`. */
typedef struct {
    bool     has_offset;
    uint64_t offset;
    uint64_t end;
    uint32_t kind;  /* AdeGraphNodeKind */
    uint32_t layer;
    uint32_t order;
    AdeBytes label;
} AdeGraphNode;

typedef struct {
    uint32_t from;
    uint32_t to;
    uint32_t kind;  /* AdeGraphEdgeKind */
    bool     back;  /* closes a loop: goes back up the drawing */
} AdeGraphEdge;

typedef struct AdeGraph AdeGraph;

AdeGraph *ade_disasm_flow_graph(const AdeImage *image, uint32_t partition, uint32_t block,
                                uint64_t offset);
AdeGraph *ade_disasm_call_graph(const AdeImage *image, uint32_t partition, uint32_t block);
size_t    ade_graph_node_count(const AdeGraph *graph);
AdeResult ade_graph_node(const AdeGraph *graph, size_t index, AdeGraphNode *out);
size_t    ade_graph_edge_count(const AdeGraph *graph);
AdeResult ade_graph_edge(const AdeGraph *graph, size_t index, AdeGraphEdge *out);
AdeBytes  ade_graph_refusal(const AdeGraph *graph);
void      ade_graph_free(AdeGraph *graph);

/* --- Names and comments (D-022) -----------------------------------------
 *
 * The user's own names for places in a program, and comments on its lines,
 * kept per user in a projects folder ($ADE_PROJECTS, or
 * ~/.local/share/ade/projects) and matched by the program's bytes, so the
 * same program on any disk has them. Never written into the image. The
 * listing, the views and the exported source show them.
 *
 * The place is the one the listing line at `offset` stands for, in the file
 * at `block` — or in the boot code, for block 0. An empty name or comment
 * clears it. ADE_REFUSED with the reason in *out_message (freed with
 * ade_string_free) for a name the rules refuse: a register, ADE's own label
 * form, another place's name; ADE_NOT_FOUND for a line that stands for no
 * place in the program. */
AdeResult ade_project_set_name(const AdeImage *image, uint32_t partition, uint32_t block,
                               uint64_t offset, AdeBytes name, char **out_message);
AdeResult ade_project_set_comment(const AdeImage *image, uint32_t partition, uint32_t block,
                                  uint64_t offset, AdeBytes comment, char **out_message);

/* --- Decoded files (F-033) ----------------------------------------------
 *
 * What a file says, in words: labelled fields in groups, and a picture when
 * the file holds one. Intuition's Preferences (devs/system-configuration) so
 * far. A file ADE does not recognise gives a handle with no fields and a
 * reason in ade_decoded_refusal. Free with ade_decoded_free. */
typedef struct {
    AdeBytes group;  /* UTF-8, borrowed: "Screen", "Printer" */
    AdeBytes label;  /* UTF-8, borrowed */
    AdeBytes value;  /* UTF-8, borrowed: the setting in words */
    int32_t  colour; /* 0xRRGGBB for a colour setting, or -1 */
} AdeDecodedField;

typedef struct AdeDecoded AdeDecoded;

/* NULL if the image is NULL or the file cannot be read. */
AdeDecoded *ade_decoded_open(const AdeImage *image, uint32_t partition, uint32_t block);
/* What the file is, UTF-8, borrowed; empty when it was not decoded. */
AdeBytes    ade_decoded_title(const AdeDecoded *decoded);
/* Why it was not decoded, UTF-8, borrowed; empty when it was. */
AdeBytes    ade_decoded_refusal(const AdeDecoded *decoded);
size_t      ade_decoded_count(const AdeDecoded *decoded);
/* ADE_NOT_FOUND past the end. */
AdeResult   ade_decoded_field(const AdeDecoded *decoded, size_t index, AdeDecodedField *out);
/* width * height 0xAARRGGBB pixels, borrowed; NULL with both sizes 0 for none. */
const uint32_t *ade_decoded_picture(const AdeDecoded *decoded, uint32_t *width,
                                    uint32_t *height);
AdeBytes    ade_decoded_picture_caption(const AdeDecoded *decoded);
/* The shape of a pixel as the Amiga showed it, width to height: 1x1 square,
 * 1x2 twice as tall (a Workbench icon on a high-resolution screen), 2x1 twice
 * as wide (a low-resolution interlaced picture). Draw it this way, or an icon
 * looks flattened. ADE_NOT_FOUND, both 0, when there is no picture. */
AdeResult   ade_decoded_picture_pixel_shape(const AdeDecoded *decoded, uint32_t *width,
                                            uint32_t *height);
/* What can be played of the file: one sound for an IFF 8SVX sound — its first
 * octave, first channel — and one for each instrument of a ProTracker module,
 * as ProTracker plays C-2 on a PAL Amiga; none for most files, nor for a
 * compressed body. */
size_t        ade_decoded_sound_count(const AdeDecoded *decoded);
/* Sound `index`'s signed 8-bit samples, borrowed until the handle is freed,
 * with their rate in samples a second and their count; NULL, both 0, past the
 * end. */
const int8_t *ade_decoded_sound(const AdeDecoded *decoded, size_t index, uint32_t *rate,
                                size_t *count);
/* Its name, UTF-8, borrowed: "The sound", or "Sample 3, bass". */
AdeBytes      ade_decoded_sound_name(const AdeDecoded *decoded, size_t index);
/* A ProTracker module's bytes, borrowed, for ade_song_open, and in *seconds
 * (if not NULL) how long its song plays; empty, and -1, for any other file. */
AdeBytes      ade_decoded_song(const AdeDecoded *decoded, double *seconds);

/* A module's song, played as ProTracker plays it on a PAL Amiga (F-033):
 * notes, instruments and effects, channels 1 and 4 left and 2 and 3 right,
 * through the Amiga 500's filters. It ends where the module's playing time
 * does — at the end of its order list, or at a row it has played before. */
typedef struct AdeSong AdeSong;
/* Start playing the module in `bytes` at `rate` frames a second. NULL if it
 * is not a module, its song has no positions, or `rate` is 0. Free with
 * ade_song_free. */
AdeSong      *ade_song_open(const uint8_t *bytes, size_t len, uint32_t rate);
/* Render up to `frames` frames of 16-bit stereo, left then right, into
 * `out`, which has room for 2 * frames values; how many were rendered,
 * fewer than asked only at the song's end. */
size_t        ade_song_render(AdeSong *song, int16_t *out, size_t frames);
/* Frames rendered so far. */
uint64_t      ade_song_frames_played(const AdeSong *song);
/* Move on `frames` frames unheard, as if they had been rendered — every note,
 * effect and sample where it would be — so a song can start part-way: a song's
 * state is built tick by tick from its start. How many were passed, fewer only
 * at the song's end. */
uint64_t      ade_song_skip(AdeSong *song, uint64_t frames);
void          ade_song_free(AdeSong *song);
void        ade_decoded_free(AdeDecoded *decoded);

/* --- Writing into a disk (D-018) -----------------------------------------
 *
 * Edits change the open image **in memory** and nothing else. Nothing reaches
 * a file until ade_image_save_as, which never writes over the file the image
 * was opened from, nor over any existing file this handle did not save. A
 * save is atomic: a temporary file beside the destination, then a rename.
 *
 * An image past 16 MB is not held: it is read from its file, and what the
 * handle keeps in memory is the blocks its edits wrote. Its file must then
 * stay as it is while the handle edits it: a save that finds it changed since
 * it was read writes nothing and returns ADE_REFUSED with a message, as
 * ade_image_save_over does.
 *
 * Plain ADF images, unpartitioned hardfiles and partitioned hard disks can be
 * edited. Anything else is ADE_REFUSED with the reason. So is a partitioned
 * disk whose partition table is not sound — a checksum that fails, partitions
 * that overlap, run past the disk or into the table's own blocks, or share a
 * name — since an edit could not be trusted to land where it was meant.
 *
 * Every edit takes `partition` as the reading calls do: ADE_WHOLE_IMAGE on a
 * floppy or unpartitioned hardfile, and on a partitioned disk the index from
 * ade_partitions_open of the partition to edit, whose numbering `block`,
 * `parent` and the rest then follow. ADE_WHOLE_IMAGE on a partitioned disk,
 * or an index on an image without partitions, is ADE_REFUSED. Every write an
 * edit makes lands inside that partition. Undo and redo are the disk's: they
 * take back the last edit, whichever partition it was in.
 *
 * Every edit is checked with ADE's health report before it is kept. If the
 * result has a problem the disk did not already have, the edit is undone and
 * the call returns ADE_INTERNAL — a bug in ADE, not in the disk.
 *
 * An edit **invalidates every pointer borrowed from the image**: its volume
 * name, container string and the like are rebuilt from the edited disk.
 * Listings, buffers and layouts already taken are the caller's own and stay
 * valid, but describe the disk as it was.
 *
 * `out_message` may be NULL. When it is not and the call fails, it receives a
 * NUL-terminated UTF-8 reason to free with ade_string_free. It is left alone
 * on success. */

/* Make an empty directory, or add a file holding `data`, in the directory at
 * `parent` — ade_image_root_block for the top level, or an entry's block.
 * `name` is Latin-1, 1–30 bytes, without ':' or '/'. On success `*out_block`
 * (if not NULL) is the new entry's block.
 *
 * ADE_ALREADY_EXISTS when the name is taken (compared as AmigaDOS compares
 * names), ADE_NOT_FOUND when `parent` is not a directory, ADE_REFUSED for
 * everything else ADE will not do — a full disk, a damaged directory, a
 * bitmap it cannot trust. */
AdeResult ade_edit_mkdir(AdeImage *image, uint32_t partition, uint32_t parent,
                         AdeBytes name, uint32_t *out_block, char **out_message);
AdeResult ade_edit_add_file(AdeImage *image, uint32_t partition, uint32_t parent,
                            AdeBytes name, AdeBytes data, uint32_t *out_block,
                            char **out_message);
/* Make a hard link called `name` in the directory at `parent`, to the file or
 * directory at `object`, as AmigaDOS's MakeLink HARD makes one: at the head of
 * the object's chain of links. `name` and `out_block` as for ade_edit_mkdir.
 *
 * ADE_REFUSED for a link to a link (name what it links to), to the volume, or
 * to a directory from inside itself or below it, which would make the tree a
 * loop. ADE_ALREADY_EXISTS when the name is taken.
 *
 * Deleting with ade_edit_delete then follows AmigaDOS: a link is unhooked from
 * its chain; a file or directory that links name gives its place, name and
 * directory to the newest link, keeping its own header block. */
AdeResult ade_edit_link(AdeImage *image, uint32_t partition, uint32_t object,
                        uint32_t parent, AdeBytes name, uint32_t *out_block,
                        char **out_message);

/* Delete the entry at `block`: a file, a soft link or an empty directory; with
 * `all`, a directory and everything in it, as one undo step. Its blocks are
 * freed and left as they were, as AmigaDOS leaves them, so a carve can still
 * find the file. A block another file shares stays allocated.
 *
 * ADE_REFUSED for the root, a directory with entries when `all` is false, or
 * anything a hard link is part of (ADE does not rewrite link chains yet). */
AdeResult ade_edit_delete(AdeImage *image, uint32_t partition, uint32_t block, bool all,
                          char **out_message);
/* Put back the deleted file or directory whose header is at `block`, as
 * ade_image_carve lists them (F-012): back into its directory, its blocks
 * marked used again, its cache record rebuilt. One undo step.
 *
 * ADE_REFUSED, with the reason, when a block it needs is in use again, its
 * directory is deleted too (put that back first), an OFS file's data blocks
 * no longer all name it, a hard link is part of it, or it is not deleted.
 * ADE_ALREADY_EXISTS when its name has been taken in that directory. An FFS
 * file is put back, but nothing confirms its contents: the carve's evidence
 * says so. */
AdeResult ade_edit_undelete(AdeImage *image, uint32_t partition, uint32_t block,
                            char **out_message);
/* Rename the entry at `block`, in the directory it is in. `name` as for
 * ade_edit_mkdir. ADE_ALREADY_EXISTS when another entry has the name; a change
 * of case alone is allowed. ADE_REFUSED for the root. */
AdeResult ade_edit_rename(AdeImage *image, uint32_t partition, uint32_t block,
                          AdeBytes name, char **out_message);
/* Move the entry at `block` into the directory at `to`, keeping its name.
 * ADE_REFUSED for the root, a folder moved inside itself, or one already
 * there; ADE_ALREADY_EXISTS when the destination has the name. */
AdeResult ade_edit_move(AdeImage *image, uint32_t partition, uint32_t block, uint32_t to,
                        char **out_message);
/* Quick-format in place, one undo step: a new bootblock, rootblock and bitmap
 * of the same size and filesystem, named `name` (Latin-1; empty keeps the old
 * name). Every other block is left, free, for a carve to find. Allowed on a
 * disk too damaged for any other edit. */
AdeResult ade_edit_format(AdeImage *image, uint32_t partition, AdeBytes name,
                          char **out_message);
/* As ade_edit_format, as another filesystem: `type_name` is one of
 * ade_create_type_name's, or NULL to keep the one it has (ADE_NOT_FOUND for a
 * name ADE will not write). On a partitioned disk the partition's table entry
 * changes with its bootblock, so the two agree. */
AdeResult ade_edit_format_as(AdeImage *image, uint32_t partition, AdeBytes name,
                             const char *type_name, char **out_message);

/* --- Editing a partition table (F-038, D-024) -----------------------------
 *
 * Edits to a partitioned disk's table, buffered and undoable like every edit
 * above and saved the same way. Each changes only the blocks it is about, so
 * a filesystem stored in the table and a drive's own values survive, and is
 * kept only if the table still passes the checks an edit session opens with;
 * otherwise ADE_INTERNAL. `partition` is an index from ade_partitions_open,
 * and an edit can change which partition an index means: open the table
 * again after one. Free data allowed in a partition must be allowed again
 * after one (ade_edit_allow_overwriting_free_data). ADE_REFUSED, with the
 * reason, for a disk with no table, a partition that is not there, or a
 * name, size or priority that cannot be. */

/* Add a partition in the first unused cylinders that hold `spec->megabytes`
 * (0: the largest unused run), formatted with its filesystem and volume
 * name; not bootable. `*out_index` (if not NULL) is its index. */
AdeResult ade_partition_add(AdeImage *image, const AdePartitionSpec *spec,
                            uint32_t *out_index, char **out_message);
/* As ade_partition_add, its filesystem in blocks of `block_size` bytes, one
 * of ade_create_block_size's. */
AdeResult ade_partition_add_blocks(AdeImage *image, const AdePartitionSpec *spec,
                                   uint32_t block_size, uint32_t *out_index,
                                   char **out_message);
/* Add a partition called `name` holding the volume in the image file at
 * `path` -- a hardfile, an HDZ or a floppy image -- byte for byte, in the
 * first unused cylinders it fits; not bootable. Refused for an image that is
 * not one sound volume. `*out_index` (if not NULL) is its index; `out_report`
 * (if not NULL) gets what to know of it, perhaps "", freed with
 * ade_string_free. */
AdeResult ade_partition_import(AdeImage *image, const char *name, const char *path,
                               uint32_t *out_index, char **out_report, char **out_message);
/* Copy a partition out to `path` as a standalone hardfile, byte for byte, or
 * with `compressed` as an HDZ. The image as it now stands, unsaved edits
 * included; nothing in it changes. Never over an existing file
 * (ADE_ALREADY_EXISTS). Refused where a hardfile could not say what the
 * partition does: blocks not of 512 bytes, reserved blocks not 2.
 * `out_report` (if not NULL) gets what a reader of the hardfile should know,
 * a line each, freed with ade_string_free. */
AdeResult ade_partition_export(const AdeImage *image, uint32_t partition, const char *path,
                               bool compressed, char **out_report, char **out_message);
/* Make a new partitioned disk at `path` whose one partition, the bootable
 * `name`, is this unpartitioned image's volume byte for byte. Otherwise as
 * ade_partition_export. */
AdeResult ade_volume_to_disk(const AdeImage *image, const char *name, const char *path,
                             bool compressed, char **out_report, char **out_message);
/* Grow a partition into the unused cylinders straight after it -- to
 * `megabytes` in all, or 0 for all of them -- and its volume with it: the
 * rootblock moves to the middle of the larger partition, as AmigaDOS
 * expects, and the bitmap grows. Never shrinks; refused for a volume that is
 * not sound, or whose new rootblock would land on a block in use. */
AdeResult ade_partition_grow(AdeImage *image, uint32_t partition, uint32_t megabytes,
                             char **out_message);
/* Delete a partition and its volume; its blocks are left as they were. */
AdeResult ade_partition_delete(AdeImage *image, uint32_t partition, char **out_message);
/* Rename a partition's drive: `name` is UTF-8, "WORK". */
AdeResult ade_partition_rename(AdeImage *image, uint32_t partition, const char *name,
                               char **out_message);
/* Mark a partition bootable at `priority` (-128 to 127), or not bootable. */
AdeResult ade_partition_set_boot(AdeImage *image, uint32_t partition, bool bootable,
                                 int32_t priority, char **out_message);
/* Zero file slack, free blocks, or both, one undo step. `out_report` gets a
 * line per part, and one per file left alone with why; free it with
 * ade_string_free. Wiping free blocks destroys what a carve could recover,
 * and is refused when the bitmap or the tree cannot say which blocks are
 * free. ADE_REFUSED when asked for neither. */
AdeResult ade_edit_wipe(AdeImage *image, uint32_t partition, bool slack, bool free,
                        char **out_report, char **out_message);
/* Repair the bitmap -- every block in use marked used, every bitmap block
 * sealed, the valid flag set -- and move entries filed under the wrong hash
 * slot to the one their name hashes to: one undo step. `out_report` receives a
 * line per thing done or left undone, with why ("nothing to repair" when
 * nothing needed it); free it with ade_string_free. Blocks marked used that
 * nothing reaches stay used unless `free_orphans` is set. ADE_OK even when
 * something is left: that is in the report. */
AdeResult ade_edit_repair(AdeImage *image, uint32_t partition, bool free_orphans,
                          char **out_report, char **out_message);

/* On a volume with no files, how many blocks the bitmap marks free hold data:
 * usually a game its own loader reads (IMP-019). 0 on any other volume, and
 * for NULL. While it is not 0, ade_edit_mkdir, ade_edit_add_file and a wipe
 * of free blocks are ADE_REFUSED until ade_edit_allow_overwriting_free_data
 * says writing over them is meant -- for as long as the handle is open. A
 * front end asks the person first.
 *
 * `partition` is the one the edit is about to go to, as the edit calls take
 * it: ADE_WHOLE_IMAGE for a disk that is its own volume, a partition's index
 * on a partitioned disk. Each partition is asked about, and allowed, on its
 * own: allowing it for one does not allow it for another. ADE_WHOLE_IMAGE on
 * a partitioned disk counts 0 and is ADE_REFUSED to allow; so is a partition
 * that cannot be edited. */
size_t    ade_image_free_blocks_holding_data(AdeImage *image, uint32_t partition);
AdeResult ade_edit_allow_overwriting_free_data(AdeImage *image, uint32_t partition);

/* Group edits a person sees as one action -- a drop of twenty files -- so
 * one undo takes them all back. Groups nest and only the outermost counts; a
 * group in which nothing succeeded leaves nothing to undo; undo and redo close
 * any open group. ade_edit_group_end returns ADE_NOT_FOUND when none is open. */
AdeResult ade_edit_group_begin(AdeImage *image);
AdeResult ade_edit_group_end(AdeImage *image);

/* Whether there are edits no save has captured. */
bool      ade_image_is_modified(const AdeImage *image);

/* Step through the edits. ADE_NOT_FOUND when there is nothing to undo or
 * redo; a new edit discards what could have been redone. */
bool      ade_edit_can_undo(const AdeImage *image);
bool      ade_edit_can_redo(const AdeImage *image);
AdeResult ade_edit_undo(AdeImage *image);
AdeResult ade_edit_redo(AdeImage *image);

/* Save to a new file. ADE_REFUSED for the file the image was opened from;
 * ADE_ALREADY_EXISTS for any other file that exists and this handle did not
 * save; ADE_NOT_FOUND when nothing has been edited. */
AdeResult ade_image_save_as(AdeImage *image, const char *path, char **out_message);
/* Save over the file the last ade_image_save_as made. ADE_REFUSED before any
 * Save As: the first save always names a new file. */
AdeResult ade_image_save(AdeImage *image, char **out_message);
/* Save over the file the image was opened from (D-020). Call only after the
 * person has confirmed it. With keep_backup, the first such save keeps the
 * file as it was on disk beside it as <file>.orig (.orig-2 ... if taken; an
 * existing backup is never overwritten) and returns its path in *out_backup,
 * UTF-8, to free with ade_string_free; NULL when no backup was made. Atomic,
 * as every save is. ADE_REFUSED with a message if the file changed on disk
 * after it was opened; ADE_NOT_FOUND when nothing was edited. */
AdeResult ade_image_save_over(AdeImage *image, bool keep_backup, char **out_backup,
                              char **out_message);
/* Where ade_image_save would write, or NULL before any Save As. UTF-8; free
 * with ade_string_free. */
char     *ade_image_save_destination(const AdeImage *image);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* ADE_H */
