// SPDX-License-Identifier: GPL-3.0-only
//! Cabinet impulse responses for the pedal: docs/pxir.js in Rust. A WAV file (PCM 16, 24 or 32-bit, 8-bit, or float, any
//! rate, mono or stereo) is brought to the pedal's rate (44.1 or 48 kHz), its first 1024 samples from the onset are kept with
//! a short fade at the end, and packed for a user slot (firmware/apps/gamut/px_irs.h: a 64-byte header, then 1024 16-bit
//! samples). The pedal sets the level itself.
//!
//! Like [`crate::nam`] this computes in doubles and rounds to single precision where the JavaScript stores into a
//! `Float32Array`: the parsed samples, the resampled response and its fade.

use std::f64::consts::PI;

use crate::nam::{View, crc16, js_max, js_num, js_round, pedal_text, to_fixed};

pub const IR_LEN: usize = 1024;
pub const IR_BYTES: usize = 64 + IR_LEN * 2;
/// Bytes per IR_WRITE (firmware/apps/gamut/px_irs.h IR_CHUNK).
pub const IR_CHUNK: usize = 112;

/// A slot's version by the rate its IR is made at (firmware/apps/gamut/px_irs.h).
pub const IR_VERSION: [(u32, u16); 2] = [(44100, 1), (48000, 2)];

/// The firmware's factory IR, which slot IR1 plays while it holds none of the user's
/// (firmware/apps/gamut/engine/px_ir_factory.h).
pub struct FactoryIr {
    pub slot: usize,
    pub title: &'static str,
    pub by: &'static str,
    pub url: &'static str,
}

pub const FACTORY_IR: FactoryIr = FactoryIr {
    slot: 0,
    title: "BEST IR IN THE WORLD",
    by: "ML Sound Lab",
    url: "https://www.facebook.com/watch/?ref=embed_video&v=1053603041469100",
};

/// A WAV file read: its first channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Wav {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub x: Vec<f32>,
}

/// A WAV file -> its first channel, or the reason a person reads.
pub fn parse_wav(buf: &[u8]) -> Result<Wav, String> {
    let v = View(buf);
    if v.len() < 12 || &v.tag(0)? != b"RIFF" || &v.tag(8)? != b"WAVE" {
        return Err("this is not a WAV file".into());
    }
    let (mut p, mut fmt, mut data) = (12, None, None);
    while p + 8 <= v.len() {
        let (c, n) = (v.tag(p)?, v.u32(p + 4)? as usize);
        if &c == b"fmt " {
            fmt = Some(p + 8);
        }
        if &c == b"data" {
            data = Some((p + 8, n.min(v.len() - p - 8)));
            break;
        }
        p += 8 + n + (n & 1);
    }
    let (Some(fmt), Some((start, len))) = (fmt, data) else {
        return Err("the WAV file has no format or no data".into());
    };
    let mut tag = v.u16(fmt)?;
    let (channels, sample_rate, bits) = (v.u16(fmt + 2)?, v.u32(fmt + 4)?, v.u16(fmt + 14)?);
    if tag == 0xFFFE {
        tag = v.u16(fmt + 24)?;
    }
    if channels < 1 || !(8000..=384000).contains(&sample_rate) {
        return Err("the WAV file's format is not one the pedal can read".into());
    }
    let frame = usize::from(bits >> 3) * usize::from(channels);
    if frame == 0 && len != 0 {
        return Err("Invalid typed array length: Infinity".into());
    }
    let n = len.checked_div(frame).unwrap_or(0);
    if n == 0 {
        return Err("the WAV file is empty".into());
    }
    let x = (0..n)
        .map(|i| {
            let o = start + i * frame;
            Ok(match (tag, bits) {
                (3, 32) => f32::from_le_bytes(v.bytes(o)?),
                (3, 64) => f64::from_le_bytes(v.bytes(o)?) as f32,
                (1, 16) => (f64::from(i16::from_le_bytes(v.bytes(o)?)) / 32768.0) as f32,
                (1, 24) => {
                    let s = i32::from(v.u8(o)?) | i32::from(v.u8(o + 1)?) << 8 | i32::from(v.u8(o + 2)? as i8) << 16;
                    (f64::from(s) / 8388608.0) as f32
                }
                (1, 32) => (f64::from(i32::from_le_bytes(v.bytes(o)?)) / 2147483648.0) as f32,
                (1, 8) => ((f64::from(v.u8(o)?) - 128.0) / 128.0) as f32,
                _ => {
                    return Err(format!(
                        "WAV with {bits}-bit {} samples: not supported",
                        if tag == 3 {
                            "float".to_string()
                        } else {
                            format!("format {tag}")
                        }
                    ));
                }
            })
        })
        .collect::<Result<Vec<f32>, String>>()?;
    Ok(Wav {
        sample_rate,
        channels,
        bits,
        x,
    })
}

