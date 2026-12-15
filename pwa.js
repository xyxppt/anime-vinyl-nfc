/* Anime Vinyl PWA installation and service-worker registration */
(function () {
  'use strict';

  var installButton = document.getElementById('pwaInstallBtn');
  var deferredPrompt = null;

  if (installButton) {
    window.addEventListener('beforeinstallprompt', function (event) {
      event.preventDefault();
      deferredPrompt = event;
      installButton.hidden = false;
    });

    installButton.addEventListener('click', async function () {
      if (!deferredPrompt) return;
      var promptEvent = deferredPrompt;
      deferredPrompt = null;
      installButton.hidden = true;
      promptEvent.prompt();
      try {
        await promptEvent.userChoice;
      } catch (error) {
        console.warn('PWA install prompt was not completed.', error);
      }
    });

    window.addEventListener('appinstalled', function () {
      deferredPrompt = null;
      installButton.hidden = true;
    });
  }

  if ('serviceWorker' in navigator) {
    window.addEventListener('load', function () {
      navigator.serviceWorker.register('./sw.js').catch(function (error) {
        console.warn('Anime Vinyl offline support could not be registered.', error);
      });
    });
  }
})();
