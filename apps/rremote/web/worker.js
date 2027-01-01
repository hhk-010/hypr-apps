// Shows what the PC pushes (rRemote's news.rs), also while the page is closed.
//
// Keeps the page's own files on the phone, so rRemote opens at once and can
// say that the PC does not answer. What the PC says is never kept: those
// answers hold prompts, and an old one would pass for a new one.

const CACHE = "rremote";
const FILES = ["/", "/app.js", "/vault.js", "/day.js", "/pc.js", "/style.css", "/manifest.webmanifest", "/icon.svg"];
const PATIENCE = 2500; // before the kept copy is used

addEventListener("install", (event) => {
  skipWaiting();
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(FILES)));
});
addEventListener("activate", (event) => event.waitUntil(clients.claim()));

addEventListener("push", (event) => {
  const { title, body, tag, page } = event.data.json();
  const options = { body, tag, renotify: true, icon: "/icon-192.png", data: { page } };
  event.waitUntil(registration.showNotification(title, options));
});

// The open page if there is one, and it turns to the page meant.
addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(turnTo(event.notification.data.page));
});

async function turnTo(page) {
  const [open] = await clients.matchAll({ type: "window" });
  if (!open) return clients.openWindow(`/#${page}`);
  open.postMessage({ page });
  return open.focus();
}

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
