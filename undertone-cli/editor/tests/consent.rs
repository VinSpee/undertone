// SPDX-License-Identifier: GPL-3.0-only
//! The rule of the editor: nothing is written to the pedal's flash unless the person said "yes" to that very change in this
//! run. The pedal here is a stand-in that answers what the recorded session's pedal answered and counts the messages that
//! write flash (SAVE, SLOT_PUT with its commit bit, COMMIT, NAM_COMMIT, NAM_ERASE, IR_COMMIT, IR_ERASE). Random runs of
//! changes, answers and ordinary edits (seeded, so the same each time) must never move that count except by a change that
//! was answered "yes" and asked for by that same answer.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use serde_json::Value;
use undertone_editor::editor::cmd;
use undertone_editor::session::{Replace, Session, Write};
use undertone_protocol::ota::{Link, Midi, PortInfo};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// The pedal's answers by the message that asks: the first time the recorded page's pedal answered it.
fn answers() -> HashMap<Vec<u8>, Vec<u8>> {
    let all: Value = serde_json::from_str(include_str!("fixtures/editor.json")).unwrap();
    let mut out = HashMap::new();
    for op in all["sessions"][0]["ops"].as_array().unwrap() {
        let mut asked: Option<Vec<u8>> = None;
        for e in op["events"].as_array().unwrap() {
            if let Some(s) = e.get("s") {
                asked = Some(unhex(s.as_str().unwrap()));
            } else if let (Some(r), Some(q)) = (e.get("r"), asked.take()) {
                out.entry(q).or_insert_with(|| unhex(r.as_str().unwrap()));
            }
        }
    }
    out
}

/// Does this message write the pedal's flash?
fn writes_flash(m: &[u8]) -> bool {
    let (c, args) = (m[4], &m[5..m.len() - 1]);
    match c {
        cmd::SAVE | cmd::COMMIT | cmd::NAM_COMMIT | cmd::NAM_ERASE | cmd::IR_COMMIT | cmd::IR_ERASE => true,
        cmd::SLOT_PUT => args.get(1).is_some_and(|f| f & 2 != 0),
        _ => false,
    }
}

struct Port {
    answers: Rc<HashMap<Vec<u8>, Vec<u8>>>,
    flash: Rc<Cell<u32>>,
    inbox: Vec<Vec<u8>>,
    clock: Rc<Cell<u64>>,
}

impl Link for Port {
    fn send(&mut self, m: &[u8]) -> bool {
        if writes_flash(m) {
            self.flash.set(self.flash.get() + 1);
        }
        // a message the page never sent is answered "done": its status bytes read 0
        let reply = self.answers.get(m).cloned().unwrap_or_else(|| {
            let mut r = vec![0xF0, 0x7D, 0x4F, 0x50, m[4], 0, 0, 0, 0, 0xF7];
            if m[4] == cmd::STATE {
                r = m.to_vec();
            }
            r
        });
        self.inbox.push(reply);
        true
    }

    fn drain(&mut self) {}

    fn read(&mut self, ms: u64) -> Option<Vec<u8>> {
        let m = if self.inbox.is_empty() {
            None
        } else {
            Some(self.inbox.remove(0))
        };
        if m.is_none() {
            self.clock.set(self.clock.get() + ms);
        }
        m
    }

    fn lost(&self) -> bool {
        false
    }
}

struct Pedal {
    port: Rc<RefCell<Option<Port>>>,
    clock: Rc<Cell<u64>>,
    answers: Rc<HashMap<Vec<u8>, Vec<u8>>>,
    flash: Rc<Cell<u32>>,
}

impl Midi for Pedal {
    fn inputs(&mut self) -> Vec<PortInfo> {
        self.outputs()
    }

    fn outputs(&mut self) -> Vec<PortInfo> {
        vec![PortInfo {
            name: "OpenPocket".into(),
            id: 1,
            connected: true,
        }]
    }

    fn open(&mut self, _: &PortInfo, _: &PortInfo) -> Result<Box<dyn Link>, ()> {
        let _ = &self.port;
        Ok(Box::new(Port {
            answers: self.answers.clone(),
            flash: self.flash.clone(),
            inbox: vec![],
            clock: self.clock.clone(),
        }))
    }

