// SPDX-License-Identifier: GPL-3.0-only
//! The port of docs/pxota.js and docs/pxpkg.js against the JavaScript itself. protocol/tests/fixtures/record_midi.mjs runs
//! the two modules, unchanged, on fixed inputs and against the simulated pedal of tests/devsim.c and scripted pedals, and
//! writes midi.json. Each answer of a function and each session of the `Updater` must come out here the same: the same
//! messages sent to the pedal in the same order, the same steps reported, the same ending, word for word.
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::{Value, json};
use undertone_protocol::ota::{
    self, Event, Go, Identified, Identity, Info, Link, Midi, Options, Pkg, PortInfo, Step, Timing, Updater,
};
use undertone_protocol::pkg;
use undertone_protocol::uboot::{hex, sha256};

const PACKAGE: &[u8] = include_bytes!("fixtures/midi/PocketX_942.fwsc");

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/midi.json")).expect("midi.json is JSON")
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn id_json(id: &Identity) -> Value {
    json!({"text": id.text, "model": id.model, "version": id.version})
}

fn id_of(v: &Value) -> Identity {
    Identity {
        text: v["text"].as_str().unwrap().into(),
        model: v["model"].as_str().unwrap().into(),
        version: v["version"].as_u64().unwrap(),
    }
}

fn info_json(i: &Info) -> Value {
    json!({"app": i.app, "name": i.name, "version": i.version, "identity": i.identity, "proto": i.proto,
           "caps": i.caps, "editor": i.editor})
}

