import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { assertFails, assertSucceeds, initializeTestEnvironment } from '@firebase/rules-unit-testing';
import { collection, deleteDoc, doc, getDoc, getDocs, setDoc, updateDoc } from 'firebase/firestore';
import { after, before, beforeEach, describe, it } from 'mocha';

const testDirectory = fileURLToPath(new URL('.', import.meta.url));
const projectId = 'demo-anime-vinyl-rules';
const adminUid = 'CHcuRjAB6eWdmIiV9QGH209mSa93';
let testEnv;

const user = (uid = 'user-a') => testEnv.authenticatedContext(uid).firestore();
const anonymous = () => testEnv.unauthenticatedContext().firestore();
const admin = () => testEnv.authenticatedContext(adminUid).firestore();

async function seed(callback) {
  await testEnv.withSecurityRulesDisabled(async (context) => callback(context.firestore()));
}
async function seedBanned(uid = 'banned-user') {
  await seed((db) => setDoc(doc(db, 'users', uid), { status: 'banned' }));
}

describe('Anime Vinyl Firestore Security Rules', function () {
  before(async function () {
    const rules = readFileSync(resolve(testDirectory, '../firestore.rules'), 'utf8');
    testEnv = await initializeTestEnvironment({ projectId, firestore: { rules } });
  });
  beforeEach(async function () {
    await testEnv.clearFirestore();
  });
  after(async function () {
    await testEnv?.cleanup();
  });

  describe('playlists', function () {
    it('allows a user to read their own playlist document', async function () {
      await seed((db) => setDoc(doc(db, 'playlists/user-a'), { songs: [] }));
      await assertSucceeds(getDoc(doc(user(), 'playlists/user-a')));
    });
    it('denies reading another user playlist', async function () {
      await seed((db) => setDoc(doc(db, 'playlists/user-b'), { songs: [] }));
      await assertFails(getDoc(doc(user('user-a'), 'playlists/user-b')));
    });
    it('does not add a banned-user restriction to playlist writes', async function () {
      await seedBanned('user-a');
      await assertSucceeds(setDoc(doc(user('user-a'), 'playlists/user-a'), { songs: [] }));
    });
    it('allows owner deletion when sync is disabled', async function () {
      await seed(async (db) => {
        await setDoc(doc(db, 'playlists/user-a'), { songs: [] });
        await setDoc(doc(db, 'config/features'), { sync: { enabled: false } });
      });
      await assertSucceeds(deleteDoc(doc(user('user-a'), 'playlists/user-a')));
    });
    it('blocks playlist creation when sync is disabled', async function () {
      await seed((db) => setDoc(doc(db, 'config/features'), { sync: { enabled: false } }));
      await assertFails(setDoc(doc(user('user-a'), 'playlists/user-a'), { songs: [] }));
    });
  });

  describe('shared playlists', function () {
    it('allows public get but denies unauthenticated collection listing', async function () {
      await seed((db) => setDoc(doc(db, 'shared/share-1'), { owner: 'user-a' }));
      await assertSucceeds(getDoc(doc(anonymous(), 'shared/share-1')));
      await assertFails(getDocs(collection(anonymous(), 'shared')));
    });
    it('allows a signed-in owner to create a share', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'shared/share-1'), { owner: 'user-a' }));
    });
    it('denies a banned user from creating a share', async function () {
      await seedBanned('user-a');
      await assertFails(setDoc(doc(user('user-a'), 'shared/share-1'), { owner: 'user-a' }));
    });
    it('denies changing the share owner', async function () {
      await seed((db) => setDoc(doc(db, 'shared/share-1'), { owner: 'user-a' }));
      await assertFails(updateDoc(doc(user('user-a'), 'shared/share-1'), { owner: 'user-b' }));
    });
  });

  describe('explore playlists', function () {
    it('allows a valid owner-created public playlist', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'explore_playlists/list-1'), {
        ownerUid: 'user-a', name: 'My playlist', ownerName: 'Listener', songs: []
      }));
    });
    it('rejects an explore playlist with more than 500 songs', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'explore_playlists/list-1'), {
        ownerUid: 'user-a', songs: Array.from({ length: 501 }, (_, i) => ({ id: String(i) }))
      }));
    });
    it('allows anonymous visitors to increment only views by one', async function () {
      await seed((db) => setDoc(doc(db, 'explore_playlists/list-1'), {
        ownerUid: 'user-a', views: 4, name: 'Public'
      }));
      await assertSucceeds(updateDoc(doc(anonymous(), 'explore_playlists/list-1'), { views: 5 }));
      await assertFails(updateDoc(doc(anonymous(), 'explore_playlists/list-1'), {
        views: 6, name: 'Changed'
      }));
    });
    it('denies a banned owner from updating an explore playlist', async function () {
      await seed(async (db) => {
        await setDoc(doc(db, 'explore_playlists/list-1'), { ownerUid: 'user-a', name: 'Before' });
        await setDoc(doc(db, 'users/user-a'), { status: 'banned' });
      });
      await assertFails(updateDoc(doc(user('user-a'), 'explore_playlists/list-1'), { name: 'After' }));
    });
  });

  describe('reports', function () {
    it('allows a user to submit a correctly attributed report', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'reports/report-1'), {
        target: 'share-1', name: 'A playlist', reason: 'Incorrect information',
        reporter: 'user-a', at: 123
      }));
    });
    it('rejects a report submitted on behalf of another user', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'reports/report-1'), {
        target: 'share-1', name: 'A playlist', reason: 'Incorrect information',
        reporter: 'user-b', at: 123
      }));
    });
    it('allows only the admin to read reports', async function () {
      await seed((db) => setDoc(doc(db, 'reports/report-1'), { reporter: 'user-a' }));
      await assertFails(getDoc(doc(user('user-a'), 'reports/report-1')));
      await assertSucceeds(getDoc(doc(admin(), 'reports/report-1')));
    });
  });

  describe('movies and bonuses', function () {
    it('allows a user to submit a pending movie', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'movies/movie-1'), {
        title: 'Example Movie', createdBy: 'user-a', status: 'pending'
      }));
    });
    it('denies a non-admin from creating a published movie', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'movies/movie-1'), {
        title: 'Example Movie', createdBy: 'user-a', status: 'published'
      }));
    });
    it('allows an admin to create a published movie', async function () {
      await assertSucceeds(setDoc(doc(admin(), 'movies/movie-1'), {
        title: 'Example Movie', createdBy: adminUid, status: 'published'
      }));
    });
    it('prevents a movie creator from changing its status', async function () {
      await seed((db) => setDoc(doc(db, 'movies/movie-1'), {
        title: 'Example Movie', createdBy: 'user-a', status: 'pending'
      }));
      await assertFails(updateDoc(doc(user('user-a'), 'movies/movie-1'), { status: 'published' }));
    });
    it('allows a creator to delete their movie even if banned', async function () {
      await seed(async (db) => {
        await setDoc(doc(db, 'movies/movie-1'), {
          title: 'Example Movie', createdBy: 'user-a', status: 'pending'
        });
        await setDoc(doc(db, 'users/user-a'), { status: 'banned' });
      });
      await assertSucceeds(deleteDoc(doc(user('user-a'), 'movies/movie-1')));
    });
    it('allows creation of a published bonus with valid ownership', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'bonuses/bonus-1'), {
        title: 'Bonus item', createdBy: 'user-a', status: 'published'
      }));
    });
    it('rejects a bonus that is not published at creation', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'bonuses/bonus-1'), {
        title: 'Bonus item', createdBy: 'user-a', status: 'pending'
      }));
    });
  });

  describe('cinemas and branches', function () {
    it('allows public reads of cinema records', async function () {
      await seed((db) => setDoc(doc(db, 'cinemas/cinema-1'), { name: 'Cinema' }));
      await assertSucceeds(getDoc(doc(anonymous(), 'cinemas/cinema-1')));
    });
    it('denies ordinary users from writing cinemas and branches', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'cinemas/cinema-1'), { name: 'Cinema' }));
      await assertFails(setDoc(doc(user('user-a'), 'branches/branch-1'), { name: 'Branch' }));
    });
    it('allows the admin to write cinema and branch records', async function () {
      await assertSucceeds(setDoc(doc(admin(), 'cinemas/cinema-1'), { name: 'Cinema' }));
      await assertSucceeds(setDoc(doc(admin(), 'branches/branch-1'), { name: 'Branch' }));
    });
  });

  describe('stock reports', function () {
    it('allows a user to create an approved report attributed to themselves', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'stock_reports/report-1'), {
        status: 'approved', reporterUid: 'user-a', note: 'Available'
      }));
    });
    it('rejects stock reports attributed to a different user', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'stock_reports/report-1'), {
        status: 'approved', reporterUid: 'user-b'
      }));
    });
    it('allows only the admin to update stock reports', async function () {
      await seed((db) => setDoc(doc(db, 'stock_reports/report-1'), {
        status: 'approved', reporterUid: 'user-a'
      }));
      await assertFails(updateDoc(doc(user('user-a'), 'stock_reports/report-1'), { note: 'Changed' }));
      await assertSucceeds(updateDoc(doc(admin(), 'stock_reports/report-1'), { note: 'Reviewed' }));
    });
  });

  describe('favorites and users', function () {
    it('allows users to create and read only their own favorites', async function () {
      await assertSucceeds(setDoc(doc(user('user-a'), 'favorites/fav-a'), { uid: 'user-a' }));
      await assertSucceeds(getDoc(doc(user('user-a'), 'favorites/fav-a')));
      await assertFails(getDoc(doc(user('user-b'), 'favorites/fav-a')));
    });
    it('denies users from creating a favorite for another uid', async function () {
      await assertFails(setDoc(doc(user('user-a'), 'favorites/fav-a'), { uid: 'user-b' }));
    });
    it('allows only the admin to update user profile documents', async function () {
      await seed((db) => setDoc(doc(db, 'users/user-a'), { status: 'active' }));
      await assertFails(updateDoc(doc(user('user-a'), 'users/user-a'), { status: 'active' }));
      await assertSucceeds(updateDoc(doc(admin(), 'users/user-a'), { status: 'active' }));
    });
  });
});
