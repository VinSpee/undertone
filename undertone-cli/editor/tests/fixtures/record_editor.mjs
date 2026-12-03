// SPDX-License-Identifier: GPL-3.0-only
// Records what docs/pxedit.js does, unchanged, as the golden transcript the Rust port must reproduce (editor/tests/editor.rs):
// a whole session of the web editor's `Editor` against the simulated pedal of tests/edsim.c (the firmware's own editor code,
// preset store and catalogue), operation by operation. For each operation: its arguments, every SysEx message the page sent
// and every one that came back (in the order they happened, a long one in full), and what it returned. The Rust port gets
// the same replies and must send the same messages and return the same answers. Plus the preset-file functions
// (presetToJSON, presetFromJSON, parsePresetFile) on the catalogue the pedal gave, for the cases that exercise each upgrade.
//
//   node undertone-cli/editor/tests/fixtures/record_editor.mjs     rewrites editor.json beside this file
//
// Needs Node 22.11 or newer and a C compiler.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../../../..");
const TMP = mkdtempSync(join(tmpdir(), "undertone-editor-"));
process.on("exit", () => rmSync(TMP, { recursive: true, force: true }));
mkdirSync(TMP, { recursive: true });
const SIM = join(TMP, "edsim");
execFileSync("cc", ["-O1", "-o", SIM, join(ROOT, "tests/edsim.c"), join(ROOT, "firmware/apps/gamut/engine/px_dsp.c"), "-lm"]);

const { Editor, presetToJSON, presetFromJSON, filePresets, parsePresetFile, clonePreset, encodePreset, decodePreset, cleanName } =
  await import(join(ROOT, "docs/pxedit.js"));
const { packModel, NW } = await import(join(ROOT, "docs/pxnam.js"));
const { packIr, IR_LEN } = await import(join(ROOT, "docs/pxir.js"));

const store = new Map();
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
const hex = (b) => Buffer.from(b).toString("hex");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const plain = (x) => JSON.parse(JSON.stringify(x, (_, v) => (v instanceof Uint8Array ? [...v] : v)));

// ---- a fake WebMIDI access over edsim that writes down every message in both directions
function simAccess(args) {
  const child = spawn(SIM, args, { stdio: ["pipe", "pipe", "inherit"] });
  const access = { inputs: new Map(), outputs: new Map() };
  const rec = { events: [], portName: null };
  let port = null, buf = "", readyFn;
  const ready = new Promise((r) => { readyFn = r; });
  child.stdout.on("data", (d) => {
    buf += d.toString();
    let i;
    while ((i = buf.indexOf("\n")) >= 0) {
      const ln = buf.slice(0, i); buf = buf.slice(i + 1);
      if (ln.startsWith("#port ")) {
        const name = ln.slice(6);
        rec.portName = name;
        const input = { name, state: "connected", onmidimessage: null, open: async () => {} };
        const output = { name, state: "connected", open: async () => {},
          send: (b) => { rec.events.push({ s: hex(b) }); child.stdin.write(hex(b) + "\n"); } };
        port = { input, output };
        access.inputs.set(name, input); access.outputs.set(name, output);
        readyFn();
      } else if (ln.startsWith("#")) continue;
      else if (port && port.input.onmidimessage && ln) {
        rec.events.push({ r: ln });
        port.input.onmidimessage({ data: Uint8Array.from(Buffer.from(ln, "hex")) });
      }
    }
  });
  const done = new Promise((r) => child.on("exit", r));
  return { access, ready, rec, pedal: (l) => child.stdin.write(`#pedal ${l}\n`), end: () => { child.stdin.end(); return done; } };
}

// a port that never answers, and one that is not a pedal's
function silentAccess(names) {
  const access = { inputs: new Map(), outputs: new Map() };
  const rec = { events: [], portName: names[0] };
  for (const name of names) {
    access.inputs.set(name, { name, state: "connected", onmidimessage: null, open: async () => {} });
    access.outputs.set(name, { name, state: "connected", open: async () => {}, send: (b) => rec.events.push({ s: hex(b) }) });
  }
  return { access, ready: Promise.resolve(), rec, end: async () => {} };
}

// ---- the bytes that go into slots, made by the page's own packers from fixed numbers
let seed = 7;
const rnd = () => { seed = (seed * 1103515245 + 12345) >>> 0; return seed / 4294967296 - 0.5; };
const weights = Float32Array.from({ length: NW }, () => rnd() * 0.6);
weights[NW - 1] = 0.02;
const model = packModel("MY TEST AMP", weights, -3.5);
const damaged = Uint8Array.from(model); damaged[64 + 100] ^= 0x55;
const h = Float32Array.from({ length: IR_LEN }, (_, i) => Math.exp(-i / 90) * Math.sin(i * 0.3) + (i === 0 ? 0.5 : 0));
const ir = packIr("TEST CAB", h, 44100);

