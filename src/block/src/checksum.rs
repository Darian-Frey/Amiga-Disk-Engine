//! The two Amiga block checksums.
//!
//! They are **different algorithms at different offsets**, and confusing them
//! produces a silent wrong answer rather than an error — so they are separate
//! functions with separate names, never one function with a flag.
//!
//! | | offset | algorithm |
//! |---|---|---|
//! | Bootblock | 4 | add with carry, then one's complement |
//! | Everything else | 20 | sum, then two's complement negate |
//!
//! "Everything else" is rootblock, directory, file header, file extension, OFS
//! data, bitmap, dircache, and the RDB family. Bitmap *extension* blocks carry
//! no checksum at all.
//!
//! Source: Clévy's ADF FAQ §4.1 and §4.2.3, tabulated in SPEC §Checksums.

use ade_endian::u32_at;

/// Offset of the checksum field in a bootblock.
pub const BOOT_OFFSET: usize = 4;
/// Offset of the checksum field in every other block type.
pub const NORMAL_OFFSET: usize = 20;
/// Offset of the checksum field in a **bitmap** block, which is the exception.
///
/// Bitmap blocks put their checksum at 0 and the map from 4 (ADF FAQ §4.3),
/// where every other block type reserves 0 for its primary type and puts the
/// checksum at 20.
pub const BITMAP_OFFSET: usize = 0;

/// Sum every big-endian long with the checksum field taken as zero, then
/// negate. Used by every block type except the bootblock.
///
/// Returns `None` if `block` is not a whole number of longs.
#[must_use]
pub fn normal(block: &[u8]) -> Option<u32> {
    normal_at(block, NORMAL_OFFSET)
}

/// The normal checksum for a block whose field is not at the usual offset.
///
/// Bitmap blocks are the only such case; see [`BITMAP_OFFSET`].
#[must_use]
pub fn normal_at(block: &[u8], field: usize) -> Option<u32> {
    fold(block, field, u32::wrapping_add).map(u32::wrapping_neg)
}

/// Whether a block satisfies the checksum invariant, wherever its field sits.
///
/// The normal checksum is defined so that **the whole block sums to zero**:
/// the stored value is the negation of everything else. Validation is therefore
/// insensitive to *which* long holds it — checking against offset 20 succeeds
/// on a bitmap block whose checksum is at 0, which is why the mismatch went
/// unnoticed on 317 real disks.
///
/// The offset still matters for *writing*, and for reading the map: a bitmap
/// block's offset 20 is map data covering blocks 130–161, and treating it as a
/// checksum field loses them.
#[must_use]
pub fn sums_to_zero(block: &[u8]) -> bool {
    fold(block, usize::MAX, u32::wrapping_add) == Some(0)
}

/// Add every big-endian long with carry, then take the one's complement.
///
/// Used only by the bootblock, whose extent is two blocks on a floppy and
/// `DosEnvVec->Bootblocks` blocks on a hard disk.
///
/// Returns `None` if `boot` is not a whole number of longs.
#[must_use]
pub fn boot(boot: &[u8]) -> Option<u32> {
    fold(boot, BOOT_OFFSET, |sum, v| {
        let (next, carried) = sum.overflowing_add(v);
        if carried { next.wrapping_add(1) } else { next }
    })
    .map(|sum| !sum)
}

/// Whether a block's stored normal checksum matches its contents.
#[must_use]
pub fn normal_valid(block: &[u8]) -> bool {
    match (normal(block), u32_at(block, NORMAL_OFFSET)) {
        (Some(computed), Ok(stored)) => computed == stored,
        _ => false,
    }
}

/// Whether a bootblock's stored checksum matches its contents.
///
/// A false result is **not** grounds for rejecting an image: only bootable
/// disks need a valid bootblock checksum, and 26% of a 4288-image survey lack
/// one (C-008). It is a health-report observation.
#[must_use]
pub fn boot_valid(bootblock: &[u8]) -> bool {
    match (boot(bootblock), u32_at(bootblock, BOOT_OFFSET)) {
        (Some(computed), Ok(stored)) => computed == stored,
        _ => false,
    }
}

