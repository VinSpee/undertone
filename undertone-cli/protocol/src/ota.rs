// SPDX-License-Identifier: GPL-3.0-only
//! The M-UPGRADE update protocol over USB MIDI, as docs/pxota.js speaks it (the page's `Updater`), for the Donner Pocket X
//! and the M-VAVE BlackBox. Step 1: the running firmware reads parts of the package and stages its update loader, then
//! resets into it. Step 2: the loader reads the whole image and writes it. In both steps the pedal sends read requests on
//! the package's logical image and this code answers them.
//!
//! The JavaScript is the specification. Every function here answers what it answers, and a session sends the same
//! messages, reports the same steps and ends the same way as the page did on the recorded transcripts of
//! protocol/tests/fixtures/record_midi.mjs (tests/midi.rs). This crate holds no MIDI code: the ports are the traits
//! `Midi` and `Link`, so the same code runs on a real pedal, on the simulated one and on a recording.
//!
//! One thing the page does not have: nothing is written without a `Go`, the person's yes to the dry run of this package on
//! this pedal ([`Updater::dry_run`], [`Go::new`]).
use std::fmt;

use crate::pkg::{OFFICIAL, moved_head};
use crate::uboot::sha256;

const HS_QUERY: [u8; 10] = [0xF0, 0x00, 0x32, 0x45, 0x00, 0x00, 0x00, 0x40, 0x7F, 0xF7];
const UPGRADE: [u8; 6] = [0xF0, 0x22, 0x24, 0x35, 0x7F, 0xF7];
const UBOOT_KEY: [u8; 6] = [0xF0, 0x22, 0x24, 0x35, 0x7D, 0xF7];
/// The editor protocol's INFO (docs/EDITOR-PROTOCOL.md).
const INFO_QUERY: [u8; 6] = [0xF0, 0x7D, 0x4F, 0x50, 0x01, 0xF7];
const MAXDATA: u64 = 512;

pub const MODELS: [&str; 2] = ["PocketX", "BlackBox"];
/// `product.app` of the primary firmware, Gamut (formerly OpenPocket).
pub const OPENPOCKET: &str = "openpocket";
/// firmware/base/product.h OP_CAP_*, bit 0 first.
pub const APP_CAPS: [&str; 4] = ["stereo", "usb-audio", "midi", "store"];

/// What a pedal answers to the identity query: `Model_NNN`, such as `PocketX_923`, or `ota-OpenPocket_924` in update mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub text: String,
    pub model: String,
    pub version: u64,
}

pub fn is_ota(id: &Identity) -> bool {
    id.model.to_ascii_lowercase().starts_with("ota-")
}

