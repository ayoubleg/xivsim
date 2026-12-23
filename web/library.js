// The file-input fallback grants access only for this page.
export function gameFiles(list) {
  const files = new Map();
  for (const f of list) {
    const m = /(?:^|\/)((?:ffxiv|ex\d+)\/[a-f0-9]{6}\.win32\.(?:index2?|dat[0-7]))$/.exec(f.webkitRelativePath.toLowerCase());
    if (!m) continue;
    if (files.has(m[1])) throw Error('Duplicate SqPack: ' + m[1]);
    files.set(m[1], f);
  }
  return files;
}

// Keep directory permissions in this origin's IndexedDB. Never persist a file,
// an absolute path, or a list of the directory's contents.
function savedFolder(key, handle) {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('xivsim.folders', 1);
    let blocked = false;
    request.onupgradeneeded = () => request.result.createObjectStore('handles');
    request.onerror = () => reject(request.error);
    request.onblocked = () => { blocked = true; reject(Error('Storage blocked')); };
    request.onsuccess = () => {
      const db = request.result;
      try {
        if (blocked) return;
        const tx = db.transaction('handles', handle === undefined ? 'readonly' : 'readwrite');
        const store = tx.objectStore('handles');
        const op = handle === undefined ? store.get(key) : handle === null ? store.delete(key) : store.put(handle, key);
        tx.oncomplete = () => resolve(op.result);
        tx.onabort = () => reject(tx.error);
      } catch (error) {
        reject(error);
      } finally { db.close(); }
    };
  });
}

// Only enter the expected SqPack folders. A selected installation can contain
// unrelated data, even when it also contains a valid game/ directory.
export async function directoryFiles(root) {
  const files = new Map();
  async function visit(dir, depth) {
    const folder = dir.name.toLowerCase();
    const category = /^(ffxiv|ex\d+)$/.test(folder);
    for await (const entry of dir.values()) {
      const name = entry.name.toLowerCase();
      if (category) {
        if (entry.kind !== 'file' || !/^[a-f0-9]{6}\.win32\.(?:index2?|dat[0-7])$/.test(name)) continue;
        const key = folder + '/' + name;
        if (files.has(key)) throw Error('Duplicate SqPack: ' + key);
        files.set(key, await entry.getFile());
      } else if (entry.kind === 'directory' && depth < 3 && /^(game|sqpack|ffxiv|ex\d+)$/.test(name)) {
        await visit(entry, depth + 1);
      }
    }
  }
  await visit(root, 0);
  return files;
}

// Do not offer the game UI on a partial installation containing just the
// indexes. The data must belong to the same chunk as the index. Some
// installations only have index2, and not every chunk starts at dat0.
export function hasChunk(files, category) {
  for (const [path, file] of files) {
    if ((category && !path.startsWith('ffxiv/' + category)) || !/\.dat[0-7]$/.test(path) || !file.size) continue;
    const prefix = path.slice(0, -4);
    if (files.get(prefix + 'index')?.size || files.get(prefix + 'index2')?.size) return true;
  }
  return false;
}

