# Version navigateur (WASM + WebGPU)

Mesuré le 03/12/2026, Chromium du panneau intégré de l'outil (WebGPU, NVIDIA Ampere, DX12 via Dawn).

## Construire et lancer

```powershell
tools\build-web.ps1 -Manifests      # cargo build wasm-release (target-web\), wasm-bindgen -> web\pkg\, manifest.json des packs
python tools\serve-web.py 8765      # racine = le dépôt ; .wasm(.gz) servi en application/wasm, cache, gzip, /__stats ; --legacy = ancien comportement
```

Ouvrir `http://127.0.0.1:8765/web/` : l'accueil. « Start » recharge la page avec les options en paramètres d'URL
(`?pack=..%2Fpacks%2Ftea&phase=1&start=pull&strat=lpdu&...`) ; sans paramètre `phase`/`mech`, c'est l'accueil.
`-Profile dev` construit en dev (plus gros, plus rapide à compiler). Prérequis : cible `wasm32-unknown-unknown`,
`wasm-bindgen` CLI 0.2.130 (= `Cargo.lock`). Trunk n'est pas utilisé ni installé. Rien n'a été installé pour cette tâche.
Exécutable Linux x86_64 (compilation croisée, Zig 0.17.1 + cargo-zigbuild 0.24.1, sans extension optionnelle, ni son ni manette ; X11 et Wayland chargés à l'exécution ; glibc ≥ 2.31) :
`cargo zigbuild --release -p xivsim-app --target x86_64-unknown-linux-gnu.2.31 --target-dir target-linux`, puis copier `target-linux\x86_64-unknown-linux-gnu\release\xivsim` vers `dist\release\xivsim`. Jamais exécuté.
`web/index.html` affiche un message si `navigator.gpu` ou l'adaptateur manque (build WebGPU seul, pas de WebGL2).
`.gitignore` : `/target-*/`, `web/pkg/`, `packs/*/manifest.json`, `packs/*/game/**` (sauf `index.toml`).

## Ce qui marche (vérifié)

- `cargo check -p xivsim-app --target wasm32-unknown-unknown` : 0 erreur (le travail de `cfg` existait déjà).
- Build `wasm-release` complet : 5 min 41 s à froid. `xivsim_bg.wasm` : 48 481 143 o (15 952 891 o en gzip -9).
- Accueil dans le navigateur : carte TEA (4 phases, 28 mécaniques, strats LPDU...), paramètres, hôte/rejoindre
  (affichés). Capture `captures/web/home.jpg`.
- Start -> combat : pack téléchargé en HTTP (`packs/tea` puis `packs/common`), sessions solo, groupe de 8 bots, HUD,
  chronologie, arène, boss. Capture `captures/web/fight.jpg` (premières secondes ; modèles encore en chargement, capsules
  à l'écran). Le pack est lu par `xivsim_pack::remote` (manifest.json puis fichiers) et les fichiers du jeu par une source
  HTTP asynchrone dans `game/load.rs` ; les 404 de la console sont les essais de la couche `packs/tea/game` avant
  `packs/common/game` (attendus).

## Ce qui manque pour jouer dans le navigateur

| Point | Fichier | Raison |
|---|---|---|
| Hôte/rejoindre (multi) | `crates/session/src/ws_web.rs`, `game/net.rs` | fait : `web_sys::WebSocket`, `?join=CODE&nick=&server=`, Ctrl+V ; voir `multiplayer.md` et `cloudflare.md` (hébergement) |
| Relance entre accueil et combat | `ui/home.rs` | native : nouveau processus ; web : navigation de la page (recharge tout le wasm et le pack) |
| Captures, `--shot` | `game/mod.rs`, `main.rs` | `save_to_disk` natif ; web : ligne console `XIVSIM_SHOT`, capture par le testeur |
| Fichiers locaux (journal, `session-code-file`, `--input-script`, presse-papier PowerShell) | `game/mod.rs`, `args.rs` | pas de système de fichiers ; Ctrl+V du code de session à brancher sur l'API Clipboard |
| Réglages | `ui/settings.rs` | `localStorage` seulement (déjà fait) ; pas de profil de joueur persistant (`players/`) |
| Pas de fichiers du jeu dans le dépôt | `packs/*/game` | non publiables ; la version hébergée devra servir des fichiers convertis, droits à régler |
| Démarrage | `web/index.html` | 48 Mo de wasm (16 Mo gzip) et plusieurs milliers de requêtes de fichiers du jeu au lancement ; pas de zip, pas de cache (Cache API / IndexedDB) |
| Extension optionnelle | feature de compilation | hors build diffusé ; non testée en wasm |

## Chargement (mesuré le 03/12/2026, serveur local, Chromium du panneau, TEA phase 1 « pull », spectateur, 8 bots)

| | Avant | Après |
|---|---|---|
| Requêtes (premier chargement du combat) | 3 146 | 1 299 |
| dont 404 | 769 | 0 (1 : `favicon.ico`) |
| Octets transférés | 259 Mo (wasm 48,6 Mo brut) | 128 Mo (wasm 16 Mo gzip, glb/avfx/... gzip) |
| Deuxième visite (Cache API) | mêmes 3 146 requêtes | 124 requêtes, 16 Mo (le wasm : pas d'URL hachée) |
| Accueil, wasm | 48,6 Mo | 45,4 Mo brut / 16,0 Mo gzip (`.wasm.gz` précompressé) |
| Combat affiché (arène + modèles), localhost | environ 18 s (wasm déjà en cache navigateur) | 19 à 22 s à froid, 20 à 23 s à chaud : le temps est du décodage (modèles des 8 joueurs, PNG), pas du réseau |

Ce qui a été fait :
- `tools/game-files.py` (appelé par `build-web.ps1 -Manifests`) écrit `packs/<couche>/game/files.json` (chemins + version) pour `game/**` et `players/**` ;
  `web/index.html` enveloppe `fetch` : un fichier absent de la liste répond 404 sans requête (fin des essais `packs/tea` avant `packs/common`),
  et les fichiers reçus vont dans la Cache API (nom = couche + version de la liste ; l'ancienne version est supprimée). Pas de Cache API hors
  contexte sécurisé (page en http sur une IP du réseau local) : alors seulement le cache HTTP du serveur.
- Préchargement par phase (`game/fx/mod.rs::web_scope`, web seulement) : les effets et timelines des actions que les scripts de la phase ne
  nomment pas (ni par `ids::` ni par numéro) ne sont plus téléchargés d'avance ; ils restent chargés au premier usage. Natif et `--full-pull` inchangés.
- `serve-web.py` : HTTP/1.1 keep-alive, `Cache-Control` (jeux/joueurs 1 h `immutable`, le reste `no-cache` + 304), gzip (sidecar `.gz`, ou à la volée
  pour texte et binaires du jeu), `X-Raw-Length`, `/__stats` et `/__stats/reset` (compteurs de requêtes, 404, octets).
- Profil `wasm-release` : `lto = "fat"`, `panic = "abort"`, `strip = "symbols"` : 48,6 -> 45,4 Mo brut, gzip inchangé (16 Mo). `wasm-opt` (binaryen) n'est
  PAS installé : `build-web.ps1` l'utilise s'il est dans le PATH (sinon avertissement). Rien installé.
- Écran de chargement : page (`#boot`, progression du wasm en Mo ; textes fr/en dans `index.html`) puis le jeu (`ui/fight/loading.rs`, kit + `theme`,
  clés `ui-loading-*`, barre = fichiers lus / demandés, disparaît quand effets, modèles et arène sont prêts ; web seulement).
- Rapport de pixels : `?maxdpr=N` ou `localStorage xivsim.maxdpr` réduit la résolution de rendu (canvas à 1/k, étiré en CSS ; vérifié : 1,5 -> 1
  donne un canvas de 775 x 1244 au lieu de 1163 x 1866). Désactivé par défaut : un clic sur le canvas réduit n'a pas atteint le contrôle visé
  dans l'unique essai fait (correspondance du pointeur non établie).

Reste à faire :
- Poids : les exports des 8 joueurs (`players/**`, 342 PNG = 90 Mo et 8 glb = 36 Mo) font les trois quarts des octets restants ; réduire/mutualiser les
  textures (ou ne charger qu'une race par rôle) ; `wasm-opt -Oz` ; brotli (`.wasm.br`) ; URL du wasm hachée avec cache long.
- Archives : faites en un fichier `.xpk` lu par plages HTTP (`?pack=<url>`), 738 requêtes au lieu de 1 342 : voir `pack-format.md` ; avec HTTP/2 hébergé l'effet est moindre, et la liste par phase reste à enregistrer.
- Vérifier le pointeur avec `?maxdpr` (puis le mettre à 2 par défaut), tester sur un vrai téléphone, mesurer sur un réseau mobile réel (tous les temps ci-dessus sont en loopback).
- Les captures de vérification n'ont pas été enregistrées dans `captures/web/` (le panneau ne les écrit pas sur disque).

## Archives `.xpk` en ligne : nouvel essai, cache persistant (06/12/2026)

- **Nouvel essai** (`crates/app/src/game/webio.rs`) : les trois `fetch` du navigateur (plages de l'archive, fichiers du jeu, couches du pack) passent par une seule
  fonction qui redemande après une erreur réseau, un 429 ou un 5xx (5 essais, attente 0,5 / 1 / 2 / 4 s, `Retry-After` suivi jusqu'à 61 s ; ligne console
  `XIVSIM_FETCH_RETRY`). Causes visées : le Worker répond 503 `warming` (`Retry-After: 1`) sur un isolat froid, et 429 au-delà de `RATE_FILES_PER_MIN`
  (300 par défaut dans le code, 6000 dans `wrangler.toml`, chaque plage de l'archive compte) ; laquelle des deux a touché le site hébergé n'est pas constaté.
  Une telle réponse donnait une lecture en échec, donc une texture de repli blanche pour toute la session. Un échec définitif reste une texture de repli (non remplacée ensuite).
- **Cache persistant** (`web/index.html`, `xpkRange`) : les plages d'un `.xpk` vont dans la Cache API, cache `xivsim-xpk-<archive>-<sha256>` (le SHA-256 vient de
  `/api/site`) ; une autre version supprime l'ancien cache ; stockage refusé ou plein : réseau seul. Sans SHA-256 (serveur local) : pas de cache. Les plages de queue
  (`bytes=-n`) vont toujours au réseau. Sur l'hébergé, les plages partent directement vers l'URL signée (`/api/xpk-url/`, renouvelée avant expiration) au lieu d'une
  redirection du Worker par plage. Mesuré (Edge, serveur local, `.xpk` TEA, `/api/site` simulé) : 324 plages au premier chargement, 8 au second.
- **Wasm** : le Worker répond 304 à `If-None-Match` avec le SHA-256 du manifeste (aucune lecture R2).
- Décodage zstd : `ruzstd` (même crate natif et web), fenêtre lue jusqu'à 100 Mo ; `crates/pack/tests/xpk_read_all.rs` relit toutes les entrées d'une archive
  (`XPK_READ_ALL=<fichier>`) : `dsr.xpk` (niveau 19, fenêtre 2^23) 5 047 entrées, `tea.xpk` (2^22) 4 423 entrées, aucune refusée.

## Chargement sans tâche longue : décodage par tranches (09/12/2026)

Problème : le wasm est monothread, une tâche `async` qui décode (PNG, zstd, mips, TEX, MDL) garde le fil jusqu'à son prochain `await` réel, et
`wasm_bindgen_futures` réveille les futures par micro-tâches : plusieurs lectures réveillées par une même plage d'archive s'enchaînent dans UNE tâche
(mesuré : 23-25 tâches > 100 ms, 6,3-6,7 s cumulées, la plus longue 0,6-0,65 s). Voir `captures/perf-web/rapport.md` pour les chiffres avant / après.

Approche retenue : (a) tranches bornées avec reprise, pas de Web Worker. Un worker demanderait un second module wasm (ou le même, 45 Mo, instancié une
seconde fois avec sa mémoire), un nouveau fichier JS et des copies d'octets dans les deux sens ; (a) garde un seul code Rust pour le natif et le web,
sans changer la chaîne de build ni les en-têtes (pas de `SharedArrayBuffer`, pas de threads wasm). Le natif ne tranche rien (le crochet n'est pas posé).

Mécanisme :
- `xivsim_render::model::load::YIELD` (crochet posé par `game/mod.rs`, web seulement) rend le fil à la boucle d'événements (`webio::sleep_ms(0)`) ;
  `Slicer` (même fichier) : `tick().await` rend le fil quand la tranche en cours a duré 8 ms ; sans crochet il ne fait rien.
- PNG des joueurs : `meddle::decode_png_sliced` décode par rangées (un tick toutes les 16 rangées), `CpuTexture::with_box_mips_sliced` fait les mips par
  paquets de rangées. Mêmes texels que `decode_png` / `with_box_mips` (tests `sliced_png_decode_matches_the_whole_one`, `box_mips_keep_their_texels`).
  `with_box_mips` lui-même est ~2x plus rapide (indices directs, sans `min` par canal), natif compris.
  Les PNG interlacés et le natif passent par l'ancien chemin. Le tampon du niveau 0 est réservé pour toute la chaîne de mips (un recopiage de moins dans `into_image`).
- Archive `.xpk` distante : `RemoteArchive::decode` décode le zstd par blocs de 384 Kio ; une « dette » en octets décodés (`debt`) rend le fil dès qu'elle atteint
  un bloc, donc dix petites entrées réveillées ensemble comptent comme une grande (`RangeFetch::slices()`, vrai seulement pour `WebRange`). Taille et CRC-32 sont les mêmes
  (`xpk::check_entry`).
- Modèles de monstres et arène (`monster.rs`, `bg/cpu.rs`) : un tick par texture / modèle / matériau.
- Une seule réception de modèle par frame (`receive_models`, web) ; effets : 3 arrivées par frame (`Loader::drain_some`), envois de textures d'effets au GPU par
  paquets d'environ 6 Mio (`FrameWorld::take_uploads_within`, la texture qui attend est blanche comme avant son envoi).

Essayé et écarté : `RenderAssetBytesPerFrame` de Bevy (plafond d'octets de textures / maillages envoyés au GPU par frame, 8 Mio). Il faisait tomber les tâches > 100 ms de
11-13 à 7, mais l'arène, le boss et les joueurs restaient invisibles après le chargement (captures `web-after`, première version) : le plafond ne se relâche pas dans notre rendu.
À reprendre en comprenant d'abord pourquoi (reset en `RenderSystems::Cleanup` ?).

Reste long (mesuré, P1 et P4) : le démarrage du wasm (~0,24 s) et la première frame de Bevy (~0,6 s, avant l'écran de chargement du jeu, la page affiche encore sa barre) ;
le démarrage de la session (scripts compilés, ~0,43 s) ; le frame où l'arène est montrée (0,33-0,45 s) ; la compilation de shaders WGSL (`wesl`, ~0,12-0,15 s) ; la création des
groupes de liaison des matériaux Bevy (`prepare_erased_assets`, 0,13-0,17 s par frame de modèle). Ce sont des étapes du moteur : les couper demande de répartir `to_assets`
(textures, matériaux, maillages) sur plusieurs frames, ou de mettre la main dans Bevy.
Coût : le pic mémoire wasm monte de ~480-560 Mio à ~650-750 Mio (plus de modèles en vol à la fois, la mémoire wasm ne rétrécit pas) : à surveiller sur téléphone (`gate::limit()` à 4 modèles à la fois est le réglage).

## Pour le téléphone

### Tactile (fait le 03/12/2026, vérifié dans le panneau intégré en 812x375 et 375x812, un doigt simulé par événements `pointer` de type `touch`)

- `ui/kit/touch.rs` (natif et web, aucune dépendance au clavier) : un doigt hors joystick = bouton gauche de la souris (toucher =
  clic sur les contrôles / cibler, glisser = tourner la caméra) ; deux doigts = pincer (distance -> molette, zoom) ; un doigt
  qui commence dans la zone du joystick pilote `TouchAxes` (`game/control.rs`), lu comme ZQSD : mêmes commandes `Move` / `Face`
  / `Jump`, direction arrondie à 15 degrés. Sur l'accueil (`drag_scroll`) un glisser fait défiler la page, sans clic.
  Le mode tactile s'allume au premier toucher, avec `?touch=1` / `--touch`, ou si le navigateur annonce un pointeur grossier ;
  la barre des touches est alors masquée.
- `ui/fight/touch.rs` : joystick (siège pris seulement), bouton Saut, bouton Menu (= Échap, ouvre la pause) ; les emplacements
  de la barre d'actions (58 px) se touchent déjà. Jetons `stick_*`, `knob_*`, `touch_min` (44), `stick_radius` dans `theme.rs` ;
  textes `ui-touch-*` (en/fr).
- Mise en page étroite (`Compact` : fenêtre logique < 900 de large ou < 520 de haut, `kit/touch.rs`) : échelle de référence
  680x340 (paysage) / 340x680 (portrait), le réglage d'échelle existant la réduit toujours (100 % = 1 unité par pixel CSS).
  Le HUD garde infos, cible, barre d'actions, plaques ; groupe, inimitié, cible focalisée, chronologie et bande sont retirés
  (`fight/touch.rs::compact_layout`). Accueil : marges réduites, cartes bornées à la fenêtre, sélecteurs sous leur libellé,
  contrôles d'au moins 44 px de haut (`touch_targets`).
- Navigateur : `web/index.html` bloque défilement et zoom (`touch-action: none`, viewport sans zoom). Le build web garde le
  vrai rapport de pixels de l'écran (`ui::resolution`) : 1 unité d'interface = 1 pixel CSS ; natif inchangé (facteur forcé à 1).
- Reste à faire : prendre un siège au toucher en spectateur (aucune liste du groupe en mode étroit : `?seat=` ou l'accueil) ;
  groupe / cible focalisée / chronologie en mode étroit ; joystick flottant ; test sur un vrai téléphone (les doigts de la vérification sont
  simulés par des événements `pointer`) ; plafonner le rapport de pixels (un écran à 3 dessine 9 fois
  plus de pixels) ; clavier virtuel pour les champs de texte de l'accueil (pseudo, code) ; chargement initial : voir « Chargement ».

### Autres points

- Mémoire : 48 Mo de wasm plus textures et modèles décodés ; les navigateurs mobiles plafonnent autour de 1 à 2 Go (iOS moins).
  Charger à la demande par phase, réduire les textures, `wasm-opt -Oz` (non essayé).
- WebGPU : Android Chrome récent oui ; iOS Safari seulement depuis iOS 26 ; pas de repli WebGL2.

## Bind groups gardés d'une image à l'autre (09/12/2026)

`crates/render/src/gpu.rs` : le bind group de vue des effets et les bind groups « post » (encode, adapt, tonemap : 3 par image) étaient
recréés à chaque image ; ils sont gardés tant que les buffers et la copie de profondeur qu'ils lient ne changent pas (`GroupsKey`, cache
`post_groups` par vue source). Mesuré (compteur d'appels WebGPU injecté dans la page, TEA P1, 8 bots, 1904 x 929) : `createBindGroup`
32 -> 28 par image ; dessin identique par construction (mêmes ressources liées).
Temps (build `wasm-release` sans strip ni wasm-opt, 3 runs de 30 s chacun, durée du callback `requestAnimationFrame`, moyenne) :
avant 17,2 / 16,4 / 19,8 ms, après 17,2 / 16,9 / 20,3 ms ; médiane d'intervalle d'image 18,2 ms des deux côtés (multiples de 6,07 ms).
Gain sous le bruit de mesure (~0,3 ms attendu sur ~17). Natif (`bench.ps1`, P1 1920x1080, debug, 3 passes) : p50 16,6 ms des deux côtés, pas de régression.
Essayé et écarté : `PbrPlugin { use_gpu_instance_buffer_builder: false }` sur le web (instances construites côté CPU) : 7 `createBindGroup` et ~200 dessins en moins par image
mais callback ~52 ms au lieu de ~17 ms (3x plus lent).
Les gros bind groups restent ceux de Bevy (`prepare_mesh_bind_groups`, 4 slabs x 3 groupes, `prepare_preprocess_bind_groups`) : les garder demande de copier `bevy_pbr` dans le dépôt (`[patch.crates-io]`).

## Dessins de l'interface (09/12/2026)

Constat (TEA P1, 8 bots, 1904 x 929, thème strike, comptes d'appels WebGPU de la passe « ui ») : 204 `drawIndexed`, 119 `setPipeline`, 307 `setBindGroup` par image.
Cause : Bevy UI dessine ses éléments dans l'ordre de l'arbre de nœuds et ne fusionne deux voisins que s'ils ont le même pipeline ET la même texture. Un HUD alterne en permanence
plaque (matériau `PlateMaterial`, 1 dessin par série du même matériau) / texte (une texture d'atlas de polices par couple police-taille : une dizaine, alternées) / fond uni / dégradé
(1 dessin chacun, pipeline à part) / icône (1 texture par métier). Décompte sur le dessin natif de la même scène (`XIVSIM_UI_DRAWS`, 201 dessins) : 62 changements vers un autre
pipeline (plaques, dégradés, ombre), 53 retours au pipeline standard après un autre, 71 changements d'atlas de texte (glyphes -> glyphes), 15 changements texte <-> image (icônes de plaques
de nom : 8 textures). Par élément : cadre bas (frise) 62, groupe 43, inimitié 32, aide 21, plaques de nom 18, timeline 16, infos 8. Thème ffxiv : 367 dessins, dont ~240 changements de texture
d'image (chaque morceau d'interface du jeu est une texture à part : pas d'atlas) et 80 changements de pipeline.
Pas de nœud par glyphe (un texte = un dessin par atlas) ; les nœuds cachés ne sont pas extraits par Bevy ; restent quelques dégradés de taille 0 x 0 (barres vides) encore dessinés, 4 à 6 par image.

Correction (`crates/app/src/ui/kit/uibatch.rs`, natif et web, tous les thèmes, aucune modification du HUD) : un système du monde de rendu réordonne la phase triée de la passe UI. Deux éléments
qui n'ont aucun pixel en commun peuvent être dessinés dans l'ordre inverse sans changer l'image ; le système calcule la boîte (conservative, +1 px) de chaque élément (rectangle, bordure, suite
de glyphes, plaque, ombre, nine-slice, dégradé : les dégradés sont mesurés dans le monde principal, `bevy_ui_render` garde sa liste privée), le graphe « doit rester derrière » (grille de 64 px),
puis un ordre topologique glouton : après un élément, le premier prêt que le lot en cours accepte (mêmes règles que `prepare_uinodes` : texture, matériau), sinon le premier prêt dans l'ordre de l'arbre.
Désactivation pour comparer : `XIVSIM_UI_REORDER=0` (natif), `?uireorder=0` (web). Mesure : `XIVSIM_UI_DRAWS=<images>` ou `dump` (natif, `kit/uidraws.rs`) imprime dessins, changements de pipeline, causes de rupture et le détail.
Tests : `uibatch::tests` (aucune paire qui se recouvre n'est permutée, 20 x 300 boîtes aléatoires dont des « partout »).

Mesuré (headless, Chromium WebGPU, même build wasm, `?uireorder=0` pour l'avant, 3 runs de 30 s chacun, médiane d'intervalle d'image et p95 sur les trois) :

| | avant | après |
|---|---|---|
| dessins de la passe UI par image | 204 | 64 |
| `setPipeline` de la passe UI | 119 | 30 |
| `setBindGroup` de la passe UI | 307 | 78 |
| dessins / `setPipeline` de toute l'image | 558 / 189 | 398-418 / 92-100 |
| intervalle d'image médian | 18,2 ms | 18,2 ms |
| durée du callback `requestAnimationFrame` (moyenne des 3 runs) | 18,0 ms | 18,2 ms (bruit : +-2 ms entre runs) |

Thème ffxiv (natif seulement, pas de fichiers du jeu dans le web) : 367 -> 263 dessins, 106 -> 75 changements de pipeline ; le reste est une texture par morceau d'interface du jeu (atlas à faire : `kit/gfx.rs`).
Natif (`tools\bench.ps1`, P1 1920x1080, debug, `--background`, 3 passes par cas, `XIVSIM_UI_REORDER=0` contre 1) : p50 16,4-16,9 ms des deux côtés (vsync), p95 17,7-24,1 ms avant, 17,7-19,3 ms après : pas de régression ; le réordonnancement coûte ~0,3 ms en moyenne (natif debug optimisé, ~440 éléments).
Gain de temps d'image : non mesurable sur le web (le CPU est pris par le rendu 3D : 418 dessins hors UI restent) ; les appels par image tombent de 558 à ~400.
Apparence : captures natives au même état (`--cam-pitch -89`, `--shot 18`, interface seule visible, sim à temps de phase fixe) avec et sans réordonnancement : 0 pixel de différence (strike P1, ffxiv P1) ; strike P2 : ~1300 pixels,
tous dans la scène 3D animée et les chiffres de minuterie (mêmes écarts que deux runs sans réordonnancement entre eux).
Reste : atlas d'icônes (8 textures de plaques de nom, ~7 dessins) et des textures du thème ffxiv ; fusionner les dégradés (17 dessins, 1 par barre) demande un pipeline à nous.
