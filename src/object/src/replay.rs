//! Playing a ProTracker module (F-033): the song, as ProTracker 2.1A's replay
//! routine plays it on a PAL Amiga, rendered as 16-bit stereo.
//!
//! **What plays each tick is ProTracker 2.1A's.** Every channel keeps what
//! the routine keeps — the note and command of its last cell, its sample's
//! start, length and loop, its period, finetune and volume, its slide,
//! vibrato, tremolo, glissando and invert-loop state — and changes Paula's
//! registers only where the routine writes them: a period or volume holds
//! until something writes it, so a vibrato's last swing stays through a row
//! of `E` commands and a tremolo's last level through a row with no effect.
//! Its quirks are its own and are kept: a note between table periods plays
//! as the next table period at or below it; an arpeggio past a table's last
//! note reads on into the next finetune's table; tone portamento finds its
//! note by stepping 37 periods a finetune through tables of 36, and a
//! negative finetune's a note lower; the first slide after the song starts
//! moves by nothing; a sample offset is added twice, once before the note
//! starts and once after; and tremolo's ramp is signed by the vibrato's
//! position. Checked tick by tick against the routine itself, as
//! ProTracker's own disk ships it, run on an Amiga in FS-UAE (IMP-033).
//!
//! **The song is sequenced as [`tracker`]'s walk sequences it** — speed and
//! tempo, position jumps, pattern breaks, loops and delays, ending at the end
//! of the order list or at a row played before — so it plays for as long as
//! the module's fields say. `F20`–`FFF` set the tempo, as ProTracker's CIA
//! routine reads them; its vertical-blank one, the one checked here, reads
//! every `Fxx` as a speed.
//!
//! **Each channel plays as Paula did.** A note starts the sample from its
//! start (or offset) for its length; when that runs out Paula reloads
//! whatever location and length are in its registers at that moment, which
//! the routine sets to the instrument's loop on every row — so an instrument
//! given without a note plays its loop when the sample now sounding next
//! ends, and a sample with no loop ends in a loop of its first two bytes,
//! which the routine clears when it starts. One sample value is held until
//! the next, at the PAL clock over the period, with no interpolation;
//! channels 1 and 4 on the left, 2 and 3 on the right, as the outputs were
//! wired; and both outputs through the Amiga 500's filters, its fixed
//! low-pass, a resistor and capacitor at 4,420 Hz, and the "LED" filter, two
//! poles at 3,275 Hz, which `E00` turns on and `E01` off.
//!
//! Not modelled: Paula's shortest period, below which its DMA cannot fetch
//! samples as fast as asked; what the routine reads past its last period
//! table — its own variables — which is 0 here; and a length of 0, which
//! Paula reads as 65,536 words of whatever memory follows and which is
//! silence here, as every tracker plays an empty sample.

use std::collections::HashSet;

use ade_endian::{u8_at, u16_at};

use crate::tracker::Module;

/// Half the PAL Amiga's clock: Paula plays a sample every `period` ticks.
const PAULA_CLOCK: f64 = 3_546_894.6;

/// Rows in a pattern.
const ROWS: usize = 64;

/// More rows than any song plays before it ends or repeats.
const MAX_ROWS: usize = 128 * 64 * 16;

/// The periods slides keep between: B-3 and C-1.
const PERIOD_MIN: u16 = 113;
const PERIOD_MAX: u16 = 856;

/// ProTracker's periods: 36 notes, C-1 to B-3, for each finetune in the order
/// its nibble counts them, 0 to 7 and then -8 to -1, as its replay routine
/// holds them — one after another, so an arpeggio past a table's last note
/// reads the next table, as ProTracker's does.
const PERIODS: [u16; 576] = [
    // Finetune 0
    856, 808, 762, 720, 678, 640, 604, 570, 538, 508, 480, 453, 428, 404, 381, 360, 339, 320, 302,
    285, 269, 254, 240, 226, 214, 202, 190, 180, 170, 160, 151, 143, 135, 127, 120, 113,
    // Finetune 1
    850, 802, 757, 715, 674, 637, 601, 567, 535, 505, 477, 450, 425, 401, 379, 357, 337, 318, 300,
    284, 268, 253, 239, 225, 213, 201, 189, 179, 169, 159, 150, 142, 134, 126, 119, 113,
    // Finetune 2
    844, 796, 752, 709, 670, 632, 597, 563, 532, 502, 474, 447, 422, 398, 376, 355, 335, 316, 298,
    282, 266, 251, 237, 224, 211, 199, 188, 177, 167, 158, 149, 141, 133, 125, 118, 112,
    // Finetune 3
    838, 791, 746, 704, 665, 628, 592, 559, 528, 498, 470, 444, 419, 395, 373, 352, 332, 314, 296,
    280, 264, 249, 235, 222, 209, 198, 187, 176, 166, 157, 148, 140, 132, 125, 118, 111,
    // Finetune 4
    832, 785, 741, 699, 660, 623, 588, 555, 524, 495, 467, 441, 416, 392, 370, 350, 330, 312, 294,
    278, 262, 247, 233, 220, 208, 196, 185, 175, 165, 156, 147, 139, 131, 124, 117, 110,
    // Finetune 5
    826, 779, 736, 694, 655, 619, 584, 551, 520, 491, 463, 437, 413, 390, 368, 347, 328, 309, 292,
    276, 260, 245, 232, 219, 206, 195, 184, 174, 164, 155, 146, 138, 130, 123, 116, 109,
    // Finetune 6
    820, 774, 730, 689, 651, 614, 580, 547, 516, 487, 460, 434, 410, 387, 365, 345, 325, 307, 290,
    274, 258, 244, 230, 217, 205, 193, 183, 172, 163, 154, 145, 137, 129, 122, 115, 109,
    // Finetune 7
    814, 768, 725, 684, 646, 610, 575, 543, 513, 484, 457, 431, 407, 384, 363, 342, 323, 305, 288,
    272, 256, 242, 228, 216, 204, 192, 181, 171, 161, 152, 144, 136, 128, 121, 114, 108,
    // Finetune -8
    907, 856, 808, 762, 720, 678, 640, 604, 570, 538, 508, 480, 453, 428, 404, 381, 360, 339, 320,
    302, 285, 269, 254, 240, 226, 214, 202, 190, 180, 170, 160, 151, 143, 135, 127, 120,
    // Finetune -7
    900, 850, 802, 757, 715, 675, 636, 601, 567, 535, 505, 477, 450, 425, 401, 379, 357, 337, 318,
    300, 284, 268, 253, 238, 225, 212, 200, 189, 179, 169, 159, 150, 142, 134, 126, 119,
    // Finetune -6
    894, 844, 796, 752, 709, 670, 632, 597, 563, 532, 502, 474, 447, 422, 398, 376, 355, 335, 316,
    298, 282, 266, 251, 237, 223, 211, 199, 188, 177, 167, 158, 149, 141, 133, 125, 118,
    // Finetune -5
    887, 838, 791, 746, 704, 665, 628, 592, 559, 528, 498, 470, 444, 419, 395, 373, 352, 332, 314,
    296, 280, 264, 249, 235, 222, 209, 198, 187, 176, 166, 157, 148, 140, 132, 125, 118,
    // Finetune -4
    881, 832, 785, 741, 699, 660, 623, 588, 555, 524, 494, 467, 441, 416, 392, 370, 350, 330, 312,
    294, 278, 262, 247, 233, 220, 208, 196, 185, 175, 165, 156, 147, 139, 131, 123, 117,
    // Finetune -3
    875, 826, 779, 736, 694, 655, 619, 584, 551, 520, 491, 463, 437, 413, 390, 368, 347, 328, 309,
    292, 276, 260, 245, 232, 219, 206, 195, 184, 174, 164, 155, 146, 138, 130, 123, 116,
    // Finetune -2
    868, 820, 774, 730, 689, 651, 614, 580, 547, 516, 487, 460, 434, 410, 387, 365, 345, 325, 307,
    290, 274, 258, 244, 230, 217, 205, 193, 183, 172, 163, 154, 145, 137, 129, 122, 115,
    // Finetune -1
    862, 814, 768, 725, 684, 646, 610, 575, 543, 513, 484, 457, 431, 407, 384, 363, 342, 323, 305,
    288, 272, 256, 242, 228, 216, 203, 192, 181, 171, 161, 152, 144, 136, 128, 121, 114,
];