/// The update loader this project ships (`ota-OpenPocket_9NN`).
pub fn our_loader(id: &Identity) -> bool {
    let lower = id.text.to_ascii_lowercase();
    lower
        .strip_prefix("ota-openpocket_9")
        .is_some_and(|rest| rest.len() == 2 && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn is_model(id: &Identity) -> bool {
    MODELS.contains(&id.model.as_str())
}

/// A firmware built on the OpenPocket base (identity `Model_9NN`): Gamut itself, or an alternative firmware. Which one, the
/// firmware says in its INFO reply, never its identity.
pub fn is_openpocket(id: &Identity) -> bool {
    is_model(id) && id.version >= 900
}

pub fn is_official(id: &Identity) -> bool {
    is_model(id) && id.version < 900
}

pub fn is_alt(product: Option<&Info>) -> bool {
    product.is_some_and(|p| p.app != OPENPOCKET)
}

/// The MIDI ports a program may probe: Gamut and its loader, and the names the official firmware's USB device gets (its
/// descriptors say "USB Composite Device", "USB-Midi" and "Jieli Technology"; the system may add its own words).
pub fn port_name_fits(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    // "black.?box", "usb.?midi" and "m-?vave": the second word after at most one character of any kind but a line end
    let gap = |a: &str, b: &str| {
        n.match_indices(a).any(|(at, _)| {
            let rest = &n[at + a.len()..];
            rest.starts_with(b)
                || rest.chars().next().is_some_and(|c| {
                    !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') && rest[c.len_utf8()..].starts_with(b)
                })
        })
    };
    [
        "pocket",
        "blackbox",
        "ota",
        "composite",
        "jieli",
        "sinco",
        "donner",
        "mvave",
        "m-vave",
    ]
    .iter()
    .any(|w| n.contains(w))
        || gap("black", "box")
        || gap("usb", "midi")
}

/// A failure that carries the code the screens translate: notfound, model, stopped, noloader, lost, noreturn, mismatch,
/// badreq, foreign, untested, layout (detail: the pedal's identity), head (detail: the update loader's reason), pkg, and
/// unconfirmed (nothing was asked of the pedal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub code: &'static str,
    pub message: String,
    pub detail: String,
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fail {}

fn fail(code: &'static str, message: impl Into<String>, detail: impl Into<String>) -> Fail {
    Fail {
        code,
        message: message.into(),
        detail: detail.into(),
    }
}

/// The update loader read the pedal's own flash head, did not know it, and refused (loader/ldr_core.c, 1b): it wrote
/// nothing, erased its update record and restarted the pedal on its own firmware. It says why in the address it reads,
/// 0xF1000000 + the reason.
fn head_why(why: u32) -> String {
    match why {
        1 => "its flash head could not be read".into(),
        2 => "its flash head is damaged or of a kind it does not know".into(),
        3 => "its app area does not begin at 0x4000".into(),
        4 => "its boot loader runs past 0x4000".into(),
        5 => "its flash head names no app area".into(),
        n => format!("reason {n}"),
    }
}

fn head_refused(why: u32) -> Fail {
    let why = head_why(why);
    fail(
        "head",
        format!(
            "Not installed: the update mode read this pedal's own memory layout and does not know it ({why}). It wrote \
             nothing and restarted the pedal on its own firmware. This installer cannot install on this pedal."
        ),
        why,
    )
}

pub fn pack7(data: &[u8]) -> Vec<u8> {
    let (mut out, mut acc, mut nb) = (Vec::with_capacity(data.len() * 8 / 7 + 1), 0u32, 0u32);
    for &b in data {
        acc |= u32::from(b) << nb;
        nb += 8;
        while nb >= 7 {
            out.push((acc & 0x7F) as u8);
            acc >>= 7;
            nb -= 7;
        }
    }
    if nb > 0 {
        out.push((acc & 0x7F) as u8);
    }
    out
}

pub fn unpack7(s: &[u8]) -> Vec<u8> {
    let (mut out, mut acc, mut nb) = (Vec::with_capacity(s.len() * 7 / 8), 0u32, 0u32);
    for &b in s {
        acc |= u32::from(b & 0x7F) << nb;
        nb += 7;
        while nb >= 8 {
            out.push((acc & 0xFF) as u8);
            acc >>= 8;
            nb -= 8;
        }
    }
    out
}

/// The answer to a read request: the data at `addr`, with its length and a checksum, packed into SysEx.
fn response(addr: u32, data: &[u8], fl: u8) -> Vec<u8> {
    let len = data.len();
    let mut body = vec![
        0x00,
        0x59,
        0x30,
        ((len + 8) & 0xFF) as u8,
        (((len + 8) >> 8) & 0xFF) as u8,
        0,
        fl,
    ];
    body.extend_from_slice(&addr.to_le_bytes());
    body.extend_from_slice(&[(len & 0xFF) as u8, ((len >> 8) & 0xFF) as u8, 0]);
    body.extend_from_slice(data);
    let sum: u32 = body[6..].iter().map(|&b| u32::from(b)).sum();
    body.push(!sum as u8);
    let mut out = vec![0xF0];
    out.extend(pack7(&body));
    out.push(0xF7);
    out
}

/// The device's request to read `len` bytes at `addr` of the package's logical image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Request {
    fl: u8,
    addr: u32,
    len: u64,
}

fn sysex(pkt: &[u8]) -> Option<&[u8]> {
    (pkt.len() >= 2 && pkt[0] == 0xF0 && pkt[pkt.len() - 1] == 0xF7).then(|| &pkt[1..pkt.len() - 1])
}

fn parse_request(pkt: &[u8]) -> Option<Request> {
    let u = unpack7(sysex(pkt)?);
    if u.len() != 15 || u[0] != 0 || u[1] != 0x59 || u[2] != 0x30 {
        return None;
    }
    let sum: u32 = u[6..14].iter().map(|&b| u32::from(b)).sum();
    if !sum as u8 != u[14] {
        return None;
    }
    Some(Request {
        fl: u[6],
        addr: u32::from_le_bytes([u[7], u[8], u[9], u[10]]),
        len: u64::from(u[11]) | u64::from(u[12]) << 8 | u64::from(u[13]) << 16,
    })
}

/// A number of ASCII digits as the JavaScript's `parseInt` reads it; one too large for 64 bits is as large as can be.
fn digits(s: &str) -> u64 {
    s.parse().unwrap_or(u64::MAX)
}

/// The identity a pedal answers, or None when the packet is not one.
pub fn parse_identity(pkt: &[u8]) -> Option<Identity> {
    let d = unpack7(sysex(pkt)?);
    if d.len() != 34 || d[0] != 0 || d[1] != 0x59 || d[2] != 0x11 {
        return None;
    }
    let text: String = d[6..33]
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| char::from(b))
        .collect();
    let (model, number) = text.split_once('_')?;
    (!model.is_empty() && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then(|| Identity {
        model: model.to_string(),
        version: digits(number),
        text: text.clone(),
    })
}

/// The INFO reply of a firmware on the base: which product it is. Gamut answers with its editor protocol (1 and up) and
/// its 12-block layout; an alternative firmware answers with protocol 0, then its id, its name and what it can do
/// (firmware/base/product.h).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub app: String,
    pub name: String,
    pub version: String,
    pub identity: String,
    pub proto: u8,
    pub caps: Vec<&'static str>,
    pub editor: u8,
}

