// SPDX-License-Identifier: GPL-3.0-only
//! The editor as the window uses it: one connected pedal, what the window shows of it, and the changes a person makes. The
//! protocol is `editor.rs`; this file adds what the web editor's sections add on top (docs/edsound.js, edpresets.js,
//! edmodels.js): keeping the shown sound in step with the pedal, and one rule that the protocol alone does not keep.
//!
//! **Nothing is written to the pedal's flash without a "yes".** A change that plays at once (a knob, a block switched on, a
//! new order, a sound loaded from a file) lives in the pedal's memory and is gone at power-off, so it needs none. Saving a
//! sound into a slot, putting a slot back to its factory sound, writing or erasing a NAM model or a cabinet IR replace what
//! the pedal keeps, and each takes a `Replace`, which `Replace::new` makes only from the person's "yes" to that very
//! change. A `Replace` is used up by the change it names.
use undertone_protocol::ota::Midi;

use crate::editor::{Catalog, Editor, Error, Info, IrSlot, NamList, Preset, Slot, State};
use crate::presetfile;

/// A change that replaces what the pedal keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    /// The sound on the pedal now, saved into preset slot `n` (0..52).
    Save(u8),
    /// Preset slot `n` put back to its factory sound.
    Factory(u8),
    /// A NAM model written into user slot `n` (0..16).
    NamWrite(u8),
    NamErase(u8),
    /// A cabinet IR written into slot `n`.
    IrWrite(u8),
    IrErase(u8),
}

/// The person's "yes" to one `Write`.
#[derive(Debug, PartialEq, Eq)]
pub struct Replace {
    write: Write,
}

impl Replace {
    /// Only "yes" (any case, spaces trimmed) makes one; anything else, and no answer, is no.
    pub fn new(write: Write, answer: &str) -> Option<Replace> {
        answer.trim().eq_ignore_ascii_case("yes").then_some(Replace { write })
    }
}

/// Why there is no editor for what is plugged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    /// No port answered: no pedal, or another program holds its MIDI ports.
    NoPedal,
    /// A pedal answered, but it runs another firmware than Gamut.
    Other(String),
    /// The pedal went quiet while it was being read.
    Failed(Error),
}

pub struct Session<'m> {
    ed: Editor<'m>,
    pub info: Info,
    pub cat: Catalog,
    pub state: State,
    pub slots: Vec<Slot>,
    pub nam: Option<NamList>,
    pub ir: Option<Vec<IrSlot>>,
}

impl<'m> Session<'m> {
    /// Connects and reads everything the window shows. `cached` is the catalogue of an earlier look at this firmware.
    pub fn open(
        midi: &'m mut dyn Midi,
        cached: Option<&Catalog>,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Session<'m>, Closed> {
        let mut ed = Editor::new(midi);
        let Some(info) = ed.connect() else {
            return Err(match &ed.other {
                Some(o) => Closed::Other(o.name.clone()),
                None => Closed::NoPedal,
            });
        };
        let cat = ed.catalog(cached, progress).map_err(Closed::Failed)?;
        let state = ed.state().map_err(Closed::Failed)?;
        let mut s = Session {
            ed,
            info,
            cat,
            state,
            slots: vec![],
            nam: None,
            ir: None,
        };
        s.read_slots().map_err(Closed::Failed)?;
        // while watched, the pedal sends the sound it changes on its own (a knob, a footswitch)
        s.ed.watch(true).map_err(Closed::Failed)?;
        Ok(s)
    }

    fn read_slots(&mut self) -> Result<(), Error> {
        self.slots = self.ed.list()?;
        if self.ed.has_nam() {
            self.nam = Some(self.ed.nam_list()?);
        }
        if self.ed.has_ir() {
            self.ir = Some(self.ed.ir_list()?);
        }
        Ok(())
    }

    pub fn rate(&self) -> u32 {
        self.ed.rate()
    }