/// A word's low twelve bits: a cell's period, or its effect and parameter.
const fn low12(v: u16) -> u16 {
    v & 0x0FFF
}

/// A word as the 68000 compares it, signed.
fn signed(v: u16) -> i16 {
    i16::from_ne_bytes(v.to_ne_bytes())
}

/// A byte as the 68000 tests it, signed.
fn signed_byte(v: u8) -> i8 {
    i8::from_ne_bytes([v])
}

/// A period from the tables, or 0 past their end.
fn table(i: usize) -> u16 {
    PERIODS.get(i).copied().unwrap_or(0)
}

/// ProTracker's vibrato and tremolo sine, half a cycle.
const SINE: [u8; 32] = [
    0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253, 255, 253, 250, 244,
    235, 224, 212, 197, 180, 161, 141, 120, 97, 74, 49, 24,
];

/// How fast `EFx` inverts a loop, by its `x`.
const FUNK: [u8; 16] = [0, 5, 6, 7, 8, 10, 11, 13, 16, 19, 22, 26, 32, 43, 64, 128];

/// A sample's header, as the routine reads it: where it starts in the
/// module, and its length, loop start and loop length in words.
#[derive(Debug, Clone, Copy, Default)]
struct Sample {
    start: usize,
    length: u16,
    finetune: u8,
    volume: u8,
    repeat: u16,
    replen: u16,
}

/// What one channel tells Paula as a tick begins: the period and volume in
/// its registers, whether a note started on this tick, and where in the
/// module's file and for how long; and the loop Paula will play after it.
/// What ProTracker's own replay routine is compared by (IMP-033).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice {
    /// The period register, 0 before any note.
    pub period: u16,
    /// The volume register, 0 to 64.
    pub volume: u8,
    /// Whether a note started — or restarted — on this tick.
    pub started: bool,
    /// Where in the file the last note started, and how many words it
    /// plays before its loop.
    pub start: Option<(usize, u16)>,
    /// Where Paula goes when what is playing ends: a place in the file and
    /// a length in words.
    pub then: (usize, u16),
}

/// One channel: the routine's record of it, and Paula's registers.
#[derive(Debug, Clone, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the routine's flags and Paula's, each one of its own"
)]
struct Channel {
    // The routine's record (its `n_` fields).
    note: u16,
    cmd: u16,
    start: usize,
    length: u16,
    loop_start: usize,
    replen: u16,
    wave_start: usize,
    period: u16,
    finetune: u8,
    volume: u8,
    wanted: u16,
    porta_up: bool,
    porta_speed: u8,
    vib_cmd: u8,
    vib_pos: u8,
    trem_cmd: u8,
    trem_pos: u8,
    wave_control: u8,
    gliss_funk: u8,
    sample_offset: u8,
    funk_offset: u8,
    // Paula's registers, and what it is playing.
    reg_period: u16,
    reg_volume: u8,
    reg_start: usize,
    reg_length: u16,
    block_start: usize,
    block_bytes: usize,
    pos: f64,
    playing: bool,
    /// The note restarted on this tick, and DMA is to start it.
    restart: bool,
    started: bool,
    started_at: Option<(usize, u16)>,
}

impl Channel {
    const fn effect(&self) -> u8 {
        ((self.cmd >> 8) & 0x0F) as u8
    }

    const fn param(&self) -> u8 {
        (self.cmd & 0xFF) as u8
    }

    /// The routine's `mt_PerNop`: the period register set to the period.
    const fn per_nop(&mut self) {
        self.reg_period = self.period;
    }

    /// The routine's `mt_DoRetrig` and a note's start: Paula restarts the
    /// sample from its start for its length.
    const fn restart(&mut self) {
        self.reg_start = self.start;
        self.reg_length = self.length;
        self.restart = true;
        self.started = true;
        self.started_at = Some((self.start, self.length));
    }
}

/// What every channel shares: the module in memory, which `EFx` changes;
/// the slide mask; and the filter.
struct Shared<'a> {
    memory: &'a mut [i8],
    samples: &'a [Sample],
    low_mask: &'a mut u8,
    led: &'a mut bool,
}

/// The routine's `mt_UpdateFunk`: `EFx` inverting the loop a byte at a time.
fn update_funk(ch: &mut Channel, shared: &mut Shared<'_>) {
    let speed = usize::from(ch.gliss_funk >> 4);
    if speed == 0 {
        return;
    }
    ch.funk_offset = ch
        .funk_offset
        .wrapping_add(FUNK.get(speed).copied().unwrap_or(0));
    if ch.funk_offset & 0x80 == 0 {
        return;
    }
    ch.funk_offset = 0;
    let end = ch
        .loop_start
        .saturating_add(usize::from(ch.replen).saturating_mul(2));
    let mut at = ch.wave_start.saturating_add(1);
    if at >= end {
        at = ch.loop_start;
    }
    ch.wave_start = at;
    if let Some(b) = shared.memory.get_mut(at) {
        *b = !*b;
    }
}

/// The routine's `mt_PortaUp`, through the slide mask.
fn porta_up(ch: &mut Channel, shared: &mut Shared<'_>) {
    let by = u16::from(ch.param() & *shared.low_mask);
    *shared.low_mask = 0xFF;
    ch.period = ch.period.wrapping_sub(by);
    if ch.period & 0x0FFF < PERIOD_MIN {
        ch.period = (ch.period & 0xF000) | PERIOD_MIN;
    }
    ch.reg_period = ch.period & 0x0FFF;
}