fn info_of(v: &Value) -> Option<Info> {
    (!v.is_null()).then(|| Info {
        app: v["app"].as_str().unwrap().into(),
        name: v["name"].as_str().unwrap().into(),
        version: v["version"].as_str().unwrap().into(),
        identity: v["identity"].as_str().unwrap().into(),
        proto: v["proto"].as_u64().unwrap() as u8,
        caps: v["caps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| *ota::APP_CAPS.iter().find(|k| **k == c.as_str().unwrap()).unwrap())
            .collect(),
        editor: v["editor"].as_u64().unwrap() as u8,
    })
}

fn opt<T: Into<Value>>(o: Option<T>) -> Value {
    o.map_or(Value::Null, Into::into)
}

#[test]
fn pack7_and_unpack7_answer_as_the_page_does() {
    for v in fixtures()["vectors"]["pack7"].as_array().unwrap() {
        if let Some(u) = v.get("unpack") {
            assert_eq!(hex(&ota::unpack7(&unhex(u["in"].as_str().unwrap()))), u["out"], "{u}");
            continue;
        }
        let data = unhex(v["data"].as_str().unwrap());
        assert_eq!(hex(&ota::pack7(&data)), v["packed"], "pack7 of {}", v["data"]);
        assert_eq!(hex(&ota::unpack7(&unhex(v["packed"].as_str().unwrap()))), v["back"]);
    }
}

#[test]
fn identities_are_read_as_the_page_reads_them() {
    let all = fixtures();
    let cases = all["vectors"]["identity"].as_array().unwrap();
    assert!(cases.iter().any(|c| c["id"].is_object()) && cases.iter().any(|c| c["id"].is_null()));
    for v in cases {
        let got = ota::parse_identity(&unhex(v["packet"].as_str().unwrap()));
        assert_eq!(opt(got.as_ref().map(id_json)), v["id"], "packet {}", v["packet"]);
    }
}

#[test]
fn info_replies_are_read_as_the_page_reads_them() {
    let all = fixtures();
    let cases = all["vectors"]["info"].as_array().unwrap();
    assert!(cases.iter().any(|c| c["info"].is_object()) && cases.iter().any(|c| c["info"].is_null()));
    for v in cases {
        let got = ota::parse_info(&unhex(v["packet"].as_str().unwrap()));
        assert_eq!(opt(got.as_ref().map(info_json)), v["info"], "packet {}", v["packet"]);
    }
}

#[test]
fn what_a_pedal_runs_is_named_as_the_page_names_it() {
    let all = fixtures();
    for v in all["vectors"]["names"].as_array().unwrap() {
        let id = id_of(&v["id"]);
        let what = id.text.clone();
        assert_eq!(opt(ota::layout_refusal(&id)), v["layout"], "{what}: the layout refusal");
        assert_eq!(
            opt(ota::newer_official_warning(&id)),
            v["newer"],
            "{what}: the newer firmware"
        );
        let flags = &v["flags"];
        assert_eq!(ota::is_ota(&id), flags["ota"], "{what}");
        assert_eq!(ota::our_loader(&id), flags["ours"], "{what}");
        assert_eq!(ota::is_openpocket(&id), flags["openpocket"], "{what}");
        assert_eq!(ota::is_official(&id), flags["official"], "{what}");
        for n in v["names"].as_array().unwrap() {
            let product = info_of(&n["product"]);
            assert_eq!(
                ota::firmware_name(&id, product.as_ref()),
                n["name"],
                "{what}: {}",
                n["product"]
            );
            assert_eq!(ota::is_alt(product.as_ref()), n["alt"], "{what}");
        }
    }
}

#[test]
fn the_official_packages_and_the_moved_head_are_the_pages() {
    let all = fixtures();
    let want: Vec<Value> = pkg::OFFICIAL
        .iter()
        .map(|o| json!({"model": o.model, "product": o.product, "size": o.size, "sha256": o.sha256}))
        .collect();
    assert_eq!(Value::Array(want), all["vectors"]["official"]);
    assert_eq!(
        json!({"BlackBox": pkg::moved_head("BlackBox")}),
        all["vectors"]["movedHead"]
    );
    assert_eq!(pkg::moved_head("PocketX"), None);
}

fn mutate(base: &[u8], steps: &Value) -> Vec<u8> {
    let mut b = base.to_vec();
    for s in steps.as_array().unwrap() {
        if let Some(product) = s["product"].as_str() {
            for i in 0..20 {
                b[i * 0x30 + 0x2F] = product
                    .chars()
                    .nth(i)
                    .map_or(0x7D, |c| (c as u32 as u8).wrapping_add(i as u8 + 1));
            }
        } else if let Some(at) = s["flip"].as_u64() {
            b[at as usize] ^= 0x55;
        } else if let Some(n) = s["cut"].as_u64() {
            b.truncate(n as usize);
        } else if let Some(n) = s["append"].as_u64() {
            b.extend(std::iter::repeat_n(7, n as usize));
        }
    }
    b
}

fn result_json<T>(r: Result<T, String>, ok: impl Fn(T) -> Value) -> Value {
    match r {
        Ok(v) => json!({"ok": ok(v)}),
        Err(e) => json!({"error": e}),
    }
}

#[test]
fn packages_are_read_and_checked_as_the_page_checks_them() {
    let all = fixtures();
    let p = &all["package"];
    assert_eq!(
        pkg::sha256_hex(PACKAGE),
        p["sha256"],
        "the package file is the one recorded"
    );
    assert_eq!(pkg::sha256_hex(&pkg::logical_image(PACKAGE)), p["imageSha256"]);
    let cases = all["vectors"]["pkg"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for v in cases {
        let b = mutate(PACKAGE, &v["steps"]);
        let what = format!("{}", v["steps"]);
        assert_eq!(
            result_json(pkg::product_of(&b), Value::from),
            v["productOf"],
            "{what}: productOf"
        );
        let logical = (b.len() >= 20 * 0x30).then(|| pkg::logical_image(&b));
        let sum = logical
            .as_ref()
            .map(|l| json!({"len": l.len(), "sha256": pkg::sha256_hex(l)}));
        assert_eq!(opt(sum), v["logical"], "{what}: logicalImage");
        let ufw = logical.as_ref().and_then(|l| pkg::ufw_entries(l)).map(|es| {
            es.iter()
                .map(|e| json!({"type": e.kind, "name": e.name, "off": e.off, "len": e.len, "crcOk": e.crc_ok}))
                .collect::<Vec<_>>()
        });
        let want = &v["ufw"];
        assert_eq!(opt(ufw), *want, "{what}: ufwEntries");
        let official = pkg::check_official(&b);
        let got = result_json(official, |r| {
            json!({"product": r.product, "model": r.model, "known": r.known, "sha256": r.sha256,
                   "image": pkg::sha256_hex(&r.image)})
        });
        assert_eq!(got, v["official"], "{what}: checkOfficial");
        for case in v["verify"].as_array().unwrap() {
            let e = &case["entry"];
            let entry = pkg::ManifestEntry {
                product: e["product"].as_str().unwrap(),
                size: e["size"].as_u64().unwrap() as usize,
                sha256: e["sha256"].as_str().unwrap(),
            };
            let got = result_json(
                pkg::verify_package(&b, &entry),
                |r| json!({"product": r.product, "model": r.model, "image": pkg::sha256_hex(&r.image)}),
            );
            assert_eq!(got, case["result"], "{what}: verifyPackage against {e}");
        }
    }
    // the cases above reach every way out of the checks
    let errors: Vec<String> = cases
        .iter()
        .flat_map(|v| {
            v["verify"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|c| c["result"]["error"].as_str())
        })
        .map(str::to_string)
        .collect();
    for word in [
        "bytes, the manifest says",
        "SHA-256 mismatch",
        "package identity",
        "damaged",
        "too short",
    ] {
        assert!(errors.iter().any(|e| e.contains(word)), "no case reaches `{word}`");
    }
}

// ---- sessions

enum Ev {
    Ports(Vec<PortInfo>, Vec<PortInfo>),
    Out(String),
    In(Vec<u8>),
}

struct Core {
    events: Vec<Ev>,
    at: usize,
    inputs: Vec<PortInfo>,
    outputs: Vec<PortInfo>,
    clock: u64,
    queues: Vec<VecDeque<Vec<u8>>>,
    busy: Vec<String>,
    name: String,
}

type Shared = Rc<RefCell<Core>>;

fn ports(v: &Value) -> Vec<PortInfo> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| PortInfo {
            name: p["name"].as_str().unwrap().into(),
            id: p["id"].as_u64().unwrap(),
            connected: p["connected"].as_bool().unwrap(),
        })
        .collect()
}

