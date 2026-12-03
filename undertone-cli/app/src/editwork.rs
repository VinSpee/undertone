// SPDX-License-Identifier: GPL-3.0-only
//! The editor's side of the pedal: one thread that holds the MIDI ports, does what the window asks one request at a time,
//! and tells the window what the pedal now holds. The window never touches the pedal. The thread runs as the person (MIDI
//! needs no password), and a change that replaces what the pedal keeps happens only after the window sent the person's "yes"
//! to that very change (`undertone_editor::session::Replace`).
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use undertone_editor::editor::{Catalog, Info, IrSlot, NamList, Slot, State};
use undertone_editor::session::{Closed, Replace, Session, Write};
use undertone_editor::{ir, nam};
use undertone_protocol::ota::Midi;

/// The clip every model is measured on (docs/nam_di.wav, 44.1 kHz), so that each is stored at the same loudness.
const DI: &[u8] = include_bytes!("../../../docs/nam_di.wav");
/// The biggest file the editor reads: a model is about 1 MB of JSON, a cabinet response a few MB of audio.
const MAX_FILE: u64 = 64 << 20;

/// What the window shows of the pedal.
#[derive(Clone, Debug)]
pub struct View {
    pub info: Info,
    pub cat: Arc<Catalog>,
    pub state: State,
    pub slots: Vec<Slot>,
    pub nam: Option<NamList>,
    pub ir: Option<Vec<IrSlot>>,
}

/// What the window asks for.
#[derive(Debug)]
pub enum Cmd {
    Param(u8, u8, u8),
    On(u8, bool),
    Type(u8, u8),
    Name(String),
    Reorder(Vec<u8>),
    Focus(u8),
    Select(u8),
    /// The window asks what `Write` would replace, and the answer comes as `Update::Asking`.
    Ask(Write),
    /// The person said "yes" to the question of this `Write`.
    Yes(Write),
    /// The person said no, or went elsewhere: nothing waits any more.
    Cancel,
    /// A file: a model, a cabinet response or a preset file. The slot it goes to when it is chosen.
    Import(PathBuf, Option<u8>),
    Close,
}

/// What the window is told.
#[derive(Debug)]
pub enum Update {
    Progress(f64),
    Ready(Box<View>),
    View(Box<View>),
    Notice(String),
    Asking(Write, String),
    Working(Option<(String, f64)>),
    Closed(String),
}

/// The catalogue of the last look, kept for the next one of the same firmware: reading it takes the pedal a few seconds.
static CATALOGS: Mutex<Option<(String, Catalog)>> = Mutex::new(None);

fn view(s: &Session, cat: &Arc<Catalog>) -> Box<View> {
    Box::new(View {
        info: s.info.clone(),
        cat: cat.clone(),
        state: s.state.clone(),
        slots: s.slots.clone(),
        nam: s.nam.clone(),
        ir: s.ir.clone(),
    })
}

fn closed(why: &Closed) -> String {
    match why {
        Closed::NoPedal => {
            "No pedal answered. Plug it in, close other programs that use its MIDI, and look again.".into()
        }
        Closed::Other(name) => format!("This pedal runs {name}, which this editor does not edit."),
        Closed::Failed(e) => format!("The pedal stopped answering while it was read: {e}."),
    }
}