/// The routine's `mt_PortaDown`, through the slide mask.
fn porta_down(ch: &mut Channel, shared: &mut Shared<'_>) {
    let by = u16::from(ch.param() & *shared.low_mask);
    *shared.low_mask = 0xFF;
    ch.period = ch.period.wrapping_add(by);
    if ch.period & 0x0FFF >= PERIOD_MAX {
        ch.period = (ch.period & 0xF000) | PERIOD_MAX;
    }
    ch.reg_period = ch.period & 0x0FFF;
}

/// The routine's `mt_SetTonePorta`: the note a tone portamento heads for.
fn set_tone_porta(ch: &mut Channel) {
    let note = ch.note & 0x0FFF;
    let base = usize::from(ch.finetune).saturating_mul(37);
    let mut idx = (0..37usize)
        .find(|&i| note >= table(base.saturating_add(i)))
        .unwrap_or(35);
    if ch.finetune & 8 != 0 && idx != 0 {
        idx = idx.saturating_sub(1);
    }
    let wanted = table(base.saturating_add(idx));
    ch.wanted = wanted;
    ch.porta_up = false;
    if wanted == ch.period {
        ch.wanted = 0;
    } else if signed(wanted) < signed(ch.period) {
        ch.porta_up = true;
    }
}

/// The routine's `mt_TonePortNoChange`.
fn tone_porta(ch: &mut Channel) {
    if ch.wanted == 0 {
        return;
    }
    let speed = u16::from(ch.porta_speed);
    if ch.porta_up {
        ch.period = ch.period.wrapping_sub(speed);
        if signed(ch.wanted) >= signed(ch.period) {
            ch.period = ch.wanted;
            ch.wanted = 0;
        }
    } else {
        ch.period = ch.period.wrapping_add(speed);
        if signed(ch.wanted) <= signed(ch.period) {
            ch.period = ch.wanted;
            ch.wanted = 0;
        }
    }
    let mut out = ch.period;
    if ch.gliss_funk & 0x0F != 0 {
        let base = usize::from(ch.finetune).saturating_mul(36);
        let idx = (0..36usize)
            .find(|&i| out >= table(base.saturating_add(i)))
            .unwrap_or(35);
        out = table(base.saturating_add(idx));
    }
    ch.reg_period = out;
}

/// A vibrato or tremolo waveform's value at `pos`, the routine's way: the
/// sine, a ramp signed by `ramp_sign`'s top bit, or a square.
fn wave(kind: u8, pos: u8, ramp_sign: u8) -> u8 {
    let at = (pos >> 2) & 0x1F;
    match kind & 3 {
        0 => SINE.get(usize::from(at)).copied().unwrap_or(0),
        1 => {
            let ramp = at << 3;
            if ramp_sign & 0x80 == 0 { ramp } else { !ramp }
        }
        _ => 255,
    }
}

/// `value` times `depth`, over 2 to the `shift`.
fn scaled(value: u8, depth: u8, shift: u32) -> u16 {
    u16::from(value).saturating_mul(u16::from(depth & 0x0F)) >> shift
}

/// The routine's `mt_Vibrato2`.
fn vibrato(ch: &mut Channel) {
    let delta = scaled(wave(ch.wave_control, ch.vib_pos, ch.vib_pos), ch.vib_cmd, 7);
    ch.reg_period = if ch.vib_pos & 0x80 == 0 {
        ch.period.wrapping_add(delta)
    } else {
        ch.period.wrapping_sub(delta)
    };
    ch.vib_pos = ch.vib_pos.wrapping_add((ch.vib_cmd >> 2) & 0x3C);
}

/// The routine's `mt_Tremolo2`; its ramp is signed by the vibrato's
/// position, as ProTracker's is.
fn tremolo(ch: &mut Channel) {
    let delta = scaled(
        wave(ch.wave_control >> 4, ch.trem_pos, ch.vib_pos),
        ch.trem_cmd,
        6,
    );
    let volume = i32::from(ch.volume);
    let shaken = if ch.trem_pos & 0x80 == 0 {
        volume.saturating_add(i32::from(delta))
    } else {
        volume.saturating_sub(i32::from(delta))
    };
    ch.reg_volume = u8::try_from(shaken.clamp(0, 64)).unwrap_or(0);
    ch.trem_pos = ch.trem_pos.wrapping_add((ch.trem_cmd >> 2) & 0x3C);
}

/// The new speed and depth nibbles of a vibrato or tremolo command, each
/// kept from `old` when the parameter's is 0.
const fn merged(old: u8, param: u8) -> u8 {
    let speed = if param & 0xF0 == 0 {
        old & 0xF0
    } else {
        param & 0xF0
    };
    let low = param & 0x0F;
    let depth = if low == 0 { old & 0x0F } else { param & 0x0F };
    speed | depth
}

/// The routine's `mt_VolumeSlide`, and fine slides by `up` or `down`.
fn volume_up(ch: &mut Channel, by: u8) {
    ch.volume = ch.volume.wrapping_add(by);
    if signed_byte(ch.volume).wrapping_sub(64) >= 0 {
        ch.volume = 64;
    }
    ch.reg_volume = ch.volume;
}

fn volume_down(ch: &mut Channel, by: u8) {
    ch.volume = ch.volume.wrapping_sub(by);
    if signed_byte(ch.volume) < 0 {
        ch.volume = 0;
    }
    ch.reg_volume = ch.volume;
}

fn volume_slide(ch: &mut Channel) {
    let (x, y) = (ch.param() >> 4, ch.param() & 0x0F);
    if x == 0 {
        volume_down(ch, y);
    } else {
        volume_up(ch, x);
    }
}

/// The routine's `mt_Arpeggio`, on tick `counter` of the row.
fn arpeggio(ch: &mut Channel, counter: u32) {
    let step = match counter % 3 {
        0 => {
            ch.reg_period = ch.period;
            return;
        }
        1 => usize::from(ch.param() >> 4),
        _ => usize::from(ch.param() & 0x0F),
    };
    let base = usize::from(ch.finetune).saturating_mul(36);
    if let Some(i) = (0..37usize).find(|&i| ch.period >= table(base.saturating_add(i))) {
        ch.reg_period = table(base.saturating_add(i).saturating_add(step));
    }
}

/// The routine's `mt_SampleOffset`.
fn sample_offset(ch: &mut Channel) {
    if ch.param() != 0 {
        ch.sample_offset = ch.param();
    }
    let words = u16::from(ch.sample_offset) << 7;
    if signed(words) >= signed(ch.length) {
        ch.length = 1;
    } else {
        ch.length = ch.length.wrapping_sub(words);
        ch.start = ch
            .start
            .saturating_add(usize::from(words).saturating_mul(2));
    }
}

