//! The Decoded view's engine side (F-033).
//!
//! What a front end asks is "what does this file say, in words". Deciding
//! whether ADE can answer — which format a file is, and how to read it —
//! belongs here rather than in a front end, for the same reason as the
//! Assembly view's (F-032): the GUI and the CLI must give the same answer.
//!
//! Five formats: Intuition's Preferences, Workbench icons, IFF ILBM
//! pictures, bitmap fonts and IFF 8SVX sounds. All are the same shape —
//! labelled fields in groups, colours carried as colours, and a picture: a
//! font's is a specimen, a sound's its waveform.

pub use ade_object::decoded::Field;
use ade_object::icon::{self, Highlight, Icon};
use ade_object::ilbm;
use ade_object::prefs::{self, Pointer};
use ade_object::{
    anim, catalog, datatype, font, ftxt, iffprefs, keymap, printer, smus, svx, tracker,
};

/// What ADE decodes, for a file it does not.
const DECODES: &str = "It decodes Workbench icons; IFF ILBM and ACBM pictures, ANIM \
                       animations, 8SVX sounds, SMUS scores, FTXT text and preferences; \
                       bitmap fonts, keymaps, printer drivers, locale catalogs and datatype \
                       descriptors; ProTracker modules; and Intuition's Preferences \
                       (devs/system-configuration).";

/// A decoded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// What the file is: "Preferences (devs/system-configuration)".
    pub title: String,
    /// What it says, in the order a person would read it.
    pub fields: Vec<Field>,
    /// An image the file holds, if it holds one.
    pub picture: Option<Picture>,
}

/// An image a decoded file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// What it is a picture of.
    pub caption: String,
    /// Pixels across.
    pub width: usize,
    /// Pixels down.
    pub height: usize,
    /// One `0xAARRGGBB` per pixel, row by row; alpha 0 is transparent.
    pub argb: Vec<u32>,
    /// The shape of a pixel as the Amiga showed it, width to height: (1, 1)
    /// square, (1, 2) a high-resolution non-interlaced screen's, twice as
    /// tall as wide, (2, 1) a low-resolution interlaced one's. Drawn square,
    /// a Workbench icon looks flattened.
    pub pixel_shape: (u8, u8),
}

/// A sound a file holds, to be played: signed 8-bit samples, as the Amiga's
/// audio hardware took them, and the rate they are played at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    /// What it is: "The sound", or an instrument's name.
    pub name: String,
    /// Samples a second.
    pub rate: u32,
    /// The samples, first to last.
    pub samples: Vec<i8>,
}

/// The sounds a file holds that can be played — an IFF 8SVX sound's first
/// octave, of its first channel, or each instrument of a ProTracker module
/// — or none. A compressed body is not decoded, so it gives none, as it
/// gives no waveform.
#[must_use]
pub fn sounds(bytes: &[u8]) -> Vec<Sound> {
    if tracker::is_module(bytes) {
        return tracker::parse(bytes).map_or_else(|_| Vec::new(), |m| instruments(bytes, &m));
    }
    if !svx::is_svx(bytes) {
        return Vec::new();
    }
    let Ok(s) = svx::parse(bytes) else {
        return Vec::new();
    };
    if s.rate == 0 || s.samples.is_empty() {
        return Vec::new();
    }
    vec![Sound {
        name: "The sound".to_owned(),
        rate: u32::from(s.rate),
        samples: s.samples,
    }]
}

/// How long a module's song plays, if `bytes` is a module with a song.
#[must_use]
pub fn song_seconds(bytes: &[u8]) -> Option<f64> {
    if !tracker::is_module(bytes) {
        return None;
    }
    let m = tracker::parse(bytes).ok()?;
    (!m.orders.is_empty()).then_some(m.seconds)
}

/// A player for the module in `bytes`, rendering at `rate` frames a second;
/// None if it is not a module with a song, or `rate` is 0.
#[must_use]
pub fn song(bytes: &[u8], rate: u32) -> Option<ade_object::replay::Player> {
    if !tracker::is_module(bytes) {
        return None;
    }
    let m = tracker::parse(bytes).ok()?;
    ade_object::replay::Player::new(bytes, &m, rate)
}

/// A PAL Amiga's audio clock, in ticks a second: a channel plays a sample
/// every `period` ticks.
const PAL_CLOCK: f64 = 7_093_789.2;

/// ProTracker's period for C-2, the note an instrument is tried at.
const C2_PERIOD: f64 = 428.0;

/// A module's instruments, each as ProTracker plays C-2 on a PAL Amiga —
/// 8,287 samples a second, moved by its finetune, eighths of a semitone.
/// One that loops plays to its loop's end, as ProTracker plays it, and then
/// its loop until a second has passed, as a held note would; a loop alone
/// is often a few milliseconds.
/// All of each sample is read from the file, not the part kept for drawing.
fn instruments(bytes: &[u8], m: &tracker::Module) -> Vec<Sound> {
    let mut out = Vec::new();
    for (n, s) in m.used() {
        let end = s.start.saturating_add(s.length).min(bytes.len());
        let Some(data) = bytes.get(s.start.min(end)..end) else {
            continue;
        };
        if data.is_empty() {
            continue;
        }
        let rate_f = PAL_CLOCK / (2.0 * C2_PERIOD) * (f64::from(s.finetune) / 96.0).exp2();
        // 7,822 to 8,713 over every finetune, -8 to 7: nothing is cut.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive rate of a few thousand"
        )]
        let rate = rate_f.round() as u32;
        let mut samples: Vec<i8> = data.iter().map(|&b| i8::from_ne_bytes([b])).collect();
        let (loop_at, loop_len) = s.repeat;
        let held = usize::try_from(rate).unwrap_or(usize::MAX);
        if s.loops() && loop_at.saturating_add(loop_len) <= samples.len() {
            samples.truncate(loop_at.saturating_add(loop_len));
            let part = samples
                .get(loop_at..loop_at.saturating_add(loop_len))
                .unwrap_or(&[])
                .to_vec();
            while samples.len() < held && !part.is_empty() {
                samples.extend_from_slice(&part);
            }
        }
        let name = if s.name.trim().is_empty() {
            format!("Sample {n}")
        } else {
            format!("Sample {n}, {}", s.name.trim())
        };
        out.push(Sound {
            name,
            rate,
            samples,
        });
    }
    out
}

/// Why a file was not decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotDecoded(pub String);

