// The worker reads the game's catalogs, applies the same controls as the native
// editor and resolves a look only on confirmation. All labels and file names are text.
import { mountPreview, previewLook } from './creator-preview.js';

export const STUDIO_SCENES = Object.freeze([1, 5, 2, 3, 4]);

const texts = {
  en: {
    settings: 'Character settings', body: 'Appearance', gear: 'Equipment', name: 'Name', clan: 'Race, clan and gender',
    use: 'Use this character', reset: 'Use pack character', save: 'Export', load: 'Import', fresh: 'New',
    wait: 'Reading game files…', search: 'Search', slot: 'Slot', item: 'Item', dye: 'Dye', none: 'None',
    slots: 'Head|Body|Hands|Legs|Feet|Ears|Neck|Wrists|Left ring|Right ring|Main hand|Off hand',
    hint: 'Applied to your seat in the next fight. Saved in this browser.',
    limit: 'First 100 matches. Refine your search to see others.', bad: 'Choose a .dat, .chara or appearance JSON file up to 1 MB.',
    preview: '3D preview', scene: 'Scene', scenes: ['Aether', 'Coast (La Noscea)', 'Forest', 'Desert', 'House'],
    light: 'Lighting', etherLights: ['Lighting 1', 'Lighting 2'], outdoorLights: ['Day', 'Night'],
    previewTab: 'Preview', pose: 'Pose', still: 'Static', animated: 'Dynamic',
    staticPose: 'Static pose', defaultPose: 'Default', numberedPose: 'Pose',
    outfit: 'Outfit', outfits: ['Racial outfit', 'Job', 'Underwear', 'Custom equipment'], job: 'Job',
    outfitNote: 'Only custom equipment is saved.',
    weapon: 'Show weapon', hat: 'Show hat', visor: 'Toggle visor', ears: 'Show Viera ears', glasses: 'Glasses',
    hidePanels: 'Hide panels', showPanels: 'Show panels',
    extras: { Highlights: 'Highlights', HighlightsColor: 'Highlights colour', Lipstick: 'Lip colour on',
      FacePaintReversed: 'Reverse face paint', LegacyTattoo: 'Old tattoo' },
    previewLoading: 'Loading preview…', previewError: 'The preview could not load.',
    progressModel: 'Character', progressDecor: 'Scene',
    progressSteps: { preparing: 'Preparing', sky: 'Sky', effects: 'Effects', materials: 'Materials', textures: 'Textures', geometry: 'Geometry', rig: 'Rig', finishing: 'Finishing', warming: 'Warming up' },
    previewDecorError: 'The scene files are missing or could not be read.',
  },
  fr: {
    settings: 'Réglages du personnage', body: 'Apparence', gear: 'Équipement', name: 'Nom', clan: 'Race, clan et genre',
    use: 'Utiliser ce personnage', reset: 'Revenir au personnage du pack', save: 'Exporter', load: 'Importer', fresh: 'Nouveau',
    wait: 'Lecture des fichiers du jeu…', search: 'Rechercher', slot: 'Emplacement', item: 'Objet', dye: 'Teinture', none: 'Aucun',
    slots: 'Tête|Torse|Mains|Jambes|Pieds|Oreilles|Cou|Poignets|Bague gauche|Bague droite|Main principale|Main secondaire',
    hint: 'Ce personnage sera sur ton siège au prochain combat. Il est enregistré dans ce navigateur.',
    limit: '100 premiers résultats. Affine ta recherche pour voir les autres.', bad: 'Choisis un fichier .dat, .chara ou JSON d’apparence de 1 Mo maximum.',
    preview: 'Aperçu 3D', scene: 'Décor', scenes: ['Éther', 'Côte (La Noscea)', 'Forêt', 'Désert', 'Maison'],
    light: 'Éclairage', etherLights: ['Éclairage 1', 'Éclairage 2'], outdoorLights: ['Jour', 'Nuit'],
    previewTab: 'Aperçu', pose: 'Pose', still: 'Statique', animated: 'Dynamique',
    staticPose: 'Pose statique', defaultPose: 'Par défaut', numberedPose: 'Pose',
    outfit: 'Tenue', outfits: ['Ethnique', 'Job', 'Sous-vêtements', 'Personnalisée'], job: 'Job',
    outfitNote: 'Seul l’équipement personnalisé est enregistré.',
    weapon: "Afficher l'arme", hat: 'Afficher le chapeau', visor: 'Basculer la visière', ears: 'Afficher les oreilles de Viéra', glasses: 'Lunettes',
    hidePanels: 'Masquer les panneaux', showPanels: 'Afficher les panneaux',
    extras: { Highlights: 'Mèches', HighlightsColor: 'Couleur des mèches', Lipstick: 'Rouge à lèvres',
      FacePaintReversed: 'Inverser le maquillage', LegacyTattoo: 'Ancien tatouage' },
    previewLoading: 'Chargement de l’aperçu…', previewError: 'Impossible de charger l’aperçu.',
    progressModel: 'Personnage', progressDecor: 'Décor',
    progressSteps: { preparing: 'Préparation', sky: 'Ciel', effects: 'Effets', materials: 'Matériaux', textures: 'Textures', geometry: 'Géométrie', rig: 'Squelette', finishing: 'Finalisation', warming: 'Initialisation du rendu' },
    previewDecorError: 'Les fichiers du décor sont manquants ou illisibles.',
  },
  de: {
    settings: 'Charaktereinstellungen', body: 'Aussehen', gear: 'Ausrüstung', name: 'Name', clan: 'Volk, Stamm und Geschlecht',
    use: 'Charakter verwenden', reset: 'Charakter des Pakets verwenden', save: 'Exportieren', load: 'Importieren', fresh: 'Neu',
    wait: 'Spieldateien werden gelesen…', search: 'Suchen', slot: 'Platz', item: 'Gegenstand', dye: 'Farbstoff', none: 'Ohne',
    slots: 'Kopf|Rumpf|Hände|Beine|Füße|Ohren|Hals|Handgelenke|Linker Ring|Rechter Ring|Haupthand|Nebenhand',
    hint: 'Ab dem nächsten Kampf auf deinem Platz. In diesem Browser gespeichert.',
    limit: 'Erste 100 Treffer. Suche weiter eingrenzen.', bad: 'Wähle eine .dat-, .chara- oder Erscheinungs-JSON-Datei bis 1 MB.',
    preview: '3D-Vorschau', scene: 'Szene', scenes: ['Äther', 'Küste (La Noscea)', 'Wald', 'Wüste', 'Haus'],
    light: 'Beleuchtung', etherLights: ['Beleuchtung 1', 'Beleuchtung 2'], outdoorLights: ['Tag', 'Nacht'],
    previewTab: 'Vorschau', pose: 'Pose', still: 'Statisch', animated: 'Dynamisch',
    staticPose: 'Statische Pose', defaultPose: 'Standard', numberedPose: 'Pose',
    outfit: 'Kleidung', outfits: ['Volkskleidung', 'Job', 'Unterwäsche', 'Eigene Ausrüstung'], job: 'Job',
    outfitNote: 'Gespeichert wird nur die eigene Ausrüstung.',
    weapon: 'Waffe anzeigen', hat: 'Hut anzeigen', visor: 'Visier umschalten', ears: 'Viera-Ohren anzeigen', glasses: 'Brille',
    hidePanels: 'Bedienfelder ausblenden', showPanels: 'Bedienfelder einblenden',
    extras: { Highlights: 'Strähnen', HighlightsColor: 'Strähnenfarbe', Lipstick: 'Lippenstift',
      FacePaintReversed: 'Gesichtsbemalung umkehren', LegacyTattoo: 'Altes Tattoo' },
    previewLoading: 'Vorschau wird geladen…', previewError: 'Die Vorschau konnte nicht geladen werden.',
    progressModel: 'Charakter', progressDecor: 'Szene',
    progressSteps: { preparing: 'Vorbereitung', sky: 'Himmel', effects: 'Effekte', materials: 'Materialien', textures: 'Texturen', geometry: 'Geometrie', rig: 'Skelett', finishing: 'Abschluss', warming: 'Renderstart' },
    previewDecorError: 'Die Dateien der Szene fehlen oder konnten nicht gelesen werden.',
  },
  ja: {
    settings: 'キャラクター設定', body: '外見', gear: '装備', name: '名前', clan: '種族・部族・性別',
    use: 'このキャラクターを使う', reset: 'パックのキャラクターに戻す', save: '書き出し', load: '読み込み', fresh: '新規',
    wait: 'ゲームファイルを読み込んでいます…', search: '検索', slot: '部位', item: 'アイテム', dye: '染色', none: 'なし',
    slots: '頭|胴|手|脚|足|耳|首|腕|左指|右指|メインアーム|サブアーム',
    hint: 'このブラウザに保存し、次の戦闘で自分の席に適用します。',
    limit: '先頭100件を表示中。検索条件を絞り込んでください。', bad: '1 MB以下の.dat、.chara、または外見JSONを選択してください。',
    preview: '3Dプレビュー', scene: '背景', scenes: ['エーテル空間', '海岸（ラノシア）', '森林', '砂漠', '家'],
    light: '照明', etherLights: ['照明1', '照明2'], outdoorLights: ['昼', '夜'],
    previewTab: 'プレビュー', pose: '動き', still: '静止', animated: '動作',
    staticPose: '静止ポーズ', defaultPose: 'デフォルト', numberedPose: 'ポーズ',
    outfit: '衣装', outfits: ['種族装備', 'ジョブ装備', '下着', 'カスタム'], job: 'ジョブ',
    outfitNote: '保存されるのはカスタム装備のみです。',
    weapon: '武器を表示', hat: '帽子を表示', visor: 'バイザーを切り替える', ears: 'ヴィエラの耳を表示', glasses: 'メガネ',
    hidePanels: 'パネルを隠す', showPanels: 'パネルを表示',
    extras: { Highlights: 'メッシュ', HighlightsColor: 'メッシュの色', Lipstick: '口紅',
      FacePaintReversed: 'フェイスペイント反転', LegacyTattoo: '旧タトゥー' },
    previewLoading: 'プレビューを読み込んでいます…', previewError: 'プレビューを読み込めませんでした。',
    progressModel: 'キャラクター', progressDecor: '背景',
    progressSteps: { preparing: '準備', sky: '空', effects: 'エフェクト', materials: 'マテリアル', textures: 'テクスチャ', geometry: 'ジオメトリ', rig: 'スケルトン', finishing: '仕上げ', warming: '描画の初期化' },
    previewDecorError: '背景ファイルが見つからないか、読み込めませんでした。',
  },
};

