// SPDX-License-Identifier: GPL-3.0-only
// Records what docs/pxota.js and docs/pxpkg.js do, unchanged, as the golden transcripts the Rust port must reproduce
// (protocol/tests/midi.rs): the answers of their pure functions to fixed inputs, and whole sessions of the Updater against
// the simulated pedal of tests/devsim.c (the firmware's own update code and loader) and against scripted pedals for what
// that pedal cannot be made to do. A session is the MIDI port's side only: what the page sent (a long message as its
// SHA-256), what came back after each send, which pairs of ports there were, then the steps the page reported and
// how it ended. The Rust port gets the same answers in the same order and must send the same messages, report the same
// steps and end the same way.
//
//   node undertone-cli/protocol/tests/fixtures/record_midi.mjs     rewrites midi.json and midi/ beside this file
//
// Needs Node 22.11 or newer, Python 3 (tests/fixtures.py builds the packages and the flashes) and a C compiler.
import { execFileSync } from "node:child_process";
import { createHash, webcrypto } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

globalThis.crypto ??= webcrypto;
const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../../../..");
const TMP = mkdtempSync(join(tmpdir(), "undertone-midi-"));
process.on("exit", () => rmSync(TMP, { recursive: true, force: true }));
execFileSync("python3", [join(ROOT, "tests/fixtures.py"), TMP], { stdio: "ignore" });
execFileSync("cc", ["-O1", "-Wno-unused-function", "-o", join(TMP, "devsim"), join(ROOT, "tests/devsim.c")]);
process.env.DEVSIM = join(TMP, "devsim");

const ota = await import(join(ROOT, "docs/pxota.js"));
const pkg = await import(join(ROOT, "docs/pxpkg.js"));
const { simAccess } = await import(join(ROOT, "tests/simpedal.mjs"));
const { Updater, TIMING } = ota;

const hex = (b) => Buffer.from(b).toString("hex");
const unhex = (s) => Uint8Array.from(Buffer.from(s, "hex"));
const sha = (b) => createHash("sha256").update(b).digest("hex");
// the package every session sends: Gamut v42's, as the build makes it
const PRODUCT = "PocketX_942";
const fwsc = new Uint8Array(readFileSync(join(TMP, "op42/PocketX_942.fwsc")));
const image = pkg.logicalImage(fwsc);
mkdirSync(join(HERE, "midi"), { recursive: true });
writeFileSync(join(HERE, "midi/PocketX_942.fwsc"), fwsc);

// ---- the answers of the pure functions
const rnd = (() => { let x = 0x2545F491; return () => (x = (Math.imul(x, 1103515245) + 12345) >>> 0) >>> 8 & 0xFF; })();
const bytes = (n) => Array.from({ length: n }, rnd);
const ident = (text) => {
  const d = new Array(34).fill(0); d[1] = 0x59; d[2] = 0x11;
  for (let i = 0; i < text.length; i++) d[6 + i] = text.charCodeAt(i);
  return [0xF0, ...ota.pack7(d), 0xF7];
};
const info = (proto, version, identity, rest = []) => [0xF0, 0x7D, 0x4F, 0x50, 0x01, proto, ...Buffer.from(version + "\0" + identity + "\0"), ...rest, 0xF7];
const cstr = (s) => [...Buffer.from(s + "\0")];
const vectors = { pack7: [], identity: [], info: [], names: [], pkg: [] };
for (const n of [0, 1, 2, 3, 6, 7, 8, 13, 14, 15, 64, 255, 512]) {
  const data = bytes(n), packed = ota.pack7(data);
  vectors.pack7.push({ data: hex(data), packed: hex(packed), back: hex(ota.unpack7(packed)) });
}
vectors.pack7.push({ data: "", packed: "", back: "", unpack: { in: "ff80", out: hex(ota.unpack7([0xFF, 0x80])) } });
const idCases = [ident("PocketX_923"), ident("BlackBox_020"), ident("ota-OpenPocket_924"), ident("PocketX_x"), ident("noversion"),
  ident("A_1"), ident("Model_007"), ident("_5"), ident("ota-Other_001")];
