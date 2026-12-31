// The Rust side for a web page: `Native.kt` with promises. The page itself never blocks: each thread is a worker, and
// so is whoever has the files. See README.md.

const IDLE = 2, CALLERS = 6, MOST = 24;

class Nemu {
  #base; #module; #memory; #files; #first; #ring; #context;
  #threads = new Int32Array(new SharedArrayBuffer(4));
  #idle = []; #callers = []; #count = 0; #waiting = [];
  #answers = new Map(); #next = 0; #watches = new Map(); #scratch = 0; #made = 0;
  /** While [start](#start) runs: rejects it when a worker cannot even be loaded. */
  #starting = null;
  /** False: this browser cannot keep files, so everything is gone when the page is closed. */
  lasts = true;
  /** The emulator itself has failed, and nothing works any more. */
  ondied = (why) => console.error("nemu:", why);

  async start(base) {
    this.#base = base;
    if (!globalThis.crossOriginIsolated) throw new Error("the server of this page does not send the headers that Nemu needs (COOP and COEP)");
    // One page at a time has the files. The lock goes when the page does.
    const alone = await new Promise((tell) => navigator.locks.request("nemu", { ifAvailable: true }, (lock) => {
      tell(!!lock);
      return lock && new Promise(() => {});
    }));
    if (!alone) throw new Error("Nemu is open in another tab already");
    navigator.storage?.persist?.();
    this.#module = await WebAssembly.compileStreaming(fetch(new URL("nemu.wasm", base)));
    this.#memory = new WebAssembly.Memory({ initial: 1024, maximum: 32768, shared: true });
    this.#files = new Worker(new URL("files.js", base), { type: "module" });
    this.lasts = await new Promise((tell, fail) => {
      this.#files.onerror = (e) => fail(new Error(e.message || "a part of Nemu could not be loaded"));
      this.#files.onmessage = ({ data }) => "lasts" in data ? tell(data.lasts) : this.#answer(data);
      this.#files.postMessage({ memory: this.#memory });
    });
    for (let i = 0; i < CALLERS + IDLE; i++) this.#idle.push(this.#worker());
    this.#first = this.#worker();
    try {
      // A worker that cannot even be loaded fails the start, so the page says so instead of staying dark.
      await new Promise((tell, fail) => {
        this.#starting = (why) => fail(new Error(why || "a part of Nemu could not be loaded"));
        this.#first.ready = tell;
        this.#first.postMessage({ first: true });
      });
    } finally { this.#starting = null; }
    for (let i = 0; i < CALLERS; i++) this.#serve();
  }

  // WebKit (322883) refuses the worker's import of nemu_jit.js when several module workers that a
  // service worker answers load the same script at once: one fetch of each URL wins, and the others
  // are checked against a response without the worker's headers. A different address every time
  // makes every worker fetch its own copy. The file itself is the same behind any question mark.
  #worker() {
    const worker = new Worker(new URL(`thread.js?${this.#made++}`, this.#base), { type: "module" });
    const { port1, port2 } = new MessageChannel();
    this.#files.postMessage({ port: port1 }, [port1]);
    worker.postMessage({ module: this.#module, memory: this.#memory, files: port2, threads: this.#threads }, [port2]);
    worker.onerror = (e) => this.#starting ? this.#starting(e.message) : this.ondied(e.message);
    worker.onmessage = ({ data: it }) => {
      if (it.spawn) {
        (this.#idle.pop() ?? this.#worker()).postMessage({ thread: it.spawn });
        while (this.#idle.length < IDLE) this.#idle.push(this.#worker());
      } else if (it.ended) this.#idle.length < 2 * IDLE ? this.#idle.push(worker) : worker.terminate();
      else if (it.serves || it.free) this.#free(worker);
      else if (it.ready) worker.ready();
      else if ("ring" in it) this.#ring(it.ring);
      else if ("watched" in it) this.#watches.get(it.watched)?.(it.now);
      else if (it.died) this.ondied(it.died);
      else { this.#answer(it); this.#free(worker); }
    };
    return worker;
  }

  #serve() {
    this.#count++;
    this.#first.postMessage({ serve: true });
  }

  #free(worker) {
    const next = this.#waiting.shift();
    if (next) worker.postMessage(next); else this.#callers.push(worker);
  }

  #ask(message) {
    const worker = this.#callers.pop();
    if (worker) return worker.postMessage(message);
    this.#waiting.push(message);
    if (this.#count < MOST) this.#serve();
  }

  #answer({ id, value, outs, error }) {
    const [tell, fail] = this.#answers.get(id);
    this.#answers.delete(id);
    if (error !== undefined) fail(error); else tell(outs ? { value, outs } : value);
  }

  #later(send) {
    return new Promise((tell, fail) => {
      const id = this.#next++;
      this.#answers.set(id, [tell, fail]);
      send(id);
    });
  }

  /** `returns`: "void", "int", "long", "boolean", "string", "strings" or "ints". Arguments: numbers for Int, BigInts for
   *  Long, booleans, strings, null, arrays of strings; `{ out: "int" | "long" | "short" | "bytes", size }` comes back in
   *  `outs`; `{ in: Int16Array | Uint8Array }`. An error is `{ kind: "io" | "state", message }`. */
  call = (name, returns, args) => this.#later((id) => this.#ask({ id, name, returns, args }));

  /** `f` hears what changes about an open phone, see `watch` in thread.js, and null when it is closed. */
  watch(phone, f) {
    const taken = new Int32Array(new SharedArrayBuffer(4));
    this.#watches.set(phone, (now) => {
      if (!now) this.#watches.delete(phone);
      try { f(now); } finally {
        Atomics.store(taken, 0, 1);
        Atomics.notify(taken, 0);
      }
    });
    this.#ask({ watch: phone, taken });
  }

  /** A path at which Rust can read this file. Nothing is copied. */
  offer = (blob, name) => this.#later((id) => this.#files.postMessage({ id, what: "offer", blob, name }));
  forget = (path) => this.#later((id) => this.#files.postMessage({ id, what: "forget", path }));
  /** A new path, for a file that does not last. */
  scratch = (name) => `/tmp/${this.#scratch++}-${name.replaceAll("/", "_")}`;
  /** A Blob, or null if there is no such file. */
  read = (path) => this.#later((id) => this.#files.postMessage({ id, what: "read", path }));
  folders = (path) => this.#later((id) => this.#files.postMessage({ id, what: "folders", path }));
  remove = (path) => this.#later((id) => this.#files.postMessage({ id, what: "remove", path }));
  rename = (path, to) => this.#later((id) => this.#files.postMessage({ id, what: "rename", path, to }));
  write = (path, bytes) => this.#later((id) => this.#files.postMessage({ id, what: "write", path, bytes }));

  /** Play this phone. Browsers want the user to do something first: it begins with the next key or click. */
  async sound(phone) {
    await this.call("playSound", "void", [phone, true]);
    if (this.#context) return;
    const context = this.#context = new AudioContext({ sampleRate: 48000, latencyHint: "interactive" });
    const ring = await new Promise((tell) => { this.#ring = tell; this.#first.postMessage({ ring: true }); });
    await context.audioWorklet.addModule(new URL("sound.js", this.#base));
    new AudioWorkletNode(context, "nemu", {
      numberOfInputs: 0, outputChannelCount: [2], processorOptions: { buffer: this.#memory.buffer, ring },
    }).connect(context.destination);
    const resume = () => { if (context.state !== "running") context.resume(); };
    for (const what of ["pointerdown", "keydown"]) addEventListener(what, resume, true);
    resume();
  }
}

/** `base`: the URL of the folder with these files. An Error says to the user why it does not work. */
export async function start(base) {
  const nemu = new Nemu();
  await nemu.start(base);
  return nemu;
}
