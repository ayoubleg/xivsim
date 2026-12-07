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
