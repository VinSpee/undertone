// SPDX-License-Identifier: GPL-3.0-only
//! Preset files: docs/pxedit.js's `presetToJSON`, `presetFromJSON`, `filePresets` and `parsePresetFile`. A file names blocks
//! and types by their names, so it outlives the catalogue's numbers, and a file from before the v34 amp and cabinet sets
//! is carried over to the nearest of today's, with a warning for each change, as the pedal does for its own saved presets.
use serde_json::{Map, Value, json};

use crate::editor::{Block, Catalog, Preset, clean_name};

/// Written by `to_json`, the version of the preset format: v36 has the preset LEVEL, v35 scales the delay TIME to 2 s.
const VERSION: u32 = 36;

/// v34: the amps, drives and cabs were replaced by a smaller set; a file from v32 or v33 names the old types.
const V33_TYPES: &[(&str, &[(&str, &str)])] = &[
    (
        "AMP",
        &[
            ("TWIN CLEAN", "TWIN"),
            ("DELUXE 65", "TWIN"),
            ("PRINCETONE", "TWIN"),
            ("TWEED 59", "SHIRLEY"),
            ("TWEED CHAMP", "AC15 TB"),
            ("AC 30 TB", "AC15 TB"),
            ("AC 15", "AC15 TB"),
            ("JTM 45", "SHIRLEY"),
            ("PLEXI 68", "SHIRLEY"),
            ("BRIT 800", "JCM900"),
            ("BRIT JVM", "JCM2000"),
            ("HIWATT DR", "JCM900"),
            ("ORANGE 120", "JCM2000"),
            ("CHIME 30", "AC15 TB"),
            ("ODS LEAD", "MARK IV"),
            ("SLO 100", "PRO MOD"),
            ("MARK IIC+", "MARK IV"),
            ("RECTIFIED", "5150"),
            ("5150 LEAD", "5150"),
            ("5150 III", "5150"),
            ("ECSTASY", "PRO MOD"),
            ("BE LEAD", "PRO MOD"),
            ("UBER VH4", "5150"),
            ("EURO BALL", "5150"),
            ("REVV GEN", "5150"),
            ("JC CLEAN", "TWIN"),
            ("SUPRO 64", "AC15 TB"),
            ("TWO-ROCK", "TWIN"),
            ("SVT BASS", "TWIN"),
        ],
    ),
    (
        "DRV",
        &[
            ("TS 808", "TS9"),
            ("TS 9", "TS9"),
            ("SD-1 OD", "TS9"),
            ("KLONE", "KLON"),
            ("BD BLUES", "KLON"),
            ("OCD DRIVE", "M77 OD"),
            ("RAT DIST", "SWEDE HM-2"),
            ("DS-1 DIST", "SWEDE HM-2"),
            ("DIST PLUS", "M77 OD"),
            ("BLUESBREAKER", "KLON"),
            ("KING OF TONE", "KLON"),
            ("TIMMY", "KLON"),
            ("ZEN DRIVE", "TS9"),
            ("MUFF PI", "M77 OD"),
            ("RAMS HEAD", "M77 OD"),
            ("GREEN RUSSIAN", "M77 OD"),
            ("FACE GERMAN.", "M77 OD"),
            ("FACE SILICON", "M77 OD"),
            ("BENDER MK2", "M77 OD"),
            ("OCTAFUZZ", "M77 OD"),
            ("FUZZ FACTORY", "M77 OD"),
            ("TREBLE BOOST", "M77 OD"),
            ("EP BOOST", "KLON"),
            ("METAL ZONE", "SWEDE HM-2"),
            ("PRECISION", "TS9"),
            ("BASS DI 7K", "KLON"),
        ],
    ),
    (
        "CAB",
        &[
            ("1x10 OPEN", "1x12 US OPEN"),
            ("2x10 VIBRO", "1x12 US OPEN"),
            ("2x12 BRIT", "4x12 GREEN"),
            ("4x10 TWEED", "1x12 US OPEN"),
            ("4x12 H30", "4x12 V30"),
            ("1x15 OPEN", "1x12 US OPEN"),
            ("8x10 BASS", "4x12 V30"),
            ("4x10 HORN", "1x12 US OPEN"),
        ],
    ),
];

/// Store format 6 removed the built-in amps and cabinets of the v34 set (AMP: NAM only, CAB: USER IR only). A file that
/// names one gets the factory NAM model nearest its character, or USER IR in slot IR1 with its cuts off.
const V34_AMPS: &[(&str, &str)] = &[
    ("TWIN", "TM26 GRN"),
    ("AC15 TB", "TM26 PLX"),
    ("JCM900", "TM26 BLU"),
    ("JCM2000", "TM26 RED"),
    ("MARK IV", "TM26 RED"),
    ("SHIRLEY", "TM26 PLX"),
    ("PRO MOD", "JRT GN 5"),
    ("5150", "JRT GN 7"),
];
const V34_CABS: &[&str] = &[
    "1x12 US OPEN",
    "2x12 BLUE",
    "4x12 GREEN",
    "4x12 T75",
    "4x12 V30",
    "1x12 CREAM",
    "DI (NO CAB)",
];