fn bessel0(t: f64) -> f64 {
    let (mut s, mut d) = (1.0, 1.0);
    for k in 1..30 {
        let q = t / f64::from(2 * k);
        d *= q * q;
        s += d;
    }
    s
}

/// `x` at rate `sr` -> the first `count` samples at rate `to` (windowed sinc, 24 zero crossings a side, a low-pass at the
/// lower Nyquist when the rate goes down).
pub fn resample(x: &[f32], sr: u32, count: usize, to: u32) -> Vec<f32> {
    if sr == to {
        return (0..count).map(|i| x.get(i).copied().unwrap_or(0.0)).collect();
    }
    let r = f64::from(to) / f64::from(sr);
    let fc = r.min(1.0);
    let w = (24.0 / fc).ceil();
    let beta = 8.6;
    let kn = bessel0(beta);
    (0..count)
        .map(|i| {
            let t = i as f64 / r;
            let c = t.floor();
            let mut acc = 0.0;
            let mut k = c - w + 1.0;
            while k <= c + w {
                if k >= 0.0 && (k as usize) < x.len() {
                    let d = (t - k) * fc;
                    let sinc = if d == 0.0 { 1.0 } else { (PI * d).sin() / (PI * d) };
                    let u = (t - k) / (w + 1.0);
                    let win = if u.abs() >= 1.0 {
                        0.0
                    } else {
                        bessel0(beta * (1.0 - u * u).sqrt()) / kn
                    };
                    acc += f64::from(x[k as usize]) * sinc * win;
                }
                k += 1.0;
            }
            (acc * fc) as f32
        })
        .collect()
}

/// An IR made ready for a slot.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub h: Vec<f32>,
    pub rate: u32,
    pub note: String,
}

/// A parsed WAV -> `h`: [`IR_LEN`] samples at `rate` (the pedal's) from its onset (a pre-delay of silence dropped), faded
/// out over its last 64 samples when the response is longer.
pub fn prepare_ir(w: &Wav, rate: u32) -> Result<Prepared, String> {
    let (x, sr) = (&w.x, w.sample_rate);
    let peak = x.iter().fold(0.0, |p, v| js_max(p, f64::from(*v).abs()));
    if peak.is_nan() || peak <= 1e-6 {
        return Err("the WAV file is silent".into());
    }
    let mut on = x.iter().take_while(|v| f64::from(**v).abs() < peak * 0.01).count();
    // keep 0.1 ms before the onset
    on = on.saturating_sub(js_round(f64::from(sr) * 0.0001) as usize);
    let src = &x[on..];
    let mut h = resample(src, sr, IR_LEN, rate);
    let longer = src.len() as f64 * f64::from(rate) / f64::from(sr) > IR_LEN as f64;
    if longer {
        for i in 0..64 {
            let at = IR_LEN - 64 + i;
            h[at] = (f64::from(h[at]) * (0.5 + 0.5 * (PI * (i + 1) as f64 / 64.0).cos())) as f32;
        }
    }
    let ms = to_fixed(src.len() as f64 / f64::from(sr) * 1000.0, 0);
    let mut notes = vec![];
    if sr != rate {
        notes.push(format!("resampled from {} kHz", js_num(f64::from(sr) / 1000.0)));
    }
    if longer {
        notes.push(format!(
            "its first {} ms kept (of {ms} ms)",
            (IR_LEN as f64 / f64::from(rate) * 1000.0).floor()
        ));
    }
    if w.channels > 1 {
        notes.push("its left channel used".into());
    }
    Ok(Prepared {
        h,
        rate,
        note: notes.join(", "),
    })
}

