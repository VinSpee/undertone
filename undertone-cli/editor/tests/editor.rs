// SPDX-License-Identifier: GPL-3.0-only
//! The port of docs/pxedit.js against the JavaScript itself. `tests/fixtures/record_editor.mjs` runs the page's `Editor`,
//! unchanged, against the simulated pedal of tests/edsim.c (the firmware's own editor code, preset store and catalogue) and
//! writes editor.json: for each operation the messages sent and received, and what it returned. Each operation must come out
//! here the same: the same messages sent in the same order, the same answer, the same failure.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::{Map, Value, json};
use undertone_editor::editor::{Catalog, Editor, Error, Info, Preset, State};
use undertone_editor::presetfile;
use undertone_protocol::ota::{Link, Midi, PortInfo};

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/editor.json")).expect("editor.json is JSON")
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What the page's pedal did in one operation: `s` is a message it sent, `r` one that came back.
#[derive(Default)]
struct Script {
    events: Vec<(bool, Vec<u8>)>,
    at: usize,
    inbox: VecDeque<Vec<u8>>,
}

impl Script {
    /// Replies that came in with no request before them (the pedal's own pushes) wait in the inbox from the start.
    fn pull_replies(&mut self) {
        while let Some((false, m)) = self.events.get(self.at) {
            self.inbox.push_back(m.clone());
            self.at += 1;
        }
    }
}

struct Port {
    script: Rc<RefCell<Script>>,
    clock: Rc<Cell<u64>>,
}

impl Link for Port {
    fn send(&mut self, bytes: &[u8]) -> bool {
        let mut s = self.script.borrow_mut();
        let next = s.events.get(s.at).cloned();
        assert_eq!(
            next.as_ref().map(|(sent, m)| (*sent, hex(m))),
            Some((true, hex(bytes))),
            "the port sent {} where the page sent something else",
            hex(bytes)
        );
        s.at += 1;
        s.pull_replies();
        true
    }

    fn drain(&mut self) {}

    fn read(&mut self, ms: u64) -> Option<Vec<u8>> {
        let m = self.script.borrow_mut().inbox.pop_front();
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
    name: Option<String>,
    port: Port,
}

impl Midi for Pedal {
    fn inputs(&mut self) -> Vec<PortInfo> {
        self.outputs()
    }

    fn outputs(&mut self) -> Vec<PortInfo> {
        self.name
            .iter()
            .map(|n| PortInfo {
                name: n.clone(),
                id: 1,
                connected: true,
            })
            .collect()
    }

    fn open(&mut self, _: &PortInfo, _: &PortInfo) -> Result<Box<dyn Link>, ()> {
        Ok(Box::new(Port {
            script: self.port.script.clone(),
            clock: self.port.clock.clone(),
        }))
    }

    fn now(&self) -> u64 {
        self.port.clock.get()
    }

    fn sleep(&mut self, ms: u64) {
        self.port.clock.set(self.port.clock.get() + ms);
    }
}

fn preset_json(q: &Preset) -> Value {
    json!({"name": q.name, "on": q.on, "type": q.kind, "p": q.p, "order": q.order})
}

fn bytes(v: &Value) -> Vec<u8> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap() as u8)
        .collect()
}

fn preset_of(v: &Value) -> Preset {
    Preset {
        name: v["name"].as_str().unwrap().into(),
        on: bytes(&v["on"]),
        kind: bytes(&v["type"]),
        p: v["p"].as_array().unwrap().iter().map(bytes).collect(),
        order: bytes(&v["order"]),
    }
}

fn state_json(s: &State) -> Value {
    json!({"slot": s.slot, "dirty": s.dirty, "saved": s.saved, "focus": s.focus, "preset": preset_json(&s.preset)})
}

fn info_json(i: &Info) -> Value {
    json!({"proto": i.proto, "version": i.version, "identity": i.identity, "nblk": i.nblk, "npar": i.npar,
           "nslot": i.nslot, "nameMax": i.name_max, "port": i.port, "rate": i.rate})
}

fn catalog_json(c: &Catalog) -> Value {
    let blocks: Vec<Value> = c
        .blocks
        .iter()
        .map(|b| {
            let types: Vec<Value> = b
                .types
                .iter()
                .map(|t| {
                    let params: Vec<Value> = t
                        .params
                        .iter()
                        .map(|p| json!({"name": p.name, "texts": p.texts}))
                        .collect();
                    json!({"name": t.name, "params": params})
                })
                .collect();
            json!({"label": b.label, "name": b.name, "color": b.color, "types": types})
        })
        .collect();
    json!({"blocks": blocks})
}

