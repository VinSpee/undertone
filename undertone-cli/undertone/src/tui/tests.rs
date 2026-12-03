// SPDX-License-Identifier: GPL-3.0-only
//! The guided screens against tools/undertone_screens.py's own (protocol/tests/fixtures/record.py): every screen of
//! the flows composed in each colour depth, theme and size to the same rows, styles and escape codes; the terminal
//! view's colours the same as those codes; and each flow, driven by the same choices against the same simulated pedal,
//! walking through the same screens, progress and outcomes to the same end.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use ratatui::style::{Color, Modifier};
use serde_json::{Value, json};
use undertone_protocol::crc::crc32;
use undertone_protocol::install::{self, Layout, Source};
use undertone_protocol::sim::{Bench, Start, app_area, flash_image, noise, package};
use undertone_protocol::uboot::{FLASH_SIZE, LOADER_SIZE, hex, sha256};
use undertone_protocol::{Bus, Error};

use super::guide::{Guide, Log, View, WorkFn, World};
use super::look::{self, Caps, Depth, Foot, Palette, Screen, Status, Theme};
use super::plain::{PlainView, press};
use super::progress::{Phase, Progress, REFUSED, STOPPED};
use super::term;
use crate::run::Outcome;

fn fixture(name: &str) -> Value {
    let text = match name {
        "frames" => include_str!("../../../protocol/tests/fixtures/frames.json"),
        _ => include_str!("../../../protocol/tests/fixtures/guided.json"),
    };
    serde_json::from_str(text).unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

fn screen_from(v: &Value) -> Screen {
    let status = v["status"].as_array().map(|s| {
        let text = s[1].as_str().unwrap().to_string();
        match s[0].as_str().unwrap() {
            "spin" => Status::Spin(text),
            "ok" => Status::Ok(text),
            _ => Status::Bar(text, s[2].as_f64().unwrap()),
        }
    });
    Screen {
        title: v["title"].as_str().unwrap().into(),
        lines: strings(&v["lines"]),
        choices: v["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c[0].as_str().unwrap().into(), c[1].as_str().unwrap().into()))
            .collect(),
        selected: v["selected"].as_u64().unwrap() as usize,
        pedal: v["pedal"].as_bool().unwrap(),
        status,
        warn: strings(&v["warn"]),
        problem: v["problem"].as_bool().unwrap(),
        finished: v["finished"].as_bool().unwrap(),
        aside: strings(&v["aside"]),
        foot: match v["foot"].as_str().unwrap() {
            "wait" => Foot::Wait,
            "busy" => Foot::Busy,
            _ => Foot::Choose,
        },
    }
}

fn screen_json(s: &Screen) -> Value {
    let status = s.status.as_ref().map(|st| match st {
        Status::Spin(t) => json!(["spin", t, 0.0]),
        Status::Ok(t) => json!(["ok", t, 0.0]),
        Status::Bar(t, f) => json!(["bar", t, f]),
    });
    let foot = match s.foot {
        Foot::Choose => "choose",
        Foot::Wait => "wait",
        Foot::Busy => "busy",
    };
    json!({
        "title": s.title, "lines": s.lines, "choices": s.choices.iter().map(|(k, l)| json!([k, l])).collect::<Vec<_>>(),
        "selected": s.selected, "pedal": s.pedal, "status": status, "warn": s.warn, "problem": s.problem,
        "finished": s.finished,
        "aside": s.aside.iter().map(|a| if a.contains("blackbox-") { "BACKUP".to_string() } else { a.clone() })
            .collect::<Vec<_>>(),
        "foot": foot,
    })
}

fn caps_from(v: &Value) -> Caps {
    Caps {
        depth: match v[0].as_str().unwrap() {
            "truecolor" => Depth::TrueColor,
            "256" => Depth::C256,
            _ => Depth::C16,
        },
        theme: match v[1].as_str() {
            Some("dark") => Some(Theme::Dark),
            Some("light") => Some(Theme::Light),
            _ => None,
        },
        unicode: v[2].as_bool().unwrap(),
        motion: v[3].as_bool().unwrap(),
    }
}

#[test]
fn every_screen_is_composed_as_python_composes_it() {
    for (i, f) in fixture("frames").as_array().unwrap().iter().enumerate() {
        let screen = screen_from(&f["screen"]);
        let caps = caps_from(&f["caps"]);
        let (cols, rows) = (
            f["size"][0].as_u64().unwrap() as u16,
            f["size"][1].as_u64().unwrap() as u16,
        );
        let frame = look::compose(
            &screen,
            &caps,
            cols,
            rows,
            f["tick"].as_f64().unwrap(),
            crate::kit::version(),
        );
        let plain: Vec<String> = look::plain(&frame).split('\n').map(String::from).collect();
        assert_eq!(plain, strings(&f["plain"]), "frame {i}: {}", screen.title);
        let palette = Palette {
            depth: caps.depth,
            theme: caps.theme,
        };
        assert_eq!(
            look::digest(&frame, &palette),
            f["digest"].as_str().unwrap(),
            "frame {i}: {}",
            screen.title
        );
    }
}

/// The SGR codes a ratatui colour stands for, foreground or background.
fn codes(c: Color, ground: bool) -> String {
    let layer = if ground { 48 } else { 38 };
    match c {
        Color::Rgb(r, g, b) => format!("{layer};2;{r};{g};{b}"),
        Color::Indexed(n) => format!("{layer};5;{n}"),
        Color::DarkGray => "90".into(),
        Color::Green => "32".into(),
        Color::Yellow if ground => "43".into(),
        Color::Yellow => "33".into(),
        Color::Black => "30".into(),
        Color::LightGreen if ground => "102".into(),
        other => format!("{other:?}"),
    }
}

#[test]
fn the_terminal_view_gives_each_style_the_palettes_colours() {
    let styles: [&[&str]; 9] = [
        &["soft"],
        &["line"],
        &["lamp"],
        &["lamp", "bold"],
        &["warn"],
        &["warn", "bold"],
        &["on_lamp", "bold"],
        &["on_warn"],
        &["bold"],
    ];
    for depth in [Depth::TrueColor, Depth::C256, Depth::C16] {
        for theme in [Some(Theme::Dark), Some(Theme::Light), None] {
            let caps = Caps {
                depth,
                theme,
                unicode: true,
                motion: false,
            };
            let palette = Palette { depth, theme };
            for tokens in styles {
                let s = term::style(&caps, tokens);
                let mut got = vec![];
                if s.add_modifier.contains(Modifier::BOLD) {
                    got.push("1".to_string());
                }
                got.extend(s.fg.map(|c| codes(c, false)));
                got.extend(s.bg.map(|c| codes(c, true)));
                let want = palette.sgr(tokens);
                let want = want.trim_start_matches("\x1b[").trim_end_matches('m');
                let mut want: Vec<String> = want.split(';').map(String::from).collect();
                // the 16-colour grounds are one code pair in Python's table ("30;102"); compare code by code
                want.sort();
                let mut got: Vec<String> = got.join(";").split(';').map(String::from).collect();
                got.sort();
                assert_eq!(got, want, "{depth:?} {theme:?} {tokens:?}");
            }
        }
    }
}

#[test]
fn an_osc_11_answer_names_the_theme() {
    assert_eq!(term::theme_of("\x1b]11;rgb:ffff/ffff/ffff\x07"), Some(Theme::Light));
    assert_eq!(term::theme_of("\x1b]11;rgb:1414/1414/1313\x1b\\"), Some(Theme::Dark));
    assert_eq!(term::theme_of("\x1b[12;1R"), None);
}

/// Answers each question with the next scripted choice and runs each tool at once, keeping what it saw.
struct Recording {
    keys: Vec<String>,
    seen: Rc<RefCell<Vec<Value>>>,
}

/// A screen as an 80 x 24 terminal shows it: no line so long that it wraps, and nothing pushed off the bottom, with
/// the hints of a long wait under it.
fn fits(screen: &Screen, hint: &[String]) {
    for (texts, room) in [(&screen.lines[..], look::WIDTH), (hint, look::WIDTH - 2)] {
        for text in texts {
            assert!(look::width(text) <= room, "wraps at {room} columns: {text}");
        }
    }
    let caps = Caps {
        depth: Depth::TrueColor,
        theme: Some(Theme::Dark),
        unicode: true,
        motion: false,
    };
    let shown = Screen {
        status: (!hint.is_empty()).then(|| Status::Spin("looking for your pedal…".into())),
        warn: hint.to_vec(),
        ..screen.clone()
    };
    let frame = look::plain(&look::compose(&shown, &caps, 80, 24, 0.0, "7"));
    let last = hint.last().or(screen.choices.last().map(|(_, label)| label)).unwrap();
    assert!(frame.contains(last.as_str()), "{}: cut off at 24 rows", screen.title);
}

impl View for Recording {
    fn ask(&mut self, screen: &Screen) -> String {
        fits(screen, &[]);
        let key = self.keys.remove(0);
        self.seen
            .borrow_mut()
            .push(json!({"ask": screen_json(screen), "key": key}));
        key
    }

    fn work(&mut self, screen: &Screen, job: WorkFn, _log: &mut Log, write: bool, hint: &[String]) -> Outcome {
        fits(screen, hint);
        let mut progress = Progress::new(write);
        let mut phases: Vec<&str> = vec![];
        let o = job(
            &mut |line| {
                progress.feed(line);
                if phases.last() != Some(&progress.phase.name()) {
                    phases.push(progress.phase.name());
                }
            },
            Arc::new(AtomicBool::new(false)),
        );
        let text = shown(&o.text);
        self.seen.borrow_mut().push(json!({
            "work": screen_json(screen), "write": write, "hint": hint, "phases": phases, "code": o.code, "text": text,
        }));
        o
    }
}

/// A line without what differs from run to run: the backup's path.
fn shown(text: &str) -> String {
    text.split(' ')
        .map(|w| {
            if w.contains("blackbox-") && w.ends_with(".dump.bin") {
                "BACKUP"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The copy these screens changed, each text beside the Python screens' text it stands for: a title, a label or a
/// line, or all the lines of a screen where their number changed. The Python command keeps its copy, so a flow is
/// compared with Python's after each of these is read as Python's; every other text must be Python's word for word.
const EDITED: &[(&[&str], &[&str])] = &[
    (&["how can undertone help?"], &["what would you like to do?"]),
    (
        &["Have your pedal and its USB cable ready."],
        &["Undertone works on your pedal over its USB cable."],
    ),
    (&["fix your pedal"], &["fix a pedal that will not start"]),
    (
        &["First undertone checks your pedal and saves a copy of it."],
        &["First a safe check: undertone saves a copy of your pedal."],
    ),
    (
        &["Nothing changes until you say yes."],
        &["Nothing changes until you say so."],
    ),
    (
        &["Leave it plugged in: undertone catches it as it restarts."],
        &["A pedal that will not start shows up between restarts."],
    ),
    (
        &["Undertone will put M-VAVE's V23 software back on it."],
        &["Undertone puts M-VAVE V23 back on it."],
    ),
    (
        &["A copy of what is on it now is saved first. Continue?"],
        &["A copy is saved first. Continue?"],
    ),
    (&["no, stop here"], &["no"]),
    (&["yes, replace it"], &["yes"]),
    (
        &["Then leave the cable alone until undertone finishes."],
        &["Leave the cable alone while undertone works."],
    ),
    (
        &[
            "Unplug the cable, then switch your pedal off and on again.",
            "To add Gamut later, use undertone, not an installer page.",
            "An installer page can stop this pedal starting again.",
        ],
        &[
            "Unplug it, then switch it off and on again.",
            "To add Gamut later, use undertone, not the installer page.",
        ],
    ),
    (
        &["Your pedal is fixed. Everything put on it was checked."],
        &["Done: 155 sectors written and verified. Power-cycle the pedal. Backup: BACKUP"],
    ),
    (
        &["Next: unplug the cable, switch your pedal off, wait 5 seconds, then switch it on."],
        &["Next: unplug the cable, switch the pedal off, wait 5 seconds and switch it on."],
    ),
    (
        &["Do not put Gamut on it from an installer page: use undertone instead."],
        &["Do not install Gamut on it from an installer page: use undertone install."],
    ),
    (
        &["Nothing was changed on your pedal."],
        &["Nothing was written to your pedal."],
    ),
    (&["this needs a closer look"], &["this pedal needs a closer look"]),
    (
        &["Open the guide to see how to ask for help."],
        &["The guide says how to ask for help."],
    ),
    (
        &["No M-VAVE file fits your pedal. Keep the copy and ask for help: \
             https://github.com/VinSpee/undertone/blob/main/docs/RESCUE.md#if-it-does-not-work"],
        &["No official file fits this pedal. Keep the copy and ask for help: \
             https://github.com/VinSpee/undertone/blob/main/docs/RESCUE.md#if-it-does-not-work"],
    ),
    (
        &["Start undertone again: it continues where it stopped."],
        &["Run undertone again: it continues where it stopped."],
    ),
    (
        &["Plug it in and start undertone again (or run: undertone rescue). It continues where it stopped."],
        &["Plug it in and run: undertone rescue  (it continues where it stopped)"],
    ),
    (
        &[
            "Switch your pedal off. Hold HOME, PUSH and the right",
            "footswitch, switch it on, and hold until it says RECOVERY.",
        ],
        &[
            "Switch your pedal off. Hold these three, switch it on,",
            "and keep holding until its screen says RECOVERY.",
        ],
    ),
    (&["hold the three buttons again"], &["once more: hold the three"]),
    (
        &["Gamut is on your pedal. Everything put on it was checked."],
        &["Done: 9 sectors written and verified, on M-VAVE's V22/V23 head. Backup: BACKUP"],
    ),
    (
        &["Switch your pedal off and on again to start Gamut."],
        &["Switch it off and on again to start Gamut."],
    ),
    (
        &[
            "Plug your pedal straight into this computer. If it starts,",
            "switch it on holding HOME, PUSH and the right footswitch.",
        ],
        &[
            "Plug it straight into this computer, with no hub.",
            "If it starts, hold these three as you switch it on.",
        ],
    ),
    (&["your pedal is checked"], &["undertone does not know this pedal"]),
    (
        &[
            "Undertone does not know this pedal.",
            "It now runs M-VAVE's own software.",
            "A copy of your pedal is saved.",
        ],
        &["It now runs M-VAVE's own software.", "A copy of your pedal is saved."],
    ),
    (
        &[
            "Next, your computer asks for the password you log in with.",
            "Type it and press Enter. Nothing shows while you type.",
        ],
        &[
            "Your computer asks for it once, to reach the pedal.",
            "Nothing shows while you type.",
        ],
    ),
];

/// The choices these screens added, which the Python screens do not have: they are left out before a flow is compared.
const ADDED: &[&str] = &["a file of my own"];

/// Texts as the Python screens have them: all of them at once where `EDITED` lists them so, else one by one.
fn python(texts: &[String]) -> Vec<String> {
    match EDITED.iter().find(|(ours, _)| ours.iter().eq(texts)) {
        Some((_, theirs)) => theirs.iter().map(|t| t.to_string()).collect(),
        None if texts.len() > 1 => texts.iter().flat_map(|t| python(std::slice::from_ref(t))).collect(),
        None => texts.to_vec(),
    }
}

/// A recorded flow with its copy read as Python's.
fn as_python(flow: &mut Value) {
    let lines = |v: &mut Value| *v = json!(python(&strings(v)));
    let text = |v: &mut Value| *v = json!(python(&[v.as_str().unwrap().to_string()])[0]);
    for step in flow["screens"].as_array_mut().unwrap() {
        if let Some(hint) = step.get_mut("hint") {
            lines(hint);
        }
        let screen = if step.get("ask").is_some() {
            &mut step["ask"]
        } else {
            &mut step["work"]
        };
        text(&mut screen["title"]);
        lines(&mut screen["lines"]);
        let choices = screen["choices"].as_array_mut().unwrap();
        choices.retain(|c| !ADDED.contains(&c[1].as_str().unwrap()));
        for choice in choices {
            text(&mut choice[1]);
        }
    }
    lines(&mut flow["lines"]);
}

fn layouts() -> Vec<Layout> {
    let (old, new) = (
        flash_image(0x4000, &noise(20, 0x8000), 0x9F000),
        flash_image(0x6000, &noise(23, 0x8000), 0x9F000),
    );
    let mut l = install::layouts();
    l[0].boot_crc = crc32(&old[..0x4000], 0);
    l[1].boot_crc = crc32(&new[..0x6000], 0);
    l
}

pub(super) struct Flow {
    pub flash: Vec<u8>,
    pub starts: Vec<Start>,
    pub keys: &'static [&'static str],
    pub drops: Vec<usize>,
    pub attempts: u32,
    pub password: bool,
    /// Files put in the firmware folder for "a file of my own", by name.
    pub own: Vec<(&'static str, Vec<u8>)>,
    /// The kit holds no Gamut file.
    pub no_gamut: bool,
    /// The computer is a Windows one.
    pub windows: bool,
}

/// A simulated pedal on a bus and a firmware folder in a fresh folder, as a flow lays them out.
pub(super) struct Bed {
    pub world: World,
    pub root: std::path::PathBuf,
    pub pedal: undertone_protocol::sim::Shared<undertone_protocol::sim::SimPedal>,
    pub opened: Rc<RefCell<Vec<String>>>,
}

pub(super) fn bed(name: &str, flow: &Flow) -> Bed {
    let root = std::env::temp_dir().join(format!("undertone-guided-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let firmware = root.join("firmware");
    std::fs::create_dir_all(&firmware).unwrap();
    let ota = b"OTA".repeat(100);
    let v23 = flash_image(0x6000, &noise(23, 0x8000), 0x9F000);
    std::fs::write(
        firmware.join("BlackBox_020.fwsc"),
        package(&flash_image(0x4000, &noise(10, 0x8000), 0xA5000), &ota, "BlackBox_020"),
    )
    .unwrap();
    std::fs::write(firmware.join("BlackBox_023.fwsc"), package(&v23, &ota, "BlackBox_023")).unwrap();
    for (file, bytes) in &flow.own {
        std::fs::write(firmware.join(file), bytes).unwrap();
    }

    let bench = Bench::new(flow.flash.clone(), noise(1, LOADER_SIZE), &flow.starts).drops(&flow.drops);
    let pedal = bench.uboot.clone();
    let bus: Box<dyn Bus + Send> = Box::new(bench);
    let opened = Rc::new(RefCell::new(vec![]));
    let opened_in = opened.clone();
    let gamut = Source {
        what: "Gamut's app area of the test".into(),
        area: v23[0x6000..0x9F000].to_vec(),
        boot: None,
        custom: false,
    };
    let w = World {
        bus: Arc::new(Mutex::new(Some(bus))),
        open_bus: Arc::new(|| Err(Error::Setup("the bench is the bus".into()))),
        loader: Arc::new(|| Ok(noise(1, LOADER_SIZE))),
        layouts: layouts(),
        heads: install::HEADS.to_vec(),
        backups: root.join("backups"),
        attempts: flow.attempts,
        root: root.clone(),
        permission: if flow.password {
            Box::new(|| Some("needs root"))
        } else {
            Box::new(|| None)
        },
        gamut: {
            let (own_root, no_gamut) = (root.clone(), flow.no_gamut);
            Box::new(move |file| match file {
                Some(file) => crate::commands::gamut_source(&own_root, Some(file), &layouts()),
                None if no_gamut => Err(Error::Setup("no Gamut in this kit".into())),
                None => Ok(gamut.clone()),
            })
        },
        open_url: Box::new(move |url| opened_in.borrow_mut().push(url.to_string())),
        windows: flow.windows,
        update: None,
    };
    Bed {
        world: w,
        root,
        pedal,
        opened,
    }
}

/// A flow walked against a simulated pedal: each screen, what it was answered, and how the screens ended.
fn walk(name: &str, flow: Flow) -> Value {
    let Bed {
        world: w,
        root,
        pedal,
        opened,
    } = bed(name, &flow);
    let seen = Rc::new(RefCell::new(vec![]));
    let mut view = Recording {
        keys: flow.keys.iter().map(|k| k.to_string()).collect(),
        seen: seen.clone(),
    };
    let result = Guide::new(&mut view, w, "menu", Log::new(None)).go();
    let got = json!({
        "screens": *seen.borrow(), "opened": *opened.borrow(), "code": result.code, "restart": result.restart,
        "lines": result.lines.iter().map(|l| shown(l)).collect::<Vec<_>>(), "backup": result.backup.is_some(),
        "flash": hex(&sha256(&pedal.lock().flash)),
    });
    let _ = std::fs::remove_dir_all(&root);
    got
}

fn guided(name: &str, flow: Flow) {
    let want = &fixture("guided")[name];
    let mut got = walk(name, flow);
    as_python(&mut got);
    for (i, (g, w)) in got["screens"]
        .as_array()
        .unwrap()
        .iter()
        .zip(want["screens"].as_array().unwrap())
        .enumerate()
    {
        assert_eq!(g, w, "{name}: step {i}");
    }
    assert_eq!(got, *want, "{name}");
}

pub(super) fn dark() -> Vec<u8> {
    let v23 = flash_image(0x6000, &noise(23, 0x8000), 0x9F000);
    let mut flash = noise(20, FLASH_SIZE);
    flash[..v23.len()].copy_from_slice(&v23);
    flash[0x4000..0xA3000].copy_from_slice(&noise(21, 0xA3000 - 0x4000));
    flash
}

pub(super) fn on_v23() -> Vec<u8> {
    let mut flash = flash_image(0x6000, &noise(24, 0x8000), 0x9F000);
    flash.extend(noise(99, FLASH_SIZE - flash.len()));
    flash
}

pub(super) fn flow(flash: Vec<u8>, starts: &[Start], keys: &'static [&'static str]) -> Flow {
    Flow {
        flash,
        starts: starts.to_vec(),
        keys,
        drops: vec![],
        attempts: 10,
        password: false,
        own: vec![],
        no_gamut: false,
        windows: false,
    }
}

pub(super) use Start::{Recovery as R, Uboot as U};

#[test]
fn the_guided_rescue_walks_the_python_screens() {
    guided("rescue", flow(dark(), &[U, U], &["rescue", "go", "go", "yes", "done"]));
    guided("rescue-not-now", flow(dark(), &[U], &["rescue", "go", "later", "done"]));
    guided(
        "rescue-cannot",
        flow(noise(22, FLASH_SIZE), &[U], &["rescue", "go", "guide", "done"]),
    );
}

#[test]
fn a_failed_write_needs_a_new_yes() {
    let keys = &["rescue", "go", "go", "yes", "again", "no", "done"];
    guided(
        "rescue-fails-then-no",
        Flow {
            drops: vec![100_000, 100],
            attempts: 1,
            ..flow(dark(), &[U, U], keys)
        },
    );
}

#[test]
fn the_guided_install_and_check_walk_the_python_screens() {
    guided(
        "install",
        flow(on_v23(), &[R, R], &["install", "go", "go", "yes", "done"]),
    );
    guided("check", flow(on_v23(), &[R], &["check", "go", "done"]));
    guided(
        "password",
        Flow {
            password: true,
            ..flow(on_v23(), &[], &["check", "go", "go"])
        },
    );
    guided(
        "back-and-quit",
        flow(on_v23(), &[], &["install", "back", "check", "back", "quit"]),
    );
}

#[test]
fn progress_reads_the_tools_lines_as_python_does() {
    let mut p = Progress::new(true);
    for line in [
        "waiting for the pedal",
        "pedal found",
        "INQUIRY: WL82",
        "flash read: 1024 KiB",
        "backup saved: x",
    ] {
        p.feed(line);
    }
    assert_eq!(p.phase, Phase::Checking);
    p.feed("12 of 155 sectors in [0x4000, 0x9f000) differ");
    assert_eq!((p.phase, p.total), (Phase::Writing, 12));
    p.feed("  written 3/12");
    assert_eq!((p.done, p.fraction()), (3, 0.25));
    p.feed("the pedal went away or stopped answering (gone); waiting for it again (1/10)");
    assert_eq!(p.phase, Phase::Again);
}

/// What the plain view printed.
#[derive(Clone, Default)]
struct Printed(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Printed {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Waits up to five seconds for `done`, which the plain view's own thread makes true within a quarter of a second of
/// what it was told.
fn soon(what: &str, done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("never: {what}");
}

/// How the program ends in these tests: the view's thread, with the code.
struct Ended(i32);

fn ended(code: i32) -> ! {
    std::panic::resume_unwind(Box::new(Ended(code)))
}

/// A plain view running a write of twelve sectors in its own thread. The simulated pedal writes one sector for each
/// permit the test sends, so the test knows which sector the write is at when it presses Ctrl-C.
struct Writing {
    printed: Printed,
    permits: mpsc::Sender<()>,
    written: Arc<AtomicUsize>,
    writing: Arc<AtomicBool>,
    presses: Arc<AtomicUsize>,
    view: std::thread::JoinHandle<Outcome>,
}

impl Writing {
    fn start() -> Writing {
        let printed = Printed::default();
        let (permits, permitted) = mpsc::channel::<()>();
        let written = Arc::new(AtomicUsize::new(0));
        let (shared, handles) = mpsc::channel();
        let (out, done) = (printed.clone(), written.clone());
        // the view is made in its thread: its reader of lines is not Send
        let view = std::thread::spawn(move || {
            let mut view = PlainView::new(Box::new(out), Box::new(|_| None), "test");
            (view.caught, view.end) = (true, ended); // the test presses Ctrl-C itself, and does not end the program
            view.resume_note(vec![
                "Your pedal was being updated.".into(),
                "Run undertone again.".into(),
            ]);
            shared.send((view.writing.clone(), view.presses.clone())).unwrap();
            let job: WorkFn = Box::new(move |say, _stop| {
                for line in [
                    "waiting for the pedal",
                    "pedal found",
                    "INQUIRY: WL82",
                    "12 of 155 sectors in [0x4000, 0x9f000) differ",
                ] {
                    say(line);
                }
                while done.load(Ordering::SeqCst) < 12 {
                    // the test lets go of the pedal when the program has ended
                    if permitted.recv().is_err() {
                        return Outcome::failed(&Error::Stopped("the program ended".into()));
                    }
                    let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                    say(&format!("  written {n}/12"));
                }
                Outcome::failed(&Error::Setup("done".into()))
            });
            let screen = Screen::new("replacing the software", &["Do not unplug."]);
            view.work(&screen, job, &mut Log::new(None), true, &[])
        });
        let (writing, presses) = handles.recv().unwrap();
        Writing {
            printed,
            permits,
            written,
            writing,
            presses,
            view,
        }
    }

    /// Lets the pedal write up to sector `upto`, and waits until the view has shown it: it prints each tenth.
    fn write(&self, upto: usize, shown: &str) {
        for _ in self.written.load(Ordering::SeqCst)..upto {
            self.permits.send(()).unwrap();
        }
        soon("the sectors are written", || {
            self.written.load(Ordering::SeqCst) == upto
        });
        self.printed_has(shown);
    }

    fn printed(&self) -> String {
        String::from_utf8_lossy(&self.printed.0.lock().unwrap()).into_owned()
    }

    fn printed_has(&self, line: &str) {
        soon(line, || self.printed().lines().any(|l| l == line));
    }

    fn ctrl_c(&self) {
        press(&self.writing, &self.presses, ended);
    }
}

#[test]
fn a_first_ctrl_c_in_the_plain_view_only_warns_and_the_write_goes_on() {
    let w = Writing::start();
    w.write(3, "updating your pedal: 25%");
    w.ctrl_c();
    w.printed_has(REFUSED);
    w.write(12, "updating your pedal: 100%");
    let o = w.view.join().unwrap();
    assert_eq!(o.text, "ERROR: done");
}

#[test]
fn a_second_ctrl_c_in_the_plain_view_ends_the_write_with_the_resume_note() {
    let w = Writing::start();
    w.write(3, "updating your pedal: 25%");
    w.ctrl_c();
    w.printed_has(REFUSED);
    w.ctrl_c();
    // the program ends in the view's thread, with the Python tool's code for Ctrl-C
    let Writing {
        printed,
        permits,
        written,
        view,
        ..
    } = w;
    let Err(payload) = view.join() else {
        panic!("the write went on")
    };
    let payload = payload.downcast::<Ended>().unwrap();
    assert_eq!(payload.0, 130);
    drop(permits);
    let text = String::from_utf8_lossy(&printed.0.lock().unwrap()).into_owned();
    assert!(
        text.ends_with(&format!(
            "\n{STOPPED}\nYour pedal was being updated.\nRun undertone again.\n"
        )),
        "{text}"
    );
    // the pedal was held at the third sector, and no later one was written
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(written.load(Ordering::SeqCst), 3);
}

#[test]
fn ctrl_c_outside_a_write_ends_the_program_as_the_default_does() {
    let (writing, presses) = (AtomicBool::new(false), AtomicUsize::new(0));
    let payload = std::panic::catch_unwind(|| press(&writing, &presses, ended)).expect_err("the program ended");
    assert_eq!(payload.downcast::<Ended>().unwrap().0, 130);
    assert_eq!(presses.load(Ordering::SeqCst), 0);
}

/// The titles of a walked flow's screens, in order.
fn titles(got: &Value) -> Vec<String> {
    got["screens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            s.get("ask").unwrap_or_else(|| &s["work"])["title"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

/// The screen of a walked flow with this title.
fn screen<'a>(got: &'a Value, title: &str) -> &'a Value {
    got["screens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.get("ask").unwrap_or_else(|| &s["work"]))
        .find(|s| s["title"] == title)
        .unwrap_or_else(|| panic!("no screen {title}"))
}

/// A terminal on Windows cannot raise the right itself: it tells the person how, and ends with no restart.
#[test]
fn a_terminal_on_windows_tells_how_to_open_an_administrators_prompt() {
    let got = walk(
        "windows-terminal",
        Flow {
            password: true,
            windows: true,
            keys: &["check", "go", "done"],
            ..flow(on_v23(), &[], &[])
        },
    );
    assert_eq!(
        titles(&got),
        [
            "how can undertone help?",
            "check your pedal",
            "open undertone as administrator"
        ]
    );
    assert!(got["restart"].is_null(), "{got}");
}

#[test]
fn a_file_of_my_own_goes_on_the_pedal_as_a_custom_image() {
    let area = app_area("BlackBox_951", 51, 0x10000);
    let own = vec![("BlackBox_951-v23.bin", area.clone()), ("notes.bin", noise(5, 0x1000))];
    let got = walk(
        "own",
        Flow {
            own,
            ..flow(on_v23(), &[R, R], &["install", "own", "0", "go", "go", "yes", "done"])
        },
    );
    assert_eq!(
        titles(&got),
        [
            "how can undertone help?",
            "put gamut on your pedal",
            "which file?",
            "put your file on your pedal",
            "hold the three lit buttons",
            "ready to put your file on",
            "replace the software?",
            "hold the three buttons again",
            "your file is on your pedal",
        ]
    );
    assert_eq!(
        screen(&got, "which file?")["choices"],
        json!([["0", "BlackBox_951-v23.bin"], ["1", "notes.bin"], ["back", "back"]])
    );
    assert_eq!(
        screen(&got, "put your file on your pedal")["lines"][0],
        "This is a custom image, not the release."
    );
    assert_eq!(
        screen(&got, "ready to put your file on")["lines"][1],
        "Your file is a custom image, not the release."
    );
    assert_eq!(
        got["lines"][0],
        "BlackBox_951-v23.bin is on your pedal (custom image, not the release). Everything put on it was checked."
    );
    assert_eq!(got["code"], 0);
    let mut want = on_v23();
    want[0x6000..0x16000].copy_from_slice(&area);
    assert_eq!(got["flash"], hex(&sha256(&want)));
}

#[test]
fn a_file_of_my_own_that_the_pedal_could_not_start_changes_nothing() {
    let own = vec![
        ("BlackBox_951-v23.bin", app_area("BlackBox_951", 51, 0x10000)),
        ("notes.bin", noise(5, 0x1000)),
    ];
    let got = walk(
        "own-refused",
        Flow {
            own,
            ..flow(on_v23(), &[], &["install", "own", "1", "again", "back", "back", "quit"])
        },
    );
    assert_eq!(
        titles(&got),
        [
            "how can undertone help?",
            "put gamut on your pedal",
            "which file?",
            "undertone cannot use this file",
            "which file?",
            "put gamut on your pedal",
            "how can undertone help?",
        ]
    );
    let refused = screen(&got, "undertone cannot use this file");
    assert_eq!(refused["problem"], true);
    assert!(
        refused["aside"][0]
            .as_str()
            .unwrap()
            .starts_with("notes.bin: its first 32 bytes are not an app area head"),
        "{refused}"
    );
    assert_eq!((got["code"].clone(), got["lines"].clone()), (json!(0), json!([])));
    assert_eq!(got["flash"], hex(&sha256(&on_v23())));
}

#[test]
fn a_kit_without_gamut_still_takes_a_file_of_my_own() {
    let many: Vec<(&'static str, Vec<u8>)> = ["a.bin", "b.bin", "c.bin", "d.bin", "e.bin", "f.bin"]
        .into_iter()
        .map(|f| (f, vec![0xFF; 0x1000]))
        .collect();
    let got = walk(
        "own-folder",
        Flow {
            no_gamut: true,
            ..flow(
                on_v23(),
                &[],
                &["install", "own", "back", "own", "back", "back", "quit"],
            )
        },
    );
    assert_eq!(
        titles(&got),
        [
            "how can undertone help?",
            "gamut is not here",
            "a file of your own",
            "gamut is not here",
            "a file of your own",
            "gamut is not here",
            "how can undertone help?",
        ]
    );
    assert_eq!(
        screen(&got, "gamut is not here")["choices"][0],
        json!(["own", "a file of my own"])
    );
    assert_eq!(screen(&got, "a file of your own")["aside"][0], "firmware folder:");
    let got = walk(
        "own-many",
        Flow {
            own: many,
            ..flow(on_v23(), &[], &["install", "own", "quit"])
        },
    );
    let which = screen(&got, "which file?");
    assert_eq!(which["lines"][1], "Only the first five files in the folder are shown.");
    assert_eq!(which["choices"].as_array().unwrap().len(), 6);
}

mod update_flow {
    use std::collections::VecDeque;

    use undertone_protocol::ota::{Link, Midi, PortInfo};

    use super::*;
    use crate::tui::guide::UpdateWorld;

    /// The identity a Gamut 923 answers (docs/pxota.js's recorded packet), and the two questions a dry run asks.
    const GAMUT_923: &str = "f000324500000000286f462d2b460e562f39644c0100000000000000000000000000000000000000f7";
    const HS_QUERY: [u8; 10] = [0xF0, 0x00, 0x32, 0x45, 0x00, 0x00, 0x00, 0x40, 0x7F, 0xF7];
    const INFO_QUERY: [u8; 6] = [0xF0, 0x7D, 0x4F, 0x50, 0x01, 0xF7];
    const PACKAGE: &[u8] = include_bytes!("../../../protocol/tests/fixtures/midi/PocketX_942.fwsc");

    type Sent = Arc<Mutex<Vec<Vec<u8>>>>;

    /// A pedal that is there (or not) and answers the identity question, keeping every message sent to it.
    struct Fake {
        present: bool,
        sent: Sent,
        clock: u64,
    }

    struct Wire {
        sent: Sent,
        queue: VecDeque<Vec<u8>>,
    }

    impl Link for Wire {
        fn send(&mut self, bytes: &[u8]) -> bool {
            self.sent.lock().unwrap().push(bytes.to_vec());
            if bytes == HS_QUERY {
                let packet = (0..GAMUT_923.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&GAMUT_923[i..i + 2], 16).unwrap());
                self.queue.push_back(packet.collect());
            }
            true
        }
        fn drain(&mut self) {
            self.queue.clear();
        }
        fn read(&mut self, _: u64) -> Option<Vec<u8>> {
            self.queue.pop_front()
        }
        fn lost(&self) -> bool {
            false
        }
    }

    impl Midi for Fake {
        fn inputs(&mut self) -> Vec<PortInfo> {
            if self.present {
                vec![PortInfo {
                    name: "OpenPocket".into(),
                    id: 1,
                    connected: true,
                }]
            } else {
                vec![]
            }
        }
        fn outputs(&mut self) -> Vec<PortInfo> {
            self.inputs()
        }
        fn open(&mut self, _: &PortInfo, _: &PortInfo) -> std::result::Result<Box<dyn Link>, ()> {
            Ok(Box::new(Wire {
                sent: self.sent.clone(),
                queue: VecDeque::new(),
            }))
        }
        fn now(&self) -> u64 {
            self.clock
        }
        fn sleep(&mut self, ms: u64) {
            self.clock += ms;
        }
    }

    /// The site's folder for the packages, as `node tools/op.mjs package` lays it out: the manifest and the package.
    fn site(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("undertone-site-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("PocketX_942.fwsc"), PACKAGE).unwrap();
        let manifest = json!({"version": 42, "packages": [{
            "file": "PocketX_942.fwsc", "model": "PocketX", "product": "PocketX_942", "size": PACKAGE.len(),
            "sha256": undertone_protocol::pkg::sha256_hex(PACKAGE),
        }]});
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        dir.display().to_string()
    }

    fn walk(name: &str, present: bool, keys: &[&str]) -> (Vec<Value>, Sent, crate::tui::guide::Result) {
        let flow = flow(dark(), &[], &[]);
        let mut w = bed(name, &flow).world;
        let sent: Sent = Arc::default();
        let (shared, site) = (sent.clone(), site(name));
        w.update = Some(UpdateWorld {
            midi: Arc::new(move || {
                Box::new(Fake {
                    present,
                    sent: shared.clone(),
                    clock: 0,
                })
            }),
            site: site.clone(),
        });
        let seen = Rc::new(RefCell::new(vec![]));
        let mut view = Recording {
            keys: keys.iter().map(|k| k.to_string()).collect(),
            seen: seen.clone(),
        };
        let result = Guide::new(&mut view, w, "menu", Log::new(None)).go();
        let _ = std::fs::remove_dir_all(site);
        let seen = seen.borrow().clone();
        (seen, sent, result)
    }

    fn titles(seen: &[Value]) -> Vec<String> {
        seen.iter()
            .map(|s| {
                s.get("ask").or(s.get("work")).unwrap()["title"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn a_no_after_the_dry_run_leaves_the_pedal_with_nothing_but_questions() {
        let (seen, sent, result) = walk("update-no", true, &["update", "look", "no", "done"]);
        assert_eq!(
            titles(&seen),
            [
                "how can undertone help?",
                "update gamut",
                "looking at your pedal",
                "replace the software?",
                "nothing was changed"
            ]
        );
        assert!(
            sent.lock().unwrap().iter().all(|m| m == &HS_QUERY || m == &INFO_QUERY),
            "only questions were sent"
        );
        assert_eq!(result.code, 0);
    }

    #[test]
    fn no_pedal_found_is_said_in_words_and_nothing_is_sent() {
        let (seen, sent, result) = walk("update-none", false, &["update", "look", "done"]);
        assert_eq!(titles(&seen).last().unwrap(), "something went wrong");
        assert!(sent.lock().unwrap().is_empty());
        assert_eq!(result.code, 1);
        assert!(result.lines[0].contains("no pedal found"), "{:?}", result.lines);
    }
}