const css = `
.xs-creator { display:grid; gap:12px; color:#f6f2e9; min-width:0; }
.xs-creator [hidden] { display:none !important; }
.xs-creator .xc-row { display:flex; flex-wrap:wrap; align-items:end; gap:8px; }
.xs-creator .xc-grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(198px,100%),1fr)); gap:14px; }
.xs-creator .xc-flags { display:flex; flex-wrap:wrap; gap:4px; }
.xs-creator .xc-flags button { padding:5px 8px; }
.xs-creator .xc-flags [aria-pressed=true] { background:#f0c45a; color:#1b1d22; }
.xs-creator label { display:grid; gap:5px; font-size:13px; color:#d5cfc2; min-width:0; }
.xs-creator .xc-row label { flex:1 1 124px; }
.xs-creator input,.xs-creator select { width:100%; min-width:0; box-sizing:border-box; accent-color:#f0c45a; }
.xs-creator select { font:inherit; color:#f6f2e9; padding:8px; border:1px solid #494d56; background:#24272e; border-radius:5px; }
.xs-creator details { padding:10px; background:#1b1d22; border:1px solid #494d56; border-radius:7px; }
.xs-creator summary { cursor:pointer; color:#f5dfaa; font-weight:600; }
.xs-creator details[open] > summary { margin-bottom:12px; }
.xs-creator .xc-drawer { max-height:34vh; overflow-y:auto; overscroll-behavior:contain; padding:4px; }
.xs-creator .xc-color { display:grid; gap:2px; grid-template-columns:repeat(16,1fr); margin:4px 0; }
.xs-creator button.xc-swatch { display:block; min-height:0; min-width:0; aspect-ratio:1; padding:0; border:0; border-radius:2px; width:100%; height:auto; }
.xs-creator .xc-swatch:is([aria-pressed=true],:focus-visible) { outline:2px solid white; box-shadow:0 0 0 3px #111; z-index:1; }
.xs-creator .xc-primary { background:#f0c45a; color:#1b1d22; font-weight:bold; }
.xs-creator .xc-muted { font-size:12px; color:#d5cfc2; margin:0; }
.xs-creator .xc-status { font-size:13px; color:#f4d293; overflow-wrap:anywhere; }
.xs-creator .xc-status:empty { display:none; }
`;

