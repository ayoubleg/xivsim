import test from 'node:test';
import assert from 'node:assert/strict';
import { connectPreviewFiles, previewLook, previewUpdates } from './creator-preview.js';
import { buildSceneArt, decodeStudioArt } from './creator.js';

const turn = () => new Promise(resolve => setTimeout(resolve, 0));

test('the preview iframe can request local character files independently of the parent window', async () => {
  const frame = {};
  connectPreviewFiles(frame, { read: async path => path });
  assert.equal(frame.xivGameReady, true);
  assert.equal(await frame.xivReadGame('chara/model.mdl'), 'chara/model.mdl');
  connectPreviewFiles(frame, {});
  assert.equal(frame.xivGameReady, false);
});

test('switching archives resolves the same look again and discards a late reply', async () => {
  const replies = [], messages = [];
  const preview = previewUpdates(() => new Promise(resolve => replies.push(resolve)), () => {}, 0);
  for (let i = 0; i < 2; i++) {
    preview.look({ appearance: 'draft', edits: [[2, 1]] });
    preview.open();
    preview.connect(message => { if (message.index) messages.push(message.index); });
    if (i === 1) { replies[0]({ index: 'base' }); await turn(); }
    await turn();
    if (i === 0) { preview.close(); preview.invalidate(); }
  }
  replies[1]({ index: 'benchmark' });
  await turn();
  assert.deepEqual(messages, ['benchmark']);
  preview.dispose();
});

const localAtlas = scale => ({ scale, sprites: [56, 56, 56, 56, 56, 68, 36].map(side => Buffer.alloc((side * scale) ** 2 * 4).toString('base64')) });

test('job weapon visibility is only sent with a job preview', () => {
  const draft = Object.freeze({ appearance: 'saved look', name: 'Saved', edits: [], lang: 'fr' });
  const job = previewLook(draft, 'job', '19', false);
  assert.deepEqual(job, {
    appearance: draft.appearance, edits: [], lang: 'fr', outfit: 'job', job: 19, show_job_weapon: false,
  });
  assert.equal(previewLook(draft, 'job', 19).show_job_weapon, true);
  for (const outfit of ['racial', 'underwear', 'custom']) {
    assert.deepEqual(previewLook(draft, outfit, 19, false),
      { appearance: draft.appearance, edits: [], lang: 'fr', outfit });
  }
  assert.equal(draft.appearance, 'saved look');
  assert.equal(Object.hasOwn(draft, 'show_job_weapon'), false);
});

test('changing only the job weapon resolves a new preview model', async () => {
  const requests = [], messages = [];
  const draft = { appearance: 'saved look', edits: [], lang: 'en' };
  const preview = previewUpdates(async request => {
    requests.push(request);
    return { index: request.show_job_weapon ? 'armed' : 'unarmed' };
  }, () => {}, 0);
  preview.look(previewLook(draft, 'job', 19));
  preview.open();
  preview.connect(message => messages.push(message));
  await turn();
  preview.look(previewLook(draft, 'job', 19, false));
  await turn();
  assert.deepEqual(requests.map(r => [r.op, r.appearance, r.job, r.show_job_weapon]), [
    ['preview', draft.appearance, 19, true], ['preview', draft.appearance, 19, false],
  ]);
  assert.deepEqual(messages.flatMap(m => m.index ? [m.index] : []), ['armed', 'unarmed']);
  preview.dispose();
});

test('only a complete local studio atlas can replace the visible selects', () => {
  assert.equal(decodeStudioArt(null), null);
  assert.equal(decodeStudioArt({ scale: 2, sprites: localAtlas(1).sprites }), null);
  const truncated = localAtlas(1);
  truncated.sprites[6] = truncated.sprites[6].slice(4);
  assert.equal(decodeStudioArt(truncated), null);
  const decoded = decodeStudioArt(localAtlas(2));
  assert.deepEqual(decoded.sprites.map(sprite => sprite.side), [112, 112, 112, 112, 112, 136, 72]);
});

