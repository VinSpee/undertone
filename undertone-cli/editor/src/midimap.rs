// SPDX-License-Identifier: GPL-3.0-only
//! Musical MIDI: docs/pxmidi.js in Rust. The pedal's own Control Change map (docs/MIDI.md, firmware/apps/gamut/px_midi.h:
//! the same numbers and the same scaling), a decoder for the messages a port delivers, and the editor's learned mappings: a
//! control of another MIDI device (a foot controller plugged into the computer) -> something on the pedal. No port here.

use serde_json::{Value, json};

pub const NBLK: u8 = 12;
pub const NPAR: u8 = 5;
pub const CC_MASTER: u8 = 7;
pub const CC_TOGGLE0: u8 = 8;
pub const CC_ON0: u8 = 20;
pub const CC_TYPE0: u8 = 52;

/// The Control Change number of setting `k` of block `b` (`b < NBLK`, `k < NPAR`): 60 settings over three runs of free
/// numbers (px_cc_param).
pub fn cc_param(b: u8, k: u8) -> u8 {
    let i = u32::from(b) * u32::from(NPAR) + u32::from(k);
    (match i {
        0..5 => 33 + i,
        5..18 => 34 + i,
        18..46 => 70 + (i - 18),
        _ => 102 + (i - 46),
    }) as u8
}

pub fn cc_on(b: u8) -> u8 {
    CC_ON0 + b
}

pub fn cc_toggle(b: u8) -> u8 {
    CC_TOGGLE0 + b
}

pub fn cc_type(b: u8) -> u8 {
    CC_TYPE0 + b
}

/// What a Control Change number means to the pedal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcTarget {
    Master,
    Toggle { b: u8 },
    On { b: u8 },
    Type { b: u8 },
    Param { b: u8, k: u8 },
}

pub fn cc_target(cc: u8) -> Option<CcTarget> {
    let block = |base: u8| (base..base + NBLK).contains(&cc).then(|| cc - base);
    if cc == CC_MASTER {
        Some(CcTarget::Master)
    } else if let Some(b) = block(CC_TOGGLE0) {
        Some(CcTarget::Toggle { b })
    } else if let Some(b) = block(CC_ON0) {
        Some(CcTarget::On { b })
    } else if let Some(b) = block(CC_TYPE0) {
        Some(CcTarget::Type { b })
    } else {
        (0..NBLK)
            .flat_map(|b| (0..NPAR).map(move |k| (b, k)))
            .find(|&(b, k)| cc_param(b, k) == cc)
            .map(|(b, k)| CcTarget::Param { b, k })
    }
}

// value scaling (pxm_to_cc, pxm_from_cc, pxm_type_to_cc, pxm_type_from_cc): the JavaScript floors a real quotient

/// A setting's 0..100 -> a Control Change value.
pub fn to_cc(v: i32) -> i32 {
    (i64::from(v) * 127 + 50).div_euclid(100) as i32
}

/// A Control Change value -> a setting's 0..100.
pub fn from_cc(c: i32) -> i32 {
    (i64::from(c) * 100 + 63).div_euclid(127) as i32
}

/// Model `t` of a block with `n` models -> a Control Change value; 0 for a block with no models.
pub fn type_to_cc(t: i32, n: i32) -> i32 {
    (i64::from(t) * 128 + 64)
        .checked_div_euclid(i64::from(n))
        .map_or(0, |q| q as i32)
}

/// A Control Change value -> the model of a block with `n` models.
pub fn type_from_cc(c: i32, n: i32) -> i32 {
    (i64::from(c) * i64::from(n)).div_euclid(128) as i32
}

/// One MIDI message as a port delivers it (channels 1..16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Msg {
    Clock,
    Start,
    Continue,
    Stop,
    Cc { ch: u8, cc: u8, value: u8 },
    Pc { ch: u8, program: u8 },
    Note { ch: u8, note: u8, value: u8 },
    NoteOff { ch: u8, note: u8, value: u8 },
    Other { ch: u8 },
}

