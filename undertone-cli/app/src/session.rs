// SPDX-License-Identifier: GPL-3.0-only
//! The app's side of `undertone --serve`: it listens on this computer, starts the helper (as the person, or as an
//! administrator through the system's password dialog), accepts the one connection that says the token, and passes each
//! screen to the window and each answer back. The helper connects out, so only the app it was started by can answer it.
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use crate::look::{Foot, Screen, Status};
use crate::wire::{End, Say, answer_line};

/// How the helper is started.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    /// The menu, as the person: nothing here reaches the pedal.
    Menu,
    /// A task, as an administrator: the system asks for the password first.
    Admin(String),
}

/// How a started helper ended, when it ended before it spoke.
#[derive(Clone, Debug, PartialEq)]
pub enum Exit {
    /// The person closed the password dialog.
    Cancelled,
    Failed(String),
}

/// A helper that was started.
pub trait Helper {
    /// None while it runs.
    fn exited(&mut self) -> Option<Exit>;
}

pub trait Launcher {
    fn launch(&self, start: &Start, addr: &str, token: &str) -> std::io::Result<Box<dyn Helper>>;
}

/// What the window is told.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A screen. `asks`: it waits for an answer to `seq`; else it only updates while a tool works.
    Screen { seq: u64, screen: Screen, asks: bool },
}

/// An answer from the window: the number of the screen it answers and the key.
pub type Answer = (u64, String);

#[derive(Debug, PartialEq)]
pub enum Ended {
    End(End),
    /// The helper ended before it said hello.
    Unreached(Exit),
    /// The connection closed with no `end`.
    Lost,
}

