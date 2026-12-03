// SPDX-License-Identifier: GPL-3.0-only
//! The editor protocol: docs/pxedit.js's `Editor` (docs/EDITOR-PROTOCOL.md; the pedal's side is
//! firmware/apps/gamut/px_editor.h). Requests and replies, one at a time, over the SysEx of one MIDI port pair. The
//! computer's ports and clock come in through `Midi` and `Link`, so the tests replay what the JavaScript did against the
//! simulated pedal (tests/edsim.c) and need no port.
use std::collections::VecDeque;
use std::fmt;

use undertone_protocol::ota::{self, Link, Midi};

use crate::{ir, nam};

/// The editor's SysEx header: manufacturer 7D (non-commercial), then "OP".
const H: [u8; 3] = [0x7D, 0x4F, 0x50];

/// The commands, numbered as `C` in docs/pxedit.js.
pub mod cmd {
    pub const INFO: u8 = 1;
    pub const CAT_BLOCK: u8 = 2;
    pub const CAT_TYPE: u8 = 3;
    pub const TEXTS: u8 = 4;
    pub const STATE: u8 = 5;
    pub const SET: u8 = 6;
    pub const ORDER: u8 = 7;
    pub const NAME: u8 = 8;
    pub const PUT: u8 = 9;
    pub const SELECT: u8 = 10;
    pub const FOCUS: u8 = 11;
    pub const LIST: u8 = 12;
    pub const SLOT_GET: u8 = 13;
    pub const SLOT_PUT: u8 = 14;
    pub const COMMIT: u8 = 15;
    pub const SAVE: u8 = 16;
    pub const WATCH: u8 = 17;
    pub const PING: u8 = 18;
    pub const NAM_LIST: u8 = 19;
    pub const NAM_WRITE: u8 = 20;
    pub const NAM_COMMIT: u8 = 21;
    pub const NAM_ERASE: u8 = 22;
    pub const DIAG: u8 = 23;
    pub const IR_LIST: u8 = 24;
    pub const IR_WRITE: u8 = 25;
    pub const IR_COMMIT: u8 = 26;
    pub const IR_ERASE: u8 = 27;
}

/// Bytes per NAM_WRITE (firmware/apps/gamut/px_models.h NM_CHUNK).
pub const NAM_CHUNK: usize = 112;
/// A preset as the pedal sends it: `px_preset_t`.
pub const P_SIZE: usize = 110;
const TIMEOUT: u64 = 1500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not connected, or the pedal's port went away.
    Closed,
    /// The pedal did not answer a request or its retry.
    Timeout,
    /// A reply ended before the arguments the command has.
    Short,
    /// The editor refused the work itself, in words a person reads.
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Closed => "not connected",
            Error::Timeout => "the pedal did not answer",
            Error::Short => "reply too short",
            Error::Refused(m) => m,
        })
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// A reply's arguments, read in order.
struct Reader<'a> {
    a: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn new(a: &'a [u8]) -> Self {
        Reader { a, i: 0 }
    }

    fn b(&mut self) -> Result<u8> {
        let v = *self.a.get(self.i).ok_or(Error::Short)?;
        self.i += 1;
        Ok(v)
    }

    /// Three 7-bit bytes, low first.
    fn b21(&mut self) -> Result<u32> {
        let (a, b, c) = (self.b()?, self.b()?, self.b()?);
        Ok(u32::from(a) | u32::from(b) << 7 | u32::from(c) << 14)
    }

    /// A text that ends in a zero byte; each byte is one character, as `String.fromCharCode` makes it.
    fn s(&mut self) -> Result<String> {
        let mut t = String::new();
        loop {
            match self.b()? {
                0 => return Ok(t),
                c => t.push(char::from(c)),
            }
        }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let r = self.a.get(self.i..self.i + n).ok_or(Error::Short)?;
        self.i += n;
        Ok(r)
    }
}

/// What the pedal says it is (INFO).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub proto: u8,
    pub version: String,
    pub identity: String,
    pub nblk: usize,
    pub npar: usize,
    pub nslot: usize,
    pub name_max: usize,
    pub port: String,
    /// The pedal's sample rate (Hz); protocol 6 and up says it, before that it is 44100.
    pub rate: u32,
}

