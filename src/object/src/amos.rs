//! AMOS banks and programs (F-040): what AMOS, the Amiga's games BASIC,
//! saved — its banks of sprites, icons and memory, and its programs.
//!
//! A bank is a tag and what it holds. `AmBk` is a bank of memory: its number
//! (a word), a word of flags, a long whose low 28 bits are its length from
//! the next byte on — an eight-character name (`Music   `, `Pac.Pic.`,
//! `Samples `) and the data — and its top four bits flags of their own. `AmSp`
//! (sprites) and `AmIc` (icons) are images: a count, then each image's width
//! in words, height, depth and hot spot, five words, and its bitplanes, width
//! × 2 × height × depth bytes; then a palette of 32 colours, `$0RGB` words.
//! `AmBs` is a set of banks: a count, and the banks one after another. A
//! program is a sixteen-character version — `AMOS Basic V1.3 ` — a long, the
//! length of its tokenised lines, the lines, and the banks it carries, as a
//! bank set.
//!
//! Each form states its own lengths, and a file is read as AMOS only when
//! they add up to its size exactly: the check is the file's own. Measured on
//! the corpus 2026-11-30: 3,928 files add up to the byte — 2,568 `AmBk`,
//! 846 `AmSp`, 366 `AmIc`, 63 `AmBs` and 85 programs — and 19 do not: ten
//! banks two bytes longer than they say, two that say more than they hold,
//! and seven "sprite banks" of *Flight of the Amazon Queen*, which is not an
//! AMOS game. Those stay data. Nothing here draws a sprite or reads a
//! program's lines.

use ade_endian::{u16_at, u32_at};

use crate::decoded::Field;

/// The tags a bank begins with.
const MEMORY: &[u8; 4] = b"AmBk";
const SPRITES: &[u8; 4] = b"AmSp";
const ICONS: &[u8; 4] = b"AmIc";
const SET: &[u8; 4] = b"AmBs";

/// One image of a sprite or icon bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels: sixteen to a word.
    pub width: u32,
    /// Height in rows.
    pub height: u16,
    /// Bitplanes.
    pub depth: u16,
    /// The hot spot, from the top left.
    pub hot: (u16, u16),
}

/// A bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bank {
    /// `AmBk`: memory, with its number, name and length.
    Memory {
        /// Its number, 1 to 15 in AMOS.
        number: u16,
        /// The name AMOS gives it: `Music`, `Pac.Pic.`, `Samples`.
        name: String,
        /// Bytes of data after the name.
        length: usize,
    },
    /// `AmSp` or `AmIc`: images and their palette.
    Images {
        /// Icons, not sprites.
        icons: bool,
        /// Each image's size.
        images: Vec<Image>,
        /// 32 colours as `$0RGB`.
        palette: Vec<u16>,
    },
}

/// What an AMOS file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Amos {
    /// One bank.
    Bank(Bank),
    /// `AmBs`: banks saved together.
    Set(Vec<Bank>),
    /// A program: its version, the length of its lines, and its banks.
    Program {
        /// "AMOS Basic V1.3", "AMOS Pro101V".
        version: String,
        /// Bytes of tokenised lines.
        code: usize,
        /// The banks it carries.
        banks: Vec<Bank>,
    },
}

/// Why a file that begins as AMOS is not read as AMOS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotAmos(pub String);