const broken = ident("PocketX_923");
idCases.push(broken.slice(0, -1), broken.slice(1), [0xF0, 0xF7], [0xF0, ...ota.pack7([0, 0x59, 0x30, ...new Array(31).fill(0)]), 0xF7],
  [0xF0, ...ota.pack7(new Array(33).fill(0)), 0xF7]);
for (const p of idCases) vectors.identity.push({ packet: hex(p), id: ota.parseIdentity(p) });
const infoCases = [
  info(1, "v42", "PocketX_942"), info(3, "v42", "BlackBox_942"),
  info(0, "v01", "PocketX_901", [...cstr("starter"), ...cstr("STARTER"), 0x0D, 1]),
  info(0, "v02", "BlackBox_902", [...cstr("my-app"), ...cstr("My App"), 0x0F, 2]),
  info(0, "v01", "PocketX_901", [...cstr("openpocket"), ...cstr("Gamut"), 0x0D, 1]),
  info(0, "v01", "PocketX_901", [...cstr("Bad App"), ...cstr("X"), 0, 0]),
  info(0, "v01", "PocketX_901", [...cstr("x"), ...cstr(""), 0, 0]),
  info(0, "v01", "PocketX_901", [...cstr("abcdefghijklmnop"), ...cstr("N"), 0, 0]),
  [0xF0, 0x7D, 0x4F, 0x50, 0x01, 1, 0x76, 0xF7], [0xF0, 0x7D, 0x4F, 0x50, 0x01, 0xF7], [0xF0, 0x7D, 0x4F, 0x50, 0x02, 1, 0x76, 0, 0x50, 0, 0xF7],
  info(1, "v42", "PocketX_942").slice(0, -1),
];
for (const p of infoCases) vectors.info.push({ packet: hex(p), info: ota.parseInfo(p) });
const identities = [];
for (const [model, versions] of [["PocketX", [1, 16, 17, 99, 899, 900, 923, 942]], ["BlackBox", [20, 21, 22, 23, 24, 899, 900, 924, 942]], ["ota-OpenPocket", [924]], ["ota-Other", [1]], ["Other", [5, 950]]]) {
  for (const version of versions) identities.push({ model, version, text: `${model}_${String(version).padStart(3, "0")}` });
}
const products = [null, { app: "openpocket", name: "Gamut", version: "v42", identity: "x", proto: 1, caps: [], editor: 1 },
  { app: "starter", name: "STARTER", version: "v01", identity: "x", proto: 0, caps: ["stereo", "midi"], editor: 1 }];
for (const id of identities) {
  vectors.names.push({
    id, layout: ota.layoutRefusal(id), newer: ota.newerOfficialWarning(id),
    flags: { ota: ota.IS_OTA(id), ours: ota.OUR_LOADER(id), openpocket: ota.IS_OPENPOCKET(id), official: ota.IS_OFFICIAL(id) },
    names: products.map((p) => ({ product: p, name: ota.firmwareName(id, p), alt: ota.IS_ALT(p) })),
  });
}

