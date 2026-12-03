// SPDX-License-Identifier: GPL-3.0-only
//! NAM A2 models for the pedal: docs/pxnam.js in Rust. A `.nam` file is read, checked to be an A2 network, its A2-Lite part
//! is scaled into the pedal's fixed-point range, its loudness is measured on the DI clip (docs/nam_di.wav) and it is packed
//! for a user slot (firmware/apps/gamut/px_models.h).
//!
//! The JavaScript is the specification and the arithmetic is its arithmetic: it computes in doubles and rounds to single
//! precision at every store into a `Float32Array`, so every `f32` array here is stored through `as f32` from an `f64`
//! expression written in the same order, and nothing is fused, reordered or kept in `f32` where the JavaScript keeps a
//! double. `tests/pure.rs` compares the packed bytes with what the JavaScript made, bit for bit.
//!
//! The one place this cannot be bit for bit is the system's transcendental functions: `sin`, `cos`, `tan`, `log10` and `pow`
//! here are the C library's, and there they are fdlibm compiled by V8; the two differ in the last place of a double for a
//! small share of arguments (V8 itself differs between an x86-64 and an arm64 build, where the compiler fuses `a * b + c`).
//! That reaches the packed bytes only through a single-precision store (about one sample in 2^29 flips) or through the
//! loudness, a double that is stored in hundredths of a decibel: the level changes only for a model whose loudness lies
//! within 1e-12 dB of a rounding boundary. `tests/pure.rs` compares every loudness within 5e-9 dB and all else exactly.
//!
//! Where the JavaScript would coerce an unexpected JSON type (a string where a number belongs) this port coerces the same
//! way for weights and the activation slope, and refuses the other odd shapes as "not an A2 model" where the JavaScript
//! throws a `TypeError` that no person could read.

use serde_json::Value;

pub const KERNELS: [usize; 23] = [6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 15, 15, 6, 6, 6, 6, 6, 6, 6];
pub const DILATIONS: [usize; 23] = [
    1, 3, 7, 17, 41, 101, 239, 1, 3, 7, 17, 41, 101, 239, 1, 13, 1, 3, 7, 17, 41, 101, 239,
];
pub const HEAD_K: usize = 16;
/// A2-Lite weights, head_scale included.
pub const NW: usize = 1871;
/// tools/nam_level.py REF: every model at this loudness after its trim.
pub const REF_LUFS: f64 = -20.0;
/// Header, then weights.
pub const SLOT_BYTES: usize = 64 + NW * 4;
/// The pedal's fixed point (px_nam.h: activations Q20) holds internal values up to plus or minus this.
pub const RANGE: f64 = 2048.0;
const SLOPE: f64 = 0.01;
const C: usize = 3;

/// The authors of the TONE3000 captures the factory amps are, shipped with their written permission, and each pack's tone
/// page: exactly the packs of tools/nam_factory.txt. docs/NAM.md holds the same list and must be edited with it.
pub struct Credit {
    pub author: &'static str,
    pub packs: &'static [(&'static str, &'static str)],
}

macro_rules! t3k {
    ($slug:literal) => {
        concat!("https://www.tone3000.com/tones/", $slug)
    };
}

pub const CAPTURE_CREDITS: &[Credit] = &[
    Credit {
        author: "subterraneans",
        packs: &[("Soldano SLO-100", t3k!("soldano-slo-100-106781"))],
    },
    Credit {
        author: "chuggernautxanner",
        packs: &[(
            "Orange Dual Terror full rig",
            t3k!("orange-dual-terror-full-rig-boostedunboosted-81959"),
        )],
    },
    Credit {
        author: "torcuato",
        packs: &[("Bogner TM 26", t3k!("bogner-tm-26-no-cab-109210"))],
    },
    Credit {
        author: "amalgamaudio",
        packs: &[
            (
                "Fender Super Reverb 1965 edge of breakup A2",
                t3k!("fender-super-reverb-1965-edge-of-breakup-a2-88775"),
            ),
            (
                "Vox AC30 1964 edge of breakup A2",
                t3k!("1964-vox-ac30-top-boost-super-twin-edge-of-breakup-a2-82521"),
            ),
        ],
    },
    Credit {
        author: "caveraolabs",
        packs: &[(
            "CavLabs #4 Orange Jim Root Terror",
            t3k!("cavlabs-4-orange-jim-root-terror-24650"),
        )],
    },
];

