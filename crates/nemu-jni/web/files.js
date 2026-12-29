// The files of the Rust side, in a worker of its own: all threads ask here, and wait. It answers the file calls of WASI.
//
// What is below /data and /cache lasts. The browser's private file system (OPFS) cannot rename folders and knows no
// times, so it only holds the contents, in files with numbers. Which names they have is in a tree, written to two files
// in turn: one of them is always whole, and every rename happens at once or not at all.

const BADF = 8, EXIST = 20, INVAL = 28, IO = 29, ISDIR = 31, NOENT = 44, NOSPC = 51, NOTDIR = 54, NOTEMPTY = 55;
const LASTING = ["data", "cache"];
class Errno extends Error { constructor(number) { super(`errno ${number}`); this.number = number; } }
const fail = (number) => { throw new Errno(number); };

let memory, store, trees = [], turn = 0, sequence = 0, numbers = 1, dirty = false;
const now = () => BigInt(Math.round((performance.timeOrigin + performance.now()) * 1e3)) * 1000n;
const folder = () => ({ names: new Map(), time: now() });
const root = folder();
for (const name of [...LASTING, "tmp", "offered"]) root.names.set(name, folder());
const open = new Map();
let nextFile = 4, nextOffer = 0;

// ---- The tree on the disk

const sum = (text) => { let a = 1; for (let i = 0; i < text.length; i++) a = Math.imul(a, 31) + text.charCodeAt(i) | 0; return a; };
const pack = (node) => node.names ? { t: `${node.time}`, n: [...node.names].map(([name, of]) => [name, pack(of)]) } : { t: `${node.time}`, i: node.id, s: node.size };
const unpack = (it) => it.n ? { names: new Map(it.n.map(([name, of]) => [name, unpack(of)])), time: BigInt(it.t) } : { id: it.i, size: it.s, time: BigInt(it.t), users: 0 };

function keep() {
  if (!dirty || !store) return;
  const text = JSON.stringify([++sequence, numbers, LASTING.map((name) => pack(root.names.get(name)))]);
  const bytes = new TextEncoder().encode(`${sum(text)} ${text}`);
  const file = trees[turn ^= 1];
  file.truncate(0);
  file.write(bytes, { at: 0 });
  file.flush();
  dirty = false;
}

async function begin() {
  try {
    store = await (await navigator.storage.getDirectory()).getDirectoryHandle("nemu", { create: true });
    let best = null;
    for (const name of ["tree.0", "tree.1"]) {
      const file = await (await store.getFileHandle(name, { create: true })).createSyncAccessHandle();
      trees.push(file);
      const bytes = new Uint8Array(file.getSize());
      file.read(bytes, { at: 0 });
      const text = new TextDecoder().decode(bytes), cut = text.indexOf(" ");
      if (cut < 0 || +text.slice(0, cut) !== sum(text.slice(cut + 1))) continue;
      const it = JSON.parse(text.slice(cut + 1));
      if (!best || it[0] > best[0]) { best = it; turn = trees.length - 1; }
    }
    const known = new Set(["tree.0", "tree.1"]);
    if (best) {
      [sequence, numbers] = best;
      const walk = (node) => node.names ? node.names.forEach(walk) : known.add(`${node.id}`);
      best[2].forEach((it, i) => { const node = unpack(it); root.names.set(LASTING[i], node); walk(node); });
    }
    // Of a page that was closed in the middle of something.
    const left = [];
    for await (const name of store.keys()) if (!known.has(name)) left.push(name);
    for (const name of left) await store.removeEntry(name);
    return true;
  } catch (error) {
    console.warn("nemu: nothing can be saved here:", error);
    store = null;
    return false;
  }
}

// ---- Files

function find(path, last = true) {
  let node = root, parent = null, name = "", lasting = false;
  const names = path.split("/").filter((n) => n && n !== ".");
  if (names.includes("..")) fail(INVAL);
  names.forEach((n, i) => {
    if (!node) fail(NOENT);
    if (!node.names) fail(NOTDIR);
    if (i === 0) lasting = LASTING.includes(n);
    [parent, name, node] = [node, n, node.names.get(n)];
  });
  if (!node && last) fail(NOENT);
  return { node, parent, name, lasting };
}

async function use(node) {
  node.users++;
  if (node.id && !node.handle) {
    node.handle = await (await store.getFileHandle(`${node.id}`, { create: true })).createSyncAccessHandle();
    node.size = node.handle.getSize();
  }
}

async function leave(node) {
  if (--node.users > 0) return;
  node.handle?.close();
  node.handle = null;
  if (node.gone && node.id) await store.removeEntry(`${node.id}`);
}

