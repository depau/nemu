// Gives every file of this folder the two headers that Nemu needs (see README.md), when the host cannot send them
// itself, as GitHub Pages cannot. A server that sends the headers itself stays in charge: the worker adds nothing
// to what already has them.

self.addEventListener("install", (event) => event.waitUntil(self.skipWaiting()));

self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("fetch", (event) => {
  if (event.request.method !== "GET") return;
  const url = new URL(event.request.url);
  if (url.origin !== self.location.origin) return;
  if (!url.pathname.startsWith(self.location.pathname.replace(/[^/]*$/, ""))) return;
  event.respondWith(give(event.request));
});

async function give(request) {
  // For a worker's script that is too old in its cache, WebKit itself adds the question whether it has changed, and then
  // cannot start the worker from the answer 304. Without that question the cache of this fetch gives the whole script.
  const asks = ["if-modified-since", "if-none-match"].some((name) => request.headers.has(name));
  const answer = await fetch(asks ? request.url : request);
  // Only what the server says nothing about gets a header, so a server that sends the right ones stays in charge.
  const headers = answer.headers;
  if (!headers.has("cross-origin-opener-policy") && !headers.has("cross-origin-embedder-policy")) {
    const copy = new Headers(headers);
    copy.set("Cross-Origin-Opener-Policy", "same-origin");
    copy.set("Cross-Origin-Embedder-Policy", "require-corp");
    return new Response(answer.body, { status: answer.status, statusText: answer.statusText, headers: copy });
  }
  return answer;
}
