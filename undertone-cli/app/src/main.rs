// SPDX-License-Identifier: GPL-3.0-only
//! Undertone: rescue, install or check a BlackBox, in a window. The screens are the ones of the terminal program
//! (`undertone-cli/undertone`): its `Screen` description, drawn here with Rune. This app runs as the person and never as
//! root; `undertone --serve` does the work and sends each screen (`session.rs`), and the password is asked for by the
//! system's own dialog when a task needs it (`helper.rs`).
#![cfg_attr(windows, windows_subsystem = "windows")] // no console window behind the app
use std::sync::mpsc::{Sender, channel};

use rune::tok::{TextStyle, type_};
use rune::{App, AppHandle, AppSpec, Color, Cx, El, Key, KeyEvent, Tx, col, el, row, text};

// The look and the messages are the program's own files, built into both.
#[path = "../../undertone/src/tui/look.rs"]
#[allow(dead_code)]
mod look;
#[path = "../../undertone/src/tui/wire.rs"]
mod wire;

#[path = "../../undertone/src/midi.rs"]
mod midi;

mod edit;
mod editwork;
mod helper;
mod pedal;
mod sample;
mod session;

use look::{Foot, INK, Screen, Status, Theme, ground, token_rgb};
use pedal::Pedal;
use session::{Answer, Event, Launcher};

/// The window's state: the screen shown, and where an answer goes.
struct State {
    seq: u64,
    /// The screen waits for an answer to `seq`. It stops waiting at the first answer, so that a second click, or a
    /// click on a screen that has gone, answers nothing.
    asks: bool,
    screen: Screen,
    answers: Option<Sender<Answer>>,
    /// What the pedal is, for the status bar, and where a new look is asked for.
    pedal: Pedal,
    looks: Option<Sender<()>>,
    /// The editor, while it is open; the pedal's MIDI ports belong to it then, so no look is made.
    edit: Option<edit::Edit>,
    handle: Option<AppHandle<State>>,
}

impl Default for State {
    fn default() -> Self {
        State {
            seq: 0,
            asks: false,
            screen: session::starting(),
            answers: None,
            pedal: Pedal::Looking,
            looks: None,
            edit: None,
            handle: None,
        }
    }
}

impl State {
    fn show(&mut self, Event::Screen { seq, screen, asks }: Event) {
        (self.seq, self.screen, self.asks) = (seq, screen, asks);
    }

    /// The person asked to look at the pedal again. Not while a write is under way: the pedal's MIDI ports are in use.
    fn look_again(&mut self) {
        if self.screen.foot == Foot::Busy || self.edit.is_some() {
            return;
        }
        if let Some(tx) = &self.looks {
            self.pedal = Pedal::Looking;
            let _ = tx.send(());
        }
    }

    /// Opens the editor: a thread of its own holds the pedal's MIDI ports and does what the window asks one request at a
    /// time (`editwork.rs`).
    fn open_editor(&mut self) {
        let Some(handle) = self.handle.clone() else { return };
        if self.edit.is_some() || self.screen.foot == Foot::Busy {
            return;
        }
        let (to, rx) = channel::<editwork::Cmd>();
        self.edit = Some(edit::Edit::new(to));
        std::thread::spawn(move || {
            let mut ports = midi::system();
            let mut say = |u: editwork::Update| handle.update(move |s, _| s.editor_says(u));
            editwork::run(&rx, &mut say, &mut *ports);
        });
    }

    fn editor_says(&mut self, u: editwork::Update) {
        if let Some(e) = &mut self.edit {
            e.apply(u);
        }
    }

    fn close_editor(&mut self) {
        if let Some(e) = self.edit.take() {
            let _ = e.to.send(editwork::Cmd::Close);
            // the pedal's ports are free again once the editor's thread ends; the look waits for them
            std::thread::sleep(std::time::Duration::from_millis(200));
            self.look_again();
        }
    }

    /// The person chose `key`, or went back.
    fn answer(&mut self, key: &str) {
        if !self.asks && !(self.screen.foot == Foot::Wait && key == "back") {
            return;
        }
        if let Some(tx) = &self.answers {
            let _ = tx.send((self.seq, key.to_string()));
        }
        self.asks = false;
    }
}

fn rgb(c: (u8, u8, u8)) -> Color {
    rune::color::hex(&format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)).unwrap_or(Color::BLACK)
}

