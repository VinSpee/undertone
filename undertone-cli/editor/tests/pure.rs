// SPDX-License-Identifier: GPL-3.0-only
//! The ports of docs/pxnam.js, docs/pxir.js and docs/pxmidi.js against the JavaScript itself.
//! tests/fixtures/record_editor_pure.mjs runs the three modules, unchanged, on fixed inputs and writes pure.json; every
//! answer here must be the same: the packed slot bytes bit for bit, a double as its IEEE bits, and the messages shown to
//! people word for word. A large array is compared by its length and the SHA-256 of its bytes.
use std::fs;
use std::sync::OnceLock;

use serde_json::{Value, json};
use undertone_editor::ir::{self, Wav};
use undertone_editor::midimap::{self, Action, CcTarget, Ctx, Mapping, Msg, Src};
use undertone_editor::nam;
use undertone_protocol::uboot::{hex, sha256};

const DI_WAV: &[u8] = include_bytes!("../../../docs/nam_di.wav");
const CAVLABS: &str = include_str!("../../../tests/fixtures/nam_cavlabs4_gain7_boosted.nam");

fn fixtures() -> &'static Value {
    static F: OnceLock<Value> = OnceLock::new();
    F.get_or_init(|| serde_json::from_str(include_str!("fixtures/pure.json")).expect("pure.json is JSON"))
}

fn di() -> &'static [f32] {
    static D: OnceLock<Vec<f32>> = OnceLock::new();
    D.get_or_init(|| nam::read_di(DI_WAV).expect("the DI clip reads"))
}

/// The DI clip's first `n` samples, or all of them for "full".
fn di_cut(n: &Value) -> &'static [f32] {
    n.as_u64().map_or(di(), |n| &di()[..(n as usize).min(di().len())])
}

