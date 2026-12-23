# Version navigateur (WASM + WebGPU)

## Fichiers locaux et apparence

Sur `/play/`, **Fichiers du jeu** s’ouvre à la première visite, y compris depuis
un lien de combat. Le module WASM peut se compiler pendant le choix. Le
téléchargement des archives du combat et de l’audio attend la fermeture du panneau.

1. Choisir le dossier `game` ou `sqpack`. Le dossier du benchmark est facultatif.
2. Laisser **Lire dans le jeu ce qui manque au pack** coché et continuer.
   Pour jouer sans installation, choisir **Continuer avec les fichiers du site**.
3. Pour changer de source, rouvrir **Fichiers du jeu** depuis l’accueil ou le menu
   de pause. Une lecture déjà lancée peut se terminer après le changement.

Le navigateur peut appeler son bouton de sélection « Envoyer ». Les archives
restent sur l’appareil. Après un rechargement, il faut autoriser de nouveau le
dossier. Si le joueur choisit de continuer avec les fichiers du site, ce choix
est mémorisé. Le paramètre `local=1` rouvre le panneau, `local=0` saute la
question initiale et `creator=1` ouvre le créateur. L’apparence validée reste dans
`xivsim.webAppearance` sur cette origine. « Revenir au personnage du pack »
l’efface. Le modèle prend effet au combat suivant.

Le navigateur partage le module compilé avec un worker local, qui vérifie
`exd/root.exl`, lit les index et accède aux plages nécessaires. Si le dossier du
jeu couvre les catégories de combat, le navigateur préfère la variante publique
du catalogue pour la logique et les données de l’installation pour le rendu.
L’audio utilise le dossier s’il contient les ressources nécessaires. Un benchmark
seul ne suffit pas à sélectionner la variante publique d’un combat. Le paramètre
`packs=full` conserve le pack complet. Les URL personnalisées ne sont pas réécrites.

Avec le thème automatique, l’interface passe à FFXIV dès que les ressources
sont disponibles dans le jeu ou le pack complet. Les catégories 00 et 06
doivent chacune contenir un couple index et données du même segment.
Strike reste disponible en l’absence de ces ressources. Si **Strike** a déjà
été choisi manuellement, sélectionner **FFXIV** dans **Réglages → Thème**.
Le choix explicite survit aux déconnexions du dossier.

En natif, si le pack sélectionné est incomplet, la lecture locale activée et le
dossier encore à confirmer, l’accueil présente aussi **Fichiers du jeu**.
Un chemin valide enregistré permet de réutiliser l’installation au lancement
suivant. Les polices et atlas se lisent à la demande.

## Sessions sur le site

Le salon utilise le catalogue d’archives déjà lu par la page. Pour un lien
vers `/files/tea-public.xpk`, la copie publique est cette archive. La même
sélection s’applique si l’invité arrive par un code seul ou si l’hôte change
de combat. Les dossiers `../packs/<id>` restent utilisables sur le serveur de
développement. Un invité qui fournit un pseudo ouvre le salon, choisit un siège
ou Spectateur, puis confirme avec **Rejoindre**. Les restrictions d’accès
et les contrôles de version restent en vigueur.

Le lien « Jouer » mène à `/play/`. Il conserve le relais WebSocket, le mode
hôte ou le code invité, le pseudo et les archives du même site. Le lien du logo
ramène à l’accueil simple. La racine ouvre directement le simulateur pour les
anciennes invitations et les liens de création de groupe. Les liens d’entraînement
des guides utilisent le catalogue de ce serveur pour choisir l’archive du combat.
Les paramètres d’analyse et le fragment privé ne sont pas recopiés.

La construction via `tools/build-web.ps1` adapte l’appel WebGPU généré par
wasm-bindgen. Le compilateur Dawn refuse les alias de textures et de samplers
dans les variables locales du shader PBR de Bevy. `web/wgsl.js` remplace ces
alias par les références globales du même bloc. Cette adaptation ne modifie
aucun prototype du navigateur. Les tests se lancent avec
`node --test site/tests/*.test.mjs web/*.test.mjs`.

## Mesures antérieures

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
Exécutable Linux x86_64 (compilation croisée, Zig 0.17.1 + cargo-zigbuild 0.24.1, son compilé (jamais écouté) via une bibliothèque `libasound` factice pour l'éditeur de liens, sans manette ; X11 et Wayland chargés à l'exécution ; glibc ≥ 2.31) :
`. tools/linux-audio/env.ps1` (dans le même shell, après `tools/env.ps1` ; voir `tools/linux-audio/README.md`), puis `cargo zigbuild --release -p xivsim-app --target x86_64-unknown-linux-gnu.2.31 --target-dir target-linux`, puis copier `target-linux\x86_64-unknown-linux-gnu\release\xivsim` vers `dist\release\xivsim`. Jamais exécuté.
`web/index.html` affiche un message si `navigator.gpu` ou l'adaptateur manque (build WebGPU seul, pas de WebGL2).
`.gitignore` : `/target-*/`, `web/pkg/`, `packs/*/manifest.json`, `packs/*/game/**` (sauf `index.toml`).

