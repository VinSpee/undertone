// SPDX-License-Identifier: GPL-3.0-only
//! The guided screens for the Undertone app: `undertone --serve ADDR --token TOKEN`. The app listens on the local
//! machine and starts this program, which connects out, so that nothing but the app it was started by can answer it,
//! and says the token first. The same `Guide` runs, behind a view that sends each screen as one JSON line (`wire.rs`)
//! and reads the person's choice back; the protocol, the checks and every rule of DESIGN.md are the same code as in
//! the terminal. A write still needs the guide's "replace the software?" screen answered "yes" in this run.
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use undertone_protocol::exit;

use super::guide::{Log, View, WorkFn};
use super::look::{Caps, Depth, Foot, Screen, Status};
use super::progress::{Phase, Progress, REFUSED};
use super::term::HINT_AFTER;
use super::wire::{End, Say, answer_from_line};
use crate::run::Outcome;

/// How often a running tool's screen is looked at again, and how long the view waits for an answer in between.
const TICK: Duration = Duration::from_millis(120);
/// "found it" stays on the screen this long, as in the terminal view.
const FOUND_STAYS: Duration = Duration::from_millis(800);

pub struct ServeView {
    out: TcpStream,
    answers: mpsc::Receiver<(u64, String)>,
    caps: Caps,
    /// The number of the screen waiting for an answer, or of the run under way.
    seq: u64,
    note: Vec<String>,
    /// How long a running tool's screen waits for an answer before it is looked at again.
    pub tick: Duration,
}

impl ServeView {
    /// Connects to the app and says who it is. Only a loopback address is taken: the helper may be an administrator.
    pub fn connect(addr: &str, token: &str, kit: &str) -> Result<ServeView, String> {
        let addr: SocketAddr = addr.parse().map_err(|_| format!("`{addr}` is not an address"))?;
        if !addr.ip().is_loopback() {
            return Err(format!("{addr} is not on this computer"));
        }
        let out = TcpStream::connect_timeout(&addr, Duration::from_secs(10))
            .map_err(|e| format!("cannot reach the app: {e}"))?;
        let reader = BufReader::new(out.try_clone().map_err(|e| e.to_string())?);
        let (tx, answers) = mpsc::channel();
        std::thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if let Some(answer) = answer_from_line(&line) {
                    let _ = tx.send(answer);
                }
            }
        });
        let mut view = ServeView {
            out,
            answers,
            caps: Caps {
                depth: Depth::TrueColor,
                theme: None,
                unicode: true,
                motion: false,
            },
            seq: 0,
            note: vec![],
            tick: TICK,
        };
        view.send(&Say::Hello {
            token: token.into(),
            kit: kit.into(),
        });
        Ok(view)
    }

    /// A message that cannot be sent means the app is gone: the guide goes on to its next question, which ends it.
    fn send(&mut self, say: &Say) {
        let _ = writeln!(self.out, "{}", say.to_line()).and_then(|()| self.out.flush());
    }

    /// The app's answer to the screen numbered `seq`, if it comes within `wait`. Answers to other screens are dropped.
    fn answer(&self, seq: u64, wait: Option<Duration>) -> Result<Option<String>, ()> {
        let deadline = wait.map(|w| Instant::now() + w);
        loop {
            let got = match deadline {
                None => self.answers.recv().map_err(|_| ())?,
                Some(d) => match self.answers.recv_timeout(d.saturating_duration_since(Instant::now())) {
                    Ok(a) => a,
                    Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
                },
            };
            if got.0 == seq {
                return Ok(Some(got.1));
            }
        }
    }

    pub fn end(&mut self, end: End) {
        self.send(&Say::End(end));
    }
}

impl View for ServeView {
    /// The app raises the system's own dialog and starts this program again with `--start`.
    fn elevates(&self) -> bool {
        true
    }

    fn resume_note(&mut self, note: Vec<String>) {
        self.note = note;
    }

    fn ask(&mut self, screen: &Screen) -> String {
        self.seq += 1;
        let seq = self.seq;
        self.send(&Say::Ask(seq, screen.clone()));
        loop {
            match self.answer(seq, None) {
                Ok(Some(k)) if k == "back" || k == "quit" || screen.choices.iter().any(|(c, _)| *c == k) => return k,
                Ok(_) => {}
                Err(()) => return "quit".into(),
            }
        }
    }

    fn work(&mut self, screen: &Screen, job: WorkFn, log: &mut Log, write: bool, hint: &[String]) -> Outcome {
        self.seq += 1;
        let seq = self.seq;
        let mut progress = Progress::new(write);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<String>();
        let worker = {
            let stop = stop.clone();
            std::thread::spawn(move || job(&mut |m| drop(tx.send(m.to_string())), stop))
        };
        let started = Instant::now();
        let (mut found_at, mut asked, mut refused, mut sent) = (None::<Instant>, None::<String>, false, None::<Screen>);
        let mut app_gone = false;
        loop {
            let mut done = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => {
                        log.write(&line);
                        let was = progress.phase;
                        progress.feed(&line);
                        if progress.phase == Phase::Found && was != Phase::Found {
                            found_at = Some(Instant::now());
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        done = true;
                        break;
                    }
                }
            }
            if done {
                break;
            }
            let under_way = write && progress.phase != Phase::Looking;
            let waiting = matches!(progress.phase, Phase::Looking | Phase::Again) && !under_way;
            let status = if progress.phase == Phase::Writing {
                Status::Bar(progress.sentence(&self.caps), progress.fraction())
            } else if found_at.is_some_and(|t| t.elapsed() < FOUND_STAYS) {
                Status::Ok(Phase::Found.words().into())
            } else {
                Status::Spin(progress.sentence(&self.caps))
            };
            let warn = if refused && under_way {
                vec![REFUSED.to_string()]
            } else if waiting && started.elapsed().as_secs_f64() > HINT_AFTER {
                hint.to_vec()
            } else {
                vec![]
            };
            let shown = Screen {
                status: Some(status),
                warn,
                choices: vec![],
                foot: if waiting { Foot::Wait } else { Foot::Busy },
                ..screen.clone()
            };
            if sent.as_ref() != Some(&shown) {
                self.send(&Say::Show(seq, shown.clone()));
                sent = Some(shown);
            }
            match self.answer(seq, Some(self.tick)) {
                Ok(Some(k)) if k == "back" || k == "quit" => {
                    if under_way {
                        // the write goes on: leaving now could stop the pedal halfway
                        refused = true;
                    } else if waiting && !stop.load(Ordering::SeqCst) {
                        asked = Some(k);
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                Ok(_) => {}
                // The app is gone. A wait for the pedal ends; a write under way goes on to its end.
                Err(()) if !app_gone => {
                    app_gone = true;
                    if !under_way {
                        stop.store(true, Ordering::SeqCst);
                        asked = Some("quit".into());
                    }
                }
                Err(()) => std::thread::sleep(self.tick),
            }
        }
        let mut o = worker
            .join()
            .unwrap_or_else(|_| Outcome::failed(&undertone_protocol::Error::Setup("the tool stopped".into())));
        if o.code == exit::STOPPED
            && let Some(k) = asked
        {
            o.text = k;
        }
        o
    }
}