const FILMS: [&str; 8] = [
    "conv_pre_film",
    "conv_post_film",
    "input_mixin_pre_film",
    "input_mixin_post_film",
    "activation_pre_film",
    "activation_post_film",
    "layer1x1_post_film",
    "head1x1_post_film",
];

// ---- what JavaScript does with values, for the places this port must do the same

static NULL: Value = Value::Null;

/// `v.key` of a JavaScript value: a missing key, or any value that is not an object, is `undefined`, which this reads as null.
fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&NULL)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `Number(v)`, without the hexadecimal and binary spellings of strings.
fn to_number(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let s = s.trim();
            match s {
                "" => 0.0,
                "Infinity" | "+Infinity" => f64::INFINITY,
                "-Infinity" => f64::NEG_INFINITY,
                _ if s.chars().any(|c| c.is_alphabetic() && c != 'e' && c != 'E') => f64::NAN,
                _ => s.parse().unwrap_or(f64::NAN),
            }
        }
        Value::Array(a) => match a.as_slice() {
            [] => 0.0,
            [one] => to_number(one),
            _ => f64::NAN,
        },
        Value::Object(_) => f64::NAN,
    }
}

/// `String(x)` of a number.
pub(crate) fn js_num(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if x == 0.0 {
        "0".into()
    } else {
        format!("{x}")
    }
}

/// `String(v)` of a parsed JSON value.
fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(|e| if e.is_null() { String::new() } else { js_string(e) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `Math.round`: halves go up, and 0.49999999999999994 stays 0.
pub(crate) fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// `Math.max(a, b)`: a NaN on either side wins.
pub(crate) fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

/// `x.toFixed(digits)`: the exact decimal value of the double, rounded half up (Rust's `{:.N}` rounds an exact tie to even).
pub(crate) fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() {
        return js_num(x);
    }
    let mut a = x.abs();
    // a tie needs at most digits + 1 fractional bits, so one more digit shows it exactly
    let ties = a * 2f64.powi(digits as i32 + 1) % 1.0 == 0.0 && format!("{:.*}", digits + 1, a).ends_with('5');
    if ties {
        a = a.next_up();
    }
    format!("{}{:.*}", if x < 0.0 { "-" } else { "" }, digits, a)
}

/// What the pedal's font shows of a name: upper case, and a `?` for every UTF-16 unit that is not printable ASCII.
pub(crate) fn pedal_text(s: &str) -> String {
    s.to_uppercase()
        .chars()
        .flat_map(|c| {
            let n = if (' '..='~').contains(&c) { 0 } else { c.len_utf16() };
            std::iter::repeat_n('?', n).chain((n == 0).then_some(c))
        })
        .collect()
}

pub(crate) const OUT_OF_BOUNDS: &str = "Offset is outside the bounds of the DataView";

/// A `DataView` over a file: a read past its end is a `RangeError` with the browser's words.
pub(crate) struct View<'a>(pub &'a [u8]);

impl View<'_> {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn bytes<const N: usize>(&self, p: usize) -> Result<[u8; N], String> {
        self.0
            .get(p..p.checked_add(N).ok_or(OUT_OF_BOUNDS)?)
            .map(|s| s.try_into().expect("the slice is N long"))
            .ok_or_else(|| OUT_OF_BOUNDS.to_string())
    }

    pub(crate) fn u8(&self, p: usize) -> Result<u8, String> {
        Ok(self.bytes::<1>(p)?[0])
    }

    pub(crate) fn u16(&self, p: usize) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.bytes(p)?))
    }

    pub(crate) fn u32(&self, p: usize) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.bytes(p)?))
    }

    pub(crate) fn tag(&self, p: usize) -> Result<[u8; 4], String> {
        self.bytes(p)
    }
}

// ---- reading a .nam file

fn eq_list(a: &Value, b: &[usize]) -> bool {
    a.as_array()
        .is_some_and(|a| a.len() == b.len() && a.iter().zip(b).all(|(v, &w)| v.as_f64() == Some(w as f64)))
}