/// The routine's `mt_E_Commands`, on tick `counter` of the row.
fn e_command(ch: &mut Channel, shared: &mut Shared<'_>, counter: u32) {
    let (x, y) = (ch.param() >> 4, ch.param() & 0x0F);
    match x {
        0x0 => *shared.led = y & 1 == 0,
        0x1 if counter == 0 => {
            *shared.low_mask = 0x0F;
            porta_up(ch, shared);
        }
        0x2 if counter == 0 => {
            *shared.low_mask = 0x0F;
            porta_down(ch, shared);
        }
        0x3 => ch.gliss_funk = (ch.gliss_funk & 0xF0) | y,
        0x4 => ch.wave_control = (ch.wave_control & 0xF0) | y,
        0x5 => ch.finetune = y,
        0x7 => ch.wave_control = (ch.wave_control & 0x0F) | (y << 4),
        0x9 if y != 0 => {
            let due = if counter == 0 {
                low12(ch.note) == 0
            } else {
                counter.checked_rem(u32::from(y)) == Some(0)
            };
            if due {
                ch.restart();
                ch.reg_period = ch.period;
            }
        }
        0xA if counter == 0 => volume_up(ch, y),
        0xB if counter == 0 => volume_down(ch, y),
        0xC if counter == u32::from(y) => {
            ch.volume = 0;
            ch.reg_volume = 0;
        }
        0xD if counter == u32::from(y) && ch.note != 0 => {
            ch.restart();
            ch.reg_period = ch.period;
        }
        0xF if counter == 0 => {
            ch.gliss_funk = (ch.gliss_funk & 0x0F) | (y << 4);
            if y != 0 {
                update_funk(ch, shared);
            }
        }
        // `E6x` and `EEx` are the song's order, which the walk follows.
        _ => {}
    }
}

/// The routine's `mt_CheckMoreEfx`: a row's first-tick effects.
fn check_more_efx(ch: &mut Channel, shared: &mut Shared<'_>) {
    update_funk(ch, shared);
    match ch.effect() {
        0x9 => sample_offset(ch),
        0xE => e_command(ch, shared, 0),
        0xC => {
            ch.volume = ch.param().min(64);
            ch.reg_volume = ch.volume;
        }
        // Jumps, breaks and speed are the song's order.
        0xB | 0xD | 0xF => {}
        _ => ch.per_nop(),
    }
}

/// The routine's `mt_CheckEfx`: every other tick's effects, `counter` the
/// tick of the row (0 on a delayed row's repeats).
fn check_efx(ch: &mut Channel, shared: &mut Shared<'_>, counter: u32) {
    update_funk(ch, shared);
    if low12(ch.cmd) == 0 {
        ch.per_nop();
        return;
    }
    match ch.effect() {
        0x0 => arpeggio(ch, counter),
        0x1 => porta_up(ch, shared),
        0x2 => porta_down(ch, shared),
        0x3 => {
            if ch.param() != 0 {
                ch.porta_speed = ch.param();
                ch.cmd &= 0xFF00;
            }
            tone_porta(ch);
        }
        0x4 => {
            if ch.param() != 0 {
                ch.vib_cmd = merged(ch.vib_cmd, ch.param());
            }
            vibrato(ch);
        }
        0x5 => {
            tone_porta(ch);
            volume_slide(ch);
        }
        0x6 => {
            vibrato(ch);
            volume_slide(ch);
        }
        0xE => e_command(ch, shared, counter),
        effect => {
            ch.per_nop();
            if effect == 0x7 {
                if ch.param() != 0 {
                    ch.trem_cmd = merged(ch.trem_cmd, ch.param());
                }
                tremolo(ch);
            } else if effect == 0xA {
                volume_slide(ch);
            }
        }
    }
}

/// The routine's `mt_PlayVoice` and what follows it: a channel's cell on a
/// row's first tick.
fn play_voice(ch: &mut Channel, shared: &mut Shared<'_>, cell: &[u8]) {
    if ch.note == 0 && ch.cmd == 0 {
        ch.per_nop();
    }
    ch.note = u16_at(cell, 0).unwrap_or(0);
    ch.cmd = u16_at(cell, 2).unwrap_or(0);
    let number = ((ch.note >> 8) & 0xF0) | ((ch.cmd >> 12) & 0x0F);
    if let Some(s) = usize::from(number)
        .checked_sub(1)
        .and_then(|n| shared.samples.get(n))
    {
        ch.start = s.start;
        ch.length = s.length;
        ch.finetune = s.finetune;
        ch.volume = s.volume;
        ch.replen = s.replen;
        if s.repeat == 0 {
            ch.loop_start = s.start;
        } else {
            ch.loop_start = s
                .start
                .saturating_add(usize::from(s.repeat).saturating_mul(2));
            ch.length = s.repeat.wrapping_add(s.replen);
        }
        ch.wave_start = ch.loop_start;
        ch.reg_volume = ch.volume;
    }
    let period = ch.note & 0x0FFF;
    if period == 0 {
        check_more_efx(ch, shared);
        return;
    }
    match ch.effect() {
        0xE if ch.param() >> 4 == 0x5 => ch.finetune = ch.param() & 0x0F,
        0x3 | 0x5 => {
            set_tone_porta(ch);
            check_more_efx(ch, shared);
            return;
        }
        0x9 => check_more_efx(ch, shared),
        _ => {}
    }
    // The routine's `mt_SetPeriod`: the note at the sample's finetune.
    let idx = (0..37usize).find(|&i| period >= table(i)).unwrap_or(37);
    ch.period = table(
        usize::from(ch.finetune)
            .saturating_mul(36)
            .saturating_add(idx),
    );
    if ch.cmd & 0x0FF0 != 0x0ED0 {
        if ch.wave_control & 0x04 == 0 {
            ch.vib_pos = 0;
        }
        if ch.wave_control & 0x40 == 0 {
            ch.trem_pos = 0;
        }
        ch.restart();
        ch.reg_period = ch.period;
    }
    check_more_efx(ch, shared);
}

/// A module being played.
#[derive(Debug, Clone)]
pub struct Player {
    rate: f64,
    gain: f64,
    /// The module as the routine holds it in memory: each sample's first
    /// four bytes cleared, and `EFx`'s inversions.
    memory: Vec<i8>,
    samples: Vec<Sample>,
    patterns: Vec<u8>,
    orders: Vec<u8>,
    row_bytes: usize,
    channels: Vec<Channel>,
    low_mask: u8,
    speed: u32,
    tempo: u32,
    position: usize,
    row: usize,
    next: (usize, usize),
    tick: u32,
    ticks_in_row: u32,
    /// Frames left in this tick, and the fraction carried to the next.
    frames_left: usize,
    carry: f64,
    seen: HashSet<(usize, usize)>,
    loop_row: Vec<usize>,
    loop_count: Vec<u8>,
    rows_played: usize,
    ended: bool,
    frames_played: u64,
    filters: [Filter; 2],
    led: bool,
    coefficients: Coefficients,
}