## Comparer les combats en solo

L’exécutable et le navigateur utilisent le même moteur de simulation. Pour
comparer des parcours, fixer la même version du pack, la phase, le point de
départ, la stratégie, la graine et le siège. Le nombre d’images par seconde
et la durée de chargement ne permettent pas de comparer les décisions des bots.

Sur le bureau, passer `--journal <chemin.jsonl> --exit-on-end 1`. Sur le Web,
ajouter `journal=1&exit-on-end=1` à l’URL d’un combat solo. À la fin du combat,
`window.xivsimJournal` contient le journal JSONL dans l’onglet.
`web/game_check.mjs` le sauvegarde dans `journal.jsonl` si la collecte a été
demandée. Le navigateur ne le transmet pas au site.

Contrôle de la v0.1.9 sous Windows et WebGPU, en spectateur LPDU avec huit bots
et un départ au pull. Les trois paires de journaux sont identiques octet par
octet, choix aléatoires et verdict compris.

| Phase entière | Graine | Pas de simulation | Source Web |
|---|---:|---:|---|
| DSR P1 | 42 | 9 997 | Pack complet |
| DSR P2 | 8 | 11 955 | Jeu et pack public |
| TEA P1 | 8 | 8 439 | Jeu et pack public |

Les résultats portent sur ces trois parcours. Les commandes du navigateur,
les permissions d’accès aux fichiers et le démarrage de l’audio sont propres à
la plateforme. En caméra libre avec un siège occupé, maintenir **X** sur le
Web et **Ctrl** sur le bureau pour déplacer la caméra. Le raccourci Web évite
de fermer l’onglet avec **Ctrl + W**. Les raccourcis personnalisés restent prioritaires.

### Chargement de DSR P1 en v0.1.9

Lors d’une lecture partielle du pack, le Worker limite chaque réponse à 8 Mio.
Une demande de 9 132 843 octets laissait six textures de l’arène absentes.
`web/xpkstore.js` découpe désormais la lecture et vérifie chaque plage avant de
l’assembler. Le rendu ignore un effet lumineux si sa texture déclarée manque.

Sur un lancement direct, sans cache, la sélection du jeu a réduit les données
XPK reçues du serveur à 450 822 octets du pack public. Sans dossier, ce même
test a téléchargé le pack complet de 419 651 489 octets et le pack audio de
84 229 030 octets. Ces volumes excluent le WASM et la page.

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

## Une archive, un téléchargement ; cache persistant ; pas de combat pendant le chargement (12/12/2026)

Constat sur le site hébergé : deux rechargements = deux fois des centaines de requêtes `Range` (une par fichier du jeu), des rectangles blancs
opaques à la place des effets d'armes, et un combat qui tournait déjà (musique, saccades) derrière l'écran de chargement.

