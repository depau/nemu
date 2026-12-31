// A thread of the Rust side. It can block, but for the page it is only a worker that sends messages.

import * as nemu_jit from "./nemu_jit.js";

const FILES = ["fd_prestat_get", "fd_prestat_dir_name", "fd_fdstat_get", "fd_fdstat_set_flags", "fd_close", "fd_filestat_get",
  "fd_filestat_set_size", "fd_filestat_set_times", "fd_read", "fd_pread", "fd_write", "fd_seek", "fd_sync", "fd_readdir", "path_open",
  "path_create_directory", "path_filestat_get", "path_unlink_file", "path_remove_directory", "path_rename"];
const NOTSUP = 58;
/** Thrown through the Rust side to leave it: this worker goes on as a thread that the page calls. */
const SERVE = Symbol("serve");

let module, memory, files, threads, exports;
const box = new Int32Array(new SharedArrayBuffer(8)), nap = new Int32Array(new SharedArrayBuffer(4));
const u8 = (at, length) => new Uint8Array(memory.buffer, at, length);
const view = () => new DataView(memory.buffer);
const sleep = (ms) => Atomics.wait(nap, 0, 0, ms);
const time = (clock) => BigInt(Math.round(((clock ? 0 : performance.timeOrigin) + performance.now()) * 1e6));

const wasi = {
  clock_time_get(clock, _, at) { view().setBigUint64(at, time(clock), true); return 0; },
  random_get(at, length) {
    for (let done = 0; done < length; done += 65536) {
      const part = crypto.getRandomValues(new Uint8Array(Math.min(65536, length - done)));
      u8(at + done, part.length).set(part);
    }
    return 0;
  },
  environ_sizes_get(count, size) { view().setUint32(count, 0, true); view().setUint32(size, 0, true); return 0; },
  environ_get: () => 0,
  sched_yield: () => 0,
  proc_exit(code) { throw new Error(`the emulator ended with ${code}`); },
  sock_accept: () => NOTSUP,
  sock_shutdown: () => NOTSUP,
  /** Only for sleeping: the first clock that rings. */
  poll_oneoff(list, events, count, result) {
    let least = Infinity, which = 0;
    const v = view();
    for (let i = 0; i < count; i++) {
      const at = list + 48 * i;
      if (v.getUint8(at + 8) !== 0) return NOTSUP;
      const until = v.getBigUint64(at + 24, true), clock = v.getUint32(at + 16, true);
      const wait = Number(v.getUint16(at + 40, true) & 1 ? until - time(clock) : until) / 1e6;
      if (wait < least) [least, which] = [wait, i];
    }
    if (least > 0) sleep(least);
    u8(events, 32).fill(0);
    u8(events, 8).set(u8(list + 48 * which, 8));
    view().setUint32(result, 1, true);
    return 0;
  },
};
for (const name of FILES) wasi[name] = (...args) => {
  box[0] = 0;
  files.postMessage({ name, args, box });
  Atomics.wait(box, 0, 0);
  return box[1];
};

function instance() {
  exports = new WebAssembly.Instance(module, {
    env: { memory }, wasi_snapshot_preview1: wasi, nemu_jit,
    wasi: {
      "thread-spawn"(start) {
        const number = Atomics.add(threads, 0, 1) + 1;
        postMessage({ spawn: { number, start } });
        return number;
      },
    },
    nemu: { serve() { throw SERVE; }, time_zone: () => -60 * new Date().getTimezoneOffset() },
  }).exports;
  nemu_jit.connect({ memory, __indirect_function_table: exports.__indirect_function_table });
}

// ---- Calls. What the objects are: src/web.rs

const KINDS = { bytes: [0, Uint8Array], int: [1, Int32Array], long: [2, BigInt64Array], short: [3, Int16Array] };
const make = (kind, length) => exports.nemu_make(KINDS[kind][0], length);
const inside = (object, kind) => new KINDS[kind][1](memory.buffer, exports.nemu_data(object), exports.nemu_length(object));

function text(string) {
  const bytes = new TextEncoder().encode(string), object = make("bytes", bytes.length);
  inside(object, "bytes").set(bytes);
  return object;
}

const string = (object) => object ? new TextDecoder().decode(inside(object, "bytes").slice()) : null;

