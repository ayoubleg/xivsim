# Format `.xpk` : un pack de combat en un fichier

Un pack est un dossier (`packs/common` + `packs/tea`, en couches, 03 §2). Pour le distribuer : **1 exécutable + 1 `.xpk` par combat**.
Le `.xpk` contient le dossier du combat ET le dossier `common` dont il dépend ; il se lit sans rien extraire.
Code : `crates/pack/src/xpk.rs` (lecture, commun natif / wasm), `xpk_build.rs` (écriture, natif), `xpk_remote.rs` (lecture HTTP `Range`).

**Ce n'est pas une protection.** C'est un ZIP : 7-Zip l'ouvre, `xivsim-cli pack info` aussi, n'importe qui peut en extraire les fichiers.
Le seul effet voulu est de n'avoir qu'un fichier à copier et à servir.

## 1. Conteneur

ZIP standard (APPNOTE 6.3) : un en-tête local + données par fichier, puis le répertoire central, puis la fin de répertoire (EOCD).

- Une entrée par fichier, chemin UTF-8 en `/`, sans extra dans l'en-tête local (les données suivent le nom : `offset + 30 + len(nom)`),
  ce qui donne la plage d'une entrée sans la lire d'abord.
- Compression **par entrée** : zstd (méthode ZIP **93**, version requise 63) ou « stored » (méthode 0) quand zstd ne gagne pas au moins
  3 % (et pour moins de 64 octets). Chaque entrée a son CRC-32, vérifié à chaque lecture.
- ZIP64 : écrit si plus de 65 534 entrées ou si un offset / le répertoire dépasse 4 Go (le lecteur suit le localisateur ZIP64 et
  l'extra `0x0001` d'une entrée). Une entrée de 4 Go ou plus n'est pas acceptée.