struct Look {
    bg: Color,
    fg: Color,
    soft: Color,
    line: Color,
    lamp: Color,
    warn: Color,
    on_lamp: Color,
    ink: Color,
    panel: Color,
}

fn look(dark: bool) -> Look {
    let theme = Some(if dark { Theme::Dark } else { Theme::Light });
    let t = |n| rgb(token_rgb(n, theme).unwrap_or((128, 128, 128)));
    Look {
        bg: if dark { rgb((22, 22, 20)) } else { rgb((245, 243, 238)) },
        fg: if dark { rgb((236, 235, 230)) } else { rgb((27, 27, 25)) },
        soft: t("soft"),
        line: t("line"),
        lamp: t("lamp"),
        warn: t("warn"),
        on_lamp: rgb(ground("on_lamp").unwrap_or((196, 245, 66))),
        ink: rgb(INK),
        panel: if dark { rgb((34, 34, 31)) } else { rgb((255, 255, 255)) },
    }
}

const BODY: TextStyle = TextStyle::new(15.0, 400.0).lh(22.0);
const HEAD: TextStyle = TextStyle::new(24.0, 650.0);
const WIDTH: f32 = 480.0;

/// The BlackBox from the front, with the three controls to hold lit in the lamp's lime.
fn pedal(l: &Look) -> El {
    let metal = rgb((44, 44, 40));
    let knob = |key: &str, lit: bool, x: f32, y: f32, d: f32| {
        el().key(key)
            .size(d, d)
            .radius(d / 2.0)
            .absolute(x, y)
            .fill(if lit { l.on_lamp } else { rgb((70, 70, 64)) })
    };
    let label = |key: &str, s: &str, x: f32, y: f32, lit: bool| {
        text(s.to_string())
            .key(key)
            .font(type_::MONO_CAPTION)
            .absolute(x, y)
            .color(if lit { l.on_lamp } else { rgb((150, 148, 138)) })
    };
    let mut p = el()
        .key("pedal")
        .size(400.0, 190.0)
        .radius(18.0)
        .fill(metal)
        .role("img")
        .label("The pedal: hold HOME, PUSH and the right footswitch")
        .child(knob("master", false, 26.0, 18.0, 34.0))
        .child(label("master-l", "master", 22.0, 58.0, false))
        .child(
            el().key("lcd")
                .size(130.0, 52.0)
                .radius(6.0)
                .absolute(135.0, 18.0)
                .fill(rgb((12, 12, 11)))
                .child(
                    text("RECOVERY")
                        .font(type_::MONO_CAPTION)
                        .color(l.on_lamp)
                        .absolute(32.0, 18.0),
                ),
        )
        .child(knob("push", true, 330.0, 18.0, 34.0))
        .child(label("push-l", "push", 334.0, 58.0, true));
    for i in 0..7 {
        p = p.child(
            el().key(format!("k{i}"))
                .size(16.0, 16.0)
                .radius(3.0)
                .absolute(30.0 + 50.0 * i as f32, 92.0)
                .fill(if i == 0 { l.on_lamp } else { rgb((70, 70, 64)) }),
        );
    }
    p.child(label("home-l", "home", 24.0, 112.0, true))
        .child(knob("left", false, 40.0, 138.0, 38.0))
        .child(knob("right", true, 300.0, 138.0, 38.0))
        .child(label("right-l", "right foot", 262.0, 120.0, true))
}

