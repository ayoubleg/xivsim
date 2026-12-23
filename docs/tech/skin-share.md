# Partage des apparences personnalisées en multijoueur (socle, 09/12/2026)

Un joueur qui rejoint une session avec une apparence perso (`.chara`, design Glamourer, fichier d'apparence du jeu : docs/tech/chara-import.md) doit pouvoir être vu tel quel par les autres, même s'ils n'ont pas
les fichiers du jeu. Il envoie à un **cache** les fichiers de son personnage ; les autres les y prennent. Ce lot livre la conception, le code Rust (`crates/skinshare`, sans Bevy, compile en wasm),
le code du Worker (`cloudflare/src/skin*.js`, **éteint par défaut**) et leurs tests. **Rien n'est branché** à la session ni à l'app, **rien n'est déployé** : sections 3.5 et 6.

Décisions de l'utilisateur appliquées telles quelles : fichiers envoyés au serveur de session qui les partage ; cache = bucket R2 **privé** adressé par empreinte, **2 Go tous sessions confondues**,
au-delà suppression par dernier accès ; contrôle « déjà disponible ? » avant tout envoi ; progression exposée pour un futur retour visuel ; tout dans la formule gratuite ; l'apparence est attachée au **joueur**, pas au siège.

## 1. Le manifeste et ce que pèse une apparence

### 1.1 Contenu

```
Manifest { version: 1, description: String, files: [ { path, size, sha256 } ] }
```

- `description` : l'apparence elle-même, en texte que l'app comprend (le JSON `.chara` de l'apparence résolue : personnalisation, pièces, teintures). Opaque pour `skinshare`, 16 Kio au plus.
- `files` : **chaque fichier du jeu que l'assembleur ouvre** pour ce personnage, trié par chemin (une seule suite d'octets possible, donc un seul identifiant `Manifest::id()` = SHA-256 de l'encodage postcard).
  `path` = chemin du jeu en minuscules (`chara/human/c0101/.../x.mdl`), validé (`kind::valid_path` : sous `chara/`, `[a-z0-9_./-]`, pas de `..`, pas de segment vide, extension en liste blanche) ; `size` en octets ; `sha256` du contenu.

### 1.2 Calcul à partir d'une apparence résolue (`manifest::build_manifest`)

Entrée : les **racines** = tout ce que `HumanFiles` (`xivformats::chara_files::resolve_with`) nomme : modèle de chaque pièce (`mdl`), ses matériaux, le `.imc`, les squelettes (`skeletons`), `eid`, `atch`, `attach_types`, les animations
résidentes (`pap_resident`, `pap_fallback`), plus les tables communes (`human.pbd`, `human.cmp`, `.eqp`, les deux `.est`, les deux `.stm`) ; et une fonction `expand(chemin, octets)` qui rend les fichiers qu'un fichier nomme
(un `.mtrl` nomme ses `.tex` : `MtrlFile::parse(..).textures`). Le calcul parcourt la fermeture en largeur, chaque chemin une fois, lit chaque fichier (lecture seule, `FileSource` = le dossier du jeu du joueur), calcule taille et SHA-256.
Racine illisible = erreur ; fichier nommé par un autre et absent du jeu (texture factice) = ignoré et listé (`Built::skipped`). Le résultat est validé (`Manifest::validate` : version, 1 à 400 fichiers, chemins, types, 8 Mio par fichier, 64 Mio au total, ordre canonique).

### 1.3 Tailles MESURÉES (jeu réel, lecture seule, rien copié)

Mesure par un petit programme jetable (hors dépôt, supprimé) qui appelle `resolve_with` puis ajoute les textures des matériaux, les squelettes, animations et tables : tailles **décompressées** (celles que `SqPack::read` rend).

| Personnage | Fichiers | Taille | Dont `.tex` | `.mdl` | Plus gros fichier |
|---|---|---|---|---|---|
| Haurchefant (Elezen M, 4 pièces, 2 armes : `crates/xivformats/tests/fixtures/haurchefant.chara`) | 82 | **12,9 Mio** | 38 fichiers, 9,78 Mio | 9 fichiers, 2,15 Mio | 2,7 Mio (texture de normales du corps) |
| Hyur Midlander F, 4 pièces du jeu `e0042` teintes, 1 arme (apparence synthétique) | 74 | **15,0 Mio** | 34 fichiers, 12,23 Mio | 8 fichiers, 1,77 Mio | 2,7 Mio |
| Les deux ensemble | 133 | 26,4 Mio | | | |

Le reste (matériaux 0,02 Mio, squelettes 0,04-0,06, animations 0,18, tables 0,73) est négligeable : **les textures font 76 à 82 %**. Les 1,6 Mio communs aux deux personnages sont les tables du jeu et le squelette / les animations de repli `c0101`.

**Capacité à 2 Go (2048 Mio)** : sans déduplication, 2048 / 12,9 à 15,0 = **136 à 159 apparences**. Avec la déduplication par empreinte, le deuxième personnage (autre race) n'ajoute que 13,5 Mio (mesuré) : **environ 150 apparences**. Entre joueurs de même race les textures de corps (jusqu'à 2,7 Mio le fichier)
et de visage sont aussi communes : l'apport marginal baisse encore, probablement vers 200 apparences ou plus, **non mesuré** (il faudrait deux personnages de même race et de même clan avec des tenues différentes ; ce n'est pas fait). Une session de 8 joueurs tous personnalisés pèse 110 à 120 Mio. Les textures sont en blocs compressés (BC) :
la compression de transport ne gagnerait presque rien, elle n'est pas prévue.

Plafonds retenus (réglables côté Worker, `SKIN_*`) : fichier 8 Mio (le plus gros mesuré : 2,7), apparence 64 Mio (4 fois le typique), 400 fichiers (le typique : 75-85).

## 2. Protocole

Trois étages : **session** (le relais existant : annonce du manifeste, quelques octets), **cache** (HTTP vers le Worker : contrôle, envoi, lecture), **local** (disque de chaque joueur). Les fichiers ne passent **jamais** par le relais.

### 2.1 Annonce

1. Le joueur calcule son manifeste (1.2) et envoie `SkinMsg::Announce { manifest }` à l'hôte (≈ 10 Kio ; plafond d'une trame invité : 256 Kio, une trame de ce protocole ne dépasse pas 128 Kio).
2. L'hôte (`HostBook::on_message`) valide le manifeste (mêmes règles que le serveur). Refus : `Refused { reason: TooBig | BadManifest | RateLimited | Disabled }` au joueur (le joueur garde le personnage par défaut du rôle). Accepté : `PlayerSkin { player, manifest_id, manifest }` à tous les pairs qui parlent le protocole ; l'hôte garde l'annonce pour les arrivants tardifs (`HostBook::join` la rejoue).
3. Le joueur envoie ses fichiers (2.2), puis `Uploaded { manifest_id }` ; l'hôte le relaie. Les autres peuvent alors télécharger (ils peuvent aussi essayer avant : le contrôle dira « en attente », 2.3).

### 2.2 Envoi (`transfer::Uploader`)

`POST /skin/plan` avec `mode: "put"` et la liste `{hash, size, kind}` des fichiers distincts du manifeste. Réponse : `have` (déjà là), `upload` (envoie ceux-là : la place est **réservée** pour 15 min), `wait` (un autre joueur est en train de les envoyer, ou le fichier est en cours de suppression : repose la question),
plus un `token` de lecture (1 h) et un `grant` signé par fichier à envoyer. Puis `PUT /skin/blob/<sha256>` pour chaque fichier de `upload`, avec le `grant` : un seul fichier par requête, jamais plus de 8 Mio. Le serveur vérifie l'empreinte (R2 la refuse si le SHA-256 du corps n'est pas celui annoncé), la taille réservée, le type (3.6) et valide.
`Uploader::step` avance d'une unité (un plan, ou un fichier) et rend une `Progress` (`TransferState` : Planning, Transferring, Waiting, Paused, Done, Failed ; fichiers faits / total, octets faits / total, fichier courant, erreur). Il envoie **uniquement les manquants**.

### 2.3 Téléchargement (`transfer::Downloader`)