/// One output's filters: the fixed one-pole low-pass, and the two-pole
/// LED filter as a Butterworth biquad.
#[derive(Debug, Clone, Copy, Default)]
struct Filter {
    rc: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

/// The coefficients of both filters at a rate.
#[derive(Debug, Clone, Copy)]
struct Coefficients {
    rc: f64,
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coefficients {
    fn at(rate: f64) -> Self {
        let rc = 1.0 - (-2.0 * std::f64::consts::PI * 4420.0 / rate).exp();
        // A Butterworth low-pass by the bilinear transform.
        let k = (std::f64::consts::PI * 3275.0 / rate).tan();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let norm = 1.0 / (1.0 + k / q + k * k);
        let b0 = k * k * norm;
        Self {
            rc,
            b0,
            b1: 2.0 * b0,
            b2: b0,
            a1: 2.0 * (k * k - 1.0) * norm,
            a2: (1.0 - k / q + k * k) * norm,
        }
    }
}

impl Filter {
    fn run(&mut self, x: f64, c: &Coefficients, led: bool) -> f64 {
        self.rc += c.rc * (x - self.rc);
        let x = self.rc;
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        (self.x2, self.x1, self.y2, self.y1) = (self.x1, x, self.y1, y);
        if led { y } else { x }
    }
}

/// An index from a position: never negative.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a position at or past 0 and within a module's length"
)]
fn whole(pos: f64) -> usize {
    pos.max(0.0) as usize
}

/// Bytes Paula plays for a length register. A length of 0 — an empty
/// sample, or a loop of none — is silence here, as trackers treat it: Paula
/// would read 65,536 words of whatever memory follows, which nothing in a
/// module means.
fn bytes_of(words: u16) -> usize {
    usize::from(words).saturating_mul(2)
}