function node(parent, tag, content, cls) {
  const el = document.createElement(tag);
  if (content != null) el.textContent = content;
  if (cls) el.className = cls;
  parent.append(el);
  return el;
}

function button(parent, text, action, cls) {
  const b = node(parent, 'button', text, cls);
  b.type = 'button';
  b.onclick = action;
  return b;
}

function select(parent, text, pairs, selected, change) {
  const el = node(node(parent, 'label', text), 'select');
  for (const [id, label] of pairs) el.add(new Option(label, id));
  el.value = String(selected);
  el.onchange = () => change(el.value);
  return el;
}

function checkbox(parent, text, checked, change, cls) {
  const label = node(parent, 'label', null, 'xc-check');
  const el = node(label, 'input', null, cls);
  el.type = 'checkbox';
  el.checked = checked;
  node(label, 'span', text);
  el.onchange = () => change(el.checked);
  return el;
}

function radioGroup(parent, title, name, pairs, selected, change) {
  const fieldset = node(parent, 'fieldset', null, 'xc-radio-group');
  node(fieldset, 'legend', title);
  const inputs = new Map();
  for (const [value, text] of pairs) {
    const label = node(fieldset, 'label', null, 'xc-radio');
    const input = node(label, 'input');
    node(label, 'span', text);
    input.type = 'radio';
    input.name = name;
    input.value = value;
    input.checked = value === selected;
    input.onchange = () => change(input.value);
    inputs.set(value, input);
  }
  return {
    fieldset,
    inputs,
    get value() { return fieldset.querySelector(':checked').value; },
    set value(value) { inputs.get(value).checked = true; },
  };
}