impl core::fmt::Display for NotDecoded {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl core::error::Error for NotDecoded {}

/// Decode a file, given its name and contents.
///
/// # Errors
/// [`NotDecoded`] for a file ADE does not recognise, saying what it does
/// decode — the view shows that rather than nothing.
pub fn file(name: &[u8], bytes: &[u8]) -> Result<Decoded, NotDecoded> {
    // By content, not by name: an icon is an icon whatever it is called, and
    // 180 corpus icons are not called `.info`.
    if icon::is_icon(bytes) {
        return icon::parse(bytes)
            .map(|i| icon_decoded(&i))
            .map_err(|e| NotDecoded(format!("a Workbench icon, but {e}")));
    }
    if let Some(decoded) = iff_form(bytes) {
        return decoded;
    }
    if let Some(decoded) = system_file(name, bytes) {
        return decoded;
    }
    if tracker::is_module(bytes) {
        return tracker::parse(bytes)
            .map(|m| tracker_decoded(&m))
            .map_err(|e| NotDecoded(format!("a ProTracker module, but {e}")));
    }
    if prefs::is_preferences(name, bytes.len())
        && let Some(p) = prefs::decode(bytes)
    {
        return Ok(Decoded {
            title: "Preferences (devs/system-configuration): the settings Kickstart 1.x \
                    loads at boot"
                .to_owned(),
            fields: p.fields,
            picture: Some(pointer_picture(&p.pointer)),
        });
    }
    if name.eq_ignore_ascii_case(prefs::FILE_NAME.as_bytes()) {
        return Err(NotDecoded(format!(
            "named {}, but {} bytes where Preferences are {}",
            prefs::FILE_NAME,
            bytes.len(),
            prefs::SIZE
        )));
    }
    // AMOS's banks and programs, in fields (F-040 Stage 3).
    if ade_object::amos::is_amos(bytes) {
        return ade_object::amos::parse(bytes)
            .map(|a| Decoded {
                title: a.title(),
                fields: a.fields(),
                picture: None,
            })
            .map_err(|e| NotDecoded(format!("it begins as an AMOS file, but {e}")));
    }
    // Named, though not decoded: say what it is (F-040).
    let what = identify(name, bytes);
    if what.kind == FileKind::Data && what.words != FileKind::Data.name()
        || matches!(
            what.kind,
            FileKind::Music
                | FileKind::Picture
                | FileKind::Icon
                | FileKind::Sound
                | FileKind::Iff
                | FileKind::Packed
                | FileKind::Archive
                | FileKind::DiskImage
        )
    {
        return Err(NotDecoded(format!(
            "{}, which ADE names but does not decode yet. {DECODES}",
            what.words
        )));
    }
    Err(NotDecoded(format!(
        "not a format ADE decodes yet. {DECODES}"
    )))
}

/// An IFF form ADE reads, by its type: `None` for any other file.
fn iff_form(bytes: &[u8]) -> Option<Result<Decoded, NotDecoded>> {
    if anim::is_anim(bytes) {
        return Some(
            anim_decoded(bytes).map_err(|e| NotDecoded(format!("an IFF ANIM animation, but {e}"))),
        );
    }
    if ilbm::is_ilbm(bytes) {
        return Some(
            ilbm::parse(bytes)
                .map(|p| ilbm_decoded(&p))
                .map_err(|e| NotDecoded(format!("an IFF ILBM picture, but {e}"))),
        );
    }
    if let Some(t) = ftxt::parse(bytes) {
        return Some(Ok(Decoded {
            title: "IFF FTXT text: text with its formatting".to_owned(),
            fields: t.fields(),
            picture: None,
        }));
    }
    if datatype::is_descriptor(bytes) {
        return Some(
            datatype::parse(bytes)
                .map(|d| Decoded {
                    title: format!(
                        "Datatype descriptor: how Workbench recognises {} files",
                        d.name
                    ),
                    fields: d.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("a datatype descriptor, but {e}"))),
        );
    }
    if smus::is_score(bytes) {
        return Some(
            smus::parse(bytes)
                .map(|s| Decoded {
                    title: "IFF SMUS score: music as notes".to_owned(),
                    fields: s.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("an IFF SMUS score, but {e}"))),
        );
    }
    if svx::is_svx(bytes) {
        return Some(
            svx::parse(bytes)
                .map(|s| svx_decoded(&s))
                .map_err(|e| NotDecoded(format!("an IFF 8SVX sound, but {e}"))),
        );
    }
    if catalog::is_catalog(bytes) {
        return Some(
            catalog::parse(bytes)
                .map(|c| Decoded {
                    title: format!("Locale catalog: a program's words in {}", c.language),
                    fields: c.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("a locale catalog, but {e}"))),
        );
    }
    if iffprefs::is_preferences(bytes) {
        return Some(
            iffprefs::parse(bytes)
                .map(|p| Decoded {
                    title: p.title(),
                    fields: p.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("IFF preferences, but {e}"))),
        );
    }
    None
}

/// A system file — fonts, keymaps and printer drivers, which are loadable
/// executables recognised by what their first hunk holds: `None` for any
/// other file.
fn system_file(name: &[u8], bytes: &[u8]) -> Option<Result<Decoded, NotDecoded>> {
    if font::is_contents(name, bytes) {
        return Some(
            font::contents(bytes)
                .map(|c| Decoded {
                    title: "Font contents: the sizes of a font, each in a file of its own"
                        .to_owned(),
                    fields: c.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("a font's contents file, but {e}"))),
        );
    }
    if font::is_font(bytes) {
        return Some(
            font::parse(bytes)
                .map(|f| font_decoded(&f))
                .map_err(|e| NotDecoded(format!("a font, but {e}"))),
        );
    }
    if keymap::is_keymap(bytes) {
        return Some(
            keymap::parse(bytes)
                .map(|k| Decoded {
                    title: format!("Keymap \"{}\": what each key types", k.name),
                    fields: k.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("a keymap, but {e}"))),
        );
    }
    if printer::is_driver(bytes) {
        return Some(
            printer::parse(bytes)
                .map(|d| Decoded {
                    title: format!("Printer driver for \"{}\"", d.name),
                    fields: d.fields(),
                    picture: None,
                })
                .map_err(|e| NotDecoded(format!("a printer driver, but {e}"))),
        );
    }
    None
}

/// The Workbench screen's first four colours, as `0xRRGGBB`: what an icon's
/// pens 0 to 3 were drawn in. Taken from the `devs/system-configuration` of
/// real Workbench disks rather than from memory — 1.2 and 1.3 both give
/// `$05a $fff $002 $f80`, 2.05 and 3.1 both `$aaa $000 $fff $68b`.
const WORKBENCH_1: [u32; 4] = [0x00_55AA, 0xFF_FFFF, 0x00_0022, 0xFF_8800];
const WORKBENCH_2: [u32; 4] = [0xAA_AAAA, 0x00_0000, 0xFF_FFFF, 0x66_88BB];

/// The picture a Workbench icon file shows on Workbench — its normal image,
/// in the screen's first four colours, with pen 0 left transparent, as it is
/// drawn over a window that is pen 0 itself — for a small picture beside the
/// file in a tree (F-039). `None` for a file that is not an icon, or an icon
/// with no image.
#[must_use]
pub fn icon_thumbnail(bytes: &[u8]) -> Option<Picture> {
    let icon = icon::parse(bytes).ok()?;
    let normal = icon.image.as_ref()?;
    let palette = if icon.revision == 0 {
        WORKBENCH_1
    } else {
        WORKBENCH_2
    };
    let argb = normal
        .pens
        .iter()
        .map(|&pen| {
            if pen == 0 {
                return 0;
            }
            let rgb = palette.get(usize::from(pen)).copied().unwrap_or_else(|| {
                // As the Decoded view draws them: a grey per pen past four.
                let level = 0xC0u32.saturating_sub(u32::from(pen).saturating_mul(3) & 0xBF);
                level << 16 | level << 8 | level
            });
            0xFF00_0000 | rgb
        })
        .collect();
    Some(Picture {
        caption: "The icon, as Workbench drew it".to_owned(),
        width: normal.width,
        height: normal.height,
        argb,
        pixel_shape: (1, 2),
    })
}

fn icon_decoded(i: &Icon) -> Decoded {
    let (palette, which) = if i.revision == 0 {
        (WORKBENCH_1, "Workbench 1.x")
    } else {
        (WORKBENCH_2, "Workbench 2.0")
    };
    let mut fields = i.fields();
    let deepest = i
        .image
        .iter()
        .chain(&i.selected)
        .map(|img| img.depth)
        .max()
        .unwrap_or(0);
    if deepest > 0 {
        for (pen, &rgb) in palette.iter().enumerate() {
            fields.push(Field {
                group: "Drawn with",
                label: format!("Pen {pen}"),
                value: format!(
                    "${:x}{:x}{:x}, {which}'s colour {pen}",
                    rgb >> 20 & 0xF,
                    rgb >> 12 & 0xF,
                    rgb >> 4 & 0xF
                ),
                colour: Some(rgb),
            });
        }
        if deepest > 2 {
            fields.push(Field::new(
                "Drawn with",
                "Pens 4 and up",
                "shades of grey: their colours depend on the screen, and the icon does not say",
            ));
        }
    }
    let picture = i.image.as_ref().map(|normal| {
        let selected = match i.highlight {
            Highlight::Image => i.selected.clone(),
            Highlight::Complement => Some(complement(normal)),
            Highlight::Box | Highlight::Nothing => None,
        };
        icon_picture(normal, selected.as_ref(), &palette, which)
    });
    Decoded {
        title: format!(
            "Workbench icon: {}",
            i.kind.describe().split(" (").next().unwrap_or_default()
        ),
        fields,
        picture,
    }
}

/// The image with every pen inverted, as Intuition draws a complemented
/// gadget.
fn complement(img: &icon::Image) -> icon::Image {
    let mask = u8::try_from((1u16 << img.depth.min(8)).saturating_sub(1)).unwrap_or(u8::MAX);
    icon::Image {
        pens: img.pens.iter().map(|&p| p ^ mask).collect(),
        ..img.clone()
    }
}

/// The icon, and beside it how it looks selected when that differs.
fn icon_picture(
    normal: &icon::Image,
    selected: Option<&icon::Image>,
    palette: &[u32; 4],
    which: &str,
) -> Picture {
    const GAP: usize = 4;
    let colour = |pen: u8| -> u32 {
        let rgb = palette.get(usize::from(pen)).copied().unwrap_or_else(|| {
            // A grey per pen, lightest first, distinct up to 256 pens.
            let level = 0xC0u32.saturating_sub(u32::from(pen).saturating_mul(3) & 0xBF);
            level << 16 | level << 8 | level
        });
        0xFF00_0000 | rgb
    };
    let width = normal
        .width
        .saturating_add(selected.map_or(0, |s| s.width.saturating_add(GAP)));
    let height = normal.height.max(selected.map_or(0, |s| s.height));
    let mut argb = vec![0u32; width.saturating_mul(height)];
    let mut draw = |img: &icon::Image, left: usize| {
        for y in 0..img.height {
            for x in 0..img.width {
                let pen = img
                    .pens
                    .get(y.saturating_mul(img.width).saturating_add(x))
                    .copied()
                    .unwrap_or(0);
                if let Some(px) = argb.get_mut(
                    y.saturating_mul(width)
                        .saturating_add(left.saturating_add(x)),
                ) {
                    *px = colour(pen);
                }
            }
        }
    };
    draw(normal, 0);
    if let Some(s) = selected {
        draw(s, normal.width.saturating_add(GAP));
    }
    Picture {
        caption: if selected.is_some() {
            format!("The icon, and selected, in {which}'s colours")
        } else {
            format!("The icon, in {which}'s colours")
        },
        width,
        height,
        argb,
        pixel_shape: (1, 2),
    }
}

fn font_decoded(f: &font::Font) -> Decoded {
    let picture = f
        .specimen(&font::SPECIMEN)
        .map(|(width, height, ink)| Picture {
            caption: "A specimen, set as Text() sets it".to_owned(),
            width,
            height,
            argb: ink
                .iter()
                .map(|&on| if on { 0xFF00_0000 } else { 0xFFFF_FFFF })
                .collect(),
            pixel_shape: f.pixel_shape(),
        });
    Decoded {
        title: format!("Font, {} pixels", f.height),
        fields: f.fields(),
        picture,
    }
}

/// An animation: its fields, and a contact sheet of up to eight frames
/// spread through it, four to a row.
fn anim_decoded(bytes: &[u8]) -> Result<Decoded, anim::NotAnAnim> {
    const SHOWN: usize = 8;
    const ACROSS: usize = 4;
    const GAP: usize = 4;
    // Which frames to show is known only once their number is: count them
    // first, which is cheap, then play once more keeping those.
    let total = anim::play(bytes, |_, _| false)?.frames;
    let wanted: Vec<usize> = (0..SHOWN.min(total))
        .map(|i| {
            i.saturating_mul(total.saturating_sub(1))
                .checked_div(SHOWN.min(total).saturating_sub(1))
                .unwrap_or(0)
        })
        .collect();
    let mut kept: Vec<(usize, Vec<u32>)> = Vec::new();
    let a = anim::play(bytes, |n, argb| {
        if wanted.contains(&n) {
            kept.push((n, argb.to_vec()));
        }
        n < wanted.last().copied().unwrap_or(0)
    })?;
    let (w, h) = (a.first.width, a.first.height);
    let across = kept.len().clamp(1, ACROSS);
    let rows = kept.len().div_ceil(ACROSS).max(1);
    let span = |n: usize, cell: usize| {
        n.saturating_mul(cell.saturating_add(GAP))
            .saturating_sub(GAP)
    };
    let (width, height) = (span(across, w), span(rows, h));
    let mut argb = vec![0xFFFF_FFFF; width.saturating_mul(height)];
    for (i, (_, frame)) in kept.iter().enumerate() {
        let x0 = (i % ACROSS).saturating_mul(w.saturating_add(GAP));
        let y0 = (i / ACROSS).saturating_mul(h.saturating_add(GAP));
        for (y, line) in frame.chunks_exact(w.max(1)).enumerate() {
            let at = y0
                .saturating_add(y)
                .saturating_mul(width)
                .saturating_add(x0);
            if let Some(dst) = argb.get_mut(at..at.saturating_add(w)) {
                dst.copy_from_slice(line);
            }
        }
    }
    let numbers: Vec<String> = kept
        .iter()
        .map(|(n, _)| n.saturating_add(1).to_string())
        .collect();
    Ok(Decoded {
        title: format!("IFF ANIM animation: {} frames", a.frames),
        fields: a.fields(),
        picture: Some(Picture {
            caption: format!("Frames {} of {}", numbers.join(", "), a.frames),
            width,
            height,
            argb,
            pixel_shape: a.first.pixel_shape(),
        }),
    })
}

/// A module: its fields, and each sample's waveform in a grid, eight to a
/// row, the part that loops in orange.
fn tracker_decoded(m: &tracker::Module) -> Decoded {
    const CELL_W: usize = 60;
    const CELL_H: usize = 24;
    const GAP: usize = 4;
    const ACROSS: usize = 8;
    let used: Vec<_> = m.used().collect();
    let picture = (!used.is_empty()).then(|| {
        let rows = used.len().div_ceil(ACROSS);
        let across = used.len().min(ACROSS);
        // A cell and a gap each, less the last gap: at most 31 samples.
        let span = |n: usize, cell: usize| {
            n.saturating_mul(cell.saturating_add(GAP))
                .saturating_sub(GAP)
        };
        let (width, height) = (span(across, CELL_W), span(rows, CELL_H));
        let mut argb = vec![0xFFFF_FFFF; width.saturating_mul(height)];
        for (n, (_, s)) in used.iter().enumerate() {
            let x0 = (n % ACROSS).saturating_mul(CELL_W.saturating_add(GAP));
            let y0 = (n / ACROSS).saturating_mul(CELL_H.saturating_add(GAP));
            let mut put = |x: usize, y: usize, ink: u32| {
                let at = y0
                    .saturating_add(y)
                    .saturating_mul(width)
                    .saturating_add(x0)
                    .saturating_add(x);
                if let Some(px) = argb.get_mut(at) {
                    *px = ink;
                }
            };
            for x in 0..CELL_W {
                put(x, CELL_H / 2, 0xFFCC_CCCC);
            }
            let repeats_from = s.loops().then_some(s.repeat.0);
            // Only the kept start of a long sample is drawn; its loop, if it
            // begins past that, is not shown.
            if let Some(columns) =
                ade_object::decoded::waveform(&s.data, repeats_from, CELL_W, CELL_H)
            {
                for (x, (top, bottom, repeats)) in columns.into_iter().enumerate() {
                    let ink = if repeats { 0xFFCC_6622 } else { 0xFF22_55AA };
                    for y in top..=bottom {
                        put(x, y, ink);
                    }
                }
            }
        }
        Picture {
            caption: "Each sample's sound, in order; the part that loops in orange".to_owned(),
            width,
            height,
            argb,
            pixel_shape: (1, 1),
        }
    });
    Decoded {
        title: if m.title.is_empty() {
            "ProTracker module".to_owned()
        } else {
            format!("ProTracker module \"{}\"", m.title)
        },
        fields: m.fields(),
        picture,
    }
}

fn svx_decoded(s: &svx::Sound) -> Decoded {
    const WIDTH: usize = 128;
    const HEIGHT: usize = 32;
    let picture = s.waveform(WIDTH, HEIGHT).map(|columns| {
        let mut argb = vec![0xFFFF_FFFF; WIDTH * HEIGHT];
        for x in 0..WIDTH {
            if let Some(px) = argb.get_mut((HEIGHT / 2 * WIDTH).saturating_add(x)) {
                *px = 0xFFCC_CCCC;
            }
        }
        for (x, (top, bottom, repeats)) in columns.into_iter().enumerate() {
            let ink = if repeats { 0xFFCC_6622 } else { 0xFF22_55AA };
            for y in top..=bottom {
                if let Some(px) = argb.get_mut(y.saturating_mul(WIDTH).saturating_add(x)) {
                    *px = ink;
                }
            }
        }
        Picture {
            caption: if s.repeat > 0 {
                "The waveform, the part that repeats in orange".to_owned()
            } else {
                "The waveform".to_owned()
            },
            width: WIDTH,
            height: HEIGHT,
            argb,
            pixel_shape: (1, 1),
        }
    });
    Decoded {
        title: "IFF 8SVX sound".to_owned(),
        fields: s.fields(),
        picture,
    }
}

fn ilbm_decoded(p: &ilbm::Ilbm) -> Decoded {
    let picture = (!p.argb.is_empty()).then(|| Picture {
        caption: "The picture".to_owned(),
        width: p.width,
        height: p.height,
        argb: p.argb.clone(),
        pixel_shape: p.pixel_shape(),
    });
    Decoded {
        title: match (picture.is_some(), p.contiguous) {
            (true, false) => "IFF ILBM picture",
            (true, true) => "IFF ACBM picture: an ILBM with its planes stored whole",
            (false, _) => "IFF ILBM colour map",
        }
        .to_owned(),
        fields: p.fields(),
        picture,
    }
}

fn pointer_picture(p: &Pointer) -> Picture {
    let argb = p
        .pixels
        .iter()
        .map(|&i| match i {
            1..=3 => {
                0xFF00_0000
                    | p.colours
                        .get(usize::from(i).saturating_sub(1))
                        .copied()
                        .unwrap_or(0)
            }
            _ => 0,
        })
        .collect();
    Picture {
        caption: "The mouse pointer".to_owned(),
        width: Pointer::SIDE,
        height: Pointer::SIDE,
        argb,
        // A sprite is low-resolution: its pixels are as wide as they are
        // tall.
        pixel_shape: (1, 1),
    }
}

impl Decoded {
    /// The decoded file as text: the title, then each group's fields with
    /// their labels aligned, then the picture drawn in characters.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![self.title.clone()];
        let width = self
            .fields
            .iter()
            .map(|f| f.label.chars().count())
            .max()
            .unwrap_or(0);
        let mut group = "";
        for f in &self.fields {
            if f.group != group {
                group = f.group;
                out.push(String::new());
                out.push(group.to_owned());
            }
            out.push(format!("  {:<width$}  {}", f.label, f.value));
        }
        if let Some(p) = &self.picture {
            out.push(String::new());
            out.push(format!(
                "{} ({} × {}; . is transparent, and each digit one colour):",
                p.caption, p.width, p.height
            ));
            out.extend(p.ascii());
        }
        out
    }
}