impl Core {
    fn new(session: &Value, name: &str) -> Shared {
        let events = session["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let e = e.as_str().unwrap();
                match e.split_at(2) {
                    ("p ", rest) => {
                        let v: Value = serde_json::from_str(rest).unwrap();
                        Ev::Ports(ports(&v["in"]), ports(&v["out"]))
                    }
                    ("o ", rest) => Ev::Out(rest.to_string()),
                    ("i ", rest) => Ev::In(unhex(rest)),
                    _ => panic!("{name}: an event `{e}`"),
                }
            })
            .collect();
        let core = Rc::new(RefCell::new(Core {
            events,
            at: 0,
            inputs: vec![],
            outputs: vec![],
            clock: 1_000_000,
            queues: vec![],
            busy: session["busy"]
                .as_array()
                .map(|b| b.iter().map(|n| n.as_str().unwrap().to_string()).collect())
                .unwrap_or_default(),
            name: name.into(),
        }));
        core.borrow_mut().settle(None);
        core
    }

    /// What happened after the last message sent: the ports that changed and what the pedal said, up to the next message
    /// the page sent. What it said goes to the link that sent that message.
    fn settle(&mut self, link: Option<usize>) {
        while let Some(ev) = self.events.get(self.at) {
            match ev {
                Ev::Out(_) => break,
                Ev::Ports(i, o) => (self.inputs, self.outputs) = (i.clone(), o.clone()),
                Ev::In(b) => {
                    let link =
                        link.unwrap_or_else(|| panic!("{}: the pedal spoke before anything was sent", self.name));
                    self.queues[link].push_back(b.clone());
                }
            }
            self.at += 1;
        }
    }
}

struct Port {
    core: Shared,
    me: usize,
    input: u64,
    output: u64,
}