impl Player {
    /// A player for `m`, read from the file's `bytes`, rendering at `rate`
    /// frames a second. None when the song has no positions or `rate` is 0.
    #[must_use]
    pub fn new(bytes: &[u8], m: &Module, rate: u32) -> Option<Self> {
        if rate == 0 || m.orders.is_empty() || m.channels == 0 {
            return None;
        }
        let mut memory: Vec<i8> = bytes.iter().map(|&b| i8::from_ne_bytes([b])).collect();
        let samples: Vec<Sample> = m
            .samples
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let at = 20usize.saturating_add(i.saturating_mul(30));
                let word = |off: usize| u16_at(bytes, at.saturating_add(off)).unwrap_or(0);
                Sample {
                    start: s.start,
                    length: word(22),
                    finetune: u8_at(bytes, at.saturating_add(24)).unwrap_or(0) & 0x0F,
                    volume: u8_at(bytes, at.saturating_add(25)).unwrap_or(0),
                    repeat: word(26),
                    replen: word(28),
                }
            })
            .collect();
        // As the routine starts: each sample's first long cleared.
        for s in &samples {
            for b in memory.iter_mut().skip(s.start).take(4) {
                *b = 0;
            }
        }
        let row_bytes = m.channels.saturating_mul(4);
        let per_side = m.channels.div_ceil(2).max(1);
        #[allow(clippy::cast_precision_loss, reason = "a channel count")]
        let gain = 32767.0 / (128.0 * 64.0 * per_side as f64);
        let mut player = Self {
            rate: f64::from(rate),
            gain,
            memory,
            samples,
            patterns: bytes.get(1084..).unwrap_or(&[]).to_vec(),
            orders: m.orders.clone(),
            row_bytes,
            channels: vec![Channel::default(); m.channels],
            low_mask: 0,
            speed: 6,
            tempo: 125,
            position: 0,
            row: 0,
            next: (0, 0),
            tick: 0,
            ticks_in_row: 0,
            frames_left: 0,
            carry: 0.0,
            seen: HashSet::new(),
            loop_row: vec![0; m.channels],
            loop_count: vec![0; m.channels],
            rows_played: 0,
            ended: false,
            frames_played: 0,
            filters: [Filter::default(); 2],
            led: false,
            coefficients: Coefficients::at(f64::from(rate)),
        };
        player.begin_row();
        player.start_tick();
        Some(player)
    }

    /// Where the song is: its position in the order list, and the row.
    #[must_use]
    pub const fn position(&self) -> (usize, usize) {
        (self.position, self.row)
    }

    /// Frames rendered so far.
    #[must_use]
    pub const fn frames_played(&self) -> u64 {
        self.frames_played
    }

    /// Whether the song has ended: nothing more will be rendered.
    #[must_use]
    pub const fn ended(&self) -> bool {
        self.ended
    }

    /// Each channel as this tick begins.
    #[must_use]
    pub fn voices(&self) -> Vec<Voice> {
        self.channels
            .iter()
            .map(|ch| Voice {
                period: ch.reg_period,
                volume: ch.reg_volume.min(64),
                started: ch.started,
                start: ch.started_at,
                then: (ch.reg_start, ch.reg_length),
            })
            .collect()
    }

    /// Move to the next tick without rendering this one; false, staying
    /// where it is, at the song's end.
    pub fn skip_tick(&mut self) -> bool {
        if self.ended {
            return false;
        }
        self.next_tick();
        !self.ended
    }

    /// Move on `frames` frames unheard, as if they had been rendered — every
    /// note, effect, sample position and filter where it would be — so a
    /// song can be started part-way. How many were passed, fewer only at
    /// the song's end. A song's state is built tick by tick from its start,
    /// so this is the only way into its middle.
    pub fn skip(&mut self, frames: u64) -> u64 {
        let mut scratch = [0i16; 2 * 4096];
        let mut left = frames;
        while left > 0 {
            let want = usize::try_from(left.min(4096)).unwrap_or(4096);
            let done = self.render(scratch.get_mut(..want.saturating_mul(2)).unwrap_or(&mut []));
            left = left.saturating_sub(u64::try_from(done).unwrap_or(0));
            if done < want {
                break;
            }
        }
        frames.saturating_sub(left)
    }

    /// Render up to `out.len() / 2` frames of interleaved left and right
    /// into `out`; how many were rendered, fewer only at the song's end.
    pub fn render(&mut self, out: &mut [i16]) -> usize {
        let mut done = 0usize;
        for frame in out.chunks_exact_mut(2) {
            while self.frames_left == 0 {
                if self.ended {
                    return done;
                }
                self.next_tick();
            }
            let (l, r) = self.mix();
            if let [left, right] = frame {
                *left = l;
                *right = r;
            }
            self.frames_left = self.frames_left.saturating_sub(1);
            done = done.saturating_add(1);
            self.frames_played = self.frames_played.saturating_add(1);
        }
        done
    }

    /// One frame of every channel.
    fn mix(&mut self) -> (i16, i16) {
        let (mut left, mut right) = (0.0f64, 0.0f64);
        for (i, ch) in self.channels.iter_mut().enumerate() {
            if !ch.playing || ch.reg_period == 0 || ch.block_bytes == 0 {
                continue;
            }
            let at = ch.block_start.saturating_add(whole(ch.pos));
            let sample = self.memory.get(at).copied().unwrap_or(0);
            let value = f64::from(sample) * f64::from(ch.reg_volume.min(64));
            // Channels 1 and 4 left, 2 and 3 right, and on in fours.
            if matches!(i % 4, 0 | 3) {
                left += value;
            } else {
                right += value;
            }
            ch.pos += PAULA_CLOCK / f64::from(ch.reg_period) / self.rate;
            #[allow(clippy::cast_precision_loss, reason = "a block's length")]
            let mut end = ch.block_bytes as f64;
            // At the block's end Paula reloads its registers: the loop.
            while ch.pos >= end {
                ch.pos -= end;
                ch.block_start = ch.reg_start;
                ch.block_bytes = bytes_of(ch.reg_length);
                if ch.block_bytes == 0 {
                    // A loop of nothing: silence until the next note.
                    ch.pos = 0.0;
                    break;
                }
                #[allow(clippy::cast_precision_loss, reason = "a block's length")]
                let next = ch.block_bytes as f64;
                end = next;
            }
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "clamped to the range of an i16 first"
        )]
        let to = |v: f64| (v * self.gain).round().clamp(-32768.0, 32767.0) as i16;
        let c = self.coefficients;
        let [fl, fr] = &mut self.filters;
        (
            to(fl.run(left, &c, self.led)),
            to(fr.run(right, &c, self.led)),
        )
    }

    /// Run `f` on channel `c` with what every channel shares.
    fn with_channel(&mut self, c: usize, f: impl FnOnce(&mut Channel, &mut Shared<'_>)) {
        let Some(ch) = self.channels.get_mut(c) else {
            return;
        };
        let mut shared = Shared {
            memory: &mut self.memory,
            samples: &self.samples,
            low_mask: &mut self.low_mask,
            led: &mut self.led,
        };
        f(ch, &mut shared);
    }

    /// Paula starts what each channel restarted on this tick; and, on a
    /// row's first tick, the routine's `mt_SetDMA` sets every channel's
    /// registers to its loop.
    fn start_dma(&mut self, row: bool) {
        for ch in &mut self.channels {
            if ch.restart {
                ch.restart = false;
                ch.playing = true;
                ch.block_start = ch.reg_start;
                ch.block_bytes = bytes_of(ch.reg_length);
                ch.pos = 0.0;
                ch.reg_start = ch.loop_start;
                ch.reg_length = ch.replen;
            }
            if row {
                ch.reg_start = ch.loop_start;
                ch.reg_length = ch.replen;
            }
        }
    }

    /// The tick after this one: the next of this row, or the next row's
    /// first.
    fn next_tick(&mut self) {
        for ch in &mut self.channels {
            ch.started = false;
        }
        self.tick = self.tick.saturating_add(1);
        if self.tick >= self.ticks_in_row {
            (self.position, self.row) = self.next;
            self.tick = 0;
            self.begin_row();
            if self.ended {
                return;
            }
        } else {
            let counter = self.tick.checked_rem(self.speed.max(1)).unwrap_or(0);
            for c in 0..self.channels.len() {
                self.with_channel(c, |ch, shared| check_efx(ch, shared, counter));
            }
            self.start_dma(false);
        }
        self.start_tick();
    }

    /// The frames this tick lasts: 2.5 / tempo seconds, the fractions
    /// carried so the song keeps time.
    fn start_tick(&mut self) {
        let exact = self.rate * 2.5 / f64::from(self.tempo.max(1)) + self.carry;
        let frames = exact.floor();
        self.carry = exact - frames;
        self.frames_left = whole(frames);
    }

    /// A row's first tick: each channel's cell as the routine plays it, and
    /// which row comes after, as the walk orders it. Ends the song at the
    /// end of the order list or at a row played before.
    fn begin_row(&mut self) {
        let Some(&pattern) = self.orders.get(self.position) else {
            self.ended = true;
            return;
        };
        let counting = self.loop_count.iter().any(|&c| c > 0);
        if self.rows_played >= MAX_ROWS
            || (!counting && !self.seen.insert((self.position, self.row)))
        {
            self.ended = true;
            return;
        }
        self.rows_played = self.rows_played.saturating_add(1);
        let at = usize::from(pattern)
            .saturating_mul(ROWS)
            .saturating_add(self.row)
            .saturating_mul(self.row_bytes);
        let cells = self
            .patterns
            .get(at..at.saturating_add(self.row_bytes))
            .unwrap_or(&[])
            .to_vec();
        let (mut jump, mut breaks, mut delay) = (None, None, 0u32);
        let mut loop_to = None;
        for (c, cell) in cells.chunks_exact(4).enumerate() {
            self.with_channel(c, |ch, shared| play_voice(ch, shared, cell));
            let effect = u8_at(cell, 2).unwrap_or(0) & 0x0F;
            let param = u8_at(cell, 3).unwrap_or(0);
            let (x, y) = (param >> 4, param & 0x0F);
            match effect {
                0xB => jump = Some(usize::from(param)),
                0xD => {
                    // Two decimal digits, not a byte.
                    let target = usize::from(x)
                        .saturating_mul(10)
                        .saturating_add(usize::from(y));
                    breaks = Some(if target < ROWS { target } else { 0 });
                }
                0xE if x == 0x6 => {
                    if y == 0 {
                        if let Some(r) = self.loop_row.get_mut(c) {
                            *r = self.row;
                        }
                    } else if let (Some(count), Some(&from)) =
                        (self.loop_count.get_mut(c), self.loop_row.get(c))
                    {
                        if *count == 0 {
                            *count = y;
                            loop_to = Some(from);
                        } else {
                            *count = count.saturating_sub(1);
                            if *count > 0 {
                                loop_to = Some(from);
                            }
                        }
                    }
                }
                0xE if x == 0xE => delay = u32::from(y),
                // `F00` sets nothing, as the walk passes it over.
                0xF if param > 0 => {
                    if param < 0x20 {
                        self.speed = u32::from(param);
                    } else {
                        self.tempo = u32::from(param);
                    }
                }
                _ => {}
            }
        }
        self.start_dma(true);
        self.ticks_in_row = self.speed.max(1).saturating_mul(delay.saturating_add(1));
        self.next = if let Some(r) = loop_to {
            (self.position, r)
        } else {
            match (jump, breaks) {
                (Some(p), b) => (p, b.unwrap_or(0)),
                (None, Some(b)) => (self.position.saturating_add(1), b),
                (None, None) => {
                    let r = self.row.saturating_add(1);
                    if r == ROWS {
                        (self.position.saturating_add(1), 0)
                    } else {
                        (self.position, r)
                    }
                }
            }
        };
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::disallowed_methods,
    reason = "tests over modules they build by hand rather than with the helpers that read \
              them (C-001's exception)"
)]
mod tests {
    use super::*;
    use crate::tracker;