fn catalog_of(v: &Value) -> Catalog {
    use undertone_editor::editor::{Block, Param, Type};
    Catalog {
        blocks: v["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| Block {
                label: b["label"].as_str().unwrap().into(),
                name: b["name"].as_str().unwrap().into(),
                color: b["color"].as_str().unwrap().into(),
                types: b["types"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| Type {
                        name: t["name"].as_str().unwrap().into(),
                        params: t["params"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|p| Param {
                                name: p["name"].as_str().unwrap().into(),
                                texts: p["texts"]
                                    .as_array()
                                    .map(|a| a.iter().map(|s| s.as_str().unwrap().into()).collect()),
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Drops the keys whose value is None, as JSON.stringify drops what is undefined.
fn some(pairs: Vec<(&str, Option<Value>)>) -> Value {
    Value::Object(
        pairs
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_string(), v?)))
            .collect::<Map<_, _>>(),
    )
}

/// One operation of a recorded session, done by the Rust editor: its answer and, for a failure, the JavaScript's code.
fn run(ed: &mut Editor, cached: &mut Option<Catalog>, op: &str, a: &Value) -> Result<Value, Error> {
    let n = |i: usize| a[i].as_u64().unwrap() as u8;
    Ok(match op {
        "connect" => ed.connect().map_or(Value::Null, |i| info_json(&i)),
        "catalog" | "catalogAgain" => {
            let c = ed.catalog(if op == "catalogAgain" { cached.as_ref() } else { None }, &mut |_| {})?;
            let v = catalog_json(&c);
            if op == "catalog" {
                *cached = Some(c);
            }
            v
        }
        "state" => state_json(&ed.state()?),
        "set" => json!(ed.set(n(0), n(1), n(2), n(3))?),
        "name" => json!(ed.name(a[0].as_str().unwrap())?),
        "order" => json!(ed.order(&bytes(&a[0]))?),
        "put" => json!(ed.put(&preset_of(&a[0]))?),
        "select" => json!(ed.select(n(0))?),
        "focus" => {
            ed.focus(n(0))?;
            Value::Null
        }
        "watch" => json!(ed.watch(a[0].as_bool().unwrap())?),
        "list" => json!(
            ed.list()?
                .iter()
                .map(|s| json!({"slot": s.slot, "saved": s.saved, "name": s.name}))
                .collect::<Vec<_>>()
        ),
        "slotGet" => {
            let (saved, q) = ed.slot_get(n(0))?;
            json!({"slot": n(0), "saved": saved, "preset": preset_json(&q)})
        }
        "slotPut" => {
            let q = (!a[1].is_null()).then(|| preset_of(&a[1]));
            json!(ed.slot_put(n(0), q.as_ref(), a[2].as_bool().unwrap())?)
        }
        "commit" => json!(ed.commit()?),
        "save" => json!(ed.save(n(0))?),
        "ping" => {
            let p = ed.ping()?;
            some(vec![
                ("load", Some(json!(p.load))),
                ("bypass", Some(json!(p.bypass))),
                ("c1", Some(json!(p.c1))),
                ("peak", p.peak.map(|x| json!(x))),
                ("peakAll", p.peak_all.map(|x| json!(x))),
                ("xrun", p.xrun.map(|x| json!(x))),
                ("clip", p.clip.map(|x| json!(x))),
                ("stackFree", p.stack_free.map(|x| json!(x))),
                ("irqStackFree", p.irq_stack_free.map(|x| json!(x))),
                ("bleHeapFree", p.ble_heap_free.map(|x| json!(x))),
                ("bleTaskStackFree", p.ble_task_stack_free.map(|x| json!(x))),
                ("prof", p.prof.map(|x| json!(x))),
                ("profNam", p.prof_nam.map(|x| json!(x))),
            ])
        }
        "diag" => json!(ed.diag()?),
        "namList" => {
            let l = ed.nam_list()?;
            let models: Vec<Value> = l
                .models
                .iter()
                .map(|m| json!({"index": m.index, "user": m.user, "slot": m.slot, "used": m.used, "name": m.name}))
                .collect();
            json!({"nfact": l.nfact, "nuser": l.nuser, "models": models})
        }
        "namUpload" => json!(ed.nam_upload(n(0), &unhex(a[1].as_str().unwrap()), &mut |_| {})?),
        "namErase" => json!(ed.nam_erase(n(0))?),
        "irList" => json!(
            ed.ir_list()?
                .iter()
                .map(|s| json!({"slot": s.slot, "used": s.used, "factory": s.factory, "name": s.name}))
                .collect::<Vec<_>>()
        ),
        "irUpload" => json!(ed.ir_upload(n(0), &unhex(a[1].as_str().unwrap()), &mut |_| {})?),
        "irErase" => json!(ed.ir_erase(n(0))?),
        "pedal" | "listen" => {
            ed.listen(150);
            Value::Null
        }
        other => panic!("the recording has an operation this test does not know: {other}"),
    })
}

#[test]
fn every_operation_of_the_pages_editor_is_the_same_here() {
    for session in fixtures()["sessions"].as_array().unwrap() {
        let title = session["title"].as_str().unwrap();
        let script = Rc::new(RefCell::new(Script::default()));
        let clock = Rc::new(Cell::new(0));
        let mut pedal = Pedal {
            name: session["port"].as_str().map(String::from),
            port: Port {
                script: script.clone(),
                clock,
            },
        };
        let mut ed = Editor::new(&mut pedal);
        let mut cached = None;
        for op in session["ops"].as_array().unwrap() {
            let name = op["op"].as_str().unwrap();
            let events = op["events"].as_array().unwrap();
            *script.borrow_mut() = Script {
                events: events
                    .iter()
                    .map(|e| match e.get("s") {
                        Some(s) => (true, unhex(s.as_str().unwrap())),
                        None => (false, unhex(e["r"].as_str().unwrap())),
                    })
                    .collect(),
                ..Script::default()
            };
            script.borrow_mut().pull_replies();
            let answer = run(&mut ed, &mut cached, name, &op["args"]);
            let at = format!("{title}: {name} {}", op["args"]);
            match (&op["error"], answer) {
                (Value::Null, Ok(v)) => assert_eq!(
                    v,
                    if op["result"].is_null() {
                        Value::Null
                    } else {
                        op["result"].clone()
                    },
                    "{at}"
                ),
                (e, Err(Error::Timeout)) => assert_eq!(e["code"], "timeout", "{at}"),
                (e, r) => panic!("{at}: the page ended with {e}, this ended with {r:?}"),
            }
            let s = script.borrow();
            assert_eq!(
                s.at,
                s.events.len(),
                "{at}: messages the page exchanged that this did not"
            );
            let pushed: Vec<Value> = ed.pushed().iter().map(state_json).collect();
            assert_eq!(Value::Array(pushed), op["pushes"], "{at}: the pedal's own pushes");
        }
    }
}

#[test]
fn preset_files_are_read_and_written_as_the_page_does() {
    let f = &fixtures()["files"];
    let cat = catalog_of(&f["cat"]);
    for case in f["cases"].as_array().unwrap() {
        let (q, warn) = presetfile::from_json(&case["input"], &cat, &preset_of(&case["base"]));
        assert_eq!(
            json!({"preset": preset_json(&q), "warn": warn}),
            case["output"],
            "{}",
            case["title"]
        );
    }
    for t in f["to"].as_array().unwrap() {
        let slot = t["slot"].as_u64().map(|s| s as usize);
        assert_eq!(presetfile::to_json(&preset_of(&t["preset"]), &cat, slot), t["json"]);
    }
    for p in f["parse"].as_array().unwrap() {
        match presetfile::parse_file(p["text"].as_str().unwrap()) {
            Ok(list) => assert_eq!(Value::Array(list), p["ok"], "{}", p["text"]),
            Err(why) => assert_eq!(why, p["error"].as_str().unwrap(), "{}", p["text"]),
        }
    }
}

#[test]
fn a_name_and_a_preset_are_cut_to_the_pedals_font_and_size_as_the_page_does() {
    let f = &fixtures()["files"];
    for n in f["names"].as_array().unwrap() {
        let s = n["in"].as_str().unwrap();
        assert_eq!(
            undertone_editor::editor::clean_name(s, 13),
            n["out"].as_str().unwrap(),
            "{s:?}"
        );
        assert_eq!(
            undertone_editor::editor::clean_name(s, 5),
            n["out5"].as_str().unwrap(),
            "{s:?}"
        );
    }
    for c in f["codec"].as_array().unwrap() {
        let q = preset_of(&c["preset"]);
        let wire = undertone_editor::editor::encode_preset(&q, 12, 5);
        assert_eq!(wire, bytes(&c["bytes"]));
        assert_eq!(
            preset_json(&undertone_editor::editor::decode_preset(&wire, 12, 5)),
            c["back"]
        );
    }
}