/// 128 random bits as hex, from the system.
pub fn random_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// One helper, from its start to its end. Answers arrive on `answers`; each one is passed on as it comes.
pub fn run(
    launcher: &dyn Launcher,
    start: &Start,
    token: &str,
    answers: &Receiver<Answer>,
    show: &mut dyn FnMut(Event),
) -> std::io::Result<Ended> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?.to_string();
    // a helper that cannot be started is told on a screen, as one that stops, not by closing the window
    let mut helper = match launcher.launch(start, &addr, token) {
        Ok(helper) => helper,
        Err(e) => return Ok(Ended::Unreached(Exit::Failed(e.to_string()))),
    };
    let reader = loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(reader) = greeted(stream, token) {
                    break reader;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if let Some(exit) = helper.exited() {
                    return Ok(Ended::Unreached(exit));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => return Err(e),
        }
    };
    // one connection per token: nothing else can reach the app's answers after the helper
    drop(listener);
    let mut out = reader.get_ref().try_clone()?;
    let (says_tx, says) = mpsc::channel::<Say>();
    std::thread::spawn(move || {
        for line in reader.lines().map_while(Result::ok) {
            match Say::from_line(&line) {
                Ok(say) => {
                    if says_tx.send(say).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    loop {
        match says.recv_timeout(Duration::from_millis(30)) {
            Ok(Say::Ask(seq, screen)) => show(Event::Screen {
                seq,
                screen,
                asks: true,
            }),
            Ok(Say::Show(seq, screen)) => show(Event::Screen {
                seq,
                screen,
                asks: false,
            }),
            Ok(Say::End(end)) => return Ok(Ended::End(end)),
            Ok(Say::Hello { .. }) => return Ok(Ended::Lost),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(Ended::Lost),
        }
        while let Ok((seq, key)) = answers.try_recv() {
            let _ = writeln!(out, "{}", answer_line(seq, &key)).and_then(|()| out.flush());
        }
    }
}

/// The reader of the stream, when its first line is a hello with this token; any other connection is closed. The
/// reader goes on with the stream: it may already hold what the helper said after hello.
fn greeted(stream: TcpStream, token: &str) -> Option<BufReader<TcpStream>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    match Say::from_line(line.trim_end()) {
        Ok(Say::Hello { token: t, .. }) if constant_time_eq(t.as_bytes(), token.as_bytes()) => {
            reader.get_ref().set_read_timeout(None).ok()?;
            Some(reader)
        }
        _ => None,
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// A screen the app itself shows, with choices it answers itself: the password dialog was closed, the helper stopped.
pub fn local(title: &str, lines: &[&str], choices: &[(&str, &str)], problem: bool) -> Screen {
    let mut s = Screen::new(title, lines).choices(choices);
    s.problem = problem;
    s
}

pub fn starting() -> Screen {
    let mut s = Screen::new("starting undertone", &["One moment."]);
    s.status = Some(Status::Spin("starting".into()));
    s.foot = Foot::Busy;
    s
}

/// The window's screens between helpers, and the controller's loop over them.
pub fn control(
    launcher: &dyn Launcher,
    answers: &Receiver<Answer>,
    show: &mut dyn FnMut(Event),
) -> std::io::Result<()> {
    let mut start = Start::Menu;
    let mut local_seq = 1u64 << 62;
    let mut ask = |screen: Screen, show: &mut dyn FnMut(Event)| -> Option<String> {
        local_seq += 1;
        while answers.try_recv().is_ok() {}
        show(Event::Screen {
            seq: local_seq,
            screen,
            asks: true,
        });
        loop {
            match answers.recv() {
                Ok((seq, key)) if seq == local_seq => return Some(key),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    };
    loop {
        let token = random_token()?;
        let ended = run(launcher, &start, &token, answers, show)?;
        let key = match ended {
            Ended::End(End {
                restart: Some(task), ..
            }) => {
                start = Start::Admin(task);
                continue;
            }
            Ended::End(end) => {
                let mut lines: Vec<String> = end.lines.clone();
                if let Some(b) = &end.backup {
                    lines.push(format!("copy of your pedal: {b}"));
                }
                let mut screen = local(
                    if end.code == 0 { "all done" } else { "undertone stopped" },
                    &lines.iter().map(String::as_str).collect::<Vec<_>>(),
                    &[("menu", "start over"), ("quit", "close undertone")],
                    end.code != 0,
                );
                screen.finished = end.code == 0;
                ask(screen, show)
            }
            Ended::Unreached(Exit::Cancelled) => ask(
                local(
                    "undertone needs your password",
                    &[
                        "Nothing was sent to your pedal.",
                        "Only an administrator may take the pedal's USB disk.",
                    ],
                    &[
                        ("retry", "enter my password"),
                        ("menu", "back to the start"),
                        ("quit", "close undertone"),
                    ],
                    true,
                ),
                show,
            ),
            Ended::Unreached(Exit::Failed(why)) => ask(
                local(
                    "undertone could not start",
                    &[why.as_str(), "Nothing was sent to your pedal."],
                    &[("menu", "back to the start"), ("quit", "close undertone")],
                    true,
                ),
                show,
            ),
            Ended::Lost => ask(
                local(
                    "undertone stopped",
                    &[
                        "If your pedal was being updated, start undertone again: it continues where it stopped.",
                        "A copy of your pedal is saved in the folder OpenPocket-rescue in your home folder.",
                    ],
                    &[("menu", "start over"), ("quit", "close undertone")],
                    true,
                ),
                show,
            ),
        };
        match key.as_deref() {
            Some("retry") => {}
            Some("menu") => start = Start::Menu,
            _ => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// One helper of a script: what it says, and the lines it was answered with, or a helper that never spoke.
    enum Act {
        Says(Vec<Say>),
        Ends(Exit),
    }

    struct Quiet;

    impl Helper for Quiet {
        fn exited(&mut self) -> Option<Exit> {
            None
        }
    }

    struct Gone(Option<Exit>);

    impl Helper for Gone {
        fn exited(&mut self) -> Option<Exit> {
            self.0.take()
        }
    }

    /// Launches the helpers of a script in turn, each one a thread that connects as `undertone --serve` does.
    struct Script {
        acts: Mutex<Vec<Act>>,
        started: Arc<Mutex<Vec<Start>>>,
        answered: Arc<Mutex<Vec<String>>>,
    }

    impl Script {
        fn new(acts: Vec<Act>) -> Script {
            Script {
                acts: Mutex::new(acts.into_iter().rev().collect()),
                started: Arc::default(),
                answered: Arc::default(),
            }
        }
    }

    impl Launcher for Script {
        fn launch(&self, start: &Start, addr: &str, token: &str) -> std::io::Result<Box<dyn Helper>> {
            self.started.lock().unwrap().push(start.clone());
            match self.acts.lock().unwrap().pop().expect("the script has another helper") {
                Act::Ends(exit) => Ok(Box::new(Gone(Some(exit)))),
                Act::Says(says) => {
                    let (addr, token, answered) = (addr.to_string(), token.to_string(), self.answered.clone());
                    std::thread::spawn(move || {
                        let mut stream = TcpStream::connect(addr).unwrap();
                        let mut replies = BufReader::new(stream.try_clone().unwrap());
                        let hello = Say::Hello { token, kit: "3".into() };
                        writeln!(stream, "{}", hello.to_line()).unwrap();
                        for say in says {
                            writeln!(stream, "{}", say.to_line()).unwrap();
                            if matches!(say, Say::Ask(..)) {
                                let mut line = String::new();
                                replies.read_line(&mut line).unwrap();
                                answered.lock().unwrap().push(line.trim().to_string());
                            }
                        }
                    });
                    Ok(Box::new(Quiet))
                }
            }
        }
    }

    fn confirm() -> Screen {
        Screen::new("replace the software?", &["A copy is saved first."])
            .choices(&[("no", "no, stop here"), ("yes", "yes, replace it")])
    }

    fn done(restart: Option<&str>, code: i32) -> Say {
        Say::End(End {
            code,
            lines: vec!["Done.".into()],
            backup: Some("/Users/ana/OpenPocket-rescue/blackbox-20261202-101500.dump.bin".into()),
            restart: restart.map(str::to_string),
            stopped: false,
        })
    }

    #[test]
    fn a_screen_reaches_the_window_and_the_answer_goes_back_with_its_number() {
        let script = Script::new(vec![Act::Says(vec![Say::Ask(7, confirm()), done(None, 0)])]);
        let (tx, answers) = mpsc::channel();
        tx.send((7, "yes".to_string())).unwrap();
        let mut shown = vec![];
        let ended = run(&script, &Start::Menu, "feed", &answers, &mut |e| shown.push(e)).unwrap();
        assert_eq!(
            shown,
            [Event::Screen {
                seq: 7,
                screen: confirm(),
                asks: true
            }]
        );
        assert!(matches!(ended, Ended::End(End { code: 0, .. })));
        assert_eq!(*script.answered.lock().unwrap(), [r#"{"answer":"yes","seq":7}"#]);
    }

    #[test]
    fn a_connection_that_says_another_token_is_closed_and_the_helper_is_still_taken() {
        struct Intruder(Script, Mutex<Option<std::thread::JoinHandle<()>>>);
        impl Launcher for Intruder {
            fn launch(&self, start: &Start, addr: &str, token: &str) -> std::io::Result<Box<dyn Helper>> {
                let to = addr.to_string();
                let stranger = std::thread::spawn(move || {
                    let mut stream = TcpStream::connect(to).unwrap();
                    let line = Say::Hello {
                        token: "not-the-token".into(),
                        kit: "3".into(),
                    }
                    .to_line();
                    writeln!(stream, "{line}").unwrap();
                    // the app closes it: a read ends with no bytes, or with a reset when it closed with the hello unread
                    let mut rest = String::new();
                    match BufReader::new(stream).read_line(&mut rest) {
                        Ok(n) => assert_eq!((n, rest.as_str()), (0, ""), "closed, nothing sent"),
                        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset),
                    }
                });
                *self.1.lock().unwrap() = Some(stranger);
                self.0.launch(start, addr, token)
            }
        }
        let launcher = Intruder(Script::new(vec![Act::Says(vec![done(None, 0)])]), Mutex::new(None));
        let (_tx, answers) = mpsc::channel();
        let ended = run(&launcher, &Start::Menu, "feed", &answers, &mut |_| {}).unwrap();
        assert!(matches!(ended, Ended::End(_)));
        launcher.1.lock().unwrap().take().unwrap().join().unwrap();
    }

    #[test]
    fn a_closed_password_dialog_is_told_and_try_again_asks_for_the_password_again() {
        let script = Script::new(vec![
            Act::Says(vec![
                Say::Ask(
                    1,
                    Screen::new("how can undertone help?", &[]).choices(&[("rescue", "fix")]),
                ),
                done(Some("rescue"), 0),
            ]),
            Act::Ends(Exit::Cancelled),
            Act::Says(vec![done(None, 0)]),
        ]);
        let (tx, answers) = mpsc::channel();
        tx.send((1, "rescue".to_string())).unwrap();
        let mut titles = vec![];
        let reply = tx.clone();
        control(&script, &answers, &mut |Event::Screen { seq, screen, .. }| {
            titles.push(screen.title.clone());
            match screen.title.as_str() {
                "undertone needs your password" => reply.send((seq, "retry".into())).unwrap(),
                "all done" => reply.send((seq, "quit".into())).unwrap(),
                _ => {}
            }
        })
        .unwrap();
        assert_eq!(
            titles,
            ["how can undertone help?", "undertone needs your password", "all done"]
        );
        assert_eq!(
            *script.started.lock().unwrap(),
            [
                Start::Menu,
                Start::Admin("rescue".into()),
                Start::Admin("rescue".into())
            ]
        );
    }

    #[test]
    fn a_helper_that_hangs_up_with_no_end_is_told_with_the_resume_words() {
        let script = Script::new(vec![Act::Says(vec![]), Act::Says(vec![])]);
        let (tx, answers) = mpsc::channel();
        let reply = tx.clone();
        let mut lines = vec![];
        let mut seen = 0;
        control(&script, &answers, &mut |Event::Screen { seq, screen, .. }| {
            seen += 1;
            lines.extend(screen.lines.clone());
            reply
                .send((seq, if seen == 1 { "menu" } else { "quit" }.into()))
                .unwrap();
        })
        .unwrap();
        assert!(
            lines.iter().any(|l| l.contains("continues where it stopped")),
            "{lines:?}"
        );
        assert_eq!(
            script.started.lock().unwrap().len(),
            2,
            "start over goes back to the menu"
        );
    }

    #[test]
    fn a_program_that_cannot_be_started_is_told_on_a_screen_and_the_window_stays() {
        let (tx, answers) = mpsc::channel();
        let mut shown = vec![];
        control(
            &crate::helper::Missing("the undertone program is missing from the app".into()),
            &answers,
            &mut |Event::Screen { seq, screen, .. }| {
                shown.push((screen.title.clone(), screen.lines.clone()));
                tx.send((seq, "quit".into())).unwrap();
            },
        )
        .unwrap();
        assert_eq!(
            shown,
            [(
                "undertone could not start".to_string(),
                [
                    "the undertone program is missing from the app",
                    "Nothing was sent to your pedal."
                ]
                .map(String::from)
                .to_vec()
            )]
        );
    }

    /// The window's whole path with the real program: `UNDERTONE_SIM_HELPER=../target/debug/undertone cargo test
    /// -- --ignored`, the program built with `--features sim` and run with UNDERTONE_SIM=rescue, so that its pedal is
    /// the protocol library's simulated one.
    #[test]
    #[ignore = "needs the program built with --features sim: see the comment"]
    fn the_window_walks_a_rescue_with_the_real_program_on_a_simulated_pedal() {
        let exe = std::env::var("UNDERTONE_SIM_HELPER").expect("UNDERTONE_SIM_HELPER names the program");
        // the helper reads it when it starts; no other test here starts one
        unsafe { std::env::set_var("UNDERTONE_SIM", "rescue") };
        let launcher = crate::helper::Undertone::new(exe.into());
        let (tx, answers) = mpsc::channel();
        let mut titles = vec![];
        let mut lines = vec![];
        control(&launcher, &answers, &mut |Event::Screen { seq, screen, asks }| {
            titles.push(screen.title.clone());
            lines.extend(screen.lines.clone());
            let key = match screen.title.as_str() {
                "how can undertone help?" => "rescue",
                "fix your pedal" | "your pedal can be fixed" => "go",
                "replace the software?" => "yes",
                "your pedal is fixed" => "done",
                _ if asks => "quit",
                _ => return,
            };
            tx.send((seq, key.into())).unwrap();
        })
        .unwrap();
        assert!(titles.contains(&"your pedal is fixed".to_string()), "{titles:?}");
        assert_eq!(titles.last().map(String::as_str), Some("all done"), "{titles:?}");
        assert!(lines.iter().any(|l| l.contains("copy of your pedal")), "{lines:?}");
    }
}
