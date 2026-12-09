const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const { URLSearchParams } = require('node:url');

const source = fs.readFileSync('api-client.js', 'utf8');

function loadClient(options = {}) {
  const calls = [];
  const window = {};
  if (options.user) {
    window.firebaseAuth = {
      auth: {
        currentUser: {
          getIdToken: async () => 'firebase-test-id-token'
        }
      }
    };
  }
  const sandbox = {
    window,
    URLSearchParams,
    fetch: async (url, init) => {
      calls.push({ url, init });
      const response = options.response || { status: 200, ok: true, text: async () => '{"ok":true}' };
      return response;
    }
  };
  vm.runInNewContext(source, sandbox, { filename: 'api-client.js' });
  return { api: window.AVApi, calls };
}

test('client is inert until an API base URL is configured', async () => {
  const { api, calls } = loadClient();
  assert.equal(api.isConfigured(), false);
  await assert.rejects(api.health(), /尚未設定網址/);
  assert.equal(calls.length, 0);
});

test('configure trims trailing slashes and public requests need no login', async () => {
  const { api, calls } = loadClient();
  api.configure('https://api.example.test///');
  assert.equal(api.isConfigured(), true);
  const result = await api.health();
  assert.equal(result.ok, true);
  assert.equal(calls[0].url, 'https://api.example.test/api/v1/health');
  assert.equal(calls[0].init.headers.Authorization, undefined);
});

test('authenticated requests attach a fresh Firebase ID token', async () => {
  const { api, calls } = loadClient({ user: true });
  api.configure('https://api.example.test');
  await api.playlists.getMine();
  assert.equal(calls[0].init.headers.Authorization, 'Bearer firebase-test-id-token');
});

test('poster list query safely encodes the cursor', async () => {
  const { api, calls } = loadClient();
  api.configure('https://api.example.test');
  await api.poster.list('movies', { limit: 50, startAfter: 'id with space' });
  assert.equal(
    calls[0].url,
    'https://api.example.test/api/v1/poster/movies?limit=50&start_after=id+with+space'
  );
});

test('API errors retain HTTP status for caller handling', async () => {
  const { api } = loadClient({
    response: { status: 403, ok: false, text: async () => '{"message":"forbidden"}' }
  });
  api.configure('https://api.example.test');
  await assert.rejects(api.health(), (error) => error.status === 403 && error.message === 'forbidden');
});