/// Channels of an A2 WaveNet entry (3 = A2-Lite, 8 = A2-Full), 0 if it is not one.
pub fn a2_channels(m: &Value) -> f64 {
    let cfg = get(m, "config");
    if get(m, "architecture").as_str() != Some("WaveNet") || !truthy(cfg) {
        return 0.0;
    }
    let Value::Array(layers) = get(cfg, "layers") else {
        return 0.0;
    };
    if !get(cfg, "head").is_null() || layers.len() != 1 {
        return 0.0;
    }
    let l = &layers[0];
    let Some(c) = get(l, "channels").as_f64() else {
        return 0.0;
    };
    let head = get(l, "head");
    let layer1x1 = get(l, "layer1x1");
    // a list the JavaScript would call `.every` on: anything else it would throw on
    let list = |key: &str, none: bool, each: fn(&Value) -> bool| match get(l, key) {
        v if !truthy(v) => none,
        Value::Array(a) => a.iter().all(each),
        _ => false,
    };
    let is_none = |g: &Value| g.is_null() || g.as_str() == Some("none");
    let leaky = |a: &Value| {
        truthy(a)
            && get(a, "type").as_str() == Some("LeakyReLU")
            && (to_number(get(a, "negative_slope")) - SLOPE).abs() < 1e-9
    };
    let ok = eq_list(get(l, "kernel_sizes"), &KERNELS)
        && eq_list(get(l, "dilations"), &DILATIONS)
        && get(l, "bottleneck").as_f64() == Some(c)
        && get(l, "input_size").as_f64() == Some(1.0)
        && get(l, "condition_size").as_f64() == Some(1.0)
        && get(head, "kernel_size").as_f64() == Some(HEAD_K as f64)
        && get(head, "out_channels").as_f64() == Some(1.0)
        && get(head, "bias").as_bool() == Some(true)
        && !truthy(get(get(l, "head1x1"), "active"))
        && (!truthy(layer1x1) || get(layer1x1, "active").as_bool() != Some(false))
        && list("gating_mode", true, is_none)
        && list("activation", false, leaky)
        && FILMS.iter().all(|k| !truthy(get(get(l, k), "active")));
    if ok { c } else { 0.0 }
}

/// A `.nam` file read: its A2-Lite part.
#[derive(Debug, Clone, PartialEq)]
pub struct Nam {
    pub name: String,
    pub weights: Vec<f32>,
    pub sample_rate: f64,
    pub note: String,
}

/// `.length` of the value the file gives as its weights, as the JavaScript's message prints it.
fn length_of(v: &Value) -> String {
    match v {
        Value::Array(a) => a.len().to_string(),
        Value::String(s) => s.encode_utf16().count().to_string(),
        v if !truthy(v) => "0".into(),
        _ => "undefined".into(),
    }
}