impl Picture {
    /// The picture in characters: `.` for transparent, and a digit for each
    /// distinct colour in order of first use.
    #[must_use]
    pub fn ascii(&self) -> Vec<String> {
        let mut seen: Vec<u32> = Vec::new();
        let mut rows = Vec::new();
        for row in self.argb.chunks(self.width.max(1)) {
            let line: String = row
                .iter()
                .map(|&px| {
                    if px >> 24 == 0 {
                        return '.';
                    }
                    let index = seen.iter().position(|&c| c == px).unwrap_or_else(|| {
                        seen.push(px);
                        seen.len().saturating_sub(1)
                    });
                    char::from_digit(
                        u32::try_from(index.saturating_add(1)).unwrap_or(9).min(9),
                        10,
                    )
                    .unwrap_or('#')
                })
                .collect();
            rows.push(format!("  {line}"));
        }
        rows
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests, over bytes they build by hand rather than with the helpers that read them \
              (C-001's exception)"
)]
mod tests {
    use super::*;

    #[test]
    fn preferences_are_decoded_by_name_and_size() {
        let mut bytes = vec![0u8; prefs::SIZE];
        bytes[0] = 8;
        let d = file(b"system-configuration", &bytes).unwrap();
        assert!(d.title.starts_with("Preferences"));
        assert!(d.fields.iter().any(|f| f.value == "80 columns (Topaz 8)"));
        let p = d.picture.unwrap();
        assert_eq!((p.width, p.height, p.argb.len()), (16, 16, 256));
        assert!(
            p.argb.iter().all(|&px| px == 0),
            "an empty pointer is transparent"
        );
    }

