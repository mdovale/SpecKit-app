/* Cache the versioned site after the first load so the page can reopen offline. */

const CACHE = "__SPECKIT_WEB_CACHE__";

async function precache() {
  const response = await fetch("./sw-manifest.json", { cache: "reload" });
  if (!response.ok) {
    throw new Error("sw-manifest.json returned " + response.status);
  }
  const manifest = await response.json();
  const cache = await caches.open(CACHE);
  for (const file of manifest.files) {
    const fetched = await fetch(file, { cache: "reload" });
    if (!fetched.ok) {
      throw new Error(file + " returned " + fetched.status);
    }
    await cache.put(file, fetched);
  }
}

async function matchCurrent(request) {
  const cache = await caches.open(CACHE);
  const cached = await cache.match(request, { ignoreSearch: true });
  if (cached) return cached;
  const url = new URL(request.url);
  const path = url.pathname === "/" || url.pathname.endsWith("/") ? "/index.html" : url.pathname;
  const byPath = await cache.match(path, { ignoreSearch: true });
  if (byPath) return byPath;
  return cache.match("." + path, { ignoreSearch: true });
}

async function dropOldCachesIfIdle() {
  const all = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const mine = await self.clients.matchAll({ type: "window" });
  if (all.length !== mine.length) return;
  const keys = await caches.keys();
  await Promise.all(
    keys
      .filter((key) => key.startsWith("speckit-web-") && key !== CACHE)
      .map((key) => caches.delete(key))
  );
}

self.addEventListener("install", (event) => {
  event.waitUntil(precache().then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(dropOldCachesIfIdle());
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  event.respondWith(
    matchCurrent(request).then((cached) => cached || fetch(request)).then((response) => {
      dropOldCachesIfIdle();
      return response;
    })
  );
});