**Archive entière (`web/xpkstore.js`, importé par `web/index.html`).** Sur une page de combat, la page télécharge `?pack=<archive>.xpk` et son
`<combat>-audio.xpk` (liste de `/api/site`) en morceaux de 8 Mio (= `FILES_MAX_RANGE_B` du Worker : une requête par morceau ; un serveur qui répond moins
ou plus est lu selon son `Content-Range`), 3 requêtes en parallèle au total, démarrage à côté du téléchargement du wasm. Un morceau qui échoue (réseau, 429,
5xx, `Retry-After` suivi) est redemandé 6 fois, attentes 0,5 / 1 / 2 / 4 / 8 s ; un corps tronqué, un `Content-Range` qui n'est pas celui demandé, un autre statut ne
sont jamais pris pour un morceau valide (`coverage`, testé). Les lectures `Range` du sim (`xpk_remote.rs`, inchangé) sont ensuite servies LOCALEMENT par le wrapper
`fetch` de la page ; `RemoteArchive::open` attend donc la fin du téléchargement. Les archives ouvertes sans combat (accueil) restent lues par plages
(l'ancien mode, avec son cache par plage) tant qu'aucune copie entière n'est stockée. Si le téléchargement entier échoue, le sim retombe sur ce mode.
Requêtes au Worker pour TEA : environ 43 (35 morceaux + 8 pour le son) au lieu de 390 ; 0 au second chargement (`/api/site` seulement).

**Cache persistant.** Clé = `<archive>@<SHA-256>` (celui de `/api/site` ; sans lui, l'ETag de la première réponse + la taille ; sans rien : mémoire seulement).
Stockage, par ordre : OPFS (un fichier par morceau, écrit entier puis `close()` : jamais de morceau à moitié visible ; plus un `.json` d'état) ; Cache API
(un enregistrement par morceau) quand `createWritable` manque ; mémoire (Blob, que le navigateur peut garder sur disque) si tout est refusé ou plein, alors un message
traduit (`ui-loading-nocache`) et un téléchargement à chaque visite. Intégrité : taille de chaque morceau, puis SHA-256 de l'archive relu en flux (JS, `Sha256`) à la fin
du téléchargement et comparé à celui du serveur ; différent = copie supprimée, échec, repli par plages. Les visites suivantes ne revérifient que les tailles (290 Mo
relus à chaque fois coûteraient plus que le gain). Une nouvelle version supprime l'ancienne (et les caches par plage `xivsim-xpk-<nom>-*` de l'ancienne page, qui
dupliquent les mêmes octets). Un téléchargement interrompu reprend aux morceaux entiers déjà écrits. Les requêtes de morceaux partent en `cache: 'no-store'`
(pas de seconde copie dans le cache HTTP). Navigateurs : Chrome et Edge (OPFS, `createWritable`) vérifiés (Edge, mode sans tête) ; Firefox : OPFS est lisible mais
`createWritable` y est récent, la détection de fonctionnalité bascule sur la Cache API si absent, non vérifié ; Safari : non testé, même logique (OPFS
inscriptible seulement depuis Safari 26 à ma connaissance, sinon Cache API puis mémoire).

**Pas de combat pendant le chargement.** `Solo::hold_start` (web seulement) envoie `Pause` dans le même lot que `StartRun` : zéro tick joué (mesuré : le journal dit
« the fight starts at phase tick 0 ») ; la pause arrête aussi la musique et les sons de combat (`shown.time.paused`). `ui/fight/loading.rs` affiche octets téléchargés / total
(`ui-loading-download`), « vérification » (`ui-loading-verify`), « préparation » (`ui-loading-prepare`), puis les fichiers de la phase, et envoie `Resume`
(`LoadHold`) quand les effets, les modèles, l'arène ET les envois de textures au GPU sont finis (ou après 180 s). Textes en / fr / de / ja ; le natif ne pose aucun
crochet. La page lit l'état par `window.__xpkDl()`.

**Rectangles blancs : cause (mesurée).** Deux mécanismes, tous deux dans le dessin des effets :
1. `render/src/frame.rs` (`push_item`) : une couche de texture activée dont le fichier n'est pas dans le monde (lecture échouée, tronquée, absente) était liée à la
   texture blanche 1x1 (`tex = None`), d'alpha 1 : le quad sortait en rectangle blanc opaque. Reproduit avant correction (Edge, `perm503:4` = 4 % des plages en 503
   définitifs ; `trunc:4` = 4 % des plages tronquées de 7 octets) : 19 / 18 fichiers en échec dont aucun n'est redemandé (0 nouvel essai sur une réponse tronquée : l'erreur
   n'est pas un statut HTTP), et `textures_seen` (`fx/assets.rs`) marquait la texture « vue » avant sa lecture : un échec n'était jamais retenté par l'effet suivant.
2. `render/src/gpu.rs` : le groupe de liaison des textures est gardé par clé `[LayerBinding; 5]` ; une texture connue du monde mais pas encore envoyée au GPU (le web étale
   les envois, 6 Mio par image) était liée au blanc et CE groupe restait en cache pour toujours : blanc même sans aucune erreur réseau.
Correction : une couche dont la texture manque ne dessine rien (`push_item` ne produit pas la commande), un groupe n'est créé que quand toutes ses textures sont sur le GPU,
la lecture web d'un fichier est redemandée 3 fois (hors 404) et une texture non lue reste « non vue ». Test : `frame::tests::an_effect_whose_textures_are_missing_draws_no_white_layer`
(arme H2 `vw0001.avfx`, avec et sans ses textures). Reste (non traité) : le blanc de repli des textures d'arène (`bg/mod.rs`, « colour map not loaded (white used) ») et des modèles
(`sanity.rs`) : autres fichiers, même principe à appliquer.

Mesure (Edge sans tête, WebGPU, serveur local `site/serve.py` avec profil temporaire, TEA phase 1 « pull », spectateur, 8 bots ; loopback : les durées ne disent rien du réseau réel) :

| | avant (HEAD) | après |
|---|---|---|
| requêtes `/files/` au 1er chargement | 389 (386 `Range`) | 46 (43 `Range`) |
| octets `/files/` | 80 Mo (partie lue) | 356 Mo (TEA + son entiers) |
| 1er combat affiché (marqueur `ARENA shown`) | 20,4 s | 30,8 s (l'archive entière puis la vérification SHA-256 sont comptées) |
| 2e chargement : requêtes `/files/` / octets | 29 / 2,5 Mo | 3 / 8 Ko |
| 2e chargement : 1er combat | 7,9 s | 13,1 s (le combat ne démarre qu'une fois tout prêt) |
| ticks joués avant la fin du chargement | oui | 0 |
| morceaux en 429 / 503 ou tronqués au premier essai (40 % des départs, deux essais) | fichiers perdus (`perm503` / `trunc` : 19 / 18 échecs, 0 relance sur une réponse tronquée) | 10 relances à chaque essai, archive complète, SHA-256 vérifié |

Reste : navigateurs Firefox / Safari non essayés ; `Content-Length` des réponses chunkées derrière HTTP/2 non mesuré sur l'hébergé ; mesurer un vrai réseau.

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

### Commandes tactiles en v0.1.9

Le mode tactile s’active au premier toucher, si le navigateur annonce un
pointeur grossier ou via `?touch=1`. En mode compact, l’accueil et les
réglages défilent au doigt. La barre du bas reste accessible en combat.

- **−5** et **+5** déplacent la lecture de cinq secondes. Les autres touches
  pilotent la pause, la vitesse et l’ouverture de la frise.
- **Équipe** ouvre la liste des huit rôles. **Menu** donne accès aux réglages
  et à la reprise du combat. La frise dépliée masque les commandes qui la recouvriraient.
- Avec un siège, poser le doigt dans le cercle du joystick pour le piloter.
  Le mouvement continue si le doigt sort ensuite du cercle. Un autre doigt
  peut déclencher une action ou **Saut**. Fermer le panneau d’équipe pour
  retrouver le joystick.
- Hors des commandes, toucher pour cibler, glisser pour tourner la caméra,
  pincer pour zoomer.

En émulation tactile Chromium, les essais couvrent l’accueil à 320 × 568
puis 568 × 320 (rapport de pixels 3), ainsi que le combat à 390 × 844 puis
844 × 390 (rapport 2), en spectateur et avec un siège. Le rendu sur téléphone
physique reste à vérifier. Pour tester WebGPU sous Windows avec Playwright,
utiliser le canal `chromium` complet. Le shell allégé testé n’embarque pas
`dxcompiler.dll` et échoue à la création du périphérique graphique.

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

## Décembre 2026 — coût des entrées WebAssembly

Le profil CPU du navigateur sur TEA P2 pointait la fonction d'initialisation des constructeurs et ses appels directs (environ 35 % des échantillons, instrumentation active). Le module optimisé comportait 665 inscriptions indirectes et réappelait cette liste à l'entrée de 18 fonctions exportées. Le `main` wasm appelle maintenant explicitement `__wasm_call_ctors`, suivant la section WebAssembly de la documentation locale d'`inventory` 0.3.25. L'édition de liens laisse alors l'initialisation au programme. L'appel précède le test de `window` afin que le lecteur local SqPack dans le worker initialise sa propre instance. L'inspection du module reconstruit retrouve la séquence à un seul emplacement au démarrage.

Mesure isolée avec la même page et le même pack. Edge headless, adaptateur matériel NVIDIA Ampere, WebGPU 1280 × 720, TEA P2, vitesse ×2, spectateur, thème FFXIV. Seul le couple JS / Wasm varie dans chaque série ABBA. Cadence d'acquisition du canvas sur 22 secondes à partir de la huitième seconde après le signal de disponibilité. Le profilage CPU est désactivé pour ce tableau. Les nouvelles pages relisent les données locales. La durée de chargement exclut le débit d'une connexion Internet.

| Rust et initialisation | FPS, deux passages | 1 % bas | Arrivée en combat (s) | Wasm gzip (Mo) |
| --- | --- | --- | --- | --- |
| `s`, avant | 49,37 / 50,12 | 31,83 / 34,21 | 14,05 / 13,89 | 17,91 |
| `s`, une fois par instance | 99,08 / 103,14 | 58,31 / 60,15 | 12,81 / 12,17 | 17,91 |
| `s`, deuxième série | 101,97 / 102,74 | 56,43 / 60,49 | 12,36 / 12,61 | 17,91 |
| `3`, deuxième série | 109,60 / 104,71 | 59,54 / 58,84 | 12,93 / 12,32 | 20,77 |

Le profil de diffusion garde `opt-level = "s"`. Le gain moyen avec `3` est de 4,7 % pour 2,87 Mo compressés supplémentaires (+16 %), avec recouvrement des mesures du 1 % bas. Les quatre versions passent par le même `wasm-opt -Oz`. Ce test isole le coût des constructeurs sur la version de travail du 15 décembre et diffère de la comparaison des deux livraisons complètes, qui inclut aussi les changements du rendu.