    fn now(&self) -> u64 {
        self.clock.get()
    }

    fn sleep(&mut self, ms: u64) {
        self.clock.set(self.clock.get() + ms);
    }
}

/// xorshift64: the same numbers every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

fn some_write(r: &mut Rng) -> Write {
    let n = r.next(16) as u8;
    match r.next(6) {
        0 => Write::Save(n),
        1 => Write::Factory(n),
        2 => Write::NamWrite(n),
        3 => Write::NamErase(n),
        4 => Write::IrWrite(n),
        _ => Write::IrErase(n),
    }
}

/// What a person might type or click.
const ANSWERS: [&str; 9] = ["yes", "YES", " yes ", "no", "", "y", "yes please", "ok", "Yes"];

/// The number of messages that wrote flash, all of them after a matching "yes".
fn run(seed: u64, steps: usize) -> u32 {
    let flash = Rc::new(Cell::new(0));
    let mut pedal = Pedal {
        port: Rc::new(RefCell::new(None)),
        clock: Rc::new(Cell::new(0)),
        answers: Rc::new(answers()),
        flash: flash.clone(),
    };
    let mut s = Session::open(&mut pedal, None, &mut |_| {}).expect("the stand-in pedal answers like the recorded one");
    assert_eq!(flash.get(), 0, "opening a session writes nothing");
    let mut r = Rng(seed);
    let file = r#"[{"name":"x","on":[1,1,1,1,1,1,1,1,1,1,1,1],"type":[0,0,0,0,0,0,0,0,0,0,0,0],"p":[],"order":[0,1,2,3,4,5,6,7,8,9,10,11]}]"#;
    for _ in 0..steps {
        let before = flash.get();
        let asked = some_write(&mut r);
        let said = ANSWERS[r.next(ANSWERS.len() as u64) as usize];
        // the writer used is the one asked for, or another one: its answer was for a different change
        let used = if r.next(3) == 0 { some_write(&mut r) } else { asked };
        match r.next(8) {
            0 => {
                let _ = s.set_param(r.next(12) as u8, r.next(5) as u8, r.next(128) as u8);
            }
            1 => {
                let _ = s.set_on(r.next(12) as u8, r.next(2) == 0);
            }
            2 => {
                let _ = s.set_type(r.next(12) as u8, r.next(4) as u8);
            }
            3 => {
                let _ = s.select(r.next(52) as u8);
            }
            4 => {
                let _ = s.rename("abc");
                let _ = s.load_file(file);
                let _ = s.reorder(&[11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
                s.listen(10);
            }
            _ => {
                let Some(token) = Replace::new(asked, said) else {
                    assert_eq!(
                        flash.get(),
                        before,
                        "no \"yes\": no writer can be called, and nothing was written"
                    );
                    continue;
                };
                let mut p = |_: f64| {};
                let _ = match used {
                    Write::Save(n) => s.save(n, token),
                    Write::Factory(n) => s.factory(n, token),
                    Write::NamWrite(n) => s.nam_write(n, &vec![0; undertone_editor::nam::SLOT_BYTES], token, &mut p),
                    Write::NamErase(n) => s.nam_erase(n, token),
                    Write::IrWrite(n) => s.ir_write(n, &vec![0; undertone_editor::ir::IR_BYTES], token, &mut p),
                    Write::IrErase(n) => s.ir_erase(n, token),
                };
                if used != asked {
                    assert_eq!(flash.get(), before, "a \"yes\" to {asked:?} wrote for {used:?}");
                }
                continue;
            }
        }
        assert_eq!(
            flash.get(),
            before,
            "an edit that plays at once wrote the pedal's flash"
        );
    }
    flash.get()
}

#[test]
fn nothing_is_written_to_the_pedals_flash_without_a_yes_to_that_very_change() {
    let written: u32 = (1..=40)
        .map(|seed| run(0x9E37_79B9_7F4A_7C15 ^ (seed * 7919), 150))
        .sum();
    assert!(
        written > 100,
        "the runs wrote only {written} times: they do not reach the writers"
    );
}