- Archive **déterministe** : dates fixes (1980-01-01), ordre fixe, pas d'extra : deux builds du même dossier donnent les mêmes octets.
- Lecteur : décodeur zstd pur Rust (`ruzstd`, déjà dans l'arbre via Bevy), compile en wasm. Écriture : `zstd` (C), natif seulement,
  niveaux 1 à 19 (12 par défaut ; le décodeur accepte des fenêtres jusqu'à 100 Mo, le niveau 19 en utilise 8).

## 2. Contenu

Préfixes : `fight/` (couche du combat) et `common/` (sa base, déclarée par `[pack].base`). Un pack sans base n'a que `fight/`.

| Entrée | Rôle |
|---|---|
| `xpk.toml` | première entrée, « stored » ; décrit l'archive (§4) |
| `fight/pack.toml`, `fight/...` | fichiers logiques du combat (tables, scripts, strats, locales, tests) |
| `common/...` | idem pour `common` |
| `fight/game/**`, `common/game/**` | fichiers bruts du jeu (privé seulement, sauf les index `game/index.toml` et `game/ui_index.toml`) |
| `fight/game/files.toml`, `common/game/files.toml` | public seulement : liste des fichiers du jeu à extraire (chemin, taille, SHA-256), lue par `xivsim-extract` qui les pose à côté du pack dans `extracted/` (`docs/tech/extract.md`) |
| `fight/players/**`, `common/players/**` | exports de personnages (Meddle) : privé seulement : une archive `--public` n'a ni `game/` (hors index et `files.toml`) ni `players/`, dans aucune couche ; rien ne les liste, l'utilisateur copie les siens dans `extracted/` (`docs/tech/extract.md`), sinon le sim montre des gélules de couleur |

| `xpk-alias.toml` | format 2, deuxième entrée, seulement s'il y a des alias : table `[alias]`, `"chemin" = "chemin de l'entrée stockée"` (§2.1) |

### 2.1 Fichiers identiques stockés une fois (format 2)

Au build, tous les fichiers à ranger (logique, `game/`, `players/`, des deux couches, sans exception) sont hachés (SHA-256) : le premier chemin
dans l'ordre des entrées garde ses octets, chaque autre chemin au contenu identique devient un **alias** de lui, listé dans `xpk-alias.toml`
(un ZIP ordinaire : 7-Zip voit l'entrée stockée une fois, les chemins en alias n'y figurent pas ; `xpk-alias.toml` est lisible comme du texte).
L'alias est résolu **à un seul endroit**, `xpk::Directory` : `get` / `index_of` répondent à un alias par l'entrée réelle, `names()` liste tous les
chemins virtuels (entrées + alias), `entries` ne contient que les entrées stockées. Tous les lecteurs passent par là : `Archive::read`,
`XpkLayer::list/read`, `read_file` (racines virtuelles `#xpk/fight`, `#xpk/common`) et, dans le navigateur, `RemoteArchive` (`read`, `prefetch`, `has`,
`download_layers` : un fichier logique en alias est servi sous chacun de ses chemins). Pour les plages web, l'entrée `xpk-alias.toml` suit `xpk.toml` :
la même requête ramène les deux (3 requêtes à l'ouverture, comme avant). Un alias lit les octets de l'entrée stockée, qui peut être dans un autre
dossier ou une autre couche : la lecture anticipée d'un dossier ne le ramène pas toujours. Archive de format 1 (sans `xpk-alias.toml`) : lue
telle quelle. Les fichiers sur disque ne changent pas ; `content_hash` compte les alias comme des fichiers (il ne dépend pas de ce qui a été
dédoublonné) ; `pack build` affiche le gain pour `players/`, `game/` et le reste.

**Géométrie des joueurs.** Un export Meddle est écrit deux fois (`<Nom>.glb`, et `<Nom>.gltf` + `<Nom>.bin`). Le sim ne lit que le `.glb`
(`render/src/model/meddle.rs::load`, natif et web, un seul chemin) ; `.gltf` + `.bin` n'est lu que par `xivformats::meddle::load_dir` (outil de
test sur dossier). `pack build` n'archive donc pas `players/**/<Nom>.gltf` ni le `<Nom>.bin` voisin quand `<Nom>.glb` existe (ils restent sur le disque).

Le chargeur monte les deux couches avec `pack::mount` comme deux dossiers : **le fichier du combat l'emporte sur celui de `common`, et
les tables TOML listées en 03 §2.2 sont fusionnées clé par clé**. Il n'y a pas de règle propre à l'archive.
Ne sont pas archivés : `manifest.json` et `game/files.json` (artefacts du build web par dossier).

### Ordre des entrées

Pour que le navigateur lise des plages contiguës : `xpk.toml`, puis les fichiers logiques (combat, puis `common`), puis les fichiers
`game/` (combat, puis `common`), puis `players/` ; dans chaque groupe, trié par chemin, donc un dossier = une suite d'octets contiguë
(`phases/p1/...`, `strats/lpdu/...`). L'index `game/index.toml` ne dit pas quelle phase utilise quel fichier du jeu : les fichiers du jeu
sont groupés par dossier, pas par phase (un regroupement par phase demanderait de l'enregistrer dans l'index : non fait).
Tous les fichiers logiques (ce que `mount` lit) sont donc en tête : un seul aller-retour les ramène.

## 3. Commandes

```powershell
$x = "target-net\release\xivsim-cli.exe"
& $x pack build packs\tea -o dist\tea.xpk              # privé : tout (jeu et joueurs inclus). NE JAMAIS publier ni commiter
& $x pack build packs\tea -o dist\tea-public.xpk --public   # sans les fichiers bruts de game/ (listés dans game/files.toml et game/manifest.tsv) ni players/<rôle>/ (players/<rôle>.json reste)
& $x pack game-manifest packs\common packs\tea packs\dsr --game "<installation>"   # écrit game/manifest.tsv de chaque couche (--check : vérifie sans écrire)
& $x pack public packs\tea -o <dossier hors dépôt>     # la forme publique en dossiers (<dossier>\tea, <dossier>\common), rien n'est publié
& $x pack build packs\tea -o dist\tea.xpk --level 19   # plus petit, plus lent (--level 1..19, --threads N)
& $x pack info dist\tea.xpk                            # xpk.toml, nombre d'entrées, taille, vérifie content_hash
& $x check dist\tea.xpk ; & $x test dist\tea.xpk ; & $x run dist\tea.xpk --full-pull --strat lpdu
```

`pack build` monte d'abord le pack (un pack qui ne se monte pas n'est pas archivé). `dist/` et `*.xpk` sont dans `.gitignore`.
Toute commande qui prend un pack accepte un `.xpk` à la place du dossier (`check`, `test`, `run`, `list`, `choices`, `host`, `net-*`, ...) ;
`--base` est alors ignoré (la base est dans l'archive). Application : `xivsim --pack dist\tea.xpk --phase 1 ...`.

## 4. `xpk.toml`, hash et version

```toml
format = 2                    # 1 (sans alias) est encore lu
id = "tea"
version = "0.1.0"
base = "common"
public = false
logic_hash = "97cea29d..."    # SHA-256, voir ci-dessous
content_hash = "4ed1dc02..."  # SHA-256 de la liste des entrées
entries = 6657
```

- `id`, `version` : ceux de `pack.toml` du combat.
- `logic_hash` : **la même valeur que le pack-dossier équivalent**, c'est le `Pack::logic_hash` (03 §6 : `pack.toml` de chaque couche, puis
  `ids`, `choices`, `rules`, `hp`, `party`, `phases/**`, `strats/**` après fusion). Il est calculé au build en montant le dossier, et recalculé
  par chaque lecteur après montage de l'archive. Il sert aux journaux, aux instantanés du rechargement à chaud et au diagnostic
  (`pack info`) ; **la vérification de version du multijoueur ne l'utilise plus** (voir ci-dessous).
- **Version déclarée et compatibilité multijoueur.** À la connexion (et à chaque changement de combat) l'hôte compare, pour le pack du combat
  puis pour sa base `common`, l'id et la version déclarée (`[pack].version` de `pack.toml`) : `session::pack_run::pack_versions`. Rien
  d'autre côté pack : ni empreinte de contenu, ni manifeste, ni liste de fichiers. Le dossier, `<id>-public.xpk` et `<id>.xpk` d'une même
  version (même `pack.toml`) sont donc compatibles : un joueur sans les fichiers du jeu (placeholders) joue avec un hôte qui les a, et
  inversement. Le refus nomme le pack et les deux versions (« pack tea : l'hôte a la version 12, tu as la 11 »).
  **Règle : la version est incrémentée par nous à chaque mise à jour qui modifie le résultat de la simulation ou le décodage des
  messages (logique, scripts, stratégies, tables, ids ; aussi `common`). Elle est la même dans le pack privé et dans le public** (on ne
  publie jamais un public d'une autre version que le privé du même état). Sans incrément, deux copies de contenus différents se
  croient compatibles et se désynchronisent : l'incrément est la seule garde.
- `content_hash` : SHA-256 sur les fichiers virtuels (entrées sauf `xpk.toml` et `xpk-alias.toml`, plus les alias avec taille et CRC de leur cible) triés par nom : longueur du nom (u64 LE), nom, taille (u64 LE), CRC-32 (u32 LE).
  Il change au moindre octet de n'importe quel fichier, et se vérifie avec le seul répertoire (rien à décompresser) : `pack info`.
  Son rôle : savoir si deux archives sont identiques (par exemple après un retéléversement).
  `xpk.toml` est écrit avec une longueur fixe puis corrigé en place une fois le hash connu.

## 5. Lecture

### Native (`xpk.rs`)

`Archive::open` lit la fin du fichier (66 Ko), trouve l'EOCD (ZIP64 si besoin), lit le répertoire central une fois (index nom -> entrée),
puis `xpk.toml`. `Archive::read(nom)` : lecture positionnelle (`seek_read` / `read_at`, sans curseur partagé ni verrou : lectures concurrentes sûres),
décompression, vérification de la taille et du CRC. Rien n'est extrait sur disque. `XpkLayer` est un `PackSource` (une couche sous son préfixe) :
`mount_xpk(chemin)` = `mount(base, combat)`.

Les fichiers bruts (`game/`, `players/`) sont lus par l'application par chemin texte `<racine>/<chemin>`. Pour une archive la racine est
**virtuelle** : `dist/tea.xpk#xpk/fight`, `dist/tea.xpk#xpk/common` (`xpk::layer_roots(emplacement, base)` donne les racines d'un dossier ou d'une
archive), et `xpk::read_file(chemin)` remplace `std::fs::read` (même type d'erreur, `NotFound` pour une entrée absente). Les archives ouvertes sont
partagées par tout le processus (`open_cached`).

### Web (`xpk_remote.rs`, `app/src/game/load.rs::WebRange`)

URL : `?pack=<url du .xpk>` (relative à la page ou absolue).

1. `Range: bytes=-65536` : la fin du fichier (EOCD, ZIP64) et la taille totale (`Content-Range`).
2. le reste du répertoire central s'il dépasse la fin lue (une requête), puis l'entrée `xpk.toml` (une requête).
3. tous les fichiers logiques (`download_layers`) : ils sont contigus en tête d'archive, `plan_ranges` les regroupe (écart toléré 32 Ko, plage
   maximale 12 Mo) : une ou deux requêtes. Le pack se monte comme un dossier téléchargé (`remote::Downloaded`).
4. les fichiers du jeu et des joueurs, à la demande, par `WebFetch` / `PackReader` (chemins virtuels) : `RemoteArchive::read` met sa demande en file,
   attend un tour (`setTimeout(0)`), et le premier réveillé envoie les plages fusionnées de tout ce qui est en file, en parallèle ; les autres
   attendent ce résultat. Chaque plage est élargie jusqu'à 256 Ko avec les fichiers qui la suivent dans le même dossier (`widen_ranges`) : ils sont gardés
   en mémoire (64 Mo au plus) pour les lectures suivantes (textures d'un effet, fichiers d'un modèle).

Serveur sans `Range` (réponse 200 à une requête partielle) : le chargement échoue avec « the server does not support HTTP Range requests (it
answered with the whole file) ». Sur un autre site que la page, le serveur doit exposer `Content-Range` (`Access-Control-Expose-Headers`).
Le jeton du site hébergé (`localStorage xivsim.token`) est envoyé en `Authorization: Bearer` pour une URL contenant `/private/`.
Le chargement par manifestes de dossier (`?pack=../packs/tea`) est inchangé.

Serveurs : `tools/serve-web.py` sert `Range` (206, 416, `Accept-Ranges`) ; le Worker Cloudflare le transmet à R2 pour `/private/...`
(`cloudflare/src/index.js::privateFile` : `get(clé, { range: request.headers })`, `Content-Range`, `Accept-Ranges` ; test dans
`cloudflare/test/worker.test.mjs`). Une archive `--public` peut aussi être un fichier statique de la page (la plateforme sert `Range`).

## 6. Mesures

Machine de développement, Windows 11, `tea` + `common` (`packs/tea` 231 Mo, `packs/common` 502 Mo, 6 657 fichiers), build `release`.

| | privée (`dist/tea.xpk`) | `--public` |
|---|---|---|
| entrées | 6 657 (4 650 zstd, 2 007 stored) | 122 (121 zstd, 1 stored) |
| contenu | 718,0 Mio | 1,2 Mio |
| archive | 292,9 Mio (40,8 %) | 0,28 Mio (23,8 %) |
| durée (tous les coeurs, niveau 12) | 4,3 s | moins de 0,1 s |

Niveaux (privée) : 3 -> 303,8 Mio en 0,9 s ; 12 -> 292,9 Mio en 4,3 s ; 19 -> 282,8 Mio en 28 s. Le gros du poids (PNG des exports de joueurs, glb)
est déjà compressé : 2 007 entrées restent « stored ».

Équivalence (même journal, `dist/` hors dépôt) : `check` : même sortie (0 erreur, 21 avertissements), `test` : 42 tests, 0 échec, même sortie,
`run --full-pull --strat lpdu` : mêmes événements de journal (seule la ligne d'en-tête diffère : elle recopie la ligne de commande) et même
sortie texte (`clean`, 365,90 s de phase, 62 661 ticks). Durée : `check` 1 min 35 contre 1 min 45 pour le dossier ; `run` 12,5 s contre 13,2 s.

**Application native depuis un dossier vide** (contenant seulement `xivsim.exe`, 94 Mo, et `tea.xpk`) : `xivsim.exe --pack tea.xpk --phase 1 --start pull
--seat spectate --shot 12:...` démarre, monte le pack, joue la phase 1 avec les 8 bots (capture `captures/xpk/native_p1.png`). Temps réel écoulé à la capture
(phase à 12 s) : 13,9 s et 13,9 s sur l'archive, 13,9 s et 14,5 s sur le dossier (une première mesure du dossier a donné 16,9 s, bruit) : pas de
différence mesurable. Rien d'autre n'est lu à côté de l'exe pour jouer : polices (15 `.ttf` en `include_bytes!`), textes de l'application
(`locales/*.ftl` en `include_str!`) et shaders (`load_internal_asset!` / `load_embedded_asset!`) sont compilés dedans. Reste lu sur disque : (a) hors de
l'archive, par `crates/app/src/ui/` (non touché ici, voir §7) : `ui/icons.rs` (icônes de statuts, marqueurs, actions : `<dossier>/game/...`) et
`ui/kit/gfx.rs` (art d'interface du jeu `common/game/ui_index.toml`, polices bitmap) ; sans dossier à côté, ces icônes manquent (9 avertissements
`XIVSIM_UI icon ... not found`, aucune erreur, le combat se joue) ; (b) le fichier de réglages `%APPDATA%\xivsim\ui.json` (écrit par l'application,
pas un fichier du programme, créé s'il manque) ; (c) options `--journal`, `--session-code-file`, `--input-script` (fichiers de l'utilisateur).

**Web** (Chromium du panneau intégré, serveur local `tools/serve-web.py` sur le port 8791, wasm `wasm-release` non optimisé par `wasm-opt`, servi sans gzip :
47 Mo ; TEA phase 1 « pull », spectateur, 8 bots ; compteurs de `/__stats` lus 55 s après la navigation, premier chargement, serveur remis à zéro avant) :

| | manifestes de dossier (`?pack=../../packs/tea`) | `.xpk` sans lecture anticipée | `.xpk` avec lecture anticipée (état livré) |
|---|---|---|---|
| requêtes | 1 342 (dont 2 x 404) | environ 1 250 (lu à 75 s) | **738** (708 `Range` en 206, 27 x 404 : icônes de l'interface) |
| octets, wasm compris | 159,2 Mo | 170,1 Mo (75 s) | 185,2 Mo |
| octets, wasm exclu | 112,3 Mo | 123,2 Mo | 138,1 Mo |

La phase 1 est jouée dans les deux modes (capture web de l'archive : chronomètre de phase en marche, arène et joueurs affichés). Lecture : l'archive
divise les requêtes par 1,8 mais transfère 23 % d'octets de plus que les manifestes dans ce banc : le serveur local compresse en gzip à la volée les
fichiers du jeu en mode dossier (`.tex`, `.avfx`, ...) ce qu'une plage d'archive ne reçoit pas, et la lecture anticipée (256 Ko au plus par requête, même dossier)
lit des fichiers qui ne serviront pas. Les 404 de l'archive viennent de `ui/` (chemins d'icônes cherchés dans un dossier). Au démarrage : 3 requêtes pour le
répertoire central (6 657 entrées) et `xpk.toml`, 1 à 2 pour les 122 fichiers logiques. Non mesuré : réseau réel, deuxième visite (pas de Cache API pour les plages :
`web/index.html` ne connaît que les dossiers) ; le code de la page n'est pas touché ici.

**Format 2 (5 décembre 2026, `packs/tea` et `packs/dsr` à jour, niveau 12, build debug)** : `dist/tea.xpk` 307,1 Mo -> 220,4 Mo ; `dist/dsr.xpk`
412,2 Mo -> 304,3 Mo (les anciennes archives dataient d'états plus anciens des packs ; le gain mesuré à contenu égal est celui ci-dessous) ;
`tea-public` 0,483 Mo et `dsr-public` 0,328 Mo (inchangées : rien de dupliqué dans la logique). Fichiers non stockés (octets bruts économisés avant
compression) : tea `players/` 1 966 fichiers, 72,3 Mio ; `game/` 621 fichiers, 18,7 Mio ; dsr `players/` 1 966, 72,3 Mio ; `game/` 892, 49,4 Mio.
Plus 16 `.gltf` / `.bin` de joueurs non archivés.

## 7. Limites

- Pas de signature, pas de chiffrement : une archive privée est lisible par quiconque la possède ; ne la publier nulle part.
- Une entrée de moins de 4 Go ; pas d'entrée chiffrée ; méthodes lues : stored et zstd.
- Un fichier `.xpk` modifié après coup n'est pas détecté par le lecteur (seulement par `pack info` : `content_hash`), mais chaque lecture vérifie le CRC.
- **À brancher côté interface** (`crates/app/src/ui/`, pas touché ici) : (1) `ui/home.rs::start_loading` liste les dossiers de `packs/` seulement : il doit
  appeler `game::load::discover_native(&pack_root())` (dossiers, puis `.xpk` de `packs/` et du dossier de l'exe ; un dossier de même id l'emporte) ;
  (2) `ui/icons.rs` (l. 167-185) et `ui/kit/gfx.rs` (l. 42-120) construisent leurs dossiers `<pack>/game` et `<racine>/common/game` eux-mêmes et lisent
  avec `std::fs::read` : ils doivent prendre `xivsim_pack::xpk::layer_roots(&pack, base)` et `xivsim_pack::xpk::read_file(..)` (même résultat pour un
  dossier) et, sur le web, `load::WebFetch` (qui lit déjà les chemins virtuels d'une archive).
- Le Cache API de la page (`web/index.html`) ne couvre pas les plages d'une archive : chaque visite relit les plages.

## 8. `lobby.toml` : la scène derrière l'accueil et le salon

Fichier optionnel à la racine de la couche du combat (`packs/<id>/lobby.toml`, comme `fx.toml`) : il dit quelle scène 3D l'accueil et le salon
(avant de rejoindre) montrent derrière leurs panneaux quand ce combat est choisi. Un pack sans ce fichier (DSR) n'a pas de scène : le fond
uni de l'accueil reste. Le fichier n'entre pas dans le hash logique (`logic_hash`), changer la scène ne change pas la version du pack. Les clés
inconnues sont refusées (erreur au lancement de la scène, journal `XIVSIM_LOBBY_SCENE`, fond uni).

```toml
[scene]
phase = "p3"                    # id de phase (ou numéro de phase du jeu)
mechanic = "temporal_stasis"    # une mécanique ... ou `start = "<clé>"` (la phase depuis ce point) ; ni l'un ni l'autre = premier point de départ
strat = "lpdu"                  # optionnel : la strat par défaut du pack
seed = 0                        # optionnel : graine du run (choix tirés au hasard)
at = 16.6                       # instant figé, en secondes de l'horloge de la phase (le `t` d'une entrée de timeline.toml)
cut = ["weather", "time_stop"]  # effets d'écran à couper (voir ci-dessous)

[camera]                        # même bloc que l'outil caméra (touche de copie) : monde du pack (x, hauteur, z)
pos = [100.0, 10.0, 126.0]
look_at = [100.0, 4.0, 97.0]
fov_deg = 56.0                  # FOV vertical, en degrés
```

**Ce que fait l'application** (`crates/app/src/game/backdrop.rs`, natif seulement). Elle monte le monde du combat derrière l'accueil : la même
session (hôte et client local, les 8 places tenues par des bots, donc les mêmes commandes qu'un joueur), les mêmes systèmes du décor, des modèles
et des effets, mais sans l'interface du combat (ni HUD, ni noms, ni waymarks, ni barre d'aide) et sans entrée du joueur. L'hôte est envoyé à
l'instant `at` (un seek) puis mis en pause : seule l'horloge des règles s'arrête. L'horloge d'affichage continue (décor, effets, animations des
modèles), la scène vit. La caméra est celle du bloc `[camera]`.

- `cut = ["weather"]` : le filtre de couleur d'un changement de météo n'est pas montré, la météo d'avant reste (TEA : le virage 71 -> 72 de la stase
  commence à 16,57 s, `phases/p3/boss.rhai` `stasis_cast`).
- `cut = ["time_stop"]` : l'arrêt du temps des règles (décor, effets et liens figés dans une fenêtre, `time_stop`) n'est pas appliqué.

La scène suit le combat choisi sur l'accueil (ou, sur le salon, le combat annoncé par la session, si cette machine a la bonne version du pack),
le réglage « Décor » (salle entière / arène seule) et la qualité graphique en direct, et un pack sans fichiers du jeu (gélules de remplacement).
Lancer un combat défait d'abord la scène : le combat repart d'un monde propre. Dans le navigateur la scène n'est pas montée : elle ferait
télécharger les fichiers du jeu sur l'accueil ; le site montre à la place une image fixe (ci-dessous).

**TEA** : instant 16,6 s de P3, `phases/p3/timeline.toml` entrée `stasis_freeze` (`t = 16.6`) : les 8 bots sont à leur place (`stasis_debuffs`, 7,4 s),
les deux liens de la stase existent (Restraining Order, House Arrest, jusqu'à `stasis_resolve` à 18,5 s), Brute Justice et Cruise Chaser sont là
(`stasis_cast`, 7,5 s) et Alexander Prime aussi (`p3_start`, 0,05 s).

**Images fixes pour le site.** `xivsim --lobby-shot <fichier.jpg> [--pack <dossier>] [--decor arena|full] [--size 1920x1080] [--cam-pose "x,y,z;x,y,z;fov"]`
rend cette scène sans aucune interface, écrit l'image (JPEG si l'extension est `.jpg`) quand tout est chargé, puis quitte. `tools/lobby-shots.ps1`
produit, pour chaque pack qui a un `lobby.toml`, les quatre images { pack complet, pack public (sans fichiers du jeu) } x { salle entière, arène
seule } dans `site/data/lobby/<pack>-<full|public>-<room|arena>.jpg` (dossier ignoré par git, comme `captures/` : ces images montrent les fichiers du jeu
pour les packs complets).

## 9. Packs audio (`kind = "audio"`)

Le son d'un combat est livré à part : un pack audio est **optionnel**, **privé**, posé par-dessus un pack de combat. Le pack de combat ne grossit
pas ; sans pack audio, il n'y a rien à charger, rien à signaler (silence). Étude et preuves : `docs/tech/audio.md`. Code : `crates/pack/src/audio.rs`.

- **Dossier** : `packs/<combat>-audio` (`packs/tea-audio`, `packs/dsr-audio`). Un pack audio n'a ni script, ni table, ni phase, ni `base`.
- **`pack.toml`** (`format = 1`) : `[pack] id = "<combat>-audio"`, `version`, `engine`, `kind = "audio"`, `for = "<combat>"` ; aucune clé de combat
  (`base`, `territory`, `level`, `default_strat`, `strats`, `[[phase]]`, `[aggro]`, `[[action]]`, `[actions]`, `[[option]]` : erreur P013).
- **`game/sound/**`, `game/music/**`, `game/bgcommon/sound/**`, `game/cut/**`, `game/sound/nc/**`...** : les `.scd` du jeu, octets exacts (aucune conversion), au chemin du jeu en
  minuscules (effets, musique de zone, ambiances du décor, pistes de la cinématique d'entrée). **Jamais suivis par git** : `.gitignore`
  (`/packs/*/game/**` sauf `game/index.toml`) ; seuls `pack.toml` et `game/index.toml` sont commités.
- **`game/index.toml`** (écrit par `collect audio`, ne pas éditer) : `format = 1`, `for`, puis
  `[[file]]` (`path`, `size`, `via` = `"tmb"` et / ou `"avfx"`), `[[tmb]]` (`path`) avec `[[tmb.c063]]` (`delay` = frame de l'entrée, `scd`,
  `raw_u32_28` brut), `[[avfx]]` (`path`) avec `[[avfx.emitter]]` (`index` = rang du chunk `Emit`, `scd`, `sound_no` = `SdNo` = index dans la table des
  sons du `.scd`, `lp_st_raw` / `lp_ed_raw` = `LpSt` / `LpEd` bruts : unité non prouvée). Un champ dont le sens n'est pas prouvé est écrit brut et
  nommé `raw` ; une `C063` ne porte pas de numéro de son. Le `via` d'un `[[file]]` prend aussi `"music"`, `"ambience"`, `"essb"`, `"cutscene"` (liste fermée `LANES`).
  Sections ajoutées (preuves : `docs/tech/audio.md` §7) :
  `[music]` (`territory`, `territory_bgm_raw`, `territory_situation_bgm`, `content_finder_condition`, `instance_content`, `instance_bgm`, `win_bgm`) avec `[[music.track]]` (`bgm`,
  `role` = instance / win / phase / maprange, `path`, `size`, `encoding` = `0x2002` / `0x2003`, `channels`, `frequency`, `stream_bytes`, `loop_start_byte`, `loop_end_byte` : octets du flux Ogg, début =
  début de page), `[[music.phase]]` (`phase` = id de phase du pack, `bgm` (0 = inconnue), `proof` = `replay` (lu dans les paquets de replays) / `table` (lu dans une table du jeu) / `secondary` (source nommée dans `source`, **non prouvée par les fichiers**) / `none`),
  `[[music.event]]` (changement de musique dans une phase : `phase`, `at` = `call` d'une entrée du `timeline.toml` de la phase dans le pack de combat, `after` = secondes depuis cette entrée (négatif permis),
  `bgm`, `silence` (la piste nulle du jeu : pas de `[[music.track]]`), `proof` (`replay` / `table` / `secondary`, jamais `none`), `source`),
  `[[music.maprange]]` (objets `MapRange` du décor : `bgm`, `bgm_enabled`, position, échelle, ...) ;
  `[ambience]` (`objects`) avec `[[ambience.object]]` (objet `Sound` du décor : `layer`, `phases` (vide = toujours), `chain` = `<sgb>#<id d'instance>` de chaque groupe, `scd`, `position` monde,
  `local_*`, `effect_type`, `auto_play`, `no_far_clip`, `point_selection_raw`, `param_hex` = `SEParam.Binaries` brut) et `[ambience.essb]` (`file`) avec `[[ambience.essb.weather]]` (`id` de météo, `slots` = tableaux
  de 5 chemins, `record_offsets_raw`, `tail_f32_raw` : bruts) ;
  `[voice]` (`npc_yell`, `content_talk`, `tmb` : `"none"` = route cherchée, rien de prouvé) ; `[cutscene]` (`row`, `path`, `file`, `scd` = les `.scd` que le `.cutb` cite). La validation (`audio.rs`) exige que tout
  `.scd` cité soit un `[[file]]`, qu'une phase `none` ait `bgm = 0`, qu'un `bgm` de phase ait sa piste, que `[ambience].objects` soit juste et que la boucle d'une piste soit dans son flux ;
  `Pack::audio().music_for_phase("p2")` rend (piste, affectation) ou `None`.
- **Pose** : `xivsim_pack::mount_dir` cherche le dossier frère `<id>-audio` ; s'il charge, il est dans `Pack::audio` (index + fichiers présents).
  Absent : `None`, aucun message. Présent mais invalide : ignoré, un avertissement P013 « audio pack ignored ». Fichiers `.scd` absents du disque (dépôt
  cloné : ils ne sont pas dans git) : pas d'erreur, une note `info` seulement dans `check` ; ces sons restent muets. Le hash logique du combat ne change
  pas. Les listes de packs de l'accueil et `pack index` ignorent les dossiers audio. L'app joue les sons d'effets d'un pack audio présent (`audio.md` §5 bis) ; l'archive `.xpk` audio n'est pas encore lue par l'app (`audio.md` §6, lot 6).
- **Contrôle** : `xivsim-cli check packs\tea-audio` (pack.toml + index : clés, `for` identique, tout `.scd` cité est dans `[[file]]`, chemins en
  minuscules `.scd`) ; il n'y a pas de combat à jouer.
- **Archive** : `xivsim-cli pack build packs\tea-audio -o dist\tea-audio.xpk` donne un `.xpk` séparé (le dossier seul, sans couche `common`, `public = false`,
  id `tea-audio`), refusé si l'index nomme des fichiers absents du dossier. **`--public` est refusé** pour un pack audio (« --public is refused for an
  audio pack ... ») : les fichiers sont ceux du jeu, diffusion privée seulement, comme les `game/` des packs de combat (`docs/tech/licence.md`).
  TEA : 41,2 Mio -> 28,8 Mio en zstd niveau 12 (70 %) avec les seuls effets ; avec musique, ambiances et cinématique (lot 5 a) : `tea-audio` 59,2 Mio -> 44,0 Mio (46,1 Mo), `dsr-audio` 105,0 Mio -> 80,3 Mio (84,2 Mo)
  (le Vorbis ne se recompresse presque pas). Pas de lecture d'un `.xpk` audio par l'app dans ce lot.
- **Collecte** : `collect audio --pack-root packs --fight tea --game "<installation>/game"` (`--check` compare l'index et les fichiers au jeu).

## 10. Pack `chara_8.0` (`kind = "chara"`, privé)

Pas un pack de combat ni un pack audio : un dossier `packs/chara_8.0/` de **fichiers bruts** (`game/<chemin du jeu en minuscules>`, jamais commités : `/packs/*/game/**`), un `pack.toml` minimal et un `manifest.toml` (liste sans contenu : chemin, taille, SHA-256, nouveau / modifié). Il ne se monte pas comme couche de combat, n'est pas dans `packs/index.json` et n'a pas d'`.xpk` : le sim le pose en **surcouche** du jeu installé (`xivsim_extract::overlay`, `XIVSIM_GAME_OVERLAY`, détection automatique de `packs/chara_8.0/game`, `XIVSIM_NO_CHARA_PACK=1` pour l'ignorer). Il est dans `PRIVATE_PATHS.txt`. Génération, contenu, limites et preuve : `docs/tech/npc-re/chara-8.0.md` §11 ; commande : `xivsim-extract chara-overlay --bench <benchmark> --game <jeu> --out packs/chara_8.0`.

## 11. Joueurs assemblés : `game/assembled.toml` et `players/<rôle>.json` (couche `common`, 10/12/2026)

Le pack `common` peut porter, en plus des exports `players/<dossier>/`, `players/<dossier>.json` (apparence, format de la bibliothèque) et `game/assembled.toml` : `[player.<dossier>]` avec `index` (description résolue du personnage, texte TOML), `files` (chemins du jeu lus par l'assembleur, tous sous `game/` du pack) et `present` (chemins seulement trouvés). Écrit par `xivsim --collect-assembled-players` (collect.md). Aucune clé n'est ajoutée à `party.toml` ni à `pack.toml` : un ancien exe ignore ces fichiers et garde les exports ; un nouvel exe sur un pack sans eux (ou sans installation du jeu et avec des fichiers manquants) retombe sur l'export du rôle avec une seule ligne de journal. Détail : chara-import.md §31.

**Les exports `players/<dossier>/` ne sont plus nécessaires** (10/12/2026). Un pack peut ne plus les porter : les entrées `[player.<dossier>]` de `game/index.toml` (race, squelettes, paps) et `[role.*] player = "<dossier>"` de `party.toml` restent (un ancien exe sur le nouveau pack démarre : un rôle sans export y montre la gélule générique, une note de journal `XIVSIM_MODEL_NOTE player <dossier>: no export in the pack`, aucune erreur ; `pack check` A003 accepte le fichier d'apparence à la place du dossier). Un nouvel exe ne les lit que sous `XIVSIM_PLAYERS=meddle` (et le chargeur d'exports reste pour les skins importés ou convertis par l'utilisateur). **Web : `game/files.json` de chaque couche doit être régénéré (`python tools/game-files.py`, ou `tools\build-web.ps1 -Manifests`) après toute collecte** : la page n'envoie aucune requête pour un fichier qu'il ne liste pas (réponse 404 fabriquée), donc `game/assembled.toml` et les fichiers collectés restent invisibles du navigateur tant que la liste est ancienne.

**Job affiché d'un joueur (12/2026).** Ordre : (1) le champ FACULTATIF `"job"` (abréviation `ClassJob`, ex. `"MNK"`) à la racine de `players/<rôle>.json` : un champ inconnu des anciens programmes, conservé tel quel par `Appearance::unknown` (`Appearance::job_override`), donc un ancien exe ignore le champ et le réécrit sans le perdre ; (2) le job DÉDUIT de l'arme principale par les données du jeu : feuille `Item`, colonne `ClassJobCategory` (position 34 parmi les colonnes par décalage), puis feuille `ClassJobCategory` (une colonne booléenne par `ClassJob`, la colonne du job `j` est `j + 1`) ; on prend le plus grand id listé (le job, pas sa classe de base ; une catégorie de plus de 4 jobs = aucun job) : `xivformats::items::{JobCategories, job_of_jobs}` ; (3) le `job` de `[role.*]` de `party.toml` (inchangé : l'ancien comportement). `items::pick_job` est la règle d'ordre. Rien à ajouter à `party.toml` (son schéma refuse les clés inconnues : un champ y casserait l'ancien exe). Libellé et icône viennent de l'id `ClassJob` (`game.<langue>.toml`, `ui/icon/062000/0621<id>_hr1.tex`). Vérifié sur l'installation : les armes des huit joueurs par défaut donnent WAR GNB AST SGE DRG MNK MCH PCT (test `the_default_players_weapons_give_the_jobs_of_their_roles`) ; l'écart trouvé était M2 (déclaré VPR, arme de moine) : `party.toml` dit maintenant MNK. **Branché (12/2026)** : `ui::fight::seat_job` lit la valeur que `actors::seat_jobs::update` calcule à chaque image pour chaque siège, d'après le look DESSINÉ sur le siège (celui que choisit `attach_models` : apparence du joueur local sur son siège, look partagé d'un autre joueur, joueur par défaut assemblé), puis retombe sur `party.toml`. Liste, plaque de nom, icône de la cible et de la fiche, libellé de classe d'un robot : tous passent par `seat_job` ; le salon multi, l'analyseur et le débrief n'affichent pas de job (rôle seulement), rien à y brancher. **Où le job voyage** : (1) le champ `job` de l'apparence est écrit dans l'entrée d'index du personnage (`[npc."<oid>"] job = "MNK"`, `HumanFiles::job`), donc dans la description d'un look annoncé en multi (clés inconnues de l'entrée ignorées par un ancien programme ; aucun champ ajouté à la trame, aucun changement du protocole) ; (2) le modèle de l'arme principale (`set`, `type`) est déjà dans les `[[npc.part]]` de cette description : le récepteur déduit le job lui-même par la table ci-dessous. **Table pour le web (et toute machine sans le jeu)** : `game/weapon_jobs.toml` de la couche commune (`xivformats::items::WeaponJobs`), écrite par `xivsim --collect-assembled-players` (2 760 modèles sur l'installation du 10/12/2026), format TOML `[weapon_job]` puis une ligne `"<set>.<type>" = <id ClassJob>` ; clé = modèle et non objet (l'apparence d'un look reçu n'a pas l'id d'objet) ; un modèle que deux objets donnent à deux jobs différents est omis, un objet « toutes classes » est ignoré ; fichier ignoré par git comme le reste de `game/`, listé par `tools/game-files.py`. Sans le fichier : sur machine native, la table est construite depuis l'installation (feuilles `Item` et `ClassJobCategory`) ; sur le web ou sans installation, `party.toml` (ancien comportement, aucune erreur ; un ancien exe ignore le fichier). Journal : `XIVSIM_JOBS weapon table: N models`, `XIVSIM_JOBS <rôle> shows job <id> (forced .., weapon ..)`. Tests hors GPU : `seat_jobs::tests` (ordre forcé > arme > rôle de bout en bout sur une entrée d'index qui passe par son texte, table lue depuis le texte comme le fait la page, pack sans table), `items::tests`, et sur l'installation `the_installation_table_gives_the_default_players_their_jobs`. Un skin converti ou un export Meddle (pas de modèle d'arme dans l'index) garde le job du rôle.

## 12. Pack public et manifeste de version : `game/manifest.tsv` (10/12/2026)

Chaque couche qui a (ou attend) des fichiers du jeu porte `game/manifest.tsv`, produit par `xivsim-cli pack game-manifest <couche>... --game <installation>` : `format<TAB>1`, `version<TAB><ffxivgame.ver>`, puis `chemin<TAB>taille<TAB>sha256` par fichier du jeu servable de `game/` (hors index, tables et textes du pack, hors sons). Pas de donnée du jeu. Il est suivi par git (276, 300 et 534 Kio pour `common`, `tea`, `dsr`) ; c'est lui qui dit à un pack public (sans `game/`) quels fichiers il attend, et la source « installation » de l'exe le compare à la version installée (docs/tech/game-dir-source.md section 4). Un ancien exe l'ignore (ce n'est ni un index ni un fichier de logique) ; un nouvel exe accepte un pack sans manifeste (aucune comparaison). Ce n'est pas un fichier de logique (`is_logic_path` : `logic_hash` et `manifest.json` du navigateur ne changent pas) ; `game/files.json` le liste comme tout fichier de `game/`, et le web ne le demande jamais.

**Un pack public garde** : la logique (tout hors `game/` et `players/`), `game/index.toml`, `game/ui_index.toml`, `game/manifest.tsv` de chaque couche, `players/<rôle>.json` (apparences). **Il perd** : tous les autres fichiers de `game/`, les exports `players/<rôle>/`. `pack build --public` (archive) et `pack public -o <dossier>` (dossiers `tea` et `common` côte à côte, que `--pack <dossier>\tea` monte avec sa base) appliquent cette même règle (`xpk_build::is_look_json`, `write_public_folders`) ; `pack build --public` écrit en plus `game/files.toml` pour `xivsim-extract` et calcule le manifeste s'il n'est pas dans le dossier.

## 13. Ordres de décor calculés à l'exécution : `map_order` (10/12/2026)

Un `[[order]]` de `phases/<p>/decor.toml` a un `index` fixe. Quand l'emplacement vient d'un choix de la mécanique (DSR : l'œil du dragon, 8 positions
au bord de l'arène), le script l'envoie lui-même : `map_order(index, state, flag, after_s)` (mécaniques seulement, S005), valeurs brutes du paquet, `after_s`
secondes après l'entrée de timeline qui appelle (comme `after` d'un `[[order]]`). L'index se calcule : `map_order((this.eye_b / 45.0).round().to_int() % 8, 1, 2, 8.25)`.

- Sim : `World::map_orders` (`MapOrderRec { phase, tick, index, state, flag }`, tick de phase d'échéance, `world/map_order.rs`), recopié dans `WorldView::map_orders`
  et dans `ViewDelta::map_orders` (DERNIER champ de la trame ; l'hôte l'envoie à chaque delta, vide presque toujours). Un instantané restauré (retour arrière, retry)
  oublie les ordres postérieurs, la relance les recrée : le rejeu est celui du run.
- Application : `Orders::with_runtime` fusionne les enregistrements avec les ordres du pack par (phase, tick) (ceux du pack d'abord à égalité) ; `sync_orders` les joue comme
  les autres (`Rewound` si moins d'ordres échus que d'appliqués). Un index sans groupe dans `managed_sg` ne fait rien.
- Compatibilité : un pack qui appelle `map_order` déclare `engine_best = "0.1.5"` (`SIM_VERSION` est passé à 0.1.5) ; un ancien sim saute alors **la fonction** qui appelle
  (une ligne dans le journal des scripts) : mettre l'appel dans une fonction à part (`sanctity_eye`, `death_eye`), jamais dans celle qui lance le cast. Un ancien pack ne change pas.
  Côté session, un client qui ne connaît pas le champ s'arrête de lire avant lui ; un nouveau client qui lit une trame d'un hôte plus ancien (0.1.4) la lit aussi : `map_orders` porte
  `serde_util::tail` (champ absent en fin de trame = liste vide), règle « on n'ajoute qu'en fin, avec défaut » de docs/tech/multiplayer.md (« Évolution des messages »), figée par `crates/session/tests/wire.rs`.

## 14. États de modèle des PNJ : `model_state` (11/12/2026)

Le replay enregistre les paquets `SetModelState` (contrôle d'acteur 0x3f) : un PNJ joue un autre repos (DSR : poses `idle_sp` des chevaliers et de Thordan).
`model_state(clé, état, après_s)` (mécaniques seulement, S005) pose l'état (numéro de ligne de la feuille `ModelState` du jeu ; 0 = repos normal) `après_s` secondes après
l'entrée de timeline qui appelle (comme `map_order`) ; une clé inconnue est une erreur de script, un état au-dessus de 65535 aussi. Affichage seulement, aucune règle ne le lit.

- Sim : `World::model_states` (`ModelStateRec { phase, tick, npc, state }`, `world/model_state.rs`), recopié dans `WorldView::model_states` (seulement les enregistrements
  encore utiles : l'état en vigueur de chaque PNJ s'il n'est pas 0 et les futurs, `ModelStateRec::needed`) et `ViewDelta::model_states` (DERNIER champ de la trame, après `map_orders`,
  `serde_util::tail`). L'affichage prend l'état en vigueur à son horloge (`ModelStateRec::state_of`) : un instantané restauré oublie les états postérieurs, la relance les recrée.
- Affichage : la table du jeu est dans l'index (`[model_state."<ligne>"]`, `type`, `timeline`, écrite par `tools/collect` pour les lignes dont la timeline est un `idle_sp/*`) ;
  `animate.rs` joue le premier clip du pap `bt_common/<timeline>.pap` du modèle à la place du repos (types 1 et 2 dessinés pareil).
- Compatibilité : un pack qui appelle `model_state` déclare `engine_best = "0.1.5"` (même version que `map_order`, pas encore publiée) ; un ancien sim saute **la fonction** qui appelle :
  une fonction par pose, appelée par sa propre entrée de timeline (`adelphel_pose`, `ue_knights_pose`, `thordan_pose_return` ...). Un index sans la table, ou un modèle sans le pap de
  l'état, garde le repos normal. Trames : une trame de 0.1.4 (sans `map_orders` ni `model_states`) et une trame de 0.1.5 sans `model_states` se lisent (liste vide) ; `crates/session/tests/wire.rs`.