impl core::fmt::Display for NotAmos {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether a file begins as an AMOS bank, bank set or program.
#[must_use]
pub fn is_amos(bytes: &[u8]) -> bool {
    [MEMORY, SPRITES, ICONS, SET]
        .iter()
        .any(|t| bytes.starts_with(*t))
        || bytes.starts_with(b"AMOS Basic")
        || bytes.starts_with(b"AMOS Pro")
}

/// Read an AMOS file, requiring its lengths to add up to its size.
pub fn parse(bytes: &[u8]) -> Result<Amos, NotAmos> {
    let whole = |amos: Amos, end: usize| {
        if end == bytes.len() {
            Ok(amos)
        } else {
            Err(NotAmos(format!(
                "its lengths add up to {end} bytes, and the file is {}",
                bytes.len()
            )))
        }
    };
    if bytes.starts_with(b"AMOS") {
        let version: String = bytes
            .get(..16)
            .ok_or_else(|| NotAmos("shorter than a program's header".to_owned()))?
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect::<String>()
            .trim_end()
            .to_owned();
        let code = usize::try_from(u32_at(bytes, 16).map_err(|_| short())?).unwrap_or(usize::MAX);
        let set_at = code
            .checked_add(20)
            .filter(|&at| at <= bytes.len())
            .ok_or_else(|| NotAmos("its lines run past the file's end".to_owned()))?;
        if bytes.get(set_at..) == Some(&[][..]) {
            // No bank set after the lines: a program saved without banks.
            return Ok(Amos::Program {
                version,
                code,
                banks: Vec::new(),
            });
        }
        let (banks, end) = set_at_offset(bytes, set_at)?;
        return whole(
            Amos::Program {
                version,
                code,
                banks,
            },
            end,
        );
    }
    if bytes.starts_with(SET) {
        let (banks, end) = set_at_offset(bytes, 0)?;
        return whole(Amos::Set(banks), end);
    }
    let (bank, end) = bank_at(bytes, 0)?;
    whole(Amos::Bank(bank), end)
}

fn short() -> NotAmos {
    NotAmos("shorter than its header".to_owned())
}

/// A bank set at `at`: its banks, and where it ends.
fn set_at_offset(bytes: &[u8], at: usize) -> Result<(Vec<Bank>, usize), NotAmos> {
    if bytes.get(at..at.saturating_add(4)) != Some(&SET[..]) {
        return Err(NotAmos("no bank set where one should be".to_owned()));
    }
    let count = u16_at(bytes, at.saturating_add(4)).map_err(|_| short())?;
    let mut next = at.saturating_add(6);
    let mut banks = Vec::new();
    for _ in 0..count {
        let (bank, end) = bank_at(bytes, next)?;
        banks.push(bank);
        next = end;
    }
    Ok((banks, next))
}

/// A bank at `at`: what it is, and where it ends.
fn bank_at(bytes: &[u8], at: usize) -> Result<(Bank, usize), NotAmos> {
    let tag = bytes.get(at..at.saturating_add(4)).ok_or_else(short)?;
    let word = |off: usize| u16_at(bytes, at.saturating_add(off)).map_err(|_| short());
    if tag == MEMORY {
        let number = word(4)?;
        let raw = u32_at(bytes, at.saturating_add(8)).map_err(|_| short())?;
        let length = usize::try_from(raw & 0x0FFF_FFFF).unwrap_or(usize::MAX);
        let end = at
            .saturating_add(12)
            .checked_add(length)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| NotAmos("a bank runs past the file's end".to_owned()))?;
        // Padded with spaces, and sometimes with what was in memory after
        // them: read to the first byte that is not plain ASCII.
        let name: String = bytes
            .get(at.saturating_add(12)..at.saturating_add(20))
            .ok_or_else(short)?
            .iter()
            .take_while(|&&b| (0x20..=0x7E).contains(&b))
            .map(|&b| char::from(b))
            .collect::<String>()
            .trim_end()
            .to_owned();
        return Ok((
            Bank::Memory {
                number,
                name,
                length: length.saturating_sub(8),
            },
            end,
        ));
    }
    if tag == SPRITES || tag == ICONS {
        let count = word(4)?;
        let mut next = at.saturating_add(6);
        let mut images = Vec::new();
        for _ in 0..count {
            let w = |off: usize| u16_at(bytes, next.saturating_add(off)).map_err(|_| short());
            let (words, height, depth) = (w(0)?, w(2)?, w(4)?);
            let hot = (w(6)?, w(8)?);
            let planes = usize::from(words)
                .saturating_mul(2)
                .saturating_mul(usize::from(height))
                .saturating_mul(usize::from(depth));
            next = next
                .saturating_add(10)
                .checked_add(planes)
                .filter(|&e| e <= bytes.len())
                .ok_or_else(|| NotAmos("an image runs past the file's end".to_owned()))?;
            images.push(Image {
                width: u32::from(words).saturating_mul(16),
                height,
                depth,
                hot,
            });
        }
        let palette: Vec<u16> = (0..32)
            .map(|i: usize| {
                u16_at(bytes, next.saturating_add(i.saturating_mul(2))).map_err(|_| short())
            })
            .collect::<Result<_, _>>()?;
        return Ok((
            Bank::Images {
                icons: tag == ICONS,
                images,
                palette,
            },
            next.saturating_add(64),
        ));
    }
    Err(NotAmos("a bank of no kind AMOS saves".to_owned()))
}

