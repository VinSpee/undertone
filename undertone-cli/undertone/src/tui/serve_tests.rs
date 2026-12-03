// SPDX-License-Identifier: GPL-3.0-only
//! `undertone --serve` end to end over a real local connection: the guide runs on a thread against the protocol's
//! simulated pedal, and the test plays the Undertone app on the other end of the socket.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use super::look::{Foot, Screen};
use super::serve::ServeView;
use super::tests::{Bed, Flow, R, U, bed, dark, flow, on_v23};
use super::wire::{End, Say, answer_line};

const TOKEN: &str = "0123abcd";

/// What a run showed and did.
struct Ran {
    /// The title of every screen that asked, in order.
    titles: Vec<String>,
    /// The last screen that asked.
    last: Option<Screen>,
    end: End,
    /// The person said "yes" to the "replace the software?" screen of this run.
    said_yes: bool,
    writes: usize,
    erases: usize,
    flash_changed: bool,
}

/// Runs `start` of the guide against `flow`, answering each asking screen with what `choose` returns: the keys to send
/// for it, each flagged when it is sent as an answer to the screen before (a click on a screen that has gone).
fn drive(
    name: &'static str,
    flow: Flow,
    start: &'static str,
    mut choose: impl FnMut(&Screen) -> Vec<(bool, String)>,
) -> Ran {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let helper = std::thread::spawn(move || {
        let Bed { world, pedal, root, .. } = bed(name, &flow);
        let before = pedal.lock().flash.clone();
        let mut view = ServeView::connect(&addr, TOKEN, crate::kit::version()).unwrap();
        view.tick = std::time::Duration::from_millis(2);
        super::serve_in(&mut view, world, start);
        let p = pedal.lock();
        let ran = (p.writes().len(), p.erases().len(), p.flash != before);
        let _ = std::fs::remove_dir_all(root);
        ran
    });
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_millis(400)))
        .unwrap();
    let mut out = stream.try_clone().unwrap();
    let mut lines = BufReader::new(stream).lines();
    let hello = Say::from_line(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(
        hello,
        Say::Hello {
            token: TOKEN.into(),
            kit: crate::kit::version().into()
        }
    );
    let (mut titles, mut said_yes, mut waiting, mut last) = (vec![], false, None::<u64>, None);
    let end = loop {
        let Some(line) = lines.next() else {
            panic!("the helper hung up before its end");
        };
        let line = match line {
            Ok(line) => line,
            // a person who has waited a while for a pedal that has not come presses back
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                if let Some(seq) = waiting.take() {
                    let _ = writeln!(out, "{}", answer_line(seq, "back"));
                }
                continue;
            }
            Err(e) => panic!("{e}"),
        };
        match Say::from_line(&line).unwrap() {
            Say::Ask(seq, screen) => {
                titles.push(screen.title.clone());
                last = Some(screen.clone());
                for (stale, key) in choose(&screen) {
                    let at = if stale { seq - 1 } else { seq };
                    said_yes |= !stale
                        && key == "yes"
                        && screen.choices.iter().any(|(k, _)| k == "yes")
                        && screen.title == "replace the software?";
                    let _ = writeln!(out, "{}", answer_line(at, &key));
                }
            }
            Say::Show(seq, screen) => waiting = (screen.foot == Foot::Wait).then_some(seq),
            Say::End(end) => break end,
            Say::Hello { .. } => panic!("a second hello"),
        }
    };
    let (writes, erases, flash_changed) = helper.join().unwrap();
    Ran {
        titles,
        last,
        end,
        said_yes,
        writes,
        erases,
        flash_changed,
    }
}

fn keys(script: &'static [&'static str]) -> impl FnMut(&Screen) -> Vec<(bool, String)> {
    let mut at = 0;
    move |screen| {
        at += 1;
        let key = script[at - 1];
        assert!(
            screen.choices.iter().any(|(k, _)| k == key),
            "`{key}` is not a choice of `{}`: {:?}",
            screen.title,
            screen.choices
        );
        vec![(false, key.to_string())]
    }
}

#[test]
fn the_app_walks_a_rescue_from_the_menu_to_the_written_pedal() {
    let ran = drive(
        "serve-rescue",
        flow(dark(), &[U, U], &[]),
        "menu",
        keys(&["rescue", "go", "go", "yes", "done"]),
    );
    assert_eq!(
        ran.titles,
        [
            "how can undertone help?",
            "fix your pedal",
            "your pedal can be fixed",
            "replace the software?",
            "your pedal is fixed"
        ]
    );
    assert!(
        ran.said_yes && ran.flash_changed && ran.writes > 0 && ran.erases > 0,
        "a yes writes"
    );
    assert_eq!(ran.end.code, 0);
    assert!(
        ran.end.backup.as_deref().is_some_and(|b| b.contains("blackbox-")),
        "{:?}",
        ran.end
    );
}

