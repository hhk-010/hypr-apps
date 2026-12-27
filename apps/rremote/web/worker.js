// Keeps the page's own files on the phone, so rRemote opens at once and can
// say that the PC does not answer. What the PC says is never kept: those
// answers hold prompts, and an old one would pass for a new one.

const CACHE = "rremote";
const FILES = ["/", "/app.js", "/style.css", "/manifest.webmanifest", "/icon.svg"];
const PATIENCE = 2500; // before the kept copy is used

addEventListener("install", (event) => {
  skipWaiting();
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(FILES)));
});
addEventListener("activate", (event) => event.waitUntil(clients.claim()));

addEventListener("fetch", (event) => {
  const { pathname, origin } = new URL(event.request.url);
  if (origin === location.origin && FILES.includes(pathname)) event.respondWith(file(event.request, pathname));
});

// The PC's copy first, so an update shows at the next opening.
async function file(request, pathname) {
  const cache = await caches.open(CACHE);
  try {
    const answer = await fetch(request, { signal: AbortSignal.timeout(PATIENCE) });
    if (answer.ok) await cache.put(pathname, answer.clone());
    if (answer.status < 500) return answer;
  } catch {
    // Asleep, or no Tailscale: the kept copy below.
  }
  return (await cache.match(pathname)) ?? Response.error();
}