/// One sound: `px_preset_t`'s 110 bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    pub on: Vec<u8>,
    pub kind: Vec<u8>,
    pub p: Vec<Vec<u8>>,
    pub order: Vec<u8>,
}

/// The pedal's current sound and where it came from (STATE).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub slot: u8,
    pub dirty: bool,
    pub saved: bool,
    pub focus: u8,
    pub preset: Preset,
}

pub fn decode_preset(b: &[u8], nblk: usize, npar: usize) -> Preset {
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let name: String = b[..14.min(b.len())]
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| char::from(*c))
        .collect();
    let mut i = 14;
    let on = (0..nblk).map(|k| u8::from(at(i + k) != 0)).collect();
    i += nblk;
    let kind = (0..nblk).map(|k| at(i + k)).collect();
    i += nblk;
    let mut p = vec![];
    for _ in 0..nblk {
        p.push((0..npar).map(|j| at(i + j)).collect());
        i += npar;
    }
    let order = (0..nblk).map(|k| at(i + k)).collect();
    Preset {
        name,
        on,
        kind,
        p,
        order,
    }
}

pub fn encode_preset(q: &Preset, nblk: usize, npar: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(P_SIZE);
    let name = clean_name(&q.name, 13);
    let name: Vec<u16> = name.encode_utf16().collect();
    out.extend((0..14).map(|i| name.get(i).map_or(0, |c| *c as u8)));
    out.extend((0..nblk).map(|k| u8::from(q.on.get(k).is_some_and(|x| *x != 0))));
    out.extend((0..nblk).map(|k| q.kind[k] & 0x7F));
    for k in 0..nblk {
        out.extend((0..npar).map(|j| q.p[k][j].min(100)));
    }
    out.extend((0..nblk).map(|k| q.order[k] & 0x7F));
    out
}

/// Printable ASCII only, as the pedal's font has: anything else becomes `?`, one for each UTF-16 unit as JavaScript counts.
pub fn clean_name(s: &str, max: usize) -> String {
    s.encode_utf16()
        .map(|c| {
            if (0x20..=0x7E).contains(&c) {
                c as u8 as char
            } else {
                '?'
            }
        })
        .take(max)
        .collect()
}

