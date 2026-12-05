# Strats avec héritage, guide de strat, noms du jeu par id

Nuit du 02/12 (3e lot). Deux manques du format de pack que les agents de traduction n'ont pas pu combler :
l'héritage entre strats (squelettes NAUR et JP) et les noms du jeu par id (`game.<lang>.toml`). Conception
détaillée : `docs/design/03-pack-format.md` §3.8.1-3.8.2 et `docs/design/06-i18n.md` §6. Ce fichier dit ce qui a été
fait, comment l'utiliser, et ce qui reste ouvert.

## 1. Héritage de strat (`base`)

### 1.1 Usage

`strats/naur/strat.toml` :

```toml
[strat]
key = "naur"
label = "tea-strat-naur"
base = "lpdu"
phases = ["p1", "p2", "p3", "p4"]
expects = ["points", "tables", "lists", "steps", "functions"]
shared = []
```

Chaque clé que NAUR ne définit pas vient de LPDU, clé par clé (point, table entière, liste, paramètre `sp::`, étapes par
`on`, nom de `values`, étape de guide par `id`, timeline de strat en fichier entier). Les fonctions de bot : le fichier
`strats/naur/bots/p1.rhai` ne contient que les fonctions qui changent (même nom, même nombre de paramètres) ; le reste
tourne depuis `strats/lpdu/bots/p1.rhai`. Une valeur écrite dans NAUR est lue dans le cadre (`rel` / `xiv`) de la
section de NAUR qui l'a écrite ; une étape de LPDU qui cite un point ou lit `sp::X` voit la valeur de NAUR.

### 1.2 Ce que `check` affiche

`xivsim-cli check packs/tea --no-run`, pour `naur` et `jp`, par phase :

- `G007` (info) : par genre de clé, le nombre de clés héritées, les clés redéfinies, les clés nouvelles (une ligne
  pour les données `strat.toml`, une pour les fonctions de bot).
- `G006` (avertissement) : les clés des genres attendus (`expects`) encore héritées. Pour les squelettes : 17 fonctions
  en P1, 57 en P2, 51 en P3, 41 en P4, plus les tables, points et étapes. Le message nomme chaque clé. Une clé
  volontairement identique se range dans `shared` et cesse d'être signalée.
- `G008` : base inconnue, cycle, genre inconnu dans `expects`.

### 1.3 Squelettes créés

`packs/tea/strats/naur/` et `packs/tea/strats/jp/` : `strat.toml` (valide, aucune clé propre, `source` dit
explicitement « aucune position décrite ») et `README.md` en français : pour chaque phase et chaque mécanique de la
timeline (nom, bornes de temps), les fonctions de `bots/p<N>.rhai`, les tables, points, étapes et paramètres `sp::` lus
qu'il faut décrire. Le rattachement fonction → mécanique suit les appels de la timeline ; une fonction rattachée à
plusieurs mécaniques apparaît dans chacune. **Aucune position NAUR ou JP n'est inventée.** `pack.toml` de TEA liste
maintenant `strats = ["lpdu", "naur", "jp"]` (ligne modifiée à la main dans un fichier d'un autre agent : voir
`docs/design/09-implementation-notes.md`, « strats-names »). Les libellés `tea-strat-naur` et `tea-strat-jp` sont dans
`packs/tea/locales/en.ftl`.

### 1.4 Tests

- `crates/pack/tests/strat_layers.rs` (10 tests) : strat sans clé = base ; remplacement clé par clé avec provenance
  (propre / redéfinie / héritée) ; liaison tardive des noms de points ; table remplacée en entier et son cadre ;
  étapes par `on` ; fichiers de bot et timeline le long de la chaîne ; chaîne de trois ; G006 / G007 (`expects`,
  `shared`) ; erreurs G008 (base hors `strats`, cycle, genre inconnu, erreur de la base rapportée une fois) ; guide
  (fusion par `id`, G009, L001).
- `crates/sim-script/tests/host.rs` et les contrôles de `sim-script` : le remplacement de fonction par une strat
  fille ; même nombre de paramètres exigé (S003 sinon).