/// Why a file is not a preset file.
pub const NOT_A_PRESET_FILE: &str = "not a Gamut preset file";

/// A preset as a file holds it: blocks and types by name.
pub fn to_json(q: &Preset, cat: &Catalog, slot: Option<usize>) -> Value {
    let mut o = Map::new();
    if let Some(s) = slot {
        o.insert("slot".into(), json!(s + 1));
    }
    o.insert("v".into(), json!(VERSION));
    o.insert("name".into(), json!(q.name));
    let blocks: Vec<Value> = cat
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let t = q.kind[i];
            let kind = b.types.get(usize::from(t)).map_or(json!(t), |x| json!(x.name));
            json!({"block": b.label, "on": q.on[i] != 0, "type": kind, "params": q.p[i]})
        })
        .collect();
    o.insert("blocks".into(), Value::Array(blocks));
    let order: Vec<Value> = q
        .order
        .iter()
        .map(|i| cat.blocks.get(usize::from(*i)).map_or(json!(i), |b| json!(b.label)))
        .collect();
    o.insert("order".into(), Value::Array(order));
    Value::Object(o)
}

pub fn file_presets(presets: Vec<Value>) -> Value {
    json!({"format": "openpocket-presets", "version": 1, "presets": presets})
}

/// The presets of a file's text: a preset file's list, or a bare preset.
pub fn parse_file(text: &str) -> Result<Vec<Value>, String> {
    let o: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if o["format"] == "openpocket-presets"
        && let Some(list) = o["presets"].as_array()
    {
        return Ok(list.clone());
    }
    if o["blocks"].is_array() {
        return Ok(vec![o]);
    }
    Err(NOT_A_PRESET_FILE.into())
}

/// v35: delay TIME 20..1000 ms in 100 steps became 20..1000 ms in 80 steps, then up to 2 s.
pub fn dly_time_v35(v: u8) -> u8 {
    (f64::from(v) * (9.8 / 12.25) + 0.5).floor().min(80.0) as u8
}

/// What JavaScript's `Number(v)` makes of a JSON value; None is NaN.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Null => Some(0.0),
        Value::String(s) => {
            let s = s.trim();
            if s.is_empty() { Some(0.0) } else { s.parse().ok() }
        }
        _ => None,
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// The middle of the first run of knob values whose text is `text` (a model's or an IR slot's name).
fn knob_of(texts: Option<&Vec<String>>, text: &str) -> Option<u8> {
    let texts = texts?;
    let lo = texts.iter().position(|t| t == text)?;
    let mut hi = lo;
    while hi < 100 && texts.get(hi + 1).is_some_and(|t| t == text) {
        hi += 1;
    }
    Some(((lo + hi) >> 1) as u8)
}

struct BuiltIn {
    t: usize,
    /// None where the file's number is missing or not a number, which leaves the setting as it was.
    params: Vec<Option<f64>>,
    di: bool,
    warn: String,
}

/// A removed built-in type of this block of the catalogue.
fn built_in(block: &str, name: &str, params: Option<&[Option<f64>]>, b: &Block) -> Option<BuiltIn> {
    let want = if block == "AMP" { "NAM" } else { "USER IR" };
    let t = b.types.iter().position(|x| x.name == want)?;
    let texts = b.types[t].params.first().and_then(|p| p.texts.as_ref());
    let p = |i: usize| params.and_then(|v| v.get(i).copied().flatten());
    if block == "AMP"
        && let Some((_, to)) = V34_AMPS.iter().find(|(from, _)| *from == name)
    {
        let k = knob_of(texts, to)?;
        return Some(BuiltIn {
            t,
            params: vec![Some(f64::from(k)), p(0), p(1), p(2), p(3)],
            di: false,
            warn: format!("AMP: {name} (built-in, removed) -> NAM {to}"),
        });
    }
    if block == "CAB" && V34_CABS.contains(&name) {
        let k = knob_of(texts, texts?.first()?)?;
        let di = name == "DI (NO CAB)";
        return Some(BuiltIn {
            t,
            params: vec![Some(f64::from(k)), Some(0.0), Some(0.0), p(3), p(4)],
            di,
            warn: if di {
                "CAB: DI (NO CAB) (removed) -> the CAB block off, LEVEL +2.7 dB".into()
            } else {
                format!("CAB: {name} (built-in, removed) -> USER IR in slot IR1")
            },
        });
    }
    None
}