const AMP = 5, CAB = 6;
// each operation: [name, args as JSON]; `run` is how the page's Editor does it
const RUN = {
  connect: (ed) => ed.connect(),
  catalog: (ed) => ed.catalog(),
  state: (ed) => ed.state(),
  set: (ed, [b, w, k, v]) => ed.set(b, w, k, v),
  name: (ed, [s]) => ed.name(s),
  order: (ed, [o]) => ed.order(o),
  put: (ed, [q]) => ed.put(q),
  select: (ed, [s]) => ed.select(s),
  focus: (ed, [b]) => ed.focus(b),
  watch: (ed, [on]) => ed.watch(on),
  list: (ed) => ed.list(),
  slotGet: (ed, [s]) => ed.slotGet(s),
  slotPut: (ed, [s, q, c]) => ed.slotPut(s, q, c),
  commit: (ed) => ed.commit(),
  save: (ed, [s]) => ed.save(s),
  ping: (ed) => ed.ping(),
  diag: (ed) => ed.diag(),
  namList: (ed) => ed.namList(),
  namUpload: (ed, [s, bytes]) => ed.namUpload(s, Uint8Array.from(Buffer.from(bytes, "hex"))),
  namErase: (ed, [s]) => ed.namErase(s),
  irList: (ed) => ed.irList(),
  irUpload: (ed, [s, bytes]) => ed.irUpload(s, Uint8Array.from(Buffer.from(bytes, "hex"))),
  irErase: (ed, [s]) => ed.irErase(s),
};

async function session(title, sim, ops) {
  await sim.ready;
  const ed = new Editor(sim.access);
  const pushes = [];
  ed.onState = (x) => pushes.push(x);
  const out = [];
  for (const [op, args] of ops) {
    sim.rec.events.length = 0;
    pushes.length = 0;
    let result, error = null;
    try {
      if (op === "pedal") { sim.pedal(args[0]); await sleep(150); }
      else if (op === "listen") await sleep(args[0]);
      else if (op === "catalogAgain") result = await ed.catalog();
      else result = await RUN[op](ed, args);
    } catch (e) { error = { code: e.code || null, message: e.message }; }
    if (op === "catalog" || op === "catalogAgain") result = ed.cat;
    out.push({ op, args, events: [...sim.rec.events], pushes: plain(pushes), result: result === undefined ? null : plain(result), error });
  }
  await sim.end();
  return { title, port: sim.rec.portName, ops: out };
}

const clone = (q) => plain(clonePreset(q));
const sessions = [];

// 1. a pedal at 44.1 kHz: everything the editor does, in the order the page's own test does it
{
  const sim = simAccess([]);
  await sim.ready;
  // the first state and the catalogue give the rest of the script its numbers
  const probe = new Editor(sim.access);
  await probe.connect(); await probe.catalog();
  const st = await probe.state();
  const swapped = [...st.preset.order]; [swapped[0], swapped[11]] = [swapped[11], swapped[0]];
  const bad = clonePreset(st.preset); bad.p[0][0] = 100; bad.on[3] = 1; bad.type[4] = 60;
  const staged = (await probe.slotGet(10)).preset;
  const a = clonePreset(staged); a.name = "STAGED A";
  const b2 = clonePreset(staged); b2.name = "STAGED B"; b2.p[AMP][0] = 99;
  await sim.end();
  store.clear();                      // the first catalogue of the session is read in full, not from the probe's cache
  const fresh = simAccess([]);
  sessions.push(await session("a pedal at 44.1 kHz", fresh, [
    ["connect", []], ["catalog", []], ["state", []],
    ["set", [AMP, 0, 0, 77]], ["state", []], ["set", [AMP, 0, 1, 120]], ["set", [AMP, 2, 0, 99]], ["set", [9, 1, 0, 1]],
    ["name", ["my toneé longer than thirteen"]],
    ["order", [swapped]], ["order", [[0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]]],
    ["put", [plain(bad)]], ["focus", [9]], ["state", []],
    ["watch", [true]], ["pedal", [`set ${AMP} 2 33`]], ["set", [AMP, 0, 3, 12]], ["listen", [150]], ["pedal", ["preset 7"]],
    ["ping", []], ["diag", []],
    ["select", [2]], ["set", [AMP, 0, 0, 11]], ["name", ["SAVED THREE"]], ["save", [4]], ["state", []], ["list", []],
    ["slotGet", [10]], ["slotPut", [20, plain(a), false]], ["slotPut", [21, plain(b2), false]], ["commit", []],
    ["slotPut", [4, null, true]], ["list", []], ["slotGet", [21]],
    ["namList", []], ["namUpload", [4, hex(model)]], ["namList", []], ["catalogAgain", []],
    ["namUpload", [5, hex(damaged)]], ["namList", []], ["namErase", [4]], ["namList", []],
    ["irList", []], ["irUpload", [2, hex(ir)]], ["irList", []], ["catalogAgain", []], ["irErase", [2]], ["irList", []],
    ["watch", [false]],
  ]));
}
// 2. a pedal at 48 kHz: INFO carries its rate
sessions.push(await session("a pedal at 48 kHz", simAccess(["--rate", "48000"]), [["connect", []], ["ping", []]]));
// 3. a port that is a pedal's by its name and says nothing; and one that is not a pedal's
sessions.push(await session("a port that never answers", silentAccess(["Donner Pocket X"]), [["connect", []]]));
sessions.push(await session("a port that is not a pedal's", silentAccess(["IAC Driver Bus 1"]), [["connect", []]]));

