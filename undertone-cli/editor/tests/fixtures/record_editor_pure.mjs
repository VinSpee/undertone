// SPDX-License-Identifier: GPL-3.0-only
// Records what docs/pxnam.js, docs/pxir.js and docs/pxmidi.js do, unchanged, as the golden answers the Rust ports
// (editor/src/nam.rs, ir.rs, midimap.rs) must reproduce (editor/tests/pure.rs): fixed inputs and the JavaScript's outputs.
// A large array is recorded as its length and the SHA-256 of its bytes (a Float32Array as its little-endian bytes), and a
// double as the hex of its IEEE bits, so the Rust side is compared exactly. The exception is a loudness (lufs, levelTrim): it
// goes through Math.tan and Math.log10, which V8 builds with the machine's own contraction of a*b+c (an FMA on arm64), so the
// JavaScript itself answers in a different last place on different machines. It is recorded to nine decimals.
//
//   node undertone-cli/editor/tests/fixtures/record_editor_pure.mjs     rewrites pure.json, wav/ and nam/ beside this file
//
// The inputs are made here, deterministically (a seeded generator, no dates): the WAV files of wav/ (every sample format,
// channel count and rate the reader knows, with pre-delay, long and short) and the .nam files of nam/ (a synthetic A2-Lite
// of three kinds of number spelling, a SlimmableContainer, an A1 file, broken ones). The real capture of
// tests/fixtures/nam_cavlabs4_gain7_boosted.nam and the DI clip docs/nam_di.wav are read from where they are.
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../../../..");
const nam = await import(join(ROOT, "docs/pxnam.js"));
const ir = await import(join(ROOT, "docs/pxir.js"));
const midi = await import(join(ROOT, "docs/pxmidi.js"));
mkdirSync(join(HERE, "wav"), { recursive: true });
mkdirSync(join(HERE, "nam"), { recursive: true });

const sha = (b) => createHash("sha256").update(b).digest("hex");
const hex = (b) => Buffer.from(b).toString("hex");
const f32bytes = (a) => Buffer.from(a.buffer, a.byteOffset, a.length * 4);
const f32 = (a) => ({ len: a.length, sha: sha(f32bytes(a)) });
const bits = (x) => { const b = Buffer.alloc(8); b.writeDoubleBE(x); return b.toString("hex"); };
const arrayBuffer = (buf) => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
const attempt = (f) => { try { return { ok: f() }; } catch (e) { return { err: e.message }; } };