// the package functions, on the package and on changes of it. A mutation: product (marker bytes), flip (an offset's
// byte), cut (a length), append (a count of bytes)
function mutate(base, steps) {
  let b = Uint8Array.from(base);
  for (const s of steps) {
    if (s.product !== undefined) {
      for (let i = 0; i < 20; i++) b[i * 0x30 + 0x2F] = i < s.product.length ? (s.product.charCodeAt(i) + i + 1) & 0xFF : 0x7D;
    } else if (s.flip !== undefined) b[s.flip] ^= 0x55;
    else if (s.cut !== undefined) b = b.slice(0, s.cut);
    else if (s.append !== undefined) b = Uint8Array.from([...b, ...new Array(s.append).fill(7)]);
  }
  return b;
}
const entryOf = (b, product, tweak = {}) => ({ product, size: b.length, sha256: sha(b), ...tweak });
const cases = [
  [[], null], [[{ product: "PocketX_016" }], null], [[{ product: "BlackBox_020" }], null], [[{ product: "PocketX_923" }], null],
  [[{ product: "Pocket" }], null], [[{ product: "PocketX_016" }, { flip: 0x40 * 20 + 600 }], null], [[{ cut: 100 }], null],
  [[{ cut: 0x400 + 20 * 0x30 }], null], [[{ append: 5 }], null], [[{ flip: 0x30 * 20 + 0x4000 }], null],
  [[{ flip: 0x30 * 20 + 0x10 }], null], [[{ flip: 2000 }], null], [[{ product: "OtherX_901" }], null],
];
for (const [steps] of cases) {
  const b = mutate(fwsc, steps);
  const one = { steps, productOf: null, logical: null, ufw: null, official: null, verify: [] };
  const sure = async (f) => { try { return { ok: await f() }; } catch (e) { return { error: e.message }; } };
  one.productOf = await sure(() => pkg.productOf(b));
  one.logical = b.length >= 20 * 0x30 ? { len: pkg.logicalImage(b).length, sha256: sha(pkg.logicalImage(b)) } : null;
  one.ufw = b.length >= 20 * 0x30 ? pkg.ufwEntries(pkg.logicalImage(b)) : null;
  one.official = await sure(async () => { const r = await pkg.checkOfficial(b); return { product: r.product, model: r.model, known: r.known, sha256: r.sha256, image: sha(r.image) }; });
  const product = (one.productOf.ok || "x");
  for (const entry of [entryOf(b, product), entryOf(b, product, { size: b.length + 1 }), entryOf(b, product, { sha256: "0".repeat(64) }), entryOf(b, product, { product: "PocketX_999" })]) {
    one.verify.push({ entry, result: await sure(async () => { const r = await pkg.verifyPackage(b, entry); return { product: r.product, model: r.model, image: sha(r.image) }; }) });
  }
  vectors.pkg.push(one);
}
// a known official package is pinned by size, SHA-256 and product: a made-up one with a known identity is "unknown"
vectors.official = pkg.OFFICIAL;
vectors.movedHead = pkg.MOVED_HEAD;

// ---- the sessions
const FAST = { afterUpgrade: 50, afterStep1: 50, loaderWait: 1500, step1Idle: 2500, step2Idle: 2500, afterWrite: 50, backWait: 1500,
  perRequest: 0, poll: 50, rescuePoll: 50, info: 100 };

// records, on any Web MIDI-shaped access, what the page sends and what answers after each send, and the ports it saw
function recording(real, events) {
  const ids = new Map();
  let last = "", n = 0, current = [];
  const idOf = (port) => { if (!ids.has(port)) ids.set(port, ++n); return ids.get(port); };
  const note = () => {
    const ports = { in: [...real.inputs.values()].map((p) => ({ name: p.name, id: idOf(p), connected: p.state !== "disconnected" })),
      out: [...real.outputs.values()].map((p) => ({ name: p.name, id: idOf(p), connected: p.state !== "disconnected" })) };
    const key = JSON.stringify(ports);
    if (key !== last) { last = key; events.push(`p ${key}`); }
  };
  const seen = new WeakSet();
  const wrap = (port, out) => {
    if (seen.has(port)) return port;
    seen.add(port);
    if (out) {
      const send = port.send;
      port.send = (b) => { send(b); events.push(b.length > 64 ? `o sha256:${sha(Uint8Array.from(b)).slice(0, 16)}` : `o ${hex(b)}`); };
    } else {
      let handler = null;
      Object.defineProperty(port, "onmidimessage", {
        get: () => (handler && ((ev) => { events.push(`i ${hex(ev.data)}`); handler(ev); })),
        set: (f) => { handler = f; },
      });
    }
    return port;
  };
  const list = (map, out) => ({ values: () => { note(); return [...map.values()].map((p) => wrap(p, out))[Symbol.iterator](); } });
  return { inputs: list(real.inputs, false), outputs: list(real.outputs, true), note, current: () => current };
}