/// A preset from its JSON on top of `base`; problems (an unknown block or type) are listed, and the rest still comes through.
pub fn from_json(o: &Value, cat: &Catalog, base: &Preset) -> (Preset, Vec<String>) {
    let mut q = base.clone();
    let mut warn = vec![];
    let name = match &o["name"] {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) if n.as_f64().is_some_and(|x| x != 0.0) => Some(n.to_string()),
        _ => None,
    };
    q.name = clean_name(name.as_deref().unwrap_or(&q.name), 13);
    let version = number(&o["v"]).unwrap_or(f64::NAN);
    let by_label = |l: &str| cat.blocks.iter().position(|b| b.label == l);
    let mut di = false;
    let blocks = o["blocks"].as_array().map_or(&[][..], |a| a.as_slice());
    for ob in blocks {
        let label = ob["block"].as_str().unwrap_or("undefined");
        let Some(i) = by_label(label) else {
            warn.push(format!("unknown block {}", ob["block"].as_str().unwrap_or("undefined")));
            continue;
        };
        q.on[i] = u8::from(truthy(&ob["on"]));
        let types = &cat.blocks[i].types;
        let mut t: Option<usize> = match &ob["type"] {
            Value::Number(n) => n.as_f64().map(|x| {
                if x >= 0.0 && x.fract() == 0.0 {
                    x as usize
                } else {
                    usize::MAX
                }
            }),
            Value::String(s) => types.iter().position(|x| x.name == *s),
            _ => None,
        };
        let mut name = ob["type"].as_str().map(str::to_string);
        let mut params: Option<Vec<Option<f64>>> = ob["params"].as_array().map(|a| a.iter().map(number).collect());
        let old_name = name.clone();
        let moved = old_name.as_deref().filter(|_| t.is_none()).and_then(|n| {
            V33_TYPES
                .iter()
                .find(|(b, _)| *b == label)
                .and_then(|(_, m)| m.iter().find(|(from, _)| *from == n))
                .map(|(_, to)| to.to_string())
        });
        if let Some(to) = &moved {
            name = Some(to.clone());
            t = types.iter().position(|x| x.name == *to);
            if t.is_some() {
                warn.push(format!(
                    "{label}: {} (before v34) -> {to}",
                    old_name.as_deref().unwrap_or("")
                ));
            }
        }
        let old = match (&name, t) {
            (Some(n), None) => built_in(label, n, params.as_deref(), &cat.blocks[i]),
            _ => None,
        };
        if let Some(old) = old {
            if let Some(to) = &moved {
                warn.push(format!(
                    "{label}: {} (before v34) -> {to}",
                    old_name.as_deref().unwrap_or("")
                ));
            }
            t = Some(old.t);
            params = Some(old.params);
            warn.push(old.warn);
            if old.di && q.on[i] != 0 {
                q.on[i] = 0;
                di = true;
            }
        }
        match t {
            Some(t) if t < types.len() => q.kind[i] = t as u8,
            _ => warn.push(format!("{label}: unknown type {}", type_text(&ob["type"]))),
        }
        if let Some(params) = &params {
            for k in 0..q.p[i].len() {
                if let Some(v) = params.get(k).copied().flatten().filter(|v| v.is_finite()) {
                    q.p[i][k] = (v + 0.5).floor().clamp(0.0, 100.0) as u8;
                }
            }
        }
        if (version.is_nan() || version < 36.0) && label == "GT" {
            q.p[i][2] = 50;
        }
        let is_delay_time = label == "DLY" && types.get(usize::from(q.kind[i])).is_some_and(|x| x.name != "REVERSE");
        if (version.is_nan() || version < 35.0) && is_delay_time {
            let (was, now) = (q.p[i][0], dly_time_v35(q.p[i][0]));
            if now != was {
                q.p[i][0] = now;
                warn.push(format!("DLY: TIME {was} (before v35) -> {now}, same delay"));
            }
        }
    }
    if di && let Some(gt) = by_label("GT") {
        q.p[gt][2] = (q.p[gt][2] + 9).min(100);
    }
    if let Some(list) = o["order"].as_array() {
        let ord: Vec<Option<usize>> = list
            .iter()
            .map(|l| match l {
                Value::Number(n) => n.as_f64().filter(|x| *x >= 0.0 && x.fract() == 0.0).map(|x| x as usize),
                Value::String(s) => by_label(s),
                _ => None,
            })
            .collect();
        let n = q.order.len();
        let mut seen = vec![false; n];
        let usable = ord.len() == n
            && ord.iter().all(|x| {
                x.is_some_and(|x| {
                    let fresh = x < n && !seen[x];
                    if x < n {
                        seen[x] = true;
                    }
                    fresh
                })
            });
        if usable {
            q.order = ord.iter().map(|x| x.unwrap_or(0) as u8).collect();
        } else {
            warn.push("block order not usable: default order kept".into());
        }
    }
    (q, warn)
}

/// A file's `type` as a message shows it: a name as it is, a number as JavaScript prints it.
fn type_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "undefined".into(),
        other => other.to_string(),
    }
}