const labels = {
  fr: {
    title: 'Fichiers du jeu', creator: 'Fichiers du jeu et personnage', game: 'Dossier du jeu',
    benchmark: 'Dossier du benchmark (facultatif)', pick: 'Choisir un dossier',
    privacy: 'Choisis le dossier game ou sqpack. Les fichiers restent sur cet appareil. Si ton navigateur le permet, il mémorise tes dossiers. Déconnecter les oublie.',
    reconnect: 'Reconnecter', saved: 'Dossier mémorisé, accès à autoriser', temporary: 'Dossier connecté pour cet onglet',
    useLocal: 'Lire dans le jeu ce qui manque au pack', close: 'Fermer',
    next: 'Continuer', skip: 'Continuer avec les fichiers du site', checking: 'Vérification…',
    invalid: 'Dossier incomplet ou illisible. Choisis un dossier qui contient les archives sqpack.',
    ready: 'Dossier connecté', empty: 'Aucun dossier sélectionné', disconnect: 'Déconnecter',
    applied: 'Personnage prêt pour le prochain combat.',
  },
  en: {
    title: 'Game files', creator: 'Game files and character', game: 'Game folder',
    benchmark: 'Benchmark folder (optional)', pick: 'Choose folder',
    privacy: 'Choose the game or sqpack folder. Files stay on this device. Supported browsers remember your folders. Disconnect to forget a folder.',
    reconnect: 'Reconnect', saved: 'Folder saved, access required', temporary: 'Folder connected for this tab',
    useLocal: 'Read files missing from the pack from the game', close: 'Close',
    next: 'Continue', skip: 'Continue with files from the site', checking: 'Checking…',
    invalid: 'Folder incomplete or unreadable. Choose a folder that contains SqPack archives.',
    ready: 'Folder connected', empty: 'No folder selected', disconnect: 'Disconnect',
    applied: 'Character ready for the next fight.',
  },
  de: {
    title: 'Spieldateien', creator: 'Spieldateien und Charakter', game: 'Spielordner',
    benchmark: 'Benchmark-Ordner (optional)', pick: 'Ordner wählen',
    privacy: 'Wähle den Ordner game oder sqpack. Die Dateien bleiben auf diesem Gerät. Kompatible Browser merken sich deine Ordner. Trennen entfernt den gespeicherten Ordner.',
    reconnect: 'Erneut verbinden', saved: 'Ordner gespeichert, Zugriff erforderlich', temporary: 'Ordner für diesen Tab verbunden',
    useLocal: 'Fehlende Dateien aus dem Spiel lesen', close: 'Schließen',
    next: 'Weiter', skip: 'Mit den Dateien der Website fortfahren', checking: 'Prüfung…',
    invalid: 'Ordner unvollständig oder nicht lesbar. Wähle einen Ordner mit SqPack-Archiven.',
    ready: 'Ordner verbunden', empty: 'Kein Ordner ausgewählt', disconnect: 'Trennen',
    applied: 'Charakter bereit für den nächsten Kampf.',
  },
  ja: {
    title: 'ゲームファイル', creator: 'ゲームファイルとキャラクター', game: 'ゲームフォルダー',
    benchmark: 'ベンチマークのフォルダー（任意）', pick: 'フォルダーを選ぶ',
    privacy: 'game または sqpack フォルダーを選択してください。ファイルは端末内に残ります。対応ブラウザーでは選択したフォルダーを記憶します。切断すると登録が解除されます。',
    reconnect: '再接続', saved: 'フォルダーは登録済みです。アクセスを許可してください', temporary: 'このタブでのみ接続済み',
    useLocal: 'パックにないファイルをゲームから読み込む', close: '閉じる',
    next: '続ける', skip: 'サイトのファイルで続ける', checking: '確認中…',
    invalid: 'フォルダーが不完全か読み取れません。SqPack アーカイブを含むフォルダーを選択してください。',
    ready: '接続済み', empty: 'フォルダーが選択されていません', disconnect: '切断',
    applied: '次の戦闘でこのキャラクターを使用します。',
  },
};

export async function readLocal(path, benchmark, game) {
  if (benchmark) {
    try {
      const bytes = await benchmark.call('read', path);
      if (bytes != null) return bytes;
    } catch (error) {
      if (!game) throw error;
    }
  }
  return game ? game.call('read', path) : null;
}

export function gameUIState(previous, useLocal, game, benchmark) {
  if (previous && previous.useLocal === useLocal && previous.game === game && previous.benchmark === benchmark) {
    return previous;
  }
  return {
    useLocal, game, benchmark,
    revision: previous ? previous.revision + 1 : 0,
    available: useLocal && Boolean(game?.uiCommon || benchmark?.uiCommon) && Boolean(game?.uiLayout || benchmark?.uiLayout),
  };
}

export function gameFilePreferences(value) {
  try {
    const saved = JSON.parse(value);
    return { configured: saved?.configured === true, useLocal: saved?.useLocal !== false };
  } catch {
    return { configured: false, useLocal: true };
  }
}

// Only substitute an archive explicitly listed by this site, never an arbitrary
// URL or a custom pack that happens to have the same file name.
export function localCombatArchive(requested, packs, base) {
  if (!requested || !Array.isArray(packs)) return requested;
  const canonical = path => {
    try {
      const url = new URL(path, base);
      return url.origin === new URL(base).origin && !url.search && !url.hash ? url.href : null;
    } catch { return null; }
  };
  const href = canonical(requested);
  if (!href) return requested;
  const full = packs.find(p => p.fight && p.public === false && !p.audio && p.url && canonical(p.url) === href);
  if (!full) return requested;
  return packs.find(p => p.fight === full.fight && p.public === true && !p.audio && p.url && canonical(p.url))?.url || requested;
}

