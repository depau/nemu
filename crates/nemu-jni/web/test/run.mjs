// node run.mjs chromium|firefox BUILT-FOLDER FIRMWARE-FOLDER [query]: runs test.html in a headless browser and prints what it says.
// The query is for test.html: jit=0, seconds=20. PICTURES=folder keeps its pictures.
import fs from "fs"; import http from "http"; import path from "path"; import { spawn } from "child_process";
const [, , which, built, firmware, query = ""] = process.argv, here = new URL(".", import.meta.url).pathname;
const types = { html: "text/html", js: "text/javascript", wasm: "application/wasm" };
let done;
const server = http.createServer((ask, answer) => {
  const name = decodeURIComponent(ask.url.split("?")[0]);
  if (ask.method === "POST") {
    const parts = [];
    ask.on("data", (d) => parts.push(d)).on("end", () => {
      answer.end();
      const body = Buffer.concat(parts);
      if (name === "/say") console.log(body.toString());
      else if (name === "/done") done(+body.toString());
      else if (process.env.PICTURES) fs.writeFileSync(path.join(process.env.PICTURES, `${which}-${path.basename(name)}`), body);
    });
    return;
  }
  const file = name === "/test.html" ? here + "test.html" : name.startsWith("/firmware/") ? path.join(firmware, path.basename(name)) : path.join(built, name);
  answer.setHeader("cross-origin-opener-policy", "same-origin");
  answer.setHeader("cross-origin-embedder-policy", "require-corp");
  if (name === "/firmware") return answer.end(JSON.stringify(fs.readdirSync(firmware).filter((f) => fs.statSync(path.join(firmware, f)).isFile())));
  try { answer.setHeader("content-type", types[file.split(".").pop()] ?? "application/octet-stream"); answer.end(fs.readFileSync(file)); } catch { answer.writeHead(404).end(); }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const url = `http://127.0.0.1:${server.address().port}/test.html?${query}`;
const cache = path.join(process.env.HOME, ".cache"), profile = fs.mkdtempSync(path.join(cache, "nemu-web-test-"));
fs.writeFileSync(path.join(profile, "user.js"), 'user_pref("dom.max_script_run_time",0);user_pref("datareporting.policy.dataSubmissionEnabled",false);user_pref("browser.aboutwelcome.enabled",false);user_pref("media.volume_scale","0.0");');
const [command, args] = {
  chromium: ["chromium", ["--headless=new", `--user-data-dir=${profile}`, "--no-first-run", "--disable-gpu", "--mute-audio", ...(process.env.LOUD ? ["--enable-logging=stderr"] : []), "--disable-background-timer-throttling", url]],
  firefox: ["firefox", ["--headless", "--no-remote", "--profile", profile, url]],
}[which];
const child = spawn(command, args, { stdio: process.env.LOUD ? "inherit" : "ignore", detached: true, env: { ...process.env, TMPDIR: profile } });
const code = await Promise.race([new Promise((tell) => done = tell), new Promise((tell) => setTimeout(() => { console.log("it took too long"); tell(1); }, 1000 * (process.env.LIMIT ?? 180)))]);
for (const signal of ["SIGTERM", "SIGKILL"]) { try { process.kill(-child.pid, signal); } catch { /* it is gone */ } await new Promise((r) => setTimeout(r, 1000)); }
fs.rmSync(profile, { recursive: true, force: true });
process.exit(code);
