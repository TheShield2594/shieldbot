// Shows notifications when the app isn't open. Caches nothing.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

self.addEventListener("push", (e) => {
  const { title, body, bot } = e.data?.json() ?? { title: "SuperBot", body: "" };
  e.waitUntil(self.registration.showNotification(title, { body, tag: bot || "test", renotify: true, icon: "icon.png", data: { bot } }));
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const { bot } = e.notification.data;
  e.waitUntil((async () => {
    const [open] = await self.clients.matchAll({ type: "window" });
    if (!open) return self.clients.openWindow(bot ? `/?bot=${bot}` : "/");
    open.postMessage({ bot });
    return open.focus();
  })());
});