fn file(dir: &str, name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{dir}/{name}", env!("CARGO_MANIFEST_DIR"));
    fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn nam_text(base: &str) -> String {
    if base == "cavlabs4" {
        CAVLABS.to_string()
    } else {
        String::from_utf8(file("nam", base)).unwrap()
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn f32_bytes(a: &[f32]) -> Vec<u8> {
    a.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn f32_of(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// An array as the recorder writes it: its length and the SHA-256 of its bytes.
fn f32_ref(a: &[f32]) -> Value {
    json!({"len": a.len(), "sha": hex(&sha256(&f32_bytes(a)))})
}

/// A loudness as the recorder wrote it (to nine decimals, see its header): the last place of a double is the C library's.
fn close(got: f64, want: &Value, id: &str) {
    let want = want.as_f64().unwrap();
    assert!((got - want).abs() < 5e-9, "{id}: {got} against {want}");
}

fn sha_hex(b: &[u8]) -> String {
    hex(&sha256(b))
}

fn bits(x: f64) -> String {
    format!("{:016x}", x.to_bits())
}

/// The recorder's `{ok}` or `{err}` of a case, against what the port returned.
fn same<T>(id: &str, expected: &Value, got: Result<T, String>, show: impl FnOnce(T) -> Value) {
    match got {
        Ok(v) => assert_eq!(expected.get("ok"), Some(&show(v)), "{id}"),
        Err(e) => assert_eq!(
            expected.get("err").and_then(Value::as_str),
            Some(e.as_str()),
            "{id}: refused with another reason"
        ),
    }
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v[key].as_array().unwrap_or_else(|| panic!("{key} is a list"))
}

// ---------------------------------------------------------------- constants

#[test]
fn constants_are_the_javascripts() {
    let c = &fixtures()["consts"];
    let list = |a: &[usize]| json!(a);
    assert_eq!(c["KERNELS"], list(&nam::KERNELS));
    assert_eq!(c["DILATIONS"], list(&nam::DILATIONS));
    assert_eq!(c["HEAD_K"], nam::HEAD_K);
    assert_eq!(c["NW"], nam::NW);
    assert_eq!(c["REF_LUFS"], nam::REF_LUFS);
    assert_eq!(c["RANGE"], nam::RANGE);
    assert_eq!(c["SLOT_BYTES"], nam::SLOT_BYTES);
    assert_eq!(c["IR_LEN"], ir::IR_LEN);
    assert_eq!(c["IR_BYTES"], ir::IR_BYTES);
    assert_eq!(c["IR_CHUNK"], ir::IR_CHUNK);
    let versions: Value = ir::IR_VERSION
        .iter()
        .map(|(r, v)| (r.to_string(), json!(v)))
        .collect::<serde_json::Map<_, _>>()
        .into();
    assert_eq!(c["IR_VERSION"], versions);
    let f = &ir::FACTORY_IR;
    assert_eq!(
        c["FACTORY_IR"],
        json!({"slot": f.slot, "title": f.title, "by": f.by, "url": f.url})
    );
    let credits: Vec<Value> = nam::CAPTURE_CREDITS
        .iter()
        .map(|k| json!({"author": k.author, "packs": k.packs.iter().map(|(n, u)| json!([n, u])).collect::<Vec<_>>()}))
        .collect();
    assert_eq!(c["CAPTURE_CREDITS"], Value::Array(credits));
}

// ---------------------------------------------------------------- pxmidi.js

fn cc_target_json(t: Option<CcTarget>) -> Value {
    match t {
        None => Value::Null,
        Some(CcTarget::Master) => json!({"kind": "master"}),
        Some(CcTarget::Toggle { b }) => json!({"kind": "toggle", "b": b}),
        Some(CcTarget::On { b }) => json!({"kind": "on", "b": b}),
        Some(CcTarget::Type { b }) => json!({"kind": "type", "b": b}),
        Some(CcTarget::Param { b, k }) => json!({"kind": "param", "b": b, "k": k}),
    }
}

fn msg_json(m: Option<Msg>) -> Value {
    match m {
        None => Value::Null,
        Some(Msg::Clock) => json!({"type": "clock"}),
        Some(Msg::Start) => json!({"type": "start"}),
        Some(Msg::Continue) => json!({"type": "continue"}),
        Some(Msg::Stop) => json!({"type": "stop"}),
        Some(Msg::Cc { ch, cc, value }) => json!({"type": "cc", "ch": ch, "cc": cc, "value": value}),
        Some(Msg::Pc { ch, program }) => json!({"type": "pc", "ch": ch, "program": program}),
        Some(Msg::Note { ch, note, value }) => json!({"type": "note", "ch": ch, "note": note, "value": value}),
        Some(Msg::NoteOff { ch, note, value }) => json!({"type": "noteoff", "ch": ch, "note": note, "value": value}),
        Some(Msg::Other { ch }) => json!({"type": "other", "ch": ch}),
    }
}

fn msg_of(v: &Value) -> Msg {
    let n = |k: &str| v[k].as_u64().unwrap_or(0) as u8;
    match v["type"].as_str().unwrap() {
        "cc" => Msg::Cc {
            ch: n("ch"),
            cc: n("cc"),
            value: n("value"),
        },
        "pc" => Msg::Pc {
            ch: n("ch"),
            program: n("program"),
        },
        "note" => Msg::Note {
            ch: n("ch"),
            note: n("note"),
            value: n("value"),
        },
        "clock" => Msg::Clock,
        other => panic!("{other}"),
    }
}

fn mappings_of(v: &Value) -> Vec<Mapping> {
    let list = midimap::clean_mappings(v);
    assert_eq!(
        list.len(),
        v.as_array().unwrap().len(),
        "the recorded mappings are all well formed"
    );
    list
}

fn mappings_json(list: &[Mapping]) -> Value {
    Value::Array(list.iter().map(Mapping::to_json).collect())
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

#[test]
fn the_control_change_map_is_the_javascripts() {
    let m = &fixtures()["midi"];
    assert_eq!(
        m["consts"],
        json!({"NBLK": midimap::NBLK, "NPAR": midimap::NPAR, "CC_MASTER": midimap::CC_MASTER, "CC_TOGGLE0": midimap::CC_TOGGLE0,
               "CC_ON0": midimap::CC_ON0, "CC_TYPE0": midimap::CC_TYPE0})
    );
    for e in arr(m, "ccParam") {
        let [b, k, cc] = ints(e)[..] else { panic!() };
        assert_eq!(
            i64::from(midimap::cc_param(b as u8, k as u8)),
            cc,
            "block {b} setting {k}"
        );
    }
    for e in arr(m, "blocks") {
        let [b, on, toggle, ty] = ints(e)[..] else { panic!() };
        let b = b as u8;
        assert_eq!(
            [midimap::cc_on(b), midimap::cc_toggle(b), midimap::cc_type(b)].map(i64::from),
            [on, toggle, ty]
        );
    }
    for e in arr(m, "ccTarget") {
        let cc = e[0].as_u64().unwrap() as u8;
        assert_eq!(cc_target_json(midimap::cc_target(cc)), e[1], "cc {cc}");
    }
}

#[test]
fn values_scale_as_in_the_javascript() {
    let m = &fixtures()["midi"];
    for e in arr(m, "toCc") {
        let [v, out] = ints(e)[..] else { panic!() };
        assert_eq!(i64::from(midimap::to_cc(v as i32)), out, "to_cc({v})");
    }
    for e in arr(m, "fromCc") {
        let [c, out] = ints(e)[..] else { panic!() };
        assert_eq!(i64::from(midimap::from_cc(c as i32)), out, "from_cc({c})");
    }
    for e in arr(m, "typeToCc") {
        let [t, n, out] = ints(e)[..] else { panic!() };
        assert_eq!(
            i64::from(midimap::type_to_cc(t as i32, n as i32)),
            out,
            "type_to_cc({t}, {n})"
        );
    }
    for e in arr(m, "typeFromCc") {
        let [c, n, out] = ints(e)[..] else { panic!() };
        assert_eq!(
            i64::from(midimap::type_from_cc(c as i32, n as i32)),
            out,
            "type_from_cc({c}, {n})"
        );
    }
}

#[test]
fn messages_decode_as_in_the_javascript() {
    for e in arr(&fixtures()["midi"], "decode") {
        let d: Vec<u8> = ints(&e[0]).into_iter().map(|b| b as u8).collect();
        assert_eq!(msg_json(midimap::decode(&d)), e[1], "{d:02x?}");
    }
}

#[test]
fn learned_mappings_resolve_act_and_learn_as_in_the_javascript() {
    let m = &fixtures()["midi"];
    for (i, e) in arr(m, "resolve").iter().enumerate() {
        let list = mappings_of(&e["mappings"]);
        let hit: Vec<&str> = midimap::resolve(&list, &msg_of(&e["msg"]), e["slot"].as_u64().unwrap() as u8)
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(json!(hit), e["ids"], "resolve case {i}");
    }
    struct State {
        on: Vec<bool>,
        ntypes: Vec<i64>,
    }
    impl Ctx for State {
        fn on(&self, b: u8) -> bool {
            self.on[usize::from(b)]
        }
        fn ntypes(&self, b: u8) -> i32 {
            self.ntypes[usize::from(b)] as i32
        }
    }
    for (i, e) in arr(m, "action").iter().enumerate() {
        let mapping = mappings_of(&json!([e["mapping"]])).remove(0);
        let ctx = State {
            on: e["on"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| b.as_bool().unwrap())
                .collect(),
            ntypes: ints(&e["ntypes"]),
        };
        let got = match midimap::action(&mapping, e["value"].as_u64().unwrap() as u8, &ctx) {
            None => Value::Null,
            Some(Action::Param { b, k, v }) => json!({"do": "param", "b": b, "k": k, "v": v}),
            Some(Action::On { b, v }) => json!({"do": "on", "b": b, "v": v}),
            Some(Action::Type { b, t }) => json!({"do": "type", "b": b, "t": t}),
            Some(Action::Preset { step }) => json!({"do": "preset", "step": step}),
        };
        assert_eq!(got, e["out"], "action case {i}");
    }
    for (i, e) in arr(m, "learn").iter().enumerate() {
        let mut list = mappings_of(&e["start"]);
        for s in arr(e, "steps") {
            let src = Src {
                ch: s["src"]["ch"].as_u64().unwrap() as u8,
                cc: s["src"]["cc"].as_u64().unwrap() as u8,
            };
            let tgt = mappings_of(&json!([{"id": "t", "src": {"ch": 1, "cc": 0}, "tgt": s["tgt"], "slot": null}]))
                .remove(0)
                .tgt;
            list = midimap::learn(
                &list,
                src,
                tgt,
                s["slot"].as_u64().map(|n| n as u8),
                s["id"].as_str().unwrap(),
            );
        }
        assert_eq!(mappings_json(&list), e["end"], "learn case {i}");
    }
}

#[test]
fn stored_mappings_are_cleaned_as_in_the_javascript() {
    for (i, e) in arr(&fixtures()["midi"], "cleanMappings").iter().enumerate() {
        assert_eq!(
            mappings_json(&midimap::clean_mappings(&e["list"])),
            e["out"],
            "cleanMappings case {i}: {}",
            e["list"]
        );
    }
}

// ---------------------------------------------------------------- checksums

#[test]
fn crc16_and_pack7_are_the_javascripts() {
    for e in arr(fixtures(), "crc16") {
        let data = unhex(e["data"].as_str().unwrap());
        assert_eq!(
            u64::from(nam::crc16(&data, e["c"].as_u64().unwrap() as u16)),
            e["out"].as_u64().unwrap()
        );
    }
    for e in arr(fixtures(), "pack7") {
        assert_eq!(
            hex(&nam::pack7(&unhex(e["data"].as_str().unwrap()))),
            e["out"].as_str().unwrap()
        );
    }
}

// ---------------------------------------------------------------- pxnam.js

#[test]
fn the_di_clip_reads_as_in_the_javascript() {
    let n = &fixtures()["nam"];
    assert_eq!(f32_ref(di()), n["readDi"]["real"]);
    for e in arr(n, "readDiCases") {
        let id = e["id"].as_str().unwrap();
        same(id, &e["out"], nam::read_di(&unhex(e["wav"].as_str().unwrap())), |x| {
            f32_ref(&x)
        });
    }
}

fn nam_json(m: nam::Nam) -> Value {
    // the recorder writes 48000, not 48000.0
    let rate = if m.sample_rate.fract() == 0.0 {
        json!(m.sample_rate as i64)
    } else {
        json!(m.sample_rate)
    };
    json!({"name": m.name, "sample_rate": rate, "note": m.note, "weights": f32_ref(&m.weights)})
}

#[test]
fn nam_files_are_read_as_in_the_javascript() {
    let n = &fixtures()["nam"];
    for e in arr(n, "parse") {
        let mut text = nam_text(e["base"].as_str().unwrap());
        for r in e["replace"].as_array().into_iter().flatten() {
            let (from, to) = (r[0].as_str().unwrap(), r[1].as_str().unwrap());
            assert!(text.contains(from), "{from}");
            text = text.replacen(from, to, 1);
        }
        let id = format!("{} {} {} {}", e["base"], e["file_name"], e["rate"], e["why"]);
        same(
            &id,
            &e["out"],
            nam::parse_nam(
                &text,
                e["file_name"].as_str().unwrap(),
                e["rate"].as_u64().unwrap() as u32,
            ),
            nam_json,
        );
    }
    for e in arr(n, "parseInline") {
        let text = e["text"].as_str().unwrap();
        same(
            text,
            &e["out"],
            nam::parse_nam(
                text,
                e["file_name"].as_str().unwrap(),
                e["rate"].as_u64().unwrap() as u32,
            ),
            nam_json,
        );
    }
}

#[test]
fn the_network_gives_the_javascripts_samples_and_peak() {
    for e in arr(&fixtures()["nam"], "net") {
        let w = nam::parse_nam(&nam_text(e["base"].as_str().unwrap()), "x.nam", 44100)
            .unwrap()
            .weights;
        let (start, len, gain) = (
            e["start"].as_u64().unwrap() as usize,
            e["len"].as_u64().unwrap() as usize,
            e["gain"].as_f64().unwrap(),
        );
        let x: Vec<f32> = di()[start..start + len]
            .iter()
            .map(|&v| (f64::from(v) * gain) as f32)
            .collect();
        let r = nam::a2_net(&w, &x);
        let id = format!("{} {start} {len}", e["base"]);
        assert_eq!(f32_ref(&r.y), e["y"], "{id}");
        assert_eq!(bits(r.peak), e["peak"].as_str().unwrap(), "{id}: peak");
    }
}

#[test]
fn a_capture_past_the_range_is_halved_as_in_the_javascript() {
    for e in arr(&fixtures()["nam"], "fit") {
        let w = nam::parse_nam(&nam_text(e["base"].as_str().unwrap()), "x.nam", 44100)
            .unwrap()
            .weights;
        let r = nam::fit_range(&w, di_cut(&e["di_len"]));
        let id = format!("{} {}", e["base"], e["di_len"]);
        assert_eq!(r.halvings as u64, e["halvings"].as_u64().unwrap(), "{id}");
        assert_eq!(f32_ref(&r.weights), e["weights"], "{id}");
    }
}

#[test]
fn the_clip_at_48_khz_and_its_loudness_are_the_javascripts() {
    let n = &fixtures()["nam"];
    for e in arr(n, "to48") {
        assert_eq!(
            f32_ref(&nam::to48(di_cut(&e["di_len"]))),
            e["out"],
            "to48 of {}",
            e["di_len"]
        );
    }
    for e in arr(n, "lufs") {
        let sr = e["sr"].as_u64().unwrap() as u32;
        let x: Vec<f32> = match e["zeros"].as_u64() {
            Some(n) => vec![0.0; n as usize],
            None => {
                let (start, len, gain) = (
                    e["start"].as_u64().unwrap() as usize,
                    e["len"].as_u64().unwrap() as usize,
                    e["gain"].as_f64().unwrap(),
                );
                di()[start..start + len]
                    .iter()
                    .map(|&v| (f64::from(v) * gain) as f32)
                    .collect()
            }
        };
        close(nam::lufs(&x, sr), &e["out"], &format!("lufs {e}"));
    }
    for e in arr(n, "levelTrim") {
        let w = nam::parse_nam(&nam_text(e["base"].as_str().unwrap()), "x.nam", 44100)
            .unwrap()
            .weights;
        let got = nam::level_trim(&w, di_cut(&e["di_len"]), e["rate"].as_u64().unwrap() as u32);
        close(got, &e["out"], &format!("level trim {e}"));
    }
}

#[test]
fn slots_are_packed_as_in_the_javascript() {
    let w = nam::parse_nam(&nam_text("a2lite_48k.nam"), "x.nam", 48000)
        .unwrap()
        .weights;
    for e in arr(&fixtures()["nam"], "packModel") {
        let b = nam::pack_model(e["name"].as_str().unwrap(), &w, e["level"].as_f64().unwrap());
        assert_eq!(b.len() as u64, e["len"].as_u64().unwrap());
        assert_eq!(
            hex(&b[..64]),
            e["header"].as_str().unwrap(),
            "{} {}",
            e["name"],
            e["level"]
        );
        assert_eq!(sha_hex(&b), e["sha"].as_str().unwrap(), "{} {}", e["name"], e["level"]);
    }
}

#[test]
fn an_import_is_the_same_bytes_and_words_as_the_javascripts() {
    for e in arr(&fixtures()["nam"], "entry") {
        let id = format!("{} at {} on {}", e["base"], e["rate"], e["di_len"]);
        let got = nam::entry(
            &nam_text(e["base"].as_str().unwrap()),
            e["file_name"].as_str().unwrap(),
            di_cut(&e["di_len"]),
            e["rate"].as_u64().unwrap() as u32,
        );
        same(
            &id,
            &e["out"],
            got,
            |r| json!({"name": r.name, "len": r.bytes.len(), "sha": sha_hex(&r.bytes), "detail": r.detail}),
        );
    }
}

// ---------------------------------------------------------------- pxir.js

fn wav_json(w: Wav) -> Value {
    json!({"sample_rate": w.sample_rate, "channels": w.channels, "bits": w.bits, "x": f32_ref(&w.x)})
}

fn prepared_json(w: &Wav, rate: u32) -> Result<Value, String> {
    ir::prepare_ir(w, rate).map(|p| json!({"rate": p.rate, "note": p.note, "h": f32_ref(&p.h)}))
}

#[test]
fn wav_files_become_the_javascripts_responses_and_slots() {
    for e in arr(&fixtures()["ir"], "cases") {
        let name = e["file"].as_str().unwrap();
        let bytes = file("wav", &format!("{name}.wav"));
        let parsed = ir::parse_wav(&bytes);
        same(name, &e["parse"], parsed.clone(), wav_json);
        let Ok(w) = parsed else { continue };
        for rate in [44100, 48000] {
            let id = format!("{name} at {rate}");
            let prepared = prepared_json(&w, rate);
            same(&id, &e["prepare"][rate.to_string()], prepared, |v| v);
            for p in arr(e, "pack").iter().filter(|p| p["rate"] == rate) {
                let h = ir::prepare_ir(&w, rate).unwrap().h;
                let b = ir::pack_ir(p["name"].as_str().unwrap(), &h, rate).unwrap();
                assert_eq!(b.len() as u64, p["len"].as_u64().unwrap(), "{id}");
                assert_eq!(hex(&b[..64]), p["header"].as_str().unwrap(), "{id} {}", p["name"]);
                assert_eq!(sha_hex(&b), p["sha"].as_str().unwrap(), "{id} {}", p["name"]);
            }
        }
    }
}

#[test]
fn damaged_wav_files_are_refused_in_the_javascripts_words() {
    for e in arr(&fixtures()["ir"], "errors") {
        let id = e["id"].as_str().unwrap();
        let bytes = unhex(e["wav"].as_str().unwrap());
        let parsed = ir::parse_wav(&bytes);
        same(id, &e["parse"], parsed.clone(), wav_json);
        let prepared = parsed.and_then(|w| prepared_json(&w, 44100));
        same(id, &e["prepare"], prepared, |v| v);
    }
}

#[test]
fn responses_are_packed_for_every_rate_as_in_the_javascript() {
    let ir = &fixtures()["ir"];
    for e in arr(ir, "pack") {
        let id = e["id"].as_str().unwrap();
        let h = f32_of(&unhex(ir["packH"][id].as_str().unwrap()));
        let got = ir::pack_ir(e["name"].as_str().unwrap(), &h, e["rate"].as_u64().unwrap() as u32);
        same(
            &format!("{id} {} {}", e["rate"], e["name"]),
            &e["out"],
            got,
            |b| json!({"len": b.len(), "sha": sha_hex(&b), "header": hex(&b[..64])}),
        );
    }
}

#[test]
fn resampling_is_the_javascripts_to_the_bit() {
    for e in arr(&fixtures()["ir"], "resample") {
        let x = f32_of(&unhex(e["x"].as_str().unwrap()));
        let (sr, count, to) = (
            e["sr"].as_u64().unwrap() as u32,
            e["count"].as_u64().unwrap() as usize,
            e["to"].as_u64().unwrap() as u32,
        );
        assert_eq!(
            hex(&f32_bytes(&ir::resample(&x, sr, count, to))),
            e["out"].as_str().unwrap(),
            "{sr} -> {to}"
        );
    }
}

#[test]
fn file_names_become_slot_names_as_in_the_javascript() {
    for e in arr(&fixtures()["ir"], "irName") {
        assert_eq!(
            ir::ir_name(e["name"].as_str().unwrap()),
            e["out"].as_str().unwrap(),
            "{}",
            e["name"]
        );
    }
}