1. Chaque fichier déjà dans le **cache local** (`cache::LruCache`, adressé par empreinte) est épinglé et ne coûte aucune requête : un joueur déjà rencontré, un corps commun, **zéro requête réseau** (testé).
2. Pour le reste, `POST /skin/plan` `mode: "get"` : `have` (à lire), `wait` (en cours d'envoi), `missing` (absent du serveur : jamais envoyé ou évincé). Les `missing` sortent dans `Progress::unavailable` : la couche session envoie alors `Resend { manifest_id, hashes }` à l'hôte, qui le transmet au propriétaire, qui se réinscrit au plan (2.2) ; l'état reste `Waiting`.
3. `GET /skin/blob/<sha256>` avec le `token`, en `Range: bytes=<déjà reçu>-` ; chaque fichier est vérifié (taille déclarée, SHA-256, début de fichier du type) **avant** d'entrer dans le cache local. Un fichier faux est retéléchargé une fois ; la deuxième fois l'apparence est abandonnée (`Failed`, personnage par défaut).
4. **Affichage quand tout est là** : `Downloader::ready()` ; `book::displayed(rôle, apparence_perso, prête)` rend `RoleDefault` tant que ce n'est pas prêt, `Custom(id)` ensuite. Le personnage par défaut du rôle reste donc à l'écran pendant le chargement, ou si l'apparence échoue.

### 2.4 Reprise après coupure

- Envoi : granularité du **fichier** (8 Mio au plus, quelques secondes). Après une coupure l'état passe à `Paused` (`SkinError::retryable()`), le `step` suivant refait un plan : les fichiers déjà arrivés sont `have`, la réservation du joueur lui est rendue (même propriétaire) et reste valable 15 min, sinon elle est réattribuée.
  Un redémarrage du programme fait pareil avec une machine neuve (testé : aucun fichier renvoyé).
- Téléchargement : à l'**octet** (`Range`) ; le morceau reçu est gardé en mémoire, la reprise demande la suite (testé : « pas un octet lu deux fois »).
- Lecture d'un fichier évincé entre le plan et la lecture : 404, retour à `Waiting`, `Resend`.

### 2.5 Refus propres

| Cas | Réponse | Effet côté joueur |
|---|---|---|
| fichier trop gros / apparence trop grosse | 413 `too_large` / `too_big` | `Refused(TooBig)`, personnage par défaut |
| quota de l'heure (joueur, adresse, session) | 429 `quota_player` / `quota_ip` / `quota_session` | `Failed(QuotaExceeded)`, réessai à l'heure suivante |
| cache plein de fichiers en service | 507 `quota_full` (+ `retry-after`) | `Paused`, réessai (`retryable`) |
| type hors liste / début de fichier faux | 400 `bad_request` / 415 `bad_type` | `Failed(BadType)` |
| empreinte fausse | 422 `hash_mismatch` | réservation annulée, `Failed` ou re-plan |
| partage coupé côté serveur | 404 `skin_disabled` | pas de partage : personnage par défaut, sans erreur |
| pas de session en vie | 403 `no_session` | idem |

### 2.6 Compatibilité dans les deux sens

Un ancien pair décode une trame inconnue comme un **message invalide** : `Client` note `BadMessage`, `Host` compte un abus et répond une erreur (`host.rs`, `client.rs`). Une trame d'apparence ne doit donc **jamais** lui être envoyée. Règles :

1. **Capacité annoncée dans un texte que l'ancien code ne lit pas** : `Hello.app_version` (client -> hôte) et `Welcome.host_app_version` (hôte -> client) reçoivent le mot `skin/1` en plus (`msg::with_capability`, `parse_capability`). L'hôte actuel ignore `app_version` (`host.rs:619`).
2. L'hôte n'envoie des trames d'apparence qu'aux pairs qui ont annoncé la capacité (`HostBook::may_receive`) et un client n'annonce son apparence que si l'hôte l'a annoncée.
3. Les trames elles-mêmes sont versionnées (`b"SK"`, version, genre, corps) : une version ou un genre inconnu ressort en `Decoded::Unknown` (à ignorer), une trame d'un autre protocole en `NotSkin`, un corps invalide en `Malformed`. Les numéros de genre ne sont jamais réutilisés.

Conséquences : ancien exe dans une session où quelqu'un a une apparence perso = il voit le personnage par défaut du rôle, sans erreur ni trame inconnue. Nouvel exe sur un ancien hôte = pas d'annonce, tout le monde par défaut. Nouvel exe, hôte à jour, Worker sans partage = `skin_disabled`, même résultat. Tests : `an_old_peer_sees_nothing_and_ignores_what_it_cannot_read`, `an_old_program_gets_nothing_and_its_messages_are_ignored`, `frames_round_trip_and_foreign_frames_are_ignorable`.

### 2.7 Le joueur, pas le siège

`HostBook` indexe les annonces par **client** (le joueur), pas par siège ; un changement de siège ne touche à rien. Règle d'affichage (`book::displayed`) : apparence par défaut = le personnage **suit le rôle** (celui de la table des rôles du pack) ; apparence perso = **gardée telle quelle** au changement de rôle, dessinée seulement quand tous ses fichiers sont en cache.
Un joueur qui revient (jeton de reprise) retrouve son annonce côté hôte tant que l'hôte n'a pas appelé `leave`. Le retour à l'apparence par défaut : `HostBook::clear` -> `Cleared`.

## 3. Le cache serveur

### 3.1 Organisation

- Bucket R2 **privé** (nom proposé `xivsim-skins`), **séparé** de `xivsim-private` (fichiers de packs) : le plafond de 2 Go et l'éviction ne peuvent pas toucher les packs, et inversement. Clé d'un objet : `s/<sha256 en hex>`. Jamais de domaine public, jamais `r2.dev`, jamais de liste exposée.
- Un seul Durable Object `SkinIndex` (SQLite, nom `main`) tient l'**index** : une ligne par fichier (`hash, size, kind, state (réservé / prêt), owner, at, last`), la table `quota`, la table des suppressions à faire (`tomb`), un compteur `used`.

### 3.2 Pourquoi un Durable Object pour « dernier accès » et « total <= 2 Go »

R2 ne donne ni date de dernier accès ni total : il faut un index. Comparaison (formule gratuite) :

| Option | Limites gratuites | Verdict |
|---|---|---|
| **KV** | 1 000 écritures / jour | **Non** : une écriture par accès dépasse en une séance ; cohérence à terme (deux envois simultanés se marchent dessus). |
| **D1** | 5 M lignes lues / jour, 100 k écrites / jour, 5 Go ; une **base à créer** (ressource nouvelle) | Possible. Ne consomme pas les requêtes Durable Object, mais l'atomicité « réserver la place + évincer les plus anciens » ne tient qu'en une seule instruction ou un `batch` : deux Workers simultanés peuvent chacun voir de la place. Plus de pièges, une ressource de plus. |
| **Durable Object SQLite** (choisi) | 100 k requêtes / jour (partagées avec le relais), 5 M lignes lues / jour, **100 k lignes écrites / jour**, 5 Go | Un seul objet **sérialise** réservations et évictions : pas de course. Même famille que `Room` et `Registry` (classe SQLite, déjà autorisée par la formule gratuite). Aucune nouvelle sorte de ressource (une migration seulement). |
| R2 seul (`list`) | opérations de classe A | **Non** : pas d'accès, que la date d'envoi (FIFO, pas LRU) ; listings coûteux. |

**Choix : Durable Object SQLite.** Coût estimé (par apparence **fraîche** de 75 fichiers) : requêtes DO = 1 plan + 2 de preuve de session (gardées 60 s par isolat) + 75 validations + 1 purge éventuelle ≈ **80** ; lignes écrites ≈ 3 à 4 par fichier (insertion, validation, index) ≈ **300**.
Plafond du jour : ~ 300 apparences fraîches par jour côté lignes écrites, bien plus côté requêtes ; un téléchargement ne coûte **aucune** requête DO au-delà du plan (le jeton est signé : pas d'appel par fichier) ; la date de dernier accès n'est réécrite que si elle a plus d'une heure (`SKIN_TOUCH_S`), sinon une lecture seule ne coûte aucune écriture.
Les requêtes DO sont **partagées avec le relais** (`cloudflare.md` : plusieurs dizaines de milliers par heure à huit joueurs) : le partage d'apparences y ajoute quelques centaines par séance. **Si ce budget devient le goulot, le repli est D1** (même schéma, `skinindex.js` ne dépend que de `sql.exec`).

### 3.3 Éviction LRU à 2 Go (`skinindex.js`, `SkinIndexCore.plan`)

Dans une transaction (serialisée par l'objet) : (1) on abandonne les réservations de plus de 15 min et les fichiers inutilisés depuis 180 jours (`SKIN_IDLE_DAYS`, « durée de vie longue ») ; (2) pour chaque fichier demandé : prêt = `have` (et dernier accès rafraîchi si plus d'une heure), réservé par soi = rendu, réservé par un autre ou en cours de suppression = `wait`, sinon à réserver ;
(3) quotas (3.7) ; (4) place : `cap - used` ; s'il en manque, on prend dans l'ordre de `last` les fichiers **prêts**, **pas dans cette demande** (une apparence qui en partage une autre ne la fait pas partir), **pas utilisés depuis moins de 10 min** (`SKIN_PIN_S` : un téléchargement en cours ne perd pas son fichier), jusqu'à avoir la place ;
introuvable : `quota_full` (507, le joueur réessaie). Les victimes quittent l'index **d'abord** et sont inscrites dans `tomb` ; le Worker supprime les objets de R2 puis appelle `purged`. Le total compte les **réservations** : la promesse tient avant l'envoi.

**Orphelins** : (a) réservation jamais honorée (coupure) : expirée à 15 min, son objet (si un envoi tardif est arrivé) est mis en `tomb` ; (b) suppression R2 ratée : la ligne `tomb` reste et est renvoyée à chaque appel suivant jusqu'à réussite (suppression idempotente) ; (c) un hash en `tomb` ne peut pas être réservé tant qu'il n'est pas purgé (sinon une suppression en retard effacerait le fichier qu'on vient de renvoyer) ;
(d) objet disparu de R2 alors que l'index le croit prêt : à la première lecture en 404 le Worker appelle `forget` (la ligne tombe). Pas de balayage périodique, donc pas de cron.

**Deux envois en même temps** : le premier plan réserve ; le second voit `wait` (pas d'envoi en double, testé `two_senders_of_the_same_file_at_once_send_it_once` et `index: ... another player's is a wait`) et se réinscrit ensuite. Même fichier et même joueur : la réservation lui est rendue.

### 3.4 Routes (`skinshare.js`)

| Route | Corps / en-têtes | Réponse | Coût |
|---|---|---|---|
| `POST /skin/plan` | JSON `{v:1, code, player, mode, files:[{hash,size,kind}]}` (64 Kio au plus) | `{v, token, exp, have, upload, wait, missing, grants}` | 1 requête Worker, 2 à 3 requêtes DO |
| `PUT /skin/blob/<sha256>` | `x-skin-grant`, `x-skin-session`, `x-skin-kind`, `content-length` | 201 | 1 Worker, 1 écriture R2 (A), 1 lecture R2 de 8 octets (B), 1 requête DO |
| `GET /skin/blob/<sha256>` | `Authorization: Bearer <token>`, `Range` | 200 / 206 | 1 Worker, 1 lecture R2 (B) |

`/skin/*` est servi avant le verrou du site (comme le relais : le programme natif n'a pas de cookie). Désactivé = 404 `skin_disabled`.

### 3.5 Branchement et mise en route (NON FAIT)

Code livré, **désactivé** : `index.js` importe `skinRoute`, exporte `SkinIndex`, et ne sert `/skin/*` que si `SKIN_SHARE = "1"` **et** les liaisons existent. Ce qu'il faut pour l'allumer (rien n'est dans `wrangler.toml`, aucun bucket ni objet n'est créé) :

```toml
[[r2_buckets]]
binding = "SKINS"
bucket_name = "xivsim-skins"          # npx wrangler r2 bucket create xivsim-skins  (privé, jamais de domaine public)

[[durable_objects.bindings]]
name = "SKININDEX"
class_name = "SkinIndex"

[[migrations]]
tag = "v2"
new_sqlite_classes = ["SkinIndex"]

[vars]
SKIN_SHARE = "1"                      # "0" ou absent = éteint, les routes répondent 404
# facultatif, valeurs par défaut du code : SKIN_CAP_B (2147483648), SKIN_MAX_FILE_B, SKIN_MAX_FILES, SKIN_MAX_APPEARANCE_B,
# SKIN_PLAYER_HOUR_B (128 Mio), SKIN_IP_HOUR_B (256 Mio), SKIN_SESSION_HOUR_B (512 Mio), SKIN_PENDING_TTL_S, SKIN_PIN_S, SKIN_TOUCH_S,
# SKIN_IDLE_DAYS, RATE_SKIN_PLAN_PER_MIN (30), RATE_SKIN_BLOB_PER_MIN (600)
```

Secret : `SKIN_SECRET` (`npx wrangler secret put SKIN_SECRET`), à défaut `COOKIE_SECRET` est réutilisé ; sans l'un des deux, le partage reste éteint. **À lancer par l'orchestrateur ou le propriétaire** : `node cloudflare/src/skinshare_selftest.mjs` (pur node, déjà passé : 17 groupes), `npm run check` dans `cloudflare/` (dry-run : vérifie que le Worker compile avec l'export `SkinIndex`), puis `npm test` seulement s'il le décide.
Budget R2 (formule gratuite : 10 Go, 1 M classe A / mois, 10 M classe B / mois, sortie gratuite) : 2 Go de ce cache s'ajoutent aux packs déjà stockés ; une apparence fraîche = ~75 écritures (A) + ~75 petites lectures (B) ; chaque spectateur ~75 lectures (B). Pire séance (8 joueurs tous frais) : ~600 A, ~4 800 B, ~4 900 requêtes Worker ; à la limite du jour (100 k requêtes Worker partagées avec le site et le relais) cela fait **une vingtaine de pires séances par jour** ; séance normale (cache chaud, 1 à 3 apparences perso) : quelques centaines.
La règle « jamais d'opération de classe A » de `files.js` vaut pour le bucket des packs ; le bucket des apparences en fait par construction (écritures, suppressions).

### 3.6 Sécurité et abus

- **Qui** : un plan exige le code d'une session **en vie** (le registre le connaît et l'hôte est connecté) : la même capacité que celle qui permet de rejoindre. Le plan rend un jeton signé (HMAC-SHA-256, 1 h, lié au code) pour lire et un **grant** signé par fichier à envoyer (hash, taille exacte, type, code, expiration 15 min) : un `PUT` sans grant valable n'atteint jamais R2 (testé). **Limite** : sans preuve de présence du pair, quelqu'un qui connaît le code peut utiliser le cache sans être dans la session ; il peut déjà la rejoindre. Renforcement possible : faire délivrer le jeton par le `Room` (qui connaît ses pairs) sur la WebSocket ; demande une modification de `room.js`, non faite ici.
- **Plafonds** : fichier 8 Mio (et par type : 1 Mio pour les petits formats, 2 pour squelettes / animations / tables, 8 pour modèles et textures), 400 fichiers, 64 Mio par apparence ; **par heure** 128 Mio par joueur, 256 Mio par adresse, 512 Mio par session ; limites de débit par adresse (30 plans / min, 600 transferts / min, compteur en mémoire d'isolat comme `files.js`).
  Le « joueur » est un identifiant aléatoire choisi par le programme (stable par installation), non authentifié : les plafonds par adresse et par session bornent l'abus.
- **Empreinte** : vérifiée par R2 lui-même (`put(..., {sha256})` : refus si le corps ne correspond pas, 422) ; le Worker ne hache pas (budget de 10 ms de CPU de la formule gratuite). **À vérifier sur le vrai service** : le comportement exact de cette option et le message d'erreur (le Worker reconnaît `digest | checksum | sha`) ; le test local utilise un faux R2 qui se comporte comme documenté.
  Le client revérifie toujours l'empreinte avant d'accepter un fichier, **quelle que soit** la confiance accordée au serveur (`cache.put` refuse tout octet qui ne hache pas vers son adresse).
- **Types** : liste blanche de 14 extensions (`mdl mtrl tex sklb pap imc eid atch wtd pbd cmp eqp est stm`), chemins validés, **rien d'exécutable**, rien n'est jamais interprété par le serveur. Début de fichier contrôlé quand le type a un magic stable (mesuré sur les fichiers lus : `sklb` = `blks`, `pap` = `pap `, `eid` = `die\0`, `stm` = `MS`, `mdl` = version `0x01000006` en u32 petit-boutiste, `mtrl` = `0x01030000` ;
  le contrôle accepte les versions voisines ; les autres n'ont pas de magic fiable, seule la taille les borne). Le serveur lit 8 octets après l'écriture et supprime l'objet si le début est faux ; les clients refont le même contrôle. Les réponses de lecture portent `content-disposition: attachment`, `nosniff`, `application/octet-stream`.
- **Fichier volontairement malformé chez les autres clients** : la défense est « hash exact + borne de taille + type + début de fichier », mais un fichier **valide pour l'empreinte et malformé en dedans** (le joueur envoie ses propres octets, hachés correctement) atteint les lecteurs. Lecture rapide de `xivformats` (non corrigée, signalée) :
  les accès sont majoritairement bornés (`get(..)` / curseur qui rend une erreur : `pbd`, `imc` dont la taille est comparée à la formule, `tex` dont la surface doit tenir dans les octets reçus avant d'allouer) ; **à surveiller** : `eid.rs:82` `Vec::with_capacity(count as usize)` avec `count` lu en `u32` dans l'en-tête (réservation jusqu'à plusieurs Gio avant toute lecture : un abandon de l'allocateur ne se rattrape pas),
  `mdl.rs:726` (`mesh_attributes` : `with_capacity(n)` avec `vertex_count`), `pap.rs:60` (`with_capacity(count)`), `imc.rs:67-69` (borné par u16 mais multiplié par le nombre de parties). Les sections Havok des `.sklb` / `.pap` (`src/havok/`) n'ont **pas** été auditées. Pour un fichier venu d'un tiers, il faut donc plafonner les réservations d'après la taille réelle du fichier (`min(count, len / taille_d_un_enregistrement)`) avant d'activer le partage auprès de personnes inconnues.
  Atténuations déjà là : le fichier ne sort du cache que pour une apparence **annoncée par un membre de la session**, et un échec de lecture doit retomber sur le personnage par défaut (à vérifier à l'intégration : un `panic` dans l'assembleur ne doit pas emporter la fenêtre).

### 3.7 Quotas : tableau de ce qui est compté

Par heure et par fenêtre fixe (table `quota`, nettoyée au hasard) : octets **réservés** par joueur, par adresse (empreinte salée), par session. Un joueur qui refait un plan pour ses propres réservations n'est pas recompté.

## 4. Droit d'auteur et limites de cette position (À TRANCHER PAR L'UTILISATEUR)

Les fichiers viennent du jeu. La position retenue : bucket **privé**, aucune URL publique, lecture seulement par jeton signé lié à une session en vie, aucune liste, aucun index de recherche, éviction par dernier accès et expiration à 180 jours, aucune journalisation du contenu, **interrupteur** (`SKIN_SHARE` à `0` coupe tout de suite la distribution).
Ce que cette position **ne règle pas** : (1) le serveur **conserve une copie** de fichiers protégés et la **transmet** à des tiers, même membres d'une session privée ; « privé » n'est pas « non distribué » ; (2) les conditions d'utilisation du jeu et de l'hébergeur n'ont pas été relues ici ; (3) ce qui est envoyé est ce que le joueur a sur son disque, sans contrôle de sa licence ; (4) aucun mécanisme de retrait sur demande n'existe encore (purge par empreinte ou par session : facile à ajouter, non faite).
Pistes qui réduisent l'exposition sans changer le protocole : **ne jamais télécharger ce que le spectateur peut lire chez lui** (si son dossier du jeu contient un fichier dont l'empreinte est celle du manifeste, il l'utilise : le cache ne sert alors qu'aux spectateurs sans le jeu, typiquement le navigateur ; `Downloader` l'accepte tel quel si `FileSource` du jeu passe d'abord) ; ou un échange pair à pair sans copie serveur (plus complexe, plus fragile). Décision et rédaction juridique : à l'utilisateur.

## 5. Ce que fait le code

| Où | Quoi |
|---|---|
| `crates/skinshare/src/hash.rs` `kind.rs` `manifest.rs` | `Hash` (SHA-256, hex en JSON, 32 octets en postcard), types autorisés + magics + chemins, manifeste, `build_manifest` |
| `lru.rs` `cache.rs` | ordre LRU commun ; cache local adressé par empreinte à plafond (`MemStore`, `FsStore` natif : fichiers nommés par l'empreinte, écrits sous un nom temporaire puis renommés, date de modification = dernier accès) |
| `msg.rs` | trames `SK` versionnées, capacité `skin/1` dans le texte de version |
| `transport.rs` | trait `SkinTransport` (`plan`, `put`, `get`) et types JSON du plan |
| `transfer.rs` | `Uploader`, `Downloader`, `Progress` / `TransferState` |
| `book.rs` | `HostBook` (annonces par joueur, passerelle vers les pairs capables), `displayed` |
| `memserver.rs` | le serveur en mémoire, mêmes règles que le Worker, avec pannes injectables (coupure après N appels, réponses courtes) |
| `cloudflare/src/skinindex.js` `skinshare.js` `skinshare_do.js` | l'index et l'éviction (SQL), les routes, la classe `SkinIndex` ; `skinshare_selftest.mjs` |

Tests : `cargo test -p xivsim-skinshare` (21 unitaires + 8 de bout en bout : un envoie / deux reçoivent, fichiers communs envoyés une fois, envoi et téléchargement repris après coupure, éviction LRU au plafond avec renvoi demandé au propriétaire, quotas, empreinte fausse, type faux et copie altérée refusés, deux envoyeurs simultanés, ancien pair) ;
`cargo check -p xivsim-skinshare --target wasm32-unknown-unknown` ; `node cloudflare/src/skinshare_selftest.mjs` (17 groupes, index sur SQLite réel via `node:sqlite`, faux R2 qui vérifie le SHA-256, faux objets de session).

## 6. Reste à brancher (non fait)

1. **Session** (`crates/session`) : ajouter en **dernières** variantes `ClientMsg::Skin(Vec<u8>)` et `HostMsg::Skin(Vec<u8>)` (l'index postcard des variantes existantes ne bouge pas ; pas de hausse de `PROTOCOL_VERSION` puisque le pair ancien n'en reçoit jamais) ; mettre `with_capability(version)` dans `Hello.app_version` (`client.rs:168`) et `Welcome.host_app_version` (`host.rs:786`) ;
   `Host` possède un `HostBook`, l'appelle à `Hello` (`host.rs:619` ignore `app_version` : le lui passer), `Bye` / déconnexion (`leave`), et envoie les `Out` en `HostMsg::Skin(encode(..))` aux seuls pairs où `may_receive` est vrai.
2. **App** : calculer la liste des racines depuis `HumanFiles` + `expand` par `MtrlFile::parse(..).textures`, `FileSource` = `GameDir` ; un `SkinTransport` HTTP (natif et web : `POST` JSON, `PUT` avec les en-têtes de grant, `GET` avec `Range` ; il garde `token` et `grants` du dernier plan, ajoute `code` et `player` à la requête) ; un `LruCache<FsStore>` dans le dossier des données de l'utilisateur (réglage du plafond, défaut 1 Gio) ;
   un lecteur de fichiers `game/<chemin>` -> manifeste -> cache pour les apparences des autres (comme `GameDirReader`) ; `book::displayed` à l'endroit où le rôle choisit le personnage ; l'écran de progression lit `Progress`.
3. **Worker** : section 3.5 ; décider du renforcement du jeton par `Room` (3.6) ; mesurer sur le vrai service l'option `sha256` de R2 et la consommation de requêtes DO.
4. **Retrait sur demande** (purge par empreinte ou session), **audit des lecteurs** `xivformats` (3.6), **mesure** d'un deuxième couple de personnages de même race (capacité).

## 7. Décisions pour l'utilisateur

1. Droit d'auteur (section 4) : garder la position « bucket privé + session » telle quelle, ou limiter le cache aux spectateurs qui n'ont pas le jeu, ou autre.
2. Renfort de l'authentification (jeton délivré par le `Room`) maintenant ou plus tard.
3. Index : Durable Object (choisi) ou D1 si le budget des requêtes DO devient serré.
4. Activer ou non l'expiration à 180 jours et le plafond de 1 Gio du cache local par défaut.
5. Quand créer le bucket et la migration (section 3.5) ; rien n'est créé.

---

# Lot 2 (09/12/2026) : flux « local d'abord », packs hébergés, conformité

Ce lot ajoute, toujours **sans déploiement, sans ressource Cloudflare, sans envoi R2** : le résolveur local, le service des fichiers depuis les packs hébergés, l'index des packs, le garde de conformité et l'échelle de sanctions.
**Reste à brancher** (non fait, section 12) : session, app, interface, exécution réelle à deux instances.

## 8. Le flux décidé

1. Le joueur qui rejoint avec une apparence perso annonce son **manifeste** (chemin, SHA-256, taille ; plus la description). Inchangé (section 2.1).
2. Chaque autre joueur **résout chez lui d'abord** (`skinshare::resolve::resolve`) : couches de lecture dans l'ordre (jeu installé et sa surcouche, packs locaux `packs/*/game` dont `chara_8.0`), puis son cache de skins. Un fichier ne compte que si le **chemin ET le hash** concordent (même chemin, autre contenu = pas une correspondance).
   Le résultat (`Resolution::at_home`) est donné au `Downloader::with_local` : ces fichiers ne coûtent aucune requête et comptent dans la progression. Seuls les `remote` sont demandés au serveur. `resolve::read` lit ensuite couche d'abord, cache sinon.
3. Celui qui partage **interroge d'abord** le serveur (`POST /skin/plan`, mode `put`) : le serveur répond `have` pour tout hash présent dans un **pack hébergé** (ou déjà dans le cache) ; l'envoi ne porte que sur `upload`. (`resolve::to_send` = le complément, utile hors réseau.)
4. La demande est intelligente : pour un hash demandé, le Worker cherche d'abord dans l'index des packs hébergés (mémoire de l'isolat, aucun coût), sinon dans le cache des fichiers envoyés (index SQL).
5. Retour visuel : `Progress` (octets, fichiers, fichier courant, état) existe ; `book::displayed` garde le personnage du rôle tant que `ready()` est faux. L'écran lit ces champs : **à brancher** (section 12).
6. Changement de rôle, départ, reconnexion : règle existante (2.7).

Test sans réseau, `crates/skinshare/tests/wire.rs` : A (skin de 6 fichiers dont 3 dans un « pack hébergé ») n'envoie que **3** fichiers ; B, qui a le jeu, ne fait **aucun** plan ni lecture ; C, qui n'a rien, reçoit les 6, dont 3 lus **dans le pack** (`hosted_served` = leur taille exacte) et 3 du cache, tous vérifiés par hash ; un récepteur dont le chemin existe avec un autre contenu ne demande que ce fichier.

## 9. Comment les packs hébergés sont réellement stockés, et comment on lit un fichier dedans

Un pack est un **`.xpk` monolithique** (ZIP, une entrée par fichier, chacune compressée seule en zstd (méthode 93) ou stockée ; docs/tech/pack-format.md) : **un seul objet R2** par pack et par version (`xpk/<version>/...`), lu par plages (`files.js`). Les fichiers du jeu sont des entrées `fight/game/...` ou `common/game/...` (privé seulement : l'archive publique n'en a pas).
**Le format permet déjà la lecture partielle, sans le modifier** : le répertoire central donne pour chaque entrée la taille stockée (`csize`), la taille d'origine (`size`), la méthode et le début des données (`Entry::data_start()` : en-tête local de 30 octets + nom, sans champ extra, toujours le cas pour nos archives). Un fichier = **une plage** `[offset, offset + csize)` de l'objet.
Les alias (octets identiques stockés une fois) sont résolus à la construction de l'index : la table porte l'emplacement de l'entrée réellement stockée.
La décompression (zstd) n'est **pas** faite dans le Worker (pas de décodeur zstd dans les Workers, budget CPU de 10 ms de la formule gratuite) : le Worker renvoie les octets **tels que stockés** avec `x-skin-codec: stored|zstd` et `x-skin-size` ; le client décompresse (le décodeur `ruzstd` est déjà dans l'app, natif et wasm), puis vérifie le SHA-256 et la taille. Coût : un peu plus d'octets que décompressé jamais (zstd est plus petit), et aucun CPU côté Worker. Une plage cliente `Range` ne s'applique pas à un fichier hébergé (réponse entière, au plus 8 Mio, souvent moins de 1 Mio) ; le client garde le fichier en mémoire pour sa reprise.

## 10. Choix de l'index : (a) un fichier d'index par pack sur R2 (choisi)

Format : `{ v, pack, version, archive, files: { "<sha256>": { offset, stored, size, method } } }`, produit par `xivsim-cli pack skin-index <pack>.xpk` (`crates/cli/src/skinindex.rs`, à partir du répertoire central de l'archive ; seuls les `game/chara/**` aux extensions admises). Déposé à côté de l'archive (`<clé>.skinidx.json`) et nommé dans `manifest.json` par `skin_index` ; le Worker (`cloudflare/src/skinpacks.js`) le garde 10 min en mémoire.

| Critère | (a) fichier d'index par pack sur R2 | (b) D1 ou SQLite du Durable Object |
|---|---|---|
| Formule gratuite | 1 lecture classe B par pack et par 10 min et par isolat ; 0 écriture ; ~70 octets par fichier (chara_8.0 : environ 160 Kio) | D1 : 5 M lignes lues / jour, 100 k écrites / jour ; DO : 100 k requêtes / jour déjà partagées avec le relais |
| Remplacer un pack | la nouvelle archive a sa clé et son index ; le manifeste pointe dessus, l'ancien index sort de la mémoire au rafraîchissement : **rien à supprimer** | il faut effacer les lignes de l'ancienne version (transaction, risque d'orphelins), et en insérer des milliers (écritures comptées) |
| Coût par requête | recherche en mémoire, aucune requête DO ni D1 | une lecture D1 ou une requête DO par plan |
| Ressource nouvelle | aucune | une base D1 à créer |
Raison : l'index est **dérivé de l'archive**, immuable comme elle ; le garder avec elle évite toute synchronisation et toute écriture. **Limite** : un nouvel isolat relit chaque index (quelques centaines de Kio) ; avec beaucoup de packs hébergés (>100 Mio d'index) il faudra D1.

## 11. Limites, conformité et sanctions (valeurs par défaut À VALIDER par l'utilisateur)

### 11.1 Limites

| Limite | Valeur par défaut | Où | Réglage |
|---|---|---|---|
| fichier | par type : 8 Mio (`mdl`, `tex`), 2 Mio (`sklb pap cmp stm pbd atch`), 1 Mio (autres) ; au plus 8 Mio | `FileKind::max_size`, `Limits::max_file` | `SKIN_MAX_FILE_B` |
| skin (total) | 64 Mio, 400 fichiers (mesuré : 13-15 Mio, 75-85 fichiers) | `Limits` | `SKIN_MAX_APPEARANCE_B`, `SKIN_MAX_FILES` |
| joueur / adresse / session et par heure | 128 / 256 / 512 Mio | index SQL | `SKIN_PLAYER_HOUR_B` etc. |
| description | 16 Kio | `Limits` | |
| tolérance de fin de fichier | 64 octets | `guard::TRAILING_TOLERANCE` | |
Taille annoncée au-dessus de la limite : refusée au plan (413) **avant** tout envoi. Flux plus long que l'annonce : coupé (le `PUT` porte `content-length` qui doit égaler la taille réservée ; R2 refuse un corps d'un autre hash ; le récepteur refuse tout octet de plus). **Un skin converti par `tools/skinfit`** : second profil, section 11.5 (mesuré : 25 fichiers, 8 à 9 Mio, bien sous les 64 Mio).
Flux plus long que l'annonce, deux défenses, toutes deux testées : le client demande au plus ce qui manque (`Downloader::fetch`) et abandonne l'apparence au premier morceau qui dépasse (`LargerThanAnnounced`, malveillant ; `tests/wire.rs`, un serveur qui ne s'arrête jamais : au plus 6 lectures) ;
le Worker passe le corps du `PUT` dans un flux borné (`boundedBody`) qui coupe à l'arrivée du premier octet de trop, avant R2 (test : la source n'est pas lue jusqu'au bout, rien n'est stocké, bannissement immédiat). Un corps plus court que `content-length` est une coupure (408), jamais une sanction.
Bombe de décompression d'un fichier servi depuis un pack (codec `zstd`) : `unpack::unpack` lit le décodeur à travers une limite de `annoncé + 1` octets et une fenêtre bornée au plafond ; la taille annoncée n'est jamais allouée d'avance (`Vec::with_capacity` au plus 1 Mio) ;
une trame de 160 Ko qui produirait 5 Go s'arrête au plafond (`Reason::Bomb`, malveillant), un en-tête qui demande 2 Gio de fenêtre est refusé. Côté Worker (qui ne décompresse jamais) : une entrée d'index de pack qui promet plus de 8 Mio décompressés, ou un `stored` de plus de 8 Mio, n'est pas servie.

### 11.2 Conformité d'un fichier reçu (`skinshare::guard::check_file`, TOUJOURS côté client avant usage ; côté Worker : taille, extension, magie, hash)

Dans l'ordre : chemin normalisé (`valid_path`) ; extension admise ; taille annoncée <= plafond du type ; flux plus long que l'annonce (malveillant) ; plus court = **coupure réseau, aucune sanction** ; magie exécutable / archive quelle que soit l'extension (PE `MZ`, ELF, Mach-O, `#!`, wasm, lnk ; zip, 7z, rar, cab, OLE/msi, gzip, bz2, xz, zstd) ; SHA-256 ; magie du format ; **analyse complète** par un `Analyzer` (le lecteur borné de `xivformats`, fourni par l'app : il rend le nombre d'octets expliqués) ; octets en trop au-delà de la tolérance (rejet, **ban** si le surplus porte une magie exécutable / archive). `Downloader` applique ce contrôle avant d'écrire dans le cache (`with_analyzer`, `violation()`).
Manifeste : chemins de personnage seulement (`check_manifest`) ; fichier ou hash hors du manifeste annoncé (`check_referenced`, `Ledger::report_stray`).
Défense en profondeur : rien de reçu n'est exécuté ni chargé comme bibliothèque ; le cache nomme ses fichiers **par leur hash** (jamais le nom fourni), aucune extension exécutable sur disque ; le Worker sert `application/octet-stream`, `nosniff`, `content-disposition: attachment` ; les skins ne portent ni script ni shader (matériaux = paramètres).

### 11.3 Échelle de sanctions (`guard::Ledger`, `Policy`)

| Cas | (a) shoot | (b) flag | (c) ban |
|---|---|---|---|
| toute non-conformité | skin entier rejeté et purgé du cache (`guard::purge`), personnage par défaut pour tous | événement `Flag { qui (condensé), hash, raison, date }`, journal serveur et ligne à l'hôte (en/fr/de/ja : **à brancher**) | au `N`-ième (défaut **3**), 24 h, mémoire 7 jours |
| taille annoncée dépassée, chemin sortant, exécutable / archive (même renommé), données cachées exécutables, hash hors manifeste, manifeste non-personnage, bombe | idem | idem | **immédiat**, 24 h ; dépôt de fichiers : au 3e hash hors manifeste, nommé `DropBox` |
| coupure réseau, hash partiel, plafond de débit | rien | rien | rien (`is_transport_fault`) |
L'hôte peut aussi exclure le joueur par la fonction d'exclusion existante. À décider : **N**, **durée du ban**, **mémoire des fautes**.

### 11.4 Identité (honnêteté)

Il n'y a pas de compte. Ce qui est stable : le jeton de session du site (cookie signé après l'authentification du site), l'identifiant d'installation choisi par le programme (aléatoire, local), le pseudo (libre), le code de session. `Identity::derive(sel, [identifiant d'installation, jeton de session, condensé de l'adresse])` est un condensé salé de 16 octets : **aucune adresse IP en clair**, au plus le condensé salé qui existe déjà (`addressHash`). Contournable : un nouvel identifiant d'installation, un nouveau cookie (nouvelle connexion au site), une autre adresse ; seule l'**authentification du site** (le verrou à mot de passe) borne le tout, et l'exclusion par l'hôte reste la sanction qui ne se contourne pas dans la session. Le ban n'est donc qu'un frein, pas une preuve. À décider : la clé (cookie du site seul, ou cookie + identifiant d'installation).
Le registre côté serveur existe maintenant : section 11.6.

### 11.5 Second profil : un skin converti par `tools/skinfit` (`crates/skinshare/src/skinprofile.rs`)

Le premier profil (11.1 à 11.3) valide les fichiers du jeu sous `chara/`. Un skin converti est autre chose : un dossier de fichiers **relatifs à sa racine** (mesure : 25 fichiers, 8 à 9 Mio : 1 `.glb` d'environ 4,6 Mio, 21 `.png`, 2 `.json`, 1 `.toml`).
Les deux profils ne se mélangent pas (un manifeste d'un profil dont un chemin est de l'autre est refusé). Rien n'est décodé ni exécuté : chaque analyse est un lecteur borné écrit pour l'occasion.

| Élément | Règle |
|---|---|
| chemin (`valid_skin_path`) | relatif, ASCII `[A-Za-z0-9_.-/]`, pas de `/` initial, de segment vide / `.` / `..` / caché, pas de `\`, de lecteur ni de schéma ; 8 niveaux, 160 octets ; extension `glb png json toml` en minuscules |
| manifeste (`check_skin_manifest`) | 1 à 64 fichiers, **exactement un `.glb`**, 64 Mio au total, aucun chemin deux fois (casse comprise : un disque Windows les fondrait) |
| plafonds par type | `glb` 8 Mio, `png` 8 Mio, `json` 1 Mio, `toml` 64 Kio (mesuré : glb 4,6 Mio, le reste bien en dessous ; à relever après mesure d'un vrai skin : `SkinKind::max_size`, et `kindMax` côté Worker) |
| ordre du contrôle (`check_skin_file`) | chemin, extension, taille annoncée, flux plus long (malveillant) / plus court (coupure, rien n'est compté), magie exécutable ou archive quelle que soit l'extension, SHA-256, magie du format, analyse complète |
| `glb` | magie `glTF` + version 2 ; en-tête = longueur exacte du fichier ; un bloc JSON (1 Mio au plus) puis au plus un bloc BIN, longueurs multiples de 4, **les deux couvrent exactement le fichier** (octets en trop = `TrailingData`, `TrailingExecutable` s'ils cachent un exécutable / une archive) ; un seul tampon sans `uri`, couvert par le BIN ; vues dans le tampon, accesseurs dans leur vue (produits en `u64` avec dépassement contrôlé), pas d'accesseur épars ; références (maillages, matériaux, nœuds, peaux, scènes) dans les bornes, arbre de nœuds sans deux parents ni cycle ; ni animations ni caméras ; `extensionsRequired` vide, `extensionsUsed` dans une liste de trois extensions inoffensives |
| références du `glb` | **aucune URI externe** : tout texte contenant `://`, commençant par `//` ou par `http: https: ftp: file: data: javascript: vbscript: blob: about: mailto: ws: wss: smb: res:` (sans espace : une phrase d'avertissement n'en est pas une) est refusé (`Unreferenced`, malveillant) ; `data:` jamais accepté ; une image du `glb` n'existe que par un nom relatif présent dans le manifeste, `.png` (image enfouie dans le tampon : refusée) ; les chemins de texture du matériau générique (`*_PngCachePath`, relatifs à `cache/`) doivent nommer un PNG du manifeste |
| script / shader | une clé dont le nom contient `script`, `shader`, `exec` ou `command` est refusée (`Executable`, malveillant), à la seule exception de `ShaderPackage` valant exactement `xivsim_generic` (le matériau générique du moteur). Aucun shader, aucun script n'est jamais fourni par un skin |
| `png` | signature ; suite de blocs valide jusqu'à `IEND` (CRC-32 vérifié, `IHDR` d'abord, `PLTE` avant les données, `IDAT` contigus, blocs critiques inconnus refusés) ; **dimensions bornées d'après l'en-tête seul, avant tout décodage** : 8192 de côté, 4096 x 4096 pixels, taille décodée au plus un RGBA8 de 4096 x 4096 (`Bomb`, malveillant) ; une image dont les données sont plus petites que ce que le meilleur taux zlib (1032:1) permet pour ses pixels est aussi une bombe ; seuls des blocs auxiliaires fixes et petits (`gAMA cHRM sRGB sBIT pHYs tRNS bKGD tIME`), jamais de texte, de profil ni d'EXIF (charges libres) ; **rien après `IEND`**, pas de tolérance |
| `json` | 1 Mio ; analyse stricte (`serde_json`), profondeur 24 contrôlée AVANT l'analyse, 200 000 valeurs, texte de 4096 au plus, tableau de 100 000 au plus, clé de 256 ; objet au sommet ; `<Nom>_blob.json` : `GenderRace` entier 0 à 10000, `Skeleton` objet, `Models` / `Attaches` tableaux de 256 au plus, `SkinFit` objet, `SharingAllowed` booléen ; `report.json` : `warnings` liste de textes ; champs inconnus tolérés mais bornés comme ci-dessus |
| `toml` | 64 Kio ; UTF-8, analyse stricte (crate `toml`, pure Rust, wasm), profondeur 24 contrôlée avant, 5000 valeurs, texte de 512 ; pour `index-snippet.toml` : une seule table `[player."<id>"]` avec `folder` relatif sans `..`, `race` de la forme `cNNNN` |

Aucun IDAT n'est inflaté : les dimensions et le taux borné suffisent à ce que le décodeur du moteur (qui a ses propres limites) ne reçoive pas une bombe. Mesure : la sortie réelle de `skinfit` (bonhomme d'essai sur le squelette d'une race) passe entièrement ce profil (vérifié avec un programme jetable, supprimé).
Raisons : on n'ajoute aucune valeur à `guard::Reason` (le numéro postcard d'un genre ne bouge jamais, 2.6) ; URI externe = `Unreferenced`, script / shader = `Executable`, bombe d'image = `Bomb`, longueur du BIN fausse = `ParseFailed`.
Le Worker accepte les quatre genres par la taille et le début de fichier seulement (son temps de calcul ne permet pas l'analyse) ; **c'est le client récepteur qui fait l'analyse complète**, comme pour le premier profil.

**Droit d'auteur : le partage d'un skin converti est une décision de son auteur, pas technique.** Un skin converti vient d'un modèle tiers dont la licence peut interdire la redistribution (c'est le cas des deux modèles d'essai de l'utilisateur : ni portage, ni modification, ni redistribution).
Le manifeste du skin (`<Nom>_blob.json`) porte donc un champ **`SharingAllowed`** (booléen, au sommet de l'objet) : « le partage avec les autres joueurs est autorisé ». **Faux par défaut pour un skin converti** : absent, `false`, autre qu'un booléen `true`, manifeste illisible, ou plusieurs `_blob.json` (ambigu) = le skin **reste local**, les autres joueurs voient le personnage par défaut du rôle.
`skinprofile::may_share(manifeste, lecture)` rend `Sharing::Allowed` ou `Sharing::LocalOnly(raison)` ; l'envoi doit l'appeler AVANT d'annoncer le skin et ne rien annoncer ni envoyer sinon. Champs facultatifs voisins, informatifs et bornés : `License`, `Author` (textes courts).
Ce champ est **lu** par `skinshare` ; son **écriture** par `tools/skinfit` (une option `--share-allowed` ou équivalent, jamais `true` sans que l'utilisateur l'ait demandé) reste à faire, ailleurs.

### 11.6 Registre de sanctions côté serveur (`cloudflare/src/skinledger.js`, dans le Durable Object `SkinIndex`)

Le jumeau de `guard::Ledger`, dans la même base SQLite que l'index (tables `strike`, `ban`, `stray`, `journal`). Toujours derrière `SKIN_SHARE="1"`.

| Point | Règle |
|---|---|
| identité | condensé salé de 16 octets (`identityKeys` : même construction que `Identity::derive`) de l'identifiant d'installation (`player` du plan, signé dans le grant, donc non usurpable par le `PUT`) et, en plus, de l'adresse. Le sel est le secret déjà prévu (`SKIN_SECRET`, à défaut `COOKIE_SECRET`), séparé par un préfixe ; **aucune adresse en clair** n'est stockée ni journalisée (testé). `SKIN_BAN_BY_ADDRESS="0"` retire la clé d'adresse (réseau partagé) |
| ce qui compte | à l'envoi (`PUT`) : corps plus long que l'annonce (malveillant), début exécutable ou archive (malveillant), SHA-256 faux (faute simple), début de fichier faux (faute simple) ; au plan : taille annoncée au-dessus des plafonds (faute simple, après preuve d'une session en vie) |
| ce qui ne compte JAMAIS | coupure (corps plus court que `content-length` : 408 `incomplete`), flux source qui casse, panne du stockage (502), limite de débit, quota, session absente, jeton expiré : `is_transport_fault` côté client, ces cas n'appellent pas le registre côté serveur (testé 5 fois de suite : ni journal, ni ban) |
| échelle | (a) tout manquement : le skin est abattu (réservation et objet de la requête purgés ; pour un manquement qui bannit, **toutes** les réservations du joueur et les fichiers qu'il a terminés dans l'heure `SKIN_PURGE_WINDOW_S` partent aussi, du cache R2 comme de l'index) ; (b) tout manquement est journalisé ; (c) ban **immédiat** pour les cas malveillants (`isMalicious`, même liste que `Reason::malicious`), sinon au N-ième manquement dans la mémoire |
| réglages | `SKIN_BAN_AFTER` (défaut **3**), `SKIN_BAN_SECS` (86400), `SKIN_STRIKE_MEMORY_S` (604800), `SKIN_DROPBOX_AFTER` (3), `SKIN_JOURNAL_MAX` (500 lignes, les plus récentes), `SKIN_PURGE_WINDOW_S` (3600) |
| refus d'un banni | `POST /skin/plan` en mode `put` : 403 `{"error":"banned","banned_until":<s>}` avec `retry-after` ; le `PUT` : même réponse (cache d'isolat, aucun appel Durable Object) et, si le ban tombe entre le plan et la fin du `PUT`, le `commit` le refuse et l'objet est supprimé. **La lecture reste ouverte** (mode `get`, `GET`) : un banni peut regarder les autres |
| journal | `GET /skin/journal?limit=N` (500 au plus) : `{v, journal:[{who, hash, reason, detail, at, bannedUntil, strikes}]}`, du plus récent au plus ancien. **Derrière le verrou du site** (la ligne de `index.js` appelle `authed` avant `skinJournal`) et derrière `SKIN_SHARE` ; hors verrou : 401. Aucune adresse, aucun contenu |
| coût | un ban ou une faute = une transaction de ~10 lignes ; une requête de plus pour un envoi normal : aucune (la vérification d'un ban tient dans l'appel du plan et du `commit` existants) |

Limites : l'identité se contourne (nouvel identifiant d'installation + autre adresse) ; seul le verrou du site et l'exclusion par l'hôte bornent vraiment. Le grant porte désormais le joueur : **le `PUT` doit envoyer l'en-tête `x-skin-player`** (le même identifiant que le plan) ; le transport HTTP du client (non écrit) doit le faire.
Corrigé en chemin : un objet qui atterrit dans R2 après que sa réservation a disparu (bannissement entre-temps) n'est plus orphelin (`orphan`) ; le test de grant falsifié retournait parfois le dernier caractère d'un MAC en base64 (bits de bourrage : même valeur décodée), il change maintenant le premier.
Non testé sur le vrai service : `FixedLengthStream` (utilisé quand il existe, sinon le flux borné seul : R2 demande une longueur connue), le comportement des erreurs de R2 sur flux coupé.

## 12. Ce qui reste à faire (non fait dans ce lot)

1. **Session** (`crates/session`) : trames `ClientMsg::Skin` / `HostMsg::Skin`, capacité `skin/1`, `HostBook` dans `Host` (section 6.1).
2. **App** : `Analyzer` sur les lecteurs de `xivformats` (il rend les octets expliqués), `SkinTransport` HTTP (décompression `x-skin-codec`), calcul du manifeste depuis `HumanFiles`, couches de lecture (jeu, `packs/*/game`), cache local, `book::displayed`, `local_look.rs`.
3. **Interface** : une ligne de progression dans le salon, textes en/fr/de/ja ; ligne de flag pour l'hôte.
4. **Exécution réelle** : deux instances (hôte + client, 8 sièges avec bots) avec capture et journal de progression.
5. **Worker** : ~~registre de sanctions~~ (fait, 11.6) ; reste la mesure de la consommation réelle.
6. **Skins convertis** (11.5, fait : le profil, le champ `SharingAllowed`, les quatre genres côté Worker) ; reste à brancher : `Uploader` / `Downloader` / `MemServer` sur les genres `glb png json toml` (aujourd'hui `PlanFile.kind` est le `FileKind` du jeu), `may_share` avant toute annonce, `check_skin_file` côté récepteur, l'en-tête `x-skin-player` du transport HTTP, `unpack::unpack` sur la réponse `x-skin-codec` d'un fichier hébergé, la ligne de journal des flags dans l'interface de l'hôte, **l'écriture de `SharingAllowed` par `tools/skinfit`** (jamais `true` par défaut), la lecture du skin partagé par le moteur (chemins relatifs, hors du dossier du jeu).

## 12 bis. Lot 3, étape 1 : la session est branchée (10/12/2026)

Fait (commit « session: skin/1 frames ») : `ClientMsg::Skin(Vec<u8>)` et `HostMsg::Skin(Vec<u8>)`, **dernières** variantes (les numéros postcard des autres ne bougent pas, `PROTOCOL_VERSION` reste 5). `Host` possède un `HostBook`
(`HostConfig::skin_share`, vrai par défaut) : `Welcome.host_app_version` porte `skin/1` seulement s'il est actif ; le `Hello.app_version` de `Client` le porte toujours ; l'hôte rejoue les annonces à l'arrivant capable (`join`), relaie `PlayerSkin` / `Uploaded` / `Cleared` aux seuls pairs capables, annonce `Cleared` au départ.
`Client::skin_capable()`, `send_skin()` (rend faux et n'envoie rien si l'hôte n'a pas annoncé la capacité), `take_skin()` (boîte de 128 trames au plus). Trame non décodable d'un client : abus compté ; trame inconnue ou d'un autre protocole : ignorée.
Nouveau genre 7, `SkinMsg::Flag { player, manifest_id, reason }` (client -> hôte) : un spectateur dont le contrôle (`guard::check_file`) a refusé l'apparence d'un joueur le signale ; l'hôte, si `manifest_id` est bien celui qu'il tient, renvoie le joueur à l'apparence par défaut pour tous (`Cleared`) et garde le rapport
(`Host::take_skin_flags()`, une fois par spectateur et par apparence). Limite : un spectateur menteur peut renvoyer un joueur au personnage par défaut ; l'hôte voit qui a signalé. `guard::Reason` est maintenant sérialisable.
Compatibilité testée (`crates/session/tests/session.rs`, module `skin_frames`) : hôte nouveau + client ancien (Hello sans capacité : aucune trame d'apparence reçue, aucune erreur, sa propre trame `Skin` ignorée) ; client nouveau + hôte sans la capacité (rien envoyé, aucune erreur) ; retardataire capable (annonce rejouée) ; signalement d'un spectateur.
Pas encore fait : la reconnexion d'un joueur (nouvel identifiant de client) demande que l'app réannonce son apparence ; sanctions `Ledger` côté hôte (exclusion automatique) ; tout le reste de la section 12.

## 13. Au déploiement (rien n'est fait ; l'utilisateur approuve chaque étape)

1. Créer le bucket privé `xivsim-skins` et la migration `SkinIndex` (section 3.5) ; `SKIN_SHARE = "1"` et le secret `SKIN_SECRET`. **Le registre de sanctions n'a besoin d'aucune ressource de plus** (mêmes tables SQLite du même objet, créées à la première requête) ; réglages facultatifs : `SKIN_BAN_AFTER`, `SKIN_BAN_SECS`, `SKIN_STRIKE_MEMORY_S`, `SKIN_DROPBOX_AFTER`, `SKIN_JOURNAL_MAX`, `SKIN_PURGE_WINDOW_S`, `SKIN_BAN_BY_ADDRESS`. Les lignes déjà dans `index.js` (la route du journal) ne servent que si `SKIN_SHARE="1"`.
2. Pour chaque pack hébergé (`chara_8.0`, `dsr`, `tea`, autres) : `xivsim-cli pack skin-index <pack>.xpk`, envoyer `<clé>.skinidx.json` à côté de l'archive, ajouter `skin_index` (clé de l'index) à l'entrée du pack dans `manifest.json`. Au remplacement du pack : nouvelle archive + nouvel index, ancien index supprimé avec l'ancienne archive (quota R2 de 10 Go).
3. Quotas gratuits consommés : par plan, 0 requête DO si tout est hébergé, sinon 2 à 3 ; 1 lecture classe B par index et par isolat toutes les 10 min ; 1 lecture classe B par fichier lu dans un pack ; aucune écriture pour les fichiers hébergés.
4. Vérifier sur le vrai service : l'option `sha256` de R2 ; la lecture d'une plage dans un `.xpk` ; la consommation DO ; **le comportement d'un `PUT` dont le corps dépasse `content-length`** (`FixedLengthStream` + flux borné, 11.6) ; la lecture du journal (`GET /skin/journal`, connecté au site) ; qu'un ban se lève bien à l'expiration.
5. Avant d'ouvrir le partage à des inconnus : décider N, la durée du ban, la mémoire des fautes (11.3) et si l'adresse entre dans l'identité (11.6) ; relire les valeurs par défaut des plafonds du second profil (11.5) sur un vrai skin ; le champ `SharingAllowed` doit être écrit par l'outil de conversion, sinon aucun skin converti n'est jamais partagé (c'est voulu).

## 14. Lot 4 (09/12/2026) : première exécution réelle, en local seulement

Tout ce qui suit a tourné contre des adresses locales : un relais local (`xivsim-server`), le serveur de test `tools/skin-test-server/server.mjs` (le code du Worker `cloudflare/src/skin*.js` sur `node:sqlite`, bucket en mémoire qui vérifie le SHA-256, toute session bien formée comptée vivante ; options `--port`, `--delay-ms N` (lien lent), `--corrupt K` (les K premiers fichiers lus reviennent altérés), `--pack f.xpk --pack-index f.skinidx.json` (pack hébergé, **non essayé**) ; `/__ctl/stats` rend les compteurs), un hôte et un client du sim natif. Aucun déploiement, aucune ressource Cloudflare, aucun envoi R2.

### 14.1 Relancer l'essai
1. `node tools/skin-test-server/server.mjs --port <libre>` ; relais `xivsim-server.exe 127.0.0.1:<libre>` ; `tools\env.ps1` chargé (jeu en lecture seule).
2. Hôte : `xivsim.exe --pack packs/tea --phase 1 --host --nick Hoster --seat r1 --server ws://127.0.0.1:<relais> --background --exit-after 40 --session-code-file <f> --cam-on m1 --cam-dist 6 --immortal-players --immortal-bots --shot 3.5:<avant.png> --shot 16:<apres.png>`.
3. Client : `--join <code> --direct --nick Waju --seat m1 --server ws://127.0.0.1:<relais> --background --exit-after 30`, avec **un `APPDATA` temporaire par instance** et `XIVSIM_NO_CHARA_PACK=1`, `XIVSIM_SKIN_SERVER=http://127.0.0.1:<serveur de test>` pour les deux. L'apparence du client = une bibliothèque synthétique dans son `APPDATA` (`xivsim\appearances\<id>.appearance.json` + `library.json` `{"format":"xivsim-appearance-library","version":1,"active":"<id>"}` ; Hyur F, pièces `set 42 variant 1`).
4. Journal : lignes `XIVSIM_SKIN` (annonce, progression à la seconde, bilan « N trouvés chez soi / N téléchargés (octets, lectures, plans) », « mounted », « seats showing a shared look »).
5. Pour voir un vrai téléchargement chez l'hôte : `--game-dir <dossier vide>` côté hôte (il n'a plus que les packs `packs/*/game`). Vider `<APPDATA>\xivsim\skin-cache` entre deux essais (sinon le cache local résout tout : c'est voulu).

### 14.2 Résultats (apparence synthétique : 65 fichiers, 16,2 Mo)
| Scénario | Résultat |
|---|---|
| (a) avant / après chez l'hôte | **prouvé** : avant = personnage par défaut du rôle ; ~3 s après l'arrivée, l'apparence du client est montée sans à-coup ni plantage (`captures/skin-share/host-before.png`, `host-after.png`, non suivies). Annonce à +3 s (stabilisation 1,5 s + construction du manifeste 20 ms), envoi de 65 fichiers en 0,4 s en local, 2 plans |
| hôte qui a le jeu | 65 fichiers sur 65 résolus chez soi, 0 téléchargé, 0 requête |
| hôte sans le jeu | 19 chez soi (packs), 46 téléchargés (12,25 Mo, 47 lectures, 5 plans) ; **rendu identique** à celui fait depuis le jeu |
| (b) fichier corrompu | **prouvé** : un octet altéré une fois = recopié une seconde fois, accepté ; altéré deux fois = `look REFUSED: HashMismatch`, personnage par défaut, ligne de signalement chez l'hôte |
| (c) skin converti sans `SharingAllowed` | **prouvé** sur un dossier écrit à la main (un `.glb` factice + `_blob.json` sans le champ : `skinfit` demande un export de squelette du jeu, non produit ici) : « stays on this machine », zéro requête |
| (d) nouvelle connexion avec un autre rôle | **prouvé** pour un client qui revient avec un autre siège (M1 puis T1) : annonce rejouée, `Cleared` au départ, l'apparence suit le siège, aucun fichier renvoyé (seulement un plan). **Non prouvé** : changer de siège sans se reconnecter (le script d'entrée `J / PageDown / J` n'a rien déclenché dans la fenêtre cachée) |
| (e) client ancien | **non prouvé en vrai** : l'exe ancien (04/12) et le cli ancien ne lisent plus les packs actuels, même allégés. Reste couvert par `crates/session/tests/session.rs` (module `skin_frames`, verts) |
| relais sans cache (`XIVSIM_SKIN_SERVER` absent, relais local) | l'envoi recevait un 404 non JSON et affichait « upload failed: not found » ; **corrigé** (`map_error` : un 404 qui n'est pas l'erreur du Worker = pas de cache ici, désactivé sans erreur) |

Interface : une ligne dans le panneau Encounter, sous la ligne de session (`ui/fight/hud.rs`, clés `ui-skin-up`, `ui-skin-down`, `ui-skin-flag`, en/fr/de/ja) : envoi (fichiers, Mo), réception (fichiers, déjà ici, Mo), signalement vu par l'hôte (qui, raison). Captures `line-upload.png`, `line-download.png`, `line-flag-host.png` (`--delay-ms 400`).

### 14.3 Solo
Sans session (`solo.net` absent) `skin_step` sort avant `build_cfg` : ni requête, ni fil, ni dossier. Mesuré : un combat solo de 14 s, 0 ligne `XIVSIM_SKIN`, aucun dossier `xivsim` créé dans l'`APPDATA` temporaire. Une comparaison octet pour octet avec l'état d'avant les commits n'a pas été possible (deux captures solo consécutives du même exe diffèrent déjà) ; non faite.

### 14.5 Skin converti en multi : essai du lot 5 (voir section 15)
Mêmes outils (serveur de test, relais local, hôte + client, `APPDATA` distincts, `XIVSIM_NO_CHARA_PACK=1`), sans le dossier du jeu (un skin converti n'en a pas besoin) ; le client est lancé avec `--appearance-skin <dossier>` ; l'hôte a 8 sièges (7 bots + lui).

## 15. Lot 5 (09/12/2026) : rejoindre avec un skin converti

### 15.1 Choisir son skin (natif)
Un skin converti est une **apparence de la bibliothèque** comme les autres : un enregistrement ordinaire (Hyur par défaut) portant la clé de premier niveau `XivsimSkin` = `{"folder": "<16 hex>"}` ; un ancien programme la garde telle quelle (champs inconnus conservés) et affiche le personnage par défaut. Les fichiers sont copiés sous `<APPDATA>\xivsim\skins\<16 hex>\` (l'identifiant est le début du condensé du manifeste : deux imports du même skin = un seul dossier). Nom, renommage, « utiliser celle-ci » et suppression = la bibliothèque (`Library::create / rename / set_active / delete`) ; la suppression d'un skin enlève ses fichiers quand plus aucune entrée ne les utilise.
Code : `crates/app/src/game/skinshare/folder.rs` (`import`, `delete`, `chosen`, `check_folder`). Ligne de commande : `xivsim --import-skin <dossier de sortie de skinfit> [--skin-name <nom>]` (vérifie, copie, affiche l'identifiant), `--delete-skin <id>`, et pour un essai sans rien écrire `--appearance-skin <dossier>` (lu sur place, vérifié comme un import). Seuls les fichiers du skin sont pris : le `.glb`, `*_blob.json`, `index-snippet.toml` et `cache/**/*.png` (pas `review/`, pas `report.json`).
**Accroche à poser dans l'écran du créateur** (fichier d'un autre agent, non touché) : un bouton « Importer un skin converti » qui choisit un dossier et appelle `skinshare::folder::import(dossier, nom)` puis rafraîchit la liste ; les actions existantes de la liste (renommer, utiliser, supprimer) suffisent, sauf la suppression qui doit appeler `skinshare::folder::delete(id)` pour une entrée dont `skin_dir_of` est `Some`. **Web** : non fait. Un skin pèse 7 à 9 Mo : au-dessus des ~5 Mo de `localStorage` ; il faudrait IndexedDB et un sélecteur de fichiers. Le navigateur REÇOIT et affiche déjà les skins des autres (cache en mémoire).

### 15.2 Affichage
`actors/converted.rs` : un skin devient `[player."skin-<n>"]` de l'index du paquet (la table de son extrait d'index réduite aux clés connues, `skinload::player_table_of` : `race`, `job`, `gender_race`, `anim_folder`, `source`, `weapon_sets`, listes de clips `.pap` en chemins `chara/` normalisés ; le dossier est toujours celui du récepteur, jamais celui de l'extrait). Son lecteur (`SkinReader`) sert `players/skin-<n>/...` depuis les fichiers du skin (dossier local ou cache des fichiers reçus) et tout le reste (squelette, clips de la race, tables d'attache) depuis le paquet, comme pour les joueurs du paquet : classe, arme et animations du manifeste. La race doit exister dans l'index du paquet (sinon personnage par défaut, avertissement). Le skin suit le **joueur**, pas le siège : au changement de rôle il est gardé tel quel, arme comprise.

### 15.3 Partage
Au premier tour de combat, si le skin a `SharingAllowed: true` : manifeste (profil « skin converti », 17 fichiers pour les deux skins d'essai), annonce, envoi des seuls fichiers manquants (même flux que les apparences du jeu), puis `Uploaded`. Le récepteur télécharge, valide chaque fichier (`check_skin_file`, analyse bornée) puis le skin entier (`check_load`, 15.4), et le monte sur le siège du joueur ; en attendant, le personnage du rôle. Sans `SharingAllowed` : rien n'est annoncé ni envoyé, le joueur se voit avec son skin, les autres voient le personnage du rôle, et la ligne d'état du panneau Encounter le dit (clé `ui-skin-local`, en/fr/de/ja). Sanctions et signalement : ceux des apparences du jeu (un skin refusé par un spectateur : `Flag`, l'hôte le renvoie au personnage par défaut pour tous). La variable d'essai `XIVSIM_SKIN_FOLDER` est **retirée** (remplacée par `--appearance-skin`).

### 15.4 Plafonds de charge de rendu (`skinshare::skinload`, VALEURS PAR DÉFAUT À VALIDER PAR L'UTILISATEUR)
Mesures des deux skins réels : Madoka (barde) 59 581 sommets, 97 806 triangles, 45 matériaux, 207 os, textures décodées 34 Mio, hauteur 1,49 m (2,21 m avec l'arc, qui descend sous le sol) ; Mami (machiniste) environ 65 000 sommets, 90 000 triangles, 46 matériaux, 52,5 Mio de textures, 1,62 m.
| Plafond | Valeur | Raison |
|---|---|---|
| sommets | 250 000 | environ 4 fois le mesuré |
| triangles | 400 000 | idem |
| matériaux | 128 | 45 mesuré ; chaque matériau = un appel de dessin |
| os (peaux) | 512 | le squelette d'une race en a ~206 |
| textures décodées en RGBA8, total | 256 Mio | 34 à 53 mesuré ; une texture a déjà son plafond de 4096 x 4096 |
| hauteur (boîte des positions x échelle du manifeste) | 0,5 à 3,5 m | un skin géant ne cache pas l'arène ; la boîte inclut l'arme |
Un skin valide mais trop lourd est refusé par le récepteur comme une non-conformité simple (`ParseFailed`, détail `load: ...`, pas de bannissement) et signalé ; l'émetteur applique la même vérification avant d'annoncer (un skin que les autres refuseraient n'est pas envoyé). Positions sans `min`/`max` (obligatoires en glTF) : refusé, la hauteur ne se mesure pas. Rien n'est décodé pour ces mesures (JSON du glb et en-têtes PNG).

### 15.5 Type et version annoncés, apparence 8.0 sans fichiers 8.0 : état réel (lot 6, 09/12/2026)

#### Type et version sur le fil (fait)
`KindTag { kind, format, schema }` (`manifest.rs`) : `kind` 0 = apparence du jeu actuel, 1 = apparence 8.0, 2 = skin converti (`format` = version de son format, 1 aujourd'hui), tout autre code = type d'un programme plus récent ; `schema` = `MANIFEST_VERSION`. L'**émetteur** le tire de `Appearance::generation()` (octet 26 posé = V8) : 8.0 seulement si l'apparence est V8 **et** a vraiment été dessinée sur la source 8.0 (la description porte les colonnes `Ext26..`) ; une apparence V8 sans fichiers 8.0 est annoncée « actuelle » (le repli `first_26_only` a déjà réduit sa description) avec la note `FALLBACK_NOTE` au journal.
**Où** : en **queue** du corps de `Announce` et `PlayerSkin` (champs `kind`, `#[serde(skip)]`, écrits après le corps positionnel par `encode`, lus par `decode` avec `take_from_bytes`). Un ancien pair lit la partie positionnelle et ignore la queue (`postcard::from_bytes`) : testé avec les formes d'avant (`the_announced_type_is_a_tail_that_an_old_peer_ignores...`). Sans queue = « apparence du jeu actuelle » (pour un manifeste de chemins relatifs : skin converti de format 1, le profil suit les chemins). Queue illisible, code ou `schema` inconnus, `format` de skin plus récent = `AppearanceKind::Unknown` : **personnage du rôle + ligne de journal, aucune erreur**, rien n'est téléchargé.
**Hôte** (`HostBook`) : garde le type avec l'annonce (`Player::tag`), le relaie dans `PlayerSkin`, le rejoue aux arrivants (`join`), le rend (`Host::skin_kind_of`) ; contrôle son accord avec le contenu (`AppearanceKind::fits` : « apparence » = chemins `chara/`, « skin converti » = chemins relatifs) : désaccord = `Refused(BadManifest)` + ligne `FlagReport { by_host: true, reason: NotCharacterPath }` (raison existante, malveillante). Le plafond de manifeste d'une apparence 8.0 est élargi des plafonds « hébergé » (`Limits::for_kind`).
**Récepteur** : même contrôle (désaccord = `Flag` à l'hôte, comme tout fichier non conforme) ; type connu = flux ordinaire. **Serveur de fichiers** : `PlanRequest.kind` (JSON `kind: { kind, format, schema }`, optionnel) ; le Worker l'accepte (champ absent = plan d'un ancien programme, sans changement), le journalise (`console.log` « skin plan put type=game80 f0 s1 », sans nom ni adresse ; le texte du type est aussi dans le `detail` d'une sanction), et refuse « apparence » avec des types de fichier de skin et l'inverse (400 `bad_kind`, en mode `put` : sanction `NotCharacterPath`, ban immédiat comme les autres cas malveillants). Un type inconnu n'est pas contrôlé.
**Affichage** : ligne « Looks: Hoster (8.0 appearance), ... » du panneau Encounter (`ui-skin-kinds` et `ui-skin-kind-*`, en/fr/de/ja), vue par tous les joueurs donc par l'hôte ; journal `XIVSIM_SKIN receive ... (type Game80)`, `my look: type ...`, `announce ... type ...`.
Tests : `cargo test -p xivsim-skinshare` (msg : queue, ancien pair, queue illisible, type du futur ; book : conservé, relayé, rejoué, désaccord refusé, type inconnu relayé), `-p xivsim-session` (le type va au pair, l'hôte le garde), `node cloudflare/src/skinshare_selftest.mjs` (groupe « type »), `npm run check` (dry-run).
#### Apparence 8.0 chez un joueur sans fichiers 8.0 (fait)
1. **Le manifeste liste tout ce que l'assembleur lit**, y compris la source 8.0 : le lecteur du personnage local note chaque fichier lu (`Recording`), qu'il vienne du jeu, de la surcouche ou du pack `chara_8.0` ; la mesure ci-dessous le confirme (modèles, textures, matériaux, `human.cmp`, `.eqp`, `.eid`). **Les `.shpk` ne sont pas lus** par l'assembleur (les matériaux nomment `skin.shpk`, `hair.shpk`... mais le moteur dessine avec ses propres shaders WGSL) : ils ne figurent donc pas au manifeste, 0 fichier, 0 octet. Les feuilles `exd/exh` ne sont lues que par le catalogue du créateur, pas par l'assembleur. Aucun chemin hors `chara/` n'est donc nécessaire.
2. **Fichiers non envoyés** : l'émetteur calcule les fichiers de son manifeste que sa couche `pack chara_8.0` détient (même chemin, mêmes octets) : `sourced`. Son plan d'envoi ne les contient **pas** (`Uploader::with_sourced` : ni demandés, ni réservés, ni comptés dans ses quotas), et son `Uploaded` les nomme en queue (`SkinMsg::Uploaded.sourced`, relayé et rejoué par l'hôte, filtré aux hashes du manifeste).
3. **Receveur** : résolution chez soi d'abord (chemin ET hash), puis plan `get` des manquants. Le Worker répond `have` pour tout hash de l'index d'un pack hébergé (lecture partielle du `.xpk`, `x-skin-codec`, décompression et SHA-256 chez le receveur) et rien d'autre n'a droit au plafond hébergé. La surcouche « cache de skins » est le lecteur propre à la figure (`ManifestReader`, pour CE personnage seulement ; les autres personnages ne changent pas).
4. **Repli** (le serveur n'a pas le pack) : les fichiers que le serveur ne donne pas et que l'émetteur a déclarés `sourced` sont **abandonnés** (`Downloader::settle`, pas d'erreur, pas de `Resend` inutile) ; la figure lit sa propre copie du même chemin (le jeu avant 8.0) quand elle existe (`ManifestReader::with_absent`) ; pour une apparence 8.0, la description perd les colonnes `Ext26..55` (`first_26_only` : mêmes octets que la règle de `chara_legacy`) et `FALLBACK_NOTE` est écrite **une fois** par apparence au journal. Un fichier manquant qui n'est pas `sourced` suit le chemin d'avant (`Resend` à l'émetteur).
5. `XIVSIM_NO_CHARA_PACK` coupe aussi la couche `pack chara_8.0` de la résolution (comme la surcouche du dossier du jeu).

**Plafonds** (VALEURS À VALIDER PAR L'UTILISATEUR) : envoi d'un joueur inchangé (8 Mio par fichier, 64 Mio, 400 fichiers : ils ne portent que sur ce que le joueur envoie ; le plan `put` ne contient plus les fichiers du pack). Téléchargement depuis un pack hébergé, **par apparence** : **128 fichiers et 32 Mio** (`Limits::hosted_files` / `hosted_bytes`, Worker `SKIN_HOSTED_FILES` / `SKIN_HOSTED_B`), c'est-à-dire environ 10 fois le personnage mesuré (13 fichiers, 2,6 Mio) ; 8 Mio par fichier (plafond d'entrée d'index de `skinpacks.js`, le plus gros fichier mesuré fait 0,81 Mio ; les textures de corps du pack montent à 2,8 Mio). Ces fichiers n'ont droit qu'au type « apparence » (jeu ou 8.0) ; un skin converti n'a aucune place hébergée. Le Worker applique en deux temps : enveloppe à la lecture du plan (envoi + hébergé), puis partage exact après la consultation des index (`planCaps`) ; l'hôte de session applique l'enveloppe au manifeste d'une apparence 8.0 (`Limits::for_kind`). Si un jour l'assembleur lisait les `.shpk` (217 Mio pour les 13 du pack, jusqu'à 63 Mio le fichier), ni 8 Mio par fichier ni 32 Mio ne suffiraient : un plafond propre aux `.shpk` serait à décider alors.

**Mesure** (personnage de l'essai : Hyur femme, apparence 8.0 synthétique, 4 pièces `set 42`, pack `chara_8.0` complet côté émetteur) :
| | fichiers | octets décompressés |
|---|---|---|
| manifeste total | 59 | 14 715 836 (14,0 Mio) |
| dont source 8.0 (pack `chara_8.0`) | 13 | 2 599 980 (2,5 Mio ; 1 011 735 octets transférés, zstd) |
| dont `.shpk` | 0 | 0 |
| dont jeu actuel (le même chez tout joueur qui a le jeu) | 46 | 12 115 856 |
La source 8.0 : le corps (`c0201b0001_base.tex` 350 Kio), le visage (`f0003` : modèle 810 Kio, 4 textures, 4 matériaux), l'`.eid` de la race, `human.cmp` (187 Kio) et `equipmentparameter.eqp` (24 Kio). **Premier personnage 8.0** chez un joueur sans pack : les 13 fichiers (2,5 Mio, 1,0 Mio sur le fil). **Personnages suivants** : seuls `human.cmp` et `.eqp` (211 Kio, 2 fichiers) sont communs à tous les personnages 8.0, gardés dans le cache local par empreinte (aucune requête la fois suivante) ; le reste dépend de la race et du visage / de la coiffure choisis (un autre visage de la même race ne réutilise que le corps et l'`.eid`). Pas de `.shpk` à télécharger « une fois » : ils ne sont pas lus. La part du jeu actuel (12,1 Mio) est trouvée chez soi par tout joueur qui a le jeu.

**Essai réel** (procédure 14.1 ; serveur de test avec `--pack` et un index de `xivsim-cli pack skin-index` sur un petit pack `chara_t` de 13 fichiers copiés du pack local en lecture seule, dans le dossier temporaire ; hôte avec la source 8.0 et une apparence 8.0 de bibliothèque (le fichier est écrit à la main au format que le créateur écrit : octet 26 posé, couleurs RVB), client Waju avec `XIVSIM_NO_CHARA_PACK=1`, `APPDATA` distincts, 8 sièges dont 6 bots, `--background`) :
| Scénario | Résultat |
|---|---|
| serveur **avec** le pack | l'émetteur envoie 46 fichiers (12,1 Mo) et **aucun** des 13 du pack ; le client en télécharge 13 (1 011 735 octets, 13 lectures `hostedGet`, 1 plan), trouve 46 chez lui ; l'apparence est montée **en 8.0** (cheveux RVB gris-vert comme chez l'hôte) ; `captures/skin-share/hosted-client.png`, `hosted-host.png` |
| serveur **sans** le pack | même envoi ; le client trouve 13 fichiers « non sur le serveur », s'en passe, écrit la note une fois, monte l'apparence avec les 26 premiers octets (les octets de couleur lus comme des index : cheveux roses, c'est ce que dit la note) ; `captures/skin-share/nopack-client.png` |
Dans les deux cas la ligne « Looks: Hoster (8.0 appearance) » est affichée chez le client.

### 15.6 Essai (procédure 14.1, sans dossier du jeu, `--appearance-skin` côté client)
| Scénario | Résultat |
|---|---|
| client + Madoka partageable (`SharingAllowed: true`, copie de travail) | **prouvé** : annonce, envoi de 17 fichiers (7,54 Mo, 2 plans), réception chez l'hôte en 0,9 s, montage `skin-<n>` sur le siège M1, modèle chargé (45 parties, 97 806 triangles), arc et classe barde ; capture `captures/skin-share/share1-after.png` : le skin est vu chez l'hôte. Serveur : 4 plans, 17 écritures, 21 lectures |
| même skin sans `SharingAllowed` | **prouvé** : « stays on this machine », zéro requête, l'hôte voit le personnage par défaut (`local1-after.png`), le client monte `skin-local` chez lui (modèle chargé) |
| skin altéré (serveur `--corrupt 100`) | **prouvé** : `HashMismatch` deux fois sur un fichier, « look REFUSED », signalement chez l'hôte, personnage par défaut |
Limites de l'essai : les captures sont prises côté hôte ; la vue du client sur lui-même est prouvée par le journal (modèle chargé), pas par une image ; l'animation du skin (course, combat) n'a pas été regardée image par image.
### 15.7 Reste (lot 4 et 5)
Pack hébergé factice (`mkpack` + `pack skin-index`, lecture `x-skin-codec`) non essayé ; client ancien en vrai ; changement de siège sans reconnexion ; `skinfit` avec squelette réel ; mesure sur le vrai service. La liste de la section 13 reste la liste de déploiement ; ajouter : le relais hébergé et le cache sont le même Worker (`XIVSIM_SKIN_SERVER` n'est qu'un outil d'essai).

### 15.8 Le créateur et la classe d'un skin converti (12/12/2026)
**Constat de départ** : l'entrée d'un skin est un enregistrement ordinaire (Hyur par défaut) + `XivsimSkin` ; le créateur l'affichait comme un personnage Hyur éditable, et en combat le siège gardait la classe de `party.toml` (le skin n'a pas d'arme à lire pour la déduction du job).
**Créateur, aperçu** : un skin sélectionné est monté dans l'aperçu par le chemin du combat : `folder::check_folder` sur un fil, puis `Models::init` (le paquet donne squelette, clips, tables d'attache), `Models::set_local_skin` (clé `skin-local`) et `request` de cette clé (`ui/creator/preview.rs`, `Pv::skin_job`, `Pv::skin_mode`) ; même `SkinReader`, même table d'index réduite, même arme (`weapon_sets`). L'apparence ordinaire reste construite depuis le jeu (`chara::load_appearance_kept`).
**Créateur, réglages** : pour une entrée marquée (`folder::is_locked`), `Cr::apply` refuse toute action qui modifie un aspect (`Act::edits_look` : onglets, race, clan, genre, champs, objets, teintures, interrupteurs, lunettes, couleurs, fenêtres d'objets / couleurs / images) ; le panneau de droite n'a plus d'onglets : un texte (« skin converti : apparence non modifiable ici », `ui-creator-skin-locked`) et le seul réglage ouvert, **Classe**. La liste de gauche affiche « Skin converti · <classe> » au lieu de race / clan / genre. Renommer, dupliquer, utiliser, supprimer restent ; la suppression passe déjà par `skinshare::folder::delete` (fichiers retirés quand plus aucune entrée ne les utilise).
**Classe, établie d'abord** : le job d'un siège se décide (`actors/seat_jobs.rs`, `docs/tech/pack-format.md` §11) dans l'ordre job forcé par l'apparence (champ de premier niveau `job` du fichier d'apparence, conservé comme champ inconnu), job déduit de l'arme de la main droite, job du rôle (`party.toml`). Une apparence de la bibliothèque PEUT donc porter une classe (`Appearance::job_override`), mais le créateur n'avait aucun réglage pour elle ; le siège (R1) fixe le rôle de la strat.
**Ce qui a été fait** : (a) classe par défaut = `job` de l'extrait d'index (`folder::snippet_class`, Barde pour `madoka_bard`, Machiniste pour `mami_mch`) ; (b) le sélecteur « Classe » du créateur écrit le champ `job` de l'entrée (`folder::set_class`, enregistré tout de suite, sans reconstruire l'aperçu ; choisir la classe de l'extrait ou « aucune » efface le champ) ; (c) en combat, `LocalSkin.job` = choix du joueur, sinon `job` de l'extrait (`converted::class_of_table`), et `seat_jobs::update` le prend comme job forcé du siège PROPRE du joueur, donc partout où `seat_job` est lu : liste d'équipe, nom au-dessus du personnage (`player_label` : « Danseur », « Barde »), icônes de job de la liste d'équipe, des plaques et des cibles.
**Ce que la classe ne change PAS** : la barre d'actions (les `role_actions` du siège dans le pack : Sprint, Anti-recul pour R1), les mécaniques, le rôle, les PV / PM de la liste, l'arme et les animations du skin (elles viennent de son extrait d'index : `weapon_sets`, `anim_folder`). Le faire (barre d'actions de la classe du skin) toucherait la logique de combat et le contenu du pack (`[actions]` par rôle) : non fait, à décider. **Multi** : rien n'est ajouté au protocole ni au manifeste ; un autre joueur voit le skin sur le siège de son pair avec le job du rôle de ce siège (`figure_of_seat` n'a pas de job pour un skin reçu), et la classe choisie n'est vue que par son propriétaire. Un ancien programme relit la bibliothèque sans perte (`XivsimSkin` et `job` sont des champs inconnus conservés) : test `an_old_library_entry_is_read_back_and_the_class_is_kept_as_an_unknown_field`.
**Taille (point facultatif, NON FAIT)** : un curseur demande, pour rester identique créateur / combat, un facteur gardé dans `XivsimSkin` (`"scale"`), multiplié dans `ModelAssets.scale` à la réception du modèle `skin-local` (`receive_models`), plus un patch à chaud de l'instance de l'aperçu (comme `patchable` pour les apparences du jeu), un contrôle de plage (plafond de hauteur 0,5 à 3,5 m de 15.4), une commande `Ctl` + clés en/fr/de/ja : environ 100 à 150 lignes et des tests. Les autres joueurs verraient 100 % (la taille n'est pas dans le manifeste ; la mettre sur le fil changerait le protocole). À faire si l'utilisateur le veut.
**Vérifié** (sans fenêtre, `--background`, `APPDATA` temporaire, bibliothèque de deux skins d'essai importés) : `captures/creator/skin_after_bard.png` (créateur : le skin sélectionné montre la figure du combat avec son arc dans le dos, panneau de droite verrouillé + Classe BRD), `skin_locked_fr.png` (mêmes après `race`, `field`, `tab`, `hat` envoyés : rien ne change), `skin_class_dnc.png` (classe DNC, liste « Skin converti · DNC »), `skin_combat_dnc.png` (combat R1 : le skin, « Danseur (vous) » dans la liste d'équipe, plaque « Danseur », barre d'actions inchangée). Journal : `XIVSIM_JOBS r1 shows job 38 (forced Some("DNC"))` avec le choix, `job 23 (forced Some("BRD"))` sans. Tests : `ui::creator::skin_tests` (réglages verrouillés, classe), `folder::tests` (classe par défaut de l'extrait, ancienne bibliothèque), `seat_jobs::tests` (classe du skin = job du siège propre seulement).

## 16. Lot 7 (10/12/2026) : le troisième rang (le partage), dépôt sur demande, préfixe du bucket existant

Décision de l'utilisateur : un fichier d'un personnage se résout dans l'ordre **(1) le pack, (2) l'installation du jeu, (3) le partage** (le dépôt R2 du Worker), ce dernier rang servant aux seuls fichiers que le destinataire ne peut pas obtenir autrement ; le partage est **un autre dossier (préfixe) du bucket privé existant**, pas un nouveau bucket. Rien n'est déployé, rien n'est envoyé à R2, aucune ressource Cloudflare créée.

### 16.1 État avant ce lot (point 1)
Existait de bout en bout : annonce du type, de la version et du manifeste (sections 2 et 15.5) ; résolution chez soi d'abord par chemin ET hash (`resolve`, couches du jeu et de `packs/*/game`, puis cache local) ; service d'un fichier depuis un pack hébergé (`skinpacks.js`, section 9) ; téléchargement hash-vérifié, plafonds, cache local à plafond (`LruCache`), signalement et sanctions ; essais locaux (section 14). Manquait pour le troisième rang : (a) le dépôt R2 vivait dans un **bucket à part** (`SKINS`, `xivsim-skins`) ; (b) l'émetteur **déposait tout** ce que le serveur n'avait pas, même des fichiers ordinaires du jeu que tous les destinataires qui ont le jeu ou le pack lisent chez eux ; (c) l'ordre des couches mettait le jeu avant les packs ; (d) sur le web les couches sont vides (aucune lecture synchrone d'un pack local, voir 16.7).

### 16.2 Résolution fichier par fichier (client, `skinshare/mod.rs`, `skinshare::resolve`)
1. **Packs** : `packs/*/game` (dont `chara_8.0` sauf `XIVSIM_NO_CHARA_PACK`), couches `pack <id>`.
2. **Jeu installé** (natif) : couche `game` (dossier du jeu et sa surcouche), lecture seule. Le journal `XIVSIM_SKIN ready: layers [...]` donne l'ordre réel : packs d'abord, `game` en dernier.
3. **Partage** : seuls les fichiers restés `remote` (chemin absent ou hash différent) : cache local par hash, puis `POST /skin/plan` `get`, puis `GET` ; chaque fichier est vérifié (taille annoncée, SHA-256, contrôle de conformité) avant d'entrer dans le cache ; plafonds du Worker (16.4) ; **jamais bloquant** : tant que tout n'est pas là, le personnage du rôle reste à l'écran, et un échec (partage absent, fichier évincé, trop gros) n'est pas une erreur. Sur le web, le service d'un fichier de pack se fait côté Worker (pack hébergé, `have` sans dépôt) puis par le partage.
Tests hors GPU : `crates/skinshare/tests/rank3.rs` (ordre pack, jeu, partage ; rien de demandé quand le jeu est là ; un fichier altéré refusé par hash et jamais mis en cache).

### 16.3 Qui dépose, et quand (point 4 : dépôt sur demande)
- **Apparence faite de fichiers du jeu** (types `Game26`, `Game80`) : à l'annonce l'émetteur ne téléverse **rien**. Il envoie `Announce` puis `Uploaded { sourced }` tout de suite (la liste des fichiers du pack `chara_8.0` qu'il ne dépose jamais, inchangée). Chaque destinataire résout chez lui (16.2) ; pour ce qui reste, il interroge le serveur (`plan get` : `have` si un pack hébergé ou un dépôt antérieur l'a, sinon `missing`) et envoie à l'hôte `Resend { manifest_id, hashes }` (au plus une fois par 5 s) ; l'hôte le relaie à l'émetteur (`HostBook`) ; l'émetteur dépose **uniquement ces hashes** (`pending` dans `Sender::Ready`, l'`Uploader` reçoit comme « non envoyés » tout le reste du manifeste), le serveur répond `have` aux fichiers déjà là : un fichier n'est déposé qu'**une** fois, par le premier destinataire qui en a besoin.
- **Skin converti** (`ConvertedSkin`) avec `SharingAllowed` (section 11.5) — même principe depuis la version 0.1.29. Le destinataire consulte son cache local puis le serveur. Seuls les fichiers manquants déclenchent un `Resend`. Le propriétaire vérifie à nouveau la permission sur le manifeste complet avant de limiter le transfert aux empreintes réclamées. Les demandes identiques sont regroupées et une reconnexion vide les demandes en attente. Le message `Uploaded` ne sert qu’à indiquer une liste `sourced` non vide.
- Le serveur de session relaie la liste (chemin, taille, hash) : c'est le manifeste de l'annonce (`PlayerSkin`) ; il ne voit jamais d'octets de fichier.
- Compatibilité : un ancien destinataire envoie déjà `Resend` quand le serveur n'a pas un fichier, un ancien émetteur dépose tout (comportement d'avant), un nouvel émetteur ignore les `Resend` dont les hashes ne sont pas à lui. Aucun champ nouveau sur le fil.
- Coût de la première vue : un aller-retour de plus (de l'ordre d'une à quelques secondes) pour un spectateur sans le jeu ni le pack, pendant lequel le personnage du rôle s'affiche.

### 16.4 Serveur (`cloudflare/src/skinshare.js`, non déployé)
- **Emplacement** : le bucket existant (`PRIVATE`, `xivsim-private`) sous le préfixe `skins/`, clé `skins/<sha256>` (adressage par le contenu : dédupliqué entre apparences, joueurs et sessions). Aucune clé de pack ne commence par `skins/` ; `files.js` ne sert que des clés du manifeste, il n'atteint donc jamais `skins/`. Un bucket `SKINS` séparé reste possible (la liaison, si elle existe, prime) mais n'est plus nécessaire.
- **Authentification** : on garde celle du relais : preuve d'une **session en vie** (le code d'une session dont l'hôte est connecté, que seul un joueur du site privé possède), puis jeton lié au code (1 h, lecture) et autorisation signée par fichier (15 min, écriture) ; le programme natif n'a pas de cookie du site. `GET /skin/journal` reste derrière le verrou du site. Limite connue (3.6) : quiconque connaît un code vivant peut lire les dépôts de cette session. À confirmer par l'utilisateur ; le renfort possible est un jeton délivré par le `Room`.
- **Plafonds** (valeurs existantes, proposées telles quelles) : fichier 8 Mio (par type : 1, 2 ou 8 Mio) ; par apparence 64 Mio et 400 fichiers à l'envoi, **128 fichiers et 32 Mio** de fichiers de pack hébergé au téléchargement ; **par session et par heure 512 Mio**, par joueur 128 Mio, par adresse 256 Mio ; débit 30 plans et 600 transferts par minute et par adresse. Avec le dépôt sur demande, une session de 8 joueurs n'en consomme en pratique qu'une fraction (seulement ce que les spectateurs sans le jeu ni le pack demandent).
- **Quota total réservé au partage : 1,5 Gio** (`SKIN_CAP_B = 1610612736`, mis dans `wrangler.toml`). Raison : les packs privés mesurés localement pèsent environ 0,3 Gio (`tea`), 0,3 Gio (`dsr`) et 0,15 Gio d'audio, plus le pack `chara_8.0` (643 Mio non compressés), plus le wasm (16 Mio gzip) et les programmes ; la somme reste de l'ordre de 1 à 2 Gio avant ce lot, donc 1,5 Gio de partage laisse le total sous 4 Go sur les 10 Go gratuits, même avec une version précédente conservée un instant pendant un envoi. À relire avec la taille réelle du bucket (tableau de bord ou `rclone size`, par l'orchestrateur ; rien n'a été lu en ligne). Au-delà du quota : éviction du moins récemment lu (index SQLite du Durable Object `SkinIndex`).
- **Durée de vie et orphelins** : fichier non lu depuis **60 jours** (`SKIN_IDLE_DAYS = "60"`) supprimé ; réservation jamais honorée supprimée à 15 minutes ; objets orphelins (réservation tombée, suppression ratée, bannissement) inscrits dans `tomb` et supprimés par le prochain appel du plan (**purge à l'écriture, aucune tâche planifiée** : le total reste de toute façon borné par le plafond). Un objet R2 que l'index a perdu et que rien ne réclame : seul risque d'orphelin sans index, borné par 1,5 Gio, nettoyable par `rclone purge r2:<bucket>/skins` (16.6).
- Test local : `node cloudflare/src/skinshare_selftest.mjs` (29 groupes, dont « share inside the EXISTING private bucket » : seul `skins/<hash>` est ajouté, `manifest.json` et les clés de pack intactes, lecture sans jeton refusée 401, `cache-control` sans `public`, `nosniff`, aucune ouverture CORS) ; `npm run check` (compile à blanc, liaison `SKININDEX` et migration `v2` présentes).

### 16.5 Droits (règle écrite)
- Les fichiers de jeu ordinaires et les skins convertis de tiers **ne sont jamais rendus publics** : jamais dans `public/`, jamais de domaine public ni `r2.dev`, jamais de liste ; lecture par jeton signé lié à une session en vie, réponses `content-disposition: attachment`, `nosniff`, `application/octet-stream`, `no-store`.
- Un fichier ordinaire du jeu n'est déposé que si un destinataire ne l'a nulle part ailleurs (16.3) ; un skin converti ne l'est que si son auteur l'a autorisé (`SharingAllowed`, 11.5), faux par défaut.
- Le partage entre membres d'une session reste un choix de l'utilisateur à valider (section 4) ; l'interrupteur `SKIN_SHARE = "0"` coupe tout de suite la distribution.

### 16.6 Plan de déploiement (À LANCER PAR L'ORCHESTRATEUR APRÈS ACCORD DE L'UTILISATEUR ; rien n'a été lancé)
Prérequis : dossier `cloudflare\` du dépôt, jeton déjà configuré comme pour les déploiements précédents (docs/tech/deploy-plan.md). **Aucun bucket à créer** (le bucket `xivsim-private` existe). **Aucun secret nouveau si `COOKIE_SECRET` est déjà posé** (le partage le réutilise : `SKIN_SECRET` à défaut) ; sinon l'utilisateur pose lui-même, au prompt : `npx wrangler secret put SKIN_SECRET` (valeur longue aléatoire, jamais écrite dans un fichier ni dans un message).
1. Vérifier : `npm run check` puis `node src\skinshare_selftest.mjs` (aucun appel réseau).
2. Préparer les pages comme d'habitude (`npm run stage:check`), puis **déployer le Worker** : `npm run deploy` (= `wrangler deploy --config wrangler.toml`). `wrangler.toml` porte déjà la liaison `SKININDEX`, la migration `v2` (`new_sqlite_classes = ["SkinIndex"]`) et `SKIN_SHARE = "0"` : ce premier déploiement ne change rien pour les joueurs (routes `/skin/*` en 404 `skin_disabled`, lu par les clients comme « pas de partage »).
3. **Allumer** : passer `SKIN_SHARE = "1"` dans `wrangler.toml`, `npm run deploy` de nouveau ; essai : un hôte et un invité avec un exe à jour (celui de ce lot pour le dépôt sur demande ; un ancien exe reste compatible dans les deux sens, 16.3).
4. Pour que les fichiers de packs soient servis sans dépôt : `xivsim-cli pack skin-index <pack>.xpk` pour chaque pack hébergé, envoi de `<clé>.skinidx.json` à côté de l'archive et `skin_index` dans `manifest.json` (section 13, point 2 ; c'est le seul envoi sur R2 de la procédure, quelques centaines de Kio par pack, il suit la règle « on supprime l'ancienne version et les orphelins »). Optionnel : sans cela les fichiers de pack manquants chez un spectateur passent par le dépôt à la demande.
- **Ce qui part sur R2 au déploiement : rien.** Les objets `skins/<sha256>` n'apparaissent qu'à l'usage (au plus 1,5 Gio, 8 Mio le fichier) ; opérations de classe A : une écriture par fichier déposé (de l'ordre de quelques dizaines par apparence nouvelle, très en dessous du million mensuel).
- **Retour en arrière** : (a) coupure immédiate : `SKIN_SHARE = "0"` puis `npm run deploy` (ou `npx wrangler rollback` vers la version précédente du Worker) : les clients montrent les personnages du rôle, sans erreur ; (b) suppression des fichiers déposés : `rclone purge r2:xivsim-private/skins` (remote `r2:` existant, jeton filtré par IP : un 403 veut dire que l'adresse a changé) ; seul ce préfixe est touché ; (c) la classe `SkinIndex` du Durable Object peut rester (vide, gratuite) ; pour la retirer il faudrait une migration `v3` avec `deleted_classes = ["SkinIndex"]` et le retrait de la liaison, ce qui perd l'index (à ne faire qu'avec (b)).
- Vérifications à faire sur le vrai service au premier jour (déjà listées en 13, point 4) : option `sha256` de R2 sur `put`, consommation de requêtes du Durable Object, lecture d'une plage, `FixedLengthStream`.

### 16.7 Essai local de bout en bout (point 5) et ce qui reste
Outils de la section 14.1 (serveur de test `tools/skin-test-server/server.mjs`, maintenant avec **un seul bucket** comme en production et les dépôts sous `skins/`, relais local, deux instances `--background`, `APPDATA` distincts, `XIVSIM_NO_CHARA_PACK=1`). Émetteur : jeu présent, apparence synthétique de 60 fichiers (15,6 Mo). Résultats (journaux `XIVSIM_SKIN`, compteurs du serveur de test) :
| Scénario | Résultat |
|---|---|
| récepteur sans dossier du jeu ni pack 8.0 (`--game-dir` vers un dossier vide) | annonce sans dépôt (« deposit on request »), le récepteur trouve 19 fichiers dans les `packs/*/game` locaux, demande les 41 autres, l'émetteur en dépose **41** (11,0 Mo) et pas les 19 autres, le récepteur les télécharge (42 lectures, 2 plans), vérifie, monte l'apparence ; serveur : 4 plans, 41 écritures ; captures `captures/skin-share/r3_nogame_before.png`, `r3_nogame_after.png` |
| récepteur avec le jeu | 60 fichiers sur 60 trouvés chez soi ; serveur : **0 plan, 0 écriture, 0 lecture** ; capture `r3_game_after.png` |
Journaux sans erreur du partage (seuls bruits : message du chargeur Vulkan sur un fichier d'une surcouche d'un autre logiciel, avertissement du pack `_template`, `host-left` à la fin de la fenêtre de test, tous antérieurs à ce lot). Limite de l'essai : les captures montrent le panneau « Looks: Waju » et un personnage Hyur dont les pièces sont proches de celles du personnage de rôle ; la preuve du montage est le journal (`mounted`, `seats showing a shared look`).
**Reste** (le 1 et le 4 sont faits au lot 8, section 18) : (1) **web** : la couche « pack local » n'existe pas dans le navigateur (`Layers::default()`, aucune lecture synchrone d'un pack mappé) ; le web passe donc par les packs hébergés du Worker puis par le dépôt ; une couche asynchrone sur le pack monté est à écrire ; (2) essai sur le vrai service (16.6) ; (3) audit des lecteurs `xivformats` avant ouverture à des inconnus (3.6, **fait en partie : section 17**) ; (4) interface : l'attente d'un dépôt à la demande n'a pas de texte dédié (la ligne de progression existante s'affiche).

## 17. Audit des lecteurs d'un fichier reçu d'un tiers (10/12/2026)

### 17.1 Ce qui peut arriver, et ce qui l'ouvre
Un fichier reçu n'est vérifié que par taille et empreinte annoncées par son propriétaire : son contenu est **non fiable**. Types admis (`FileKind` / `SkinKind`) et lecteur qui les ouvre :
| Type | Lecteur (`xivformats`, sauf mention) | Plafond avant lecture (`max_size`, contrôlé par `check_file` AVANT le hachage et le lecteur ; `kindMax` côté Worker) |
|---|---|---|
| `mdl` | `mdl.rs` (analyse, puis `mesh_attributes`, `mesh_indices[_filtered]`, `mesh_geometry`) | 8 Mio |
| `mtrl` | `mtrl.rs` | 1 Mio |
| `tex` | `tex.rs` (analyse, `decode_rgba8`, `decode_array_rgba8`, `decode_surface`) | 8 Mio |
| `sklb`, `pap` | `sklb.rs`, `pap.rs`, `havok/tagfile.rs`, `havok/mod.rs`, `havok/spline.rs`, `anim.rs` | 2 Mio |
| `imc`, `eid`, `eqp`, `est` | `imc.rs`, `eid.rs`, `eqp.rs`, `est.rs` | 1 Mio |
| `cmp`, `stm`, `pbd` | `cmp.rs`, `stm.rs`, `pbd.rs` | 2 Mio |
| `atch`, `wtd` | `weapon.rs` (`AttachTable`, `WeaponTypes`) ; l'analyseur de l'app les lisait seulement par la taille, il appelle maintenant ces lecteurs | 2 Mio / 1 Mio |
| `glb` | `skinprofile::check_glb` (réception) puis `xivformats::gltf` (accesseurs) lu par `render::model::meddle` | 8 Mio |
| `png` | `skinprofile::check_png` (dimensions, CRC, ratio zlib) puis `png` (dans `render`) | 8 Mio |
| `json`, `toml` | `skinprofile::check_json` / `check_toml` (taille, profondeur, clés) puis `serde_json` / `toml` | 1 Mio / 64 Kio |
Non atteignables par le partage (aucune extension admise) : `avfx` / `xvfx`, `layer`, `lgb`, `sgb`, `tmb`, `scd`, `uld`, `fdt`, `excel`. Les mesures sur les fichiers des packs locaux (1275 modèles, 3360 textures, 1240 matériaux, 176 squelettes, 664 animations, etc.) : textures jusqu'à 11,2 Mio (hors plafond 8 Mio : un fichier de décor, jamais partagé), modèles jusqu'à 5,2 Mio, matériaux 2,7 Kio, squelettes 57 Kio, animations 516 Kio, `.pbd` 256 Kio, `.stm` 205 Kio, `.cmp` 187 Kio. Les plafonds de taille existants (8 / 2 / 1 Mio) restent donc au-dessus du réel sans excès, et **n'ont pas été changés**.

### 17.2 Défauts trouvés (à la lecture du code, puis par les balayages de 17.4) et corrigés
Aucun résultat sur un fichier valide n'a changé : les 1275 modèles, 3360 textures, 1240 matériaux, 176 squelettes, 664 animations et les petites tables des packs s'analysent comme avant, et les tests d'intégration existants de `xivformats` (modèles, animations, textures, niveaux) passent sans modification.
- **`tex.rs`** : taille d'une surface calculée en `usize` (65535 × 65535 × 16 octets déborde 32 bits, donc le web) → arithmétique 64 bits vérifiée ; un en-tête dont tous les niveaux de mip pointent le début du fichier copiait le fichier entier une fois par niveau → les octets conservés ne dépassent jamais ceux du fichier (mesuré : 1,000 au plus sur les 3360 textures réelles) ; `decode_surface` : le produit `largeur × hauteur` est vérifié après la comparaison de la taille. (Constat du balayage : une réservation de 6 Gio abandonnait le processus avant la correction.)
- **`mdl.rs`** : boucle d'indices jusqu'à 4 milliards (le nombre d'indices est refusé s'il dépasse la moitié du fichier) ; sous-maillages qui nomment tous la même plage (la sortie de `mesh_indices_filtered` est limitée à la moitié du fichier : multiplication par le nombre de sous-maillages, plusieurs centaines de Gio) ; maillages qui relisent tous les mêmes octets, ou pas de 0 (65535 sommets lus sur un seul) → **budget à l'analyse** : somme des sommets, des octets de sommets et des octets d'indices des maillages ≤ taille du fichier (mesuré sur les 1275 modèles : octets de sommets 0,94 au plus de la taille, indices 0,51, sommets sous la taille ; donc aucun fichier réel refusé) ; `lod_meshes`, `vertical_fog_meshes`, `mesh_attributes`, `mesh_geometry`, `mesh_indices_filtered` : indices de LOD / maillage / déclaration contrôlés (erreur au lieu de panique) ; sommes `en-tête + pile + exécution` et décalages de tables de os en 64 bits ou saturées ; position du dernier sommet contrôlée avant la boucle.
- **`havok/tagfile.rs`** : une classe qui se nomme elle-même comme type d'un membre `struct` descendait un octet par niveau jusqu'à la fin du fichier (pile épuisée : ni attrapable ni récupérable) → profondeur ≤ 32 ; un tableau de structures n'occupe aucun octet par élément quand aucun membre n'est écrit, la tolérance « 8 éléments par octet » laissait demander des millions d'objets → au plus 65 536 objets et 1 Mi emplacements (objets × membres) ; classes ≤ 1024, membres par classe ≤ 256. Mesuré sur les 17 squelettes et 664 animations : 1067 objets, 36 classes, 21 membres par classe, 12 000 emplacements au plus : les bornes valent 60 à 250 fois le réel.
- **`havok/mod.rs`, `anim.rs`, `havok/spline.rs`** : nombre de pistes lu en `i64` sans lien avec les données → refusé s'il dépasse la taille des données (réel : 168 pistes au plus), `driven_bones` bouclait jusqu'à 2^63 ; `block_and_time` : soustractions et produits d'entiers 64 bits du fichier (débordement) → saturants ; positions du lecteur de bits saturantes ; `sample_local` : os 0 sans squelette → pas d'indexation.
- **`weapon.rs`** : `.atch` : `entrées × états` (deux `u16`, 4,3 milliards d'enregistrements de 64 octets réservés) → doit tenir dans le fichier (32 octets chacun).
- **`stm.rs`** : 65535 modèles de 510 colonnes qui lisent les mêmes octets (dizaines de Gio décodés) → budget : colonnes et valeurs décodées ≤ taille du fichier.
- **`gltf.rs`** : accesseur sans vue de tampon (rempli de zéros) de 4 milliards d'éléments ; `count × composantes`, `byteStride`, `byteOffset` de 64 bits non vérifiés (débordement, réservation avant lecture) ; pas d'octets inférieur à la taille d'un élément (les éléments se recouvraient : un accesseur de 8 Mi d'éléments sur un tampon d'un octet) ; accesseur d'indices hors tableau (`accessors()[ix]`) ; `AccessorData::get` indexait sans contrôle ; longueur de bloc GLB en 64 bits. Plafond d'un accesseur : 16 Mi de valeurs (`MAX_ACCESSOR_FLOATS`, un skin réel en compte 300 000 au plus, la limite de charge de `skinload` est de 250 000 sommets).
- Déjà bornés et vérifiés par les balayages sans changement : `mtrl` (compteurs `u8` / `u16`), `imc` (taille égale à la formule), `eid` (le compte doit tenir dans les octets suivants : la réserve « à surveiller » de 3.6 était déjà corrigée), `eqp`, `est`, `cmp` (taille exacte), `pbd` (≤ 4096 déformateurs, ≤ 1024 os, cycles de parenté coupés), `pap` (entrées de 40 octets vérifiées avant réservation).

### 17.3 Chemins contenus dans un fichier
Un matériau nomme des textures, un modèle des matériaux, un glb des PNG : aucun de ces chemins ne sort d'un fichier **admis par le manifeste**. `ManifestReader` (app, `layers.rs`) ne lit que les chemins du manifeste annoncé (préfixe `game/` retiré, `chara/` seulement, sans `..`, `valid_path`) et rend « not in the shared appearance » pour tout autre (test `converted.rs` : « no way out of the skin's folder » pour un skin converti). Aucun chemin d'un fichier reçu n'atteint le disque : la lecture se fait dans la couche déjà locale choisie par l'empreinte, puis dans le cache par empreinte. `DirSource` (xivformats) retire en outre `.` et `..` ; `GameDir::norm` (app) ne le fait pas, mais il n'est appelé qu'avec des chemins du manifeste validés ou du jeu de l'utilisateur.

### 17.4 Tests (aucun fichier du jeu dans le dépôt : les corpus sont dérivés à l'exécution)
- `crates/xivformats/src/robust.rs` : l'outillage (graine fixe, variantes, lecture « comme le chargeur » de chaque type). `crates/xivformats/tests/robust.rs` : pour chaque type, jusqu'à cinq vrais fichiers de `packs/*/game` (le plus petit, un quart, la moitié, les trois quarts, le plus grand sous une borne), coupés à chaque octet des 192 premiers puis en 96 points et aux 8 derniers, chaque champ de 4 et de 2 octets de la zone d'en-tête fixé à 0, 1, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x10000, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFE, 0xFFFFFFFF, la taille du fichier ± 1 et moitié / double, puis 800 à 3000 variantes aléatoires par fichier (graine fixe). Un allocateur de test refuse toute demande unique au-delà de 256 Mio (la plus grosse légitime : 64 Mio de texture décodée) : une réservation démesurée **fait échouer le test bruyamment**. Une variante doit s'exécuter en moins de 3 s (débogage). Plus : `hostile_headers_by_hand` (textures 65535², `.atch`, `.stm` écrits à la main), des octets aléatoires derrière le magic de chacun des 14 types, des tests du lecteur Havok (structure récursive, tableau de millions d'objets, classes sans borne), et `glb_fields_cuts_and_noise` (chaque nombre du JSON d'un glb de skin remplacé par 0, 1, 2, 4294967295, 4294967296, 18446744073709551615, -1, 1.5, 1e300 ; coupures à chaque octet ; 3000 variantes aléatoires). Sans packs locaux, les tests sur fichiers retournent aussitôt.
- `crates/skinshare/tests/robust.rs` : `check_skin_file` pour `glb`, `png`, `json`, `toml` (mêmes familles de variantes, imbrication de 100 000 niveaux, 500 000 nombres, 100 000 clés, exposants énormes, UTF-8 invalide) : verdict, jamais de panique, moins de 2 s.
- `crates/app/src/game/skinshare/robust_tests.rs` : les mêmes balayages sur les fichiers de l'**installation** (`XIVSIM_GAME_DIR`, lecture seule, sauté sans elle) : modèles, matériaux, squelettes, animations, tables et les textures nommées par le matériau du corps.
- Relance : `cargo test -p xivsim-xivformats --test robust`, `-p xivsim-skinshare --test robust`, `-p xivsim-app the_games_own_character_files` ; `ROBUST_TRACE=1` imprime chaque variante avant son exécution (la dernière ligne nomme celle qui a abandonné le processus).

### 17.5 La barrière au point d'entrée
- **Plafonds par type avant lecture** : déjà en place et vérifiés : `check_file` / `check_skin_file` refusent une taille annoncée au-dessus de `max_size`, un flux plus long que l'annonce, un exécutable ou un conteneur reconnu à son début, une empreinte différente, un magic faux, et seulement ensuite appellent un lecteur ; le téléchargement s'arrête à la taille annoncée.
- **Une erreur de lecture = repli pour CE joueur** : le lecteur qui échoue refuse le fichier (`Reason::ParseFailed`, journal `XIVSIM_SKIN look of … REFUSED`), l'apparence du rôle reste à l'écran et l'hôte est prévenu ; les autres joueurs ne sont pas touchés.
- **`catch_unwind` (natif)** : `FormatAnalyzer` le faisait déjà pour la réception ; ajouté autour de `DlJob::step` (le travail de téléchargement et la fin de montage d'un skin : `check_load`, table du snippet, index) : une panique devient `DlOutcome::Failed`, journal `XIVSIM_SKIN a reader gave up…`, l'apparence du rôle reste ; et autour de **tous** les chargeurs lancés par `spawn_load` (le montage du modèle : meshes, matériaux, textures, squelettes) : la panique met fin à ce chargement seul (journal `the loader gave up on a file`), le personnage garde son modèle par défaut. Coût nul hors panique.
- **Web** : le profil `wasm-release` est en `panic = "abort"` : une panique n'y est **pas** rattrapable, et le navigateur tue l'onglet. Seules les bornes de 17.2 protègent le web ; il n'y a pas de repli pour cette classe de défaut. Les arithmétiques de taille y sont en 64 bits ou saturantes (`usize` = 32 bits), ce que les tests natifs vérifient en `u64`. Changer le profil web en `unwind` est possible mais augmente le binaire ; non fait.

### 17.6 Ce qui n'est PAS couvert (à ouvrir seulement en le sachant)
- **Les consommateurs du rendu** (`crates/render/src/model/*` : assemblage des maillages, indices d'os et de matériaux, déformeurs, matériaux à partir du glb) ne sont pas balayés : ils demandent Bevy, et les tests sont hors GPU. Ils ne rencontrent que ce que les lecteurs ci-dessus laissent passer, mais un indice hors tableau **dans le chargeur** reste possible ; natif, il est contenu par le `catch_unwind` de `spawn_load`, web non.
- **Le décodeur PNG** (`png`, `decode_png` de `render`) n'est pas balayé ici : il ne lit qu'après `check_png` (dimensions ≤ 4096², CRC, ratio zlib, segments admis) ; le décodage à la volée par tranches (web) ne l'a pas été non plus.
- **Mémoire** : un tableau d'octets Havok coûte environ 70 octets par octet une fois décodé en valeurs ; pour le plafond de 2 Mio, jusqu'à 150 Mo transitoires pour un fichier hostile ; une apparence de 65 fichiers n'est pas bornée en temps CPU total (chaque fichier l'est). Pas de quota global par joueur.
- **Temps** : borné par variante (moins de 3 s en débogage sur ces balayages), pas prouvé en pire cas ; le budget de travail est surtout posé sur `mdl` et `stm`.
- Les balayages ne couvrent pas les fichiers qui ne sont pas des variantes de fichiers réels (un fichier construit pour viser un défaut qu'aucune variante de l'existant n'atteint) : le code a été relu pour les compteurs, tailles et décalages, pas pour toute la logique de `havok/spline.rs` (polynômes, quantifications) ni `bc7.rs` (contrôlés seulement par les balayages de textures).
- `xvfx` et les formats de niveau (`layer`, `lgb`) ne sont pas atteignables par le partage et n'ont pas été audités ici.
- (lot 8, section 18 : le point « consommateurs du rendu » est en partie traité, la mémoire / le temps total par apparence est plafonné.)

## 18. Lot 8 (10/12/2026) : web par le pack monté, attente à l'écran, consommateurs du rendu, plafond de temps

### 18.1 Le web résout par le pack monté (fait, vérifié hors navigateur)
Le navigateur n'a pas de lecture synchrone d'un pack (`Layers::default()` y est vide). Nouveau : `skinshare::resolve::Probe`, une **machine à états sans E/S** : elle donne le fichier à lire (`wanted()`), reçoit les octets ou « absent » (`offer`), et ne retient qu'un fichier dont **taille ET empreinte** concordent avec le manifeste (mêmes règles que les couches synchrones). `resolve_with(manifeste, couches, cache, probe)` place les fichiers trouvés dans le pack AVANT les couches synchrones (le pack est le rang 1, le jeu installé le rang 2, natif seulement), puis le cache local, puis ce qui reste pour le partage (rang 3).
Côté app (`game/skinshare`) : `DlJob::new(.., pack)`, `pack` = le lecteur du pack monté (`Models::pack_reader()`, web seulement ; `None` en natif où `packs/*/game` sont des couches). Un skin converti n'a pas de rang pack. Au démarrage du téléchargement une **tâche** (`probe_pack`, `AsyncComputeTaskPool`, `spawn_local` côté web) lit les fichiers du manifeste dans le pack un par un (chaque réponse hachée puis jetée) ; **rien n'est demandé au serveur tant que la tâche tourne** (le `Downloader` n'est pas pas-à-pas avant), puis le `Downloader` est reconstruit avec les fichiers du pack « chez soi » : ils ne sont ni réclamés (`plan`), ni téléchargés, ni déposés par l'émetteur. Coupure : 600 pas de 50 ms (30 s) au plus, ce qui a été trouvé sert, le reste va au partage ; une lecture en erreur vaut « absent ». Le lecteur de la figure (`ManifestReader::with_pack`) lit ensuite ces fichiers dans le pack (asynchrone), et retombe sur le cache si le pack ne répond plus.
Preuves hors navigateur : `crates/skinshare/src/resolve.rs` (`an_asynchronous_layer_comes_first_and_is_checked_by_path_and_hash`), `crates/skinshare/tests/rank3.rs` (`a_file_in_the_mounted_pack_is_neither_asked_nor_downloaded_in_the_browser` : le serveur ne reçoit que les 3 fichiers manquants, déposés une fois, téléchargés une fois), `crates/app/src/game/skinshare/jobs_tests.rs` (un `DlJob` avec un faux pack asynchrone et un lien compté : 0 requête pendant la recherche, 0 requête quand tout est dans le pack, le plan part pour le reste ; le lecteur sert le pack, le cache, refuse hors manifeste). `cargo check -p xivsim-app --target wasm32-unknown-unknown` propre. **Non fait** : un essai dans un navigateur (interdit ici) ; la durée réelle d'une recherche sur un `.xpk` distant (une lecture par plage par fichier, une à la fois : à mesurer sur le service).

### 18.2 L'attente à l'écran (fait)
Le panneau Encounter (`ui/fight/hud.rs`, commun à tous les thèmes puisque les données sont dans `SkinStatus`) montre, pour chaque apparence en cours : **« Recherche de l'apparence de X dans le pack : n/m »** (web), **« En attente de X : n fichier(s) à envoyer »** (dépôt à la demande en cours, `Waiting` avec des fichiers réclamés), la ligne de téléchargement existante, et **« L'apparence de X n'a pas pu être reçue : le personnage du rôle est affiché à la place »** (échec, fichier refusé, plafond de temps). Clés `ui-skin-down-search`, `ui-skin-down-wait`, `ui-skin-down-failed` en en/fr/de/ja ; `LineEnd::Failed` (le partage coupé côté serveur, `Disabled`, reste silencieux comme avant).

### 18.3 Consommateurs du rendu (fait en partie)
Relus : `crates/render/src/model/{meddle,monster,cpu,load,human}.rs`, du point de vue d'un fichier valide au format mais hostile dans ses valeurs. Défauts trouvés :
- un accesseur `NORMAL` / `TEXCOORD` / `COLOR` d'un autre `count` que `POSITION` (le format l'interdit, rien ne le vérifiait) : des tableaux de longueurs différentes dans un `CpuMesh` ;
- des indices au-delà du dernier sommet (`gltf.indices` ne les compare pas au nombre de sommets) ;
- des indices de joints dans la liste du maillage, ou de la liste dans les joints du modèle, hors bornes (`meddle` le vérifiait en partie) ; des positions NaN, infinies ou absurdes ; une texture de 0 x 0 ou de taille sans rapport avec ses octets ;
- **un maillage cité par N nœuds est construit N fois** (une copie par nœud) alors que le contrôle de charge (`skinload::check_load`) comptait les maillages une fois : 60 000 sommets sur 20 nœuds = 1,2 million de sommets passaient.
Corrigé : `crates/render/src/model/sanity.rs` (appelé par `load_player` et `load_monster`, donc pour tout ce qui vient d'un fichier) : bornes nommées (`MAX_MESH_VERTICES` 400 000, `MAX_MODEL_VERTICES` 1 000 000, `MAX_MESHES` 1024, `MAX_JOINTS` 2048, `MAX_MATERIALS` 1024, `MAX_COORD` 10 000, `MAX_TEXTURE_SIDE` 8192, `MAX_TEXTURE_TEXELS` 4096²) ; attributs de mauvais compte = valeur par défaut avec une note ; triangle hors des sommets = abandonné avec une note ; peau incohérente = maillage dessiné non animé (comme `meddle` le faisait) ; positions NaN / absurdes, matériau hors table, aucun triangle = maillage abandonné ; aucun maillage dessinable ou compte démesuré = **erreur propre** (le personnage du rôle reste) ; texture dégénérée = un texel blanc. Huit tests hors GPU (`cargo test -p xivsim-render sanity`). `skinload::check_load` compte maintenant les sommets et triangles **par nœud** (test `a_mesh_used_by_many_nodes_counts_once_per_node`) ; les skins réels mesurés (une instance par maillage) ne changent pas.
**Reste** : (a) la boucle de `meddle::load` construit encore une copie par nœud avant que `sanity` s'exécute : elle est bornée par le contrôle de charge (désormais par nœud) pas par une borne propre dans la boucle (le fichier `meddle.rs` est en cours de modification par un autre agent, non touché) ; (b) `to_assets` (création des maillages Bevy), `deform.rs`, `anim.rs`, `material.rs` ne sont relus que par la lecture, sans tests ; (c) les valeurs finies mais énormes de matrices de nœuds (1e30) ne sont pas bornées (rendu absurde, pas de panique relevée) ; (d) le décodeur PNG de `render`.

### 18.4 Plafond de temps d'analyse par apparence (fait)
`app/src/game/skinshare/analyze.rs` : `AnalysisBudget` partagé par les appels de `FormatAnalyzer` d'UN téléchargement ; `ANALYSIS_BUDGET_MS` = **15 000 ms**. Mesure (`worst_case_analysis_time_of_the_packs_players`, build optimisé, les 688 fichiers de personnage du pack commun, 110 Mio, c'est-à-dire les 8 joueurs du pack ensemble et bien plus qu'une apparence) : **164 ms en tout**, le plus lent 8 ms (une `.pap`), les `.pap` 103 ms, `.tex` 42 ms (en-têtes seulement), `.mdl` 9 ms ; le plafond vaut donc environ 90 fois le total des huit. Dépassement : tout fichier suivant est refusé (`OVER_BUDGET`), le téléchargement finit en `Failed` avec une note au journal (« analysing the files of this look took more than 15 s in all »), le personnage du rôle reste, **personne n'est signalé** à l'hôte (un récepteur lent n'est pas une faute de l'émetteur). Le temps passé est au journal à la fin (« analysis N ms »). Horloge : `Instant` natif, `Date.now()` dans la page.

### 18.5 Essai local à deux après ces changements (fait)
Procédure 14.1 : serveur de test local du dépôt (adresse locale forcée par `XIVSIM_SKIN_SERVER`, aucun appel au service hébergé), relais local, deux instances `--background`, `APPDATA` distincts, `XIVSIM_NO_CHARA_PACK=1`, exe de débogage de ce lot. Émetteur « Waju » : jeu présent, apparence synthétique de la bibliothèque (Hyur F, pièces `set 42`, 72 fichiers, 16,9 Mo). Récepteur « Hoster » (l'hôte, 8 sièges dont 7 bots) : `--game-dir` vers un dossier vide, donc **sans le jeu**, avec les seuls `packs/*/game`.
Journal du récepteur : `layers [pack common, pack dsr, pack dsr-audio, pack tea, pack tea-audio]` (les packs, pas de couche jeu) ; `receive Waju (type Game26): manifest 72 files 16879095 bytes, 23 found at home` ; `look of Waju complete: 72 files, 23 found at home, 49 downloaded (12155418 bytes, 50 read(s), 2 plan(s)), analysis 3 ms` ; `mounted as key ...` ; `seats showing a shared look: ["M1=npc ..."]`. Journal de l'émetteur : `deposit on request`, `49 file(s) asked for`, `upload done: 72 files (0 of the 8.0 pack, not sent), 23 already on the server, 49 sent (12155418 bytes), 2 plan(s)` : les 23 fichiers que le récepteur a dans ses packs n'ont été ni réclamés ni déposés. Aucune ligne `ERROR` du partage ; les seuls bruits sont les messages du chargeur Vulkan, `session ended: Disconnected (host-left)` à la fin de la fenêtre, et l'avertissement du pack `_template`, tous antérieurs.
Capture `captures/skin-share/r3b_after.png` (le panneau Encounter dit « Looks: Waju (current appearance) » et le personnage de Waju est monté sur le siège M1 chez l'hôte) et `r3b_before.png`. Première tentative : `--shot` avec un chemin absolu n'a rien écrit (« requested format not recognized ») ; un chemin relatif au dossier du dépôt fonctionne.
**Non essayé en vrai** : le chemin web (`Probe` sur un pack monté dans le navigateur : aucun navigateur n'est lancé dans ce lot, couvert par les tests hors navigateur de 18.1), les trois lignes d'attente (la recherche dans le pack n'existe que dans la page ; l'attente d'un dépôt à la demande et l'échec n'ont pas été provoqués dans cet essai, seulement le téléchargement normal), un client ancien.