/// A `.nam` file (text) -> its A2-Lite part, or the reason a person reads. `rate` is the pedal's (44.1 or 48 kHz), which it
/// plays every model at: the note says how far the model's own is from it.
pub fn parse_nam(text: &str, file_name: &str, rate: u32) -> Result<Nam, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| {
        // the JavaScript reads 1e999 as Infinity, and the only place such a number sits in a .nam file is its weights
        if e.to_string().starts_with("number out of range") {
            "the file holds a weight that is not a number".to_string()
        } else {
            "this is not a .nam file (not JSON)".to_string()
        }
    })?;
    let subs: Vec<&Value> = if get(&j, "architecture").as_str() == Some("SlimmableContainer") {
        match get(get(&j, "config"), "submodels") {
            Value::Array(a) => a.iter().map(|s| get(s, "model")).collect(),
            _ => vec![],
        }
    } else {
        vec![&j]
    };
    let mut found: Vec<(&Value, f64)> = subs
        .into_iter()
        .map(|m| (m, a2_channels(m)))
        .filter(|(_, c)| *c != 0.0)
        .collect();
    if found.is_empty() {
        let arch = match get(&j, "architecture") {
            a if truthy(a) => js_string(a),
            _ => "?".into(),
        };
        return Err(format!(
            "not an A2 model ({arch}{}). The pedal runs NAM's A2 captures (A2-Lite): on TONE3000, pick the A2 version of a capture.",
            if arch == "WaveNet" {
                ", an A1 or custom WaveNet"
            } else {
                ""
            }
        ));
    }
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (m, c) = found[0];
    if c != 3.0 {
        return Err(format!(
            "this A2 file has no A2-Lite part (only {} channels): the pedal needs A2-Lite",
            js_num(c)
        ));
    }
    let w = get(m, "weights");
    let list = match w {
        Value::Array(a) if a.len() == NW => a,
        _ => return Err(format!("A2-Lite with {} weights, {NW} expected", length_of(w))),
    };
    let weights: Vec<f32> = list.iter().map(|v| to_number(v) as f32).collect();
    if weights.iter().any(|v| !v.is_finite()) {
        return Err("the file holds a weight that is not a number".into());
    }
    let sr = [get(m, "sample_rate"), get(&j, "sample_rate")]
        .into_iter()
        .find(|v| truthy(v))
        .map_or(48000.0, to_number);
    let meta = [get(m, "metadata"), get(&j, "metadata")]
        .into_iter()
        .find(|v| truthy(v))
        .unwrap_or(&NULL);
    let stem = match file_name.len().checked_sub(4).and_then(|n| file_name.get(n..)) {
        Some(ext) if ext.eq_ignore_ascii_case(".nam") => &file_name[..file_name.len() - 4],
        _ => file_name,
    };
    let base = pedal_text(&match get(meta, "name") {
        n if truthy(n) => js_string(n),
        _ if !stem.is_empty() => stem.to_string(),
        _ => "MODEL".to_string(),
    });
    let note = if js_round(sr) != f64::from(rate) {
        format!(
            "made at {} kHz: the pedal plays it at {} kHz (its tone sits {} semitones {})",
            js_num(js_round(sr / 100.0) / 10.0),
            js_num(f64::from(rate) / 1000.0),
            to_fixed((12.0 * (sr / f64::from(rate)).log2()).abs(), 1),
            if sr > f64::from(rate) { "lower" } else { "higher" }
        )
    } else {
        String::new()
    };
    let name: String = base.chars().take(11).collect();
    Ok(Nam {
        name: name.trim_matches(' ').to_string(),
        weights,
        sample_rate: sr,
        note,
    })
}

// ---- the network

/// Largest absolute value in `a`, folded into `peak`.
fn top(a: &[f32], peak: &mut f64) {
    for &v in a {
        let m = f64::from(v).abs();
        if m > *peak {
            *peak = m;
        }
    }
}

/// The network on `x`, in float: `y` is A2-Lite(x) and `peak` its largest internal value (the residual x, z, the head's
/// sum and output), which the pedal's fixed point holds only up to [`RANGE`]. `weights` holds [`NW`] values.
#[derive(Debug, Clone)]
pub struct Net {
    pub y: Vec<f32>,
    pub peak: f64,
}

pub fn a2_net(weights: &[f32], x: &[f32]) -> Net {
    assert!(weights.len() >= NW, "A2-Lite has {NW} weights");
    let n = x.len();
    let mut at = 0;
    let mut take = |len: usize| {
        let r = &weights[at..at + len];
        at += len;
        r
    };
    let mut peak = 0.0;
    let rech = take(C);
    let mut xs: [Vec<f32>; C] =
        std::array::from_fn(|c| x.iter().map(|&v| (f64::from(rech[c]) * f64::from(v)) as f32).collect());
    xs.iter().for_each(|a| top(a, &mut peak));
    let mut hs: [Vec<f32>; C] = std::array::from_fn(|_| vec![0.0; n]);
    let mut z: [Vec<f32>; C] = std::array::from_fn(|_| vec![0.0; n]);
    for (&k, &d) in KERNELS.iter().zip(&DILATIONS) {
        let conv = take(C * C * k);
        let cb = take(C);
        let mix = take(C);
        let one = take(C * C);
        let ob = take(C);
        for o in 0..C {
            let (cbo, mixo) = (f64::from(cb[o]), f64::from(mix[o]));
            for (zt, &xt) in z[o].iter_mut().zip(x) {
                *zt = (cbo + mixo * f64::from(xt)) as f32;
            }
            for (c, xc) in xs.iter().enumerate() {
                for j in 0..k {
                    let w = f64::from(conv[(o * C + c) * k + j]);
                    let s = (k - 1 - j) * d;
                    if s < n {
                        for (zt, &xv) in z[o][s..].iter_mut().zip(xc) {
                            *zt = (f64::from(*zt) + w * f64::from(xv)) as f32;
                        }
                    }
                }
            }
        }
        z.iter().for_each(|a| top(a, &mut peak));
        let mut xn: [Vec<f32>; C] = std::array::from_fn(|_| vec![0.0; n]);
        let leaky = |v: f32| if v >= 0.0 { f64::from(v) } else { f64::from(v) * SLOPE };
        for t in 0..n {
            let a = [leaky(z[0][t]), leaky(z[1][t]), leaky(z[2][t])];
            for (h, a) in hs.iter_mut().zip(a) {
                h[t] = (f64::from(h[t]) + a) as f32;
            }
            for o in 0..C {
                xn[o][t] = (f64::from(xs[o][t])
                    + f64::from(one[o * C]) * a[0]
                    + f64::from(one[o * C + 1]) * a[1]
                    + f64::from(one[o * C + 2]) * a[2]
                    + f64::from(ob[o])) as f32;
            }
        }
        xs = xn;
        xs.iter().for_each(|a| top(a, &mut peak));
        hs.iter().for_each(|a| top(a, &mut peak));
    }
    let head = take(C * HEAD_K);
    let hb = f64::from(take(1)[0]);
    let scale = f64::from(take(1)[0]);
    let y = (0..n)
        .map(|t| {
            let mut v = hb;
            for (c, h) in hs.iter().enumerate() {
                for k in 0..HEAD_K {
                    let s = HEAD_K - 1 - k;
                    if t >= s {
                        v += f64::from(head[c * HEAD_K + k]) * f64::from(h[t - s]);
                    }
                }
            }
            if v.abs() > peak {
                peak = v.abs();
            }
            (scale * v) as f32
        })
        .collect();
    Net { y, peak }
}