pub fn parse_info(pkt: &[u8]) -> Option<Info> {
    if pkt.len() < 8 || pkt[1..5] != [0x7D, 0x4F, 0x50, 0x01][..] {
        return None;
    }
    let body = sysex(pkt)?;
    let mut at = 4;
    let mut byte = || {
        let b = *body.get(at)?;
        at += 1;
        Some(b)
    };
    let text = |byte: &mut dyn FnMut() -> Option<u8>| {
        let mut t = String::new();
        loop {
            match byte()? {
                0 => return Some(t),
                c => t.push(char::from(c)),
            }
        }
    };
    let proto = byte()?;
    let version = text(&mut byte)?;
    let identity = text(&mut byte)?;
    if proto != 0 {
        return Some(Info {
            app: OPENPOCKET.into(),
            name: "Gamut".into(),
            version,
            identity,
            proto,
            caps: vec![],
            editor: proto,
        });
    }
    let app = text(&mut byte)?;
    let name = text(&mut byte)?;
    let caps = byte()?;
    let editor = byte()?;
    let id_ok = (1..=15).contains(&app.len())
        && app
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !id_ok || app == OPENPOCKET || name.is_empty() {
        return None;
    }
    Some(Info {
        app,
        name,
        version,
        identity,
        proto: 0,
        caps: APP_CAPS
            .iter()
            .enumerate()
            .filter(|(k, _)| caps >> k & 1 == 1)
            .map(|(_, c)| *c)
            .collect(),
        editor,
    })
}

fn pad3(n: u64) -> String {
    format!("{n:03}")
}

/// The newest official firmware this code has been checked with, per model.
fn newest_official(model: &str) -> u64 {
    OFFICIAL
        .iter()
        .filter(|o| o.model == model)
        .filter_map(|o| o.product.split('_').nth(1))
        .map(digits)
        .max()
        .unwrap_or_default()
}

/// The refusal, in words, of a pedal whose official firmware moved its flash head (`pkg::moved_head`), else None.
/// Installing over it would overwrite the end of its boot loader and the pedal would no longer switch on, so no
/// confirmation lifts this refusal. The update loader refuses such a head itself as well (`head_refused`). The words send
/// the person to the install that does work on such a pedal, from a Mac's Terminal through the chip's USB boot state.
pub fn layout_refusal(id: &Identity) -> Option<String> {
    if !is_official(id) || !moved_head(&id.model).is_some_and(|first| id.version >= first) {
        return None;
    }
    Some(format!(
        "This {} runs M-VAVE's official firmware {} ({}). From V22 on, that firmware has a larger boot loader at the \
         start of the pedal's memory, and installing from this page would overwrite its end: the pedal would no longer \
         switch on. This page cannot install on it. Gamut goes on such a pedal from a Mac's Terminal instead, through the \
         chip's USB boot state, with tools/uboot_install.py from the project's source code, which never writes that boot \
         loader: see \"Gamut on a BlackBox with V22 or V23\" in the rescue guide. Its steps have worked once on a real \
         pedal, by hand.",
        id.model,
        pad3(id.version),
        id.text
    ))
}

/// A warning for a pedal that runs an official firmware newer than the newest one this code knows, else None. The USB
/// rescue reads the pedal's flash head and refuses an image for another layout; over MIDI the head cannot be read, so the
/// running firmware stands in for it. This is a precaution, not a block: installing over it needs the person's
/// confirmation, and nothing else changes.
pub fn newer_official_warning(id: &Identity) -> Option<String> {
    if !is_official(id) || layout_refusal(id).is_some() {
        return None;
    }
    let newest = newest_official(&id.model);
    if id.version <= newest {
        return None;
    }
    Some(format!(
        "The pedal runs the official firmware {} ({}), newer than the newest official {} firmware this installer has been \
         checked with ({}). This version check is a precaution: no evidence yet shows that a newer official release is what \
         left pedals unable to start. Installing over it is untested.",
        pad3(id.version),
        id.text,
        id.model,
        pad3(newest)
    ))
}

/// What a pedal runs, in words, from its identity and its product (None: it did not say).
pub fn firmware_name(id: &Identity, product: Option<&Info>) -> String {
    if is_ota(id) {
        return "update mode".into();
    }
    if let Some(p) = product.filter(|_| is_alt(product)) {
        return format!("{} {}, an alternative firmware", p.name, p.version);
    }
    if is_openpocket(id) {
        return match product {
            Some(p) => format!("{} {}", p.name, p.version),
            None => format!("Gamut v{}", id.version - 900),
        };
    }
    format!("the official firmware {}", pad3(id.version))
}