    /// An IFF 8SVX sound, by hand: one octave of `body` at `rate`.
    fn svx_bytes(rate: u16, compression: u8, body: &[u8]) -> Vec<u8> {
        let mut vhdr = Vec::new();
        vhdr.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
        vhdr.extend([0; 8]);
        vhdr.extend(rate.to_be_bytes());
        vhdr.extend([1, compression]);
        vhdr.extend(0x0001_0000u32.to_be_bytes());
        let mut inner = b"8SVX".to_vec();
        for (id, data) in [(b"VHDR", &vhdr[..]), (b"BODY", body)] {
            inner.extend(id);
            inner.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
            inner.extend(data);
            if data.len() % 2 == 1 {
                inner.push(0);
            }
        }
        let mut out = b"FORM".to_vec();
        out.extend(u32::try_from(inner.len()).unwrap().to_be_bytes());
        out.extend(inner);
        out
    }

    #[test]
    fn a_sound_can_be_played_at_its_own_rate() {
        let s = sounds(&svx_bytes(11025, 0, &[0, 127, 0x80, 1]));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].rate, 11025);
        assert_eq!(s[0].samples, vec![0, 127, -128, 1]);
        assert_eq!(s[0].name, "The sound");
        // Nothing to play: compressed, silent of rate, empty, or no sound.
        assert_eq!(sounds(&svx_bytes(11025, 1, &[0, 1])).len(), 0);
        assert_eq!(sounds(&svx_bytes(0, 0, &[0, 1])).len(), 0);
        assert_eq!(sounds(&svx_bytes(8000, 0, &[])).len(), 0);
        assert_eq!(sounds(b"FORM\0\0\0\x04ILBM").len(), 0);
        assert_eq!(sounds(b"FORM\0\0\0\x048SVX").len(), 0);
    }

    /// A four-channel module of one pattern and two instruments: "lead",
    /// 5,000 bytes counting up, not looping; and an unnamed one of 8 bytes
    /// at finetune -1 looping its last 4.
    fn module_bytes() -> Vec<u8> {
        let mut m = vec![0u8; 1084];
        let lead = 20;
        m[lead..lead + 4].copy_from_slice(b"lead");
        m[lead + 22..lead + 24].copy_from_slice(&2500u16.to_be_bytes());
        m[lead + 25] = 64;
        let chip = 50;
        m[chip + 22..chip + 24].copy_from_slice(&4u16.to_be_bytes());
        m[chip + 24] = 0x0F;
        m[chip + 25] = 64;
        m[chip + 26..chip + 28].copy_from_slice(&2u16.to_be_bytes());
        m[chip + 28..chip + 30].copy_from_slice(&2u16.to_be_bytes());
        m[950] = 1;
        m[1080..1084].copy_from_slice(b"M.K.");
        m.extend([0u8; 1024]);
        m.extend((0..5000u32).map(|i| u8::try_from(i % 256).unwrap()));
        m.extend([0, 10, 20, 30, 40, 50, 60, 70]);
        m
    }

    #[test]
    fn a_modules_instruments_play_as_protracker_plays_c2() {
        let s = sounds(&module_bytes());
        assert_eq!(s.len(), 2);
        // All of it, from the file: past the 4,096 bytes kept for drawing.
        assert_eq!(s[0].name, "Sample 1, lead");
        assert_eq!(s[0].rate, 8287, "7,093,789.2 / (2 x 428)");
        assert_eq!(s[0].samples.len(), 5000);
        assert_eq!(
            s[0].samples[4999],
            i8::from_ne_bytes([135]),
            "4,999 mod 256"
        );
        // A finetune of -1 is an eighth of a semitone flat; a loop is held
        // for a second, its whole sample first and then the loop again.
        assert_eq!(s[1].name, "Sample 2");
        assert_eq!(s[1].rate, 8228);
        assert_eq!(s[1].samples[..8], [0, 10, 20, 30, 40, 50, 60, 70]);
        assert_eq!(s[1].samples[8..12], [40, 50, 60, 70]);
        assert!(s[1].samples.len() >= 8228 && s[1].samples.len() < 8228 + 4);
        // A file cut short plays what it holds.
        let mut short = module_bytes();
        short.truncate(1084 + 1024 + 100);
        let s = sounds(&short);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].samples.len(), 100);
    }

    /// An IFF `FORM` of `id`, its length `declared` (or right), holding
    /// `body`.
    fn form(id: [u8; 4], body: &[u8], declared: Option<u32>) -> Vec<u8> {
        let mut out = b"FORM".to_vec();
        let length = declared.unwrap_or(u32::try_from(body.len().saturating_add(4)).unwrap());
        out.extend(length.to_be_bytes());
        out.extend(id);
        out.extend(body);
        out
    }

    #[test]
    fn what_was_data_is_named_where_it_can_be() {
        let words = |name: &[u8], bytes: &[u8]| {
            let i = identify(name, bytes);
            (i.kind, i.words)
        };
        // The signature list's music, as it names it.
        let mut med = b"MMD0".to_vec();
        med.extend([0; 60]);
        assert_eq!(
            words(b"mod.tune", &med),
            (FileKind::Music, "music (OctaMED module)".to_owned())
        );
        let mut gif = b"GIF89a".to_vec();
        gif.extend([0; 20]);
        assert_eq!(
            words(b"x", &gif),
            (FileKind::Picture, "a picture (GIF)".to_owned())
        );
        // A JPEG's next marker is a segment's; signed 16-bit data's is not.
        assert_eq!(
            words(
                b"x",
                &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0]
            )
            .0,
            FileKind::Picture
        );
        assert_eq!(
            words(b"x", &[0xFF, 0xD8, 0xFF, 0xDA, 0, 0x27, 0xFF, 0xE2]).0,
            FileKind::Data
        );
        // Workbench 1.x's record of a drawer: data, said in words — not an
        // icon (BUG-042). Only a file called `.info` is one.
        let mut old = vec![0xF3, 0x4C, 0x00, 0x12, 0, 0, 0x16, 0x97];
        old.extend(b"ReadMe\nGame\n");
        assert_eq!(
            words(b".info", &old),
            (FileKind::Data, "a Workbench 1.x drawer record".to_owned())
        );
        assert_eq!(
            words(b"Disk.info", &old),
            (FileKind::Data, "data".to_owned())
        );
        assert!(
            file(b".info", &old)
                .unwrap_err()
                .0
                .starts_with("a Workbench 1.x drawer record, which ADE names")
        );
        // IFF of any type, well formed; AIFF a sound.
        assert_eq!(
            words(b"zm", &form(*b"ECHO", &[1, 2, 3, 4], None)),
            (FileKind::Iff, "an IFF file (ECHO)".to_owned())
        );
        assert_eq!(
            words(b"x", &form(*b"CEL ", &[0; 8], None)).1,
            "an IFF file (CEL )"
        );
        assert_eq!(
            words(b"x", &form(*b"AIFF", &[0; 8], None)),
            (FileKind::Sound, "a sound (AIFF)".to_owned())
        );
        // Its length past the file's end, or its type not an identifier:
        // data, as before.
        assert_eq!(
            words(b"x", &form(*b"ECHO", &[0; 4], Some(400))).0,
            FileKind::Data
        );
        assert_eq!(
            words(b"x", &form(*b" ECH", &[0; 4], None)).0,
            FileKind::Data
        );
        assert_eq!(
            words(b"x", &form(*b"\x01gx\x02", &[0; 4], None)).0,
            FileKind::Data
        );
        // And what was named keeps its kind, its words saying which.
        let mut pp = b"PP20".to_vec();
        pp.extend([0; 12]);
        assert_eq!(
            words(b"x", &pp),
            (FileKind::Packed, "packed (PowerPacker PP20)".to_owned())
        );
        assert_eq!(
            words(b"x", b"echo hello\n"),
            (FileKind::Text, "text".to_owned())
        );
        // The Decoded tab says what it is, though it decodes none of these.
        let e = file(b"zm", &form(*b"ECHO", &[1, 2, 3, 4], None)).unwrap_err();
        assert!(
            e.0.starts_with("an IFF file (ECHO), which ADE names"),
            "{e}"
        );
        let e = file(b"mod.tune", &med).unwrap_err();
        assert!(
            e.0.starts_with("music (OctaMED module), which ADE names"),
            "{e}"
        );
    }

    #[test]
    fn packers_the_corpus_shows_are_named_by_their_tag() {
        let packed = |tag: &[u8]| {
            // Binary after it, as packed data is: printable, it is text.
            let mut b = tag.to_vec();
            b.extend([0x00, 0x8F, 0x13].repeat(20));
            identify(b"x", &b)
        };
        // Named where a source names the tag, and the tag said too.
        assert_eq!(
            packed(b"CrM!"),
            Identified {
                kind: FileKind::Packed,
                words: "packed (Crunch-Mania; CrM!)".to_owned()
            }
        );
        assert_eq!(
            packed(b"RNC\x02").words,
            "packed (RNC ProPack, method 2; RNC $02)"
        );
        // Otherwise by the tag alone, a version byte shown as a number.
        assert_eq!(packed(b"TPWM").words, "packed (TPWM)");
        assert_eq!(packed(b"PAC\x01").words, "packed (PAC $01)");
        // Not a tag the corpus bears out: data.
        assert_eq!(packed(b"TSM!").kind, FileKind::Data);
        assert_eq!(packed(b"PAC\x02").kind, FileKind::Data);
    }

    #[test]
    fn new_kinds_come_after_data_so_old_codes_stand() {
        let data = FileKind::ALL
            .iter()
            .position(|k| *k == FileKind::Data)
            .unwrap();
        assert_eq!(data, 18);
        assert_eq!(
            FileKind::ALL.iter().position(|k| *k == FileKind::Iff),
            Some(19)
        );
        assert_eq!(
            FileKind::ALL.iter().position(|k| *k == FileKind::Amos),
            Some(20)
        );
        assert_eq!(FileKind::Iff.name(), "an IFF file");
    }

    #[test]
    fn amos_files_are_named_and_decoded_when_their_lengths_add_up() {
        let mut bank = b"AmBk\0\x03\0\x01".to_vec();
        bank.extend((0x8000_0000u32 | 0x0000_000C).to_be_bytes());
        bank.extend(b"Music   \x00\x8F\x13\x00");
        assert_eq!(
            identify(b"mus.abk", &bank),
            Identified {
                kind: FileKind::Amos,
                words: "an AMOS bank (Music)".to_owned()
            }
        );
        let d = file(b"mus.abk", &bank).unwrap();
        assert_eq!(d.title, "An AMOS bank (Music)");
        assert!(
            d.fields
                .iter()
                .any(|f| f.label == "Size" && f.value == "4 bytes")
        );
        // A byte over what it says: data, and the Decoded view says why.
        bank.push(0);
        assert_eq!(identify(b"mus.abk", &bank).kind, FileKind::Data);
        assert!(file(b"mus.abk", &bank).unwrap_err().0.contains("add up"));
    }

    #[test]
    fn anything_else_says_what_is_decoded() {
        let e = file(b"startup-sequence", b"echo hello").unwrap_err();
        assert!(e.0.contains("system-configuration"), "{e}");
        assert!(e.0.contains("icons"), "{e}");
        let e = file(b"system-configuration", &[0; 100]).unwrap_err();
        assert!(e.0.contains("100 bytes"), "{e}");
    }

    #[test]
    fn the_text_form_aligns_its_labels_and_draws_the_picture() {
        let mut bytes = vec![0u8; prefs::SIZE];
        bytes[0] = 8;
        // The pointer's top-left pixel in colour 1.
        bytes[32] = 0x80;
        let lines = file(b"system-configuration", &bytes).unwrap().lines();
        assert!(lines.iter().any(|l| l == "Screen"));
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Text size") && l.ends_with("80 columns (Topaz 8)"))
        );
        let art = lines
            .iter()
            .position(|l| l.starts_with("The mouse pointer"))
            .unwrap();
        assert_eq!(lines[art + 1], "  1...............");
    }
}