/** Its name is gone. Whoever has it open can go on. */
async function drop(node) {
  node.gone = true;
  if (!node.users) { node.users = 1; await leave(node); }
}

const create = (lasting) => ({ id: lasting && store ? numbers++ : 0, size: 0, time: now(), users: 0, bytes: null });
const changed = (node) => { node.time = now(); dirty = true; };

function room(node, size) {
  if (node.bytes && node.bytes.length >= size) return;
  const more = new Uint8Array(Math.max(size, Math.min(2 * (node.bytes?.length ?? 2048), size + (64 << 20))));
  if (node.bytes) more.set(node.bytes.subarray(0, node.size));
  node.bytes = more;
}

function resize(node, size) {
  if (node.blob) fail(INVAL);
  if (node.handle) node.handle.truncate(size);
  else { room(node, size); if (size < node.size) node.bytes.fill(0, size, node.size); }
  node.size = size;
  changed(node);
}

const PART = 1 << 20;
function read(node, at, to) {
  const count = Math.max(0, Math.min(to.length, node.size - at));
  for (let done = 0; done < count;) {
    const part = Math.min(PART, count - done);
    if (node.blob) to.set(new Uint8Array(new FileReaderSync().readAsArrayBuffer(node.blob.slice(at + done, at + done + part))), done);
    else if (node.handle) {
      const bytes = new Uint8Array(part); // not every browser reads into memory that threads share
      if (node.handle.read(bytes, { at: at + done }) !== part) fail(IO);
      to.set(bytes, done);
    } else if (node.bytes) to.set(node.bytes.subarray(at + done, at + done + part), done);
    done += part;
  }
  return count;
}

function write(node, at, from) {
  if (node.blob) fail(INVAL);
  if (node.handle) {
    for (let done = 0; done < from.length;) {
      const bytes = from.slice(done, done + PART);
      if (node.handle.write(bytes, { at: at + done }) !== bytes.length) fail(NOSPC);
      done += bytes.length;
    }
  } else { room(node, at + from.length); node.bytes.set(from, at); }
  node.size = Math.max(node.size, at + from.length);
  changed(node);
}

// ---- WASI

const u8 = (at, length) => new Uint8Array(memory.buffer, at, length);
const view = () => new DataView(memory.buffer);
const text = (at, length) => new TextDecoder().decode(u8(at, length).slice());
const file = (fd) => open.get(fd) ?? fail(BADF);
const data = (fd) => { const it = file(fd); if (it.node.names) fail(ISDIR); return it; };
const buffers = (at, count) => Array.from({ length: count }, (_, i) => u8(view().getUint32(at + 8 * i, true), view().getUint32(at + 8 * i + 4, true)));
const said = ["", "", ""];

function describe(node, at) {
  const v = view();
  u8(at, 64).fill(0);
  v.setBigUint64(at + 8, BigInt(node.id || 0), true);
  v.setUint8(at + 16, node.names ? 3 : 4);
  v.setBigUint64(at + 24, 1n, true);
  v.setBigUint64(at + 32, BigInt(node.size ?? 0), true);
  for (const time of [40, 48, 56]) v.setBigUint64(at + time, node.time, true);
}