/// A MIDI input or output, as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub name: String,
    /// Tells two ports of one name apart, and a port from the one that replaced it when the pedal restarted.
    pub id: u64,
    pub connected: bool,
}

/// One open MIDI input and output pair with a queue of its SysEx messages.
pub trait Link {
    /// False when the message could not be sent (the pedal is gone).
    fn send(&mut self, bytes: &[u8]) -> bool;
    /// Drops what has arrived and was not read.
    fn drain(&mut self);
    /// The next SysEx message, waiting up to `ms`.
    fn read(&mut self, ms: u64) -> Option<Vec<u8>>;
    /// The input or the output has gone from the system's list.
    fn lost(&self) -> bool;
}

/// The computer's MIDI ports and its clock. Every wait goes through `sleep` and `now`, so the tests run on a fake clock.
pub trait Midi {
    /// The inputs now, in the order the system lists them. The pedal restarts under another port, so ask again each time.
    fn inputs(&mut self) -> Vec<PortInfo>;
    fn outputs(&mut self) -> Vec<PortInfo>;
    /// Opens the input and the output. Err: another program holds one of them (Windows lets one program at a time use a
    /// MIDI port).
    #[allow(clippy::result_unit_err)] // a port is busy or it is not: the caller says which, with the port's name
    fn open(&mut self, input: &PortInfo, output: &PortInfo) -> Result<Box<dyn Link>, ()>;
    /// Milliseconds on the clock.
    fn now(&self) -> u64;
    fn sleep(&mut self, ms: u64);
}

/// Timings (ms) as the hardware needs them; the tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub after_upgrade: u64,
    pub after_step1: u64,
    pub loader_wait: u64,
    pub step1_idle: u64,
    pub step2_idle: u64,
    pub after_write: u64,
    pub back_wait: u64,
    pub per_request: u64,
    pub poll: u64,
    pub rescue_poll: u64,
    pub info: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            after_upgrade: 2000,
            after_step1: 3000,
            loader_wait: 30000,
            step1_idle: 8000,
            step2_idle: 180_000,
            after_write: 3000,
            back_wait: 40000,
            per_request: 10,
            poll: 1000,
            rescue_poll: 100,
            info: 600,
        }
    }
}

/// What an update reports as it goes, as the page's `onStep`. `n` counts the requests answered so far; `at` is where in the
/// image the last one read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Start(String),
    Verify { n: u64, at: u64 },
    Loader,
    Write { n: u64, at: u64 },
    Reboot,
    Done(String),
}

/// A package to write: its logical image, its identity (`PocketX_924`) and, when it is not Gamut, the product it is.
#[derive(Debug, Clone, Copy)]
pub struct Pkg<'a> {
    pub image: &'a [u8],
    pub product: &'a str,
    pub app: Option<&'a str>,
}

/// What `identify` found on the pedal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    pub id: Identity,
    pub name: String,
    pub product: Option<Info>,
}

/// The read-only look at the pedal and the package before an update, as `node tools/op.mjs flash --dry-run` makes it:
/// nothing was sent but the identity and INFO queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DryRun {
    pub pedal: Identified,
    /// The package's identity.
    pub package: String,
    /// The package's model is the pedal's.
    pub model_ok: bool,
    /// An official firmware whose flash head the update loader cannot write behind: never lifted.
    pub refusal: Option<String>,
    /// An official firmware newer than this code knows: lifted by the person's confirmation.
    pub warning: Option<String>,
    accepted: bool,
    image: [u8; 32],
}

impl DryRun {
    /// The update may go on if the person says yes.
    pub fn clear(&self) -> bool {
        self.model_ok && self.refusal.is_none() && (self.warning.is_none() || self.accepted)
    }
}

/// The person's yes to one update. Every function that can write to the pedal takes one, and the only way to have one is
/// `Go::new`, from the dry run of this package on this pedal and the person's answer. It carries the SHA-256 of the image
/// that run checked, and a write of another image is refused before anything is sent.
#[derive(Debug)]
pub struct Go {
    image: [u8; 32],
}

impl Go {
    /// A confirmation when `answer` is "yes" (any case, spaces trimmed) to the question asked after the dry run, and the
    /// dry run found nothing in the way; None for any other answer.
    pub fn new(dry: &DryRun, answer: &str) -> Option<Go> {
        (dry.clear() && answer.trim().eq_ignore_ascii_case("yes")).then_some(Go { image: dry.image })
    }

    /// A confirmation for `image`, for the tests of code that sends it.
    #[cfg(any(test, feature = "sim"))]
    pub fn for_test(image: &[u8]) -> Go {
        Go { image: sha256(image) }
    }