pub fn a2_run(weights: &[f32], x: &[f32]) -> Vec<f32> {
    a2_net(weights, x).y
}

/// Weights scaled into the pedal's range, and how many times they were halved.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub weights: Vec<f32>,
    pub halvings: u32,
}

/// 2 to the power `n`, exactly, as `2 ** n`.
fn pow2(n: i32) -> f64 {
    2f64.powf(f64::from(n))
}

/// LeakyReLU passes a scale through, so the network with the input rechannel, every bias, mixin and the head bias times
/// `s`, and head_scale divided by `s`, gives the same output with every internal value times `s` (exactly, `s` a power of
/// two). Halves until the peak on the DI clip, at about the level the pedal feeds the network (x 0.5 / 0.15, as
/// test_nam.py's rc_amp) at GAIN +12 dB, is below half the range.
pub fn fit_range(weights: &[f32], di: &[f32]) -> Fit {
    let g = 0.5 / 0.15 * 10f64.powf(12.0 / 20.0);
    let x: Vec<f32> = di.iter().take(44100).map(|&v| (f64::from(v) * g) as f32).collect();
    let peak = a2_net(weights, &x).peak;
    let mut halvings = 0;
    while peak / pow2(halvings) >= RANGE / 2.0 {
        halvings += 1;
    }
    Fit {
        weights: if halvings > 0 {
            rescale(weights, pow2(-halvings))
        } else {
            weights.to_vec()
        },
        halvings: halvings as u32,
    }
}

fn rescale(weights: &[f32], s: f64) -> Vec<f32> {
    fn mul(w: &mut [f32], at: &mut usize, len: usize, s: f64) {
        for v in &mut w[*at..*at + len] {
            *v = (f64::from(*v) * s) as f32;
        }
        *at += len;
    }
    let mut w = weights.to_vec();
    let mut at = 0;
    mul(&mut w, &mut at, C, s);
    for &k in &KERNELS {
        at += C * C * k;
        mul(&mut w, &mut at, C, s);
        mul(&mut w, &mut at, C, s);
        at += C * C;
        mul(&mut w, &mut at, C, s);
    }
    at += C * HEAD_K;
    mul(&mut w, &mut at, 1, s);
    w[at] = (f64::from(w[at]) / s) as f32;
    w
}

// ---- loudness

fn bessel0(t: f64) -> f64 {
    let (mut s, mut d) = (1.0, 1.0);
    for k in 1..40 {
        let q = t / f64::from(2 * k);
        d *= q * q;
        s += d;
    }
    s
}

