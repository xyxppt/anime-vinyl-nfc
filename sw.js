/* Anime Vinyl PWA service worker */
'use strict';

const CACHE_PREFIX = 'anime-vinyl-pwa-';
const CACHE_NAME = CACHE_PREFIX + 'shell-v7';
const SCOPE_URL = self.registration.scope;
const LZ_URL = 'https://cdn.jsdelivr.net/npm/lz-string@1.5.0/libs/lz-string.min.js';

const APP_SHELL = [
  new URL('./', SCOPE_URL).href,
  new URL('./index.html', SCOPE_URL).href,
  new URL('./style.css', SCOPE_URL).href,
  new URL('./poster.css', SCOPE_URL).href,
  new URL('./app.js', SCOPE_URL).href,
  new URL('./utils.js', SCOPE_URL).href,
  new URL('./playlist-codec.js', SCOPE_URL).href,
  new URL('./poster.js', SCOPE_URL).href,
  new URL('./pwa.js', SCOPE_URL).href,
  new URL('./manifest.webmanifest', SCOPE_URL).href,
  new URL('./icons/anime-vinyl.svg', SCOPE_URL).href,
  new URL('./icons/anime-vinyl-192.png', SCOPE_URL).href
];

self.addEventListener('install', function (event) {
  event.waitUntil((async function () {
    const cache = await caches.open(CACHE_NAME);
    await cache.addAll(APP_SHELL);
    // Best-effort cache of the existing compression helper. The app still
    // supports its built-in Base64 format if this CDN resource is unavailable.
    try { await cache.add(LZ_URL); } catch (error) {}
    await self.skipWaiting();
  })());
});

self.addEventListener('activate', function (event) {
  event.waitUntil((async function () {
    const names = await caches.keys();
    await Promise.all(names.map(function (name) {
      if (name.indexOf(CACHE_PREFIX) === 0 && name !== CACHE_NAME) {
        return caches.delete(name);
      }
    }));
    await self.clients.claim();
  })());
});

self.addEventListener('fetch', function (event) {
  const request = event.request;
  if (request.method !== 'GET') return;

  const url = new URL(request.url);

  // Only cache this one public helper from the CDN; never cache Firebase,
  // YouTube, authentication, user data, or other third-party requests.
  if (url.href === LZ_URL) {
    event.respondWith(caches.match(request).then(function (cached) {
      return cached || fetch(request);
    }));
    return;
  }

  if (url.origin !== self.location.origin || !url.href.startsWith(SCOPE_URL)) return;

  if (request.mode === 'navigate') {
    event.respondWith(fetch(request).then(function (response) {
      if (response && response.ok) {
        const copy = response.clone();
        caches.open(CACHE_NAME).then(function (cache) {
          cache.put(new URL('./index.html', SCOPE_URL).href, copy);
        });
      }
      return response;
    }).catch(function () {
      return caches.match(new URL('./index.html', SCOPE_URL).href);
    }));
    return;
  }

  event.respondWith(fetch(request).then(function (response) {
    if (response && response.ok && response.type === 'basic') {
      const copy = response.clone();
      caches.open(CACHE_NAME).then(function (cache) {
        cache.put(request, copy);
      });
    }
    return response;
  }).catch(function () {
    return caches.match(request);
  }));
});
