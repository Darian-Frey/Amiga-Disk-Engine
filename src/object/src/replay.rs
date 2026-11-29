//! Playing a ProTracker module (F-033): the song, as ProTracker plays it on
//! a PAL Amiga, rendered as 16-bit stereo.
//!
//! The song is sequenced as [`tracker`]'s walk sequences it — speed and
//! tempo, position jumps, pattern breaks, loops and delays, ending at the end
//! of the order list or at a row played before — so it plays for as long as
//! the module's fields say, the length the corpus test checks against
//! libopenmpt. Each row sets notes, instruments and effects on tick 0; the
//! slides, vibrato, tremolo, arpeggio, retriggers, cuts and delays run on the
//! ticks after.
//!
//! Each channel plays its sample as Paula did: one sample value held until
//! the next, at the PAL clock divided by the period, with no interpolation;
//! channels 1 and 4 on the left, 2 and 3 on the right, as the Amiga's
//! outputs were wired. A sample plays to its loop's end and then repeats its
//! loop, or stops at its end if it has none. Both outputs then pass through
//! the Amiga 500's filters: its fixed low-pass, a resistor and capacitor
//! at 4,420 Hz, and the "LED" filter, two poles at 3,275 Hz, which `E00`
//! turns on and `E01` off.
//!
//! Not played: `E3x` glissando, `EFx` funk repeat, and `8xx` and `E8x`, which
//! ProTracker gave no meaning. Periods for finetunes other than 0 are
//! computed — the note's period divided by 2 to the power of an eighth of a
//! semitone — rather than copied from ProTracker's tables, which round them
//! the same way.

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

/// ProTracker's periods for finetune 0, C-1 to B-3.
const NOTES: [u16; 36] = [
    856, 808, 762, 720, 678, 640, 604, 570, 538, 508, 480, 453, 428, 404, 381, 360, 339, 320, 302,
    285, 269, 254, 240, 226, 214, 202, 190, 180, 170, 160, 151, 143, 135, 127, 120, 113,
];

/// ProTracker's vibrato and tremolo sine, half a cycle.
const SINE: [u8; 32] = [
    0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253, 255, 253, 250, 244,
    235, 224, 212, 197, 180, 161, 141, 120, 97, 74, 49, 24,
];

/// One instrument, as it is played.
#[derive(Debug, Clone, Default)]
struct Instrument {
    data: Vec<i8>,
    /// Where it stops, or wraps: its end, or its loop's end.
    end: usize,
    /// Where a loop starts again, if it loops.
    loop_start: Option<usize>,
    volume: u8,
    finetune: i8,
}

/// One channel's state.
#[derive(Debug, Clone, Default)]
struct Channel {
    instrument: Option<usize>,
    playing: bool,
    pos: f64,
    period: u16,
    out_period: u16,
    volume: u8,
    out_volume: u8,
    finetune: i8,
    effect: u8,
    param: u8,
    porta_speed: u8,
    porta_target: u16,
    vib_speed: u8,
    vib_depth: u8,
    vib_pos: u8,
    vib_wave: u8,
    trem_speed: u8,
    trem_depth: u8,
    trem_pos: u8,
    trem_wave: u8,
    offset: u8,
    /// A note held back by `EDx`: its period, at tick `x`.
    delayed: Option<(u16, u32)>,
    loop_row: usize,
    loop_count: u8,
}

/// A module being played.
#[derive(Debug, Clone)]
pub struct Player {
    rate: f64,
    gain: f64,
    instruments: Vec<Instrument>,
    /// Periods for each finetune, -8 to 7, and each of the 36 notes.
    periods: Vec<[u16; 36]>,
    patterns: Vec<u8>,
    orders: Vec<u8>,
    row_bytes: usize,
    channels: Vec<Channel>,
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

/// An index into a sample from a position in it: never negative, and never
/// beyond what `f64` holds exactly for a sample's length.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a position at or past 0 and below a sample's length"
)]
fn whole(pos: f64) -> usize {
    pos.max(0.0) as usize
}

/// `value` from 0 to 255 scaled by `depth` over `shift` bits, as ProTracker
/// scales its vibrato and tremolo.
fn scaled(value: u8, depth: u8, shift: u32) -> u16 {
    u16::from(value).saturating_mul(u16::from(depth)) >> shift
}