/// What a file is, in a word, for an icon beside its name: the window's tree
/// shows at a glance which files the Assembly and Decoded tabs will read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// No bytes.
    Empty,
    /// An AmigaDOS executable.
    Program,
    /// An executable named as a library, device or resource.
    Library,
    /// A bitmap font, or its contents file.
    Font,
    /// A keymap.
    Keymap,
    /// A printer driver.
    Printer,
    /// A Workbench icon.
    Icon,
    /// An IFF picture.
    Picture,
    /// An IFF animation.
    Animation,
    /// An IFF 8SVX sound.
    Sound,
    /// A ProTracker module or an SMUS score.
    Music,
    /// Text, plain or IFF FTXT.
    Text,
    /// A locale catalog.
    Catalog,
    /// Preferences, Intuition's or IFF.
    Preferences,
    /// A datatype descriptor.
    Datatype,
    /// A cruncher's or packer's output.
    Packed,
    /// An archive of other files.
    Archive,
    /// A disk image inside the disk.
    DiskImage,
    /// None of these.
    Data,
    /// An IFF file of a type ADE does not read (F-040).
    Iff,
    /// An AMOS bank, bank set or program (F-040).
    Amos,
}

impl FileKind {
    /// Every kind, in the order of their codes.
    pub const ALL: [Self; 21] = [
        Self::Empty,
        Self::Program,
        Self::Library,
        Self::Font,
        Self::Keymap,
        Self::Printer,
        Self::Icon,
        Self::Picture,
        Self::Animation,
        Self::Sound,
        Self::Music,
        Self::Text,
        Self::Catalog,
        Self::Preferences,
        Self::Datatype,
        Self::Packed,
        Self::Archive,
        Self::DiskImage,
        Self::Data,
        // F-040: after data, so every older code reads the same number.
        Self::Iff,
        Self::Amos,
    ];

