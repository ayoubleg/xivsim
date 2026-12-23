# Installation du jeu comme source de dernier rang (mesure, 10/12/2026)

Question : un pack public (sans `game/` ni exports `players/<rôle>/`) peut-il aller chercher lui-même les fichiers du jeu dans l'installation de l'utilisateur, à la volée, sans coût sensible ? Ce lot mesure ; il ne change aucun comportement par défaut.

## 1. L'option (natif, ACTIVE PAR DÉFAUT depuis le 10/12/2026 quand un dossier du jeu est connu)

Le contrôle de développement accepte aussi un chemin explicite depuis le 15/12/2026.
`xivsim-cli check packs/dsr --game-dir "$env:XIVSIM_GAME_DIR" --werror` vérifie la lecture de `exd/root.exl`,
puis tente les chemins de l'index absents des couches dans les archives de cette installation, sans extraction.
La règle A001 garde les mêmes dossiers admissibles que le lecteur natif. Elle signale une ressource absente des deux sources.
Le contrôle sans cette option valide le pack seul. Les inventaires de fichiers locaux restent indépendants de ce contrôle.

- Décision : « par défaut on lit le pack, et si l'info n'est pas dispo on se rabat sur les fichiers du jeu ». Dossier cherché dans l'ordre : `--game-dir`, `XIVSIM_GAME_DIR`, celui que les réglages du joueur ont retenu (`game_dir`, posé par le créateur de personnage ou par la section « Fichiers du jeu »), puis les emplacements d'installation usuels (`xivsim_extract::locate::find_game`, lecture seule, rien n'est écrit). Surcouche 8.0 : `--game-overlay`, `XIVSIM_GAME_OVERLAY`, sinon `game_overlay` des réglages (jamais détectée). Désactivation, dans le même ordre option > environnement > réglage : `--no-game-fallback` ou `XIVSIM_GAME_FALLBACK=0` (`off`, `false`, `no`), sinon la case `game_fallback` des réglages (vraie par défaut, vraie pour un ancien fichier de réglages). `--game-fallback` / `=1` forcent l'activation. Sans dossier et sans demande explicite : aucun message. Web : pack seulement. **Réglages (10/12/2026)** : section « Fichiers du jeu » (accueil et menu pause, natif seulement), chemin du jeu et du benchmark validés à la saisie par `ffxivgame.ver`, case de désactivation, état affiché (version lue, introuvable, détecté automatiquement), textes en / fr / de / ja : voir `docs/tech/ui.md` « Fichiers du jeu ». La source est rouverte quand les dossiers ou la case ont changé (`fallback::install` remplace, `fallback::uninstall` retire), au lancement du combat suivant. **Une seule fonction pour l'ordre (10/12/2026)** : le créateur de personnage et `actors/local_look.rs` (apparence du joueur local, skins du multi, groupe assemblé) lisaient option > réglage > environnement ; ils appellent maintenant `gamedir_source::folders` (option > environnement > réglage > détection pour le jeu ; sans détection pour la surcouche), test `the_shared_function_puts_the_environment_before_the_creators_setting`.
- Activation explicite (inchangée) : `--game-fallback` ou `XIVSIM_GAME_FALLBACK=1`. Dossier du jeu : `--game-dir` sinon `XIVSIM_GAME_DIR` ; benchmark 8.0 optionnel : `--game-overlay` sinon `XIVSIM_GAME_OVERLAY` (et, comme pour les joueurs assemblés, `packs/chara_8.0/game` quand il existe). Sans dossier utilisable : une ligne `XIVSIM_GAMEDIR` dans le journal et le pack est lu seul.
- Code : `crates/pack/src/fallback.rs` (règle de résolution, trait `GameFallback`), crochet dans `xpk::read_file` / `xpk::file_exists` (tous les lecteurs de l'application passent par là avec `<racine de couche>/game/<chemin>`), `crates/app/src/game/gamedir_source.rs` (lecteur d'archives = `actors::chara::GameDir`, celui de l'assembleur). Aucun lecteur n'a été modifié.
- Ordre : les couches du pack d'abord (combat, base, `extracted/`), l'installation seulement pour la DERNIÈRE racine de la liste (`layer_roots` la note) : un fichier que la couche de combat n'a pas laisse la base répondre avant l'installation. Seuls les dossiers `bg bgcommon vfx chara ui common shader exd` sont servis ; `sound/` reste aux packs audio ; `.toml` et `.json` (index, scripts, textes) restent dans le pack.
- Option désactivée : rien n'est installé, `read_file` / `file_exists` rendent les mêmes réponses (test d'intégration `crates/pack/tests/fallback.rs`, test `without_the_option_nothing_is_installed`). Le message « pack public sans fichiers » (`game_files_notice`) se tait quand l'option est active.
- Journal : `XIVSIM_GAMEDIR` (ouverture, puis fichiers / Mio / secondes de lecture cumulées sur tous les fils, toutes les 5 s). `XIVSIM_SUMMARY` donne aussi `frames_over_33ms`.

## 2. Ce qui ne se sert pas à la volée

- Les exports `players/<rôle>/` (glTF Meddle, fichiers transformés) : absents du pack public simulé, les joueurs viennent de l'assembleur (`players/<rôle>.json` gardés : apparence, pas des fichiers du jeu) ; `game/assembled.toml` (table dérivée de 1 Mio, indispensable au web) n'est pas utilisé, l'installation le remplace.
- Les sons (`sound/`) : packs audio séparés, inchangés.
- `game/index.toml`, `game/ui_index.toml`, `game/files.json` : tables dérivées de la collecte, gardées dans le pack.
- Tout fichier absent de l'installation (autre version du jeu) : manque, comme aujourd'hui pour un pack incomplet.
- Les fichiers collectés sont les octets logiques du jeu (collect.md « brut ») : vérifié, 120 gros fichiers et 2314 fichiers du benchmark lus depuis les archives sont identiques octet pour octet aux fichiers des packs. Aucun pan transformé à la collecte n'a été trouvé sous `game/`.

## 3. Mesures

Machine : 32 Gio de RAM, jeu sur SSD, exe `target-t3\debug\xivsim.exe` (profil dev optimisé ; pas d'exe release existant, aucun build release lancé), spectateur 8 bots, `--background --no-ui`, audio sans sortie, `APPDATA` temporaire, packs complets réels contre pack public simulé (hors dépôt, sans `game/` sauf index, sans `players/<rôle>/`) avec option. Médiane [min – max] de 3 essais, sauf mention. Les essais sont bruités (un autre agent compilait et le système travaille en fond) : l'étendue est large et recouvre l'écart.

« Première image jouable » = le dernier de : arène affichée, 8 joueurs assemblés montés (ms depuis le démarrage du processus).

| Mesure | pack complet | public + installation |
|---|---|---|
| (a) TEA P1, à chaud | 3720 ms [3146 – 4291] | 3363 ms [2989 – 4257] |
| (a) DSR P1, à chaud | 3377 ms [3137 – 3807] | 4029 ms [3833 – 4139] |
| (a) TEA P1, après 30 Gio de lectures d'autres archives | 6712 ms [4638 – 8313] | 5357 ms [4929 – 8742] |
| (a) DSR P1, idem (2 essais) | 4332 / 5172 ms | 4924 / 5238 ms |
| (c) TEA 60 s : images > 33 ms | 11 [8 – 24] | 15 [8 – 22] |
| (c) TEA : image la plus longue | 222 ms [94 – 237] | 157 ms [146 – 404] |
| (c) DSR 40 s : images > 33 ms | 14 [9 – 16] | 18 [8 – 26] |
| (c) DSR : image la plus longue | 128 ms [59 – 584] | 137 ms [110 – 138] |
| (c) image moyenne (tous essais) | 16,8 – 17,4 ms | 16,8 – 17,2 ms |
| (d) mémoire de pointe (working set), TEA | 1474 Mio [1386 – 1554] | 1420 Mio [1378 – 1444] |
| (d) idem DSR | 1946 Mio [1565 – 1990] | 1878 Mio [1768 – 1880] |
| fichiers servis par l'installation | 0 | TEA 3750 (260 Mio), DSR 5248 (335 Mio) |
| temps de lecture cumulé (tous fils) | – | TEA 2,5 – 6,2 s à chaud, 10 – 18 s à froid ; DSR 3,1 – 4,6 s à chaud |

Lecture : à chaud, pas de différence mesurable sur TEA ; sur DSR le démarrage est plus long d'environ 0,65 s (+19 %, étendues disjointes). L'image moyenne est identique ; les images longues sont des chargements (le pack complet en a autant). Le « froid » n'est pas un vrai démarrage de machine (impossible à garantir) : le cache de fichiers a été chassé en lisant 30 Gio d'archives d'extensions que le combat n'utilise pas, avant chaque essai.

| Mesure | Résultat |
|---|---|
| (b) ouverture du lecteur | 0,15 – 0,3 ms ; les index sont chargés à la première demande de chaque (catégorie, extension) |
| (b) index des 8 groupes qu'un combat touche | 413 ms après vidage du cache, 300 ms à chaud (le plus lourd : `chara` 90 ms, `bg` ffxiv 72 ms, `bg` ex1 42 ms) |
| (e) débit, archives (blocs inflate) | .tex 265 – 342 Mio/s, .mdl 303 – 310, .shpk 338 – 352, .atex 67 – 276 (petits) |
| (e) débit, fichier brut du pack | à chaud 3,1 – 3,9 Gio/s (environ 10 fois plus vite) ; à froid 200 – 350 Mio/s |
| (e) coût | environ 3 ms par Mio décompressé, sur un seul fil |
| (f) lire tout un combat TEA (4457 fichiers, 553 Mio, couches `tea` + `common`) | 2,0 s à chaud, 5,2 s à froid, un seul fil |
| (f) SHA-256 de ces 553 Mio (crate `sha2`, déjà dans `pack`) | 281 – 309 ms (1,8 – 2,0 Gio/s) ; pire fichier `bg.shpk` 86 Mio : 42 ms |
| (f) lecture + hash du pire fichier | 309 ms (`bg.shpk`, 86 Mio) |
| (f) présence seule, 4457 fichiers | 2,9 ms |

Le hash n'est pas le coût : il vaut 14 % de la lecture à chaud. Un hash plus rapide (blake3, xxh3) n'est pas une dépendance directe aujourd'hui (blake3 est dans l'arbre via Bevy) et n'apporterait presque rien ici ; SHA-256 suffit. Les tailles se vérifient sans lire les blocs si l'on ajoute une lecture d'en-tête d'entrée au lecteur d'archives (non fait) : l'en-tête donne la taille logique.

Mesures `cargo test -p xivsim-app --bin xivsim measure_ -- --ignored --nocapture` (lecture seule ; `XIVSIM_BENCH_DIR` pour le benchmark).

## 4. Version du jeu et manifeste d'un pack public

- Version : `ffxivgame.ver` à la racine du dossier du jeu (lu par `Game::open`, champ `version`) et `sqpack/<extension>/<extension>.ver` pour chaque extension (ex. `ex1.ver`). Un patch change ces fichiers ; une extension peut rester inchangée.
- Manifeste proposé, `game/manifest.tsv` (ou binaire) dans chaque couche : une ligne `chemin<TAB>taille<TAB>sha256` pour chaque fichier du jeu que la couche utilisait, plus un en-tête `version <ffxivgame.ver>` et `ex<n> <ex<n>.ver>`. La collecte écrit déjà `game/files.json` (chemin, taille) : il suffit d'y ajouter le hash.
- Taille pour TEA : la couche `tea` a 2505 fichiers, 139 584 caractères de chemins : environ 330 Kio en texte avec hash hexadécimal complet (140 Kio + 2505 x 75 o), environ 235 Kio avec hash binaire de 32 o. Avec la part de `common` que le combat touche (jusqu'à 4534 fichiers, 304 000 caractères de chemins) : jusqu'à environ 1 Mio en texte, environ 0,55 Mio compressé zstd (les hash ne se compressent pas : 7039 x 32 o = 225 Kio).
- Usage : au démarrage du combat (ou en tâche de fond), comparer la version ; si elle diffère, vérifier taille (index) puis hash des fichiers lus. À chaud, présence 3 ms et hash complet environ 0,3 s en plus de la lecture : négligeable ; la vérification de taille seule est gratuite.

**Réalisé (10/12/2026).** Format retenu : `game/manifest.tsv` dans chaque couche (`crates/pack/src/gamemanifest.rs`), texte, tabulations : `format<TAB>1`, `version<TAB><ffxivgame.ver>`, puis une ligne `chemin<TAB>taille<TAB>sha256` par fichier du jeu de la couche que l'installation peut servir (`fallback::serves` : ni les index et tables du pack, ni les sons). Aucune donnée du jeu. Un en-tête inconnu ou une ligne illisible est ignoré (un ancien exe ignore le fichier, un pack sans manifeste est un pack comme avant ; un futur format n'est lu qu'autant qu'il se comprend).
- Production : `xivsim-cli pack game-manifest packs\common packs\tea packs\dsr --game <installation>` écrit `game/manifest.tsv` de chaque couche (version = celle de l'installation ; sans `--game`, celle du manifeste déjà là) ; `--check` n'écrit rien et sort en erreur si un manifeste manque ou diffère des fichiers de `game/`. `pack build --public` embarque le manifeste du dossier, sinon le calcule des mêmes nombres que `game/files.toml` (qui reste pour `xivsim-extract`).
- Tailles mesurées (git) : `common` 2550 fichiers, 276 Kio ; `tea` 2504 fichiers, 300 Kio ; `dsr` 4533 fichiers, 534 Kio (version `2026.11.25.0000.0000`). Chacun reste sous 1 Mio : le choix le plus simple est de les SUIVRE dans git (exception `!/packs/*/game/manifest.tsv` dans `.gitignore`, 1,1 Mio en tout, ils ne changent qu'avec une collecte). Un manifeste qui dépasserait 1 Mio serait ignoré et livré avec le pack.
- Chargement, source « installation » (`fallback.rs`) : les manifestes des couches sont lus quand la liste de couches du pack est faite (`xpk::layer_roots`). Version de l'installation (`ffxivgame.ver`) égale à celle du manifeste : aucune vérification par fichier. Sinon, à la première lecture d'un fichier listé : la taille, puis le hash seulement si la taille est la bonne, une fois par fichier (la taille se lit avec les octets : le lecteur d'archives n'a pas encore de lecture d'en-tête, mesure 3 : 281 à 309 ms de hash pour tout un combat TEA). Un écart : une note de journal par fichier, `XIVSIM_GAMEDIR note <chemin> is not the reference file (other size | same size, other content)`, plafonnée à 40 (`DIFF_CAP`, le compte continue), une note de version, UNE ligne visible (message à l'écran une fois + ligne rouge de la section Réglages « le jeu installé diffère de la version de référence du pack »). Jamais de blocage : le fichier lu est utilisé.
- Tests : `crates/pack/tests/fallback_reference.rs` (version égale, taille, hash, plafond, ancien pack), `crates/cli/tests/game_manifest.rs`, `gamemanifest.rs`.

## 5. Benchmark 8.0 comme seconde installation

- Aujourd'hui `packs/chara_8.0/game` (privé, 2315 fichiers, 637 Mio : `chara/`, `shader/`, `exd/`) est posé comme surcouche de fichiers bruts par `Game::open` (`Overlay::from_env_or_pack`), après `XIVSIM_GAME_OVERLAY`.
- Pour le désigner comme installation : un dossier qui contient `sqpack/` (le benchmark est lu par `.index2` seul, extension `ex6`), passé par `--game-overlay` / `XIVSIM_GAME_OVERLAY`. Le code de l'option le prend déjà (même chemin que les joueurs assemblés). Ses fichiers l'emportent sur l'installation, fichier par fichier : à ne poser que pour les personnages 8.0.
- Mesuré sur le benchmark présent sur cette machine : ouverture 1,4 ms, premiers index 128 ms, lecture des 2314 fichiers de `chara_8.0` (637 Mio) 3,3 s depuis ses archives (191 Mio/s, premières lectures), tous identiques aux fichiers du pack (donc `chara_8.0` pourrait aussi disparaître d'un pack public). Reste à décider : la désignation du benchmark dans l'interface (aujourd'hui `--game-overlay` et le réglage du créateur).

## 6. Web (non codé)

- API : File System Access (`showDirectoryPicker`), Chromium de bureau seulement (Chrome, Edge, Opera) ; pas Firefox, pas Safari (OPFS seulement). Poignée gardable dans IndexedDB, mais la permission se redemande à chaque visite (geste utilisateur) sauf si le navigateur propose « autoriser à chaque visite ».
- Archives de plusieurs Gio : lecture par tranches `file.slice(a, b).arrayBuffer()` sans problème de taille ; l'index (`.index2`, quelques dizaines de Mio) se lit en entier. Inflate en wasm (le lecteur existe, miniz_oxide) ou `DecompressionStream`.
- Coût estimé (non mesuré, extrapolé de 3 ms/Mio natif, wasm 2 à 3 fois plus lent, un seul fil) : 260 à 335 Mio par combat, soit 2 à 3 s de CPU étalées en tranches, plus 0,3 à 1 s pour les index.
- Obstacles : Chrome refuse certains dossiers (dont, à notre connaissance, `Program Files`, l'emplacement par défaut de plusieurs installations ; non vérifié ici, pas de navigateur lancé) ; lecteurs synchrones natifs (`xpk::read_file`, assembleur de joueurs, natifs seulement aujourd'hui) à rendre asynchrones côté web ; les packs web actuels dépendent de `game/assembled.toml`. Réaliste comme option facultative sur Chromium de bureau ; pas comme voie par défaut du web.

## 7. Recommandation chiffrée

- Natif : l'impact est négligeable à chaud sur TEA (aucun écart mesurable) et faible sur DSR (+0,65 s au démarrage, +4 images lentes sur 40 s, image moyenne inchangée), pour 260 à 335 Mio lus et décompressés par combat (2,5 à 6 s de fils de fond). Mémoire : pas de surcoût mesuré. L'option peut être déployée comme voie principale des packs publics natifs ; recommandation de la laisser par défaut seulement quand le pack est public et l'installation trouvée, avec le manifeste (section 4) pour détecter un patch.
- Les packs complets restent utiles pour qui n'a pas le jeu sur la machine, pour les exports `players/<rôle>/`, et pour le web.
- Une amélioration simple si l'on veut raboter le démarrage DSR : précharger en tâche de fond les fichiers listés au manifeste, fils multiples (le débit mono-fil est 3 ms/Mio).

## 9. Pack public de bout en bout (10/12/2026)

Ce qu'un pack public garde (couche du combat `tea` et sa base `common`, même règle pour `dsr`) : tous les fichiers de logique (`pack.toml`, tables, phases, scripts, stratégies, textes, `fx.toml`, `lobby.toml`, couleurs…), `game/index.toml` et `game/ui_index.toml` (les index dérivés de la collecte : quel modèle, quelle animation, quel effet), `game/manifest.tsv` de chaque couche (les fichiers du jeu attendus, avec taille, hash et version : sans lui un pack sans `game/` ne dit pas ce qu'il attend), et les apparences `players/<rôle>.json` (aucun fichier du jeu : les joueurs sont assemblés depuis l'installation). Il perd : tous les autres fichiers de `game/` (modèles, textures, shaders, tables `exd`, effets, `assembled.toml`, `files.json`) et les exports `players/<rôle>/`. Les sons restent aux packs audio.

Construction : `xivsim-cli pack public packs\tea -o <dossier hors dépôt>` écrit les dossiers `tea` et `common` sous le dossier donné, exactement ce contenu (123 + 21 fichiers, 2,0 Mio) ; `pack build --public` fait l'archive de même contenu (les `players/<rôle>.json` y restent depuis ce lot). Rien n'est publié ni envoyé. Le manifeste doit être produit avant (`pack game-manifest`). Attention : `.gitignore` laisse `players/` hors de git, donc une copie par git d'un pack n'a pas les apparences : la copie publique se fait par `pack public` depuis une copie de travail complète.

Vérifié de bout en bout (natif, debug, spectateur 8 bots, TEA P1, `--seat spectate`) : le pack public de `pack public` posé hors dépôt, aucun `game/` hors index et manifeste, aucun export `players/<rôle>/`, `XIVSIM_GAME_DIR` seul pour le jeu. Journal : 8 joueurs assemblés (3,5 s de lecture et d'assemblage), arène et 79 lumières, effets du niveau, 3618 fichiers lus dans l'installation (254 Mio, 2,3 s de lecture cumulées), aucune ligne ERROR hors les deux messages du chargeur Vulkan de la machine, aucune note « différent de la référence » (version de l'installation = version du manifeste). Capture : `captures/public-pack/tea_p1.png`. Un pack public sans le manifeste (ou construit par un ancien outil) démarre de même, sans comparaison.

## 8. Risques

- Patchs du jeu : un fichier peut changer ou disparaître ; sans manifeste on le sait seulement à l'usage (modèle différent, manque). Le manifeste et `ffxivgame.ver` règlent la détection ; pas la compatibilité.
- Antivirus : lire plusieurs Gio d'archives dans un dossier hors du programme peut ralentir (analyse à l'ouverture) ; non mesuré ici.
- Disque lent : à froid, la lecture d'un combat TEA vaut 5,2 s sur un fil sur SSD ; sur disque dur mécanique (accès aléatoires dans de gros `.dat`) bien davantage, non mesuré.
- Installation incomplète ou non lisible (droits, jeu sur un lecteur réseau) : retombée sur le pack seul avec une ligne de journal.
- Fichiers servis par la surcouche benchmark : ils l'emportent sur le jeu ; ne pas la désigner pour un combat qui n'a pas besoin de la 8.0.