/// The waveform's value at `pos`, 0 to 63, and whether it is the falling half.
fn wave(kind: u8, pos: u8) -> (u8, bool) {
    let p = pos & 0x3F;
    let half = p & 0x20 != 0;
    let at = p & 0x1F;
    let value = match kind & 3 {
        0 => SINE.get(usize::from(at)).copied().unwrap_or(0),
        1 => {
            let ramp = at.saturating_mul(8);
            if half {
                255u8.saturating_sub(ramp)
            } else {
                ramp
            }
        }
        _ => 255,
    };
    (value, half)
}

impl Player {
    /// A player for `m`, read from the file's `bytes`, rendering at `rate`
    /// frames a second. None when the song has no positions or `rate` is 0.
    #[must_use]
    pub fn new(bytes: &[u8], m: &Module, rate: u32) -> Option<Self> {
        if rate == 0 || m.orders.is_empty() || m.channels == 0 {
            return None;
        }
        let instruments = m
            .samples
            .iter()
            .map(|s| {
                let end = s.start.saturating_add(s.length).min(bytes.len());
                let data: Vec<i8> = bytes
                    .get(s.start.min(end)..end)
                    .unwrap_or(&[])
                    .iter()
                    .map(|&b| i8::from_ne_bytes([b]))
                    .collect();
                let (at, len) = s.repeat;
                let loop_end = at.saturating_add(len);
                let looped = s.loops() && loop_end <= data.len() && at < loop_end;
                Instrument {
                    end: if looped { loop_end } else { data.len() },
                    loop_start: looped.then_some(at),
                    data,
                    volume: s.volume,
                    finetune: s.finetune,
                }
            })
            .collect();
        let periods = (-8i8..8)
            .map(|ft| {
                let mut row = [0u16; 36];
                for (out, &p) in row.iter_mut().zip(NOTES.iter()) {
                    let tuned = f64::from(p) * (-f64::from(ft) / 96.0).exp2();
                    // 100 to 1,000: a period always fits.
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a period between 100 and 1,000"
                    )]
                    let rounded = tuned.round() as u16;
                    *out = rounded;
                }
                row
            })
            .collect();
        let row_bytes = m.channels.saturating_mul(4);
        let per_side = m.channels.div_ceil(2).max(1);
        #[allow(clippy::cast_precision_loss, reason = "a channel count")]
        let gain = 32767.0 / (128.0 * 64.0 * per_side as f64);
        let mut player = Self {
            rate: f64::from(rate),
            gain,
            instruments,
            periods,
            patterns: bytes.get(1084..).unwrap_or(&[]).to_vec(),
            orders: m.orders.clone(),
            row_bytes,
            channels: vec![Channel::default(); m.channels],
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
            if !ch.playing || ch.out_period == 0 {
                continue;
            }
            let Some(ins) = ch.instrument.and_then(|n| self.instruments.get(n)) else {
                continue;
            };
            let Some(&sample) = ins.data.get(whole(ch.pos)) else {
                ch.playing = false;
                continue;
            };
            let value = f64::from(sample) * f64::from(ch.out_volume);
            // Channels 1 and 4 left, 2 and 3 right, and on in fours.
            if matches!(i % 4, 0 | 3) {
                left += value;
            } else {
                right += value;
            }
            ch.pos += PAULA_CLOCK / f64::from(ch.out_period) / self.rate;
            #[allow(clippy::cast_precision_loss, reason = "a sample's length")]
            let end = ins.end as f64;
            if ch.pos >= end {
                match ins.loop_start {
                    #[allow(clippy::cast_precision_loss, reason = "a sample's length")]
                    Some(start) => {
                        let start = start as f64;
                        let len = end - start;
                        ch.pos = start + (ch.pos - end) % len;
                    }
                    None => ch.playing = false,
                }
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

    /// The tick after this one: the next of this row, or the next row's
    /// first.
    fn next_tick(&mut self) {
        self.tick = self.tick.saturating_add(1);
        if self.tick >= self.ticks_in_row {
            (self.position, self.row) = self.next;
            self.tick = 0;
            self.begin_row();
            if self.ended {
                return;
            }
        } else {
            self.tick_effects();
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

    /// The period of note `idx` at `finetune`.
    fn period_of(&self, idx: usize, finetune: i8) -> Option<u16> {
        let ft = usize::try_from(i16::from(finetune).saturating_add(8)).ok()?;
        self.periods.get(ft)?.get(idx).copied()
    }

    /// The note a finetune-0 period names, as ProTracker finds it: the first
    /// of its periods at or below it.
    fn note_of(&self, period: u16, finetune: i8) -> Option<usize> {
        let ft = usize::try_from(i16::from(finetune).saturating_add(8)).ok()?;
        self.periods.get(ft)?.iter().position(|&p| p <= period)
    }

    /// `period`, written for finetune 0, at `finetune`.
    fn tuned(&self, period: u16, finetune: i8) -> u16 {
        NOTES
            .iter()
            .position(|&p| p <= period)
            .and_then(|idx| self.period_of(idx, finetune))
            .unwrap_or(period)
    }

    /// Start channel `c`'s note at `period`.
    fn trigger(&mut self, c: usize, period: u16) {
        let Some(ch) = self.channels.get_mut(c) else {
            return;
        };
        ch.period = period;
        ch.out_period = period;
        ch.pos = 0.0;
        ch.playing = ch.instrument.is_some();
        if ch.vib_wave & 4 == 0 {
            ch.vib_pos = 0;
        }
        if ch.trem_wave & 4 == 0 {
            ch.trem_pos = 0;
        }
        if ch.effect == 0x9 {
            let ins = ch.instrument.and_then(|n| self.instruments.get(n));
            let offset = usize::from(ch.offset).saturating_mul(256);
            match ins {
                Some(i) if offset < i.data.len() => {
                    #[allow(clippy::cast_precision_loss, reason = "a sample's length")]
                    let at = offset as f64;
                    ch.pos = at;
                }
                Some(i) => match i.loop_start {
                    #[allow(clippy::cast_precision_loss, reason = "a sample's length")]
                    Some(start) => ch.pos = start as f64,
                    None => ch.playing = false,
                },
                None => {}
            }
        }
    }

    /// A row's first tick: its notes, instruments and first-tick effects,
    /// and which row comes after it. Ends the song at the end of the order
    /// list or at a row played before.
    #[allow(
        clippy::too_many_lines,
        reason = "every first-tick effect, in ProTracker's order"
    )]
    fn begin_row(&mut self) {
        let Some(&pattern) = self.orders.get(self.position) else {
            self.ended = true;
            return;
        };
        let counting = self.channels.iter().any(|c| c.loop_count > 0);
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
        for c in 0..self.channels.len() {
            let base = c.saturating_mul(4);
            let b0 = u8_at(&cells, base).unwrap_or(0);
            let b2 = u8_at(&cells, base.saturating_add(2)).unwrap_or(0);
            let number = (b0 & 0xF0) | (b2 >> 4);
            let period = u16_at(&cells, base).unwrap_or(0) & 0x0FFF;
            let effect = b2 & 0x0F;
            let param = u8_at(&cells, base.saturating_add(3)).unwrap_or(0);
            let (x, y) = (param >> 4, param & 0x0F);

            let instrument = usize::from(number)
                .checked_sub(1)
                .and_then(|n| self.instruments.get(n).map(|i| (n, i.volume, i.finetune)));
            let Some(ch) = self.channels.get_mut(c) else {
                continue;
            };
            // The last effect's vibrato and tremolo leave the period and
            // volume they changed.
            ch.out_period = ch.period;
            ch.out_volume = ch.volume;
            ch.effect = effect;
            ch.param = param;
            // A delayed note the last row's speed never reached is dropped.
            ch.delayed = None;
            if let Some((n, volume, finetune)) = instrument {
                ch.instrument = Some(n);
                ch.volume = volume;
                ch.out_volume = volume;
                ch.finetune = finetune;
            }
            if effect == 0xE && x == 0x5 {
                ch.finetune = i8::try_from(y)
                    .unwrap_or(0)
                    .wrapping_sub(if y > 7 { 16 } else { 0 });
            }
            if effect == 0x9 && param != 0 {
                ch.offset = param;
            }
            let finetune = ch.finetune;
            if period != 0 {
                let tuned = self.tuned(period, finetune);
                let Some(ch) = self.channels.get_mut(c) else {
                    continue;
                };
                if matches!(effect, 0x3 | 0x5) {
                    ch.porta_target = tuned;
                } else if effect == 0xE && x == 0xD && y > 0 {
                    ch.delayed = Some((tuned, u32::from(y)));
                } else {
                    self.trigger(c, tuned);
                }
            }
            let Some(ch) = self.channels.get_mut(c) else {
                continue;
            };
            match effect {
                0x3 if param != 0 => ch.porta_speed = param,
                0x4 => {
                    if x != 0 {
                        ch.vib_speed = x;
                    }
                    if y != 0 {
                        ch.vib_depth = y;
                    }
                }
                0x7 => {
                    if x != 0 {
                        ch.trem_speed = x;
                    }
                    if y != 0 {
                        ch.trem_depth = y;
                    }
                }
                0xB => jump = Some(usize::from(param)),
                0xC => {
                    ch.volume = param.min(64);
                    ch.out_volume = ch.volume;
                }
                0xD => {
                    // Two decimal digits, not a byte.
                    let target = usize::from(x)
                        .saturating_mul(10)
                        .saturating_add(usize::from(y));
                    breaks = Some(if target < ROWS { target } else { 0 });
                }
                0xE => match x {
                    0x0 => self.led = y == 0,
                    0x1 => ch.period = ch.period.saturating_sub(u16::from(y)).max(PERIOD_MIN),
                    0x2 => ch.period = ch.period.saturating_add(u16::from(y)).min(PERIOD_MAX),
                    0x4 => ch.vib_wave = y,
                    0x6 => {
                        if y == 0 {
                            ch.loop_row = self.row;
                        } else if ch.loop_count == 0 {
                            ch.loop_count = y;
                            loop_to = Some(ch.loop_row);
                        } else {
                            ch.loop_count = ch.loop_count.saturating_sub(1);
                            if ch.loop_count > 0 {
                                loop_to = Some(ch.loop_row);
                            }
                        }
                    }
                    0x7 => ch.trem_wave = y,
                    0xA => ch.volume = ch.volume.saturating_add(y).min(64),
                    0xB => ch.volume = ch.volume.saturating_sub(y),
                    0xC if y == 0 => ch.volume = 0,
                    0xE => delay = u32::from(y),
                    _ => {}
                },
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
            if let Some(ch) = self.channels.get_mut(c) {
                if matches!(effect, 0xE) && matches!(x, 0x1 | 0x2 | 0xA | 0xB | 0xC) {
                    ch.out_period = ch.period;
                    ch.out_volume = ch.volume;
                }
                if effect == 0x0 && param != 0 {
                    ch.out_period = ch.period;
                }
            }
        }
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

    /// The effects that run on every tick after a row's first.
    fn tick_effects(&mut self) {
        let speed = self.speed.max(1);
        let tick = self.tick;
        let in_row = tick.checked_rem(speed).unwrap_or(0);
        for c in 0..self.channels.len() {
            let Some(ch) = self.channels.get(c) else {
                continue;
            };
            let (effect, param) = (ch.effect, ch.param);
            let (x, y) = (param >> 4, param & 0x0F);
            if let Some((period, at)) = ch.delayed {
                if in_row == at {
                    if let Some(ch) = self.channels.get_mut(c) {
                        ch.delayed = None;
                    }
                    self.trigger(c, period);
                }
            }
            if effect == 0x0 && param != 0 {
                let Some(ch) = self.channels.get(c) else {
                    continue;
                };
                let step = match tick % 3 {
                    1 => usize::from(x),
                    2 => usize::from(y),
                    _ => 0,
                };
                let (period, finetune) = (ch.period, ch.finetune);
                let out = self
                    .note_of(period, finetune)
                    .and_then(|n| self.period_of(n.saturating_add(step).min(35), finetune))
                    .unwrap_or(period);
                if let Some(ch) = self.channels.get_mut(c) {
                    ch.out_period = out;
                }
                continue;
            }
            if effect == 0xE && x == 0x9 && y > 0 && in_row.checked_rem(u32::from(y)) == Some(0) {
                let period = self.channels.get(c).map_or(0, |ch| ch.period);
                self.trigger(c, period);
                continue;
            }
            let Some(ch) = self.channels.get_mut(c) else {
                continue;
            };
            ch.out_period = ch.period;
            ch.out_volume = ch.volume;
            match effect {
                0x1 => ch.period = ch.period.saturating_sub(u16::from(param)).max(PERIOD_MIN),
                0x2 => ch.period = ch.period.saturating_add(u16::from(param)).min(PERIOD_MAX),
                0x3 | 0x5 if ch.porta_target != 0 => {
                    let s = u16::from(ch.porta_speed);
                    ch.period = if ch.period < ch.porta_target {
                        ch.period.saturating_add(s).min(ch.porta_target)
                    } else {
                        ch.period.saturating_sub(s).max(ch.porta_target)
                    };
                }
                _ => {}
            }
            if matches!(effect, 0x5 | 0x6 | 0xA) {
                ch.volume = if x > 0 {
                    ch.volume.saturating_add(x).min(64)
                } else {
                    ch.volume.saturating_sub(y)
                };
            }
            ch.out_period = ch.period;
            ch.out_volume = ch.volume;
            if matches!(effect, 0x4 | 0x6) {
                let (v, falling) = wave(ch.vib_wave, ch.vib_pos);
                let delta = scaled(v, ch.vib_depth, 7);
                ch.out_period = if falling {
                    ch.period.saturating_sub(delta)
                } else {
                    ch.period.saturating_add(delta)
                };
                ch.vib_pos = ch.vib_pos.wrapping_add(ch.vib_speed) & 0x3F;
            }
            if effect == 0x7 {
                let (v, falling) = wave(ch.trem_wave, ch.trem_pos);
                let delta = u8::try_from(scaled(v, ch.trem_depth, 6)).unwrap_or(u8::MAX);
                ch.out_volume = if falling {
                    ch.volume.saturating_sub(delta)
                } else {
                    ch.volume.saturating_add(delta).min(64)
                };
                ch.trem_pos = ch.trem_pos.wrapping_add(ch.trem_speed) & 0x3F;
            }
            if effect == 0xE && x == 0xC && in_row == u32::from(y) {
                ch.volume = 0;
                ch.out_volume = 0;
            }
        }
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
            out.push((p.channels[c].out_period, p.channels[c].out_volume));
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
        // Sample 1, 1,000 bytes, at C-2 on channel 1: 1,000 / 8,287 seconds
        // on the left, nothing on the right; then the same on channel 2.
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
            let expected = 1000.0 / (PAULA_CLOCK / 428.0) * 48_000.0;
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
            (loud - 1000.0 / (PAULA_CLOCK / 214.0) * 48_000.0).abs() < 15.0,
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
        // Up by 2 a tick after the first, down by 3.
        assert_eq!(
            periods(&ticks(&mut p, 0, 6)),
            [428, 426, 424, 422, 420, 418]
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
        // Two pages of 256 in, of sample 1's 1,000.
        assert!(
            p.channels[1].pos >= 512.0 && p.channels[1].pos < 520.0,
            "{}",
            p.channels[1].pos
        );
    }

    #[test]
    fn a_looping_sample_keeps_playing_and_a_one_shot_stops() {
        let bytes = module(&[(0, 0, (428, 2, 0, 0)), (0, 1, (428, 1, 0, 0))]);
        let mut p = player(&bytes, 48_000);
        let mut buf = vec![0i16; 2 * 24_000];
        p.render(&mut buf);
        // Half a second on: the 64-byte loop still sounds on the left, the
        // 1,000-byte one-shot (0.12 seconds) is long over on the right.
        assert!(buf[2 * 23_000] > 3000);
        assert_eq!(buf[2 * 23_000 + 1], 0);
        assert!(p.channels[0].playing && !p.channels[1].playing);
    }

    #[test]
    fn the_led_filter_softens_what_e00_turns_it_on_for() {
        // A square wave from two notes a tick apart is not needed: the same
        // note, with the filter off and then on, and the first frames after
        // it starts — the filter rises more slowly.
        let rise = |effect: u8, param: u8| {
            let bytes = module(&[(0, 0, (428, 2, effect, param))]);
            let mut p = player(&bytes, 48_000);
            let mut buf = vec![0i16; 2 * 8];
            p.render(&mut buf);
            buf[2 * 4]
        };
        assert!(rise(0xE, 0x00) < rise(0xE, 0x01));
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