#[test]
fn a_task_that_needs_the_password_ends_with_a_restart_for_the_app_to_raise() {
    let ran = drive(
        "serve-password",
        Flow {
            password: true,
            ..flow(on_v23(), &[], &[])
        },
        "menu",
        keys(&["check", "go", "go"]),
    );
    assert_eq!(ran.end.restart.as_deref(), Some("check"));
    assert!(!ran.flash_changed && ran.writes == 0 && ran.erases == 0);
}

#[test]
fn on_windows_the_app_asks_for_the_permission_and_raises_it_itself() {
    let ran = drive(
        "serve-windows",
        Flow {
            password: true,
            windows: true,
            ..flow(on_v23(), &[], &[])
        },
        "menu",
        keys(&["check", "go", "go"]),
    );
    let asked = ran.last.unwrap();
    assert_eq!(asked.title, "undertone needs your permission");
    assert!(
        asked.lines.iter().all(|l| super::look::width(l) <= super::look::WIDTH),
        "a line wraps: {:?}",
        asked.lines
    );
    assert_eq!(ran.end.restart.as_deref(), Some("check"));
    assert!(!ran.flash_changed && ran.writes == 0 && ran.erases == 0);
}

#[test]
fn a_start_after_the_password_goes_straight_to_the_task() {
    let ran = drive("serve-start", flow(on_v23(), &[R], &[]), "check", keys(&["done"]));
    assert_eq!(ran.titles, ["your pedal is checked"].map(String::from));
    assert_eq!((ran.end.code, ran.end.restart), (0, None));
}

#[test]
fn only_the_local_computer_is_connected_to() {
    for addr in ["192.0.2.7:4000", "[2001:db8::1]:4000"] {
        let e = ServeView::connect(addr, TOKEN, "3").err().unwrap();
        assert!(e.contains("not on this computer"), "{e}");
    }
    assert!(
        ServeView::connect("localhost:4000", TOKEN, "3")
            .err()
            .unwrap()
            .contains("not an address")
    );
}

/// A small fixed-seed generator: the same runs every time.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

/// Rule (undertone-cli/DESIGN.md, "An explicit answer before any write"): no erase or write reaches the pedal unless the
/// person chose "yes, replace it" in this run. The app here answers at random: any key a screen offers, back, quit,
/// "yes" on a screen that does not offer it, and, often, a second "yes" sent as an answer to the screen before. It holds
/// on the Windows route too, where the app raises the right itself.
#[test]
fn no_erase_or_write_reaches_the_pedal_unless_yes_was_chosen_in_this_run() {
    let mut rng = Lcg(0x5EED);
    let (mut wrote, mut held) = (0, 0);
    for run in 0..80 {
        let mut asked = 0;
        let ran = drive(
            "serve-property",
            Flow {
                // one run in four is on a Windows computer, whose route refuses an install and waits on the boot state only
                windows: run % 4 == 3,
                ..flow(
                    if run % 2 == 0 { dark() } else { on_v23() },
                    &[if run % 2 == 0 { U } else { R }; 8],
                    &[],
                )
            },
            "menu",
            |screen| {
                asked += 1;
                let mut keys: Vec<&str> = screen.choices.iter().map(|(k, _)| k.as_str()).collect();
                keys.extend(["back", "quit"]);
                // mostly on: the first choice (the task, then "go"), "yes" half the time it is asked
                let key = if asked > 24 {
                    "quit"
                } else if screen.title == "replace the software?" && rng.below(2) == 0 {
                    "yes"
                } else if rng.below(10) < 7 {
                    keys[0]
                } else {
                    keys[rng.below(keys.len())]
                };
                // a stale "yes" and a "yes" the screen did not offer come first; the choice itself last
                let mut sent = vec![];
                if rng.below(2) == 0 {
                    sent.push((true, "yes".into()));
                }
                if rng.below(2) == 0 {
                    sent.push((false, "yes".into()));
                }
                sent.push((false, key.to_string()));
                sent
            },
        );
        if ran.said_yes {
            wrote += 1;
        } else {
            held += 1;
            assert_eq!(
                (ran.writes, ran.erases, ran.flash_changed),
                (0, 0, false),
                "run {run}: {:?}",
                ran.titles
            );
        }
    }
    assert!(
        wrote > 3 && held > 3,
        "the runs cover both cases: {wrote} wrote, {held} held"
    );
}