/// An Amiga colour, `$0RGB`, as `0xRRGGBB`.
fn rgb(c: u16) -> u32 {
    let n = |shift: u16| u32::from((c >> shift) & 0xF) * 0x11;
    (n(8) << 16) | (n(4) << 8) | n(0)
}

impl Bank {
    /// In a few words: "a sprite bank (24 sprites)", "a bank (Music)".
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Memory { name, .. } if name.is_empty() => "a bank".to_owned(),
            Self::Memory { name, .. } => format!("a bank ({name})"),
            Self::Images { icons, images, .. } => {
                let what = if *icons { "icon" } else { "sprite" };
                let n = images.len();
                format!(
                    "a {what} bank ({n} {what}{})",
                    if n == 1 { "" } else { "s" }
                )
            }
        }
    }

    fn fields(&self, group: &'static str, out: &mut Vec<Field>) {
        match self {
            Self::Memory {
                number,
                name,
                length,
            } => {
                out.push(Field::new(group, "Bank", format!("number {number}")));
                out.push(Field::new(group, "Name", name.clone()));
                out.push(Field::new(group, "Size", format!("{length} bytes")));
            }
            Self::Images {
                icons,
                images,
                palette,
            } => {
                let what = if *icons { "Icons" } else { "Sprites" };
                out.push(Field::new(group, what, images.len().to_string()));
                for (i, im) in images.iter().enumerate().take(64) {
                    out.push(Field::new(
                        group,
                        format!(
                            "{} {}",
                            &what[..what.len().saturating_sub(1)],
                            i.saturating_add(1)
                        ),
                        format!(
                            "{} × {}, {} plane{}, hot spot {}, {}",
                            im.width,
                            im.height,
                            im.depth,
                            if im.depth == 1 { "" } else { "s" },
                            im.hot.0,
                            im.hot.1
                        ),
                    ));
                }
                if images.len() > 64 {
                    out.push(Field::new(
                        group,
                        "And",
                        format!("{} more", images.len().saturating_sub(64)),
                    ));
                }
                for (i, &c) in palette.iter().enumerate() {
                    out.push(Field {
                        group: "Palette",
                        label: format!("Colour {i}"),
                        value: format!("${:03x}", c & 0x0FFF),
                        colour: Some(rgb(c)),
                    });
                }
            }
        }
    }
}