impl Link for Port {
    fn send(&mut self, bytes: &[u8]) -> bool {
        if self.lost() {
            return false;
        }
        let mut c = self.core.borrow_mut();
        let sent = if bytes.len() > 64 {
            format!("sha256:{}", &hex(&sha256(bytes))[..16])
        } else {
            hex(bytes)
        };
        let (name, at) = (c.name.clone(), c.at);
        match c.events.get(c.at) {
            Some(Ev::Out(want)) => assert_eq!(&sent, want, "{name}: message {at} sent to the pedal"),
            _ => panic!("{name}: the port sent `{sent}` after the recording ended"),
        }
        c.at += 1;
        c.settle(Some(self.me));
        true
    }

    fn drain(&mut self) {
        self.core.borrow_mut().queues[self.me].clear();
    }

    fn read(&mut self, ms: u64) -> Option<Vec<u8>> {
        let mut c = self.core.borrow_mut();
        let got = c.queues[self.me].pop_front();
        if got.is_none() {
            c.clock += ms;
        }
        got
    }

    fn lost(&self) -> bool {
        let c = self.core.borrow();
        let here = |list: &[PortInfo], id| list.iter().any(|p| p.id == id && p.connected);
        !(here(&c.inputs, self.input) && here(&c.outputs, self.output))
    }
}

struct Replay(Shared);

impl Midi for Replay {
    fn inputs(&mut self) -> Vec<PortInfo> {
        self.0.borrow().inputs.clone()
    }
    fn outputs(&mut self) -> Vec<PortInfo> {
        self.0.borrow().outputs.clone()
    }
    fn open(&mut self, input: &PortInfo, output: &PortInfo) -> Result<Box<dyn Link>, ()> {
        let mut c = self.0.borrow_mut();
        if c.busy.contains(&input.name) {
            return Err(());
        }
        c.queues.push(VecDeque::new());
        Ok(Box::new(Port {
            core: self.0.clone(),
            me: c.queues.len() - 1,
            input: input.id,
            output: output.id,
        }))
    }
    fn now(&self) -> u64 {
        self.0.borrow().clock
    }
    fn sleep(&mut self, ms: u64) {
        self.0.borrow_mut().clock += ms;
    }
}

fn timing(v: &Value) -> Timing {
    let n = |k: &str| v[k].as_u64().unwrap_or_else(|| panic!("timing {k}"));
    Timing {
        after_upgrade: n("afterUpgrade"),
        after_step1: n("afterStep1"),
        loader_wait: n("loaderWait"),
        step1_idle: n("step1Idle"),
        step2_idle: n("step2Idle"),
        after_write: n("afterWrite"),
        back_wait: n("backWait"),
        per_request: n("perRequest"),
        poll: n("poll"),
        rescue_poll: n("rescuePoll"),
        info: n("info"),
    }
}

fn fail_json(e: &ota::Fail) -> Value {
    json!({"error": {"code": e.code, "message": e.message, "detail": e.detail}})
}

fn identified_json(d: &Identified) -> Value {
    json!({"id": id_json(&d.id), "name": d.name, "product": opt(d.product.as_ref().map(info_json))})
}

fn step_json(s: &Step) -> Value {
    match s {
        Step::Start(t) => json!(["start", t]),
        Step::Verify { n, .. } => json!(["verify", n]),
        Step::Loader => json!(["loader", null]),
        Step::Write { n, .. } => json!(["write", n]),
        Step::Reboot => json!(["reboot", null]),
        Step::Done(t) => json!(["done", t]),
    }
}

struct Ran {
    steps: Vec<Value>,
    result: Value,
}

