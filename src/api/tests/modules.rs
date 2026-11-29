//! ProTracker modules in the Decoded view (F-033), across the corpus, against
//! libopenmpt.
//!
//! The layout is the format's own; the unit tests in `ade_object::tracker`
//! build modules to it. libopenmpt, through `ffprobe`, is an independent
//! reading of the same files: their title, their sample names, and how long
//! they play — which ADE works out by walking the patterns' speed, tempo,
//! jump, break, loop and delay commands, and which a misread pattern or
//! effect would change. Measured 2026-10-29: 359 corpus modules, every title
//! and every playing time within 0.05 seconds. Local only; skips without the
//! corpus or without `ffprobe`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "test scaffolding, and signal arithmetic written as the formulas are"
)]

use std::path::PathBuf;
use std::process::Command;

use ade_core::layers::object::tracker;

/// What libopenmpt says of a module: its title, its sample names and how
/// long it plays. `None` when `ffprobe` cannot be run.
fn libopenmpt(bytes: &[u8], scratch: &std::path::Path) -> Option<(String, Vec<String>, f64)> {
    let file = scratch.join("m.mod");
    std::fs::write(&file, bytes).ok()?;
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-show_entries",
            "format=duration:format_tags=title,comment",
        ])
        .args(["-of", "default=noprint_wrappers=1"])
        .arg(&file)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut title = String::new();
    let mut seconds = f64::NAN;
    let mut names = Vec::new();
    let mut in_comment = false;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("TAG:title=") {
            v.clone_into(&mut title);
            in_comment = false;
        } else if let Some(v) = line.strip_prefix("TAG:comment=") {
            names.push(v.to_owned());
            in_comment = true;
        } else if let Some(v) = line.strip_prefix("duration=") {
            seconds = v.parse().unwrap_or(f64::NAN);
            in_comment = false;
        } else if in_comment {
            names.push(line.to_owned());
        }
    }
    Some((title, names, seconds))
}