fn fold(buf: &[u8], skip_at: usize, step: impl Fn(u32, u32) -> u32) -> Option<u32> {
    if buf.is_empty() || buf.len() % 4 != 0 {
        return None;
    }
    let mut sum: u32 = 0;
    let mut offset = 0;
    while offset < buf.len() {
        let value = if offset == skip_at {
            0
        } else {
            // Bounds already established by the length check above.
            u32_at(buf, offset).ok()?
        };
        sum = step(sum, value);
        offset = offset.checked_add(4)?;
    }
    Some(sum)
}

/// The CRC32 table for the reflected polynomial `0xEDB88320`, built at compile
/// time.
///
/// A byte at a time rather than a bit at a time. The bitwise form is eight
/// times the work, which is invisible in a release build and very visible in a
/// debug one — where the tests run.
#[allow(
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "const-evaluated: an out-of-range index or a truncating cast here \
              is a compile error, not a runtime one, and `i` is bounded by 256"
)]
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// CRC32 with the reflected polynomial `0xEDB88320`.
///
/// **Not an Amiga checksum.** It lives here because two unrelated parts of ADE
/// need the same algorithm and `ade-block` is the lowest layer both can reach:
/// gzip uses it to verify a decompressed image (`ade-container::inflate`), and
/// TOSEC datfiles use it to identify one (`ade-catalogue`). Implementing it
/// twice is how two copies of a checksum silently diverge.
///
/// It is a content hash, not a cryptographic one, and 32 bits is not many, so
/// a caller identifying content by it must report every match rather than
/// assume one.
///
/// *(The TOSEC Amiga set was cited here as holding 71 such collisions.
/// Re-measured 2026-08-29: it holds none. The 77 groups sharing a CRC32 also
/// share their SHA-1 and MD5 — duplicate content, not collisions. The advice
/// stands; the evidence given for it was wrong.)*
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    crc32_continue(0, data)
}

/// The CRC32 of what `crc` was the CRC32 of, followed by `data` — so a file
/// too large to hold is checksummed a piece at a time. `crc32_continue(0, d)`
/// is `crc32(d)`.
#[must_use]
pub fn crc32_continue(crc: u32, data: &[u8]) -> u32 {
    let mut crc: u32 = !crc;
    // Eight bytes a step ("slicing by eight"): an edit session checksums
    // every byte of a hardfile it reads in place, and a byte a step took
    // 7.6 s over 4,000 MB.
    let mut eights = data.chunks_exact(8);
    for c in &mut eights {
        let Ok(c) = <&[u8; 8]>::try_from(c) else {
            continue;
        };
        let low = u32::from(c[0])
            | (u32::from(c[1]) << 8)
            | (u32::from(c[2]) << 16)
            | (u32::from(c[3]) << 24);
        let x = crc ^ low;
        crc = entry(7, x)
            ^ entry(6, x >> 8)
            ^ entry(5, x >> 16)
            ^ entry(4, x >> 24)
            ^ entry(3, u32::from(c[4]))
            ^ entry(2, u32::from(c[5]))
            ^ entry(1, u32::from(c[6]))
            ^ entry(0, u32::from(c[7]));
    }
    for &byte in eights.remainder() {
        crc = entry(0, crc ^ u32::from(byte)) ^ (crc >> 8);
    }
    !crc
}

/// Entry `index & 0xFF` of slicing table `table`.
#[inline]
fn entry(table: usize, index: u32) -> u32 {
    // Taking the low byte is the algorithm, not a lossy conversion.
    let i = usize::try_from(index & 0xFF).unwrap_or(0);
    CRC32_SLICES
        .get(table)
        .and_then(|t| t.get(i))
        .copied()
        .unwrap_or(0)
}