fn run_session(name: &str, session: &Value) -> Ran {
    let core = Core::new(session, name);
    let mut midi = Replay(core.clone());
    let mut u = Updater::new(&mut midi, timing(&session["timing"]));
    let op = &session["op"];
    let image = pkg::logical_image(PACKAGE);
    assert_eq!(op["image"], image.len(), "{name}: the image");
    let product = op["product"].as_str().unwrap_or_default();
    let app = op["app"].as_str();
    let accept_newer = op["acceptNewer"].as_bool().unwrap_or(false);
    let go = Go::for_test(&image);
    let mut steps = vec![];
    let mut step = |s: Step| steps.push(step_json(&s));
    let pkg_of = || Pkg {
        image: &image,
        product,
        app,
    };
    let result = match op["kind"].as_str().unwrap() {
        "identify" => {
            let d = u.identify(op["product"] != json!(false));
            json!({"ok": opt(d.as_ref().map(identified_json))})
        }
        "seen" => json!({"ok": u.seen()}),
        "dry_run" => match u.dry_run(&image, product, false) {
            Ok(d) => {
                let mut ok = identified_json(&d.pedal);
                ok["model"] = d.model_ok.into();
                ok["layout"] = opt(d.refusal.clone());
                ok["newer"] = opt(d.warning.clone());
                json!({"ok": ok})
            }
            Err(e) => fail_json(&e),
        },
        "install" => {
            let opts = Options {
                app,
                accept_newer,
                official: false,
            };
            match u.install(&image, product, &mut step, &opts, &go) {
                Ok(t) => json!({"ok": t}),
                Err(e) => fail_json(&e),
            }
        }
        "resume" => {
            let opts = Options {
                app,
                accept_newer: false,
                official: op["official"].as_bool().unwrap_or(false),
            };
            match u.resume(&image, product, &mut step, &opts, &go) {
                Ok(b) => json!({"ok": b}),
                Err(e) => fail_json(&e),
            }
        }
        "rescue" => match u.rescue(&mut |_| Some(pkg_of()), &mut step, accept_newer, &go) {
            Ok(t) => json!({"ok": opt(t)}),
            Err(e) => fail_json(&e),
        },
        "rescue_within" => {
            let mut events = vec![];
            let timeout = op["timeoutMs"].as_u64().unwrap();
            let loader = op["loader"].as_bool().unwrap_or(false).then(pkg_of);
            let r = u.rescue_within(
                &mut |_| Some(pkg_of()),
                &mut step,
                timeout,
                accept_newer,
                loader,
                &mut |e| {
                    events.push(match e {
                        Event::Wait(_) => "wait".to_string(),
                        Event::Retry(f) => format!("retry {}", f.code),
                    })
                },
                &go,
            );
            let mut out = match r {
                Ok(t) => json!({"ok": opt(t)}),
                Err(e) => fail_json(&e),
            };
            out["events"] = events.into();
            out
        }
        "uboot" => match u.uboot() {
            Ok(()) => json!({"ok": null}),
            Err(e) => fail_json(&e),
        },
        other => panic!("{name}: an operation `{other}`"),
    };
    let c = core.borrow();
    assert_eq!(
        c.at,
        c.events.len(),
        "{name}: the page sent {} more messages than the port",
        c.events.len() - c.at
    );
    Ran { steps, result }
}

#[test]
fn every_session_goes_as_it_went_in_the_page() {
    let all = fixtures();
    let sessions = all["sessions"].as_object().unwrap();
    assert!(sessions.len() >= 40, "{} sessions", sessions.len());
    for (name, session) in sessions {
        let ran = run_session(name, session);
        assert_eq!(Value::Array(ran.steps), session["steps"], "{name}: the steps reported");
        assert_eq!(ran.result, session["result"], "{name}: how it ended");
    }
}

#[test]
fn the_sessions_reach_every_way_an_update_can_end() {
    let all = fixtures();
    let mut codes = std::collections::BTreeSet::new();
    for s in all["sessions"].as_object().unwrap().values() {
        if let Some(c) = s["result"]["error"]["code"].as_str() {
            codes.insert(c.to_string());
        }
    }
    for code in [
        "notfound", "model", "stopped", "noloader", "lost", "noreturn", "mismatch", "badreq", "foreign", "untested",
        "layout", "head",
    ] {
        assert!(codes.contains(code), "no session ends in `{code}`");
    }
    let full = all["sessions"]["install_gamut"]["steps"].as_array().unwrap();
    assert!(full.len() > 1000 && full.first().unwrap()[0] == "start" && full.last().unwrap()[0] == "done");
}