    /// The kind in a few words.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Program => "a program",
            Self::Library => "a library or device",
            Self::Font => "a font",
            Self::Keymap => "a keymap",
            Self::Printer => "a printer driver",
            Self::Icon => "a Workbench icon",
            Self::Picture => "an IFF picture",
            Self::Animation => "an IFF animation",
            Self::Sound => "an IFF sound",
            Self::Music => "music",
            Self::Text => "text",
            Self::Catalog => "a locale catalog",
            Self::Preferences => "preferences",
            Self::Datatype => "a datatype descriptor",
            Self::Packed => "packed",
            Self::Archive => "an archive",
            Self::DiskImage => "a disk image",
            Self::Data => "data",
            Self::Iff => "an IFF file",
            Self::Amos => "an AMOS file",
        }
    }
}

/// What a file is, by its contents and, for a library, its name.
#[must_use]
pub fn kind(name: &[u8], bytes: &[u8]) -> FileKind {
    identify(name, bytes).kind
}

/// What a file is, and how to say it: its kind, and words that may say more
/// than the kind's own — which packer, which IFF type (F-040).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    /// What it is.
    pub kind: FileKind,
    /// In words, for a person: "packed (PowerPacker PP20)", "an IFF file
    /// (ECHO)", or the kind's own.
    pub words: String,
}