- `crates/cli/tests/tea_pack.rs::tea_skeleton_strats_run_exactly_like_their_base` : une mécanique de chacune des quatre
  phases et P1 en entier, avec `naur` et `jp` : événements identiques ligne à ligne à `lpdu` ; seule la ligne d'en-tête
  du journal diffère (elle porte le nom de la strat).

### 1.5 Changements hors de `crates/pack` (additifs)

- `crates/sim-script/src/host.rs` : `strat_of_origin`, fusion des fichiers de strat (une fonction d'un fichier plus tardif
  remplace celle d'un fichier de la base, même arité) ; `set_files` lit `bot_chain` au lieu d'un seul fichier.
- `crates/sim-script/src/check.rs` : S003 ne signale plus le remplacement entre strats ; `function_inheritance`
  (G006 / G007 pour les fonctions).
- `crates/cli/tests/tea_pack.rs` : deux tests ajoutés.
- `.gitignore` : une ligne (voir §4).

### 1.6 À faire pour LPDU (non touché, un autre agent y travaille)

Rien n'est nécessaire pour que l'héritage marche : `lpdu` n'a pas de `base`. Une chose à envisager : `strats/lpdu/
strat.toml` n'a aucune section `[[<p>.guide]]` (§3 ci-dessous).

## 2. Ce qui reste hors de portée de l'héritage

- Une table est remplacée en entier : changer la position d'un seul rôle oblige à réécrire les 8 rôles. C'est voulu
  (un jeu de clés incomplet est G001), mais c'est verbeux ; une fusion par rôle serait une extension possible.
- Les positions calculées dans les scripts (fonctions comme `inc_box`, `wh_prespots`, `beta_donut_positions`) ne sont pas
  des données : décrire NAUR pour ces mécaniques veut dire écrire ou adapter du Rhai, pas remplir un tableau. Le README
  de chaque squelette les liste sous « Fonctions de `bots/p<N>.rhai` à décrire ».

## 3. Les fichiers de strat suffisent-ils pour générer une page de guide par étape et par rôle sans exécuter de script ?

Réponse : **non, pas aujourd'hui**. Lu dans `packs/tea/strats/lpdu/` et `packs/tea/phases/*/timeline.toml` :

| Besoin d'une page | Où c'est dans les fichiers | Verdict |
|---|---|---|
| Liste ordonnée des mécaniques, nom, début / fin | `[[mechanic]]` de la timeline de la phase (`key`, `label` clé i18n, `start`, `end`) | oui, sans script |
| Position de chaque rôle à un instant donné | tables `[<p>.tables.*]` (P1 : 11, P2 : 12, P3 : 4, P4 : 5) | en partie : ce sont des jeux de positions, pas des étapes |
| Quelle table sert à quel moment | `[[<p>.step]]` (`on`, `table`, délai) : **4 étapes en P1, aucune en P2, P3, P4** | non : le reste est dans les scripts |
| Positions qui dépendent d'un tirage (nord, ordre, choix) | calculées par des fonctions Rhai (17 en P1, 57 en P2, 51 en P3, 41 en P4) | non, sans exécuter |
| Texte d'explication par étape et par rôle | nulle part | non |
| Titre court d'une étape | seulement le libellé de la mécanique entière | trop gros |
| Ordre des étapes à l'intérieur d'une mécanique | implicite (appels de timeline et délais) | non |

Ajout de schéma (petit, facultatif, écrit à la main, jamais lu par la simulation) : `[[<p>.guide]]` (03 §3.8.2) avec
`id`, `mechanic` (clé d'une mécanique de la phase), `title` et `text` (clés i18n), `show` (tables, points, listes à
dessiner), `roles` (rôle → clé i18n du texte propre au rôle). Vérifié par `check` : G009 (mécanique, noms dessinés, rôles
inconnus), L001 (clés i18n absentes de `en.ftl`) ; hérité et remplacé par `id` d'une strat à l'autre. Une page de site
peut alors lister les étapes dans l'ordre du fichier et dessiner `show` en lisant les tables (positions en `rel` ou en
`xiv` selon le cadre de la section).

Ce qui manque encore pour une génération complète :
1. Écrire les étapes de guide de LPDU (aucune n'existe ; c'est du texte humain, à tirer des diapositives de la toolbox
   et pas du code).
2. Un mode « à tirage fixé » : pour les positions calculées, le site devra soit exécuter les scripts dans le build du
   site (le moteur existe en WASM, le plan du site le prévoit), soit les figer dans les tables. Le schéma de guide ne
   résout pas cela.
3. Un nom de rôle lisible par la page (clés `role-*` de `common` : présent).
4. Aucune page de site n'existe : le schéma n'est donc pas éprouvé par un lecteur réel (choix sans preuve, 03 §9 n° 10).

## 4. Noms du jeu par id

### 4.1 Outil

`python -I tools/names/gen_names.py packs/common packs/tea` (Python 3.13, bibliothèque standard seulement ; pas de crate
Rust : l'outil n'a besoin que d'HTTP, de TOML et de JSON). Options : `--langs en,fr,de,ja` (défaut), `--version-key`
(défaut `a6763f1ad063eb10` = 7.58x1, jamais `latest`), `--dry-run` (liste les ids lus, aucune requête), `--pause`.

Ids lus : `ids.toml` (`[action]`, `[status.*]` `id` / `ids`, `[npc.*] name_id`, `[misc] NAME_*`), `pack.toml` `territory`,
`party.toml` `job`. Requêtes : `GET /api/sheet/<Feuille>?rows=…&language=…&fields=…&limit=500&version=…` par lots de
500 ; 404 d'un lot → requêtes unitaires ; nom vide → clé omise (le moteur replie sur `game.en.toml`, puis sur
`<Feuille>#<id>`). Client `xivsim-names-generator/1.0` ; les requêtes ne contiennent que des ids et des noms de champ.

### 4.2 Exécution du 02/12

Lancé pour `packs/common` et `packs/tea` : 4 fichiers par pack (`locales/game.{en,fr,de,ja}.toml`).

| Pack | Lignes par langue | Détail |
|---|---|---|
| `common` | 7 | ClassJob 21, 22, 33, 37, 40, 41, 42 (WAR, DRG, AST, GNB, SGE, VPR, PCT, trouvés par `Abbreviation`) |
| `tea` | 150 | Action 115 sur 138 ids, Status 32 sur 33, BNpcName 1 (9042), PlaceName 1 (3017), TerritoryType 1 (887) |

Les 23 actions et le statut 2195 absents n'ont aucun nom dans le jeu (vides dans les 4 langues, même résultat dans
chaque langue) : le repli final `Action#<id>` s'applique, et c'est le comportement documenté (06 §6.2). Valeurs
contrôlées contre `docs/tech/i18n-sources.md` : Action 18864 = « Fluid Swing » / « Coup fluide » / « Flüssiger
Schwung » / « フルイドスイング » ; TerritoryType 887 = « Univers différentiel » / « 階差閉宇宙 ».

PNJ : à cette date, seul `NAME_SAFE_CLONE` (NameID 9042) était connu ; les autres NameID ont été établis ensuite (§4.5).

### 4.3 Chaîne de repli et test

`game.<langue>.toml` → `game.en.toml` → `<Feuille>#<id>` (déjà dans `pack::i18n::Localizer::game_name`, §6.2 ; les
fichiers des deux couches `common` + pack sont fusionnés au montage). Test :
`crates/cli/tests/tea_pack.rs::tea_game_names_follow_the_language_with_the_english_fallback` : action 18864 dans les
4 langues, des statuts (700, 2142), le NameID 9042, le territoire 887, un ClassJob, une action sans nom (`Action#18545`),
une langue sans fichier (`es` → anglais), et le rendu par un `Text`. **Le test saute quand les fichiers générés sont
absents** (ils sont hors git, §4.4). Le rendu en français du journal reste l'anglais pour la parité (06 §4) ; l'interface
utilise `render("fr", …)`.

### 4.4 Décision de l'utilisateur (02/12 matin) : les noms sont commités

Les noms sont publics (API `https://v2.xivapi.com/api/sheet/Action/<id>?language=fr` et CSV brut) : les fichiers
`packs/*/locales/game.<lang>.toml` sont **commités** (la ligne de `.gitignore` est retirée ; `__pycache__/` est ignoré).
Ils sont régénérés par la commande du §4.1. Le texte reste (c) Square Enix, hors GPL (`NOTICE.md`, `licence.md`).
Question liée, non tranchée : écrire la valeur anglaise dans `game.fr.toml` quand le nom français est vide (le runtime le
fait déjà, donc inutile aujourd'hui).

### 4.5 Noms des PNJ (NameID) : fait

Le jeu ne relie pas l'OID d'un PNJ (BNpcBase, ce que BossMod et les logs montrent) à son nom : `BNpcBase` n'a pas de
colonne `BNpcName`, les fichiers de layout lus par Lumina ne contiennent pas d'instance de PNJ de combat (seulement des
ENPC), le serveur choisit le NameID à l'apparition. Seul lien vérifiable : le nom. `tools/collect` a une commande
`bnpc-name "<nom anglais>"...` (`NpcNames.cs`) qui cherche les lignes de `BNpcName` dont le nom anglais est celui du PNJ
de `packs/tea/ids.toml` et affiche les quatre langues ; plusieurs lignes = code retour 3, jamais de choix au hasard.

```powershell
dotnet $c bnpc-name "Living Liquid" "Brute Justice"      # $c = collect.dll (voir collect.md)
```

Résultat : 15 PNJ de TEA ont maintenant `name_id` (9211 à 9224 selon l'ordre du jeu, 8658 pour le Bouclier plasma,
9042 déjà connu pour Alexander parfait) ; `game.<lang>.toml` en a la ligne `[BNpcName]`. Les trois PNJ sans ligne
`BNpcName` (Trou de ver, zone de Sphère de plasma, Projection du destin) gardent leur clé de pack, traduite dans `fr.ftl`.

Points ouverts : le Bouclier plasma existe en deux lignes (8658 et 3647, mêmes quatre noms) : 8658 retenu par défaut.
Les noms allemands sortent de l'API avec des balises de grammaire (`[a]`) : `gen_names.py` les retire et applique la
majuscule des noms entièrement en minuscules (en : chaque mot ; fr, de : la première lettre) ; l'adjectif allemand
n'a donc pas sa terminaison (« Belebt Wasser » au lieu de « Belebtes Wasser »), à corriger si on affiche l'allemand
sérieusement.

### 4.6 Textes français

`packs/tea/locales/fr.ftl` et `packs/common/locales/fr.ftl` sont complets (`xivsim-cli check packs/tea` : aucune clé
`fr` manquante). Les noms du jeu (actions, états, PNJ, lieux) sont **recopiés** depuis `game.fr.toml` : un message de
pack ne peut pas citer un nom du jeu par id (la sim émet des clés de texte, pas des `GameRef`, pour la parité du journal
avec Godot), donc la recopie est la seule voie aujourd'hui. Les textes propres au pack sont en français naturel de
raider, avec le vocabulaire des guides LPDU. Un run `--lang fr` affiche les échecs en français (vérifié :
« Éclair percutant : 1 joueurs dans le stack (exactement 2 requis). »).

### 4.7 Polices

Chakra Petch, Barlow, Barlow Condensed, JetBrains Mono (OFL 1.1) et, en repli, Noto Sans JP et Noto Sans Symbols 2
(OFL 1.1) sont dans `crates/app/assets/fonts/` avec leurs licences et compilées dans le binaire (`include_bytes!` :
même octets en natif et en web, aucune requête). `crates/app/src/game/fonts.rs` les enregistre ; l'overlay les utilise
via `fonts::font`. Piège trouvé : les `Handle<Font>` doivent rester vivants (ressource `BundledFonts`), sinon Bevy
retire la police et reconstruit sa collection sans elle (texte invisible, pas d'erreur). Coût : Noto Sans JP pèse 9,6 Mo
dans le binaire (et dans le wasm) ; à remplacer par un sous-ensemble si la taille du web compte.

### 4.8 Limites

- Le générateur n'a pas de test automatique (réseau) ; son entrée a été vérifiée par `--dry-run` et sa sortie par le
  test ci-dessus et par la comparaison aux valeurs de i18n-sources.md.
- ContentFinderCondition n'est lu nulle part : aucun pack ne déclare d'id de contenu.
- Statut 1073 etc. de i18n-sources.md §4.6 sont des exemples de recherche, pas des ids de `packs/tea`.