export function decodeStudioArt(atlas) {
  if ((atlas?.scale !== 1 && atlas?.scale !== 2) || !Array.isArray(atlas.sprites) || atlas.sprites.length !== 7) return null;
  const sizes = [56, 56, 56, 56, 56, 68, 36];
  const sprites = [];
  for (const [i, sprite] of atlas.sprites.entries()) {
    if (typeof sprite !== 'string') return null;
    const side = sizes[i] * atlas.scale;
    if (sprite.length !== Math.ceil(side * side * 4 / 3) * 4) return null;
    let raw;
    try { raw = atob(sprite); }
    catch { return null; }
    if (raw.length !== side * side * 4) return null;
    sprites.push({ side, pixels: Uint8ClampedArray.from(raw, c => c.charCodeAt(0)) });
  }
  return { scale: atlas.scale, sprites };
}

// Positions in the benchmark's ULD, relative to the thumbnail row. The clock's touch target uses the row's full height.
export function buildSceneArt(t, atlas, chooseScene, toggleLight) {
  const art = decodeStudioArt(atlas);
  if (!art) return null;
  const sceneArt = document.createElement('div');
  sceneArt.className = 'xc-scene-art';
  node(sceneArt, 'div', t.scene, 'xc-scene-caption');
  const row = node(sceneArt, 'div', null, 'xc-scene-strip');
  const halo = node(row, 'canvas', null, 'xc-scene-halo');
  const canvas = node(row, 'canvas', null, 'xc-scene-sprites');
  const width = 342, height = 68;
  halo.width = halo.height = height * art.scale;
  canvas.width = width * art.scale;
  canvas.height = height * art.scale;
  const ctx = canvas.getContext('2d');
  const haloCtx = halo.getContext('2d');
  if (!ctx || !haloCtx) return null;
  const sprites = art.sprites.map(({ side, pixels }) => new ImageData(pixels, side, side));
  haloCtx.putImageData(sprites[5], 0, 0);
  const paint = (index, x, y) => ctx.putImageData(sprites[index], x * art.scale, y * art.scale);
  const target = (title, activate, x, y, w, h) => {
    const el = button(row, '', activate, 'xc-scene-choice');
    el.title = title;
    el.setAttribute('aria-label', title);
    el.style.left = `${x / width * 100}%`;
    el.style.top = `${y / height * 100}%`;
    el.style.width = `${w / width * 100}%`;
    el.style.height = `${h / height * 100}%`;
    return el;
  };
  const buttons = STUDIO_SCENES.map((id, i) => {
    const el = target(t.scenes[i], () => chooseScene(id), i * 60 + 4, 7, 61, 54);
    el.setAttribute('data-scene', id);
    return el;
  });
  const clock = target(t.light, toggleLight, 306, 0, 36, 68);
  clock.className += ' xc-scene-clock';
  return {
    element: sceneArt,
    update(scene, night) {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      const selected = STUDIO_SCENES.indexOf(scene);
      // The selected ring is on its own canvas behind the transparent thumbnails.
      for (const [i, button] of buttons.entries()) {
        paint(i, i * 60 + 6, 6);
        button.setAttribute('aria-pressed', String(i === selected));
      }
      halo.style.left = `${selected * 60 / width * 100}%`;
      clock.hidden = scene === 4;
      if (!clock.hidden) paint(6, 306, 1);
      const lights = scene === 1 ? t.etherLights : t.outdoorLights;
      clock.title = `${t.light} · ${lights[Number(night)]}`;
      clock.setAttribute('aria-label', clock.title);
      clock.setAttribute('aria-pressed', String(night));
    },
  };
}

