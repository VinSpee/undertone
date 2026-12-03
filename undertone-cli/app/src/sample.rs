// SPDX-License-Identifier: GPL-3.0-only
//! What the editor's pictures and tests show: a Gamut pedal's catalogue (its twelve blocks, as the firmware names them) and a
//! sound, for `--snap --scene edit-...`. The window never shows this on a real pedal.
use std::sync::Arc;

use undertone_editor::editor::{Block, Catalog, Info, IrSlot, NamList, NamModel, Param, Preset, Slot, State, Type};

use crate::editwork::View;

/// (label, name, colour, the first types as (name, settings)).
type Row = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static [&'static str])],
);

const BLOCKS: [Row; 12] = [
    (
        "GT",
        "NOISE GATE",
        "#5ab2ff",
        &[("NOISE GATE", &["THRESH", "RELEASE", "PRESET LVL"])],
    ),
    (
        "CMP",
        "COMPRESSOR",
        "#5ab2ff",
        &[
            ("SQUASH", &["SUSTAIN", "ATTACK", "LEVEL"]),
            ("STUDIO", &["SUSTAIN", "ATTACK", "LEVEL", "MIX"]),
            ("OPTO LA-2", &["COMPRESS", "LEVEL", "MIX"]),
        ],
    ),
    (
        "PIT",
        "PITCH",
        "#c561ff",
        &[
            ("OCTAVER", &["DRY", "SUB -1", "SUB -2", "UP +1", "TONE"]),
            ("POLY OCTAVE", &["DRY", "OCT -1", "OCT +1"]),
            ("WHAMMY", &["SHIFT", "MIX", "GLIDE"]),
        ],
    ),
    (
        "SFX",
        "SPECIAL FX",
        "#ff61d5",
        &[
            ("ENVELOPE WAH", &["SENS", "RESO", "RANGE", "DECAY"]),
            ("AUTO WAH", &["RATE", "DEPTH", "RESO", "CENTER"]),
            ("RING MOD", &["FREQ", "MIX", "WOBBLE"]),
        ],
    ),
    (
        "DRV",
        "DRIVE",
        "#ffc200",
        &[
            ("TS9", &["DRIVE", "TONE", "LEVEL"]),
            ("KLON", &["DRIVE", "TREBLE", "LEVEL"]),
            ("M77 OD", &["DRIVE", "TONE", "LEVEL"]),
        ],
    ),
    (
        "AMP",
        "AMP",
        "#ff6500",
        &[("NAM", &["MODEL", "GAIN", "BASS", "MID", "TREBLE"])],
    ),
    (
        "CAB",
        "CABINET",
        "#cd8952",
        &[("USER IR", &["IR", "LOW CUT", "HIGH CUT"])],
    ),
    (
        "EQ",
        "EQUALIZER",
        "#6aff41",
        &[
            ("5 BAND", &["100 HZ", "400 HZ", "1 KHZ", "2.5 KHZ", "6 KHZ"]),
            ("GRAPHIC 5", &["80 HZ", "240 HZ", "750 HZ", "2.2 KHZ", "6.6 KHZ"]),
            ("PARAMETRIC", &["LOW", "MID FREQ", "MID GAIN", "MID Q", "HIGH"]),
        ],
    ),
    (
        "MOD",
        "MODULATION",
        "#7baaff",
        &[
            ("CE CHORUS", &["RATE", "DEPTH", "MIX"]),
            ("DIMENSION", &["MODE", "MIX"]),
            ("FLANGER", &["RATE", "DEPTH", "MANUAL", "FDBK", "MIX"]),
        ],
    ),
    (
        "DLY",
        "DELAY",
        "#41ffff",
        &[
            ("DIGITAL", &["TIME", "FDBK", "MIX", "TONE"]),
            ("ANALOG BBD", &["TIME", "FDBK", "MIX", "TONE"]),
            ("MEMORY MAN", &["TIME", "FDBK", "MIX", "RATE", "DEPTH"]),
        ],
    ),
    (
        "REV",
        "REVERB",
        "#8bff00",
        &[
            ("ROOM", &["DECAY", "TONE", "MIX"]),
            ("HALL", &["DECAY", "TONE", "MIX"]),
            ("CATHEDRAL", &["DECAY", "TONE", "MIX"]),
        ],
    ),
    (
        "SYN",
        "INSTRUMENT",
        "#ff1494",
        &[
            ("ORGAN", &["16'", "8'", "4'", "PERC", "DRY"]),
            ("CHURCH ORGAN", &["16'", "8'", "4'", "2'", "DRY"]),
            ("STRINGS", &["ATTACK", "RELEASE", "OCTAVE", "TONE", "DRY"]),
        ],
    ),
];

pub fn catalog() -> Catalog {
    Catalog {
        blocks: BLOCKS
            .iter()
            .map(|(label, name, color, types)| Block {
                label: (*label).into(),
                name: (*name).into(),
                color: (*color).into(),
                types: types
                    .iter()
                    .map(|(n, ps)| Type {
                        name: (*n).into(),
                        params: ps
                            .iter()
                            .map(|p| Param {
                                name: (*p).into(),
                                texts: None,
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

pub fn view() -> View {
    let on = [1, 0, 0, 0, 1, 1, 1, 0, 0, 1, 1, 0];
    let p = (0..12u8)
        .map(|b| (0..5u8).map(|k| (20 + 9 * b + 13 * k) % 101).collect())
        .collect();
    let preset = Preset {
        name: "SUPER CLEAN".into(),
        on: on.to_vec(),
        kind: vec![0; 12],
        p,
        order: (0..12).collect(),
    };
    let names = ["SUPER CLEAN", "CRUNCH", "LEAD", "AMBIENT", "BLUES", "METAL"];
    View {
        info: Info {
            proto: 6,
            version: "1.0b1".into(),
            identity: "PocketX_950".into(),
            nblk: 12,
            npar: 5,
            nslot: 52,
            name_max: 13,
            port: "OpenPocket".into(),
            rate: 48000,
        },
        cat: Arc::new(catalog()),
        state: State {
            slot: 0,
            dirty: true,
            saved: false,
            focus: 5,
            preset,
        },
        slots: (0..52)
            .map(|i| Slot {
                slot: i,
                saved: i < 2,
                name: names[i % names.len()].into(),
            })
            .collect(),
        nam: Some(NamList {
            nfact: 6,
            nuser: 4,
            models: (0..4)
                .map(|i| NamModel {
                    index: 6 + i,
                    user: true,
                    slot: i as i64,
                    used: i < 2,
                    name: ["FENDER DLX", "JCM800", "", ""][i].into(),
                })
                .collect(),
        }),
        ir: Some(
            (0..4)
                .map(|i| IrSlot {
                    slot: i,
                    used: i == 0,
                    factory: false,
                    name: if i == 0 { "4X12 V30".into() } else { String::new() },
                })
                .collect(),
        ),
    }
}