/// [`CRC32_TABLE`] and the seven tables that take a byte through one to
/// seven more bytes of zeros, for [`crc32_continue`].
#[allow(
    clippy::indexing_slicing,
    reason = "const-evaluated: an out-of-range index is a compile error, and both \
              indices are bounded by their loops"
)]
const CRC32_SLICES: [[u32; 256]; 8] = {
    let mut tables = [[0u32; 256]; 8];
    tables[0] = CRC32_TABLE;
    let mut k = 1;
    while k < 8 {
        let mut i = 0;
        while i < 256 {
            let prev = tables[k - 1][i];
            tables[k][i] = (prev >> 8) ^ CRC32_TABLE[(prev & 0xFF) as usize];
            i += 1;
        }
        k += 1;
    }
    tables
};

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "tests may unwrap, index, and take a low byte"
)]
mod tests {
    use super::*;

    /// A byte at a time, as CRC32 is defined.
    fn crc32_bytewise(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc = CRC32_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8);
        }
        !crc
    }

    #[test]
    fn crc32_eight_bytes_a_step_is_crc32() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "the check value");
        assert_eq!(crc32(b""), 0);
        let data: Vec<u8> = (0..4099u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        for len in [0, 1, 7, 8, 9, 15, 16, 17, 63, 64, 4099] {
            for start in [0, 1, 3, 5, 8] {
                let piece = &data[start..(start + len).min(data.len())];
                assert_eq!(crc32(piece), crc32_bytewise(piece), "{start}+{len}");
            }
        }
        for cut in [0, 1, 7, 8, 1000, 4098, 4099] {
            let (a, b) = data.split_at(cut);
            assert_eq!(crc32_continue(crc32(a), b), crc32(&data), "cut at {cut}");
        }
    }

    #[test]
    fn the_algorithms_differ() {
        let block = [0x11u8; 512];
        assert_ne!(
            normal(&block).unwrap(),
            boot(&block).unwrap(),
            "sum-then-negate must not coincide with add-carry-then-complement"
        );
    }

    #[test]
    fn normal_ignores_the_stored_field() {
        let mut a = [0u8; 512];
        let mut b = [0u8; 512];
        a[NORMAL_OFFSET..NORMAL_OFFSET + 4].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        b[NORMAL_OFFSET..NORMAL_OFFSET + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        assert_eq!(
            normal(&a),
            normal(&b),
            "the field itself must not be summed"
        );
    }

    #[test]
    fn boot_ignores_the_stored_field() {
        let mut a = [0u8; 1024];
        let mut b = [0u8; 1024];
        a[BOOT_OFFSET..BOOT_OFFSET + 4].copy_from_slice(&[0xFF; 4]);
        b[BOOT_OFFSET..BOOT_OFFSET + 4].copy_from_slice(&[0x01; 4]);
        assert_eq!(boot(&a), boot(&b));
    }

    #[test]
    fn a_written_checksum_validates() {
        let mut block = [0u8; 512];
        block[0] = 0x99;
        block[100] = 0x42;
        let ck = normal(&block).unwrap();
        ade_endian::put_u32(&mut block, NORMAL_OFFSET, ck).unwrap();
        assert!(normal_valid(&block));

        let mut bb = [0u8; 1024];
        bb[..4].copy_from_slice(b"DOS\x00");
        let ck = boot(&bb).unwrap();
        ade_endian::put_u32(&mut bb, BOOT_OFFSET, ck).unwrap();
        assert!(boot_valid(&bb));
        assert!(!normal_valid(&bb), "the wrong algorithm must not validate");
    }

    #[test]
    fn the_boot_carry_actually_carries() {
        // Two longs that overflow: without the carry-in the result differs.
        let mut bb = [0u8; 1024];
        bb[8..12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        bb[12..16].copy_from_slice(&[0x00, 0x00, 0x00, 0x02]);
        let with_carry = boot(&bb).unwrap();
        let plain_sum = 0xFFFF_FFFFu32.wrapping_add(2);
        assert_ne!(with_carry, !plain_sum, "carry must be folded back in");
    }

    #[test]
    fn rejects_lengths_that_are_not_whole_longs() {
        assert_eq!(normal(&[0u8; 511]), None);
        assert_eq!(normal(&[]), None);
        assert_eq!(boot(&[0u8; 3]), None);
    }
}
