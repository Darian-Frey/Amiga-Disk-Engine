/*
 * A C program that exercises the whole ABI, because a C ABI that has only ever
 * been called from Rust has not been tested at all: the header could disagree
 * with the library and nothing in `cargo test` would notice.
 *
 * Build and run via bridge/tests/run.sh.
 */

#include "../include/ade.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int failures = 0;

static void check(int condition, const char *what) {
    if (condition) {
        printf("  ok    %s\n", what);
    } else {
        printf("  FAIL  %s\n", what);
        failures++;
    }
}

/* Latin-1 bytes are printed as escapes: the point of AdeBytes is that ADE does
 * not claim an encoding, so neither does this. */
static void print_name(AdeBytes name) {
    for (size_t i = 0; i < name.len; i++) {
        unsigned char c = name.data[i];
        if (c >= 0x20 && c < 0x7F) putchar(c); else printf("\\x%02x", c);
    }
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: %s <image.adf>\n", argv[0]);
        return 2;
    }

    printf("ade_version: %s\n", ade_version());
    check(ade_version() != NULL, "version is not null");

    /* Null and error handling first: a C caller meets these before anything. */
    AdeResult err = ADE_INTERNAL;
    check(ade_image_open(NULL, NULL, &err) == NULL, "opening NULL returns NULL");
    check(err == ADE_NULL_ARGUMENT, "and reports a null argument");

    err = ADE_INTERNAL;
    check(ade_image_open("/nonexistent/nope.adf", NULL, &err) == NULL, "missing file returns NULL");
    check(err == ADE_IO, "and reports IO");

    /* Every accessor must tolerate NULL rather than crash. */
    check(ade_image_container(NULL) == NULL, "container(NULL) is NULL");
    check(ade_image_size(NULL) == 0, "size(NULL) is 0");
    check(ade_image_has_volume(NULL) == false, "has_volume(NULL) is false");
    check(ade_image_volume_name(NULL).len == 0, "volume_name(NULL) is empty");
    check(ade_dir_open(NULL, ADE_WHOLE_IMAGE, 880) == NULL, "dir_open(NULL) is NULL");
    check(ade_listing_count(NULL) == 0, "listing_count(NULL) is 0");
    check(ade_file_read(NULL, ADE_WHOLE_IMAGE, 880) == NULL, "file_read(NULL) is NULL");
    ade_image_free(NULL);      /* must not crash */
    ade_listing_free(NULL);
    ade_buffer_free(NULL);
    check(1, "freeing NULL is harmless");

    /* Now the real image. */
    err = ADE_INTERNAL;
    AdeImage *image = ade_image_open(argv[1], NULL, &err);
    check(image != NULL, "opened the image");
    check(err == ADE_OK, "and reported success");
    if (!image) return 1;

    printf("container: %s\n", ade_image_container(image));
    printf("size:      %llu\n", (unsigned long long)ade_image_size(image));
    check(ade_image_size(image) > 0, "size is non-zero");

    // The partition table, where there is one. A floppy has none, and null
    // here is the answer rather than a failure.
    AdePartitions *table = ade_partitions_open(image);
    if (table) {
        size_t n = ade_partitions_count(table);
        printf("partitions: %zu\n", n);
        for (size_t i = 0; i < n; i++) {
            AdePartition p;
            if (ade_partitions_entry(table, i, &p) != ADE_OK) continue;
            printf("  ");
            print_name(p.name);
            printf("  %u blocks of %u, root %u, %s\n", p.blocks, p.block_size,
                   p.root_block, p.mounts ? "mounts" : "no AmigaDOS volume");
            if (p.mounts) {
                AdeListing *inner = ade_dir_open(image, (uint32_t)i, p.root_block);
                check(inner != NULL, "a partition lists");
                ade_listing_free(inner);
            }
        }
        ade_partitions_free(table);
    } else {
        printf("partitions: none (not a device)\n");
    }
    check(ade_partitions_count(NULL) == 0, "partitions_count(NULL) is 0");
    ade_partitions_free(NULL);


    /* Files nothing points at (F-030), from C. Before the volume check on
       purpose: carving never asks for a mounted volume, and a disk that does
       not mount is the case it exists for. Behind the gate this never ran on
       one. */
    {
        AdeCarve *carve = ade_carve_open(image);
        check(carve != NULL, "carving opens on any image");
        size_t n = ade_carve_count(carve);
        printf("orphaned headers: %zu\n", n);
        for (size_t i = 0; i < n && i < 8; i++) {
            AdeBytes name = ade_carve_name(carve, i);
            AdeEvidence how = ade_carve_evidence(carve, i);
            printf("  block %-6u %-12s %8u of %-8u %.*s\n",
                   ade_carve_block(carve, i),
                   how == ADE_EVIDENCE_SELF_EVIDENT ? "self-evident"
                       : how == ADE_EVIDENCE_PARTIAL ? "partial" : "header only",
                   ade_carve_confirmed(carve, i), ade_carve_size(carve, i),
                   (int)name.len, (const char *)name.data);
        }
        check(ade_carve_name(carve, n).len == 0, "past the end is empty, not wrong");
        check(ade_carve_evidence(carve, n) == ADE_EVIDENCE_HEADER,
              "and unknown grades as header-only, never as self-evident");
        ade_carve_free(carve);
    }

    // A device holds no volume of its own — every volume is inside a
    // partition — so this check comes *after* the partition table, not before.
    // Bailing here first meant a hard disk was never exercised at all.
    if (!ade_image_has_volume(image)) {
        printf("no volume of its own (a device keeps its volumes in partitions)\n");
        ade_image_free(image);
        return failures ? 1 : 0;
    }

    AdeBytes vol = ade_image_volume_name(image);
    printf("volume:    \""); print_name(vol); printf("\"\n");
    check(vol.len > 0, "volume name is not empty");

    uint32_t root = ade_image_root_block(image);
    check(root > 0, "root block is not zero");
    printf("findings:  %zu\n", ade_image_finding_count(image));

    AdeListing *listing = ade_dir_open(image, ADE_WHOLE_IMAGE, root);
    check(listing != NULL, "listed the root directory");
    if (listing) {
        size_t n = ade_listing_count(listing);
        printf("entries:   %zu\n", n);
        check(n > 0, "root has entries");

        AdeEntry entry;
        check(ade_listing_entry(listing, n, &entry) == ADE_NOT_FOUND, "past the end is NOT_FOUND");
        check(ade_listing_entry(listing, 0, NULL) == ADE_NULL_ARGUMENT, "NULL out is rejected");

        uint32_t file_block = 0;
        for (size_t i = 0; i < n && i < 8; i++) {
            if (ade_listing_entry(listing, i, &entry) != ADE_OK) continue;
            printf("  %-10s %8u  ",
                   entry.kind == ADE_ENTRY_DIRECTORY ? "<dir>" : "file",
                   entry.size);
            print_name(entry.name);
            printf("\n");
            if (entry.kind == ADE_ENTRY_FILE && entry.size > 0 && !file_block) {
                file_block = entry.block;
            }
        }

        if (file_block) {
            AdeBuffer *buf = ade_file_read(image, ADE_WHOLE_IMAGE, file_block);
            check(buf != NULL, "read a file");
            if (buf) {
                AdeBytes bytes = ade_buffer_bytes(buf);
                printf("read %zu bytes from block %u\n", bytes.len, file_block);
                check(bytes.len > 0, "file has contents");
                check(bytes.data != NULL, "and a valid pointer");
                ade_buffer_free(buf);
            }

            /* Disassembly (F-032): the fixture's files are not programs, so
               the answer is a reason, and a listing only when asked for. */
            AdeDisasm *refused = ade_disasm_open(image, ADE_WHOLE_IMAGE, file_block, false);
            AdeBytes why = ade_disasm_refusal(refused);
            check(refused && ade_disasm_count(refused) == 0 && why.len > 0,
                  "a file that is not a program says why");
            ade_disasm_free(refused);
            AdeDisasm *guess = ade_disasm_open(image, ADE_WHOLE_IMAGE, file_block, true);
            AdeAsmLine line;
            check(guess && ade_disasm_count(guess) > 0 &&
                      ade_disasm_line(guess, 0, &line) == ADE_OK &&
                      line.kind == ADE_ASM_NOTE && line.text.len > 0,
                  "and decodes as a guess when asked, saying so first");
            check(ade_disasm_line(guess, ade_disasm_count(guess), &line) == ADE_NOT_FOUND,
                  "past the end is NOT_FOUND");
            ade_disasm_free(guess);
            check(ade_file_kind(image, ADE_WHOLE_IMAGE, file_block) == ADE_FILE_TEXT,
                  "a text file's kind is text");
            {
                char words[32];
                check(ade_file_identify(image, ADE_WHOLE_IMAGE, file_block, words, sizeof words) ==
                              ADE_FILE_TEXT &&
                          strcmp(words, "text") == 0,
                      "identified as text, in words");
                check(ADE_FILE_IFF == 19 && ADE_FILE_AMOS == 20,
                      "IFF and AMOS follow data, so older codes stand");
            }
            /* The views beside the listing (D-021) refuse what is not code. */
            AdeDisasm *view = ade_disasm_view(image, ADE_WHOLE_IMAGE, file_block, ADE_ASM_FUNCTIONS);
            check(view && ade_disasm_count(view) == 0 && ade_disasm_refusal(view).len > 0,
                  "a view of a file that is not a program says why");
            ade_disasm_free(view);

            /* Decoded files (F-033): the fixture has no Preferences, so the
               answer is a reason, with no fields and no picture. */
            AdeDecoded *plain = ade_decoded_open(image, ADE_WHOLE_IMAGE, file_block);
            uint32_t w = 1, h = 1;
            AdeDecodedField field;
            check(plain && ade_decoded_count(plain) == 0 &&
                      ade_decoded_refusal(plain).len > 0 &&
                      ade_decoded_title(plain).len == 0 &&
                      ade_decoded_picture(plain, &w, &h) == NULL && w == 0 && h == 0 &&
                      ade_decoded_field(plain, 0, &field) == ADE_NOT_FOUND &&
                      ade_decoded_picture_pixel_shape(plain, &w, &h) == ADE_NOT_FOUND,
                  "a file ADE does not decode says why");
            ade_decoded_free(plain);

            /* Deleting and renaming (F-031): the root is not an entry, so both
               are refused before anything is written; NULL is tolerated. */
            AdeBytes newname = {(const uint8_t *)"x", 1};
            check(ade_edit_delete(image, ADE_WHOLE_IMAGE, ade_image_root_block(image), false, NULL) ==
                          ADE_REFUSED &&
                      ade_edit_rename(image, ADE_WHOLE_IMAGE, ade_image_root_block(image), newname, NULL) ==
                          ADE_REFUSED &&
                      ade_edit_delete(NULL, ADE_WHOLE_IMAGE, 0, true, NULL) == ADE_NULL_ARGUMENT,
                  "the root cannot be deleted or renamed");
            /* Hard links: the volume itself cannot be linked to; NULL tolerated. */
            AdeBytes linkname = {(const uint8_t *)"l", 1};
            check(ade_edit_link(image, ADE_WHOLE_IMAGE, ade_image_root_block(image), ade_image_root_block(image),
                                linkname, NULL, NULL) == ADE_REFUSED &&
                      ade_edit_link(NULL, ADE_WHOLE_IMAGE, 0, 0, linkname, NULL, NULL) == ADE_NULL_ARGUMENT,
                  "the volume is not something to link to");
            /* Undelete (F-012): the root was never deleted; NULL tolerated. */
            check(ade_edit_undelete(image, ADE_WHOLE_IMAGE, ade_image_root_block(image), NULL) == ADE_REFUSED &&
                      ade_edit_undelete(NULL, ADE_WHOLE_IMAGE, 0, NULL) == ADE_NULL_ARGUMENT,
                  "the root is not something to undelete");

            /* Repairing (F-034): a report either way, and NULL tolerated. */
            char *report = NULL;
            check(ade_edit_repair(image, ADE_WHOLE_IMAGE, false, &report, NULL) == ADE_OK && report != NULL &&
                      report[0] != '\0' &&
                      ade_edit_repair(NULL, ADE_WHOLE_IMAGE, false, NULL, NULL) == ADE_NULL_ARGUMENT,
                  "a repair says what it did");
            ade_string_free(report);

            /* The rest of the write suite (F-031): NULL is tolerated, and a
               wipe asked for nothing is refused before anything is touched. */
            AdeBytes keep = {(const uint8_t *)"", 0};
            check(ade_edit_move(NULL, ADE_WHOLE_IMAGE, 0, 0, NULL) == ADE_NULL_ARGUMENT &&
                      ade_edit_format(NULL, ADE_WHOLE_IMAGE, keep, NULL) == ADE_NULL_ARGUMENT &&
                      ade_edit_wipe(image, ADE_WHOLE_IMAGE, false, false, NULL, NULL) == ADE_REFUSED,
                  "move, format and wipe check their arguments");
        }
        AdeDisasm *boot = ade_disasm_bootblock(image);
        check(boot != NULL && ade_disasm_count(boot) > 0, "the bootblock lists");
        ade_disasm_free(boot);
        AdeDisasm *boot_source = ade_disasm_bootblock_view(image, ADE_ASM_SOURCE);
        check(boot_source && ade_disasm_refusal(boot_source).len > 0,
              "boot code has no source to rebuild it from");
        ade_disasm_free(boot_source);
        /* Names (D-022), in a projects folder of the test's own: the boot
           code's first byte named, then the name cleared again. */
        char projects[64];
        snprintf(projects, sizeof projects, "/tmp/ade-smoke-projects-%d", (int)getpid());
        setenv("ADE_PROJECTS", projects, 1);
        const AdeBytes boot_name = {(const uint8_t *)"Boot", 4};
        const AdeBytes reg_name = {(const uint8_t *)"d0", 2};
        const AdeBytes none = {(const uint8_t *)"", 0};
        char *why = NULL;
        check(ade_project_set_name(image, ADE_WHOLE_IMAGE, 0, 12, boot_name, &why) == ADE_OK,
              "a place in the boot code takes a name");
        check(ade_project_set_name(image, ADE_WHOLE_IMAGE, 0, 12, reg_name, &why) ==
                      ADE_REFUSED && why != NULL,
              "a register is refused, with the reason");
        ade_string_free(why);
        check(ade_project_set_name(image, ADE_WHOLE_IMAGE, 0, 12, none, NULL) == ADE_OK,
              "and an empty name clears it");
        rmdir(projects);
        /* The visual features: the boot code's listing lines, its graphs,
           the disk's damage, and a file's kind. */
        AdeDisasm *lines = ade_disasm_bootblock(image);
        uint64_t targets[4];
        check(ade_disasm_line_flow(lines, 0) <= ADE_FLOW_LIBRARY &&
                  ade_disasm_line_targets(lines, 0, targets, 4) <= 1000,
              "a listing line has a flow and targets");
        uint64_t somewhere = 0;
        const AdeBytes nowhere = {(const uint8_t *)"nowhere", 7};
        check(ade_disasm_locate(lines, nowhere, &somewhere) == ADE_NOT_FOUND,
              "an unknown name is not found");
        ade_disasm_free(lines);
        AdeGraph *calls = ade_disasm_call_graph(image, ADE_WHOLE_IMAGE, 0);
        AdeGraphNode gnode;
        check(calls && (ade_graph_node_count(calls) == 0 ||
                        ade_graph_node(calls, 0, &gnode) == ADE_OK),
              "the boot code's call graph reads");
        ade_graph_free(calls);
        AdeDamage *damage = ade_image_damage(image, ADE_WHOLE_IMAGE);
        const AdeBlockCounts counts = ade_damage_counts(damage);
        check(damage && counts.used + counts.free == counts.blocks,
              "the disk's counts add up");
        check(ade_damage_name(ADE_DAMAGE_ORPHANED)[0] != '\0', "damage has names");
        ade_damage_free(damage);
        AdeSegments *runs = ade_disasm_bootblock_segments(image);
        AdeSegment run;
        check(runs && (ade_segments_count(runs) == 0 ||
                       ade_segments_get(runs, 0, &run) == ADE_OK),
              "the boot code's runs read");
        ade_segments_free(runs);
        ade_listing_free(listing);
    }

    // The whole volume, flattened. This is what a front end searches, and the
    // reason it is here rather than in the front end: the traversal carries
    // the cycle detection (AV-001).
    AdeListing *walk = ade_walk_open(image, ADE_WHOLE_IMAGE);
    check(walk != NULL, "walked the volume");
    if (walk) {
        size_t n = ade_listing_count(walk);
        printf("walked:    %zu\n", n);
        check(n > 0, "the walk found entries");

        int with_path = 0;
        for (size_t i = 0; i < n; i++) {
            AdeEntry entry;
            if (ade_listing_entry(walk, i, &entry) != ADE_OK) continue;
            if (entry.path.len > 0 && entry.path.data != NULL) with_path++;
            if (i < 8) {
                printf("  ");
                print_name(entry.path);
                printf("\n");
            }
        }
        check((size_t)with_path == n, "every walked entry carries its path");
        ade_listing_free(walk);
    }

    /* The disk map (F-022). Read from C because only a C compiler checks that
       AdeSpan and AdeRegion in the header match what the library writes — a
       struct that disagrees by one field silently mis-colours a hex view. */
    AdeLayout *layout = ade_layout_open(image, ADE_WHOLE_IMAGE);
    if (layout == NULL) {
        printf("no layout\n");
    } else {
        size_t n = ade_layout_count(layout);
        printf("layout: %zu spans\n", n);
        check(n > 1, "a formatted disk is more than one span");

        uint64_t at = 0;
        int gaps = 0, bootblocks = 0;
        for (size_t i = 0; i < n; i++) {
            AdeSpan span;
            if (ade_layout_span(layout, i, &span) != ADE_OK) continue;
            if (span.offset != at) gaps++;
            at += span.length;
            if (span.region == ADE_REGION_BOOTBLOCK) bootblocks++;
            if (i < 6) {
                printf("  %8llu +%-6llu %-10s ",
                       (unsigned long long)span.offset,
                       (unsigned long long)span.blocks,
                       ade_region_name(span.region));
                print_name(span.owner);
                printf("\n");
            }
        }
        check(gaps == 0, "the spans tile the image with no gaps");
        check(bootblocks > 0, "the bootblock is named");
        check(ade_region_name(99)[0] == '\0', "an unknown region is empty, not wrong");
        printf("  legend: %s = %s\n", ade_region_name(ADE_REGION_UNCLAIMED),
               ade_region_describes(ADE_REGION_UNCLAIMED));
        ade_layout_free(layout);
    }

    /* Extract everything (F-024), from C, so the header's out-params are
       checked by a compiler rather than by a Rust caller that shares the
       declarations. */
    if (argc > 2) {
        uint64_t written = 0, skipped = 0;
        AdeResult r = ade_unpack(image, ADE_WHOLE_IMAGE, argv[2], &written, &skipped);
        if (r == ADE_OK) {
            printf("unpacked: %llu written, %llu skipped\n",
                   (unsigned long long)written, (unsigned long long)skipped);
            check(written > 0, "a formatted disk yields files");
            check(skipped == 0, "into an empty folder nothing is skipped");
            /* Again, into the same folder: everything collides and nothing is
               overwritten, which is the whole promise. */
            uint64_t again = 0, collided = 0;
            check(ade_unpack(image, ADE_WHOLE_IMAGE, argv[2], &again, &collided) == ADE_OK,
                  "a second run still succeeds");
            check(again == 0, "and writes nothing");
            check(collided == written, "reporting every one as skipped");
        } else {
            printf("unpack: not a volume (%d)\n", (int)r);
        }
        check(ade_unpack(NULL, ADE_WHOLE_IMAGE, argv[2], NULL, NULL) != ADE_OK,
              "a null image is refused");
        check(ade_unpack(image, ADE_WHOLE_IMAGE, NULL, NULL, NULL) != ADE_OK,
              "a null folder is refused");
    }

    /* Making a disk (F-025), from C. The type list is the engine's, so a front
       end cannot invent a filesystem ADE does not write. */
    {
        size_t types = ade_create_type_count();
        printf("creatable filesystems: %zu\n", types);
        check(types == 6, "six: DOS\\6 and DOS\\7 are deferred by D-013");
        for (size_t i = 0; i < types; i++) {
            printf("  %-9s %s\n", ade_create_type_name(i), ade_create_type_label(i));
        }
        check(ade_create_type_name(types)[0] == '\0', "past the end is empty, not wrong");
    }
    if (argc > 3) {
        AdeResult made = ade_create(argv[3], "ffs-intl", "FromC", ADE_DISK_DD, 0);
        check(made == ADE_OK, "a disk is made");
        check(ade_create(argv[3], "ffs-intl", "FromC", ADE_DISK_DD, 0) == ADE_ALREADY_EXISTS,
              "and never overwritten");
        check(ade_create(argv[3], "ffs-lnfs", NULL, ADE_DISK_DD, 0) != ADE_OK,
              "LNFS is refused");
        AdeImage *fresh = ade_image_open(argv[3], NULL, NULL);
        check(fresh != NULL && ade_image_has_volume(fresh), "and it holds a volume");

        /* A partitioned hard disk (F-038), beside it and removed after. */
        {
            char rdb_path[4096];
            char refused_path[4096];
            snprintf(rdb_path, sizeof rdb_path, "%s.rdb.hdf", argv[3]);
            snprintf(refused_path, sizeof refused_path, "%s.refused.hdf", argv[3]);
            remove(rdb_path);
            remove(refused_path);
            AdePartitionSpec parts[2] = {
                { "DH0", 2, NULL, "Boot" },
                { "DH1", 0, "ofs", NULL },
            };
            char *why_rdb = NULL;
            check(ade_create_partitioned(rdb_path, 4, parts, 2, NULL, &why_rdb) == ADE_OK &&
                      why_rdb == NULL,
                  "a partitioned disk is made");
            AdeImage *device = ade_image_open(rdb_path, NULL, NULL);
            AdePartitions *table = device ? ade_partitions_open(device) : NULL;
            check(table != NULL && ade_partitions_count(table) == 2, "with its two partitions");
            /* Where each sits, and the table's shape: 32 blocks a cylinder,
               the first two the table's own, DH1 of OFS. */
            AdePartitionPlace place;
            AdeTableShape shape;
            check(table != NULL && ade_partitions_place(table, 1, &place) == ADE_OK &&
                      ade_partitions_place(table, 2, &place) == ADE_NOT_FOUND &&
                      ade_partitions_place(table, 1, &place) == ADE_OK &&
                      place.low_cylinder == 130 && place.high_cylinder == 255 &&
                      place.cylinder_blocks == 32 &&
                      place.filesystem.len > 0 &&
                      memcmp(place.filesystem.data, "DOS\\0", 5) == 0,
                  "a partition's place and filesystem");
            check(table != NULL && ade_partitions_shape(table, &shape) == ADE_OK &&
                      shape.cylinder_blocks == 32 && shape.low_cylinder == 2 &&
                      shape.blocks == 4 * 2048,
                  "the table's shape");
            ade_partitions_free(table);
            /* A partition alone: its map, its damage, its lost files, its facts. */
            AdeLayout *alone = device ? ade_layout_open(device, 1) : NULL;
            check(alone != NULL && ade_layout_count(alone) > 1, "a partition is mapped alone");
            ade_layout_free(alone);
            AdeDamage *hurt = device ? ade_image_damage(device, 1) : NULL;
            check(hurt != NULL && ade_damage_counts(hurt).known, "and its damage counted");
            ade_damage_free(hurt);
            AdeCarve *lost = device ? ade_carve_open_partition(device, 1) : NULL;
            check(lost != NULL && ade_carve_count(lost) == 0, "nothing lost from it");
            ade_carve_free(lost);
            AdeSpecs *facts = device ? ade_specs_open_partition(device, 1) : NULL;
            check(facts != NULL && ade_specs_count(facts) > 0, "and what it needs");
            ade_specs_free(facts);
            check(device == NULL || ade_specs_open_partition(device, 7) == NULL,
                  "no partition 7");
            /* What a tree row shows (F-039): how full, how healthy, links. */
            AdeUsage usage = device ? ade_volume_usage(device, 1) : (AdeUsage){0};
            check(usage.known && usage.blocks > 0 && usage.used > 0 && usage.used <= usage.blocks,
                  "a partition's usage from its bitmap");
            AdeSeverityCounts health = device ? ade_severity_counts(device, ADE_WHOLE_IMAGE)
                                              : (AdeSeverityCounts){0};
            check(health.known && health.errors == 0, "the disk's findings, every partition's");
            check(device == NULL || (ade_entry_blocks(device, 7, 1) == 0 &&
                                     ade_link_target(device, 7, 1) == NULL),
                  "nothing in a partition that is not there");
            /* An icon's picture (F-039): none for a block that is no icon;
               a null handle tolerated. */
            uint32_t iw = 7, ih = 7;
            check(device == NULL || ade_icon_image_open(device, 1, 0) == NULL, "no icon there");
            check(ade_icon_image_pixels(NULL, &iw, &ih) == NULL && iw == 0 && ih == 0,
                  "a null icon has no pixels");
            ade_icon_image_shape(NULL, &iw, &ih);
            ade_icon_image_free(NULL);
            /* A listing's comments and a carved file's folder (F-039). */
            check(ade_listing_comment(NULL, 0).len == 0, "a null listing has no comment");
            check(ade_carve_parent(NULL, 0) == 0, "a null carve has no parent");
            /* Its table edited (F-038): every call, as C sees them. */
            const uint8_t fast[] = "Fast";
            AdeBytes fast_name = { fast, sizeof fast - 1 };
            check(ade_partition_rename(device, 1, "WORK", NULL) == ADE_OK &&
                      ade_partition_set_boot(device, 1, true, -3, NULL) == ADE_OK &&
                      ade_edit_format_as(device, 1, fast_name, "ffs", NULL) == ADE_OK &&
                      ade_partition_delete(device, 0, NULL) == ADE_OK,
                  "a partition is renamed, made bootable, reformatted, and another deleted");
            check(ade_create_block_size_count() == 4 && ade_create_block_size(3) == 4096 &&
                      ade_create_block_size(4) == 0,
                  "the block sizes a partition can be made with");
            AdePartitionSpec again = { "DH0", 0, "ofs", "Back" };
            uint32_t added = 99;
            check(ade_partition_add_blocks(device, &again, 2048, &added, NULL) == ADE_OK &&
                      added == 1,
                  "and a partition added in its place");
            check(ade_partition_grow(device, 1, 0, NULL) == ADE_REFUSED,
                  "a partition with nothing unused after it does not grow");
            /* Out to a hardfile and into a disk of its own (F-038). */
            char lone_path[4096];
            char wrapped_path[4096];
            snprintf(lone_path, sizeof lone_path, "%s.lone.hdz", argv[3]);
            snprintf(wrapped_path, sizeof wrapped_path, "%s.wrapped.hdf", argv[3]);
            remove(lone_path);
            remove(wrapped_path);
            char *notes = NULL;
            check(ade_partition_export(device, 0, lone_path, true, &notes, NULL) == ADE_OK &&
                      notes != NULL,
                  "a partition is saved as an HDZ, with what to know of it");
            ade_string_free(notes);
            AdeImage *lone = ade_image_open(lone_path, NULL, NULL);
            check(ade_volume_to_disk(lone, "DH5", wrapped_path, false, NULL, NULL) == ADE_OK,
                  "and its volume made a partitioned disk");
            ade_image_free(lone);
            check(ade_partition_import(device, "DH6", lone_path, NULL, NULL, NULL) == ADE_REFUSED,
                  "a disk with no room for a volume refuses it");
            remove(lone_path);
            remove(wrapped_path);
            check(ade_partition_rename(device, 7, "X", NULL) == ADE_REFUSED &&
                      ade_partition_add(NULL, &again, NULL, NULL) == ADE_NULL_ARGUMENT,
                  "a partition that is not there is refused; NULL is tolerated");
            ade_image_free(device);
            AdePartitionSpec rest_first[2] = {
                { "DH0", 0, NULL, NULL },
                { "DH1", 1, NULL, NULL },
            };
            check(ade_create_partitioned(refused_path, 4, rest_first, 2, NULL, &why_rdb) ==
                          ADE_REFUSED &&
                      why_rdb != NULL,
                  "a plan that is not a disk is refused, with why");
            if (why_rdb) printf("  refused: %s\n", why_rdb);
            ade_string_free(why_rdb);
            check(ade_create_partitioned(NULL, 4, parts, 2, NULL, NULL) == ADE_NULL_ARGUMENT,
                  "create_partitioned(NULL) is refused");
            remove(rdb_path);
            remove(refused_path);
        }

        /* Writing into it (D-018): in memory, then only ever to a new file. */
        uint32_t root = ade_image_root_block(fresh);
        const uint8_t dir_name[] = "FromC";
        AdeBytes dir = { dir_name, sizeof dir_name - 1 };
        uint32_t made_dir = 0;
        char *why = NULL;
        check(ade_edit_mkdir(fresh, ADE_WHOLE_IMAGE, root, dir, &made_dir, &why) == ADE_OK && made_dir != 0,
              "a directory is made");
        ade_string_free(why);
        const uint8_t file_name[] = "f\xfcr";
        const uint8_t contents[] = "written through the C ABI";
        AdeBytes file = { file_name, sizeof file_name - 1 };
        AdeBytes data = { contents, sizeof contents - 1 };
        check(ade_edit_add_file(fresh, ADE_WHOLE_IMAGE, made_dir, file, data, NULL, NULL) == ADE_OK,
              "a file with a Latin-1 name is added inside it");
        check(ade_image_is_modified(fresh), "the image says it is modified");
        check(ade_edit_group_end(fresh) == ADE_NOT_FOUND, "no group to close");
        check(ade_image_free_blocks_holding_data(fresh, ADE_WHOLE_IMAGE) == 0 &&
                  ade_image_free_blocks_holding_data(NULL, ADE_WHOLE_IMAGE) == 0,
              "a disk with files has no free data to protect");
        check(ade_edit_allow_overwriting_free_data(NULL, ADE_WHOLE_IMAGE) == ADE_NULL_ARGUMENT,
              "allow_overwriting_free_data(NULL) is refused");
        check(ade_image_kind(fresh) == ADE_KIND_FILES &&
                  ade_image_kind_summary(fresh) != NULL &&
                  ade_image_kind_explanation(fresh) != NULL,
              "a disk with files says so");
        check(ade_image_kind(NULL) == ADE_KIND_UNREADABLE && ade_image_kind_summary(NULL) == NULL,
              "kind(NULL) is unreadable, with no words");
        check(ade_image_save_over(NULL, true, NULL, NULL) == ADE_NULL_ARGUMENT,
              "save_over(NULL) is refused");
        check(ade_edit_group_begin(fresh) == ADE_OK &&
                  ade_edit_group_end(fresh) == ADE_OK,
              "an empty group opens and closes");
        AdeListing *listing = ade_dir_open(fresh, ADE_WHOLE_IMAGE, made_dir);
        check(listing && ade_listing_count(listing) == 1, "and lists the edit at once");
        ade_listing_free(listing);

        why = NULL;
        check(ade_image_save_as(fresh, argv[3], &why) == ADE_REFUSED && why != NULL,
              "saving over the original is refused, with a reason");
        if (why) printf("        (%s)\n", why);
        ade_string_free(why);

        char saved[4096];
        snprintf(saved, sizeof saved, "%s.edited", argv[3]);
        remove(saved);
        check(ade_image_save_as(fresh, saved, NULL) == ADE_OK, "Save As writes a new file");
        check(!ade_image_is_modified(fresh), "and the image is no longer modified");
        char *where = ade_image_save_destination(fresh);
        check(where && strcmp(where, saved) == 0, "and remembers where it saved");
        ade_string_free(where);
        ade_image_free(fresh);

        AdeImage *reopened = ade_image_open(saved, NULL, NULL);
        check(reopened && ade_image_finding_count(reopened) == 0,
              "the saved disk opens with no findings");
        ade_image_free(reopened);
        remove(saved);
    }

    ade_image_free(image);
    printf("\n%s\n", failures ? "FAILURES" : "all checks passed");
    return failures ? 1 : 0;
}