function bodyMenu(grid, menu, edit) {
  const { label, value, options = [], colors, kind } = menu;
  if (kind === 'Palette' && colors?.length) {
    const palette = node(grid, 'details');
    const summary = node(palette, 'summary', label);
    const chips = node(palette, 'div', null, 'xc-color');
    const selected = colors.find(([id]) => id === value);
    if (selected) summary.style.borderBottom = '4px solid rgb(' + selected[1].join(',') + ')';
    palette.ontoggle = () => {
      if (!palette.open || chips.childElementCount) return;
      for (const [id, rgb] of colors) {
        const chip = button(chips, '', () => {
          chips.querySelector('[aria-pressed=true]')?.setAttribute('aria-pressed', 'false');
          chip.setAttribute('aria-pressed', 'true');
          summary.style.borderBottom = '4px solid ' + chip.style.background;
          edit(id);
        }, 'xc-swatch');
        chip.style.background = 'rgb(' + rgb.join(',') + ')';
        chip.title = label + ' ' + id;
        chip.setAttribute('aria-label', chip.title);
        chip.setAttribute('aria-pressed', String(id === value));
      }
    };
  } else if (kind === 'Toggle') {
    checkbox(grid, label, value !== 0, on => edit(Number(on)));
  } else if (kind === 'Flags') {
    const box = node(grid, 'div');
    node(box, 'span', label);
    const flags = node(box, 'div', null, 'xc-flags');
    let bits = value;
    for (let bit = 1, n = 1; bit <= menu.max; bit <<= 1, ++n) {
      if (!(bit & menu.max)) continue;
      const option = button(flags, n, () => {
        bits ^= bit;
        option.setAttribute('aria-pressed', String(Boolean(bits & bit)));
        edit(bits);
      });
      option.setAttribute('aria-label', label + ' ' + n);
      option.setAttribute('aria-pressed', String(Boolean(bits & bit)));
    }
  } else if (kind === 'Slider') {
    const field = node(grid, 'label');
    const caption = node(field, 'span', label + ' · ' + value);
    const input = node(field, 'input');
    input.type = 'range';
    input.min = 0;
    input.max = menu.max;
    input.value = value;
    input.oninput = () => {
      if (input.value && input.validity.valid) {
        caption.textContent = label + ' · ' + input.value;
        edit(input.valueAsNumber);
      }
    };
  } else if (options.length) {
    const values = options.includes(value) ? options : [value, ...options];
    select(grid, label, values.map(v => [v, v]), value, v => edit(Number(v)));
  }
}