    fn allows(&self, image: &[u8]) -> Result<(), Fail> {
        if sha256(image) == self.image {
            return Ok(());
        }
        Err(fail(
            "unconfirmed",
            "that is not the update the dry run checked. Nothing was sent to the pedal",
            "",
        ))
    }
}

/// How `install` and `resume` end.
#[derive(Default)]
pub struct Options<'a> {
    /// The product the package is (`OPENPOCKET`, or an alternative firmware's id). When given, the pedal must say it runs
    /// that product once it is back: the identity alone is the same for every product on the base.
    pub app: Option<&'a str>,
    /// The person confirmed installing over an official firmware newer than this code knows (`newer_official_warning`).
    pub accept_newer: bool,
    /// `resume` only: another loader (the official one) takes the official package.
    pub official: bool,
}

/// What `rescue_within` reports on the way.
pub enum Event<'a> {
    /// Nothing answered yet; this many milliseconds are left.
    Wait(u64),
    /// An attempt that stopped before the first transfer finished, or lost the pedal; it tries again.
    Retry(&'a Fail),
}

struct Served {
    served: u64,
    finished: bool,
    lost: bool,
    refused: Option<u32>,
}

struct Dev {
    link: Box<dyn Link>,
    id: Identity,
}

pub struct Updater<'m> {
    midi: &'m mut dyn Midi,
    t: Timing,
    /// Pedal-like MIDI ports that would not open: another program holds them.
    busy: Vec<String>,
}

fn product_number(product: &str) -> Option<u64> {
    let d: String = product
        .split('_')
        .nth(1)?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!d.is_empty()).then(|| digits(&d))
}

