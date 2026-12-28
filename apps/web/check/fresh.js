/* Start a check page on the files the server holds now. A service worker from
   an earlier visit would answer with the previous build. */

const registrations = await navigator.serviceWorker.getRegistrations();
await Promise.all(registrations.map((registration) => registration.unregister()));
if (navigator.serviceWorker.controller) {
  location.reload();
} else {
  await import(new URL(import.meta.url).searchParams.get("next"));
}
