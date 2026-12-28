// What nemu-jit imports on wasm32, as the module "nemu_jit":
//
//   import * as nemu_jit from "./nemu_jit.js";
//   const { instance } = await WebAssembly.instantiateStreaming(fetch("emulator.wasm"), { nemu_jit });
//   nemu_jit.connect(instance.exports);
//
// before the first `Translator::new`, which otherwise finds that it cannot run generated code.
// The emulator must export its memory and its function table, and the table must be able to
// grow: link it with `-C link-arg=--export-table -C link-arg=--growable-table`.
//
// This holds one instance of the emulator. Everything happens on the thread that calls it.

let memory, table;

export function connect(exports) {
  memory = exports.memory;
  table = exports.__indirect_function_table;
}

export const now = () => performance.now();

export function table_grow(slots) {
  try {
    return table.grow(slots);
  } catch {
    return -1;
  }
}

export function table_clear(slot) {
  table.set(slot, null);
}

// The functions of the module keep it alive, and they are only in the table: when their slots
// are cleared, the engine frees the module.
export function instantiate(at, bytes) {
  try {
    // a copy, since no engine compiles from memory that threads share
    const module = new WebAssembly.Module(new Uint8Array(memory.buffer, at, bytes).slice());
    new WebAssembly.Instance(module, { e: { m: memory, t: table } });
    return 1;
  } catch (error) {
    console.warn("nemu-jit:", error);
    return 0;
  }
}