impl<'m> Updater<'m> {
    pub fn new(midi: &'m mut dyn Midi, timing: Timing) -> Updater<'m> {
        Updater {
            midi,
            t: timing,
            busy: vec![],
        }
    }

    fn handshake(&mut self, link: &mut dyn Link, tries: u32) -> Option<Identity> {
        link.drain();
        for _ in 0..tries {
            if !link.send(&HS_QUERY) {
                return None;
            }
            let end = self.midi.now() + 1000;
            while self.midi.now() < end {
                let Some(p) = link.read(end - self.midi.now()) else {
                    break;
                };
                if let Some(id) = parse_identity(&p) {
                    return Some(id);
                }
            }
        }
        None
    }

    /// Which product the firmware on this link is: `parse_info`'s result, or None when it does not answer (the official
    /// firmware, a Gamut before v32, a loader).
    fn query_product(&mut self, link: &mut dyn Link, ms: u64) -> Option<Info> {
        for _ in 0..2 {
            link.drain();
            if !link.send(&INFO_QUERY) {
                return None;
            }
            let end = self.midi.now() + ms;
            while self.midi.now() < end {
                let Some(p) = link.read(end - self.midi.now()) else {
                    break;
                };
                if let Some(info) = parse_info(&p) {
                    return Some(info);
                }
            }
        }
        None
    }

    /// The first in/out pair (same port name) that answers the handshake and passes `filter`.
    fn find(&mut self, filter: &dyn Fn(&Identity) -> bool) -> Option<(Dev, String)> {
        let outs = self.midi.outputs();
        for input in self.midi.inputs() {
            if !input.connected || !port_name_fits(&input.name) {
                continue;
            }
            let output = outs
                .iter()
                .find(|o| o.name == input.name)
                .or_else(|| (outs.len() == 1).then(|| &outs[0]));
            let Some(output) = output else {
                continue;
            };
            let Ok(mut link) = self.midi.open(&input, output) else {
                if !self.busy.contains(&input.name) {
                    self.busy.push(input.name.clone());
                }
                continue;
            };
            self.busy.retain(|n| *n != input.name);
            if let Some(id) = self.handshake(link.as_mut(), 2)
                && filter(&id)
            {
                return Some((Dev { link, id }, input.name));
            }
        }
        None
    }

    /// What is connected, for the status line: the identity, the port and the product (which firmware on the base it is,
    /// None when it does not say), or None when nothing answered. `ask_product: false` skips that question, for a caller
    /// that must act the moment a pedal answers.
    pub fn identify(&mut self, ask_product: bool) -> Option<Identified> {
        let (mut dev, name) = self.find(&|id| is_model(id) || is_ota(id))?;
        let product = if ask_product && is_openpocket(&dev.id) {
            let ms = self.t.info;
            self.query_product(dev.link.as_mut(), ms)
        } else {
            None
        };
        Some(Identified {
            id: dev.id,
            name,
            product,
        })
    }

    /// The ports the system lists, and any that would not open, for a message about a pedal that was not found.
    pub fn seen(&mut self) -> String {
        let names: Vec<String> = self
            .midi
            .inputs()
            .into_iter()
            .filter(|p| p.connected)
            .map(|p| if p.name.is_empty() { "?".into() } else { p.name })
            .collect();
        let busy: Vec<&String> = self.busy.iter().filter(|n| names.contains(n)).collect();
        let mut s = if names.is_empty() {
            " (MIDI: -)".to_string()
        } else {
            format!(" (MIDI: {})", names.join(", "))
        };
        if !busy.is_empty() {
            let busy: Vec<&str> = busy.iter().map(|n| n.as_str()).collect();
            s += &format!(
                " (in use by another program: {}; close it, then try again)",
                busy.join(", ")
            );
        }
        s
    }

    fn wait_for(&mut self, filter: &dyn Fn(&Identity) -> bool, ms: u64) -> Option<Dev> {
        let end = self.midi.now() + ms;
        while self.midi.now() < end {
            if let Some((dev, _)) = self.find(filter) {
                return Some(dev);
            }
            let poll = self.t.poll;
            self.midi.sleep(poll);
        }
        None
    }

    /// Answers read requests until the device asks for `finish_addr` ("success"); stops when the port goes (lost).
    fn serve(
        &mut self,
        link: &mut dyn Link,
        image: &[u8],
        finish_addr: u32,
        idle_ms: u64,
        on_progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Served, Fail> {
        let end = |served, finished, lost, refused| Served {
            served,
            finished,
            lost,
            refused,
        };
        let (mut served, mut last) = (0, self.midi.now());
        loop {
            let Some(pkt) = link.read(1000) else {
                if link.lost() {
                    return Ok(end(served, false, true, None));
                }
                if self.midi.now() - last > idle_ms {
                    return Ok(end(served, false, false, None));
                }
                continue;
            };
            let Some(r) = parse_request(&pkt) else {
                continue;
            };
            last = self.midi.now();
            if r.addr == 0xE000_0000 || r.addr == 0xF000_0000 {
                link.send(&response(r.addr, b"success\0", 0));
                if r.addr == finish_addr {
                    return Ok(end(served, true, false, None));
                }
                continue;
            }
            if r.addr >> 24 == 0xF1 {
                // the update loader refused the pedal's flash head: nothing written
                link.send(&response(r.addr, b"refused\0", 0));
                return Ok(end(served, false, false, Some(r.addr & 0xFF_FFFF)));
            }
            let addr = u64::from(r.addr);
            if r.len > MAXDATA || addr + r.len > image.len() as u64 {
                return Err(fail("badreq", format!("bad request {addr:x}+{}", r.len), ""));
            }
            if self.t.per_request != 0 {
                let ms = self.t.per_request;
                self.midi.sleep(ms);
            }
            let data = &image[addr as usize..(addr + r.len) as usize];
            if !link.send(&response(r.addr, data, r.fl)) {
                return Ok(end(served, false, true, None));
            }
            served += 1;
            on_progress(served, addr);
        }
    }

    /// The checks of an update that come before the first byte that changes anything.
    fn checks(id: &Identity, product: &str, accept_newer: bool) -> Result<(), Fail> {
        let ours = product_number(product).is_some_and(|n| n >= 900);
        if let Some(no) = layout_refusal(id).filter(|_| ours) {
            return Err(fail(
                "layout",
                format!("Not installed: {no} Nothing was sent to the pedal."),
                id.text.clone(),
            ));
        }
        if let Some(why) = newer_official_warning(id).filter(|_| ours && !accept_newer) {
            return Err(fail(
                "untested",
                format!("{why} Nothing was sent; confirm to install anyway."),
                id.text.clone(),
            ));
        }
        Ok(())
    }

    /// The look at the pedal and the package that comes first: what the pedal is, whether the package is for it, and
    /// whether anything in the way is the person's to lift. It sends only the identity and INFO queries. The person's
    /// yes to it is a `Go`.
    pub fn dry_run(&mut self, image: &[u8], product: &str, accept_newer: bool) -> Result<DryRun, Fail> {
        let Some(pedal) = self.identify(true) else {
            return Err(fail("notfound", "pedal not found", self.seen()));
        };
        let ours = product_number(product).is_some_and(|n| n >= 900);
        Ok(DryRun {
            model_ok: pedal.id.model == product.split('_').next().unwrap_or_default(),
            refusal: layout_refusal(&pedal.id).filter(|_| ours),
            warning: newer_official_warning(&pedal.id).filter(|_| ours),
            package: product.to_string(),
            accepted: accept_newer,
            image: sha256(image),
            pedal,
        })
    }

    /// The full update: the running firmware (official or Gamut) -> its staged loader -> the new firmware. `product` is the
    /// package identity ("PocketX_924", or the official "PocketX_016" for the way back).
    pub fn install(
        &mut self,
        image: &[u8],
        product: &str,
        step: &mut dyn FnMut(Step),
        opts: &Options,
        go: &Go,
    ) -> Result<String, Fail> {
        go.allows(image)?;
        let model = product.split('_').next().unwrap_or_default();
        let Some((dev, _)) = self.find(&|id| is_model(id)) else {
            return Err(fail("notfound", "pedal not found", self.seen()));
        };
        if dev.id.model != model {
            return Err(fail(
                "model",
                format!("the pedal is a {}, the package is {product}", dev.id.text),
                dev.id.text,
            ));
        }
        self.install_on(dev, image, product, step, opts.app, opts.accept_newer, go)
    }

    /// A pedal that restarts every few seconds. The first pedal that answers gets the package of its model at once
    /// (`pick(model)`, already fetched): the upgrade command stops its sound processing. None: no pedal answered.
    pub fn rescue<'p>(
        &mut self,
        pick: &mut dyn FnMut(&str) -> Option<Pkg<'p>>,
        step: &mut dyn FnMut(Step),
        accept_newer: bool,
        go: &Go,
    ) -> Result<Option<String>, Fail> {
        let Some((dev, _)) = self.find(&|id| is_model(id)) else {
            return Ok(None);
        };
        let Some(pkg) = pick(&dev.id.model) else {
            let model = dev.id.model.clone();
            return Err(fail("pkg", model.clone(), model));
        };
        self.install_on(dev, pkg.image, pkg.product, step, pkg.app, accept_newer, go)
            .map(Some)
    }

    /// `rescue` for a program with no button to press again: again and again until a pedal is installed or `timeout_ms`
    /// has passed. The time bounds the waiting only; an install that has started is never cut short. A pedal that vanished
    /// before the first transfer finished has had nothing written (stopped, lost): wait for it again. The update loader
    /// that a lost attempt left behind is resumed with the package of the pedal that was picked, else with `loader`: a
    /// loader does not report its model, so the caller names the package. Returns the version the pedal reports, or None
    /// when no pedal answered in time.
    #[allow(clippy::too_many_arguments)] // the arguments are the JavaScript's, one for one
    pub fn rescue_within<'p>(
        &mut self,
        pick: &mut dyn FnMut(&str) -> Option<Pkg<'p>>,
        step: &mut dyn FnMut(Step),
        timeout_ms: u64,
        accept_newer: bool,
        loader: Option<Pkg<'p>>,
        on_event: &mut dyn FnMut(Event),
        go: &Go,
    ) -> Result<Option<String>, Fail> {
        let end = self.midi.now() + timeout_ms;
        let mut picked: Option<Pkg<'p>> = None;
        loop {
            let attempt: Result<Option<String>, Fail> = (|| {
                let mut remember = |model: &str| {
                    picked = pick(model);
                    picked
                };
                if let Some(done) = self.rescue(&mut remember, step, accept_newer, go)? {
                    return Ok(Some(done));
                }
                if let Some(half) = picked.or(loader) {
                    let opts = Options {
                        app: half.app,
                        ..Options::default()
                    };
                    if self.resume(half.image, half.product, step, &opts, go)? {
                        return Ok(Some(half.product.to_string()));
                    }
                }
                Ok(None)
            })();
            match attempt {
                Ok(Some(done)) => return Ok(Some(done)),
                Ok(None) => {}
                Err(e) if ["stopped", "lost", "noloader"].contains(&e.code) => on_event(Event::Retry(&e)),
                Err(e) => return Err(e),
            }
            let now = self.midi.now();
            if end <= now {
                return Ok(None);
            }
            let left = end - now;
            on_event(Event::Wait(left));
            let ms = self.t.rescue_poll.min(left);
            self.midi.sleep(ms);
        }
    }