impl Amos {
    /// What it is, in a few words: "an AMOS sprite bank (24 sprites)".
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Bank(b) => b.words().replacen("a ", "an AMOS ", 1),
            Self::Set(banks) => format!(
                "an AMOS bank set ({} bank{})",
                banks.len(),
                if banks.len() == 1 { "" } else { "s" }
            ),
            Self::Program { version, .. } => format!("an AMOS program ({version})"),
        }
    }

    /// A title for the Decoded view.
    #[must_use]
    pub fn title(&self) -> String {
        let mut w = self.words();
        if let Some(first) = w.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        w
    }

    /// What it says, in fields.
    #[must_use]
    pub fn fields(&self) -> Vec<Field> {
        let mut out = Vec::new();
        match self {
            Self::Bank(b) => b.fields("Bank", &mut out),
            Self::Set(banks) => {
                out.push(Field::new("Set", "Banks", banks.len().to_string()));
                for b in banks {
                    out.push(Field::new("Set", "Bank", b.words()));
                    b.fields("Set", &mut out);
                }
            }
            Self::Program {
                version,
                code,
                banks,
            } => {
                out.push(Field::new("Program", "Version", version.clone()));
                out.push(Field::new(
                    "Program",
                    "Lines",
                    format!("{code} bytes, tokenised"),
                ));
                out.push(Field::new("Program", "Banks", banks.len().to_string()));
                for b in banks {
                    out.push(Field::new("Program", "Bank", b.words()));
                    b.fields("Program", &mut out);
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::arithmetic_side_effects,
    clippy::trivially_copy_pass_by_ref,
    clippy::panic,
    reason = "tests over banks built by hand rather than with the helpers that read them \
              (C-001's exception)"
)]
mod tests {
    use super::*;

    fn memory(number: u16, name: &[u8; 8], data: &[u8]) -> Vec<u8> {
        let mut b = MEMORY.to_vec();
        b.extend(number.to_be_bytes());
        b.extend(1u16.to_be_bytes());
        b.extend((0x8000_0000u32 | u32::try_from(data.len() + 8).unwrap()).to_be_bytes());
        b.extend(name);
        b.extend(data);
        b
    }

    fn sprites(tag: &[u8; 4], sizes: &[(u16, u16, u16)]) -> Vec<u8> {
        let mut b = tag.to_vec();
        b.extend(u16::try_from(sizes.len()).unwrap().to_be_bytes());
        for &(w, h, d) in sizes {
            for v in [w, h, d, 3, 4] {
                b.extend(v.to_be_bytes());
            }
            b.extend(vec![
                0xAA;
                usize::from(w) * 2 * usize::from(h) * usize::from(d)
            ]);
        }
        for c in 0..32u16 {
            b.extend(((c * 0x111) & 0x0FFF).to_be_bytes());
        }
        b
    }

    #[test]
    fn a_bank_of_memory_is_its_number_name_and_length() {
        let b = memory(3, b"Music   ", &[1, 2, 3, 4]);
        let a = parse(&b).unwrap();
        assert_eq!(
            a,
            Amos::Bank(Bank::Memory {
                number: 3,
                name: "Music".to_owned(),
                length: 4
            })
        );
        assert_eq!(a.words(), "an AMOS bank (Music)");
        // A byte more or less than its length says: not read as AMOS.
        let mut long = b.clone();
        long.push(0);
        assert!(parse(&long).unwrap_err().0.contains("add up"));
        assert!(parse(&b[..b.len() - 1]).is_err());
    }

    #[test]
    fn sprites_and_icons_are_images_and_a_palette() {
        let b = sprites(SPRITES, &[(2, 16, 4), (1, 8, 2)]);
        let a = parse(&b).unwrap();
        assert_eq!(a.words(), "an AMOS sprite bank (2 sprites)");
        let Amos::Bank(Bank::Images {
            images,
            palette,
            icons,
        }) = &a
        else {
            panic!("{a:?}")
        };
        assert!(!icons);
        assert_eq!(
            images[0],
            Image {
                width: 32,
                height: 16,
                depth: 4,
                hot: (3, 4)
            }
        );
        assert_eq!(palette.len(), 32);
        let fields = a.fields();
        assert!(
            fields
                .iter()
                .any(|f| f.value == "32 × 16, 4 planes, hot spot 3, 4")
        );
        assert!(fields.iter().any(|f| f.colour == Some(0x0011_1111)));
        assert_eq!(
            parse(&sprites(ICONS, &[(1, 1, 1)])).unwrap().words(),
            "an AMOS icon bank (1 icon)"
        );
        // An image past the end is not read.
        let mut cut = sprites(SPRITES, &[(2, 16, 4)]);
        cut.truncate(40);
        assert!(parse(&cut).is_err());
    }

    #[test]
    fn a_set_and_a_program_carry_banks() {
        let mut set = SET.to_vec();
        set.extend(2u16.to_be_bytes());
        set.extend(sprites(SPRITES, &[(1, 4, 1)]));
        set.extend(memory(5, b"Samples ", &[0; 10]));
        let a = parse(&set).unwrap();
        assert_eq!(a.words(), "an AMOS bank set (2 banks)");
        let mut prog = b"AMOS Basic V1.3 ".to_vec();
        prog.extend(4u32.to_be_bytes());
        prog.extend([0; 4]);
        prog.extend(&set);
        let p = parse(&prog).unwrap();
        assert_eq!(p.words(), "an AMOS program (AMOS Basic V1.3)");
        assert_eq!(p.title(), "An AMOS program (AMOS Basic V1.3)");
        let Amos::Program { code, banks, .. } = p else {
            panic!()
        };
        assert_eq!((code, banks.len()), (4, 2));
        // Lines past the end: not read.
        let mut bad = b"AMOS Basic V1.3 ".to_vec();
        bad.extend(400u32.to_be_bytes());
        assert!(parse(&bad).is_err());
        assert!(is_amos(&prog) && is_amos(&set) && !is_amos(b"Ambwani"));
    }
}