/// A message as a port delivers it -> what it is, or `None` for what is not musical (SysEx, running data).
pub fn decode(d: &[u8]) -> Option<Msg> {
    let s = *d.first().filter(|s| **s >= 0x80)?;
    match s {
        0xF8 => return Some(Msg::Clock),
        0xFA => return Some(Msg::Start),
        0xFB => return Some(Msg::Continue),
        0xFC => return Some(Msg::Stop),
        0xF0.. => return None,
        _ => {}
    }
    let ch = (s & 15) + 1;
    let at = |i: usize| d[i] & 127;
    Some(match (s & 0xF0, d.len()) {
        (0xB0, 3..) => Msg::Cc {
            ch,
            cc: at(1),
            value: at(2),
        },
        (0xC0, 2..) => Msg::Pc { ch, program: at(1) },
        (0x90, 3..) if d[2] != 0 => Msg::Note {
            ch,
            note: at(1),
            value: at(2),
        },
        (0x90 | 0x80, 3..) => Msg::NoteOff {
            ch,
            note: at(1),
            value: at(2),
        },
        _ => Msg::Other { ch },
    })
}

// ---- learned mappings

/// The control a mapping listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Src {
    pub ch: u8,
    pub cc: u8,
}

/// How a switch mapped to a block's on/off acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 64 and above is on.
    Follow,
    /// Each press (a value of 64 or more) flips it.
    Toggle,
}

/// What a mapping does on the pedal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tgt {
    /// The control's 0..127 sets the setting's 0..100.
    Param {
        b: u8,
        k: u8,
    },
    On {
        b: u8,
        mode: Mode,
    },
    /// The control's range is cut in as many slices as the block has models.
    Type {
        b: u8,
    },
    /// A press goes `step` presets on (1 or -1).
    Preset {
        step: i8,
    },
}

/// A learned mapping. `slot` is `None` for every preset, or the 0-based preset slot it holds in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub id: String,
    pub src: Src,
    pub tgt: Tgt,
    pub slot: Option<u8>,
}

pub fn same_src(a: &Src, b: &Src) -> bool {
    a.ch == b.ch && a.cc == b.cc
}

/// The same thing on the pedal: a switch's mode is how it acts, not what it is, so it does not tell two targets apart.
pub fn same_tgt(a: &Tgt, b: &Tgt) -> bool {
    match (a, b) {
        (Tgt::Param { b: b1, k: k1 }, Tgt::Param { b: b2, k: k2 }) => b1 == b2 && k1 == k2,
        (Tgt::On { b: b1, .. }, Tgt::On { b: b2, .. }) | (Tgt::Type { b: b1 }, Tgt::Type { b: b2 }) => b1 == b2,
        (Tgt::Preset { step: s1 }, Tgt::Preset { step: s2 }) => s1 == s2,
        _ => false,
    }
}

/// The mappings a Control Change triggers in preset `slot`: one of this preset wins over one for every preset.
pub fn resolve<'a>(mappings: &'a [Mapping], msg: &Msg, slot: u8) -> Vec<&'a Mapping> {
    let Msg::Cc { ch, cc, .. } = *msg else { return vec![] };
    let hit: Vec<&Mapping> = mappings
        .iter()
        .filter(|m| same_src(&m.src, &Src { ch, cc }) && m.slot.is_none_or(|s| s == slot))
        .collect();
    if hit.iter().any(|m| m.slot == Some(slot)) {
        hit.into_iter().filter(|m| m.slot == Some(slot)).collect()
    } else {
        hit
    }
}

/// What the pedal's state says, for the mappings that depend on it.
pub trait Ctx {
    fn on(&self, b: u8) -> bool;
    fn ntypes(&self, b: u8) -> i32;
}

/// What a mapping does with a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Param { b: u8, k: u8, v: i32 },
    On { b: u8, v: u8 },
    Type { b: u8, t: i32 },
    Preset { step: i8 },
}

/// What a mapping does with a value: nothing (`None`) for a pedal released or a toggle's 0.
pub fn action(m: &Mapping, value: u8, ctx: &dyn Ctx) -> Option<Action> {
    let press = value >= 64;
    match m.tgt {
        Tgt::Param { b, k } => Some(Action::Param {
            b,
            k,
            v: from_cc(i32::from(value)),
        }),
        Tgt::On { b, mode: Mode::Toggle } => press.then(|| Action::On {
            b,
            v: u8::from(!ctx.on(b)),
        }),
        Tgt::On { b, mode: Mode::Follow } => Some(Action::On { b, v: u8::from(press) }),
        Tgt::Type { b } => Some(Action::Type {
            b,
            t: type_from_cc(i32::from(value), ctx.ntypes(b)),
        }),
        Tgt::Preset { step } => press.then_some(Action::Preset { step }),
    }
}