fn status(l: &Look, status: &Status) -> El {
    match status {
        Status::Spin(t) => row()
            .gap(10.0)
            .center_y()
            .child(el().size(12.0, 12.0).radius(6.0).border(2.0, l.lamp))
            .child(text(t.clone()).font(BODY).color(l.soft)),
        Status::Ok(t) => row()
            .gap(10.0)
            .center_y()
            .child(text("✓").font(BODY).color(l.lamp))
            .child(text(t.clone()).font(BODY).color(l.fg)),
        Status::Bar(t, f) => col().gap(8.0).child(text(t.clone()).font(BODY).color(l.soft)).child(
            el().key("track").w(WIDTH).h(4.0).radius(2.0).fill(l.line).child(
                el().key("bar")
                    .w(WIDTH * (*f as f32).clamp(0.0, 1.0))
                    .h(4.0)
                    .radius(2.0)
                    .fill(l.lamp),
            ),
        ),
    }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(cx.system_dark());
    if let Some(e) = &s.edit {
        return edit::view(&l, e).on_drop_files(|s: &mut State, files, _| {
            if let Some(e) = &mut s.edit {
                e.files(files);
            }
        });
    }
    let sc = &s.screen;

    let brand = row()
        .gap(8.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(l.lamp))
        .child(text("undertone").font(type_::MONO_CAPTION).color(l.soft));

    let bar = row()
        .key("pedal-status")
        .gap(8.0)
        .center_y()
        .child(
            el().size(8.0, 8.0)
                .radius(4.0)
                .fill(if matches!(s.pedal, Pedal::Gamut(_) | Pedal::Official(_)) {
                    l.lamp
                } else {
                    l.line
                }),
        )
        .child(
            text(s.pedal.words())
                .key("pedal-words")
                .font(type_::LABEL)
                .color(l.soft),
        )
        .child(
            row()
                .key("look-again")
                .role("button")
                .label("look again")
                .focusable(true)
                .h(28.0)
                .px(10.0)
                .radius(6.0)
                .center_y()
                .border(1.0, l.line)
                .on_press(|s: &mut State| s.look_again())
                .child(text("look again").font(type_::LABEL).color(l.fg)),
        );
    let bar = if matches!(s.pedal, Pedal::Gamut(_)) && sc.foot == Foot::Choose {
        bar.child(
            row()
                .key("edit-my-sound")
                .role("button")
                .label("edit my sound")
                .focusable(true)
                .h(28.0)
                .px(10.0)
                .radius(6.0)
                .center_y()
                .fill(l.on_lamp)
                .on_press(|s: &mut State| s.open_editor())
                .child(text("edit my sound").font(type_::LABEL).color(l.ink)),
        )
    } else {
        bar
    };

    let mut title = row().gap(10.0).center_y();
    if sc.problem {
        title = title.child(el().key("problem").size(10.0, 10.0).radius(5.0).fill(l.warn));
    } else if sc.finished {
        title = title.child(el().key("finished").size(10.0, 10.0).radius(5.0).fill(l.lamp));
    }
    title = title.child(text(sc.title.clone()).font(HEAD).color(l.fg).role("heading"));

    let mut body = col().gap(4.0);
    for line in &sc.lines {
        body = body.child(text(line.clone()).font(BODY).color(l.fg).wrap());
    }
    for line in &sc.aside {
        body = body.child(text(line.clone()).font(type_::LABEL).color(l.soft).wrap());
    }

    let mut card = col()
        .key("card")
        .w(WIDTH)
        .gap(18.0)
        .child(brand)
        .child(bar)
        .child(title)
        .child(body);
    if sc.pedal {
        card = card.child(pedal(&l));
    }
    if let Some(st) = &sc.status {
        card = card.child(status(&l, st));
    }
    for w in &sc.warn {
        card = card.child(text(w.clone()).font(BODY).color(l.warn).wrap());
    }

    let mut choices = col().gap(8.0);
    for (i, (key, label)) in sc.choices.iter().enumerate() {
        let on = i == sc.selected;
        let k = key.clone();
        let mut b = row()
            .key(format!("choice-{key}"))
            .role("button")
            .label(label.clone())
            .focusable(true)
            .h(44.0)
            .px(16.0)
            .radius(10.0)
            .center_y()
            .fill(if on { l.on_lamp } else { l.panel })
            .border(1.0, if on { l.on_lamp } else { l.line })
            .on_press(move |s: &mut State| s.answer(&k))
            .child(
                text(label.clone())
                    .font(TextStyle::new(15.0, 550.0))
                    .color(if on { l.ink } else { l.fg }),
            );
        if on {
            b = b.autofocus();
        }
        choices = choices.child(b);
    }
    if !sc.choices.is_empty() {
        card = card.child(choices);
    }

    match sc.foot {
        Foot::Choose => {}
        Foot::Wait => {
            card = card.child(
                row()
                    .key("choice-back")
                    .role("button")
                    .label("stop looking")
                    .focusable(true)
                    .h(36.0)
                    .px(14.0)
                    .radius(8.0)
                    .center_y()
                    .border(1.0, l.line)
                    .on_press(|s: &mut State| s.answer("back"))
                    .child(text("stop looking").font(type_::LABEL).color(l.fg)),
            );
            card = card.child(
                text("Stopping sends nothing to your pedal.")
                    .font(type_::LABEL)
                    .color(l.soft),
            );
        }
        Foot::Busy => {
            card = card.child(
                text("Please wait: do not unplug your pedal.")
                    .font(type_::LABEL)
                    .color(l.warn),
            );
        }
    }

    col().w_full().h_full().center().fill(l.bg).child(card)
}