const mulberry32 = (seed) => () => {
  seed = (seed + 0x6D2B79F5) >>> 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const out = { consts: {}, midi: {}, crc16: [], pack7: [], nam: {}, ir: {} };

// ---------------------------------------------------------------- constants
out.consts = {
  KERNELS: nam.KERNELS, DILATIONS: nam.DILATIONS, HEAD_K: nam.HEAD_K, NW: nam.NW, REF_LUFS: nam.REF_LUFS,
  SLOT_BYTES: nam.SLOT_BYTES, RANGE: nam.RANGE, CAPTURE_CREDITS: nam.CAPTURE_CREDITS,
  IR_LEN: ir.IR_LEN, IR_BYTES: ir.IR_BYTES, IR_CHUNK: ir.IR_CHUNK, IR_VERSION: ir.IR_VERSION, FACTORY_IR: ir.FACTORY_IR,
};

// ---------------------------------------------------------------- pxmidi.js
{
  const R = mulberry32(11), pick = (a) => a[Math.floor(R() * a.length)];
  const m = {};
  m.consts = { NBLK: midi.NBLK, NPAR: midi.NPAR, CC_MASTER: midi.CC_MASTER, CC_TOGGLE0: midi.CC_TOGGLE0, CC_ON0: midi.CC_ON0, CC_TYPE0: midi.CC_TYPE0 };
  m.ccParam = [];
  for (let b = 0; b < 12; b++) for (let k = 0; k < 5; k++) m.ccParam.push([b, k, midi.ccParam(b, k)]);
  m.blocks = Array.from({ length: 12 }, (_, b) => [b, midi.ccOn(b), midi.ccToggle(b), midi.ccType(b)]);
  m.ccTarget = Array.from({ length: 256 }, (_, cc) => [cc, midi.ccTarget(cc)]);
  m.toCc = []; for (let v = -5; v <= 130; v++) m.toCc.push([v, midi.toCc(v)]);
  m.fromCc = []; for (let c = -5; c <= 255; c++) m.fromCc.push([c, midi.fromCc(c)]);
  m.typeToCc = []; m.typeFromCc = [];
  for (const n of [1, 2, 3, 5, 8, 12, 13, 16, 40, 127, 128]) {
    for (let t = -1; t <= Math.min(n + 2, 130); t++) m.typeToCc.push([t, n, midi.typeToCc(t, n)]);
    for (let c = 0; c <= 127; c++) m.typeFromCc.push([c, n, midi.typeFromCc(c, n)]);
  }
  m.decode = [];
  for (let s = 0x70; s <= 0xFF; s++) {
    for (const d of [[s], [s, 0x45], [s, 0x45, 0x7F], [s, 0xC5, 0xFF], [s, 0x45, 0x00, 0x12]]) m.decode.push([d, midi.decode(d)]);
  }
  m.decode.push([[], midi.decode([])]);

  const tgts = () => pick([
    { kind: "param", b: Math.floor(R() * 12), k: Math.floor(R() * 5) }, { kind: "on", b: Math.floor(R() * 3), mode: pick(["follow", "toggle"]) },
    { kind: "type", b: Math.floor(R() * 3) }, { kind: "preset", step: pick([1, -1]) }]);
  const mappings = (n) => Array.from({ length: n }, (_, i) => ({ id: `m${i}`, src: { ch: 1 + Math.floor(R() * 2), cc: 80 + Math.floor(R() * 3) }, tgt: tgts(), slot: pick([null, null, 0, 1]) }));
  m.resolve = [];
  for (let i = 0; i < 200; i++) {
    const list = mappings(Math.floor(R() * 7));
    const msg = pick([{ type: "cc", ch: 1 + Math.floor(R() * 2), cc: 80 + Math.floor(R() * 3), value: Math.floor(R() * 128) },
      { type: "cc", ch: 1, cc: 80, value: 5 }, { type: "pc", ch: 1, program: 80 }, { type: "note", ch: 2, note: 81, value: 90 }, { type: "clock" }]);
    const slot = pick([0, 1, 2]);
    m.resolve.push({ mappings: list, msg, slot, ids: midi.resolve(list, msg, slot).map((x) => x.id) });
  }
  m.action = [];
  for (let i = 0; i < 300; i++) {
    const mapping = mappings(1)[0], on = Array.from({ length: 12 }, () => R() < 0.5), ntypes = Array.from({ length: 12 }, () => 1 + Math.floor(R() * 20));
    if (mapping.tgt.kind === "on" && i % 2) mapping.tgt.b = Math.floor(R() * 12);
    const value = pick([0, 1, 63, 64, 65, 100, 127, Math.floor(R() * 128)]);
    m.action.push({ mapping, value, on, ntypes, out: midi.action(mapping, value, { on: (b) => on[b], ntypes: (b) => ntypes[b] }) });
  }
  m.learn = [];
  for (let i = 0; i < 100; i++) {
    let list = mappings(Math.floor(R() * 5));
    const steps = [];
    for (let s = 0; s < 3; s++) {
      const src = { ch: 1 + Math.floor(R() * 2), cc: 80 + Math.floor(R() * 3) }, tgt = tgts(), slot = pick([null, null, 0, 1]), id = `n${i}_${s}`;
      steps.push({ src, tgt, slot, id });
    }
    let end = list;
    for (const s of steps) end = midi.learn(end, s.src, s.tgt, s.slot, s.id);
    m.learn.push({ start: list, steps, end });
  }
  const good = { id: "g", src: { ch: 3, cc: 20 }, tgt: { kind: "param", b: 2, k: 4 }, slot: null };
  const variants = [
    good, { ...good, slot: 0 }, { ...good, slot: 126 }, { ...good, slot: 127 }, { ...good, slot: -1 }, { ...good, slot: "0" }, { ...good, slot: 1.5 },
    (({ slot, ...r }) => r)(good), { ...good, src: { ch: 0, cc: 20 } }, { ...good, src: { ch: 16, cc: 127 } }, { ...good, src: { ch: 17, cc: 20 } },
    { ...good, src: { ch: 3, cc: 128 } }, { ...good, src: { ch: 3, cc: -1 } }, { ...good, src: { ch: "3", cc: 20 } }, { ...good, src: null }, { ...good, src: {} },
    (({ tgt, ...r }) => r)(good), { ...good, tgt: null }, { ...good, tgt: { kind: "nope" } }, { ...good, tgt: { kind: "param", b: 12, k: 0 } },
    { ...good, tgt: { kind: "param", b: 11, k: 5 } }, { ...good, tgt: { kind: "param", b: 11, k: 4 } }, { ...good, tgt: { kind: "param", b: 1 } },
    { ...good, tgt: { kind: "on", b: 4, mode: "follow" } }, { ...good, tgt: { kind: "on", b: 4, mode: "toggle" } }, { ...good, tgt: { kind: "on", b: 4 } },
    { ...good, tgt: { kind: "on", b: 4, mode: "hold" } }, { ...good, tgt: { kind: "type", b: 0 } }, { ...good, tgt: { kind: "type", b: -1 } },
    { ...good, tgt: { kind: "type", b: 12 } }, { ...good, tgt: { kind: "preset", step: 1 } }, { ...good, tgt: { kind: "preset", step: -1 } },
    { ...good, tgt: { kind: "preset", step: 0 } }, { ...good, tgt: { kind: "preset", step: 2 } }, { ...good, tgt: { kind: "preset" } },
    null, 5, "x", [], {},
  ];
  m.cleanMappings = [{ list: variants, out: midi.cleanMappings(variants) }];
  for (const v of variants) m.cleanMappings.push({ list: [v], out: midi.cleanMappings([v]) });
  for (const v of [null, "x", {}, 5, [], { length: 1 }]) m.cleanMappings.push({ list: v, out: midi.cleanMappings(v) });
  out.midi = m;
}

// ---------------------------------------------------------------- crc16 and pack7
{
  const R = mulberry32(5);
  for (const n of [0, 1, 2, 7, 8, 100, 1000]) {
    const data = Array.from({ length: n }, () => Math.floor(R() * 256));
    for (const c of [0, 0xFFFF, 0x1234]) out.crc16.push({ data: hex(data), c, out: nam.crc16(data, c) });
    out.pack7.push({ data: hex(data), out: hex(nam.pack7(data)) });
  }
  out.crc16.push({ data: hex([0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39]), c: 0, out: nam.crc16([0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39]) });
}

// ---------------------------------------------------------------- the DI clip
const diFile = readFileSync(join(ROOT, "docs/nam_di.wav"));
const di = nam.readDi(arrayBuffer(diFile));
const diSlice = (n) => di.slice(0, n);
const diCut = (n) => (n === "full" ? di : di.slice(0, n));

// ---------------------------------------------------------------- pxnam.js
{
  const N = out.nam;
  N.readDi = { real: f32(di) };
  const chunk = (id, body) => { const h = Buffer.alloc(8); h.write(id, 0, "latin1"); h.writeUInt32LE(body.length, 4); return Buffer.concat([h, body, body.length & 1 ? Buffer.alloc(1) : Buffer.alloc(0)]); };
  const riff = (...chunks) => Buffer.concat([Buffer.from("RIFF\0\0\0\0WAVE", "latin1"), ...chunks]);
  const samples = Buffer.alloc(12); [0, 16384, -16384, 32767, -32768, 1].forEach((v, i) => samples.writeInt16LE(v, 2 * i));
  const huge = Buffer.alloc(8); huge.write("data", 0, "latin1"); huge.writeUInt32LE(0x80000000, 4);
  const lie = Buffer.alloc(8); lie.write("data", 0, "latin1"); lie.writeUInt32LE(100, 4);
  N.readDiCases = [
    ["samples", riff(chunk("data", samples))], ["after odd chunk", riff(chunk("LIST", Buffer.from("abc")), chunk("data", samples))],
    ["empty data", riff(chunk("data", Buffer.alloc(0)))], ["odd data size", riff(chunk("data", Buffer.from([1, 2, 3])))],
    ["no data", riff(chunk("fmt ", Buffer.alloc(16)))], ["nothing", Buffer.alloc(12)], ["short", Buffer.alloc(5)],
    ["data longer than the file", riff(lie, samples)], ["data over 2 GB", riff(huge)],
  ].map(([id, buf]) => ({ id, wav: hex(buf), out: attempt(() => f32(nam.readDi(arrayBuffer(buf)))) }));

  // ---- the .nam files
  const f32short = (v) => { for (let p = 1; p <= 9; p++) { const n = Number(v.toPrecision(p)); if (Math.fround(n) === v) return n; } return v; };
  const layer = (c) => ({ input_size: 1, condition_size: 1, head: { out_channels: 1, kernel_size: 16, bias: true }, channels: c,
    kernel_sizes: nam.KERNELS, dilations: nam.DILATIONS, activation: nam.KERNELS.map(() => ({ type: "LeakyReLU", negative_slope: 0.01 })),
    bottleneck: c, head1x1: { active: false }, layer1x1: { active: true }, gating_mode: nam.KERNELS.map(() => "none") });
  const model = (weights, rate) => ({ version: "0.7.0", architecture: "WaveNet", config: { layers: [layer(3)], head: null, head_scale: weights[nam.NW - 1] }, weights, ...(rate ? { sample_rate: rate } : {}) });
  // an A2-Lite network: the weights are noise of size `amp` (the rechannel `rech` times that), its head_scale `head`
  const weights = (seed, amp, rech, head, spell) => {
    const R = mulberry32(seed);
    const w = Array.from({ length: nam.NW }, () => (R() - 0.5) * amp);
    for (let c = 0; c < 3; c++) w[c] *= rech;
    w[nam.NW - 1] = head;
    return spell === "double" ? w : w.map((v) => (spell === "f32" ? f32short(Math.fround(v)) : Math.fround(v)));
  };
  const files = {
    "a2lite_48k.nam": { ...model(weights(1, 0.6, 1, 1.5, "f32"), 48000), metadata: { name: "Fixture Amp ñ", modeled_by: "nobody" } },
    "a2lite_441.nam": model(weights(2, 0.5, 1, 2.5, "double"), 44100),
    "a2lite_hot_96k.nam": { ...model(weights(3, 0.8, 55, 0.01, "f32long"), 96000), metadata: { name: "  hot capture with a long name" } },
    "a2lite_silent.nam": model(Array.from({ length: nam.NW }, () => 0), 48000),
    "container.nam": { version: "0.7.0", architecture: "SlimmableContainer", sample_rate: 44100, metadata: { name: "Container Amp" },
      config: { submodels: [{ max_value: 0.5, model: { ...model([0.1, 0.2], 48000), config: { layers: [layer(8)], head: null } } },
        { max_value: 1, model: (({ sample_rate, ...r }) => r)(model(weights(4, 0.5, 1, 1.5, "f32"), 0)) }] } },
    "container_full_only.nam": { architecture: "SlimmableContainer", config: { submodels: [{ model: { ...model([0.1], 48000), config: { layers: [layer(8)], head: null } } }] } },
    "a1.nam": { version: "0.5.4", architecture: "WaveNet", config: { layers: [{ channels: 16, dilations: [1, 2, 4] }], head: null, head_scale: 0.02 }, weights: [0.1, 0.2], sample_rate: 48000 },
  };
  const texts = { cavlabs4: readFileSync(join(ROOT, "tests/fixtures/nam_cavlabs4_gain7_boosted.nam"), "utf8") };
  for (const [file, j] of Object.entries(files)) { texts[file] = JSON.stringify(j); writeFileSync(join(HERE, "nam", file), texts[file]); }
  const first = (file) => JSON.stringify(files[file].weights[0]);
  const edit = (base, replace) => replace.reduce((t, [a, b]) => { if (!t.includes(a)) throw new Error(`${base}: no ${a}`); return t.replace(a, b); }, texts[base]);
  const parse = (c) => { const text = edit(c.base, c.replace ?? []); return { ...c, out: attempt(() => { const m = nam.parseNam(text, c.file_name, c.rate); return { name: m.name, sample_rate: Number(m.sampleRate), note: m.note, weights: f32(m.weights) }; }) }; };

  const w0 = first("a2lite_48k.nam"), w1 = first("a2lite_441.nam");
  const cases = [];
  for (const rate of [44100, 48000]) {
    for (const base of ["cavlabs4", ...Object.keys(files)]) cases.push({ base, file_name: `${base.replace(/\.nam$/, "")}.nam`, rate });
  }
  cases.push({ base: "a2lite_441.nam", file_name: "My Test Amp.NAM", rate: 48000 }, { base: "a2lite_441.nam", file_name: "x.nam", rate: 44100 },
    { base: "a2lite_441.nam", file_name: "", rate: 44100 }, { base: "a2lite_441.nam", file_name: "Ünïcode \u{1F3B8} cab.nam", rate: 44100 },
    { base: "a2lite_441.nam", file_name: "nam", rate: 44100 }, { base: "a2lite_441.nam", file_name: ".nam.nam", rate: 44100 });
  const variants = [
    [[[`"weights":[${w0},`, '"weights":[null,"0.25",true,']], "weights written as null, a string and true"],
    [[[`"weights":[${w0},`, '"weights":[1e39,']], "a weight beyond single precision"],
    [[[`"weights":[${w0},`, '"weights":[1e999,']], "a weight beyond double precision"],
    [[[`"weights":[${w0},`, '"weights":["abc",']], "a weight that is text"],
    [[[`"weights":[${w0},`, '"weights":[{},']], "a weight that is an object"],
    [[[`"weights":[${w0},`, '"weights":[" 0x",']], "a weight that is odd text"],
    [[[`"weights":[${w0},`, '"weights":[[],']], "a weight that is an empty list"],
    [[['"negative_slope":0.01', '"negative_slope":0.02']], "another slope"],
    [[['"negative_slope":0.01', '"negative_slope":"0.01"']], "a slope written as text"],
    [[['"negative_slope":0.01', '"negative_slope":null']], "no slope"],
    [[['"type":"LeakyReLU"', '"type":"ReLU"']], "another activation"],
    [[['"bias":true', '"bias":false']], "no head bias"],
    [[['"layer1x1":{"active":true}', '"layer1x1":{"active":false}']], "no layer 1x1"],
    [[['"layer1x1":{"active":true}', '"layer1x1":null']], "a null layer 1x1"],
    [[['"head1x1":{"active":false}', '"head1x1":{"active":true}']], "head 1x1 active"],
    [[['"head1x1":{"active":false}', '"head1x1":0']], "head 1x1 off"],
    [[['"gating_mode":["none",', '"gating_mode":["gated",']], "gated"],
    [[['"gating_mode":["none",', '"gating_mode":[null,']], "gating null"],
    [[['"kernel_sizes":[6,', '"kernel_sizes":[7,']], "another kernel"],
    [[['"dilations":[1,', '"dilations":[2,']], "another dilation"],
    [[['"channels":3,', '"channels":3,"conv_pre_film":{"active":true},']], "a film"],
    [[['"channels":3,', '"channels":3,"head1x1_post_film":{"active":false},']], "a film that is off"],
    [[['"channels":3,', '"channels":8,']], "channels and bottleneck differ"],
    [[['"input_size":1', '"input_size":2']], "two inputs"],
    [[['"head":null', '"head":{}']], "a config head"],
    [[['"sample_rate":48000', '"sample_rate":48000.4']], "a rate that rounds to the pedal's"],
    [[['"sample_rate":48000', '"sample_rate":22050']], "22.05 kHz"],
    [[['"sample_rate":48000', '"sample_rate":"96000"']], "a rate written as text"],
    [[['"sample_rate":48000', '"sample_rate":0']], "no rate"],
    [[['"name":"Fixture Amp ñ"', '"name":"  lower case name that runs on and on"']], "a long name"],
    [[['"name":"Fixture Amp ñ"', '"name":"ßïı \u{1F3B8}x"']], "special case mapping"],
    [[['"name":"Fixture Amp ñ"', '"name":"abcdefghij kl"']], "a name cut at a space"],
    [[['"name":"Fixture Amp ñ"', '"name":""']], "an empty name"],
  ];
  for (const [replace, why] of variants) for (const rate of [44100, 48000]) cases.push({ base: "a2lite_48k.nam", replace, file_name: "variant.nam", rate, why });
  cases.push({ base: "a2lite_441.nam", replace: [[`"weights":[${w1},`, `"weights":[`]], file_name: "short.nam", rate: 44100, why: "a weight short" },
    { base: "a2lite_441.nam", replace: [['"weights":[', '"weights":"abc",  "x":[']], file_name: "text.nam", rate: 44100, why: "weights are text" },
    { base: "a2lite_441.nam", replace: [['"weights":[', '"weights":{"n":1},  "x":[']], file_name: "obj.nam", rate: 44100, why: "weights are an object" },
    { base: "a2lite_441.nam", replace: [['"weights":[', '"weights":0,  "x":[']], file_name: "zero.nam", rate: 44100, why: "weights are 0" },
    { base: "a2lite_441.nam", replace: [['"weights":[', '"weights":7,  "x":[']], file_name: "seven.nam", rate: 44100, why: "weights are a number" });
  N.parse = cases.map(parse);
  const inline = ["", "{", "not json", "[1]", "{}", '"x"', "5", "true", '{"architecture":"LSTM"}', '{"architecture":5}', '{"architecture":""}',
    '{"architecture":{"a":1}}', '{"architecture":["a",null,2]}', '{"architecture":"WaveNet"}', '{"architecture":"WaveNet","config":{}}',
    '{"architecture":"WaveNet","config":{"layers":[]}}',
    '{"architecture":"SlimmableContainer"}', '{"architecture":"SlimmableContainer","config":{"submodels":[]}}',
    '{"architecture":"SlimmableContainer","config":{"submodels":[{}]}}', '{"architecture":"SlimmableContainer","config":5}',
    '{"architecture":"WaveNet","config":{"layers":[{"channels":16}]},"weights":[1]}'];
  N.parseInline = inline.flatMap((text) => [44100].map((rate) => ({ text, file_name: "x.nam", rate, out: attempt(() => { const m = nam.parseNam(text, "x.nam", rate); return { name: m.name, sample_rate: Number(m.sampleRate), note: m.note, weights: f32(m.weights) }; }) })));

  // ---- the network, on short stretches of the DI clip
  const lite = ["a2lite_48k.nam", "a2lite_441.nam", "a2lite_hot_96k.nam", "cavlabs4"];
  const W = (base) => nam.parseNam(texts[base], "x.nam").weights;
  N.net = [];
  for (const base of lite) for (const [start, len, gain] of [[2000, 3000, 1], [0, 1, 1], [100, 5, 1], [0, 0, 1], [5000, 2500, 3.9]]) {
    const x = di.slice(start, start + len).map((v) => v * gain), r = nam.a2Net(W(base), x);
    N.net.push({ base, start, len, gain, y: f32(r.y), peak: bits(r.peak) });
  }
  // ---- fitRange: a capture past the range needs halvings
  N.fit = [];
  for (const [base, n] of [["cavlabs4", 44100], ["cavlabs4", 3000], ["a2lite_hot_96k.nam", 44100], ["a2lite_hot_96k.nam", 6000], ["a2lite_48k.nam", 6000], ["a2lite_silent.nam", 3000], ["a2lite_441.nam", 100], ["a2lite_441.nam", 0]]) {
    const w = W(base), r = nam.fitRange(w, diSlice(n));
    N.fit.push({ base, di_len: n, halvings: r.halvings, weights: f32(r.weights) });
  }
  // ---- to48 and lufs
  N.to48 = [0, 1, 147, 1000, 30000].map((n) => ({ di_len: n, out: f32(nam.to48(diSlice(n))) }));
  N.lufs = [];
  for (const sr of [44100, 48000, 32000]) {
    for (const [start, len, gain] of [[0, 44100, 1], [0, 90000, 0.05], [20000, 30000, 4], [0, 17640, 1], [0, 17639, 1], [0, 30000, 0.0001], [0, 100000, 1]]) {
      const x = di.slice(start, start + len).map((v) => v * gain);
      N.lufs.push({ sr, start, len, gain, out: Number(nam.lufs(x, sr).toFixed(9)) });
    }
    N.lufs.push({ sr, zeros: 50000, out: Number(nam.lufs(new Float32Array(50000), sr).toFixed(9)) });
  }
  N.levelTrim = [];
  for (const [base, n] of [["a2lite_48k.nam", 30000], ["a2lite_441.nam", 25000], ["a2lite_hot_96k.nam", 30000], ["a2lite_silent.nam", 20000], ["cavlabs4", 25000], ["a2lite_48k.nam", 0], ["a2lite_441.nam", 258000]]) {
    for (const rate of [44100, 48000, 96000]) {
      if (n > 100000 && rate !== 44100) continue;
      const w = W(base);
      N.levelTrim.push({ base, di_len: n, rate, out: Number(nam.levelTrim(w, diSlice(n), rate).toFixed(9)) });
    }
  }
  // ---- packModel
  const w48 = W("a2lite_48k.nam");
  N.packModel = [];
  for (const name of ["my amp", "ÀÉ ünï", "twelve chars!!", "", "\u{1F600}x", "x\ty", "UPPER"]) {
    for (const level of [0, -3.456, 23.999, -0.004, 24, -24, 12.345, 0.005, -0.005, 1.005, 327.67, -327.68, 400]) {
      const b = nam.packModel(name, w48, level);
      N.packModel.push({ name, level, len: b.length, sha: sha(b), header: hex(b.slice(0, 64)) });
    }
  }
  // ---- namEntry: the whole import
  N.entry = [];
  for (const [base, file_name, rate, n] of [["cavlabs4", "big.nam", 48000, "full"], ["a2lite_441.nam", "Fixture 44.nam", 44100, "full"], ["a2lite_48k.nam", "fixture.nam", 48000, 20000],
    ["a2lite_48k.nam", "fixture.nam", 44100, 20000], ["a2lite_hot_96k.nam", "hot.nam", 48000, 50000], ["a2lite_silent.nam", "silent.nam", 44100, 5000], ["container.nam", "container.nam", 44100, 20000],
    ["container.nam", "container.nam", 48000, 20000], ["cavlabs4", "big.nam", 44100, 46000], ["a1.nam", "a1.nam", 44100, 100], ["container_full_only.nam", "full.nam", 48000, 100]]) {
    N.entry.push({ base, file_name, rate, di_len: n, out: attempt(() => { const r = nam.namEntry(texts[base], file_name, diCut(n), rate); return { name: r.name, len: r.bytes.length, sha: sha(r.bytes), detail: r.detail }; }) });
  }
}

// ---------------------------------------------------------------- pxir.js
{
  const I = out.ir;
  const R = mulberry32(99);
  const u8 = (n) => Buffer.alloc(n);
  const chunk = (id, body) => { const h = Buffer.alloc(8); h.write(id, 0, "latin1"); h.writeUInt32LE(body.length, 4); return Buffer.concat([h, body, body.length & 1 ? Buffer.alloc(1) : Buffer.alloc(0)]); };
  const head = (...chunks) => { const b = Buffer.concat([Buffer.from("RIFF\0\0\0\0WAVE", "latin1"), ...chunks]); b.writeUInt32LE(b.length - 8, 4); return b; };
  const fmtBody = ({ tag, ch, rate, bits, ext }) => {
    const b = u8(ext ? 40 : 16);
    b.writeUInt16LE(ext ? 0xFFFE : tag, 0); b.writeUInt16LE(ch, 2); b.writeUInt32LE(rate, 4); b.writeUInt32LE(rate * ch * (bits >> 3), 8); b.writeUInt16LE(ch * (bits >> 3), 12); b.writeUInt16LE(bits, 14);
    if (ext) { b.writeUInt16LE(22, 16); b.writeUInt16LE(bits, 18); b.writeUInt16LE(tag, 24); }
    return b;
  };
  // an impulse response: faint noise before the onset (below 1% of the peak), then a decaying ring and noise
  const impulse = ({ frames, pre, ch, rate }) => Array.from({ length: ch }, (_, c) => Float64Array.from({ length: frames }, (_, f) => {
    if (f < pre) return 0.003 * (R() - 0.5);
    const n = f - pre, tau = rate * 0.004;
    // rounded to 1e-6: exp and sin differ in the last place between machines, which a 64-bit file would keep
    return Math.round((Math.exp(-n / tau) * (0.5 * Math.sin(0.21 * n * (c + 1)) + 0.4 * (R() - 0.5)) + (n === 0 ? 0.3 : 0)) * 1e6) / 1e6;
  }));
  const wav = (o) => {
    const sig = impulse(o), peak = Math.max(...sig.map((s) => Math.max(...s.map(Math.abs)))), gain = 0.9 / peak;
    const frame = (o.bits >> 3) * o.ch, body = Buffer.alloc(o.frames * frame);
    for (let f = 0; f < o.frames; f++) for (let c = 0; c < o.ch; c++) {
      const v = sig[c][f] * gain, at = f * frame + c * (o.bits >> 3);
      if (o.tag === 3 && o.bits === 32) body.writeFloatLE(v, at);
      else if (o.tag === 3) body.writeDoubleLE(v, at);
      else if (o.bits === 8) body.writeUInt8(Math.round(v * 127) + 128, at);
      else if (o.bits === 16) body.writeInt16LE(Math.round(v * 32767), at);
      else if (o.bits === 24) body.writeIntLE(Math.round(v * 8388607), at, 3);
      else body.writeInt32LE(Math.round(v * 2147483647), at);
    }
    return head(...(o.before ?? []), chunk("fmt ", fmtBody(o)), ...(o.between ?? []), chunk("data", body));
  };
  const spec = {
    mono16_441_short: { rate: 44100, ch: 1, bits: 16, tag: 1, frames: 300, pre: 0 },
    mono16_441_long_pre: { rate: 44100, ch: 1, bits: 16, tag: 1, frames: 2600, pre: 150 },
    mono16_441_1024: { rate: 44100, ch: 1, bits: 16, tag: 1, frames: 1024, pre: 0 },
    mono16_441_1025: { rate: 44100, ch: 1, bits: 16, tag: 1, frames: 1025, pre: 0 },
    mono16_48_1024: { rate: 48000, ch: 1, bits: 16, tag: 1, frames: 1024, pre: 0 },
    mono16_48_1025: { rate: 48000, ch: 1, bits: 16, tag: 1, frames: 1025, pre: 0 },
    stereo24_48_long: { rate: 48000, ch: 2, bits: 24, tag: 1, frames: 2400, pre: 90 },
    stereo16_48_short: { rate: 48000, ch: 2, bits: 16, tag: 1, frames: 700, pre: 0 },
    mono32_96_long: { rate: 96000, ch: 1, bits: 32, tag: 1, frames: 3200, pre: 300 },
    monof32_441_long: { rate: 44100, ch: 1, bits: 32, tag: 3, frames: 1500, pre: 40 },
    stereof32_48_long: { rate: 48000, ch: 2, bits: 32, tag: 3, frames: 1300, pre: 0 },
    monof64_882_long: { rate: 88200, ch: 1, bits: 64, tag: 3, frames: 3000, pre: 10 },
    mono8_22050: { rate: 22050, ch: 1, bits: 8, tag: 1, frames: 800, pre: 20 },
    ext24_48: { rate: 48000, ch: 2, bits: 24, tag: 1, frames: 1500, pre: 30, ext: true },
    extf32_441: { rate: 44100, ch: 1, bits: 32, tag: 3, frames: 1500, pre: 0, ext: true },
    mono24_192_long: { rate: 192000, ch: 1, bits: 24, tag: 1, frames: 4000, pre: 500 },
    mono16_32k: { rate: 32000, ch: 1, bits: 16, tag: 1, frames: 1200, pre: 12 },
    mono24_8k: { rate: 8000, ch: 1, bits: 24, tag: 1, frames: 120, pre: 0 },
    impulse1: { rate: 44100, ch: 1, bits: 16, tag: 1, frames: 1, pre: 0 },
    chunks16_441: { rate: 44100, ch: 1, bits: 16, tag: 1, frames: 1100, pre: 20, before: [chunk("LIST", Buffer.from("INFOabc"))], between: [chunk("fact", u8(4)), chunk("cue ", Buffer.from("xyz"))] },
  };
  const files = {};
  for (const [name, o] of Object.entries(spec)) files[name] = wav(o);
  // a data chunk that claims more than the file holds
  { const w = wav(spec.mono16_441_short); const at = w.indexOf("data") + 4; const b = Buffer.from(w); b.writeUInt32LE(0x7FFFFFF0, at); files.data_too_long = b; }
  { const w = wav({ ...spec.mono16_441_short, frames: 301 }); files.odd_tail = w.subarray(0, w.length - 1); }
  files.silent = head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate: 44100, bits: 16 })), chunk("data", u8(200)));
  { const b = u8(8); b.writeFloatLE(5e-7, 0); b.writeFloatLE(-4e-7, 4); files.faint = head(chunk("fmt ", fmtBody({ tag: 3, ch: 1, rate: 48000, bits: 32 })), chunk("data", b)); }
  { const b = u8(8); b.writeFloatLE(Infinity, 0); b.writeFloatLE(0.5, 4); files.infinite = head(chunk("fmt ", fmtBody({ tag: 3, ch: 1, rate: 48000, bits: 32 })), chunk("data", b)); }
  { const b = u8(8); b.writeFloatLE(NaN, 0); b.writeFloatLE(0.5, 4); files.nan = head(chunk("fmt ", fmtBody({ tag: 3, ch: 1, rate: 48000, bits: 32 })), chunk("data", b)); }
  for (const [name, rate] of [["rate_8000", 8000], ["rate_384000", 384000]]) { const b = u8(8); b.writeInt16LE(1000, 0); b.writeInt16LE(-3000, 2); b.writeInt16LE(500, 4); files[name] = head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate, bits: 16 })), chunk("data", b.subarray(0, 6))); }
  const small = (o) => { const b = u8(8); b.writeInt16LE(1000, 0); b.writeInt16LE(-3000, 2); return head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate: 44100, bits: 16, ...o })), chunk("data", b)); };
  const errors = {
    short4: Buffer.from("RIFF"), short11: Buffer.from("RIFF\0\0\0\0WAV"), rifx: Buffer.from("RIFX\0\0\0\0WAVE"), wavx: Buffer.from("RIFF\0\0\0\0WAVX"),
    nodata: head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate: 44100, bits: 16 }))), nofmt: head(chunk("data", u8(8))), nothing: head(),
    empty: head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate: 44100, bits: 16 })), chunk("data", u8(0))),
    one_byte: head(chunk("fmt ", fmtBody({ tag: 1, ch: 2, rate: 44100, bits: 16 })), chunk("data", u8(3))),
    ch0: small({ ch: 0 }), rate7999: small({ rate: 7999 }), rate384001: small({ rate: 384001 }), bits20: small({ bits: 20 }), bits12: small({ bits: 12 }),
    float16: small({ tag: 3, bits: 16 }), adpcm: small({ tag: 2 }), tag0: small({ tag: 0 }), float24: small({ tag: 3, bits: 24 }), ext_float16: small({ tag: 3, bits: 16, ext: true }),
    bits0: small({ bits: 0 }), bits4: small({ bits: 4 }),
    bits0_empty: head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate: 44100, bits: 0 })), chunk("data", u8(0))),
    truncated_ext: head(chunk("fmt ", fmtBody({ tag: 1, ch: 1, rate: 44100, bits: 16, ext: true }).subarray(0, 16)), chunk("data", u8(0))),
    short_fmt: head(chunk("fmt ", u8(4)), chunk("data", u8(0))),
    short_fmt_data: head(chunk("fmt ", u8(2)), chunk("data", u8(10))),
  };
  I.files = {};
  const parsed = (buf) => attempt(() => { const w = ir.parseWav(arrayBuffer(buf)); return { sample_rate: w.sampleRate, channels: w.channels, bits: w.bits, x: f32(w.x) }; });
  const prepare = (buf, rate) => attempt(() => { const p = ir.prepareIr(ir.parseWav(arrayBuffer(buf)), rate); return { rate: p.rate, note: p.note, h: f32(p.h) }; });
  I.cases = [];
  for (const [name, buf] of Object.entries(files)) {
    writeFileSync(join(HERE, "wav", `${name}.wav`), buf);
    const c = { file: name, parse: parsed(buf), prepare: {}, pack: [] };
    for (const rate of [44100, 48000]) {
      const p = attempt(() => { const w = ir.parseWav(arrayBuffer(buf)); const r = ir.prepareIr(w, rate); return r; });
      c.prepare[rate] = prepare(buf, rate);
      if (p.ok) for (const nm of [ir.irName(`${name}.wav`), "Cab É 1"]) { const b = ir.packIr(nm, p.ok.h, rate); c.pack.push({ name: nm, rate, len: b.length, sha: sha(b), header: hex(b.slice(0, 64)) }); }
    }
    I.cases.push(c);
  }
  I.errors = Object.entries(errors).map(([id, buf]) => ({ id, wav: hex(buf), parse: parsed(buf), prepare: prepare(buf, 44100) }));
  // packIr straight from a response: every rate, the shorter and the longer than a slot, a silent one, odd values
  const hs = { ramp: Float32Array.from({ length: 1024 }, (_, i) => Math.sin(i * 0.37) * Math.exp(-i / 300)), short: Float32Array.from([0.5, -1.25, 0.125]), empty: new Float32Array(0), zeros: new Float32Array(1024),
    longer: Float32Array.from({ length: 1030 }, (_, i) => (i === 1029 ? 8 : Math.cos(i) * 0.2)), over: Float32Array.from({ length: 1024 }, (_, i) => (i % 2 ? 1e30 : -1e30)),
    inf: Float32Array.from({ length: 1024 }, (_, i) => (i === 3 ? Infinity : 0.25)), nan: Float32Array.from({ length: 1024 }, (_, i) => (i === 3 ? NaN : 0.25)),
    half: Float32Array.from({ length: 1024 }, (_, i) => (i % 3 - 1) * 0.5 * (i % 7 === 0 ? 1 : 0.5)) };
  I.packH = Object.fromEntries(Object.entries(hs).map(([id, h]) => [id, hex(f32bytes(h))]));
  I.pack = [];
  for (const [id, h] of Object.entries(hs)) for (const rate of [44100, 48000, 96000, 22050, 0]) {
    for (const name of ["x", "A very long name indeed"]) I.pack.push({ id, rate, name, out: attempt(() => { const b = ir.packIr(name, h, rate); return { len: b.length, sha: sha(b), header: hex(b.slice(0, 64)) }; }) });
  }
  I.resample = [];
  const sig = Float32Array.from({ length: 50 }, (_, i) => Math.fround(Math.sin(i * 0.3) * (1 - i / 60)));
  for (const [sr, count, to] of [[44100, 64, 48000], [48000, 40, 44100], [96000, 30, 44100], [44100, 60, 44100], [22050, 64, 44100], [44100, 0, 48000], [192000, 20, 48000], [44100, 70, 48000]]) {
    const r = ir.resample(sig, sr, count, to);
    I.resample.push({ x: hex(f32bytes(sig)), sr, count, to, out: hex(f32bytes(r)) });
  }
  I.irName = ["Mesa_4x12 V30.wav", "a.WAV", ".wav", "", "   ", "very long file name for cabinet.wav", "Ünïcode_Ca.wav", "x.wav.wav", "_a_", "emoji\u{1F600}.wav", "noext", "ab.wavx", "  spaced  .wav", "twelve chars!.wav", "ab cd efgh i.wav", "ß.wav"]
    .map((name) => ({ name, out: ir.irName(name) }));
}

writeFileSync(join(HERE, "pure.json"), JSON.stringify(out));
console.log(`pure.json: ${Buffer.byteLength(JSON.stringify(out))} bytes`);
