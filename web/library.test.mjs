import test from 'node:test';
import assert from 'node:assert/strict';
import { directoryFiles, gameFilePreferences, gameFiles, gameUIState, hasChunk, hasCombatFiles, localCombatArchive, readLocal } from './library.js';

test('remembered game and benchmark directories read only the expected SqPack files', async () => {
  const file = (name, size) => ({ kind: 'file', name, getFile() { assert.ok(size); return { size }; } });
  const dir = (name, ...children) => ({ kind: 'directory', name, values: () => children });
  const data = dir('FFXIV', file('0A0000.win32.INDEX2', 31), file('0a0000.win32.dat0', 13),
    file('log.txt'), file('0a0000.win32.dat8'), dir('backup', file('0a0000.win32.dat1')));
  const pack = dir('SqPack', data, dir('Ex5', file('020501.win32.dat2', 2)));
  const game = dir('Game', pack, { kind:'directory', name:'private', values: () => assert.fail() });
  for (const root of [dir('Install', game), game, pack, data]) {
    const files = await directoryFiles(root);
    assert.ok(hasChunk(files, '0a'));
    assert.equal(files.size, root === data ? 2 : 3);
    if (root !== data) assert.equal(files.get('ex5/020501.win32.dat2').size, 2);
  }
  await assert.rejects(directoryFiles(dir('game', data, data)), /Duplicate SqPack/);
});

test('select only SqPack indexes and data files, regardless of folder depth and case', () => {
  const files = ['Game/SqPack/ffxiv/0A0000.win32.index2', 'sqpack/ex5/020501.win32.dat7', 'ffxiv/000000.win32.index',
    'ffxiv/log.txt', 'photos/000000.win32.index', 'ffxiv/000000.win32.dat8', 'ffxiv/000000.win32.dat0.bak']
    .map(webkitRelativePath => ({ webkitRelativePath }));
  assert.deepEqual([...gameFiles(files).keys()], ['ffxiv/0a0000.win32.index2', 'ex5/020501.win32.dat7', 'ffxiv/000000.win32.index']);
  assert.throws(() => gameFiles([files[0], files[0]]), /Duplicate SqPack/);
});

test('a local category needs matching non-empty data and index files in the base game', () => {
  const handles = new Map();
  const add = (path, size = 10) => handles.set(path, { size });
  add('ffxiv/060000.win32.index2');
  assert.equal(hasChunk(handles, '06'), false);
  add('ffxiv/060001.win32.dat0');
  add('ex5/060000.win32.dat0');
  add('ffxiv/060000.win32.dat0', 0);
  assert.equal(hasChunk(handles, '06'), false);
  add('ffxiv/060000.win32.dat3');
  assert.equal(hasChunk(handles, '06'), true);
  assert.equal(hasChunk(handles, '00'), false);
  add('ffxiv/000000.win32.index', 0);
  add('ffxiv/000000.win32.dat0');
  assert.equal(hasChunk(handles, '00'), false);
  add('ffxiv/000000.win32.index');
  assert.equal(hasChunk(handles, '00'), true);
});

test('a benchmark can contain a matched expansion chunk without the base EXD category', () => {
  const files = new Map([
    ['ex5/020501.win32.index2', { size: 10 }],
    ['ex5/020502.win32.dat7', { size: 20 }],
  ]);
  assert.equal(hasChunk(files), false);
  files.set('ex5/020501.win32.dat7', { size: 20 });
  assert.equal(hasChunk(files), true);
  assert.equal(hasChunk(files, '0a'), false);
});

test('a partial install cannot force a switch to an archive that contains no game assets', () => {
  const files = new Map();
  for (const id of ['01', '02', '04', '0a', '08']) {
    assert.equal(hasCombatFiles(files), false);
    files.set('ffxiv/' + id + '0000.win32.index2', { size: 10 });
    files.set('ffxiv/' + id + '0000.win32.dat0', { size: 20 });
  }
  assert.equal(hasCombatFiles(files), true);
});