// a pedal from a script, for what the simulated one cannot do. `spec`: the pair's name, what it is in app mode, the reads
// each step asks, how the first step ends, and the pedal that comes back
function scripted(spec) {
  const access = { inputs: new Map(), outputs: new Map() };
  const state = { mode: "app", queue: [], sent: 0, port: null };
  const NAMES = { app: spec.name, loader: "OTA" };
  const request = (addr, len, fl = 0) => {
    const u = [0, 0x59, 0x30, 8, 0, 0, fl, addr & 0xFF, (addr >>> 8) & 0xFF, (addr >>> 16) & 0xFF, (addr >>> 24) & 0xFF, len & 0xFF, (len >> 8) & 0xFF, 0];
    let s = 0;
    for (let i = 6; i < 14; i++) s += u[i];
    return [0xF0, ...ota.pack7([...u, ~s & 0xFF]), 0xF7];
  };
  const reads = (n, size = 512) => Array.from({ length: n }, (_, i) => request(i * size, size));
  const emit = (b) => state.port && state.port.input.onmidimessage && state.port.input.onmidimessage({ data: Uint8Array.from(b) });
  const mount = (name) => {
    if (state.port) { state.port.input.state = "disconnected"; state.port.output.state = "disconnected"; }
    access.inputs.clear(); access.outputs.clear(); state.port = null;
    if (!name) return;
    const input = { name, state: "connected", onmidimessage: null, open: async () => { if (spec.busy) throw new Error("busy"); } };
    const output = { name, state: "connected", open: async () => {}, send: (b) => { if (output.state === "disconnected") throw new Error("gone"); setTimeout(() => react(b), 0); } };
    state.port = { input, output };
    access.inputs.set(name, input); access.outputs.set(name, output);
  };
  const later = (ms, f) => setTimeout(f, ms);
  const react = (b) => {
    if (!state.port) return;
    const text = hex(b);
    const stage = spec[state.mode];
    if (text === hex([0xF0, 0x00, 0x32, 0x45, 0x00, 0x00, 0x00, 0x40, 0x7F, 0xF7])) { const id = stage && stage.identity; if (id) emit(ident(id)); return; }
    if (text === hex([0xF0, 0x7D, 0x4F, 0x50, 0x01, 0xF7])) { if (stage && stage.info) emit(stage.info); return; }
    if (text === hex([0xF0, 0x22, 0x24, 0x35, 0x7F, 0xF7])) {
      state.mode = state.mode === "app" ? "step1" : "step2";
      state.queue = [...(spec[state.mode].requests || [])];
      emit(state.queue.shift());
      return;
    }
    if (text === hex([0xF0, 0x22, 0x24, 0x35, 0x7D, 0xF7])) { return; }
    const s = spec[state.mode];
    if (!s || !s.requests) return;
    if (state.queue.length) { emit(state.queue.shift()); return; }
    if (state.mode === "step1" && !state.done1) {
      state.done1 = true;
      later(10, () => { mount(null); later(20, () => { state.mode = "loader"; if (spec.loader) mount(NAMES.loader); }); });
    } else if (state.mode === "step2") {
      later(10, () => { mount(null); later(20, () => { state.mode = "back"; if (spec.back) mount(spec.name); }); });
    }
  };
  mount(spec.name);
  if (spec.start === "loader") { state.mode = "loader"; mount(NAMES.loader); }
  const done = (finish) => [...(spec.reads || []), request(finish, 8)];
  return { access, reads, request, done, unplug: () => mount(null), end: async () => {} };
}