/// Esc goes back, on a screen that asks or one that waits for the pedal.
fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if let Some(e) = &mut s.edit {
        if key.key == Key::Escape {
            if e.asking.is_some() {
                e.asking = None;
                let _ = e.to.send(editwork::Cmd::Cancel);
            } else {
                s.close_editor();
            }
            return true;
        }
        return false;
    }
    if key.key == Key::Escape && (s.asks || s.screen.foot == Foot::Wait) {
        s.answer("back");
        return true;
    }
    false
}

/// Named screens for `Undertone --snap out.png --scene NAME`, which draws a window headless: the copy is the guide's
/// own, repeated here for pictures only; the window never shows these.
type Scene = (&'static str, fn(&mut State));
/// The editor on the sample pedal (`sample.rs`), on a tab.
fn editing(s: &mut State, tab: edit::Tab, more: impl FnOnce(&mut edit::Edit)) {
    let mut e = edit::Edit::new(channel().0);
    e.tab = tab;
    let v = sample::view();
    e.name = rune::TextEdit::new(v.state.preset.name.clone());
    e.view = Some(v);
    e.stage = edit::Stage::Ready;
    more(&mut e);
    s.edit = Some(e);
}

const SCENES: &[Scene] = &[
    ("edit-sound", |s| editing(s, edit::Tab::Sound, |_| {})),
    ("edit-presets", |s| editing(s, edit::Tab::Presets, |_| {})),
    ("edit-models", |s| editing(s, edit::Tab::Models, |_| {})),
    ("edit-midi", |s| editing(s, edit::Tab::Midi, |_| {})),
    ("edit-asking", |s| {
        editing(s, edit::Tab::Presets, |e| {
            e.asking = Some((
                undertone_editor::session::Write::Save(3),
                "This replaces sound 04, “AMBIENT”, which is still the factory sound, with the sound on the pedal now."
                    .into(),
            ))
        })
    }),
    ("edit-opening", |s| {
        editing(s, edit::Tab::Sound, |e| {
            e.view = None;
            e.stage = edit::Stage::Opening(0.4);
        })
    }),
    ("menu", |s| {
        s.asks = true;
        s.screen = Screen::new("how can undertone help?", &["Have your pedal and its USB cable ready."]).choices(&[
            ("rescue", "fix a pedal that will not start"),
            ("install", "put gamut on my pedal"),
            ("check", "check my pedal"),
        ]);
    }),
    ("menu-gamut", |s| {
        s.asks = true;
        s.pedal = Pedal::Gamut("Gamut 1.0b1".into());
        s.screen = Screen::new("how can undertone help?", &["Have your pedal and its USB cable ready."]).choices(&[
            ("rescue", "fix a pedal that will not start"),
            ("install", "put gamut on my pedal"),
            ("check", "check my pedal"),
            ("update", "update gamut on my running pedal"),
        ]);
    }),
    ("update-ready", |s| {
        s.asks = true;
        s.pedal = Pedal::Official("the official firmware 016".into());
        s.screen = Screen::new(
            "replace the software?",
            &[
                "Your pedal runs the official firmware 016.",
                "Undertone will put PocketX_942.fwsc on it.",
                "This replaces the software on your pedal. Continue?",
            ],
        )
        .choices(&[("no", "no, stop here"), ("yes", "yes, replace it")]);
    }),
    ("hold", |s| {
        let mut sc = Screen::new(
            "hold the three lit buttons",
            &[
                "Switch your pedal off. Hold HOME, PUSH and the right",
                "footswitch, switch it on, and hold until it says RECOVERY.",
            ],
        )
        .pedal();
        sc.status = Some(Status::Spin("looking for your pedal…".into()));
        sc.warn = vec!["Hold all three until its screen says RECOVERY.".into()];
        sc.foot = Foot::Wait;
        s.screen = sc;
    }),
    ("writing", |s| {
        let mut sc = Screen::new(
            "fixing your pedal",
            &[
                "Unplug your pedal, then plug it back in.",
                "Then leave the cable alone until undertone finishes.",
            ],
        );
        sc.status = Some(Status::Bar("updating your pedal".into(), 0.42));
        sc.foot = Foot::Busy;
        s.screen = sc;
    }),
    ("confirm", |s| {
        s.asks = true;
        s.screen = Screen::new(
            "replace the software?",
            &[
                "This replaces the software on your pedal.",
                "A copy of what is on it now is saved first. Continue?",
            ],
        )
        .choices(&[("no", "no, stop here"), ("yes", "yes, replace it")]);
    }),
];

fn main() {
    let app = App::new(AppSpec::<State> {
        scenes: SCENES,
        on_key: Some(on_key),
        min_size: Some((560.0, 520.0)),
        ..AppSpec::new("Undertone", (640.0, 600.0), State::default, view)
    });
    let handle = app.handle();
    let own = handle.clone();
    handle.update(move |s, _| s.handle = Some(own));
    let (tx, answers) = channel::<Answer>();
    handle.update(move |s, _| s.answers = Some(tx));
    // the first look is at once; a later one when the person asks
    let (look, looks) = channel::<()>();
    // a picture of a named scene shows that scene's pedal, not the one on this computer
    if !std::env::args().any(|a| a == "--snap") {
        let _ = look.send(());
    }
    handle.update(move |s, _| s.looks = Some(look));
    let status = handle.clone();
    std::thread::spawn(move || {
        while looks.recv().is_ok() {
            let found = helper::find().map_or(Pedal::None, |program| pedal::read(&program));
            status.update(move |s, _| s.pedal = found);
        }
    });
    let window = handle.clone();
    std::thread::spawn(move || {
        let launcher: Box<dyn Launcher> = match helper::find() {
            Ok(exe) => Box::new(helper::Undertone::new(exe)),
            Err(e) => Box::new(helper::Missing(e)),
        };
        let mut show = |event| window.update(move |s, _| s.show(event));
        let ended = session::control(launcher.as_ref(), &answers, &mut show);
        if let Err(e) = ended {
            eprintln!("Undertone: {e}");
        }
        window.quit();
    });
    app.run();
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use rune::{Env, Runtime};

    use super::*;

    fn window(screen: Screen, asks: bool) -> (Runtime<State>, Receiver<Answer>) {
        let (tx, rx) = channel();
        let state = State {
            seq: 9,
            asks,
            screen,
            answers: Some(tx),
            ..State::default()
        };
        let mut rt = Runtime::new(
            state,
            view,
            (640.0, 600.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        (rt, rx)
    }

    fn tap(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key} on the screen"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn confirm() -> Screen {
        Screen::new("replace the software?", &["A copy is saved first."])
            .choices(&[("no", "no, stop here"), ("yes", "yes, replace it")])
    }

    #[test]
    fn look_again_asks_for_a_new_look_and_not_while_the_pedal_is_written() {
        let (mut rt, _) = window(confirm(), true);
        let (looks, asked) = channel();
        rt.state.looks = Some(looks);
        rt.state.pedal = Pedal::None;
        tap(&mut rt, "look-again");
        assert_eq!(asked.try_iter().count(), 1);
        assert_eq!(rt.state.pedal, Pedal::Looking);

        let mut writing = confirm();
        writing.foot = Foot::Busy;
        let (mut rt, _) = window(writing, false);
        let (looks, asked) = channel();
        rt.state.looks = Some(looks);
        rt.state.pedal = Pedal::Gamut("Gamut 1.0b1".into());
        tap(&mut rt, "look-again");
        assert_eq!(
            asked.try_iter().count(),
            0,
            "the pedal's MIDI ports are in use during a write"
        );
        assert_eq!(rt.state.pedal, Pedal::Gamut("Gamut 1.0b1".into()));
    }

    #[test]
    fn a_tap_on_a_choice_answers_the_screen_by_its_number_once() {
        let (mut rt, answers) = window(confirm(), true);
        tap(&mut rt, "choice-yes");
        tap(&mut rt, "choice-yes");
        assert_eq!(answers.try_iter().collect::<Vec<_>>(), [(9, "yes".to_string())]);
    }

    #[test]
    fn a_screen_that_only_updates_takes_no_choice() {
        let mut screen = confirm();
        screen.foot = Foot::Busy;
        let (mut rt, answers) = window(screen, false);
        tap(&mut rt, "choice-yes");
        assert_eq!(answers.try_iter().count(), 0);
    }

    #[test]
    fn the_wait_for_the_pedal_can_be_stopped_and_the_write_cannot() {
        let mut waiting = Screen::new("fix your pedal", &["Hold the buttons."]).pedal();
        waiting.status = Some(Status::Spin("looking for your pedal…".into()));
        waiting.foot = Foot::Wait;
        let (mut rt, answers) = window(waiting, false);
        tap(&mut rt, "choice-back");
        assert_eq!(answers.try_iter().collect::<Vec<_>>(), [(9, "back".to_string())]);

        let mut writing = Screen::new("fixing your pedal", &["Leave the cable alone."]);
        writing.status = Some(Status::Bar("updating your pedal".into(), 0.4));
        writing.foot = Foot::Busy;
        let (mut rt, answers) = window(writing, false);
        assert!(rt.find("choice-back").is_none(), "no back while the pedal is written");
        rt.state.answer("back");
        assert_eq!(answers.try_iter().count(), 0, "not by Esc either");
    }

    fn editor_window() -> (Runtime<State>, std::sync::mpsc::Receiver<editwork::Cmd>) {
        let (to, rx) = channel();
        let mut s = State::default();
        editing(&mut s, edit::Tab::Sound, |e| {
            if let Some(v) = &mut e.view {
                v.state.focus = 0;
            }
        });
        s.edit.as_mut().expect("editor open").to = to;
        s.screen = Screen::new("how can undertone help?", &[]);
        let mut rt = Runtime::new(
            s,
            view,
            (640.0, 600.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        (rt, rx)
    }

    #[test]
    fn a_setting_stepped_is_shown_at_once_and_sent_to_the_pedal() {
        let (mut rt, sent) = editor_window();
        tap(&mut rt, "more-0-1");
        let shown = rt
            .state
            .edit
            .as_ref()
            .and_then(|e| e.view.as_ref())
            .map(|v| v.state.preset.p[0][1]);
        assert_eq!(shown, Some(34), "the sample's setting is 33");
        let cmds: Vec<_> = sent.try_iter().collect();
        assert!(matches!(cmds.as_slice(), [editwork::Cmd::Param(0, 1, 34)]), "{cmds:?}");
    }

    #[test]
    fn saving_a_sound_asks_first_and_only_the_yes_on_the_card_writes() {
        use undertone_editor::session::Write;
        let (mut rt, sent) = editor_window();
        tap(&mut rt, "save-here");
        assert!(matches!(
            sent.try_iter().collect::<Vec<_>>().as_slice(),
            [editwork::Cmd::Ask(Write::Save(0))]
        ));
        // the worker answers with the question; the window shows it and nothing is written yet
        rt.update(|s, _| {
            s.editor_says(editwork::Update::Asking(
                Write::Save(0),
                "This replaces sound 01.".into(),
            ))
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("asking").is_some());
        tap(&mut rt, "ask-no");
        assert!(matches!(
            sent.try_iter().collect::<Vec<_>>().as_slice(),
            [editwork::Cmd::Cancel]
        ));
        rt.update(|s, _| {
            s.editor_says(editwork::Update::Asking(
                Write::Save(0),
                "This replaces sound 01.".into(),
            ))
        });
        rt.frame(1.0 / 60.0);
        tap(&mut rt, "ask-yes");
        assert!(matches!(
            sent.try_iter().collect::<Vec<_>>().as_slice(),
            [editwork::Cmd::Yes(Write::Save(0))]
        ));
        assert!(rt.state.edit.as_ref().is_some_and(|e| e.asking.is_none()));
    }

    #[test]
    fn playing_another_sound_with_unsaved_changes_asks_before_dropping_them() {
        let (mut rt, sent) = editor_window();
        tap(&mut rt, "tab-presets");
        tap(&mut rt, "play-3");
        assert_eq!(
            sent.try_iter().count(),
            0,
            "the changes are not dropped before the person agrees"
        );
        tap(&mut rt, "leave-yes");
        assert!(matches!(
            sent.try_iter().collect::<Vec<_>>().as_slice(),
            [editwork::Cmd::Select(3)]
        ));
    }

    #[test]
    fn leaving_the_editor_frees_the_pedal_and_the_guide_looks_again() {
        let (mut rt, sent) = editor_window();
        let (looks, asked) = channel();
        rt.update(|s, _| s.looks = Some(looks));
        tap(&mut rt, "edit-back");
        assert!(rt.state.edit.is_none());
        assert!(matches!(
            sent.try_iter().collect::<Vec<_>>().as_slice(),
            [editwork::Cmd::Close]
        ));
        assert_eq!(asked.try_iter().count(), 1);
    }
}