/// Runs until the window closes the editor or the pedal goes. `send` hands the window an update.
pub fn run(rx: &Receiver<Cmd>, send: &mut dyn FnMut(Update), midi: &mut dyn Midi) {
    let cached = CATALOGS.lock().ok().and_then(|c| c.clone());
    let mut progress = |p| send(Update::Progress(p));
    // the catalogue is used only if its firmware is the pedal's: `Session::open` also compares the blocks
    let opened = Session::open(midi, cached.as_ref().map(|(_, c)| c), &mut progress);
    let mut s = match opened {
        Ok(s) => s,
        Err(why) => return send(Update::Closed(closed(&why))),
    };
    if let Ok(mut c) = CATALOGS.lock() {
        *c = Some((format!("{} {}", s.info.identity, s.info.version), s.cat.clone()));
    }
    let mut cat = Arc::new(s.cat.clone());
    send(Update::Ready(view(&s, &cat)));
    let mut pending: Option<(Write, Vec<u8>)> = None;
    let mut checked = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(first) => {
                let mut cmds = vec![first];
                cmds.extend(rx.try_iter());
                for cmd in coalesce(cmds) {
                    if matches!(cmd, Cmd::Close) {
                        return;
                    }
                    do_cmd(&mut s, cmd, &mut pending, send);
                    if s.cat != *cat {
                        cat = Arc::new(s.cat.clone());
                    }
                    send(Update::View(view(&s, &cat)));
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if s.listen(70) {
                    send(Update::View(view(&s, &cat)));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // whether the port is still listed asks the system, so not at every turn
        if checked.elapsed() > Duration::from_secs(1) {
            checked = Instant::now();
            if s.lost() {
                return send(Update::Closed(
                    "Your pedal stopped answering. Plug it in again and look again.".into(),
                ));
            }
        }
    }
}

/// A knob dragged sends a value for each step of the pointer; only the last one for each setting matters.
fn coalesce(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = vec![];
    for c in cmds {
        if let Cmd::Param(b, k, _) = &c
            && let Some(at) = out
                .iter()
                .position(|o| matches!(o, Cmd::Param(ob, ok, _) if ob == b && ok == k))
        {
            out.remove(at);
        }
        out.push(c);
    }
    out
}

fn say(send: &mut dyn FnMut(Update), r: Result<(), impl std::fmt::Display>) {
    if let Err(e) = r {
        send(Update::Notice(format!("{e}")));
    }
}

fn do_cmd(s: &mut Session, cmd: Cmd, pending: &mut Option<(Write, Vec<u8>)>, send: &mut dyn FnMut(Update)) {
    match cmd {
        Cmd::Param(b, k, v) => say(send, s.set_param(b, k, v)),
        Cmd::On(b, on) => say(send, s.set_on(b, on)),
        Cmd::Type(b, t) => say(send, s.set_type(b, t)),
        Cmd::Name(n) => say(send, s.rename(&n)),
        Cmd::Reorder(o) => say(send, s.reorder(&o)),
        Cmd::Focus(b) => say(send, s.focus(b)),
        Cmd::Select(n) => say(send, s.select(n)),
        Cmd::Ask(w) => {
            *pending = Some((w, vec![]));
            send(Update::Asking(w, s.question(w)));
        }
        Cmd::Cancel => *pending = None,
        Cmd::Import(path, slot) => import(s, &path, slot, pending, send),
        Cmd::Yes(w) => yes(s, w, pending, send),
        Cmd::Close => {}
    }
}

/// The "yes" answers the question that was asked last, and nothing else.
fn yes(s: &mut Session, w: Write, pending: &mut Option<(Write, Vec<u8>)>, send: &mut dyn FnMut(Update)) {
    let Some((asked, bytes)) = pending.take() else {
        return send(Update::Notice("That question has gone.".into()));
    };
    let Some(replace) = (asked == w).then(|| Replace::new(w, "yes")).flatten() else {
        return send(Update::Notice("That answer was for another change.".into()));
    };
    let r = match w {
        Write::Save(n) => s.save(n, replace),
        Write::Factory(n) => s.factory(n, replace),
        Write::NamErase(n) => s.nam_erase(n, replace),
        Write::IrErase(n) => s.ir_erase(n, replace),
        Write::NamWrite(n) => {
            let mut p = |p: f64| send(Update::Working(Some(("writing the model".into(), p))));
            s.nam_write(n, &bytes, replace, &mut p)
        }
        Write::IrWrite(n) => {
            let mut p = |p: f64| send(Update::Working(Some(("writing the cabinet".into(), p))));
            s.ir_write(n, &bytes, replace, &mut p)
        }
    };
    send(Update::Working(None));
    match r {
        Ok(()) => send(Update::Notice(done(w))),
        Err(e) => send(Update::Notice(e.to_string())),
    }
}

fn done(w: Write) -> String {
    match w {
        Write::Save(n) => format!("Saved as sound {:02}.", n + 1),
        Write::Factory(n) => format!("Sound {:02} is its factory sound again.", n + 1),
        Write::NamWrite(n) => format!("The model is in slot {}.", n + 1),
        Write::NamErase(n) => format!("Model slot {} is empty.", n + 1),
        Write::IrWrite(n) => format!("The cabinet is in slot {}.", n + 1),
        Write::IrErase(n) => format!("Cabinet slot {} is empty.", n + 1),
    }
}

fn read(path: &PathBuf) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not open that file: {e}."))?;
    if meta.len() > MAX_FILE {
        return Err("That file is too big to be a model, a cabinet response or a preset file.".into());
    }
    std::fs::read(path).map_err(|e| format!("Could not read that file: {e}."))
}

fn import(
    s: &mut Session,
    path: &PathBuf,
    slot: Option<u8>,
    pending: &mut Option<(Write, Vec<u8>)>,
    send: &mut dyn FnMut(Update),
) {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let ext = path
        .extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase());
    if !matches!(ext.as_str(), "nam" | "wav" | "json") {
        return send(Update::Notice(format!(
            "{name}: Undertone reads .nam models, .wav cabinet responses and preset .json files."
        )));
    }
    send(Update::Working(Some((format!("reading {name}"), 0.0))));
    let r = read(path).and_then(|bytes| match ext.as_str() {
        "json" => {
            let text = String::from_utf8(bytes).map_err(|_| format!("{name} is not a preset file."))?;
            s.load_file(&text).map(|warn| (None, warn_words(&name, &warn)))
        }
        "nam" => {
            let text = String::from_utf8(bytes).map_err(|_| format!("{name} is not a .nam file."))?;
            let rate = s.rate();
            let m = nam::parse_nam(&text, &name, rate)?;
            let di = nam::read_di(DI)?;
            let trim = nam::level_trim(&m.weights, &di, rate);
            let bytes = nam::pack_model(&m.name, &m.weights, trim);
            let at = slot
                .or_else(|| first_free(s.nam.as_ref().map(|l| user_used(&l.models))))
                .unwrap_or(0);
            let note = if m.note.is_empty() {
                String::new()
            } else {
                format!(" ({})", m.note)
            };
            Ok((
                Some((Write::NamWrite(at), bytes)),
                format!("{name}: model “{}”{note}.", m.name),
            ))
        }
        _ => {
            let w = ir::parse_wav(&bytes)?;
            let p = ir::prepare_ir(&w, s.rate())?;
            let packed = ir::pack_ir(&ir::ir_name(&name), &p.h, p.rate)?;
            let used =
                s.ir.as_ref()
                    .map(|l| l.iter().map(|c| c.used && !c.factory).collect::<Vec<_>>());
            let at = slot.or_else(|| first_free(used)).unwrap_or(0);
            let note = if p.note.is_empty() {
                String::new()
            } else {
                format!(" ({})", p.note)
            };
            Ok((Some((Write::IrWrite(at), packed)), format!("{name}: cabinet{note}.")))
        }
    });
    send(Update::Working(None));
    match r {
        Err(e) => send(Update::Notice(e)),
        Ok((None, said)) => send(Update::Notice(said)),
        Ok((Some((w, bytes)), said)) => {
            send(Update::Asking(w, format!("{said} {}", s.question(w))));
            *pending = Some((w, bytes));
        }
    }
}

fn user_used(models: &[undertone_editor::editor::NamModel]) -> Vec<bool> {
    models.iter().filter(|m| m.user).map(|m| m.used).collect()
}

fn first_free(used: Option<Vec<bool>>) -> Option<u8> {
    used?.iter().position(|u| !u).map(|i| i as u8)
}

fn warn_words(name: &str, warn: &[String]) -> String {
    if warn.is_empty() {
        format!("{name} is playing on the pedal. Save it to keep it.")
    } else {
        format!(
            "{name} is playing on the pedal; {} change(s) were needed: {}",
            warn.len(),
            warn.join("; ")
        )
    }
}