const sessions = {};
const steps = [];
const stepFn = (s) => (name, arg) => steps.push([name, arg ?? null]);
const fail = (e) => (e && e.code ? { error: { code: e.code, message: e.message, detail: e.detail } } : { error: { other: String(e && e.message) } });
async function record(name, op, timing, access, finish = async () => {}, meta = {}) {
  const events = [];
  const rec = recording(access, events);
  const u = new Updater(rec, null, timing);
  steps.length = 0;
  let result;
  try {
    const step = stepFn();
    if (op.kind === "identify") { const r = await u.identify(op.product === false ? { product: false } : {}); result = { ok: r }; }
    else if (op.kind === "install") result = { ok: await u.install(image, op.product, step, { app: op.app ?? undefined, acceptNewer: op.acceptNewer }) };
    else if (op.kind === "resume") result = { ok: await u.resume(image, op.product, step, { app: op.app ?? undefined, official: op.official }) };
    else if (op.kind === "rescue") result = { ok: await u.rescue(() => ({ image, product: op.product, app: op.app ?? undefined }), step, { acceptNewer: op.acceptNewer }) };
    else if (op.kind === "rescue_within") {
      const waits = [];
      result = { ok: await u.rescueWithin(() => ({ image, product: op.product }), step, { timeoutMs: op.timeoutMs, acceptNewer: op.acceptNewer,
        loader: op.loader ? { image, product: op.product } : null, onEvent: (k, v) => waits.push(k === "wait" ? "wait" : `retry ${v.code}`) }) };
      result.events = waits;
    } else if (op.kind === "uboot") { await u.uboot(); result = { ok: null }; }
    else if (op.kind === "seen") result = { ok: u.seen() };
    else if (op.kind === "dry_run") {
      // what `node tools/op.mjs flash --dry-run` does: the pedal is identified, then the checks that come before the upgrade
      const d = await u.identify();
      const n = parseInt(op.product.split("_")[1], 10) >= 900;
      result = { ok: d && { id: d.id, name: d.name, product: d.product, model: d.id.model === op.product.split("_")[0],
        layout: n ? ota.layoutRefusal(d.id) : null, newer: n ? ota.newerOfficialWarning(d.id) : null } };
    }
  } catch (e) { result = fail(e); }
  await finish();
  rec.note();
  sessions[name] = { op: { ...op, image: image.length }, ...meta, timing, events, steps: [...steps], result };
}

const flash = (f, ...args) => simAccess([join(TMP, f), ...args]);
async function onDevsim(name, op, { flashFile = "flash_old.bin", args = [], timing = FAST, tamper } = {}) {
  const sim = flash(flashFile, ...args);
  await sim.ready;
  if (tamper) tamper(sim);
  await record(name, op, timing, sim.access, () => sim.end());
}
const install = (extra = {}) => ({ kind: "install", product: PRODUCT, app: "openpocket", ...extra });

await onDevsim("status_gamut_without_info", { kind: "identify" });
await onDevsim("status_gamut_skips_info", { kind: "identify", product: false });
await onDevsim("status_alt_firmware", { kind: "identify" }, { flashFile: "flash_alt.bin" });
await onDevsim("status_official", { kind: "identify" }, { args: ["--stock", "PocketX_016"] });
await onDevsim("dry_run_clean", { kind: "dry_run", product: PRODUCT });
await onDevsim("dry_run_newer_official", { kind: "dry_run", product: PRODUCT }, { args: ["--stock", "PocketX_017"] });
await onDevsim("dry_run_moved_head", { kind: "dry_run", product: PRODUCT }, { flashFile: "flash_v22.bin", args: ["--stock", "BlackBox_023"] });
await onDevsim("dry_run_wrong_model", { kind: "dry_run", product: "BlackBox_942" });
await onDevsim("install_gamut", install());
await onDevsim("install_over_official", install(), { args: ["--stock", "PocketX_016"] });
await onDevsim("install_wrong_model", install({ product: "BlackBox_942" }));
await onDevsim("install_untested_official", install(), { args: ["--stock", "PocketX_017"] });
await onDevsim("install_moved_head_refused", install({ product: "BlackBox_942" }), { flashFile: "flash_v22.bin", args: ["--stock", "BlackBox_023"] });
// a pedal that goes quiet after its fifth read: step one ends "stopped", nothing was written
await onDevsim("install_pedal_goes_quiet", install(), {
  tamper: (sim) => { for (const o of sim.access.outputs.values()) { const send = o.send; let n = 0; o.send = (b) => { if (++n <= 6) send(b); }; } } });