    /// The pedal stopped answering or its port went away.
    pub fn lost(&self) -> bool {
        self.ed.lost()
    }

    /// Waits up to `ms` for the pedal's own changes; true when the shown sound changed.
    pub fn listen(&mut self, ms: u64) -> bool {
        self.ed.listen(ms);
        match self.ed.pushed().pop() {
            Some(st) => {
                self.state = st;
                true
            }
            None => false,
        }
    }

    // ---- changes that play at once and are gone at power-off ----

    pub fn set_param(&mut self, b: u8, k: u8, v: u8) -> Result<(), Error> {
        let v = self.ed.set_param(b, k, v)?;
        self.state.preset.p[usize::from(b)][usize::from(k)] = v;
        self.state.dirty = true;
        Ok(())
    }

    pub fn set_on(&mut self, b: u8, on: bool) -> Result<(), Error> {
        self.ed.set_on(b, on)?;
        self.state.preset.on[usize::from(b)] = u8::from(on);
        self.state.dirty = true;
        Ok(())
    }

    /// A new type resets the block's settings to what the type starts with, so the sound is read again.
    pub fn set_type(&mut self, b: u8, t: u8) -> Result<(), Error> {
        self.ed.set_type(b, t)?;
        self.state = self.ed.state()?;
        Ok(())
    }

    pub fn rename(&mut self, name: &str) -> Result<(), Error> {
        self.state.preset.name = self.ed.name(name)?;
        self.state.dirty = true;
        Ok(())
    }

    /// The signal chain in this order; the pedal refuses what is not a permutation.
    pub fn reorder(&mut self, order: &[u8]) -> Result<(), Error> {
        if self.ed.order(order)? == 0 {
            self.state.preset.order = order.to_vec();
            self.state.dirty = true;
        }
        Ok(())
    }

    pub fn focus(&mut self, b: u8) -> Result<(), Error> {
        self.ed.focus(b)?;
        self.state.focus = b;
        Ok(())
    }

    /// Plays preset slot `slot`. A sound changed and not saved is dropped, which the window says beforehand.
    pub fn select(&mut self, slot: u8) -> Result<(), Error> {
        self.ed.select(slot)?;
        self.state = self.ed.state()?;
        Ok(())
    }

    /// A sound from a preset file, played on the pedal in place of the current one (not saved). Returns what the file's
    /// age or unknown names made it change.
    pub fn load_file(&mut self, text: &str) -> Result<Vec<String>, String> {
        let list = presetfile::parse_file(text)?;
        let Some(first) = list.first() else {
            return Err("the file holds no preset".into());
        };
        let (q, warn) = presetfile::from_json(first, &self.cat, &self.state.preset);
        self.put(&q)?;
        Ok(warn)
    }