/// 44.1 kHz -> 48 kHz: windowed sinc (Kaiser, beta 8.6), 16 zero crossings a side, 160 phases: tools/nam_level.py's to48().
pub fn to48(x: &[f32]) -> Vec<f32> {
    const Z: usize = 16;
    let kn = bessel0(8.6);
    let table: Vec<Vec<f64>> = (0..160)
        .map(|ph| {
            (0..2 * Z)
                .map(|j| {
                    let d = ph as f64 / 160.0 - (j as f64 - Z as f64 + 1.0);
                    let u = d / (Z as f64 + 1.0);
                    (if d == 0.0 {
                        1.0
                    } else {
                        (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
                    }) * (if u.abs() >= 1.0 {
                        0.0
                    } else {
                        bessel0(8.6 * (1.0 - u * u).sqrt()) / kn
                    })
                })
                .collect()
        })
        .collect();
    (0..x.len() * 160 / 147)
        .map(|m| {
            let c = (m * 147 / 160) as i64;
            let h = &table[m * 147 % 160];
            let mut acc = 0.0;
            for (j, &hj) in h.iter().enumerate() {
                let i = c + j as i64 - Z as i64 + 1;
                if i >= 0 && (i as usize) < x.len() {
                    acc += f64::from(x[i as usize]) * hj;
                }
            }
            acc as f32
        })
        .collect()
}

fn biquad(x: &[f64], b: [f64; 3], a: [f64; 3]) -> Vec<f64> {
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    x.iter()
        .map(|&xn| {
            let v = b[0] * xn + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
            x2 = x1;
            x1 = xn;
            y2 = y1;
            y1 = v;
            v
        })
        .collect()
}

/// ITU BS.1770 loudness (K-weighting, 400 ms blocks, gates): tools/nam_level.py's lufs(). -99 when nothing is loud enough.
pub fn lufs(x: &[f32], sr: u32) -> f64 {
    use std::f64::consts::PI;
    let sr = f64::from(sr);
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let mut k = (PI * f0 / sr).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let mut a0 = 1.0 + k / q + k * k;
    let x64: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
    let y = biquad(
        &x64,
        [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        [1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    k = (PI * f0 / sr).tan();
    a0 = 1.0 + k / q + k * k;
    let y = biquad(
        &y,
        [1.0, -2.0, 1.0],
        [1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    let (blk, hop) = ((0.4 * sr).floor() as usize, (0.1 * sr).floor() as usize);
    let mut z = vec![];
    let mut i = 0;
    while i + blk <= y.len() {
        let mut s = 0.0;
        for v in &y[i..i + blk] {
            s += v * v;
        }
        z.push(s / blk as f64);
        i += hop;
    }
    let l = |m: f64| -0.691 + 10.0 * m.log10();
    let mean = |g: &[f64]| g.iter().fold(0.0, |a, b| a + b) / g.len() as f64;
    let gated: Vec<f64> = z.into_iter().filter(|&m| l(m + 1e-20) > -70.0).collect();
    if gated.is_empty() {
        return -99.0;
    }
    let rel = l(mean(&gated)) - 10.0;
    let gated: Vec<f64> = gated.into_iter().filter(|&m| l(m) > rel).collect();
    l(mean(&gated))
}

/// The level trim (dB) that brings the model to [`REF_LUFS`] on the DI clip (docs/nam_di.wav, 44.1 kHz) played at `rate`,
/// the pedal's (44.1 or 48 kHz): tools/nam_level.py's trim_db.
pub fn level_trim(weights: &[f32], di: &[f32], rate: u32) -> f64 {
    let t = if rate == 48000 {
        REF_LUFS - lufs(&a2_run(weights, &to48(di)), 48000)
    } else {
        REF_LUFS - lufs(&a2_run(weights, di), 44100)
    };
    if t.is_nan() { t } else { t.clamp(-24.0, 24.0) }
}

/// docs/nam_di.wav -> its samples.
pub fn read_di(wav: &[u8]) -> Result<Vec<f32>, String> {
    let v = View(wav);
    let mut p = 12;
    let mut data = None;
    while p + 8 <= v.len() {
        let n = v.u32(p + 4)?;
        if &v.tag(p)? == b"data" {
            data = Some((p + 8, n));
            break;
        }
        p += 8 + n as usize + (n & 1) as usize;
    }
    let (start, n) = data.ok_or("DI clip: no data")?;
    let count = (n as i32) >> 1;
    if count < 0 {
        return Err(format!("Invalid typed array length: {count}"));
    }
    let count = count as usize;
    if start + 2 * count > v.len() {
        return Err(OUT_OF_BOUNDS.into());
    }
    Ok((0..count)
        .map(|i| f32::from(i16::from_le_bytes([wav[start + 2 * i], wav[start + 2 * i + 1]])) / 32768.0)
        .collect())
}

// ---- the slot

/// CRC16, polynomial 0x1021, from `c` (0 for a fresh one): `ota_crc16`.
pub fn crc16(b: &[u8], c: u16) -> u16 {
    undertone_protocol::crc::crc16(b, c)
}

/// A user slot's bytes (firmware/apps/gamut/px_models.h nm_hdr_t, then the weights, little endian).
pub fn pack_model(name: &str, weights: &[f32], level_db: f64) -> Vec<u8> {
    let mut out = vec![0u8; SLOT_BYTES];
    for (slot, w) in out[64..].as_chunks_mut::<4>().0.iter_mut().zip(weights) {
        *slot = w.to_le_bytes();
    }
    out[0..4].copy_from_slice(&0x4D4E_504Fu32.to_le_bytes());
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&(NW as u16).to_le_bytes());
    for (i, c) in pedal_text(name).bytes().take(11).enumerate() {
        out[8 + i] = c;
    }
    let level = js_round(level_db * 100.0);
    let level = if level.is_nan() { 0 } else { level as i64 as i16 };
    out[20..22].copy_from_slice(&level.to_le_bytes());
    let crc = crc16(&out[64..], 0);
    out[22..24].copy_from_slice(&crc.to_le_bytes());
    out
}

/// What the pedal stores for a `.nam` file: the slot's bytes and what to tell the person.
#[derive(Debug, Clone, PartialEq)]
pub struct NamEntry {
    pub name: String,
    pub bytes: Vec<u8>,
    pub detail: String,
}

/// A `.nam` file's text -> what the pedal stores, at the same loudness as every other model. `di` is [`read_di`] of
/// docs/nam_di.wav and `rate` the pedal's, for the note and the level.
pub fn entry(text: &str, file_name: &str, di: &[f32], rate: u32) -> Result<NamEntry, String> {
    let m = parse_nam(text, file_name, rate)?;
    let fit = fit_range(&m.weights, di);
    let lv = level_trim(&fit.weights, di, rate);
    let level = format!("level {}{} dB", if lv >= 0.0 { "+" } else { "" }, to_fixed(lv, 1));
    let detail = [level, m.note.clone()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    Ok(NamEntry {
        bytes: pack_model(&m.name, &fit.weights, lv),
        name: m.name,
        detail,
    })
}

/// 8-bit bytes -> 7-bit groups (a byte of high bits, then 7 bytes): px_models.h nm_unpack7.
pub fn pack7(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(b.len() * 8 / 7 + 1);
    for group in b.chunks(7) {
        o.push(group.iter().enumerate().fold(0, |hi, (j, &v)| hi | (v >> 7) << j));
        o.extend(group.iter().map(|v| v & 0x7F));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_a2_is_refused_with_the_way_to_a_good_one() {
        let a1 = r#"{"architecture":"WaveNet","config":{"layers":[{"channels":16}]},"weights":[1]}"#;
        assert_eq!(
            parse_nam(a1, "a1.nam", 44100).unwrap_err(),
            "not an A2 model (WaveNet, an A1 or custom WaveNet). The pedal runs NAM's A2 captures (A2-Lite): on TONE3000, pick the A2 version of a capture."
        );
        assert_eq!(
            parse_nam("[1]", "x.nam", 44100).unwrap_err(),
            "not an A2 model (?). The pedal runs NAM's A2 captures (A2-Lite): on TONE3000, pick the A2 version of a capture."
        );
        assert_eq!(
            parse_nam("{", "x.nam", 44100).unwrap_err(),
            "this is not a .nam file (not JSON)"
        );
    }

    #[test]
    fn names_come_out_in_the_pedals_font() {
        assert_eq!(pedal_text("Café 🎸 a_b"), "CAF? ?? A_B");
    }

    #[test]
    fn to_fixed_rounds_a_tie_up_as_the_browser_does() {
        assert_eq!(to_fixed(0.25, 1), "0.3");
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(-0.04, 1), "-0.0");
        assert_eq!(to_fixed(1.005, 2), "1.00");
    }
}
