// SPDX-License-Identifier: GPL-3.0-only
//! The Gamut editor without a window: the editor protocol (docs/pxedit.js, docs/EDITOR-PROTOCOL.md), the NAM and cabinet IR
//! imports (docs/pxnam.js, docs/pxir.js) and the pedal's Control Change map (docs/pxmidi.js). Like the protocol crate it
//! holds no system code: the pedal's MIDI ports come in through `undertone_protocol::ota::{Midi, Link}`.
//! The JavaScript is the specification; `tests/fixtures/record_editor.mjs` records what it does and the tests here must match.
#![forbid(unsafe_code)]

pub mod editor;
pub mod ir;
pub mod midimap;
pub mod nam;
pub mod presetfile;
pub mod session;