    /// One cell: note period, sample number, effect and parameter.
    type Cell = (u16, u8, u8, u8);

    /// A four-channel module of one pattern whose rows are `rows` — (row,
    /// channel, cell) — ending with a jump back to the start on row 63, and
    /// two samples: 1, 1,000 bytes of 100, not looping; and 2, 64 bytes of
    /// 100 looping whole.
    fn module(rows: &[(usize, usize, Cell)]) -> Vec<u8> {
        let mut m = vec![0u8; 1084];
        m[..4].copy_from_slice(b"test");
        for (at, len, repeat) in [(20usize, 1000u16, 1u16), (50, 64, 32)] {
            m[at + 22..at + 24].copy_from_slice(&(len / 2).to_be_bytes());
            m[at + 25] = 64;
            if repeat > 1 {
                m[at + 28..at + 30].copy_from_slice(&repeat.to_be_bytes());
            } else {
                m[at + 28..at + 30].copy_from_slice(&1u16.to_be_bytes());
            }
        }
        m[950] = 1;
        m[1080..1084].copy_from_slice(b"M.K.");
        let mut pattern = vec![0u8; 1024];
        for &(row, ch, (period, sample, effect, param)) in rows {
            let at = row * 16 + ch * 4;
            pattern[at] = (sample & 0xF0) | (period >> 8) as u8;
            pattern[at + 1] = period as u8;
            pattern[at + 2] = ((sample & 0x0F) << 4) | effect;
            pattern[at + 3] = param;
        }
        m.extend(pattern);
        m.extend([100u8; 1000]);
        m.extend([100u8; 64]);
        m
    }

    fn player(bytes: &[u8], rate: u32) -> Player {
        Player::new(bytes, &tracker::parse(bytes).unwrap(), rate).unwrap()
    }