/// A user slot's bytes (firmware/apps/gamut/px_irs.h ir_hdr_t, then 1024 int16, little endian), `h` made at `rate`.
pub fn pack_ir(name: &str, h: &[f32], rate: u32) -> Result<Vec<u8>, String> {
    let Some(&(_, version)) = IR_VERSION.iter().find(|(r, _)| *r == rate) else {
        return Err(format!(
            "an IR at {} kHz: the pedal keeps 44.1 or 48 kHz",
            js_num(f64::from(rate) / 1000.0)
        ));
    };
    let mut out = vec![0u8; IR_BYTES];
    let peak = h.iter().fold(0.0, |p, s| js_max(p, f64::from(*s).abs()));
    let scale = if peak > 0.0 { peak } else { 1.0 };
    for i in 0..IR_LEN {
        let s = js_round(h.get(i).map_or(f64::NAN, |&v| f64::from(v)) / scale * 32767.0).clamp(-32767.0, 32767.0);
        let s = if s.is_nan() { 0 } else { s as i16 };
        out[64 + 2 * i..66 + 2 * i].copy_from_slice(&s.to_le_bytes());
    }
    out[0..4].copy_from_slice(&0x5249_504Fu32.to_le_bytes());
    out[4..6].copy_from_slice(&version.to_le_bytes());
    out[6..8].copy_from_slice(&(IR_LEN as u16).to_le_bytes());
    for (i, c) in pedal_text(name).bytes().take(11).enumerate() {
        out[8 + i] = c;
    }
    out[20..24].copy_from_slice(&(scale as f32).to_le_bytes());
    let crc = crc16(&out[64..], 0);
    out[24..26].copy_from_slice(&crc.to_le_bytes());
    Ok(out)
}

/// A file name -> the slot's name (11 characters, the pedal's font).
pub fn ir_name(file_name: &str) -> String {
    let stem = match file_name.len().checked_sub(4).and_then(|n| file_name.get(n..)) {
        Some(ext) if ext.eq_ignore_ascii_case(".wav") => &file_name[..file_name.len() - 4],
        _ => file_name,
    };
    let name = pedal_text(stem).replace('_', " ");
    let name = name.trim_matches(' ');
    let name = if name.is_empty() { "IR" } else { name };
    name.chars().take(11).collect::<String>().trim_matches(' ').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_a_wav_is_refused() {
        assert_eq!(parse_wav(b"RIFF").unwrap_err(), "this is not a WAV file");
        assert_eq!(
            parse_wav(b"RIFF\0\0\0\0WAVE").unwrap_err(),
            "the WAV file has no format or no data"
        );
    }

    #[test]
    fn a_slot_for_another_rate_is_refused() {
        assert_eq!(
            pack_ir("X", &[0.0; IR_LEN], 96000).unwrap_err(),
            "an IR at 96 kHz: the pedal keeps 44.1 or 48 kHz"
        );
    }

    #[test]
    fn names_are_eleven_characters_of_the_pedals_font() {
        assert_eq!(ir_name("Mesa_4x12 V30.wav"), "MESA 4X12 V");
        assert_eq!(ir_name("  .WAV"), "IR");
    }
}