/// A block of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub label: String,
    pub name: String,
    /// `#rrggbb`, from the pedal's RGB565 tile colour.
    pub color: String,
    pub types: Vec<Type>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Type {
    pub name: String,
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    /// The text of each value 0..=100, for a setting that shows words (a delay's time, a model's name).
    pub texts: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Catalog {
    pub blocks: Vec<Block>,
}

/// One slot of the 52.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub slot: usize,
    pub saved: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamModel {
    pub index: usize,
    pub user: bool,
    /// The user slot, or below zero for a factory model.
    pub slot: i64,
    pub used: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamList {
    pub nfact: usize,
    pub nuser: usize,
    pub models: Vec<NamModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrSlot {
    pub slot: usize,
    pub used: bool,
    pub factory: bool,
    pub name: String,
}

/// The DSP load and the answers of PING, as far as the firmware sends them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ping {
    pub load: u8,
    pub bypass: bool,
    pub c1: bool,
    pub peak: Option<u8>,
    pub peak_all: Option<u8>,
    pub xrun: Option<u32>,
    pub clip: Option<u32>,
    pub stack_free: Option<u32>,
    pub irq_stack_free: Option<u32>,
    pub ble_heap_free: Option<u32>,
    pub ble_task_stack_free: Option<u32>,
    pub prof: Option<Vec<u32>>,
    pub prof_nam: Option<u32>,
}

/// The editor on one connected pedal.
pub struct Editor<'m> {
    midi: &'m mut dyn Midi,
    link: Option<Box<dyn Link>>,
    pub info: Option<Info>,
    /// The pedal answered INFO as an alternative firmware (an app on the base), not as Gamut: which product it is.
    pub other: Option<ota::Info>,
    /// STATE frames the pedal pushed while watched, in the order they came.
    pushes: VecDeque<State>,
    /// A request and its retry went unanswered.
    lost: bool,
}

fn frame(cmd: u8, args: &[u8]) -> Vec<u8> {
    let mut m = vec![0xF0, H[0], H[1], H[2], cmd];
    m.extend(args.iter().map(|x| x & 0x7F));
    m.push(0xF7);
    m
}

impl<'m> Editor<'m> {
    pub fn new(midi: &'m mut dyn Midi) -> Editor<'m> {
        Editor {
            midi,
            link: None,
            info: None,
            other: None,
            pushes: VecDeque::new(),
            lost: false,
        }
    }

    fn nblk(&self) -> usize {
        self.info.as_ref().map_or(12, |i| i.nblk)
    }

    fn npar(&self) -> usize {
        self.info.as_ref().map_or(5, |i| i.npar)
    }

    /// The pedal stopped answering, or its port went from the system's list.
    pub fn lost(&self) -> bool {
        self.lost || self.link.as_ref().is_some_and(|l| l.lost())
    }

    /// Takes in one message from the port: the reply being waited for, or a STATE push.
    fn on_message(&mut self, d: &[u8], waiting: Option<u8>) -> Option<Vec<u8>> {
        if d.len() < 6 || d[0] != 0xF0 || d[1..4] != H || d[d.len() - 1] != 0xF7 {
            return None;
        }
        let (cmd, args) = (d[4], &d[5..d.len() - 1]);
        if waiting == Some(cmd) {
            return Some(args.to_vec());
        }
        if cmd == cmd::STATE
            && let Some(st) = self.state_of(args)
        {
            self.pushes.push_back(st);
        }
        None
    }

    fn once(&mut self, cmd: u8, args: &[u8], timeout: u64) -> Result<Vec<u8>> {
        let link = self.link.as_mut().ok_or(Error::Closed)?;
        if !link.send(&frame(cmd, args)) {
            return Err(Error::Closed);
        }
        let end = self.midi.now() + timeout;
        while self.midi.now() < end {
            let wait = end - self.midi.now();
            let Some(d) = self.link.as_mut().ok_or(Error::Closed)?.read(wait) else {
                break;
            };
            if let Some(args) = self.on_message(&d, Some(cmd)) {
                return Ok(args);
            }
        }
        Err(Error::Timeout)
    }

    /// One request at a time; one retry after a timeout, 50 ms later.
    pub fn request(&mut self, cmd: u8, args: &[u8], timeout: u64) -> Result<Vec<u8>> {
        match self.once(cmd, args, timeout) {
            Err(Error::Timeout) => {
                self.listen(50);
                self.once(cmd, args, timeout).inspect_err(|e| {
                    if *e == Error::Timeout {
                        self.lost = true;
                    }
                })
            }
            r => r,
        }
    }

    fn ask(&mut self, cmd: u8, args: &[u8]) -> Result<Vec<u8>> {
        self.request(cmd, args, TIMEOUT)
    }

    /// Waits up to `ms` for what the pedal sends on its own (a STATE push while watched); `pushed` has it.
    pub fn listen(&mut self, ms: u64) {
        let end = self.midi.now() + ms;
        while self.midi.now() < end {
            let Some(link) = self.link.as_mut() else { return };
            let Some(d) = link.read(end - self.midi.now()) else {
                break;
            };
            self.on_message(&d, None);
        }
    }

    pub fn pushed(&mut self) -> Vec<State> {
        self.pushes.drain(..).collect()
    }

    /// The first Gamut port that answers INFO. A pedal that answers with protocol 0 runs an alternative firmware: it is not
    /// connected to, and `other` says which product it is.
    pub fn connect(&mut self) -> Option<Info> {
        let outs = self.midi.outputs();
        self.other = None;
        for input in self.midi.inputs() {
            if !input.connected || !ota::port_name_fits(&input.name) {
                continue;
            }
            let output = outs
                .iter()
                .find(|o| o.name == input.name)
                .or_else(|| (outs.len() == 1).then(|| &outs[0]));
            let Some(output) = output else { continue };
            let Ok(link) = self.midi.open(&input, output) else {
                continue;
            };
            self.link = Some(link);
            self.lost = false;
            if let Ok(args) = self.request(cmd::INFO, &[], 600) {
                if args.first() == Some(&0) {
                    let mut pkt = vec![0xF0, H[0], H[1], H[2], cmd::INFO];
                    pkt.extend(&args);
                    pkt.push(0xF7);
                    self.other = ota::parse_info(&pkt).or(self.other.take());
                }
                if let Ok(info) = parse_info(&args, &input.name)
                    && info.proto >= 1
                {
                    self.info = Some(info.clone());
                    return Some(info);
                }
            }
            self.link = None;
        }
        None
    }

    pub fn close(&mut self) {
        self.link = None;
    }

    /// The log channel's text lines; a timeout when the firmware has none.
    pub fn diag(&mut self) -> Result<Vec<String>> {
        let args = self.request(cmd::DIAG, &[], 600)?;
        let mut r = Reader::new(&args);
        (0..r.b()?).map(|_| r.s()).collect()
    }

    // ---- the catalogue: blocks, types, parameter names and value texts ----

    /// The blocks are asked every time; `cached` (an earlier catalogue of this firmware) is used when they match it, so a
    /// build that changed a block's types under the same version is read again. `progress` gets 0..=1 while the types are read.
    pub fn catalog(&mut self, cached: Option<&Catalog>, progress: &mut dyn FnMut(f64)) -> Result<Catalog> {
        let nblk = self.nblk();
        let mut blocks = vec![];
        let mut counts = vec![];
        for b in 0..nblk {
            let args = self.ask(cmd::CAT_BLOCK, &[b as u8])?;
            let mut r = Reader::new(&args);
            r.b()?;
            let (label, name, ntypes) = (r.s()?, r.s()?, r.b()? as usize);
            let c = r.b21()?;
            let channel = |v: u32, max: u32| format!("{:02x}", (v * 255 / max) as u8);
            let color = format!(
                "#{}{}{}",
                channel((c >> 11) & 31, 31),
                channel((c >> 5) & 63, 63),
                channel(c & 31, 31)
            );
            blocks.push(Block {
                label,
                name,
                color,
                types: vec![],
            });
            counts.push(ntypes);
        }
        if let Some(c) = cached
            && c.blocks.len() == blocks.len()
            && c.blocks
                .iter()
                .zip(blocks.iter().zip(&counts))
                .all(|(x, (b, n))| x.label == b.label && x.types.len() == *n)
        {
            let mut cat = c.clone();
            self.refresh_texts(&mut cat)?;
            return Ok(cat);
        }
        let total: usize = counts.iter().sum();
        let mut done = 0;
        for b in 0..blocks.len() {
            for t in 0..counts[b] {
                let args = self.ask(cmd::CAT_TYPE, &[b as u8, t as u8])?;
                let mut r = Reader::new(&args);
                r.b()?;
                r.b()?;
                let (name, np, mask) = (r.s()?, r.b()? as usize, r.b()?);
                let mut params = vec![];
                for _ in 0..np {
                    params.push(Param {
                        name: r.s()?,
                        texts: None,
                    });
                }
                for (k, p) in params.iter_mut().enumerate() {
                    if mask >> k & 1 == 1 {
                        p.texts = Some(self.texts(b, t, k)?);
                    }
                }
                blocks[b].types.push(Type { name, params });
                done += 1;
                progress(done as f64 / total as f64);
            }
        }
        let mut cat = Catalog { blocks };
        self.refresh_texts(&mut cat)?;
        Ok(cat)
    }

    fn texts(&mut self, b: usize, t: usize, k: usize) -> Result<Vec<String>> {
        let args = self.ask(cmd::TEXTS, &[b as u8, t as u8, k as u8])?;
        let mut r = Reader::new(&args);
        for _ in 0..3 {
            r.b()?;
        }
        (0..=100).map(|_| r.s()).collect()
    }

    /// The NAM type's MODEL texts name the user models and the USER IR type's IR texts name the slots. Both change, so they
    /// are asked again whenever a catalogue is made or taken from a cache.
    fn refresh_texts(&mut self, cat: &mut Catalog) -> Result<()> {
        let (nam, ir) = (self.has_nam(), self.has_ir());
        for (wanted, label, kind) in [(nam, "AMP", "NAM"), (ir, "CAB", "USER IR")] {
            if !wanted {
                continue;
            }
            let Some(b) = cat.blocks.iter().position(|x| x.label == label) else {
                continue;
            };
            let Some(t) = cat.blocks[b].types.iter().position(|x| x.name == kind) else {
                continue;
            };
            let texts = self.texts(b, t, 0)?;
            if let Some(p) = cat.blocks[b].types[t].params.first_mut() {
                p.texts = Some(texts);
            }
        }
        Ok(())
    }

    // ---- the current sound ----

    fn state_of(&self, args: &[u8]) -> Option<State> {
        let info = self.info.as_ref()?;
        let mut r = Reader::new(args);
        let (slot, flags, focus) = (r.b().ok()?, r.b().ok()?, r.b().ok()?);
        let preset = decode_preset(r.bytes(P_SIZE).ok()?, info.nblk, info.npar);
        Some(State {
            slot,
            dirty: flags & 1 != 0,
            saved: flags & 2 != 0,
            focus,
            preset,
        })
    }

    pub fn state(&mut self) -> Result<State> {
        let args = self.ask(cmd::STATE, &[])?;
        self.state_of(&args).ok_or(Error::Short)
    }

    pub fn set(&mut self, block: u8, what: u8, k: u8, v: u8) -> Result<u8> {
        let r = self.ask(cmd::SET, &[block, what, k, v])?;
        r.get(3).copied().ok_or(Error::Short)
    }

    pub fn set_param(&mut self, block: u8, k: u8, v: u8) -> Result<u8> {
        self.set(block, 0, k, v)
    }

    pub fn set_on(&mut self, block: u8, on: bool) -> Result<u8> {
        self.set(block, 1, 0, u8::from(on))
    }

    pub fn set_type(&mut self, block: u8, t: u8) -> Result<u8> {
        self.set(block, 2, 0, t)
    }

    /// 0 when the pedal took the order, 1 when it is not a permutation.
    pub fn order(&mut self, order: &[u8]) -> Result<u8> {
        self.ask(cmd::ORDER, order)?.first().copied().ok_or(Error::Short)
    }

    pub fn name(&mut self, s: &str) -> Result<String> {
        let max = self.info.as_ref().map_or(13, |i| i.name_max);
        let mut args: Vec<u8> = clean_name(s, max).bytes().collect();
        args.push(0);
        let r = self.ask(cmd::NAME, &args)?;
        Reader::new(&r).s()
    }

    /// 0 when the pedal took the sound, 1 when it refused it.
    pub fn put(&mut self, q: &Preset) -> Result<u8> {
        let args = encode_preset(q, self.nblk(), self.npar());
        self.ask(cmd::PUT, &args)?.first().copied().ok_or(Error::Short)
    }

    pub fn select(&mut self, slot: u8) -> Result<u8> {
        self.ask(cmd::SELECT, &[slot])?.get(1).copied().ok_or(Error::Short)
    }

    pub fn focus(&mut self, block: u8) -> Result<()> {
        self.ask(cmd::FOCUS, &[block]).map(drop)
    }

    // ---- the slots ----

    pub fn list(&mut self) -> Result<Vec<Slot>> {
        let nslot = self.info.as_ref().map_or(52, |i| i.nslot);
        let mut out = vec![];
        for s in (0..nslot).step_by(26) {
            let args = self.ask(cmd::LIST, &[s as u8, 26.min(nslot - s) as u8])?;
            let mut r = Reader::new(&args);
            r.b()?;
            for i in 0..r.b()? as usize {
                out.push(Slot {
                    slot: s + i,
                    saved: r.b()? != 0,
                    name: r.s()?,
                });
            }
        }
        Ok(out)
    }

    pub fn slot_get(&mut self, slot: u8) -> Result<(bool, Preset)> {
        let args = self.ask(cmd::SLOT_GET, &[slot])?;
        let mut r = Reader::new(&args);
        r.b()?;
        let saved = r.b()? != 0;
        Ok((saved, decode_preset(r.bytes(P_SIZE)?, self.nblk(), self.npar())))
    }

    /// `q` None: back to the factory preset. `commit`: write the flash now.
    pub fn slot_put(&mut self, slot: u8, q: Option<&Preset>, commit: bool) -> Result<u8> {
        let mut args = vec![slot, u8::from(q.is_some()) | u8::from(commit) << 1];
        if let Some(q) = q {
            args.extend(encode_preset(q, self.nblk(), self.npar()));
        }
        let r = self.request(cmd::SLOT_PUT, &args, if commit { 4000 } else { TIMEOUT })?;
        r.get(1).copied().ok_or(Error::Short)
    }

    pub fn commit(&mut self) -> Result<u8> {
        self.request(cmd::COMMIT, &[], 4000)?
            .first()
            .copied()
            .ok_or(Error::Short)
    }

    pub fn save(&mut self, slot: u8) -> Result<u8> {
        self.request(cmd::SAVE, &[slot], 4000)?
            .get(1)
            .copied()
            .ok_or(Error::Short)
    }

    pub fn watch(&mut self, on: bool) -> Result<u8> {
        self.ask(cmd::WATCH, &[u8::from(on)])?
            .first()
            .copied()
            .ok_or(Error::Short)
    }

    pub fn ping(&mut self) -> Result<Ping> {
        let r = self.ask(cmd::PING, &[])?;
        let at = |i: usize| u32::from(r[i]);
        let at2 = |i: usize| at(i) | at(i + 1) << 7;
        let mut p = Ping {
            load: *r.first().ok_or(Error::Short)?,
            bypass: r.get(1).is_some_and(|f| f & 1 != 0),
            c1: r.get(1).is_some_and(|f| f & 2 != 0),
            ..Ping::default()
        };
        if r.len() >= 8 {
            (p.peak, p.peak_all) = (Some(r[2]), Some(r[3]));
            (p.xrun, p.clip) = (Some(at2(4)), Some(at2(6)));
        }
        if r.len() >= 12 {
            (p.stack_free, p.irq_stack_free) = (Some(at2(8) * 4), Some(at2(10) * 4));
        }
        // v40.2: then a count and that many 2-byte figures (the DSP profile): the stack figures end before it
        let base = [12usize, 16]
            .into_iter()
            .find(|b| r.len() > *b && r.len() == b + 1 + 2 * usize::from(r[*b]));
        if base.unwrap_or(r.len()) >= 16 {
            (p.ble_heap_free, p.ble_task_stack_free) = (Some(at2(12) * 4), Some(at2(14) * 4));
        }
        if let Some(base) = base {
            let f: Vec<u32> = (base + 1..r.len() - 1).step_by(2).map(at2).collect();
            let n = self.nblk();
            p.prof = Some(f.iter().take(n).copied().collect());
            p.prof_nam = f.get(n).copied();
        }
        Ok(p)
    }

    // ---- NAM models (protocol 2) and cabinet IRs (protocol 3) ----

    pub fn has_nam(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.proto >= 2)
    }

    pub fn has_ir(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.proto >= 3)
    }

    /// Protocol 5: IR1 plays the firmware's factory IR while it holds none of the user's.
    pub fn has_factory_ir(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.proto >= 5)
    }

    /// The pedal's sample rate (Hz): an IR is made at it, a NAM model's note is about it.
    pub fn rate(&self) -> u32 {
        self.info.as_ref().map_or(44100, |i| i.rate)
    }

    pub fn nam_list(&mut self) -> Result<NamList> {
        let args = self.ask(cmd::NAM_LIST, &[])?;
        let mut r = Reader::new(&args);
        let (nfact, nuser) = (r.b()? as usize, r.b()? as usize);
        let mut models = vec![];
        for index in 0..nfact + nuser {
            models.push(NamModel {
                index,
                user: index >= nfact,
                slot: index as i64 - nfact as i64,
                used: r.b()? != 0,
                name: r.s()?,
            });
        }
        Ok(NamList { nfact, nuser, models })
    }

    /// A packed model (`nam::pack_model`) into user slot `slot`: pieces, then the flash write. 0 ok, 1 invalid, 2 flash.
    pub fn nam_upload(&mut self, slot: u8, bytes: &[u8], progress: &mut dyn FnMut(f64)) -> Result<u8> {
        if bytes.len() != nam::SLOT_BYTES {
            return Err(Error::Refused("model: wrong size".into()));
        }
        self.upload(
            bytes,
            NAM_CHUNK,
            (cmd::NAM_WRITE, cmd::NAM_COMMIT),
            slot,
            "model",
            progress,
        )
    }

    pub fn nam_erase(&mut self, slot: u8) -> Result<u8> {
        self.request(cmd::NAM_ERASE, &[slot], 6000)?
            .get(1)
            .copied()
            .ok_or(Error::Short)
    }

    pub fn ir_list(&mut self) -> Result<Vec<IrSlot>> {
        let args = self.ask(cmd::IR_LIST, &[])?;
        let mut r = Reader::new(&args);
        (0..r.b()? as usize)
            .map(|slot| {
                let st = r.b()?;
                Ok(IrSlot {
                    slot,
                    used: st != 0,
                    factory: st == 2,
                    name: r.s()?,
                })
            })
            .collect()
    }

    /// A packed IR (`ir::pack_ir`) into slot `slot`: pieces, then the flash write. 0 ok, 1 invalid, 2 flash.
    pub fn ir_upload(&mut self, slot: u8, bytes: &[u8], progress: &mut dyn FnMut(f64)) -> Result<u8> {
        if bytes.len() != ir::IR_BYTES {
            return Err(Error::Refused("IR: wrong size".into()));
        }
        self.upload(
            bytes,
            ir::IR_CHUNK,
            (cmd::IR_WRITE, cmd::IR_COMMIT),
            slot,
            "IR",
            progress,
        )
    }

    pub fn ir_erase(&mut self, slot: u8) -> Result<u8> {
        self.request(cmd::IR_ERASE, &[slot], 6000)?
            .get(1)
            .copied()
            .ok_or(Error::Short)
    }

    fn upload(
        &mut self,
        bytes: &[u8],
        chunk: usize,
        (write, commit): (u8, u8),
        slot: u8,
        what: &str,
        progress: &mut dyn FnMut(f64),
    ) -> Result<u8> {
        let n = bytes.len().div_ceil(chunk);
        for i in 0..n {
            let piece = &bytes[i * chunk..bytes.len().min((i + 1) * chunk)];
            let mut args = vec![(i & 0x7F) as u8, (i >> 7) as u8];
            args.extend(nam::pack7(piece));
            let r = self.ask(write, &args)?;
            if *r.get(2).ok_or(Error::Short)? != 0 {
                return Err(Error::Refused(format!("{what}: piece {i} refused")));
            }
            progress((i + 1) as f64 / (n + 1) as f64);
        }
        let rc = self
            .request(commit, &[slot], 6000)?
            .get(1)
            .copied()
            .ok_or(Error::Short)?;
        progress(1.0);
        Ok(rc)
    }
}

fn parse_info(args: &[u8], port: &str) -> Result<Info> {
    let mut r = Reader::new(args);
    let (proto, version, identity) = (r.b()?, r.s()?, r.s()?);
    let (nblk, npar, nslot, name_max) = (r.b()? as usize, r.b()? as usize, r.b()? as usize, r.b()? as usize);
    let rate = if proto >= 6 { r.b21()? } else { 44100 };
    Ok(Info {
        proto,
        version,
        identity,
        nblk,
        npar,
        nslot,
        name_max,
        port: port.to_string(),
        rate,
    })
}
