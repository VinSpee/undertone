// SPDX-License-Identifier: GPL-3.0-only
//! The rule of OPEN-7: no erase or write reaches the pedal unless the person chose "yes, replace it" in this run. A seeded
//! property over generated pedals, packages and answers, on the real `Updater`: the only messages a dry run sends are the
//! two questions (identity and product), the only way to the writing functions is a `Go`, a `Go` comes only from a clear
//! dry run and the answer "yes", and a `Go` is good for the image that run checked and for no other.
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::Value;
use undertone_protocol::ota::{Go, Link, Midi, Options, PortInfo, Timing, Updater};

const HS_QUERY: [u8; 10] = [0xF0, 0x00, 0x32, 0x45, 0x00, 0x00, 0x00, 0x40, 0x7F, 0xF7];
const INFO_QUERY: [u8; 6] = [0xF0, 0x7D, 0x4F, 0x50, 0x01, 0xF7];

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

/// A pedal that answers the identity question with one fixed packet and says nothing else.
struct Pedal {
    identity: Vec<u8>,
    sent: Sent,
    clock: Rc<RefCell<u64>>,
}

struct Wire {
    pedal: Vec<u8>,
    sent: Sent,
    clock: Rc<RefCell<u64>>,
    queue: VecDeque<Vec<u8>>,
}

impl Link for Wire {
    fn send(&mut self, bytes: &[u8]) -> bool {
        self.sent.borrow_mut().push(bytes.to_vec());
        if bytes == HS_QUERY {
            self.queue.push_back(self.pedal.clone());
        }
        true
    }
    fn drain(&mut self) {
        self.queue.clear();
    }
    fn read(&mut self, ms: u64) -> Option<Vec<u8>> {
        let got = self.queue.pop_front();
        if got.is_none() {
            *self.clock.borrow_mut() += ms;
        }
        got
    }
    fn lost(&self) -> bool {
        false
    }
}

impl Midi for Pedal {
    fn inputs(&mut self) -> Vec<PortInfo> {
        vec![PortInfo {
            name: "OpenPocket".into(),
            id: 1,
            connected: true,
        }]
    }
    fn outputs(&mut self) -> Vec<PortInfo> {
        self.inputs()
    }
    fn open(&mut self, _: &PortInfo, _: &PortInfo) -> Result<Box<dyn Link>, ()> {
        Ok(Box::new(Wire {
            pedal: self.identity.clone(),
            sent: self.sent.clone(),
            clock: self.clock.clone(),
            queue: VecDeque::new(),
        }))
    }
    fn now(&self) -> u64 {
        *self.clock.borrow()
    }
    fn sleep(&mut self, ms: u64) {
        *self.clock.borrow_mut() += ms;
    }
}

/// A fixed-seed generator (SplitMix64): the cases are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[(self.next() % of.len() as u64) as usize]
    }
}

const ANSWERS: [&str; 12] = [
    "yes",
    "YES",
    " yes ",
    "Yes\n",
    "y",
    "no",
    "",
    "yes please",
    "yess",
    "ok",
    "back",
    "quit",
];
const PRODUCTS: [&str; 5] = [
    "PocketX_942",
    "BlackBox_942",
    "PocketX_016",
    "BlackBox_023",
    "PocketX_924",
];

#[test]
fn nothing_but_questions_reaches_the_pedal_until_a_yes_to_a_clear_dry_run() {
    let all: Value = serde_json::from_str(include_str!("fixtures/midi.json")).unwrap();
    let identities: Vec<Vec<u8>> = all["vectors"]["identity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["id"].is_object())
        .map(|v| unhex(v["packet"].as_str().unwrap()))
        .collect();
    assert!(identities.len() >= 4);
    let (image, other) = (vec![1u8; 4096], vec![2u8; 4096]);
    let mut rng = Rng(0x00DD_5EED);
    let (mut goes, mut refusals) = (0, 0);
    for case in 0..400 {
        let packet = rng.pick(&identities).clone();
        let (product, answer) = (*rng.pick(&PRODUCTS), *rng.pick(&ANSWERS));
        let accept = rng.next().is_multiple_of(2);
        let sent: Sent = Rc::default();
        let mut midi = Pedal {
            identity: packet,
            sent: sent.clone(),
            clock: Rc::default(),
        };
        let mut updater = Updater::new(&mut midi, Timing::default());
        let dry = updater.dry_run(&image, product, accept);
        let what = format!("case {case}: {product}, answer {answer:?}, accept {accept}");
        let Ok(dry) = dry else {
            assert!(
                sent.borrow().iter().all(|m| m == &HS_QUERY || m == &INFO_QUERY),
                "{what}"
            );
            continue;
        };
        let go = Go::new(&dry, answer);
        assert!(
            sent.borrow().iter().all(|m| m == &HS_QUERY || m == &INFO_QUERY),
            "{what}: a dry run and its answer sent more than questions"
        );
        let said_yes = answer.trim().eq_ignore_ascii_case("yes");
        assert_eq!(
            go.is_some(),
            said_yes && dry.clear(),
            "{what}: a Go comes from a yes to a clear dry run only"
        );
        let Some(go) = go else {
            refusals += 1;
            continue;
        };
        goes += 1;
        let before = sent.borrow().len();
        let r = updater.install(&other, product, &mut |_| {}, &Options::default(), &go);
        assert_eq!(
            r.unwrap_err().code,
            "unconfirmed",
            "{what}: a Go is for the image the dry run checked"
        );
        assert_eq!(
            sent.borrow().len(),
            before,
            "{what}: a refused image sent something to the pedal"
        );
    }
    assert!(
        goes > 20 && refusals > 100,
        "{goes} confirmations, {refusals} refusals: the generator covers both"
    );
}