/// What a file is and how to say it. Everything [`kind`] named before
/// F-040 is named as before; what was data may now be named by the
/// signature list's music and pictures, as a Workbench 1.x drawer record (in
/// words; its kind is data), or as IFF
/// of its type.
#[must_use]
pub fn identify(name: &[u8], bytes: &[u8]) -> Identified {
    use ade_object::signature::{Category, SIGNATURES};
    let kind = cascade(name, bytes);
    if kind == FileKind::Data {
        return named_beyond_data(name, bytes).unwrap_or(Identified {
            kind,
            words: kind.name().to_owned(),
        });
    }
    // Which packer, archive or disk image: the signature that named it.
    let category = match kind {
        FileKind::Packed => Some(Category::Compressed),
        FileKind::Archive => Some(Category::Archive),
        FileKind::DiskImage => Some(Category::DiskImage),
        _ => None,
    };
    let words = category
        .and_then(|c| {
            SIGNATURES
                .iter()
                .find(|s| s.category == c && bytes.starts_with(s.magic))
        })
        .map_or_else(
            || kind.name().to_owned(),
            |s| format!("{} ({})", kind.name(), s.name),
        );
    Identified { kind, words }
}

/// What a file the cascade calls data may still be named (F-040): an AMOS
/// bank or program whose lengths add up (Stage 3); packed by a packer the
/// corpus shows (Stage 2); music and pictures the signature list
/// knows, Workbench 1.x's drawer records (in words), and an IFF file of any
/// type (Stage 1). Asked only of what would otherwise be data, so it
/// can never rename what was named before.
fn named_beyond_data(name: &[u8], bytes: &[u8]) -> Option<Identified> {
    use ade_object::signature::{Category, PACKER_TAGS, SIGNATURES};
    // Stage 3: AMOS's banks and programs, when their lengths add up.
    if ade_object::amos::is_amos(bytes)
        && let Ok(a) = ade_object::amos::parse(bytes)
    {
        return Some(Identified {
            kind: FileKind::Amos,
            words: a.words(),
        });
    }
    // Stage 2: the packers the corpus shows, named where a source names
    // them, else by their tag.
    if let Some(tag) = PACKER_TAGS.iter().find(|t| bytes.starts_with(&t.magic)) {
        return Some(Identified {
            kind: FileKind::Packed,
            words: tag.packer.map_or_else(
                || format!("packed ({})", tag.shown),
                |p| format!("packed ({p}; {})", tag.shown),
            ),
        });
    }
    for s in SIGNATURES.iter().filter(|s| bytes.starts_with(s.magic)) {
        // JPEG's three bytes start signed 16-bit data too — three of a
        // game's coordinate files in the corpus: a JPEG's next marker is an
        // application segment, its tables or a comment.
        if s.name == "JPEG" && !matches!(bytes.get(3), Some(0xE0..=0xEF | 0xDB | 0xFE)) {
            continue;
        }
        let named = match s.category {
            Category::Audio => Some((FileKind::Music, "music")),
            Category::Image => Some((FileKind::Picture, "a picture")),
            _ => None,
        };
        if let Some((kind, words)) = named {
            return Some(Identified {
                kind,
                words: format!("{words} ({})", s.name),
            });
        }
    }
    // Workbench 1.x's record of a drawer — a file called `.info` in it,
    // beginning `$F34C`, its files' names after a header (SPEC §What each
    // file is). Not an icon, nor any other kind: data, said in words
    // (BUG-042: Stage 1 first called it an icon).
    if bytes.starts_with(&[0xF3, 0x4C]) && name.eq_ignore_ascii_case(b".info") {
        return Some(Identified {
            kind: FileKind::Data,
            words: "a Workbench 1.x drawer record".to_owned(),
        });
    }
    let iff = iff_type(bytes)?;
    Some(if iff == "AIFF" {
        Identified {
            kind: FileKind::Sound,
            words: "a sound (AIFF)".to_owned(),
        }
    } else {
        Identified {
            kind: FileKind::Iff,
            words: format!("an IFF file ({iff})"),
        }
    })
}