const wasi = {
  fd_prestat_get(fd, at) {
    if (fd !== 3) fail(BADF);
    view().setUint32(at, 0, true);
    view().setUint32(at + 4, 1, true);
  },
  fd_prestat_dir_name(fd, at) { u8(at, 1)[0] = 47; },
  fd_fdstat_get(fd, at) {
    u8(at, 24).fill(0);
    view().setUint8(at, fd < 3 ? 2 : fd === 3 || file(fd).node.names ? 3 : 4);
    view().setBigUint64(at + 8, ~0n & 0xffffffffffffffffn, true);
    view().setBigUint64(at + 16, ~0n & 0xffffffffffffffffn, true);
  },
  fd_fdstat_set_flags() {},
  async fd_close(fd) {
    const { node } = file(fd);
    open.delete(fd);
    if (!node.names) await leave(node);
  },
  fd_filestat_get(fd, at) { describe(fd === 3 ? root : file(fd).node, at); },
  fd_filestat_set_size(fd, size) { resize(data(fd).node, Number(size)); },
  fd_filestat_set_times(fd, _, time, flags) {
    const { node } = file(fd);
    if (flags & 12) { node.time = flags & 8 ? now() : time; dirty = true; }
  },
  fd_read(fd, list, count, result) {
    const it = data(fd);
    let all = 0;
    for (const to of buffers(list, count)) { const n = read(it.node, it.at, to); it.at += n; all += n; if (n < to.length) break; }
    view().setUint32(result, all, true);
  },
  fd_pread(fd, list, count, at, result) {
    const { node } = data(fd);
    let all = 0;
    for (const to of buffers(list, count)) { const n = read(node, Number(at) + all, to); all += n; if (n < to.length) break; }
    view().setUint32(result, all, true);
  },
  fd_write(fd, list, count, result) {
    let all = 0;
    for (const from of buffers(list, count)) {
      all += from.length;
      if (fd < 3) {
        said[fd] += new TextDecoder().decode(from.slice());
        const lines = said[fd].split("\n");
        said[fd] = lines.pop();
        for (const line of lines) console.log(line);
        continue;
      }
      const it = data(fd);
      if (it.append) it.at = it.node.size;
      write(it.node, it.at, from);
      it.at += from.length;
    }
    view().setUint32(result, all, true);
  },
  fd_seek(fd, by, from, result) {
    const it = data(fd), to = [0, it.at, it.node.size][from] + Number(by);
    if (to < 0) fail(INVAL);
    it.at = to;
    view().setBigUint64(result, BigInt(to), true);
  },
  fd_sync(fd) { file(fd).node.handle?.flush(); keep(); },
  fd_readdir(fd, at, length, cookie, result) {
    const it = fd === 3 ? { node: root } : file(fd);
    if (!it.node.names) fail(NOTDIR);
    if (cookie === 0n || !it.list) it.list = [...it.node.names].map(([name, node]) => [new TextEncoder().encode(name), node]);
    let used = 0;
    for (let i = Number(cookie); i < it.list.length && used < length; i++) {
      const [name, node] = it.list[i], entry = new Uint8Array(24 + name.length), v = new DataView(entry.buffer);
      v.setBigUint64(0, BigInt(i + 1), true);
      v.setBigUint64(8, BigInt(node.id || 0), true);
      v.setUint32(16, name.length, true);
      v.setUint8(20, node.names ? 3 : 4);
      entry.set(name, 24);
      const part = entry.subarray(0, length - used);
      u8(at + used, part.length).set(part);
      used += part.length;
    }
    view().setUint32(result, used, true);
  },
  async path_open(fd, _, at, length, how, rights, inherit, flags, result) {
    const [CREATE, FOLDER, NEW, EMPTY] = [1, 2, 4, 8];
    let { node, parent, name, lasting } = find(path(fd, at, length), !(how & CREATE));
    if (node && how & CREATE && how & NEW) fail(EXIST);
    if (node && how & FOLDER && !node.names) fail(NOTDIR);
    if (!node) {
      node = create(lasting);
      parent.names.set(name, node);
      changed(parent);
    }
    if (!node.names) {
      try { await use(node); } catch (error) { node.users--; console.warn("nemu:", error); fail(IO); }
      if (how & EMPTY && node.size) resize(node, 0);
    }
    open.set(nextFile, { node, at: 0, append: flags & 1, path: path(fd, at, length) });
    view().setUint32(result, nextFile++, true);
  },
  path_create_directory(fd, at, length) {
    const { node, parent, name } = find(path(fd, at, length), false);
    if (node) fail(EXIST);
    parent.names.set(name, folder());
    changed(parent);
  },
  path_filestat_get(fd, _, at, length, to) { describe(find(path(fd, at, length)).node, to); },
  async path_unlink_file(fd, at, length) {
    const { node, parent, name } = find(path(fd, at, length));
    if (node.names) fail(ISDIR);
    parent.names.delete(name);
    changed(parent);
    keep(); // first the name, then what it is of
    await drop(node);
  },
  path_remove_directory(fd, at, length) {
    const { node, parent, name } = find(path(fd, at, length));
    if (!node.names) fail(NOTDIR);
    if (node.names.size) fail(NOTEMPTY);
    parent.names.delete(name);
    changed(parent);
  },
  async path_rename(fd, at, length, fd2, at2, length2) {
    const from = find(path(fd, at, length)), to = find(path(fd2, at2, length2), false);
    if (from.node === to.node) return;
    if (from.lasting !== to.lasting && !from.node.names) return move(from, to);
    if (from.lasting !== to.lasting) fail(INVAL);
    if (to.node && !!to.node.names !== !!from.node.names) fail(to.node.names ? ISDIR : NOTDIR);
    if (to.node?.names?.size) fail(NOTEMPTY);
    from.parent.names.delete(from.name);
    to.parent.names.set(to.name, from.node);
    changed(from.parent);
    changed(to.parent);
    keep();
    if (to.node && !to.node.names) await drop(to.node);
  },
};