// Missing categories can be served by range requests against the full pack.
// A partial benchmark on its own must never switch a fight to a logic-only pack.
export function hasCombatFiles(files) {
  return ['01', '02', '04', '08', '0a'].every(category => hasChunk(files, category));
}

function stored(key) {
  try { return localStorage.getItem(key); }
  catch { return null; }
}

function store(key, value) {
  try {
    if (value == null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch { /* The preference still applies in this tab. */ }
}
function connection() {
  const worker = new Worker(new URL('./local-worker.js', import.meta.url), { type: 'module' });
  let seq = 0, closed;
  const pending = new Map();
  function stop(reason = 'Disconnected') {
    closed = Error(reason);
    worker.terminate();
    for (const { reject } of pending.values()) reject(closed);
    pending.clear();
  }
  worker.onerror = e => stop(e.message);
  worker.onmessageerror = () => stop('Invalid worker response');
  worker.onmessage = ({ data: { id, value, error } }) => {
    const p = pending.get(id);
    pending.delete(id);
    if (error) p?.reject(Error(error)); else p?.resolve(value);
  };
  return {
    stop,
    call: (op, arg) => new Promise((resolve, reject) => {
      if (closed) return reject(closed);
      const id = ++seq;
      pending.set(id, { resolve, reject });
      try { worker.postMessage({ id, op, arg }); }
      catch (e) { pending.delete(id); reject(e); }
    }),
  };
}

export function installLibrary(module, lang) {
  const t = labels[lang] || labels.en;
  const dialog = document.createElement('dialog');
  dialog.id = 'library';
  dialog.setAttribute('aria-labelledby', 'library-title');
  dialog.setAttribute('aria-describedby', 'library-privacy');
  dialog.innerHTML = `<header><h1 id="library-title"></h1><button id="leave"></button></header>
    <div class="library-scroll">
      <p id="library-privacy">${t.privacy}</p>
      <div class="sources">
        <fieldset class="library-source">
          <legend>${t.game}</legend>
          <div class="library-actions">
            <button id="pick">${t.pick}</button>
            <button id="reconnect" hidden>${t.reconnect}</button>
            <input id="sqpack" type="file" webkitdirectory multiple hidden>
            <button id="forget" hidden>${t.disconnect}</button>
          </div>
          <output id="game-status" role="status">${t.empty}</output>
        </fieldset>
        <fieldset class="library-source">
          <legend>${t.benchmark}</legend>
          <div class="library-actions">
            <button id="pick-benchmark">${t.pick}</button>
            <button id="reconnect-benchmark" hidden>${t.reconnect}</button>
            <input id="benchmark-sqpack" type="file" webkitdirectory multiple hidden>
            <button id="forget-benchmark" hidden>${t.disconnect}</button>
          </div>
          <output id="benchmark-status" role="status">${t.empty}</output>
        </fieldset>
        <label id="library-fallback"><input type="checkbox">${t.useLocal}</label>
      </div>
    </div>
    <section></section>
    <footer><button id="library-continue"></button></footer>`;
  document.body.append(dialog);

  const el = selector => dialog.querySelector(selector);
  const title = el('#library-title'), leave = el('#leave'), proceed = el('#library-continue');
  const footer = el('footer'), editor = el('section'), checkbox = el('#library-fallback input');
  const preferenceKey = 'xivsim.webGameFiles', appearanceKey = 'xivsim.webAppearance';
  const preferences = gameFilePreferences(stored(preferenceKey));
  let appearance, creator, mountingFor, showCreator, firstRun, pending, gameUI;
  const game = {
    key: 'game', reconnect: el('#reconnect'),
    input: el('#sqpack'), pick: el('#pick'), forget: el('#forget'), status: el('#game-status'),
  };
  const benchmark = {
    key: 'benchmark', reconnect: el('#reconnect-benchmark'),
    input: el('#benchmark-sqpack'), pick: el('#pick-benchmark'),
    forget: el('#forget-benchmark'), status: el('#benchmark-status'),
  };

  function updateContinue() {
    proceed.textContent = preferences.useLocal && (game.source || benchmark.source) ? t.next : t.skip;
  }

  function savePreferences() {
    store(preferenceKey, JSON.stringify(preferences));
  }

  checkbox.checked = preferences.useLocal;
  checkbox.onchange = () => {
    preferences.useLocal = checkbox.checked;
    updateSources();
    savePreferences();
  };

  function updateSources() {
    gameUI = gameUIState(gameUI, preferences.useLocal, game.source, benchmark.source);
    window.xivGameUIRevision = gameUI.revision;
    window.xivGameReady = preferences.useLocal && Boolean(game.source);
    window.xivLocalCombat = preferences.useLocal && Boolean(game.source?.combat);
    window.xivLocalAudio = preferences.useLocal && Boolean(game.source?.audio);
    updateContinue();
  }

  function disposeCreator() {
    creator?.dispose();
    creator = mountingFor = undefined;
    editor.replaceChildren();
  }

  const readSelected = path => readLocal(path, benchmark.source, game.source);
  window.xivUseGameFiles = () => preferences.useLocal;
  window.xivHasGameUI = () => gameUI.available;
  window.xivReadGame = async path => preferences.useLocal ? readSelected(path) : null;
  window.xivLocalAppearance = () => preferences.useLocal ? appearance?.index : undefined;
  window.xivResolveAppearance = async text => {
    if (!preferences.useLocal || !game.source || text.length > 1e6) return null;
    const result = await game.source.call('creator', { op: 'apply', appearance: text, lang });
    return result.index;
  };
  updateSources();

  async function ensureCreator() {
    const source = game.source;
    if (!source || creator || mountingFor === source || !dialog.open || !showCreator) return;
    mountingFor = source;
    try {
      const { mountCreator } = await import('./creator.js');
      if (game.source !== source || !dialog.open || !showCreator) return;
      const request = data => source.call('creator', data);
      const apply = data => {
        if (game.source !== source) return;
        store(appearanceKey, data?.appearance);
        appearance = data;
        game.status.textContent = data ? t.applied : t.ready;
        dialog.close();
      };
      creator = mountCreator(editor, request, apply, lang, {
        module: await module, read: readSelected, close: () => dialog.close(),
      });
      creator.setVisible(true);
      await creator.ready;
    } catch (error) {
      if (game.source === source) game.status.textContent = String(error);
    } finally {
      if (mountingFor === source) mountingFor = undefined;
    }
  }

  function open(creatorMode, initial = false) {
    if (initial && preferences.configured) return false;
    if (dialog.open) return true;
    showCreator = creatorMode;
    firstRun = initial;
    dialog.dataset.mode = creatorMode ? 'creator' : 'game-files';
    title.textContent = creatorMode ? t.creator : t.title;
    editor.hidden = !creatorMode;
    leave.hidden = initial;
    leave.textContent = t.close;
    footer.hidden = !initial;
    dialog.showModal();
    window.xivCreatorAudio?.(showCreator);
    if (showCreator) {
      creator?.setVisible(true);
      ensureCreator();
    } else {
      game.pick.focus();
    }
    return true;
  }

  window.xivOpenLibrary = () => open(true);
  window.xivOpenGameFiles = ({ firstRun: initial = false } = {}) => open(false, initial);
  leave.onclick = proceed.onclick = () => dialog.close();
  dialog.addEventListener('close', () => {
    if (dialog.open) return;
    window.xivCreatorAudio?.(false);
    if (!showCreator || game.source) {
      // When a local source was chosen, only skip setup after restoring it.
      preferences.configured = !(preferences.useLocal && (game.source || benchmark.source));
      savePreferences();
    }
    if (firstRun) pending?.stop();
    creator?.setVisible(false);
    document.querySelector('#xivsim')?.focus();
  });
  // Prevent the game from processing dialog input.
  for (const type of ['keydown', 'keyup', 'pointerdown', 'pointerup', 'wheel']) {
    dialog.addEventListener(type, e => e.stopPropagation());
  }

  function setChecking(checking) {
    proceed.disabled = checking;
    for (const folder of [game, benchmark]) {
      folder.pick.disabled = folder.forget.disabled = folder.reconnect.disabled = checking;
    }
  }

  async function refreshBenchmark() {
    const source = game.source;
    if (!source) return;
    await source.call('benchmark', benchmark.source?.files);
    if (game.source !== source) return;
    if (appearance) {
      const saved = appearance.appearance;
      try {
        const next = await source.call('creator', { op: 'apply', appearance: saved, lang });
        if (game.source === source && appearance?.appearance === saved) appearance = next;
      } catch {
        if (game.source === source && appearance?.appearance === saved) appearance = undefined;
      }
    }
    await creator?.refreshSources();
  }

  function release(folder) {
    folder.source?.stop();
    folder.source = undefined;
    folder.forget.hidden = true;
    folder.status.textContent = t.empty;
    if (folder === game) {
      disposeCreator();
      appearance = undefined;
    }
  }

  for (const folder of [game, benchmark]) {
    const isBenchmark = folder === benchmark;
    folder.pick.onclick = async () => {
      if (!window.showDirectoryPicker) return folder.input.click();
      try {
        const handle = await window.showDirectoryPicker({ id: 'xivsim-' + folder.key, mode: 'read' });
        await connect(handle);
      } catch (error) {
        if (error.name !== 'AbortError') folder.input.click();
      }
    };
    folder.reconnect.onclick = async () => {
      try {
        if (await folder.handle.requestPermission({ mode: 'read' }) === 'granted') {
          await connect(folder.handle);
        }
      } catch { folder.status.textContent = t.invalid; }
    };
    folder.forget.onclick = async () => {
      setChecking(true);
      release(folder);
      folder.handle = undefined;
      folder.reconnect.hidden = true;
      updateSources();
      try {
        await savedFolder(folder.key, null).catch(() => {});
        if (isBenchmark) await refreshBenchmark();
      } catch { folder.status.textContent = t.invalid; }
      finally { setChecking(false); }
      folder.pick.focus();
    };
    folder.input.onchange = () => {
      if (folder.input.files.length) return connect(null);
    };
    folder.restore = async () => {
      folder.handle = await savedFolder(folder.key).catch(() => null);
      if (!folder.handle) return;
      folder.reconnect.hidden = folder.forget.hidden = false;
      folder.status.textContent = t.saved;
      if (!preferences.useLocal) return;
      try {
        if (await folder.handle.queryPermission({ mode: 'read' }) === 'granted') {
          await connect(folder.handle, true);
        }
      } catch { /* Reconnection needs a user gesture. */ }
    };
    async function connect(handle, restoring = false) {
      let candidate;
      let loadedAppearance;
      setChecking(true);
      folder.status.textContent = t.checking;
      try {
        const files = handle ? await directoryFiles(handle) : gameFiles(folder.input.files);
        if (!hasChunk(files, isBenchmark ? undefined : '0a')) throw Error(t.invalid);
        const compiled = await module;
        if (firstRun && !dialog.open) throw Error('Cancelled');
        pending = candidate = connection();
        if (isBenchmark) candidate.files = files;
        await candidate.call('open', {
          module: compiled, files, benchmark: isBenchmark,
          overlay: isBenchmark ? undefined : benchmark.source?.files,
        });
        candidate.uiCommon = hasChunk(files, '00');
        candidate.uiLayout = hasChunk(files, '06');
        candidate.combat = !isBenchmark && hasCombatFiles(files);
        candidate.audio = !isBenchmark && hasChunk(files, '07') && hasChunk(files, '0c');
        const saved = isBenchmark ? null : stored(appearanceKey);
        if (saved) {
          try { loadedAppearance = await candidate.call('creator', { op: 'apply', appearance: saved, lang }); }
          catch { /* An appearance from another installation may not resolve. */ }
        }
        if (firstRun && !dialog.open) {
          candidate.stop();
          folder.status.textContent = folder.source ? t.ready : t.empty;
          return;
        }
        release(folder);
        folder.source = candidate;
        candidate = undefined;
        if (!isBenchmark) appearance = loadedAppearance;
        if (!restoring) {
          try {
            await savedFolder(folder.key, handle);
            folder.handle = handle;
          } catch {
            folder.handle = undefined;
            await savedFolder(folder.key, null).catch(() => {});
          }
        }
        folder.reconnect.hidden = true;
        folder.forget.hidden = false;
        folder.status.textContent = folder.handle ? t.ready : t.temporary;
        updateSources();
        if (isBenchmark) await refreshBenchmark();
        else ensureCreator();
      } catch {
        candidate?.stop();
        folder.status.textContent = firstRun && !dialog.open ? (folder.source ? t.ready : t.empty) : t.invalid;
      } finally {
        pending = undefined;
        folder.input.value = '';
        setChecking(false);
      }
    }
  }
  return async function restore(allow) {
    if (!allow) return;
    // Load the overlay first so the saved appearance sees it on its first read.
    await benchmark.restore();
    await game.restore();
    if (preferences.useLocal && (game.handle || benchmark.handle)) {
      preferences.configured = Boolean(game.source && (!benchmark.handle || benchmark.source));
    }
  };
}