    /// Every check comes before the first byte that changes anything: the upgrade command is the point of no return.
    #[allow(clippy::too_many_arguments)]
    fn install_on(
        &mut self,
        mut dev: Dev,
        image: &[u8],
        product: &str,
        step: &mut dyn FnMut(Step),
        app: Option<&str>,
        accept_newer: bool,
        go: &Go,
    ) -> Result<String, Fail> {
        go.allows(image)?;
        Self::checks(&dev.id, product, accept_newer)?;
        step(Step::Start(dev.id.text.clone()));
        dev.link.send(&UPGRADE);
        let ms = self.t.after_upgrade;
        self.midi.sleep(ms);
        let idle = self.t.step1_idle;
        let s1 = self.serve(dev.link.as_mut(), image, 0xE000_0000, idle, &mut |n, at| {
            step(Step::Verify { n, at })
        })?;
        drop(dev);
        if !s1.finished {
            let what = if s1.lost { "was disconnected" } else { "stopped" };
            return Err(fail(
                if s1.lost { "lost" } else { "stopped" },
                format!("the pedal {what} after {} requests: nothing was written", s1.served),
                "",
            ));
        }
        step(Step::Loader);
        let ms = self.t.after_step1;
        self.midi.sleep(ms);
        let wait = self.t.loader_wait;
        let Some(ota) = self.wait_for(&is_ota, wait) else {
            return Err(fail("noloader", "the update loader did not appear", ""));
        };
        let s2 = self.write(ota, image, step, go)?;
        // Reason 0 is no reason: the JavaScript tells a refusal by a number that is not 0, and so does this.
        if let Some(why) = s2.refused.filter(|&why| why != 0) {
            return Err(head_refused(why));
        }
        if !s2.finished {
            let what = if s2.lost { "was disconnected" } else { "stopped" };
            return Err(fail(
                if s2.lost { "lost" } else { "stopped" },
                format!("the loader {what} after {} requests", s2.served),
                "",
            ));
        }
        self.come_back(product, step, app)
    }

