# The native side in a browser

`nemu-jni`, the same crate as for Android and computers, built for `wasm32-wasip1-threads`. The page calls the functions of
`Native.kt` with promises, see `nemu.js`.

```
./build.sh FOLDER                  # nemu.wasm and the JavaScript for it
node test/run.mjs chromium FOLDER FIRMWARE-FOLDER     # or firefox; "jit=0" at the end for the interpreter
```

The whole app: `./gradlew :web:wasmJsBrowserDistribution` in `app`, then
`python3 serve.py ../../../app/web/build/dist/wasmJs/productionExecutable` here. It needs `rustup target add wasm32-wasip1-threads`
and clang.

## What a server must do

Threads share their memory, which browsers only allow with these two headers on every file:

```
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

and over HTTPS, or on localhost. A content security policy needs `'wasm-unsafe-eval'`. The page has no firmware in it: the user
adds his own.

## How it works

| Who | What |
|---|---|
| The page, `nemu.js` | Never waits. Starts a worker for each thread, and gives calls to threads that are free |
| `thread.js` | A thread of Rust: it can block. Has the clock, random numbers and sleep of WASI, and makes and reads the objects of `src/web.rs` |
| `files.js` | The file calls of WASI for all threads, one after the other. The threads wait for it |
| `sound.js` | An audio worklet that reads the ring of `src/web_player.rs` |

- `src/web.rs` has the names of the crate `jni` that `lib.rs` uses, so that `lib.rs` is the same everywhere.
- Below `/data` and `/cache`, files last. OPFS, the browser's private file system, cannot rename folders and knows no times, so it
  only has the contents, and a tree with the names is written to two files in turn. A rename happens at once or not at all, on
  which the saving of phones relies.
- One tab at a time has the files. In a private window there may be no OPFS; `lasts` is false then.
- A panic ends everything, as wasm cannot unwind here: `ondied` hears of it, and the page has to be loaded again.
- The JIT works in the thread of the phone, see "In browsers" in `docs/jit.md`.

## Browsers

Tried with the whole app on 2026-12-31: Chromium 161 and Firefox 162 on Linux, also as narrow as a phone, and WebKit 27.2 behind the service worker.
Compose draws with WebGL2, without which there is only a message. WebKit (322883) needs a different worker address for every thread, see `nemu.js`, and never a 304 for a worker, see `nemu-sw.js`.

## What does not work in a page

Whatever needs a network or a device: the phone's internet, linked devices, a cable to another computer, USB Bluetooth adapters
and the serial port. Not yet done: the camera and the microphone of the device, game controllers, recording videos.