test('studio art uses the original scene IDs and follows the selected scene and lighting', () => {
  class Element {
    children = [];
    style = {};
    attrs = new Map();
    append(child) { this.children.push(child); }
    setAttribute(key, value) { this.attrs.set(key, value); }
    getContext() { return { putImageData() {}, clearRect() {} }; }
  }
  const prevDocument = globalThis.document;
  const prevImageData = globalThis.ImageData;
  globalThis.document = { createElement: () => new Element() };
  globalThis.ImageData = class {};
  try {
    const calls = [];
    const t = {
      scene: 'Décor', scenes: ['Éther', 'Côte', 'Forêt', 'Désert', 'Maison'], light: 'Éclairage',
      etherLights: ['Éclairage 1', 'Éclairage 2'], outdoorLights: ['Jour', 'Nuit'],
    };
    const art = buildSceneArt(t, localAtlas(1), id => calls.push(id), () => calls.push('light'));
    const [halo, , ...buttons] = art.element.children[1].children;
    const clock = buttons.pop();
    for (const button of buttons) button.onclick();
    clock.onclick();
    assert.deepEqual(calls, [1, 5, 2, 3, 4, 'light']);
    art.update(1, false);
    assert.equal(clock.title, 'Éclairage · Éclairage 1');
    art.update(5, true);
    assert.equal(clock.title, 'Éclairage · Nuit');
    assert.deepEqual(buttons.map(b => b.attrs.get('aria-pressed')), ['false', 'true', 'false', 'false', 'false']);
    assert.equal(parseFloat(halo.style.left), 60 / 342 * 100);
    art.update(4, true);
    assert.equal(clock.hidden, true);
  } finally {
    globalThis.document = prevDocument;
    globalThis.ImageData = prevImageData;
  }
});

test('scene, lighting and animation update independently of the resolved outfit', async () => {
  const requests = [], messages = [];
  const preview = previewUpdates(async draft => {
    requests.push(draft);
    return { index: 'model' };
  }, () => {}, 0);
  preview.look({ appearance: 'draft', edits: [], outfit: 'job', job: 19 });
  preview.open();
  preview.connect(message => messages.push(message));
  await turn();
  preview.view({ scene: 5 });
  preview.view({ night: true });
  preview.view({ dynamic: true });
  preview.view({ dynamic: false });
  assert.deepEqual(requests, [{ op: 'preview', appearance: 'draft', edits: [], outfit: 'job', job: 19 }]);
  assert.deepEqual(messages, [
    { scene: 1, night: false, dynamic: false, revision: 1 },
    { scene: 1, night: false, dynamic: false, revision: 2, index: 'model' },
    { scene: 5, night: false, dynamic: false, revision: 3 },
    { scene: 5, night: true, dynamic: false, revision: 4 },
    { scene: 5, night: true, dynamic: true, revision: 5 },
    { scene: 5, night: true, dynamic: false, revision: 6 },
  ]);
  preview.dispose();
});

test('an in-flight look is discarded when further edits replace it', async () => {
  const jobs = [], messages = [];
  const preview = previewUpdates(request => new Promise(resolve => jobs.push({ request, resolve })), () => {}, 0);
  preview.look({ appearance: 'first' });
  preview.open();
  preview.connect(message => messages.push(message));
  await turn();
  preview.look({ appearance: 'second' });
  preview.look({ appearance: 'third' });
  preview.view({ scene: 3 });
  assert.equal(jobs.length, 1);
  jobs[0].resolve({ index: 'obsolete' });
  await Promise.resolve();
  await turn();
  assert.deepEqual(jobs.map(x => x.request.appearance), ['first', 'third']);
  jobs[1].resolve({ index: 'newest' });
  await Promise.resolve();
  assert.deepEqual(messages.filter(x => 'index' in x), [
    { scene: 3, night: false, dynamic: false, revision: 3, index: 'newest' },
  ]);
  preview.dispose();
});