function call(name, returns, args) {
  const made = [], outs = [];
  const keep = (object) => (made.push(object), object);
  const call = exports.nemu_begin();
  const given = args.map((arg) => {
    if (arg === null) return 0;
    if (typeof arg === "boolean") return +arg;
    if (typeof arg === "string") return keep(text(arg));
    if (Array.isArray(arg)) {
      const all = keep(exports.nemu_make(4, arg.length));
      arg.forEach((one, i) => { const object = text(one); view().setUint32(exports.nemu_data(all) + 4 * i, object, true); });
      return all;
    }
    if (arg.out) { const object = keep(make(arg.out, arg.size)); outs.push([object, arg.out]); return object; }
    if (arg.in) { const kind = arg.in instanceof Int16Array ? "short" : "bytes", object = keep(make(kind, arg.in.length)); inside(object, kind).set(arg.in); return object; }
    return arg;
  });
  let value = exports[`Java_eu_depau_nemu_Native_${name}`](call, 0, ...given);
  const thrown = keep(exports.nemu_end(call));
  if (returns === "boolean") value = value !== 0;
  if (returns === "string") value = string(keep(value));
  if (returns === "ints") value = value ? inside(keep(value), "int").slice() : null;
  if (returns === "strings") {
    const all = keep(value), count = all ? exports.nemu_length(all) : 0;
    value = Array.from({ length: count }, (_, i) => string(view().getUint32(exports.nemu_data(all) + 4 * i, true)));
  }
  const result = { value, outs: outs.map(([object, kind]) => inside(object, kind).slice()) };
  const said = string(thrown);
  made.forEach((object) => exports.nemu_drop(object));
  if (said !== null) throw { kind: said[0] === "i" ? "io" : "state", message: said.slice(1) };
  return result;
}

/** Tell the page whatever changes about a phone, until it is closed. The page takes one thing after the other. */
function watch(phone, taken) {
  let seen = 0n, shown = 0, texts = null, results = 0, size = 16384;
  try {
    while (true) {
      const { value: count } = call("waitForChange", "long", [phone, seen, 1000]);
      if (count < 0n) return;
      seen = count;
      const status = call("status", "void", [phone, { out: "int", size: 13 }]).outs[0];
      const now = { status, serial: status[6], picture: null, texts: null, results: null, cameraNotice: call("cameraNotice", "string", [phone]).value };
      now.progress = call("progress", "void", [phone, { out: "long", size: 2 }]).outs[0];
      if (texts !== status[7]) { texts = status[7]; now.texts = call("texts", "string", [phone]).value; }
      if (results !== status[11]) { results = status[11]; now.results = call("results", "string", [phone]).value; }
      while (status[6] !== shown) {
        try {
          const { value, outs } = call("picture", "int", [phone, { out: "bytes", size }, shown]);
          [shown, now.serial, now.picture] = [value, value, outs[0]];
          break;
        } catch (error) {
          if (error.message !== "the buffer is too small" || size > 1 << 24) throw error;
          size *= 2;
        }
      }
      Atomics.store(taken, 0, 0);
      postMessage({ watched: phone, now }, now.picture ? [now.picture.buffer] : []);
      Atomics.wait(taken, 0, 0, 2000);
      sleep(5); // more often than any screen shows pictures is of no use
    }
  } catch (error) {
    if (error.kind !== "state") throw error; // it was closed just now
  } finally {
    postMessage({ watched: phone, now: null });
  }
}

onmessage = ({ data: it }) => {
  try {
    if (it.module) ({ module, memory, files, threads } = it);
    else if (it.first) { instance(); exports._initialize(); postMessage({ ready: true }); }
    else if (it.serve) exports.nemu_serve();
    else if (it.ring) postMessage({ ring: exports.nemu_ring() });
    else if (it.thread) {
      instance();
      try {
        exports.wasi_thread_start(it.thread.number, it.thread.start);
        exports = null;
        postMessage({ ended: true });
      } catch (error) {
        if (error !== SERVE) throw error;
        postMessage({ serves: true });
      }
    } else if (it.watch !== undefined) { watch(it.watch, it.taken); postMessage({ free: true }); }
    else {
      try {
        const { value, outs } = call(it.name, it.returns, it.args);
        postMessage({ id: it.id, value, outs });
      } catch (error) {
        if (!error.kind) throw error;
        postMessage({ id: it.id, error });
      }
    }
  } catch (error) {
    postMessage({ died: `${error?.stack ?? error}` });
  }
};