// the cable is pulled after the sixth message
await onDevsim("install_cable_pulled", install(), {
  tamper: (sim) => { const out = [...sim.access.outputs.values()][0], inp = [...sim.access.inputs.values()][0]; const send = out.send; let n = 0;
    out.send = (b) => { send(b); if (++n === 6) { inp.state = "disconnected"; out.state = "disconnected"; } }; } });

// scripted pedals
const happy = (over = {}) => {
  const t = scripted({});
  return scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, loader: { identity: "ota-OpenPocket_924" }, back: { identity: PRODUCT },
    step1: { requests: [t.request(0, 512), t.request(512, 512), t.request(0xE0000000, 8)] },
    step2: { requests: [t.request(0, 512), t.request(512, 512), t.request(0xF0000000, 8)] }, ...over });
};
{
  await record("install_without_product_check", install({ app: null }), FAST, happy().access);
  await record("install_untested_official_accepted", install({ acceptNewer: true }), FAST, happy({ app: { identity: "PocketX_017" } }).access);
  await record("rescue_gamut", { kind: "rescue", product: PRODUCT, app: "openpocket" }, FAST, happy().access);
  await record("rescue_within_gamut", { kind: "rescue_within", product: PRODUCT, timeoutMs: 5000 }, FAST, happy().access);
  await record("rescue_without_product_check", { kind: "rescue", product: PRODUCT, acceptNewer: false }, FAST, happy({ app: { identity: "PocketX_017" } }).access);
}
const bbName = (n) => `BlackBox_${n}`;
const okInfo = info(1, "v42", PRODUCT);
{
  const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" } });
  await record("no_pedal", { kind: "seen" }, FAST, { inputs: new Map(), outputs: new Map() });
  s.unplug();
  await record("install_no_pedal", install(), FAST, s.access);
}
{
  const s = scripted({ name: "OpenPocket", busy: true, app: { identity: "PocketX_923" } });
  await record("install_port_busy", install(), FAST, s.access, async () => {}, { busy: ["OpenPocket"] });
}
{
  await record("unrelated_ports_ignored", { kind: "identify" }, FAST, { inputs: new Map([["x", { name: "IAC Driver Bus 1", state: "connected", open: async () => {}, onmidimessage: null }]]),
    outputs: new Map([["x", { name: "IAC Driver Bus 1", state: "connected", open: async () => {}, send() {} }]]) });
}
{
  // step one ends well and no loader ever appears
  const req = scripted({ name: "OpenPocket" }).reads(3);
  const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, step1: { requests: [...req, scripted({}).request(0xE0000000, 8)] } });
  await record("install_no_loader", install(), FAST, s.access);
}
{
  // the loader refuses the flash head: it asks for 0xF1000002
  const t = scripted({});
  const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, loader: { identity: "ota-OpenPocket_924" }, back: { identity: "PocketX_942" },
    step1: { requests: [t.request(0, 512), t.request(512, 512), t.request(0xE0000000, 8)] },
    step2: { requests: [t.request(0, 512), t.request(0xF1000002, 8)] } });
  await record("install_loader_refuses_head", install(), FAST, s.access);
  // reason 0 is no reason: the page does not tell it from a loader that stopped
  const s0 = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, loader: { identity: "ota-OpenPocket_924" }, back: { identity: "PocketX_942" },
    step1: { requests: [t.request(0, 512), t.request(512, 512), t.request(0xE0000000, 8)] },
    step2: { requests: [t.request(0, 512), t.request(0xF1000000, 8)] } });
  await record("install_loader_refuses_with_no_reason", install(), FAST, s0.access);
}
{
  // the pedal asks for bytes past the end of the package
  const t = scripted({});
  const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, step1: { requests: [t.request(0, 512), t.request(image.length - 100, 512)] } });
  await record("install_request_past_end", install(), FAST, s.access);
  const s2 = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, step1: { requests: [t.request(0, 600)] } });
  await record("install_request_too_long", install(), FAST, s2.access);
}
{
  // written and checked, but the pedal comes back as another version, then as another product
  const t = scripted({});
  const run = async (name, backIdentity, backInfo, op) => {
    const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, loader: { identity: "ota-OpenPocket_924" },
      back: { identity: backIdentity, info: backInfo },
      step1: { requests: [t.request(0, 512), t.request(0xE0000000, 8)] }, step2: { requests: [t.request(0, 512), t.request(0xF0000000, 8)] } });
    await record(name, op, FAST, s.access);
  };
  await run("install_comes_back_as_another_version", "PocketX_923", null, install());
  await run("install_comes_back_as_another_product", PRODUCT, info(0, "v01", PRODUCT, [...cstr("starter"), ...cstr("STARTER"), 0x0D, 1]), install());
  await run("install_comes_back_as_gamut", PRODUCT, okInfo, install());
  await run("install_comes_back_unsure_of_itself", PRODUCT, null, install());
  await run("install_back_info_is_junk", PRODUCT, [0xF0, 0x7D, 0xF7], install());
  const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" }, loader: { identity: "ota-OpenPocket_924" },
    step1: { requests: [t.request(0, 512), t.request(0xE0000000, 8)] }, step2: { requests: [t.request(0, 512), t.request(0xF0000000, 8)] } });
  await record("install_pedal_never_comes_back", install(), FAST, s.access);
}
{
  const t = scripted({});
  const loader = (identity, extra = {}) => scripted({ name: "OTA", start: "loader", loader: { identity }, back: { identity: PRODUCT },
    step2: { requests: [t.request(0, 512), t.request(1024, 512), t.request(0xF0000000, 8)] }, ...extra });
  // scripted() starts in app mode on a pair named OTA; in loader mode its own reads begin at the upgrade command
  await record("resume_our_loader", { kind: "resume", product: PRODUCT, app: "openpocket" }, FAST, loader("ota-OpenPocket_924").access);
  await record("resume_foreign_loader_refused", { kind: "resume", product: PRODUCT }, FAST, loader("ota-Vendor_001").access);
  await record("resume_foreign_loader_official", { kind: "resume", product: PRODUCT, official: true }, FAST, loader("ota-Vendor_001").access);
  await record("resume_nothing_in_update_mode", { kind: "resume", product: PRODUCT }, FAST, scripted({ name: "OpenPocket", app: { identity: "PocketX_923" } }).access);
  const s = scripted({ name: "OpenPocket", app: { identity: "PocketX_923" } });
  await record("uboot_key", { kind: "uboot" }, FAST, s.access);
  await record("uboot_no_pedal", { kind: "uboot" }, FAST, { inputs: new Map(), outputs: new Map() });
}
{
  // rescue: a pedal that has not appeared yet; nothing answers and the time runs out
  await record("rescue_within_times_out", { kind: "rescue_within", product: PRODUCT, timeoutMs: 400 }, FAST, { inputs: new Map(), outputs: new Map() });
}

writeFileSync(join(HERE, "midi.json"), JSON.stringify({
  package: { file: "midi/PocketX_942.fwsc", product: PRODUCT, size: fwsc.length, sha256: sha(fwsc), image: image.length, imageSha256: sha(image) },
  timing: TIMING, vectors, sessions,
}, null, 1) + "\n");
console.log(`midi.json: ${Object.keys(sessions).length} sessions, ${Object.values(vectors).reduce((n, v) => n + (Array.isArray(v) ? v.length : 0), 0)} vectors`);