test('closing disconnects the renderer and reopening reuses the latest resolved look', async () => {
  const before = [], after = [];
  let requests = 0;
  const preview = previewUpdates(async () => ({ index: `model-${++requests}` }), () => {}, 0);
  preview.look({ appearance: 'draft' });
  preview.open();
  preview.connect(message => before.push(message));
  await turn();
  preview.close();
  preview.view({ night: true, dynamic: true });
  assert.equal(before.length, 2);
  preview.open();
  preview.connect(message => after.push(message));
  await turn();
  assert.equal(requests, 1);
  assert.deepEqual(after, [{ scene: 1, night: true, dynamic: true, revision: 3, index: 'model-1' }]);
  preview.look({ appearance: 'queued' });
  preview.dispose();
  await turn();
  assert.equal(requests, 1);
});

test('scene changes and failures have their own status and ignore stale renderer revisions', async () => {
  const statuses = [], messages = [];
  const preview = previewUpdates(async ({ appearance }) => ({ index: appearance }), (...state) => statuses.push(state), 0);
  preview.look({ appearance: 'first' });
  preview.open();
  preview.connect(message => messages.push(message));
  await turn();
  const frame = (model, decor, offset = 0) => preview.frameStatus(model, '', decor, messages.at(-1).revision + offset);
  frame('ready', 'ready');
  frame('ready', 'ready');

  preview.view({ scene: 5 });
  frame('ready', 'ready', -1);
  frame('ready', 'loading');
  frame('ready', 'error');
  preview.view({ dynamic: true });
  frame('ready', 'error');

  preview.look({ appearance: 'second' });
  await turn();
  frame('ready', 'error');
  preview.view({ night: true });
  frame('ready', 'ready');
  assert.deepEqual(statuses, [
    ['loading', '', 'loading'],
    ['ready', '', 'ready'],
    ['ready', '', 'loading'],
    ['ready', '', 'error'],
    ['loading', '', 'error'],
    ['ready', '', 'error'],
    ['ready', '', 'loading'],
    ['ready', '', 'ready'],
  ]);
  preview.dispose();
});

test('reports independent loading batches and clears diagnostic progress on transitions', async () => {
  const statuses = [], messages = [];
  const preview = previewUpdates(async ({ appearance }) => ({ index: appearance }), (...state) => statuses.push(state), 0);
  preview.look({ appearance: 'first' });
  preview.open();
  preview.connect(message => messages.push(message));
  await turn();
  const textures = { step: 'textures', done: 54, total: 132 };
  const geometry = { step: 'geometry', done: 0, total: 0 };
  const frame = (model, decor, modelProgress, decorProgress, revision = messages.at(-1).revision) =>
    preview.frameStatus(model, '', decor, revision, modelProgress, decorProgress);

  frame('loading', 'loading', textures, geometry);
  assert.deepEqual(statuses.at(-1), ['loading', '', 'loading', {
    modelProgress: textures, decorProgress: { step: 'geometry' },
  }]);
  const count = statuses.length;
  frame('loading', 'loading', { ...textures }, { ...geometry });
  frame('ready', 'ready', null, null, messages.at(-1).revision - 1);
  assert.equal(statuses.length, count);

  frame('ready', 'loading', textures, { step: 'textures', done: 8, total: 4 });
  assert.deepEqual(statuses.at(-1), ['ready', '', 'loading', {
    modelProgress: undefined, decorProgress: { step: 'textures' },
  }]);
  preview.view({ scene: 4 });
  assert.deepEqual(statuses.at(-1), ['ready', '', 'loading']);
  frame('loading', 'loading', textures, geometry);
  preview.look({ appearance: 'second' });
  assert.deepEqual(statuses.at(-1), ['loading', '', 'loading', {
    modelProgress: undefined, decorProgress: { step: 'geometry' },
  }]);
  frame('loading', 'error', { step: 'unexpected', done: 2, total: 2 }, geometry);
  assert.deepEqual(statuses.at(-1), ['loading', '', 'error']);
  preview.frameError('GPU unavailable');
  assert.deepEqual(statuses.at(-1), ['error', 'GPU unavailable', undefined]);
  preview.dispose();
});