// ---- preset files, on the catalogue session 1 read
const cat = sessions[0].ops.find((o) => o.op === "catalog").result;
const q0 = sessions[0].ops.find((o) => o.op === "state").result.preset;
const q21 = sessions[0].ops.filter((o) => o.op === "slotGet").at(-1).result.preset;
const files = { cat, base: q0, cases: [] };
const from = (title, o, base = q21) => {
  const r = presetFromJSON(o, cat, base);
  files.cases.push({ title, input: o, base, output: plain(r) });
};
files.to = [{ preset: q21, slot: 21, json: plain(presetToJSON(q21, cat, 21)) }, { preset: q0, slot: null, json: plain(presetToJSON(q0, cat)) }];
from("survives an export", plain(presetToJSON(q21, cat, 21)), q0);
from("an unknown type and block", { name: "X", blocks: [{ block: "AMP", on: true, type: "NO SUCH AMP", params: [1, 2, 3] }, { block: "FOO" }] });
from("a v33 file", { name: "OLD", blocks: [{ block: "AMP", on: true, type: "RECTIFIED" }, { block: "DRV", on: true, type: "MUFF PI" }, { block: "CAB", on: true, type: "4x12 H30" }] });
from("a v36 file naming built-ins", { name: "OLD 36", v: 36, blocks: [{ block: "GT", on: true, type: "NOISE GATE", params: [40, 20, 50, 0, 0] },
  { block: "AMP", on: true, type: "JCM900", params: [60, 40, 55, 70, 80] }, { block: "CAB", on: true, type: "DI (NO CAB)", params: [50, 50, 50, 0, 0] }] });
from("a built-in cabinet", { name: "OLD 42", v: 36, blocks: [{ block: "CAB", on: false, type: "4x12 V30", params: [60, 40, 40, 0, 0] }] });
from("a delay time from before v35", { name: "ECHO", blocks: [{ block: "DLY", on: true, type: "TAPE EP-3", params: [50, 30, 20, 50, 50] }] });
from("a v35 delay", { name: "ECHO", v: 36, blocks: [{ block: "DLY", on: true, type: "TAPE EP-3", params: [50, 30, 20, 50, 50] }] });
from("numbers for types, strings for numbers, junk", { name: 0, v: "36", blocks: [{ block: "AMP", on: 1, type: 0, params: ["7", null, "x", 250, -5.5] }, { block: "DRV", on: 0, type: 99 }] });
from("an order by names", { name: "ORD", v: 36, blocks: [], order: sessions[0].ops[2].result.preset.order.map((i) => cat.blocks[i].label) });
from("an order that is not usable", { name: "ORD", v: 36, blocks: [], order: [0, 0, 1] });
files.parse = [
  filePresets([{ name: "A", blocks: [] }]), { blocks: [{ block: "AMP" }] }, { format: "other", presets: [] }, [1], { x: 1 },
].map((o) => { try { return { text: JSON.stringify(o), ok: plain(parsePresetFile(JSON.stringify(o))) }; } catch (e) { return { text: JSON.stringify(o), error: e.message }; } });
files.names = ["my toneé longer than thirteen", "ok", "", "😀😀😀😀😀😀😀", "tab\there"].map((s) => ({ in: s, out: cleanName(s), out5: cleanName(s, 5) }));
files.codec = [q0, q21].map((q) => ({ preset: q, bytes: encodePreset(q), back: plain(decodePreset(Uint8Array.from(encodePreset(q)))) }));

writeFileSync(join(HERE, "editor.json"), JSON.stringify({ sessions, files }));
console.log(`editor.json: ${sessions.map((s) => `${s.title}: ${s.ops.length} operations, ${s.ops.reduce((n, o) => n + o.events.length, 0)} messages`).join("; ")}`);