/// A well-formed IFF `FORM`'s type: its length within the file, and its type
/// four printable ASCII characters with no leading space, as EA IFF 85 says
/// an identifier is.
fn iff_type(bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(b"FORM") {
        return None;
    }
    let length = usize::try_from(ade_endian::u32_at(bytes, 4).ok()?).ok()?;
    if length < 4 || length.saturating_add(8) > bytes.len() {
        return None;
    }
    let id = bytes.get(8..12)?;
    let printable = id.iter().all(|&b| (0x20..=0x7E).contains(&b));
    if !printable || id.first() == Some(&b' ') {
        return None;
    }
    Some(id.iter().map(|&b| char::from(b)).collect())
}

/// The cascade [`kind`] was before F-040: what a file is, by its contents
/// and, for a library, its name, or data.
fn cascade(name: &[u8], bytes: &[u8]) -> FileKind {
    use ade_object::signature::{Category, SIGNATURES};
    if bytes.is_empty() {
        return FileKind::Empty;
    }
    if icon::is_icon(bytes) {
        return FileKind::Icon;
    }
    if anim::is_anim(bytes) {
        return FileKind::Animation;
    }
    if ilbm::is_ilbm(bytes) {
        return FileKind::Picture;
    }
    if svx::is_svx(bytes) {
        return FileKind::Sound;
    }
    if smus::is_score(bytes) || tracker::is_module(bytes) {
        return FileKind::Music;
    }
    if ftxt::parse(bytes).is_some() {
        return FileKind::Text;
    }
    if catalog::is_catalog(bytes) {
        return FileKind::Catalog;
    }
    if iffprefs::is_preferences(bytes) || prefs::is_preferences(name, bytes.len()) {
        return FileKind::Preferences;
    }
    if datatype::is_descriptor(bytes) {
        return FileKind::Datatype;
    }
    if font::is_contents(name, bytes) || font::is_font(bytes) {
        return FileKind::Font;
    }
    if keymap::is_keymap(bytes) {
        return FileKind::Keymap;
    }
    if printer::is_driver(bytes) {
        return FileKind::Printer;
    }
    if ade_object::hunk::is_executable(bytes) {
        let lower = name.to_ascii_lowercase();
        let library = [&b".library"[..], b".device", b".resource"]
            .iter()
            .any(|s| lower.ends_with(s));
        return if library {
            FileKind::Library
        } else {
            FileKind::Program
        };
    }
    for s in SIGNATURES.iter().filter(|s| bytes.starts_with(s.magic)) {
        match s.category {
            Category::Compressed => return FileKind::Packed,
            Category::Archive => return FileKind::Archive,
            Category::DiskImage => return FileKind::DiskImage,
            _ => {}
        }
    }
    // Text: nine in ten of its first 4 KB printable, no NULs.
    let head = bytes.get(..bytes.len().min(4096)).unwrap_or(bytes);
    let printable = head
        .iter()
        .filter(|&&b| matches!(b, 0x20..=0x7E | 0xA0..=0xFF | b'\t' | b'\n' | b'\r' | 0x1B | 0x9B))
        .count();
    if !head.contains(&0) && printable.saturating_mul(10) >= head.len().saturating_mul(9) {
        return FileKind::Text;
    }
    FileKind::Data
}
