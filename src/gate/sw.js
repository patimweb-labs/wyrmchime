// Phones only show notifications that come from here. Nothing is cached.
addEventListener('install', () => skipWaiting());
addEventListener('activate', e => e.waitUntil(clients.claim()));
addEventListener('notificationclick', e => {
  e.notification.close();
  e.waitUntil(clients.matchAll({ type: 'window' }).then(all => all[0] ? all[0].focus() : clients.openWindow('./')));
});
