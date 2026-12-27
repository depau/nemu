// Runs the tests of nemu-jit with the wasm backend, in Node:
//
//   node crates/nemu-jit/js/test.mjs [part of a test's name]
//
// NEMU_JIT_EFFORT=n tries n times as much random code. NO_TAIL_CALLS=1 is an engine that does not
// have them, and REFUSE=n one that refuses every n-th module. CARGO_TARGET_DIR works as always.

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import * as nemu_jit from "./nemu_jit.js";

const { NEMU_JIT_EFFORT: effort = 1, NO_TAIL_CALLS: noTailCalls, REFUSE: refuse } = process.env;
const wanted = process.argv[2] ?? "";

const cargo = spawnSync(
  "cargo",
  ["test", "--no-run", "--message-format=json", "--features=wasm", "--target=wasm32-unknown-unknown"],
  {
    cwd: new URL("..", import.meta.url),
    env: { ...process.env, RUSTFLAGS: "-C link-arg=--export-table -C link-arg=--growable-table" },
    stdio: ["ignore", "pipe", "inherit"],
    maxBuffer: 1 << 28,
  },
);
if (cargo.status !== 0) process.exit(1);
const files = cargo.stdout.toString().split("\n").filter(Boolean).map((line) => JSON.parse(line))
  .filter((message) => message.executable).map((message) => message.executable);

// Only the probe of `Compiler::new` is that small and has a tail call.
const isProbe = (module) => module.length < 300 && Buffer.from(module).includes(Buffer.from([0x13, 0, 0]));

let failed = 0;
for (const file of files) {
  const module = new WebAssembly.Module(readFileSync(file));
  // the unit tests are not exported, but `main` runs all of them
  const exports = WebAssembly.Module.exports(module).filter((e) => e.kind === "function").map((e) => e.name);
  const tests = exports.includes("begin") ? exports.filter((n) => !["begin", "main", "__main_void"].includes(n)) : ["main"];
  for (const test of tests.filter((name) => name.includes(wanted))) {
    let exported, modules = 0, refused = 0;
    const instantiate = (at, bytes) => {
      const code = new Uint8Array(exported.memory.buffer, at, bytes);
      modules++;
      if (noTailCalls && isProbe(code) || refuse && modules > 1 && modules % refuse === 0) {
        refused++;
        return 0;
      }
      if (nemu_jit.instantiate(at, bytes)) return 1;
      throw new Error("the generated module is wrong");
    };
    const print = (at, bytes) => console.log("  " + new TextDecoder().decode(new Uint8Array(exported.memory.buffer, at, bytes)));
    const imports = { nemu_jit: { ...nemu_jit, instantiate }, test: { print, effort: () => Number(effort) } };
    exported = new WebAssembly.Instance(module, imports).exports;
    nemu_jit.connect(exported);
    const begin = performance.now();
    let result = "ok";
    try {
      exported.begin?.();
      if (exported[test](0, 0)) result = "FAILED"; // only `main` returns something
    } catch (error) {
      console.log(error.stack);
      result = "FAILED";
    }
    failed += result !== "ok";
    console.log(`${test}: ${result}, ${((performance.now() - begin) / 1e3).toFixed(1)} s, ${modules} modules, ${refused} refused`);
  }
}
process.exit(failed ? 1 : 0);