#[test]
fn corpus_modules_agree_with_libopenmpt() {
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks");
    let Ok(read) = std::fs::read_dir(&corpus) else {
        eprintln!("skipping: no corpus");
        return;
    };
    if Command::new("ffprobe").arg("-version").output().is_err() {
        eprintln!("skipping: no ffprobe");
        return;
    }
    let scratch = std::env::temp_dir().join(format!("ade-modules-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();

    let (mut modules, mut title_agree, mut time_agree, mut name_agree) =
        (0usize, 0usize, 0usize, 0usize);
    let (mut instruments, mut longest) = (0usize, 0usize);
    for path in &paths {
        let Ok(image) = ade_core::Image::open(path) else {
            continue;
        };
        let Ok(volume) = image.volume() else { continue };
        let Ok(walk) = volume.walk(volume.root()) else {
            continue;
        };
        for (name, entry) in walk.entries.iter().filter(|(_, e)| e.kind.is_file()) {
            let Ok(c) = volume.read_file(entry) else {
                continue;
            };
            let bytes = c.into_bytes();
            if !tracker::is_module(&bytes) {
                continue;
            }
            let m = tracker::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            let _ = m.fields();
            modules += 1;
            // Every instrument the file holds data for can be played, and
            // begins with exactly its bytes — the whole sample, not the part
            // kept for drawing.
            let sounds = ade_core::decode::sounds(&bytes);
            let held: Vec<_> = m.used().filter(|(_, s)| s.start < bytes.len()).collect();
            assert_eq!(sounds.len(), held.len(), "{}: {name}", path.display());
            for ((_, s), sound) in held.iter().zip(&sounds) {
                // A looping sample is played to its loop's end.
                let (at, len) = s.repeat;
                let played = if s.loops() && at + len <= s.length {
                    at + len
                } else {
                    s.length
                };
                let end = (s.start + played).min(bytes.len());
                let ours: Vec<u8> = sound.samples.iter().map(|v| v.to_ne_bytes()[0]).collect();
                assert_eq!(
                    ours[..end - s.start],
                    bytes[s.start..end],
                    "{}: {name}",
                    path.display()
                );
                assert!((7_822..=8_713).contains(&sound.rate), "{}", sound.rate);
                instruments += 1;
                longest = longest.max(s.length);
            }
            let Some((title, theirs, seconds)) = libopenmpt(&bytes, &scratch) else {
                continue;
            };
            assert_eq!(m.title, title.trim_end(), "{}: {name}", path.display());
            title_agree += 1;
            assert!(
                (m.seconds - seconds).abs() <= 0.05,
                "{}: {name} plays {:.2}s, libopenmpt says {seconds:.2}s",
                path.display(),
                m.seconds
            );
            time_agree += 1;
            // libopenmpt shows the bytes after a name's NUL as spaces, and a
            // name holding a line break splits its list; ADE stops at the
            // NUL, as an Amiga string does.
            // The list ends with a line break of its own.
            let mut names = theirs;
            while names.len() > m.samples.len() && names.last().is_some_and(String::is_empty) {
                names.pop();
            }
            if names.is_empty() {
                // libopenmpt lists nothing when every name is empty.
                assert!(
                    m.samples.iter().all(|s| s.name.is_empty()),
                    "{}: {name}",
                    path.display()
                );
                name_agree += 1;
            } else if names.len() == m.samples.len() {
                for (theirs, ours) in names.iter().zip(&m.samples) {
                    assert!(
                        theirs.trim_end().starts_with(ours.name.trim_end()),
                        "{}: {name}: {theirs:?} against {:?}",
                        path.display(),
                        ours.name
                    );
                }
                name_agree += 1;
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "{modules} modules: {title_agree} titles, {time_agree} playing times, {name_agree} name lists agree"
    );
    eprintln!("{instruments} instruments playable, the longest {longest} bytes");
    assert!(modules >= 359, "{modules}");
    assert_eq!((title_agree, time_agree), (modules, modules));
    assert_eq!(name_agree, modules);
}

/// libopenmpt's rendering of a module, mono, at `rate`, through `ffmpeg`.
/// `None` when it cannot be run.
fn openmpt_render(bytes: &[u8], scratch: &std::path::Path, rate: u32) -> Option<Vec<f64>> {
    let file = scratch.join("r.mod");
    std::fs::write(&file, bytes).ok()?;
    let out = Command::new("ffmpeg")
        .args(["-v", "quiet", "-sample_rate", &rate.to_string()])
        .args(["-layout", "mono", "-i"])
        .arg(&file)
        .args(["-f", "s16le", "-ac", "1", "-"])
        .output()
        .ok()?;
    Some(
        out.stdout
            .chunks_exact(2)
            .map(|b| f64::from(i16::from_ne_bytes([b[0], b[1]])))
            .collect(),
    )
}

/// Pearson's correlation of two series, over the shorter's length.
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let ma = a.iter().sum::<f64>() / n as f64;
    let mb = b.iter().sum::<f64>() / n as f64;
    let cov: f64 = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum();
    let va: f64 = a.iter().map(|x| (x - ma).powi(2)).sum();
    let vb: f64 = b.iter().map(|y| (y - mb).powi(2)).sum();
    cov / (va * vb).sqrt()
}

/// Loudness in windows of `n` samples.
fn envelope(samples: &[f64], n: usize) -> Vec<f64> {
    samples
        .chunks(n)
        .map(|w| (w.iter().map(|v| v * v).sum::<f64>() / w.len() as f64).sqrt())
        .collect()
}

/// The magnitude spectrum of `x`, whose length is a power of two, by a
/// radix-2 FFT.
fn spectrum(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    let bits = n.trailing_zeros();
    let mut re: Vec<f64> = vec![0.0; n];
    let mut im = vec![0.0; n];
    for (i, &v) in x.iter().enumerate() {
        // A Hann window, against leakage between bins.
        let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
        re[i.reverse_bits() >> (usize::BITS - bits)] = v * w;
    }
    let mut size = 2;
    while size <= n {
        let step = -2.0 * std::f64::consts::PI / size as f64;
        for start in (0..n).step_by(size) {
            for k in 0..size / 2 {
                let (s, c) = (step * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + size / 2);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
            }
        }
        size *= 2;
    }
    re.iter()
        .zip(&im)
        .take(n / 2)
        .map(|(r, i)| r.hypot(*i))
        .collect()
}

/// How alike two renderings' pitches are: the median, over windows where
/// libopenmpt's is not near silence, of the correlation of their spectra
/// from 50 to 4,000 Hz at 48,000 samples a second.
fn spectral_agreement(ours: &[f64], theirs: &[f64]) -> f64 {
    const N: usize = 4096;
    let bins = 50 * N / 48_000..4000 * N / 48_000;
    let mut each: Vec<f64> = ours
        .chunks_exact(N)
        .zip(theirs.chunks_exact(N))
        .filter(|(_, t)| envelope(t, N)[0] >= 50.0)
        .map(|(o, t)| correlation(&spectrum(o)[bins.clone()], &spectrum(t)[bins.clone()]))
        .collect();
    each.sort_by(f64::total_cmp);
    each.get(each.len() / 2).copied().unwrap_or(f64::NAN)
}

/// The whole song played, against libopenmpt (F-033). Not compared sample
/// for sample — libopenmpt models Paula's output with band-limited steps and
/// dithers it, where ADE holds each sample — but in the three ways a wrong
/// player sounds wrong: playing for the wrong time, a note or a volume in the
/// wrong place, and the wrong pitch.
///
/// Measured 2026-11-29 over 359 corpus modules: 343 with sound, the 16 that
/// are silent (song files whose samples are kept elsewhere) silent in both;
/// every one the length the walk gives; loudness in 50 ms windows correlated
/// at a median of 0.999 and at least 0.91; spectra at a median of at least
/// 0.94 in every module. At 8,000 samples a second the loudness of two
/// modules fell to 0.26 and 0.48: libopenmpt rounds each tick to whole
/// samples, which at tempo 130 is 153 rather than 153.85 and drifts half a
/// second in two minutes, where ADE carries the fraction. Hence 48,000.
///
/// Local only, and slow — every song is played twice — so it runs only with
/// `ADE_SONG_CORPUS=1`. `ADE_SONG_DUMP=<part of a name>` plays only the
/// modules whose disk and file name contain it, and writes both renderings,
/// raw 16-bit, to the temporary directory.
#[test]
fn corpus_songs_sound_as_libopenmpt_plays_them() {
    let dump = std::env::var("ADE_SONG_DUMP").ok();
    if std::env::var_os("ADE_SONG_CORPUS").is_none() && dump.is_none() {
        eprintln!("skipping: set ADE_SONG_CORPUS=1");
        return;
    }
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../disks");
    let Ok(read) = std::fs::read_dir(&corpus) else {
        eprintln!("skipping: no corpus");
        return;
    };
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipping: no ffmpeg");
        return;
    }
    let scratch = std::env::temp_dir().join(format!("ade-songs-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    let rate = 48_000u32;
    let (mut modules, mut silent) = (0usize, 0usize);
    let (mut loudness, mut pitch) = (Vec::new(), Vec::new());
    let mut lowest = Vec::new();
    for path in &paths {
        let Ok(image) = ade_core::Image::open(path) else {
            continue;
        };
        let Ok(volume) = image.volume() else { continue };
        let Ok(walk) = volume.walk(volume.root()) else {
            continue;
        };
        for (name, entry) in walk.entries.iter().filter(|(_, e)| e.kind.is_file()) {
            let Ok(c) = volume.read_file(entry) else {
                continue;
            };
            let bytes = c.into_bytes();
            if !tracker::is_module(&bytes) {
                continue;
            }
            let label = format!("{}: {name}", path.display());
            if dump.as_ref().is_some_and(|d| !label.contains(d.as_str())) {
                continue;
            }
            let m = tracker::parse(&bytes).unwrap();
            let mut player =
                ade_core::layers::object::replay::Player::new(&bytes, &m, rate).unwrap();
            let mut ours = Vec::new();
            let mut buf = vec![0i16; 2 * 4096];
            loop {
                let n = player.render(&mut buf);
                ours.extend(
                    buf[..2 * n]
                        .chunks_exact(2)
                        .map(|f| f64::from(f[0]) + f64::from(f[1])),
                );
                if n < 4096 {
                    break;
                }
            }
            let Some(theirs) = openmpt_render(&bytes, &scratch, rate) else {
                continue;
            };
            modules += 1;
            // As long as the walk says, to within a tick.
            let expected = m.seconds * f64::from(rate);
            assert!(
                (ours.len() as f64 - expected).abs() <= f64::from(rate) / 20.0,
                "{label}: {} frames, the walk says {expected:.0}",
                ours.len()
            );
            if let Some(d) = &dump {
                let out = scratch
                    .parent()
                    .unwrap()
                    .join(d.replace(['/', ' ', ':'], "_"));
                let raw = |v: &[f64]| -> Vec<u8> {
                    v.iter()
                        .flat_map(|x| (x.clamp(-32768.0, 32767.0) as i16).to_ne_bytes())
                        .collect()
                };
                std::fs::write(out.with_extension("ours"), raw(&ours)).unwrap();
                std::fs::write(out.with_extension("theirs"), raw(&theirs)).unwrap();
            }
            // Silent in both, or in neither.
            let quiet = |v: &[f64]| v.iter().all(|x| x.abs() < 4.0);
            if quiet(&theirs) {
                assert!(
                    quiet(&ours),
                    "{label}: libopenmpt plays nothing, ADE something"
                );
                silent += 1;
                continue;
            }
            assert!(!quiet(&ours), "{label}: ADE plays nothing");
            let env = correlation(&envelope(&ours, 2400), &envelope(&theirs, 2400));
            let spec = spectral_agreement(&ours, &theirs);
            eprintln!("{label}: loudness {env:.3}, spectra {spec:.3}");
            assert!(env >= 0.9, "{label}: loudness agrees at {env:.3}");
            assert!(spec >= 0.7, "{label}: spectra agree at {spec:.3}");
            loudness.push(env);
            pitch.push(spec);
            lowest.push((spec, label));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    loudness.sort_by(f64::total_cmp);
    pitch.sort_by(f64::total_cmp);
    let median = |v: &[f64]| v.get(v.len() / 2).copied().unwrap_or(f64::NAN);
    eprintln!(
        "{modules} songs, {silent} silent in both; loudness median {:.3}, least {:.3}; \
         spectra median {:.3}, least {:.3}",
        median(&loudness),
        loudness.first().unwrap_or(&f64::NAN),
        median(&pitch),
        pitch.first().unwrap_or(&f64::NAN)
    );
    lowest.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (spec, label) in lowest.iter().take(5) {
        eprintln!("  spectra {spec:.3}: {label}");
    }
    if dump.is_none() {
        assert!(modules >= 359, "{modules}");
        assert!(median(&loudness) >= 0.99, "{}", median(&loudness));
        assert!(median(&pitch) >= 0.95, "{}", median(&pitch));
    }
}

/// One module file, played by both and written beside itself as
/// `<file>.ours` and `<file>.theirs`, raw 16-bit mono at 48,000: a tool for
/// looking into a disagreement, run with `ADE_SONG_FILE=<path>`.
#[test]
fn a_song_file_played_by_both() {
    let Some(file) = std::env::var_os("ADE_SONG_FILE") else {
        return;
    };
    let file = PathBuf::from(file);
    let bytes = std::fs::read(&file).unwrap();
    let m = tracker::parse(&bytes).unwrap();
    let mut player = ade_core::layers::object::replay::Player::new(&bytes, &m, 48_000).unwrap();
    let mut ours = Vec::new();
    let mut buf = vec![0i16; 2 * 4096];
    loop {
        let n = player.render(&mut buf);
        ours.extend(buf[..2 * n].chunks_exact(2).flat_map(|f| {
            ((i32::from(f[0]) + i32::from(f[1])).clamp(-32768, 32767) as i16).to_ne_bytes()
        }));
        if n < 4096 {
            break;
        }
    }
    let scratch = file.parent().unwrap();
    let theirs: Vec<u8> = openmpt_render(&bytes, scratch, 48_000)
        .unwrap()
        .iter()
        .flat_map(|x| (*x as i16).to_ne_bytes())
        .collect();
    std::fs::write(file.with_extension("ours"), ours).unwrap();
    std::fs::write(file.with_extension("theirs"), theirs).unwrap();
}