/// Learn: `src` now drives `tgt` in `slot`. A control drives one thing per scope, and a target has one control per scope.
pub fn learn(mappings: &[Mapping], src: Src, tgt: Tgt, slot: Option<u8>, id: &str) -> Vec<Mapping> {
    let mut out: Vec<Mapping> = mappings
        .iter()
        .filter(|m| !(m.slot == slot && (same_src(&m.src, &src) || same_tgt(&m.tgt, &tgt))))
        .cloned()
        .collect();
    out.push(Mapping {
        id: id.to_string(),
        src,
        tgt,
        slot,
    });
    out
}

impl Mapping {
    /// The stored form: what [`clean_mappings`] reads back.
    pub fn to_json(&self) -> Value {
        let tgt = match self.tgt {
            Tgt::Param { b, k } => json!({"kind": "param", "b": b, "k": k}),
            Tgt::On { b, mode } => {
                json!({"kind": "on", "b": b, "mode": if mode == Mode::Toggle { "toggle" } else { "follow" }})
            }
            Tgt::Type { b } => json!({"kind": "type", "b": b}),
            Tgt::Preset { step } => json!({"kind": "preset", "step": step}),
        };
        json!({"id": self.id, "src": {"ch": self.src.ch, "cc": self.src.cc}, "tgt": tgt, "slot": self.slot})
    }
}

/// Stored mappings (JSON) -> the ones that are well formed; anything else is dropped. An id that is not text is kept as the
/// text it prints as, and a field the mapping does not know is not kept.
pub fn clean_mappings(list: &Value) -> Vec<Mapping> {
    let Some(list) = list.as_array() else { return vec![] };
    let int = |v: &Value, lo: i64, hi: i64| -> Option<u8> {
        let f = v
            .as_f64()
            .filter(|f| f.fract() == 0.0 && (lo as f64..=hi as f64).contains(f))?;
        Some(f as u8)
    };
    list.iter()
        .filter_map(|m| {
            let (src, tgt) = (m.get("src")?, m.get("tgt")?);
            let (ch, cc) = (int(src.get("ch")?, 1, 16)?, int(src.get("cc")?, 0, 127)?);
            let slot = match m.get("slot")? {
                Value::Null => None,
                s => Some(int(s, 0, 126)?),
            };
            let b = || int(tgt.get("b")?, 0, i64::from(NBLK) - 1);
            let tgt = match tgt.get("kind")?.as_str()? {
                "param" => Tgt::Param {
                    b: b()?,
                    k: int(tgt.get("k")?, 0, i64::from(NPAR) - 1)?,
                },
                "on" => Tgt::On {
                    b: b()?,
                    mode: match tgt.get("mode")?.as_str()? {
                        "follow" => Mode::Follow,
                        "toggle" => Mode::Toggle,
                        _ => return None,
                    },
                },
                "type" => Tgt::Type { b: b()? },
                "preset" => Tgt::Preset {
                    step: match tgt.get("step")?.as_f64()? {
                        1.0 => 1,
                        -1.0 => -1,
                        _ => return None,
                    },
                },
                _ => return None,
            };
            let id = match m.get("id") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            Some(Mapping {
                id,
                src: Src { ch, cc },
                tgt,
                slot,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_app_stored_reads_back() {
        let ms = learn(
            &learn(
                &[],
                Src { ch: 1, cc: 80 },
                Tgt::On {
                    b: 3,
                    mode: Mode::Toggle,
                },
                None,
                "a",
            ),
            Src { ch: 2, cc: 81 },
            Tgt::Preset { step: -1 },
            Some(4),
            "b",
        );
        let stored = Value::Array(ms.iter().map(Mapping::to_json).collect());
        assert_eq!(clean_mappings(&stored), ms);
    }

    #[test]
    fn a_switchs_mode_does_not_make_it_another_target() {
        let follow = Tgt::On {
            b: 2,
            mode: Mode::Follow,
        };
        let ms = learn(&[], Src { ch: 1, cc: 10 }, follow, None, "a");
        let ms = learn(
            &ms,
            Src { ch: 1, cc: 11 },
            Tgt::On {
                b: 2,
                mode: Mode::Toggle,
            },
            None,
            "b",
        );
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].src.cc, 11);
    }
}