export function mountCreator(container, request, apply, lang, { module, read, close }) {
  const t = texts[lang] || texts.en;
  container.replaceChildren();
  const root = node(container, 'div', null, 'xs-creator');
  node(root, 'style', css);
  const row = parent => node(parent, 'div', null, 'xc-row');
  const dialog = container.closest('#library');
  const controlledPanels = ['xc-toolbar', 'xc-editor-panel', 'xc-preview-options'];
  for (const [selector, id] of [[':scope > p', 'xc-privacy'], [':scope > .sources', 'xc-sources']]) {
    const panel = dialog?.querySelector(selector);
    if (!panel) continue;
    panel.id ||= id;
    controlledPanels.push(panel.id);
  }
  const togglePanels = button(root, t.hidePanels, () => {
    const hidden = dialog?.classList.toggle('xc-panels-hidden');
    togglePanels.textContent = hidden ? t.showPanels : t.hidePanels;
    togglePanels.setAttribute('aria-expanded', String(!hidden));
  }, 'xc-panel-toggle');
  togglePanels.setAttribute('aria-expanded', 'true');
  togglePanels.setAttribute('aria-controls', controlledPanels.join(' '));
  const toolbar = row(root);
  toolbar.classList.add('xc-toolbar');
  toolbar.id = 'xc-toolbar';
  const workspace = node(root, 'div', null, 'xc-workspace');
  const editor = node(workspace, 'details', null, 'xc-editor-panel');
  editor.id = 'xc-editor-panel';
  editor.hidden = true;
  node(editor, 'summary', t.settings);
  const panel = node(editor, 'div', null, 'xs-creator xc-editor');
  const previewSettings = node(panel, 'details', null, 'xc-preview-settings');
  node(previewSettings, 'summary', t.previewTab);
  const jobOptions = row(previewSettings);
  jobOptions.classList.add('xc-preview-job-options');
  const job = select(jobOptions, t.job, [], 0, chooseJob);
  job.className = 'xc-preview-job';
  const jobWeapon = checkbox(jobOptions, t.weapon, true, chooseJob, 'xc-job-weapon');
  const poses = [[0, t.defaultPose], ...[1, 2, 3, 4, 5, 6].map(i => [i, `${t.numberedPose} ${i}`])];
  const staticPose = select(previewSettings, t.staticPose, poses, 0, v => {
    pose.value = '0';
    preview.view({ dynamic: false, staticPose: Number(v) });
  });
  staticPose.className = 'xc-static-pose';
  const compact = matchMedia('(max-width: 760px)');
  const resizeEditor = () => { editor.open = !compact.matches; };
  resizeEditor();
  compact.addEventListener('change', resizeEditor);
  const previewPanel = node(workspace, 'div', null, 'xc-preview');
  previewPanel.hidden = true;
  const canvas = node(previewPanel, 'div', null, 'xc-preview-canvas');
  const previewStatus = node(canvas, 'div', '', 'xc-status');
  previewStatus.setAttribute('role', 'status');
  const progressPanel = node(previewPanel, 'div', null, 'xc-preview-progress');
  progressPanel.hidden = true;
  const number = new Intl.NumberFormat(lang);
  function progressRow(title) {
    const item = node(progressPanel, 'div', null, 'xc-progress-row');
    node(item, 'strong', title);
    const detail = node(item, 'span');
    const bar = node(item, 'progress');
    bar.setAttribute('aria-hidden', 'true');
    return (active, progress) => {
      item.hidden = !active;
      if (!active) return;
      const step = t.progressSteps[progress?.step ?? 'preparing'];
      const counted = progress?.total !== undefined;
      const text = counted ? `${step} ${number.format(progress.done)} / ${number.format(progress.total)}` : step;
      if (detail.textContent !== text) detail.textContent = text;
      if (counted) {
        bar.max = progress.total;
        bar.value = progress.done;
      } else {
        bar.removeAttribute('value');
      }
    };
  }
  const updateModel = progressRow(t.progressModel);
  const updateDecor = progressRow(t.progressDecor);
  const preview = mountPreview(canvas, module, t.preview, read, request, (state, detail, decor, progress) => {
    previewPanel.classList.toggle('xc-preview-unavailable', state === 'error' && decor === undefined);
    const modelLoading = state === 'loading';
    const decorLoading = decor === 'loading';
    progressPanel.hidden = !modelLoading && !decorLoading;
    updateModel(modelLoading, progress?.modelProgress);
    updateDecor(decorLoading, progress?.decorProgress);
    const model = state === 'error' ? [t.previewError, detail].filter(Boolean).join(' ') : '';
    const error = [model, decor === 'error' ? t.previewDecorError : ''].filter(Boolean).join(' ');
    previewStatus.classList.toggle('xc-status-loading', !error && !progressPanel.hidden);
    const text = error || (progressPanel.hidden ? '' : t.previewLoading);
    if (previewStatus.textContent !== text) previewStatus.textContent = text;
  }, close);
  const previewOptions = node(previewPanel, 'form', null, 'xc-preview-options');
  previewOptions.id = 'xc-preview-options';
  const pose = radioGroup(previewOptions, t.pose, 'xc-pose', [['0', t.still], ['1', t.animated]], '0', v => {
    preview.view({ dynamic: v === '1' });
  });
  const outfits = ['racial', 'job', 'underwear', 'custom'].map((id, i) => [id, t.outfits[i]]);
  const outfit = radioGroup(previewOptions, t.outfit, 'xc-outfit', outfits, 'custom', refreshPreview);
  outfit.fieldset.setAttribute('aria-describedby', 'xc-outfit-note');
  const sceneOptions = node(previewOptions, 'div', null, 'xc-scene-options');
  let sceneArt;
  const sceneSelect = select(sceneOptions, t.scene, STUDIO_SCENES.map((id, i) => [id, t.scenes[i]]), 1, v => {
    const scene = Number(v);
    lighting.closest('label').hidden = scene === 4;
    const lights = scene === 1 ? t.etherLights : t.outdoorLights;
    for (const [i, label] of lights.entries()) lighting.options[i].text = label;
    preview.view({ scene });
    sceneArt?.update(scene, lighting.value === '1');
  });
  const lighting = select(sceneOptions, t.light, t.etherLights.map((label, i) => [i, label]), 0, v => {
    const night = v === '1';
    preview.view({ night });
    sceneArt?.update(Number(sceneSelect.value), night);
  });
  sceneSelect.closest('label').classList.add('xc-art-input');
  lighting.closest('label').classList.add('xc-art-input');
  sceneSelect.className = 'xc-scene-select';
  lighting.className = 'xc-light-select';
  const status = node(root, 'div', '', 'xc-status xc-editor-status');
  status.setAttribute('role', 'status');
  const edits = new Map();
  let appearance, name, busy = false, visible = false, disposed = false, refreshPending = false;

  async function run(work) {
    if (busy) return;
    busy = true;
    toolbar.inert = panel.inert = true;
    status.textContent = t.wait;
    try {
      await work();
      status.textContent = '';
    } catch (e) {
      status.textContent = String(e?.message || e);
    } finally {
      toolbar.inert = panel.inert = false;
      busy = false;
      if (refreshPending && !disposed) await refreshSources();
    }
  }

  const draft = () => ({ appearance, name: name.value, edits: [...edits], lang });
  function chooseJob() {
    outfit.value = 'job';
    refreshPreview();
  }

  function refreshPreview() {
    if (appearance === undefined) return;
    preview.look(previewLook({ appearance, edits: [...edits], lang }, outfit.value, job.value, jobWeapon.checked));
  }

  function show(data) {
    appearance = data.appearance;
    edits.clear();
    const jobs = data.jobs || [];
    const selectedJob = Number(job.value);
    job.replaceChildren(...jobs.map(([id, label]) => new Option(label, id)));
    if (jobs.some(([id]) => id === selectedJob)) job.value = String(selectedJob);
    job.closest('label').hidden = !jobs.length;
    jobWeapon.closest('label').hidden = !jobs.length;
    outfit.inputs.get('job').disabled = !jobs.length;
    if (!jobs.length && outfit.value === 'job') outfit.value = 'custom';
    if (previewPanel.hidden) {
      previewPanel.hidden = false;
      editor.hidden = false;
      preview.setVisible(visible);
    }
    refreshPreview();
    panel.replaceChildren();
    const identity = row(panel);
    name = node(node(identity, 'label', t.name), 'input');
    name.maxLength = 64;
    name.value = data.name;
    const clan = select(identity, t.clan, data.clans, data.clan, v => run(async () => {
      const next = await request({ op:'open', appearance, name:name.value, lang, clan:v.split(',').map(Number) })
        .catch(e => { clan.value = data.clan; throw e; });
      show(next);
    }));
    const body = node(panel, 'details');
    body.open = !previewSettings.open;
    node(body, 'summary', t.body);
    const grid = node(body, 'div', null, 'xc-grid xc-drawer');
    function renderMenu(parent, menu, label = menu.label) {
      const field = node(parent, 'div', null, 'xc-menu');
      field.dataset.xcField = menu.field;
      field.dataset.xcMenu = menu.id;
      bodyMenu(field, { ...menu, label }, v => {
        edits.set(menu.id, v);
        refreshPreview();
      });
    }
    for (const menu of data.menus) {
      if (!menu.extras?.length) {
        renderMenu(grid, menu);
        continue;
      }
      const group = node(grid, 'div', null, 'xc-menu-group');
      renderMenu(group, menu);
      for (const extra of menu.extras) renderMenu(group, extra, t.extras[extra.field]);
    }

    const gear = node(panel, 'details');
    node(gear, 'summary', t.gear);
    node(gear, 'p', t.outfitNote, 'xc-muted').id = 'xc-outfit-note';
    let display = data.display;
    const displayOptions = row(gear);
    displayOptions.classList.add('xc-gear-display');
    const displayFields = new Map();
    for (const field of ['hat', 'visor', 'ears']) {
      if (typeof display[field] === 'boolean') {
        displayFields.set(field, checkbox(displayOptions, t[field], display[field],
          on => saveDisplay({ [field]: on }), 'xc-gear-' + field));
      }
    }
    let glasses;
    if (display.glasses) {
      const options = [[0, t.none], ...display.glasses.options];
      const { row: id, set } = display.glasses;
      const imported = (id !== 0 || set !== 0) && !display.glasses.options.some(([option]) => option === id);
      if (imported) options.splice(1, 0, [id || -1, '#' + (id || set)]);
      glasses = select(displayOptions, t.glasses, options, imported ? id || -1 : id,
        v => saveDisplay({ glasses: Number(v) }));
      glasses.className = 'xc-gear-glasses';
      if (imported) glasses.selectedOptions[0].disabled = true;
    }
    const top = row(gear);
    const slot = select(top, t.slot, t.slots.split('|').map((v,i) => [i,v]), 0, v => {
      weapon.closest('label').hidden = Number(v) < 10;
      query.value = '';
      results.replaceChildren();
      browse();
    });
    slot.className = 'xc-gear-slot';
    const weapon = checkbox(top, t.weapon, display.weapon, on => saveDisplay({ weapon: on }), 'xc-custom-weapon');
    weapon.closest('label').hidden = true;
    displayFields.set('weapon', weapon);
    const query = node(node(top, 'label', t.search), 'input');
    query.type = 'search';
    query.maxLength = 100;
    query.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); browse(); } };
    button(top, t.search, () => browse());
    const results = node(gear, 'div');
    async function saveDisplay(change) {
      await run(async () => {
        const res = await request({ op:'gear-display', ...draft(), display:change });
        appearance = res.appearance;
        display = res.display;
        edits.clear();
        outfit.value = 'custom';
        refreshPreview();
      });
      for (const [field, input] of displayFields) input.checked = display[field];
      if (glasses) {
        const { row: id, set } = display.glasses;
        glasses.value = String(id || (set ? -1 : 0));
      }
    }

    function browse(change = {}) {
      return run(async () => {
        const res = await request({ op:'gear', ...draft(), search:query.value, slot:Number(slot.value), ...change });
        appearance = res.appearance;
        edits.clear();
        if (change.item !== undefined || change.dyes !== undefined) {
          outfit.value = 'custom';
        }
        refreshPreview();
        results.replaceChildren();
        const items = [[0,t.none], ...res.items];
        if (res.selected && !items.some(([id]) => id === res.selected)) items.splice(1,0,[res.selected,res.itemName || '#' + res.selected]);
        select(results, t.item, items, res.selected, v => browse({ item:Number(v) }));
        if (res.items.length === 100) node(results, 'p', t.limit, 'xc-muted');
        const dyes = row(results);
        const options = [[0,t.none], ...res.dyes];
        select(dyes, t.dye + ' 1', options, res.one, v => browse({ dyes:[Number(v), res.two] }));
        select(dyes, t.dye + ' 2', options, res.two, v => browse({ dyes:[res.one, Number(v)] }));
      });
    }
    gear.ontoggle = () => {
      if (gear.open) {
        body.open = previewSettings.open = false;
        if (!results.childElementCount) browse();
      }
    };
    body.ontoggle = () => { if (body.open) gear.open = previewSettings.open = false; };
    previewSettings.ontoggle = () => { if (previewSettings.open) body.open = gear.open = false; };
    panel.append(previewSettings);
    const actions = row(panel);
    button(actions, t.use, () => run(async () => {
      const result = await request({ op:'apply', ...draft() });
      if (container.contains(root)) await apply(result);
    }), 'xc-primary');
    button(actions, t.save, () => run(async () => {
      const data = await request({ op:'export', ...draft() });
      const link = document.createElement('a');
      link.href = URL.createObjectURL(new Blob([data.appearance], {type:'application/json'}));
      link.download = 'xivsim.appearance.json';
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
    }));
    node(panel, 'p', t.hint, 'xc-muted');
  }

  const open = async fields => show(await request({op:'open',lang,...fields}));
  function savedAppearance() {
    try { return localStorage.getItem('xivsim.webAppearance'); }
    catch { return null; }
  }
  // Keep the draft and the current pose, outfit and scene when the benchmark
  // is attached or removed. Rebuild the catalog as well as the preview.
  async function refreshSources() {
    if (disposed) return;
    if (busy) { refreshPending = true; return; }
    refreshPending = false;
    const fields = appearance === undefined ? { appearance: savedAppearance() } : draft();
    preview.invalidate();
    await run(() => open(fields));
    if (!disposed && visible && !previewPanel.hidden) preview.setVisible(true);
  }
  const file = node(toolbar, 'input');
  file.type = 'file';
  file.accept = '.json,.chara,.dat';
  file.hidden = true;
  file.onchange = () => run(async () => {
    const f = file.files[0];
    if (!f) return;
    file.value = '';
    if (f.size > 1e6 || !/\.(json|dat|chara)$/i.test(f.name)) throw Error(t.bad);
    if (/\.dat$/i.test(f.name)) return open({ dat:[...new Uint8Array(await f.arrayBuffer())] });
    const text = await f.text();
    if (/\.chara$/i.test(f.name)) return open({ chara:text });
    if (!JSON.parse(text.replace(/^\uFEFF/, ''))?.customize) throw Error(t.bad);
    return open({ appearance:text });
  });
  button(toolbar, t.fresh, () => run(() => open({})));
  button(toolbar, t.load, () => file.click());
  button(toolbar, t.reset, () => run(() => apply(null)));
  const ready = run(() => open({appearance:savedAppearance()}));
  ready.then(async () => {
    if (disposed || previewPanel.hidden) return;
    const atlas = await request({ op: 'studio-atlas' });
    if (disposed) return;
    const art = buildSceneArt(t, atlas, id => {
      if (sceneSelect.value === String(id)) return;
      sceneSelect.value = String(id);
      sceneSelect.onchange();
    }, () => {
      lighting.value = lighting.value === '1' ? '0' : '1';
      lighting.onchange();
    });
    if (!art) return;
    art.update(Number(sceneSelect.value), lighting.value === '1');
    sceneOptions.prepend(art.element);
    sceneArt = art;
    sceneOptions.classList.add('has-scene-art');
  }).catch(() => { /* Keep the native selects if the atlas or canvas is unavailable. */ });
  return {
    ready,
    refreshSources,
    setVisible(show) {
      visible = show;
      preview.setVisible(show && !previewPanel.hidden);
    },
    dispose() {
      disposed = true;
      dialog?.classList.remove('xc-panels-hidden');
      compact.removeEventListener('change', resizeEditor);
      preview.dispose();
    },
  };
}