    fn put(&mut self, q: &Preset) -> Result<(), String> {
        if self.ed.put(q).map_err(|e| e.to_string())? != 0 {
            return Err("the pedal did not take that sound".into());
        }
        self.state = self.ed.state().map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---- changes that replace what the pedal keeps ----

    fn allowed(replace: Replace, write: Write) -> Result<(), Error> {
        if replace.write == write {
            Ok(())
        } else {
            Err(Error::Refused("that answer was for another change".into()))
        }
    }

    /// What `write` replaces, in the words of the question the window asks first.
    pub fn question(&self, write: Write) -> String {
        let slot = |n: u8| {
            let s = self.slots.get(usize::from(n));
            let nm = s.map_or("", |s| s.name.as_str());
            if s.is_some_and(|s| s.saved) {
                format!("your saved sound {:02}, “{nm}”", n + 1)
            } else {
                format!("sound {:02}, “{nm}”, which is still the factory sound", n + 1)
            }
        };
        let model = |n: u8| {
            let m = self.nam.as_ref().and_then(|l| l.models.get(l.nfact + usize::from(n)));
            match m {
                Some(m) if m.used => format!("the model “{}” in slot {}", m.name, n + 1),
                _ => format!("model slot {}, which is empty", n + 1),
            }
        };
        let cab = |n: u8| match self.ir.as_ref().and_then(|l| l.get(usize::from(n))) {
            Some(c) if c.used => format!("the cabinet “{}” in slot {}", c.name, n + 1),
            _ => format!("cabinet slot {}, which is empty", n + 1),
        };
        match write {
            Write::Save(n) => format!("This replaces {} with the sound on the pedal now.", slot(n)),
            Write::Factory(n) => format!("This puts {} back to its factory sound.", slot(n)),
            Write::NamWrite(n) => format!("This writes the model into {}.", model(n)),
            Write::NamErase(n) => format!("This erases {}.", model(n)),
            Write::IrWrite(n) => format!("This writes the cabinet into {}.", cab(n)),
            Write::IrErase(n) => format!("This erases {}.", cab(n)),
        }
    }

    pub fn save(&mut self, slot: u8, replace: Replace) -> Result<(), Error> {
        Self::allowed(replace, Write::Save(slot))?;
        if self.ed.save(slot)? != 0 {
            return Err(Error::Refused("the pedal could not write that sound".into()));
        }
        self.state = self.ed.state()?;
        self.read_slots()
    }

    pub fn factory(&mut self, slot: u8, replace: Replace) -> Result<(), Error> {
        Self::allowed(replace, Write::Factory(slot))?;
        if self.ed.slot_put(slot, None, true)? != 0 {
            return Err(Error::Refused("the pedal could not write that sound".into()));
        }
        self.slots = self.ed.list()?;
        Ok(())
    }

    /// 0 written; the pedal's own refusal otherwise ("the model is damaged", "the flash did not take it").
    fn after(rc: u8, what: &str) -> Result<(), Error> {
        match rc {
            0 => Ok(()),
            1 => Err(Error::Refused(format!(
                "the pedal refused the {what}: it is damaged or not the right kind"
            ))),
            _ => Err(Error::Refused(format!(
                "the pedal could not write the {what} to its memory"
            ))),
        }
    }

    pub fn nam_write(
        &mut self,
        slot: u8,
        bytes: &[u8],
        replace: Replace,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(), Error> {
        Self::allowed(replace, Write::NamWrite(slot))?;
        let rc = self.ed.nam_upload(slot, bytes, progress)?;
        self.refresh_models()?;
        Self::after(rc, "model")
    }

    pub fn nam_erase(&mut self, slot: u8, replace: Replace) -> Result<(), Error> {
        Self::allowed(replace, Write::NamErase(slot))?;
        let rc = self.ed.nam_erase(slot)?;
        self.refresh_models()?;
        Self::after(rc, "model")
    }

    pub fn ir_write(
        &mut self,
        slot: u8,
        bytes: &[u8],
        replace: Replace,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(), Error> {
        Self::allowed(replace, Write::IrWrite(slot))?;
        let rc = self.ed.ir_upload(slot, bytes, progress)?;
        self.refresh_models()?;
        Self::after(rc, "cabinet")
    }

    pub fn ir_erase(&mut self, slot: u8, replace: Replace) -> Result<(), Error> {
        Self::allowed(replace, Write::IrErase(slot))?;
        let rc = self.ed.ir_erase(slot)?;
        self.refresh_models()?;
        Self::after(rc, "cabinet")
    }

    /// The models and cabinets name themselves in the AMP and CAB blocks' texts, and the sound may use one: read again.
    fn refresh_models(&mut self) -> Result<(), Error> {
        if self.ed.has_nam() {
            self.nam = Some(self.ed.nam_list()?);
        }
        if self.ed.has_ir() {
            self.ir = Some(self.ed.ir_list()?);
        }
        let cached = self.cat.clone();
        self.cat = self.ed.catalog(Some(&cached), &mut |_| {})?;
        self.state = self.ed.state()?;
        Ok(())
    }
}
