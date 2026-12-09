/* Anime Vinyl Rust API client.
 * This client is deliberately inert until AV_API_BASE is configured.
 * Firebase Auth remains the identity provider; ID tokens are never persisted here.
 */
(function (window) {
  'use strict';

  var baseUrl = String(window.AV_API_BASE || '').trim().replace(/\\/+$/, '');

  function configure(url) {
    baseUrl = String(url || '').trim().replace(/\\/+$/, '');
    return baseUrl;
  }

  function isConfigured() {
    return /^https?:\\/\\//i.test(baseUrl);
  }

  function pathId(value) {
    return encodeURIComponent(String(value == null ? '' : value));
  }

  function queryString(values) {
    var params = new URLSearchParams();
    Object.keys(values || {}).forEach(function (key) {
      var value = values[key];
      if (value !== undefined && value !== null && value !== '') params.set(key, String(value));
    });
    var result = params.toString();
    return result ? '?' + result : '';
  }

  async function getIdToken(required) {
    var auth = window.firebaseAuth && window.firebaseAuth.auth;
    var user = auth && auth.currentUser;
    if (!user) {
      if (required) throw new Error('請先登入 Google 帳號');
      return '';
    }
    return user.getIdToken();
  }

  async function request(method, path, options) {
    options = options || {};
    if (!isConfigured()) throw new Error('Rust API 尚未設定網址；目前仍使用原本的 Firebase 資料流程');
    var token = await getIdToken(!!options.auth);
    var headers = { Accept: 'application/json' };
    if (options.body !== undefined) headers['Content-Type'] = 'application/json';
    if (token) headers.Authorization = 'Bearer ' + token;

    var response = await fetch(baseUrl + path, {
      method: method,
      headers: headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      cache: 'no-store'
    });
    if (response.status === 204) return null;

    var text = await response.text();
    var data = null;
    if (text) {
      try { data = JSON.parse(text); }
      catch (_) { data = text; }
    }
    if (!response.ok) {
      var message = typeof data === 'string' ? data :
        (data && (data.message || data.error)) || ('API request failed (' + response.status + ')');
      var error = new Error(message);
      error.status = response.status;
      error.data = data;
      throw error;
    }
    return data;
  }

  function publicGet(path) { return request('GET', path); }
  function authRequest(method, path, body) {
    return request(method, path, { auth: true, body: body });
  }

  var api = {
    configure: configure,
    isConfigured: isConfigured,
    health: function () { return publicGet('/api/v1/health'); },
    me: function () { return authRequest('GET', '/api/v1/me'); },

    playlists: {
      getMine: function () { return authRequest('GET', '/api/v1/playlists/me'); },
      patchMine: function (fields) { return authRequest('PATCH', '/api/v1/playlists/me', fields); }
    },

    shared: {
      get: function (id) { return publicGet('/api/v1/shared/' + pathId(id)); },
      put: function (id, data) { return authRequest('PUT', '/api/v1/shared/' + pathId(id), data); },
      remove: function (id) { return authRequest('DELETE', '/api/v1/shared/' + pathId(id)); }
    },

    explore: {
      list: function (limit) { return publicGet('/api/v1/explore' + queryString({ limit: limit })); },
      get: function (id) { return publicGet('/api/v1/explore/' + pathId(id)); },
      publish: function (id, data) { return authRequest('PUT', '/api/v1/explore/' + pathId(id), data); },
      remove: function (id) { return authRequest('DELETE', '/api/v1/explore/' + pathId(id)); },
      incrementView: function (id) { return request('POST', '/api/v1/explore/' + pathId(id) + '/view'); }
    },

    reports: {
      create: function (data) { return authRequest('POST', '/api/v1/reports', data); },
      list: function (limit) { return authRequest('GET', '/api/v1/reports' + queryString({ limit: limit })); }
    },

    poster: {
      list: function (collection, options) {
        options = options || {};
        return publicGet('/api/v1/poster/' + pathId(collection) + queryString({
          limit: options.limit, start_after: options.startAfter
        }));
      },
      listMine: function (collection, options) {
        options = options || {};
        return authRequest('GET', '/api/v1/poster/me/' + pathId(collection) + queryString({
          limit: options.limit, start_after: options.startAfter
        }));
      },
      listFavorites: function (options) {
        options = options || {};
        return authRequest('GET', '/api/v1/poster/favorites/me' + queryString({
          limit: options.limit, start_after: options.startAfter
        }));
      },
      createFavorite: function (data) { return authRequest('POST', '/api/v1/poster/favorites', data); },
      updateFavorite: function (id, data) {
        return authRequest('PATCH', '/api/v1/poster/favorites/' + pathId(id), data);
      },
      removeFavorite: function (id) {
        return authRequest('DELETE', '/api/v1/poster/favorites/' + pathId(id));
      },
      createMovie: function (data) { return authRequest('POST', '/api/v1/poster/movies', data); },
      createBonus: function (data) { return authRequest('POST', '/api/v1/poster/bonuses', data); },
      createStockReport: function (data) { return authRequest('POST', '/api/v1/poster/stock-reports', data); },
      createCinema: function (data) { return authRequest('POST', '/api/v1/poster/cinemas', data); },
      createBranch: function (data) { return authRequest('POST', '/api/v1/poster/branches', data); },
      update: function (collection, id, fields) {
        return authRequest('PATCH', '/api/v1/poster/' + pathId(collection) + '/' + pathId(id), fields);
      },
      remove: function (collection, id) {
        return authRequest('DELETE', '/api/v1/poster/' + pathId(collection) + '/' + pathId(id));
      }
    }
  };

  window.AVApi = api;
})(window);