    fn write(&mut self, mut ota: Dev, image: &[u8], step: &mut dyn FnMut(Step), go: &Go) -> Result<Served, Fail> {
        go.allows(image)?;
        ota.link.send(&UPGRADE);
        let ms = self.t.after_upgrade;
        self.midi.sleep(ms);
        let idle = self.t.step2_idle;
        self.serve(ota.link.as_mut(), image, 0xF000_0000, idle, &mut |n, at| {
            step(Step::Write { n, at })
        })
    }

    fn come_back(&mut self, product: &str, step: &mut dyn FnMut(Step), app: Option<&str>) -> Result<String, Fail> {
        step(Step::Reboot);
        let ms = self.t.after_write;
        self.midi.sleep(ms);
        let wait = self.t.back_wait;
        let Some(mut back) = self.wait_for(&is_model, wait) else {
            return Err(fail(
                "noreturn",
                "the update was written and checked, but the pedal did not come back: switching it off and on is safe now",
                "",
            ));
        };
        let app = app.filter(|a| !a.is_empty());
        let runs = if app.is_some() && back.id.text == product {
            let ms = self.t.info;
            self.query_product(back.link.as_mut(), ms)
        } else {
            None
        };
        let text = back.id.text.clone();
        drop(back);
        if text != product {
            return Err(fail("mismatch", format!("written, but the pedal reports {text}"), text));
        }
        // a Gamut too old to say (before v32) is taken at its identity; an alternative firmware always says
        if let Some(app) = app
            && runs.as_ref().map_or(app != OPENPOCKET, |r| r.app != app)
        {
            let says = runs.map_or_else(
                || "a firmware that does not say which it is".to_string(),
                |r| format!("{} {}", r.name, r.version),
            );
            return Err(fail("mismatch", format!("written, but the pedal runs {says}"), says));
        }
        step(Step::Done(text.clone()));
        Ok(text)
    }

    /// The pedal is already in update mode (a loader): finish writing `image`. Our loader takes any Gamut package; another
    /// loader (the official one) only the official package (`opts.official`). False: no pedal was in update mode.
    pub fn resume(
        &mut self,
        image: &[u8],
        product: &str,
        step: &mut dyn FnMut(Step),
        opts: &Options,
        go: &Go,
    ) -> Result<bool, Fail> {
        go.allows(image)?;
        let Some((ota, _)) = self.find(&is_ota) else {
            return Ok(false);
        };
        if !our_loader(&ota.id) && !opts.official {
            let text = ota.id.text.clone();
            return Err(fail(
                "foreign",
                format!("the pedal is in the update mode of another firmware ({text})"),
                text,
            ));
        }
        let s = self.write(ota, image, step, go)?;
        if let Some(why) = s.refused.filter(|&why| why != 0) {
            return Err(head_refused(why));
        }
        if !s.finished {
            return Err(fail(
                if s.lost { "lost" } else { "stopped" },
                format!("the loader stopped after {} requests", s.served),
                "",
            ));
        }
        self.come_back(product, step, opts.app)?;
        Ok(true)
    }

    /// Enters the chip's USB boot state (UBOOT) by the soft key that Gamut's firmware, and the firmware built on its base,
    /// answer to.
    pub fn uboot(&mut self) -> Result<(), Fail> {
        let Some((mut dev, _)) = self.find(&is_openpocket) else {
            return Err(fail("notfound", "pedal not found", self.seen()));
        };
        if !dev.link.send(&UBOOT_KEY) {
            return Err(fail("lost", "could not send the recovery key", ""));
        }
        Ok(())
    }
}

/// What a connected pedal is, for the status line of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Gamut, or another firmware built on its base.
    Gamut,
    Official,
    /// The update loader: an update that stopped halfway.
    UpdateLoader,
}

impl Identified {
    pub fn mode(&self) -> Option<Mode> {
        if is_ota(&self.id) {
            Some(Mode::UpdateLoader)
        } else if is_openpocket(&self.id) {
            Some(Mode::Gamut)
        } else if is_official(&self.id) {
            Some(Mode::Official)
        } else {
            None
        }
    }

    /// What the pedal runs, in words.
    pub fn firmware(&self) -> String {
        firmware_name(&self.id, self.product.as_ref())
    }
}