test('only replace a listed full combat pack with a same-origin public twin for the same fight', () => {
  const base = 'https://test.invalid/play/?lang=fr';
  const full = '../files/dsr.xpk';
  const site = [
    { fight: 'dsr', public: false, url: '/files/dsr.xpk' },
    { fight: 'tea', public: true, url: '/files/tea-public.xpk' },
    { fight: 'dsr', public: true, audio: true, url: '/files/dsr-audio.xpk' },
    { fight: 'dsr', public: true, url: 'https://elsewhere.invalid/dsr.xpk' },
    { fight: 'dsr', public: true, url: '/files/dsr-public.xpk' },
  ];
  assert.equal(localCombatArchive(full, site, base), '/files/dsr-public.xpk');
  assert.equal(localCombatArchive('/files/dsr.xpk', site, base), '/files/dsr-public.xpk');
  for (const other of [null, '/custom/dsr.xpk', 'https://other.invalid/files/dsr.xpk',
    '/files/dsr.xpk?version=1', '/files/dsr-public.xpk', '/files/dsr-audio.xpk']) {
    assert.equal(localCombatArchive(other, site, base), other);
  }
  assert.equal(localCombatArchive(full, site.slice(0, -1), base), full);
  assert.equal(localCombatArchive(full, null, base), full);
});

test('local reads use the benchmark overlay and fall back to the installation', async () => {
  const path = 'chara/example.mdl';
  const calls = [];
  const source = (name, value) => ({ call(op, arg) {
    calls.push([name, op, arg]);
    if (value instanceof Error) throw value;
    return value;
  } });
  const gameBytes = Uint8Array.of(1);
  const game = source('game', gameBytes);
  const benchBytes = Uint8Array.of(2);
  assert.equal(await readLocal(path, source('bench', benchBytes), game), benchBytes);
  assert.deepEqual(calls.splice(0), [['bench', 'read', path]]);
  assert.equal(await readLocal(path, source('bench', null), game), gameBytes);
  assert.deepEqual(calls.splice(0), [['bench', 'read', path], ['game', 'read', path]]);
  const broken = source('bench', Error('Unreadable entry'));
  assert.equal(await readLocal(path, broken, game), gameBytes);
  assert.deepEqual(calls.splice(0), [['bench', 'read', path], ['game', 'read', path]]);
  await assert.rejects(readLocal(path, broken), /Unreadable entry/);
  assert.equal(await readLocal(path), null);
});

test('preferences enable the local fallback by default and tolerate stale storage', () => {
  for (const value of [null, '{}', 'true', 'invalid']) {
    assert.deepEqual(gameFilePreferences(value), { configured: false, useLocal: true });
  }
  assert.deepEqual(gameFilePreferences('{"configured":true,"useLocal":false}'),
    { configured: true, useLocal: false });
  assert.deepEqual(gameFilePreferences('{"configured":false,"useLocal":false}'),
    { configured: false, useLocal: false });
});

test('changing either UI source or the local option invalidates the UI cache', () => {
  const game = { uiCommon: true, uiLayout: true };
  const replacement = { ...game };
  const benchmark = { uiLayout: true };
  const commonOnly = { uiCommon: true };
  const states = [
    [true, undefined, undefined, false],
    [true, game, undefined, true],
    [true, game, benchmark, true],
    [true, replacement, benchmark, true],
    [true, commonOnly, benchmark, true],
    [true, commonOnly, undefined, false],
    [true, commonOnly, benchmark, true],
    [false, commonOnly, benchmark, false],
    [false, undefined, benchmark, false],
    [true, undefined, benchmark, false],
  ];
  let state;
  for (const [revision, [useLocal, gameSource, benchmarkSource, available]] of states.entries()) {
    state = gameUIState(state, useLocal, gameSource, benchmarkSource);
    assert.equal(state.revision, revision);
    assert.equal(state.available, available);
    assert.equal(gameUIState(state, useLocal, gameSource, benchmarkSource), state);
  }
});