const path = (fd, at, length) => (fd === 3 ? "" : file(fd).path + "/") + text(at, length);

/** Between what lasts and what does not. */
async function move(from, to) {
  const node = create(to.lasting);
  await use(node);
  await use(from.node);
  const part = new Uint8Array(PART);
  for (let at = 0, n; (n = read(from.node, at, part)); at += n) write(node, at, part.subarray(0, n));
  node.handle?.flush();
  await leave(node);
  node.time = from.node.time;
  from.parent.names.delete(from.name);
  to.parent.names.set(to.name, node);
  dirty = true;
  keep();
  await leave(from.node);
  await drop(from.node);
  if (to.node) await drop(to.node);
}

// ---- What the page itself wants

/** Without a node if it is not there, nor perhaps the folder that it would be in. */
function look(path) {
  try { return find(path, false); } catch (error) { if (error.number === NOENT) return {}; throw error; }
}

const page = {
  offer({ blob, name }) {
    const place = folder(), number = `${nextOffer++}`;
    place.names.set(name.replaceAll("/", "_"), { blob, size: blob.size, time: BigInt(blob.lastModified ?? 0) * 1000000n, users: 0 });
    root.names.get("offered").names.set(number, place);
    return `/offered/${number}/${name.replaceAll("/", "_")}`;
  },
  async forget({ path }) {
    const { node, parent, name } = look(path);
    if (!node) return;
    parent.names.delete(name);
    if (!node.names) await drop(node);
    if (path.startsWith("/offered/")) root.names.get("offered").names.delete(path.split("/")[2]);
  },
  async read({ path }) {
    const { node } = look(path);
    if (!node) return null;
    if (node.blob) return node.blob;
    await use(node);
    const parts = [];
    for (let at = 0; at < node.size; at += PART) { const part = new Uint8Array(Math.min(PART, node.size - at)); read(node, at, part); parts.push(part); }
    await leave(node);
    return new Blob(parts);
  },
  /** The names of the folders in this one. */
  folders({ path }) {
    const { node } = look(path);
    return [...node?.names ?? []].filter(([, of]) => of.names).map(([name]) => name);
  },
  async remove({ path }) {
    const { node, parent, name } = look(path);
    if (!node) return;
    parent.names.delete(name);
    changed(parent);
    keep();
    const all = async (node) => { if (!node.names) return drop(node); for (const of of node.names.values()) await all(of); };
    await all(node);
  },
  /** To a name that is free. */
  rename({ path, to }) {
    const from = find(path), there = find(to, false);
    if (there.node) fail(EXIST);
    from.parent.names.delete(from.name);
    there.parent.names.set(there.name, from.node);
    dirty = true;
    keep();
  },
  /** At once: it is never half written. The folders are made. */
  async write({ path, bytes }) {
    path.split("/").slice(1, -1).reduce((node, name) => {
      if (!node.names.has(name)) node.names.set(name, folder());
      return node.names.get(name);
    }, root);
    const { node: before, parent, name, lasting } = find(path, false);
    const node = create(lasting);
    await use(node);
    write(node, 0, bytes);
    node.handle?.flush();
    await leave(node);
    parent.names.set(name, node);
    changed(parent);
    keep();
    if (before) await drop(before);
  },
};

// ---- One thing after the other

const queue = [];
let busy = false;
async function work() {
  if (busy) return;
  busy = true;
  for (let next; (next = queue.shift());) await next();
  busy = false;
  keep();
}
const later = (task) => { queue.push(task); work(); };

/** A thread: it waits at box[0], and box[1] is what WASI returns. */
const listen = (port) => port.onmessage = ({ data: { name, args, box } }) => later(async () => {
  let result = 0;
  try {
    await wasi[name](...args);
  } catch (error) {
    if (!(error instanceof Errno)) console.warn(`nemu: ${name}:`, error);
    result = error.number ?? (error.name === "QuotaExceededError" ? NOSPC : IO);
  }
  box[1] = result;
  Atomics.store(box, 0, 1);
  Atomics.notify(box, 0);
});

onmessage = ({ data: it }) => {
  if (it.memory) { memory = it.memory; later(async () => postMessage({ lasts: await begin() })); }
  else if (it.port) listen(it.port);
  else later(async () => {
    try { postMessage({ id: it.id, value: await page[it.what](it) }); } catch (error) { postMessage({ id: it.id, error: error.message }); }
  });
};