    /// Channel `c`'s period and volume as each of the next `n` ticks begins.
    fn ticks(p: &mut Player, c: usize, n: usize) -> Vec<(u16, u8)> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.push((p.channels[c].reg_period, p.channels[c].reg_volume));
            let mut buf = vec![0i16; 2 * p.frames_left.max(1)];
            let frames = p.frames_left;
            p.render(&mut buf[..2 * frames]);
            p.frames_left = 0;
            p.next_tick();
        }
        out
    }

    fn periods(t: &[(u16, u8)]) -> Vec<u16> {
        t.iter().map(|x| x.0).collect()
    }

    fn volumes(t: &[(u16, u8)]) -> Vec<u8> {
        t.iter().map(|x| x.1).collect()
    }

    #[test]
    fn the_song_plays_as_long_as_the_walk_says_and_then_ends() {
        // Tempo 130 and speed 3, a break from row 4 to the next position —
        // there is none, so the song ends there. At 1,000 frames a second a
        // tick is 19.23 frames: the fractions are carried, or the song runs
        // short.
        let bytes = module(&[
            (0, 0, (0, 0, 0xF, 130)),
            (1, 0, (0, 0, 0xF, 3)),
            (4, 1, (0, 0, 0xD, 0)),
        ]);
        let m = tracker::parse(&bytes).unwrap();
        let mut p = player(&bytes, 1000);
        let mut buf = vec![0i16; 2 * 100_000];
        let n = p.render(&mut buf);
        let expected = m.seconds * 1000.0;
        assert!((n as f64 - expected).abs() < 1.0, "{n} frames, {expected}");
        assert!(p.ended());
        assert_eq!(p.render(&mut buf), 0);
        assert_eq!(p.frames_played(), n as u64);
    }

    #[test]
    fn a_note_plays_at_paulas_rate_on_its_own_side() {
        // Sample 1, 1,000 bytes, at C-2 on channel 1: 996 / 8,287 seconds
        // on the left — the routine clears each sample's first four bytes
        // when it starts — and nothing on the right; then the same on
        // channel 2.
        for (ch, side) in [(0usize, 0usize), (1, 1), (2, 1), (3, 0)] {
            let bytes = module(&[(0, ch, (428, 1, 0, 0))]);
            let mut p = player(&bytes, 48_000);
            let mut buf = vec![0i16; 2 * 48_000];
            p.render(&mut buf);
            let heard: Vec<i16> = buf.chunks_exact(2).map(|f| f[side]).collect();
            assert!(
                buf.chunks_exact(2).all(|f| f[1 - side] == 0),
                "channel {ch}"
            );
            let loud = heard.iter().filter(|&&v| v > 3000).count() as f64;
            let expected = 996.0 / (PAULA_CLOCK / 428.0) * 48_000.0;
            assert!(
                (loud - expected).abs() < 15.0,
                "channel {ch}: {loud} frames, {expected}"
            );
            // Full volume, two channels a side: 100/128 of half scale.
            let peak = *heard.iter().max().unwrap();
            assert!((i32::from(peak) - 12_800).abs() < 200, "{peak}");
        }
        // An octave up, half as long.
        let bytes = module(&[(0, 0, (214, 1, 0, 0))]);
        let mut p = player(&bytes, 48_000);
        let mut buf = vec![0i16; 2 * 48_000];
        p.render(&mut buf);
        let loud = buf.chunks_exact(2).filter(|f| f[0] > 3000).count() as f64;
        assert!(
            (loud - 996.0 / (PAULA_CLOCK / 214.0) * 48_000.0).abs() < 15.0,
            "{loud}"
        );
    }

    #[test]
    fn arpeggio_and_slides_move_the_period_tick_by_tick() {
        let bytes = module(&[
            (0, 0, (428, 2, 0x0, 0x47)),
            (1, 0, (428, 2, 0x1, 2)),
            (2, 0, (428, 2, 0x2, 3)),
            (3, 0, (428, 2, 0, 0)),
            (4, 0, (214, 0, 0x3, 16)),
            (5, 0, (0, 0, 0x3, 0)),
            (6, 0, (428, 2, 0xE, 0x13)),
            (7, 0, (0, 0, 0xE, 0x24)),
        ]);
        let mut p = player(&bytes, 1000);
        // C-2, E-2, G-2, and round again.
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 339, 285, 428, 339, 285]
        );
        // Up by 2 a tick after the first — but the song's first slide moves
        // by nothing, as the routine's slide mask starts at 0 — then down
        // by 3.
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 428, 426, 424, 422, 420]
        );
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 431, 434, 437, 440, 443]
        );
        ticks(&mut p, 0, 6);
        // Towards 214 by 16 a tick, without restarting, and on at the same
        // speed in the next row; then it stops there.
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 412, 396, 380, 364, 348]
        );
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [348, 332, 316, 300, 284, 268]
        );
        // Fine slides, once, on the first tick: up 3, then down 4.
        assert_eq!(periods(&ticks(&mut p, 0, 6)), [425; 6]);
        assert_eq!(periods(&ticks(&mut p, 0, 6)), [429; 6]);
    }

    #[test]
    fn a_tone_portamento_stops_at_its_note() {
        let bytes = module(&[(0, 0, (428, 2, 0, 0)), (1, 0, (404, 0, 0x3, 10))]);
        let mut p = player(&bytes, 1000);
        ticks(&mut p, 0, 6);
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 418, 408, 404, 404, 404]
        );
    }

    #[test]
    fn vibrato_swings_the_period_by_protrackers_sine() {
        let bytes = module(&[(0, 0, (428, 2, 0x4, 0x48))]);
        let mut p = player(&bytes, 1000);
        // Depth 8: the sine's 0, 97, 180, 235 and 255, times 8, over 128.
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 428, 434, 439, 442, 443]
        );
    }

    #[test]
    fn volume_is_set_slid_cut_and_shaken() {
        let bytes = module(&[
            (0, 0, (428, 2, 0xC, 48)),
            (1, 0, (0, 0, 0xA, 0x04)),
            (2, 0, (0, 0, 0xA, 0x50)),
            (3, 0, (0, 0, 0xE, 0xC2)),
            (4, 0, (428, 2, 0x7, 0x44)),
            (5, 0, (0, 0, 0xE, 0xA3)),
            (6, 0, (0, 0, 0xE, 0xB7)),
        ]);
        let mut p = player(&bytes, 1000);
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [48; 6]);
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [48, 44, 40, 36, 32, 28]);
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [28, 33, 38, 43, 48, 53]);
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [53, 53, 0, 0, 0, 0]);
        // Tremolo on full volume rises no higher.
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [64, 64, 64, 64, 64, 64]);
        assert_eq!(
            volumes(&ticks(&mut p, 0, 6)),
            [64; 6],
            "fine up stops at 64"
        );
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [57; 6]);
    }

    #[test]
    fn tremolo_below_full_volume_shakes_it() {
        let bytes = module(&[(0, 0, (428, 2, 0xC, 32)), (1, 0, (0, 0, 0x7, 0x44))]);
        let mut p = player(&bytes, 1000);
        ticks(&mut p, 0, 6);
        // Depth 4: the sine's 0, 97, 180, 235 and 255, times 4, over 64.
        assert_eq!(volumes(&ticks(&mut p, 0, 6)), [32, 32, 38, 43, 46, 47]);
    }

    #[test]
    fn a_delayed_note_waits_and_an_offset_starts_inside_the_sample() {
        let bytes = module(&[(0, 0, (428, 1, 0xE, 0xD3)), (1, 1, (428, 1, 0x9, 0x02))]);
        let mut p = player(&bytes, 1000);
        let mut playing = Vec::new();
        for _ in 0..6 {
            playing.push(p.channels[0].playing);
            ticks(&mut p, 0, 1);
        }
        assert_eq!(playing, [false, false, false, true, true, true]);
        // Two pages of 256 in, of sample 1's 1,000 — 500 words, from byte
        // 2,108 of the file — with 244 words to play.
        assert_eq!(p.voices()[1].start, Some((2108 + 512, 244)));
    }

    #[test]
    fn a_looping_sample_keeps_playing_and_a_one_shot_stops() {
        let bytes = module(&[(0, 0, (428, 2, 0, 0)), (0, 1, (428, 1, 0, 0))]);
        let mut p = player(&bytes, 48_000);
        let mut buf = vec![0i16; 2 * 24_000];
        p.render(&mut buf);
        // Half a second on: the 64-byte loop still sounds on the left, the
        // 1,000-byte one-shot (0.12 seconds) is long over on the right.
        // The one-shot ends in a loop of its first word, which the routine
        // cleared: silence.
        // (The loop's first four bytes are cleared too, so the loudest of
        // a stretch is taken, not one frame.)
        let late = &buf[2 * 22_000..2 * 24_000];
        assert!(late.chunks_exact(2).map(|f| f[0]).max().unwrap() > 3000);
        assert!(late.chunks_exact(2).all(|f| f[1] == 0));
        assert_eq!(p.voices()[1].then, (2108, 1));
    }

    #[test]
    fn the_led_filter_softens_what_e00_turns_it_on_for() {
        // A square wave from two notes a tick apart is not needed: the same
        // note, with the filter off and then on, and the first frames after
        // it starts — the filter rises more slowly.
        let rise = |effect: u8, param: u8| {
            let bytes = module(&[(0, 0, (428, 2, effect, param))]);
            let mut p = player(&bytes, 48_000);
            // Past the first four bytes, which the routine clears.
            let mut buf = vec![0i16; 2 * 40];
            p.render(&mut buf);
            buf[2 * 30]
        };
        assert!(rise(0xE, 0x00) < rise(0xE, 0x01));
    }

    #[test]
    fn a_song_skipped_part_way_plays_on_exactly_as_if_played_through() {
        // Notes, a slide and a loop, so there is state to carry.
        let bytes = module(&[
            (0, 0, (428, 2, 0x1, 0x02)),
            (2, 1, (214, 1, 0x4, 0x48)),
            (5, 2, (320, 2, 0xA, 0x02)),
        ]);
        let mut through = player(&bytes, 8000);
        // 64 rows at speed 6, tempo 125: 61,440 frames at 8,000.
        let mut all = vec![0i16; 2 * 70_000];
        let n = through.render(&mut all);
        let mut skipped = player(&bytes, 8000);
        assert_eq!(skipped.skip(7_777), 7_777);
        assert_eq!(skipped.frames_played(), 7_777);
        let mut rest = vec![0i16; 2 * 70_000];
        let m = skipped.render(&mut rest);
        assert_eq!(m, n - 7_777);
        assert_eq!(
            rest[..2 * m],
            all[2 * 7_777..2 * n],
            "the same frames, to the byte"
        );
        // Past the end: as far as it goes.
        let mut far = player(&bytes, 8000);
        assert_eq!(far.skip(1 << 40), n as u64);
        assert!(far.ended());
    }

    #[test]
    fn an_empty_sample_is_silent() {
        // Sample 3 has no length and no loop: Paula would read 65,536 words
        // of whatever follows; a tracker plays nothing, and so does this.
        let bytes = module(&[(0, 0, (428, 3, 0, 0))]);
        let mut p = player(&bytes, 48_000);
        assert!(p.voices()[0].started);
        let mut buf = vec![0i16; 2 * 4800];
        p.render(&mut buf);
        assert!(buf.iter().all(|&v| v == 0));
    }

    #[test]
    fn nothing_to_play_is_refused() {
        let bytes = module(&[]);
        let mut m = tracker::parse(&bytes).unwrap();
        assert!(Player::new(&bytes, &m, 0).is_none());
        m.orders.clear();
        assert!(Player::new(&bytes, &m, 48_000).is_none());
    }
}
