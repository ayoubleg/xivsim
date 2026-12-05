# 03 — Format de pack

Statut : contrat d'implémentation (phase 1). Crate `crates/pack`, paquet `xivsim-pack`. Dépend de `serde`, `toml`,
`fluent-bundle`, `unic-langid`, `sha2`, `thiserror`, `xivsim-sim-core` (types partagés). Compile en WASM.

Sources : `PLAN` = `docs/PLAN.md` (sections « Format de pack », « Assets », « Langues ») ; `.gitignore` du dépôt ;
`docs/tech/collect.md` ; `packs/tea/game/index.toml` (proposition de schéma existante) ; `01`, `02`, `06`.

---

## 1. Arborescence

```
packs/common/
  pack.toml                    # [pack] id = "common", pas de base, pas de phase
  ids.toml                     # ids partagés : helper 0x233C, statuts communs
  party.toml                   # rôle -> job + dossier de players/ + hauteur d'apparition
  theme.toml                   # couleurs de télégraphes et de PNJ par défaut ("aoe", "bait", …)
  locales/en.ftl, fr.ftl       # textes génériques : rôles, fails génériques, boussole, fin de mécanique
  locales/game.<lang>.toml     # noms du jeu par id (générés, 06 §6) — HORS GIT par défaut (§7)
  bots/                        # réservé (comportements de bots réutilisables) ; vide en phase 1
  game/index.toml              # suivi par git
  game/**                      # HORS GIT — fichiers du jeu bruts partagés
  players/<dossier>/**         # HORS GIT — exports Meddle tels quels

packs/tea/
  pack.toml                    # id, version, moteur, base = "common", territoire, phases, strats
  ids.toml                     # AID / OID / SID / tethers / icônes / PNJ / statuts du combat
  party.toml                   # optionnel : surcharge clé par clé de common
  choices.toml                 # choix exposés (jetons)
  theme.toml                   # couleurs propres au combat
  phases/p1/timeline.toml      # points de départ, mécaniques du menu, entrées
  phases/p1/params.toml        # constantes des scripts (module p::)
  phases/p1/boss.rhai          # boss, adds, états de départ
  phases/p1/mechanics/*.rhai   # mécaniques
  strats/lpdu/strat.toml       # places, listes, paramètres, étapes déclaratives, toutes phases
  strats/lpdu/bots/p1.rhai     # décisions des bots, une phase par fichier (02 §13 point 2)
  strats/lpdu/phases/p1/timeline.toml   # optionnel : entrées propres à la strat (§3.5)
  strats/naur/ , strats/jp/    # même structure
  locales/en.ftl, fr.ftl       # textes du pack
  locales/game.<lang>.toml     # HORS GIT par défaut
  waymarks/lpdu.json           # format existant (§3.11)
  tests/*.toml                 # cas de test (mécanique + choix → résultat)
  game/index.toml              # suivi par git
  game/**                      # HORS GIT
  players/**                   # optionnel, HORS GIT
```

Écart au PLAN : `strats/<s>/bots/<phase>.rhai` au lieu de `strats/<s>/bots.rhai`, et `phases/<p>/params.toml`,
`theme.toml` en plus (raisons : `02` §3.1 et §13).

---

## 2. Montage en couches

### 2.1 Résolution

- Le moteur monte `packs/common` puis le pack du combat (`base = "common"`). Une seule base ; une base n'a pas de base
  (pas de chaîne de plus de deux couches en phase 1).
- **Fichier présent dans les deux couches au même chemin** : le combat remplace `common`, sauf pour les fichiers
  fusionnés (§2.2).
- **Listes de dossier** (`phases/p1/mechanics/*.rhai`, `tests/*.toml`, `players/*`) : union des deux couches, le
  combat l'emportant chemin par chemin.
- Chemins : séparateur `/`, relatifs à la racine du pack, sensibles à la casse ; deux chemins égaux à la casse près
  = erreur (`P010`), pour que Windows, macOS, Linux et un zip se comportent pareil.
- Chaque fichier résolu garde sa provenance `"<id de couche>:<chemin>"` (ex. `common:locales/en.ftl`) : affichée par
  `cli check --show-sources` (PLAN) et utilisée dans toutes les erreurs.

### 2.2 Fichiers fusionnés clé par clé

| Fichier | Règle |
|---|---|
| `ids.toml`, `party.toml`, `theme.toml`, `game/index.toml`, `locales/game.<lang>.toml` | fusion récursive des tables TOML ; à clé égale, la valeur du combat remplace ; tableaux et scalaires remplacés en entier ; **tableaux de tables** (`[[effect]]`) fusionnés par leur champ `id` (ou `key`) si chaque élément en a un, sinon remplacés en entier |
| `locales/<lang>.ftl` | fusion par identifiant de message Fluent : un message du combat remplace celui de `common` du même id (06 §3) |

Tous les autres fichiers (`pack.toml`, `choices.toml`, timelines, scripts, strats, tests) sont **remplacés** en
entier. Retirer une surcharge fait réapparaître la version commune (critère PLAN « Couches »). Il n'existe pas de
syntaxe de suppression d'une clé héritée (§9).

---

## 3. Schémas

Règle commune : `serde(deny_unknown_fields)` sur toutes les tables (une clé inconnue = erreur avec fichier:ligne:col,
le crate `toml` fournit l'intervalle). Les commentaires TOML portent la source de chaque valeur (règle PLAN).

### 3.1 `pack.toml`

```toml
format = 1                         # pack format version (this document)

[pack]
id = "tea"                         # == folder name
name = "tea-pack-name"             # i18n key
version = "0.1.0"                  # semver of the pack content
engine = "^0.1"                    # semver requirement on the script API version (sim-script API_VERSION)
base = "common"                    # absent for common
territory = 887                    # TerritoryType id (PLAN: "territoire 887")
default_strat = "lpdu"
strats = ["lpdu", "naur", "jp"]    # folders under strats/

[[phase]]
id = "p1"                          # index = order in this file (0-based, = TeaEvents phase index)
dir = "phases/p1"
label = "tea-p1-name"
pull_offset = 0.0                  # SEQ:42-43 default
arena = { shape = "circle", radius = 20.0, deathwall = "listed_not_counted" }   # P1:124-125, tea_arena.gd:172-176

[[phase]]
id = "p2"
dir = "phases/p2"
label = "tea-p2-name"
pull_offset = 112.9                # P2:166-167
arena = { shape = "circle", radius = 20.0, deathwall = "listed_not_counted" }   # P2:170-171

# p3: pull_offset = 484.5 (P3:234-235) ; p4: pull_offset = 0.0 (not overridden in Godot, SPEC §12.1 — kept for parity)
```

`packs/common/pack.toml` : `format`, `[pack]` avec `id = "common"`, `version`, `engine`, sans `base` ni `[[phase]]`.

### 3.2 `party.toml`

```toml
[spawn]
height = 0.43478                   # 1 sim unit / 2.3 (party_controller.gd:13-16, SPEC §2) ; yalms

[role.t1]
job = "WAR"                        # ClassJob abbreviation; the id is resolved by tools/collect into game/index.toml
player = "mt_Guerrière"            # folder under players/ (PLAN "Personnages joueurs")
[role.t2]
job = "GNB"
player = "ot_Pistosabreuse"
# h1 .. r2 likewise (8 entries required in common; a fight pack may override any subset)
```
Incohérence relevée (non tranchée) : P1:67-68 décrit `t2 = OT (DRK)` alors que l'export Meddle du rôle OT est
`ot_Pistosabreuse` (pistosabreur, PLAN « Personnages joueurs »). Sans effet sur la logique (le job n'entre dans
aucune règle) ; à trancher par l'utilisateur pour l'affichage.

### 3.3 `ids.toml`

```toml
# Flattened into the script module `ids::` : every key of [action], [tether], [icon], [misc] (names must be unique
# across these four tables).
[action]
AID_FLUID_SWING = 18864            # P1:14 [BM]
[tether]
TETHER_DOLL = 17                   # P1:33
TETHER_DRAINAGE = 3                # P1:34
[icon]                             # headmarker icon ids of the game (P2:1220-1221 …)
[misc]                             # any other integer constant a script needs by name

[status.water_res_down]            # key = logical status name (has_status/remove_status/hit vuln)
id = 1025                          # SID, P1:31
stackable = false                  # default false

[status.nisi]                      # one logical name, several SIDs (variants), 01 §8.1
ids = [2222, 2223, 2137, 2138]     # alpha beta gamma delta, NISI_SID P2:59 ; add_status(..., #{ variant: i })

[npc.liquid]                       # key = NPC definition name (spawn_npc def)
oid = 0x2C47                       # P1:36 (TOML hex integer)
name_id = 0                        # BNpcName id; 0 = unknown -> `name` key is used (06 §6)
name = "tea-npc-living-liquid"     # i18n key, required when name_id = 0
hitbox = 3.5                       # yalms
height = 6.0                       # visual height
color = "p1_liquid"                # theme.toml [npc] key
visible = true                     # default true
targetable = true                  # default true
```
`packs/common/ids.toml` déclare `[npc.helper]` : `oid = 0x233C`, `hitbox = 0.5`, `visible = false`,
`targetable = false` (SEQ:387-401).

### 3.4 `choices.toml`

```toml
[[choice]]
key = "p1_tornado1"                # unique in the pack ; "_" prefix reserved to hidden rolls
label = "tea-choice-p1-tornado1"   # i18n key
options = ["compass-n", "compass-ne", "compass-e", "compass-se", "compass-s", "compass-sw", "compass-w", "compass-nw"]
default = "random"                 # "random" | integer index (choice_or default, SEQ:658-666)
player_dependent = false           # true: "your …" choices (p2_lc_player, P2:334-339) ; UI shows them per focus slot
```
`options = "roles"` est un raccourci pour les 8 clés `role-t1` … `role-r2`. Les tirages cachés (`roll`,
`roll_shuffle`) ne sont pas déclarés ; ils apparaissent dans la liste des tirages du run (`01` §13.2).

**Options générées** (P3 seule en demanderait 24 + 24 + 70 + 24 + 12 = 154 écrites à la main, P3:284-296 ;
P4:296) : `options` peut être un générateur ; la liste est construite **une fois**, au chargement, dans un ordre
défini ici, et le script lit l'élément choisi avec `choice_items(key)` (`02` §5.2) au lieu de recalculer
l'énumération.

```toml
[[choice]]
key = "p3_inc_tethers"
label = "tea-choice-p3-inc-tethers"
options = { combinations = { of = "roles", k = 4 } }          # P3:286 _combos(ROLE_KEYS, 4) -> 70
item_label = { join = "+", item = "role-short" }              # "MT+OT+H1+H2" (P3:287, ROLE_SHORT P3:128)
default = "random"

[[choice]]
key = "p3_inc_spheres"
label = "tea-choice-p3-inc-spheres"
options = { permutations = ["WN", "WF", "EN", "EF"] }          # P3:289 _perms(...) -> 24
item_label = { join = ", ", item = "raw" }                     # P3:290
default = "random"
```
- Générateurs : `{ permutations = [...] | "roles" }`, `{ combinations = { of = [...] | "roles", k = n } }`,
  `{ ordered_pairs = [...] | "roles" }` (paires `(a, b)`, `a != b`).
- Ordre d'énumération : celui des fonctions Godot `_perms` / `_combos` de la phase source, à **relire et recopier
  exactement** par l'agent de `pack` (non lu cette nuit : l'index forcé par l'oracle, `--choice=k=v`, dépend de cet
  ordre).
- `item_label` : `item = "role"` (nom de rôle localisé), `"role-short"` (messages `role-short-t1` … de `common`,
  `06` §3.1), `"raw"` (l'élément tel quel, identifiant non traduit) ; `join` = séparateur. Un libellé à phrase
  (`"Tether %s · Shared %s"`, P3:293) : `item_label = { message = "tea-opt-p3-inc-dps" }`, les éléments passés en
  arguments `$a`, `$b`… du message.
- Le nombre d'options d'un choix généré est connu au chargement : `choice(key)` le prend dans la déclaration.

### 3.5 `phases/<p>/timeline.toml`

```toml
[[start]]                 # start points, in order; the first one must have t = 0.0
key = "pull"
label = "tea-p1-start-pull"
t = 0.0

[[mechanic]]              # menu entries
key = "protean_1"
label = "tea-p1-mech-protean-1"
start = "protean_1"       # a [[start]] key
end = 76.0                # seconds; omit = end of phase (last entry + 0.5 s, SEQ:306-307)
choices = ["p1_tornado1"] # tokens shown on this block

[[entry]]
t = 63.5                  # seconds since phase start, or "p::NAME"
call = "protean_stack"    # function name, Mechanics and/or Strat set (02 §3.2)
args = [1]                # TOML values ; "ids::NAME" / "p::NAME" strings are replaced by the ids.toml / params.toml value

[[entry]]                 # generated entries: one per k (P2:218-222: 4.13 + 2.2 * k, k = 0..9)
id = "hawk_salvo"         # optional name, used by anchors
repeat = { k = [0, 9], t0 = 4.13, every = 2.2 }   # t = t0 + every * k ; "$k" in args = k
call = "hawk_salvo"
args = ["$k"]

[[entry]]                 # anchored entry: t = t(anchor) + offset (P2:226: alphas[i] - 1.6)
at = "alpha_sword"        # an entry id ; with repeat on both, the k-th anchors the k-th
offset = -1.6
repeat = { k = [0, 3] }
call = "lc_lock_pair"
args = ["$2k+1"]          # P2:226 "2 * i + 1" ; accepted forms: "$k", "$<a>k+<b>"
```
- `repeat` : `{ k = [a, b], t0, every }` (pas régulier) ou `{ ts = [t_0, t_1, …] }` (instants listés, `k` = rang,
  ex. `alpha_sword` : `ts = [11.59, 16.26, 20.88, 25.55]`, P2:223) ; avec `at`, `{ k = [a, b] }` seul. Expansion
  faite par `pack` au chargement ; `cli check --show-timeline` (05 §2.2) imprime la liste développée.
- `[[start]]` : `reach = "script" | "replay"` (`01` §15.1). Défaut `"replay"` (aucun code) ; TEA déclare `"script"`
  pour tous ses départs > 0 (parité oracle). `skip_to` reçoit la `key`, jamais un rang (T030 : un `skip_to` qui
  compare son argument à un **entier** littéral est refusé).
- Une valeur commune à `t` et à un argument (ex. `FINAL_JUDGMENT_YELL_T`, P2:282 et P2:382 ; `FW_SNAP[0]`,
  P4:361-362) s'écrit une fois dans `params.toml` et se cite `"p::NOM"` aux deux endroits (T013 si inconnue).
- Les entrées sont **triées au chargement** par `(fire_tick, source, ordre de déclaration)`, après expansion des
  `repeat` et des ancres : l'ordre du fichier n'a pas de sens (Godot range aussi les clés de la piste par temps). Un
  ordre de fichier non trié n'est plus signalé (l'ancien avertissement T021 aurait fait échouer `cli check --werror`
  sur la timeline P2 telle quelle, P2:260-261 : 85.60 avant 82.6).
- Doublons de temps permis, exécutés dans l'ordre de déclaration (`01` §2.3).
- **Timeline de la strat** `strats/<s>/phases/<p>/timeline.toml` : seulement des `[[entry]]` (pas de `[[start]]` ni
  de `[[mechanic]]`), fusionnées dans la timeline de la phase pour cette strat ; `source = Strat`, elles n'appellent
  que l'ensemble Strat (T015). C'est là que vont les instants de chorégraphie propres à une strat (ex. LPDU :
  `nisi_pass_go` 68,3 et 100,6, `nisi_pass_back` 70,6 et 104,2, `wl_positions` 74,0 et 104,5, P2:251-255,
  P2:275-277) quand une autre strat en a besoin d'autres.
Contraintes : `t` des `[[start]]` et `end` multiples de 1/60 s (sinon `T020`).

### 3.6 `phases/<p>/params.toml`

Table plate `NOM = valeur` (entier, flottant, booléen, chaîne-clé, tableau de 2 flottants = `Vec2`, tableau),
exposée en `p::NOM` (`02` §3.1). Noms en `MAJUSCULES_SOULIGNÉES`. Exemple complet : `02` §10.2.

### 3.7 Scripts `.rhai`

Voir `02` §3 : seulement des `fn` au niveau racine ; un nom de fonction unique par ensemble.

### 3.8 `strats/<s>/strat.toml` et `strats/<s>/bots/<p>.rhai`

```toml
[strat]
key = "lpdu"
label = "tea-strat-lpdu"
phases = ["p1", "p2", "p3", "p4"]    # a phase absent here falls back to default_strat with a visible warning
source = "…"                          # where the placements come from (toolbox, guide)

[p1]
frame = "rel"                         # "rel" (offsets, relative north up, rotated by rel()) | "xiv" (absolute XIV)

[p1.points]                           # single points, Vec2
BOSS_CENTER = [-0.1, -1.6]

[p1.tables.POS_PULL]                  # role -> Vec2 ; 8 roles unless `roles = [...]` lists a subset
frame = "rel"                         # optional per-table override
t1 = [-0.1, -7.3]
# … h1 .. r2

[p3.tables.WH_ACTIVE]                 # non-role keys: `keys` declares the exact key set (P3:188, LC numbers 1,2,5,6)
frame = "xiv"
keys = ["1", "2", "5", "6"]
"1" = [86.6, 86.6]
"2" = [113.4, 86.6]
"5" = [86.6, 86.6]
"6" = [113.4, 86.6]

[p4.tables.BETA_W2_A]                 # a value may name a [p4.points] entry instead of a Vec2 (P4:205-206 BETA_DN_W2_A)
keys = ["0", "1", "2", "3", "4", "5", "6", "7"]
"2" = "BETA_DN_W2_A"
# …

[p3.tables.INC_TETHER_SPOTS]          # nested: a key -> list of points (P3:150-152)
keys = ["W", "E"]
W = [[118.0, 100.0], [112.7, 87.3]]
E = [[82.0, 100.0], [87.3, 87.3]]

[p3.lists]                            # ordered arrays of points, read with points(name) (02 §5.8)
WH_WAIT_W = [[81.0, 100.0], [81.0, 100.0], [81.0, 100.0]]   # P3:194

[p2.params]                           # module sp:: : numbers, strings, arrays, maps (02 §3.1)
NISI_PARTNER = { m1 = "t1", r2 = "h2", r1 = "t2", m2 = "h1" }   # P2:97 role -> role
# + any per-strat number, string or array (delays, distances), each with its source line in a comment

[p2]
values = ["wl_lightning_holder"]      # strat_value names the mechanics may ask (02 §3.4) ; every strat defines them (G003)

[[p1.step]]                           # declarative choreography (02 §5.8), full example 02 §10.7
on = "protean_visible_cast"
when = { phase_time_le = "p::SERIES2_AFTER" }
delay = "sp::PROTEAN1_SPREAD_DELAY"
table = "POS_PROTEAN_A"
north = "mech.north1"
```
- Valeur d'une table : `Vec2` (`[x, z]`), nom d'un point de `[<p>.points]`, ou liste de `Vec2` (table imbriquée).
- Tables à clés de rôle : 8 rôles, ou le sous-ensemble `roles = [...]`. Tables à autres clés : `keys = [...]`
  obligatoire, et exactement ces clés (G001).
- `[<p>.params]` : scalaires, chaînes, tableaux, cartes ; une carte dont les clés sont des rôles et les valeurs des
  rôles est vérifiée (G004). Ce sont les constantes « de strat » qu'un fichier `.rhai` ne peut pas déclarer (S002).
- `[[<p>.step]]` : `on` (nom d'appel de timeline de la phase), `when` (optionnel : `phase_time_le` / `phase_time_gt`
  avec un nombre ou `"p::NOM"`), `delay` (nombre ou `"sp::NOM"`, défaut 0), `table`, `north` (nombre,
  `"mech.<propriété>"` lue dans `mech_state()` au déclenchement, ou `"sp::NOM"`), `roles` (sous-ensemble),
  `override = { <rôle> = "<point>" }`. Compilées en appels de `after` + `move_step` (`02` §5.8) ; G005 si `on` n'est
  appelé par aucune entrée de la phase.

Une strat ne contient que des places et des décisions (PLAN) ; `cli check` refuse dans `bots/*.rhai` les appels
réservés aux mécaniques (`02` §5). Exemple complet : `02` §10.7-10.8.

#### 3.8.1 Héritage d'une strat (`base`)

Ajout du 02/12 (nuit 3) : les quatre agents de traduction avaient signalé le même blocage, le format n'avait aucun repli
par clé vers une autre strat (et `phases = []` couvre toutes les phases : une strat vide ne pouvait pas exister). Une
strat peut déclarer :

```toml
[strat]
key = "naur"
label = "tea-strat-naur"
base = "lpdu"                          # une autre strat du même pack, listée dans `strats` de pack.toml
phases = ["p1", "p2", "p3", "p4"]
expects = ["points", "tables", "lists", "steps", "functions"]   # optionnel : genres de clé qu'elle doit définir elle-même
shared = ["p1.points.BOSS_PULL"]       # optionnel : clés volontairement identiques à la base (plus de G006)
```

Règles (appliquées par `strat::resolve`, une fois par strat ; le script host lit ensuite des données déjà complètes) :
- Chaîne : `base` peut être elle-même une strat avec `base` ; la plus proche qui définit une clé gagne. Une base absente
  de `strats` ou un cycle est G008.
- Unité d'héritage, par phase : `frame` ; chaque **point** ; chaque **table** (remplacée en entier : ses 8 rôles ou la
  même liste `keys` / `roles`) ; chaque **liste** ; chaque **paramètre** `sp::` ; chaque nom de **`values`** ; les
  **étapes** `[[<p>.step]]` par valeur de `on` (toutes les étapes d'un même `on` remplacent celles de la base, à leur
  place) ; les étapes de **guide** par `id` ; la **timeline** de strat `strats/<s>/phases/<p>/timeline.toml` (fichier
  entier de la strat, sinon celui de la base la plus proche).
- Les références sont résolues **après** la fusion : une étape ou une table de la base qui cite un point ou lit
  `sp::X` voit la valeur de la strat chargée. Chaque table est lue dans le cadre (`frame`) de la couche qui l'a écrite.
- Scripts : `strats/<s>/bots/<p>.rhai` d'une strat avec base ne contient que les fonctions qu'elle remplace ou ajoute.
  L'ensemble Strat d'une phase est la chaîne de fichiers, base d'abord : une fonction d'un fichier plus tardif remplace
  celle de même nom d'un fichier plus ancien (même nombre de paramètres, sinon erreur S003) ; les autres viennent de
  la base. Une strat dont aucun fichier `.rhai` n'existe pour la phase prend celui de sa base (pas de G002).
- `phases` d'une strat reste la liste des phases que la strat couvre ; une strat sans clé propre pour une phase la
  couvre quand même par héritage si elle la liste.
- Comportement : une strat qui n'a défini aucune clé joue exactement comme sa base. Test : le journal d'une mécanique
  de chaque phase de TEA avec `naur` et `jp` est identique à celui de `lpdu`, à la ligne d'en-tête près (qui nomme la
  strat).

`cli check` rapporte, par strat avec base et par phase :
- `G007` (info) : par genre de clé, combien sont héritées, lesquelles sont redéfinies (`overridden`) ou nouvelles (`new`) ;
  les fonctions de bot sont rapportées par `sim-script` (il compile les fichiers).
- `G006` (avertissement) : les clés des genres de `expects` encore héritées et non listées dans `shared` : le travail
  qui reste à décrire. `expects` vaut par défaut `points, tables, lists, steps` ; `params`, `values`, `functions`,
  `guide` et `timeline` sont des genres valides. Une valeur inconnue dans `expects` est G008.
- `G008` : base inconnue ou cyclique, genre inconnu dans `expects` ; avertissement si un chemin de `shared`
  (`p1.tables.POS_PULL`, `p2.functions.setup`) ne désigne aucune clé de la strat ni de ses bases.

Squelettes TEA : `packs/tea/strats/naur` et `strats/jp` déclarent `base = "lpdu"`, n'ont aucune clé propre et un
README (français) qui liste, mécanique par mécanique, les clés et fonctions à décrire (générés à partir des fichiers
LPDU). Aucune position NAUR ou JP n'y est inventée.

#### 3.8.2 Métadonnées de guide (optionnelles)

Pour la page de guide du site (PLAN « Site web : plus large que le sim »), une strat peut décrire ses étapes sans
script. Section optionnelle par phase, écrite par une personne ; rien n'en est lu par la simulation :

```toml
[[p1.guide]]
id = "tornadoes_1"                    # nom stable ; une strat avec base remplace l'étape de même id
mechanic = "opening_tornadoes_1"      # clé [[mechanic]] de la timeline de la phase (G009 si inconnue)
title = "tea-guide-p1-tornadoes-1"    # clé i18n (L001 si absente de en.ftl)
text = "tea-guide-p1-tornadoes-1-text"          # clé i18n, texte pour tous les rôles
show = ["POS_PULL", "BOSS_PULL"]      # tables / points / listes à dessiner pour cette étape (G009 si inconnus)
roles = { t1 = "tea-guide-p1-tornadoes-1-t1" }  # clé de rôle -> clé i18n du texte propre à ce rôle (G009 si pas un rôle)
```

L'ordre des étapes est l'ordre du fichier ; rattachées à une mécanique, elles héritent de son nom, de son libellé et de
ses bornes de temps (`[[mechanic]]`). L'analyse de ce qui manque aujourd'hui pour générer une page sans exécuter de
script est dans `docs/tech/strats-and-names.md` §3.

### 3.9 `theme.toml`

```toml
[telegraph]                     # telegraph colour keys used by show_* / bait_* (RGBA 0..1)
aoe = [1.0, 0.45, 0.15, 0.6]    # SEQ:687 (common)
bait = [1.0, 0.55, 0.2, 0.28]   # SEQ:749 (common)
[npc]                           # NPC tint keys
```
Le client peut remplacer chaque couleur (réglage d'accessibilité, PLAN « Confort ») ; le pack ne fournit que les
valeurs par défaut.

### 3.10 `locales/`

`<lang>.ftl` (Fluent) et `game.<lang>.toml` : `06-i18n.md`.

### 3.11 `waymarks/<strat>.json`

PLAN : « format existant ». Le format n'a pas été lu cette nuit (§9) ; les presets Godot `LPDU TEA`, `Cardinals`,
`Intercards` sont en coordonnées XIV dans GLO:22-41. Contrat minimal : un fichier par strat, des marqueurs
`A B C D 1 2 3 4` en coordonnées XIV ; le schéma exact sera fixé par l'agent qui porte les marqueurs.

### 3.12 `tests/*.toml`

```toml
[run]
phase = "p1"
mechanic = "protean_1"            # or: start = "<start key>" (whole phase from there) ; or full_pull = true
strat = "lpdu"
seed = 0                          # optional, default 0
choices = { p1_tornado1 = 1 }     # forced values ; hidden rolls with their "_" key
pilots = "bots"                   # "bots" (all slots bots, = Godot --spectate)

[expect]
clean = true
fail_count = 0
dead = []                          # role keys
fails = []                         # optional: fail lines rendered in English, exact text, in order
oracle = "oracle/p1/m3_protean_1__default.jsonl"   # optional: run the parity diff when the file exists

[[expect.action_before]]          # optional, repeatable: entity X uses `action` lead_s (+- tol_s) before an event `before` touching X
action = 3                        # aid of the action used by X (action_effect with src = X)
before = 18484                    # aid of the action_effect that touches X (X in its `targets`; who = "source": its `src`)
lead_s = 10.0                     # seconds, >= 0
tol_s = 0.0167                    # seconds, >= 0, default 0.02
```
Chemins de `oracle` relatifs à la racine du dépôt. Les tests tournent en CI sans `game/` (la logique n'en dépend
pas, PLAN « Vérification »).

### 3.13 `game/index.toml` (propriété de `tools/collect`)

Contrat minimal pour que `cli check` vérifie la présence des fichiers ; le schéma détaillé (actions → TMB/AVFX/
animation, PNJ → modèle/squelette/matériaux, statut → icône, tether/lock-on → AVFX, territoire → LGB/SGB) est fixé par
les agents de `tools/collect` et `xivformats`. Règles posées ici :
- `format = 1` en tête ;
- toute valeur de chaîne qui finit par une extension du jeu (`.avfx .atex .tex .mdl .mtrl .pap .sklb .tmb .sgb .lgb
  .amb .shpk .eid`) est un chemin du jeu relatif à `game/` : `cli check` vérifie qu'il existe **si** `game/` est
  présent ;
- les tables par id utilisent des clés décimales en chaîne : `[action."18466"]`, `[npc."11335"]` (TOML n'a pas de
  clé hexadécimale) ;
- la table `[[effect]]` existante (`packs/tea/game/index.toml` : `id`, `role`, `avfx`, `dependencies`) reste valide.

### 3.14 `players/`

Dossiers d'exports Meddle tels quels (PLAN) ; `party.toml` les désigne. `pack` ne lit pas leur contenu (c'est
`xivformats`) ; `cli check` vérifie seulement l'existence du dossier quand `players/` existe.

### 3.15 `hp.toml` : PV attendus (décision R8 du 02/12/2026)

Le sim ne simule pas les dégâts du groupe. Une courbe donne les PV qu'une entité **devrait** avoir au plus pour que le
groupe passe. C'est la barre de vie de l'interface et ce que lisent les exigences. Fichier de la couche du combat.

```toml
[curve.liquid]                 # clé de la courbe
npc = "liquid"                 # définition ids.toml : courbe posée automatiquement à l'apparition (facultatif)
phase = "p1"                   # seulement dans cette phase (facultatif)
key = "pa"                     # seulement pour cette clé de script (facultatif ; ex. le boss et pas ses clones)
max_hp = 3356051               # facultatif : l'interface peut afficher PV = % × max / 100
source = "…"                   # documentation
points = [
  { t = 0.0, hp = 100.0 },                         # temps de phase (s)
  { entry = "hand_of_pain", n = 2, hp = 22.7 },    # n-ième entrée de la frise qui appelle ce nom (+ offset = s)
  { at = "spawn", hp = 100.0 },                    # au moment où la courbe est posée
  { at = "phase_end", hp = 0.0 },                  # fin de la phase (dernière entrée + 0,5 s)
]
require = [{ when = "remove", at_most = 24.9, fail = "clé-de-texte" }]   # exigence (facultatif)

[[gap]]                        # exigence entre deux entités (facultatif, répétable)
curves = ["liquid", "hand"]    # deux clés de courbe déclarées
entry = "hand_of_pain"         # à chaque entrée de la frise de la phase courante qui appelle ce nom (+ offset = s)
at_most = 5.0                  # |PV(a) − PV(b)| ≤ at_most points
fail = "clé-de-texte"          # arguments : gap, a, b, max (à une décimale)
source = "…"                   # documentation
```

Règles :
- **Points.** Chaque point a exactement un de `t`, `entry` (avec `n` et `offset` facultatifs), `at`.
- **Interpolation.** Linéaire entre deux points dans l'ordre du temps. Deux points au même instant font une marche. Avant
  le premier point, la valeur est celle du premier ; après le dernier, celle du dernier.
- **Pose de la courbe.** Elle est posée à l'apparition d'une entité dont la définition (et la phase, et la clé) correspond.
  Sinon, un script la pose avec `set_hp_curve(clé_pnj, clé_courbe, #{ args })` ; les `args` vont au texte d'échec.
- **Exigence.** `when = "remove"` : quand l'entité quitte le monde (absorbée, retirée), ses PV doivent être ≤ `at_most`.
  Sinon un fail est émis avec le texte `fail` (arguments : ceux de `set_hp_curve`, plus `hp`, à une décimale).
- **Écart (`[[gap]]`).** À l'image de chaque entrée `entry` (+ `offset`) de la phase courante, si une entité vivante
  porte la courbe `a` et une autre la courbe `b`, l'écart de leurs PV doit être ≤ `at_most`. Sinon un fail est émis
  avec le texte `fail`. Si l'une des deux manque, rien n'est vérifié. Moteur : `HpGapDef`, `RunDefs::hp_gaps`.
- **Ce que voient les scripts et le client.**
  - Script : `hp_pct(clé)` donne la valeur courante.
  - Vue client : `NpcView::hp` (`HpBar { pct, max_hp, points }`) ; le delta de session transporte les points et le
    client recalcule `pct` avec son horloge.
  - Journal : une ligne `hp` `{id, pct}` à chaque point atteint (ajout par rapport à l'oracle Godot, ignoré par le
    comparateur).
- **Validation.**
  - P011 : définition `npc` inconnue, point mal formé, `hp` hors 0..100, `when` inconnu, `[[gap]]` sur une courbe non
    déclarée ou avec `at_most` négatif.
  - P012 (`cli check`) : clé `fail` absente de `en.ftl` (courbes et écarts).
  - Au premier run, un `entry` introuvable dans la phase est une erreur de script.

### 3.16 Options du pack : `pack.toml [[option]]` (décision R9 du 02/12/2026)

Les réglages propres à un combat sont déclarés par le pack, pas par les réglages globaux de l'application.

```toml
[[option]]
id = "show_clone_text"
label = "tea-option-show-clone-text"              # clés i18n
description = "tea-option-show-clone-text-desc"
category = "aid"                                  # "aid", "display", …
type = "bool"                                     # seul type pour l'instant
default = false
```

- **Lecture.** Un script lit la valeur avec `option(id)` (un id inconnu est une erreur de script).
- **Valeurs du run.** Le run reçoit les valeurs dans `RunConfig::options` (ou `RunRequest::options` pour une session) ;
  une option absente prend sa valeur par défaut.
- **Vue client.** Elle expose les valeurs en vigueur : `WorldView::options`, transportée par le delta de session.
- **Validation.**
  - P011 : id en double, type ou défaut non supporté.
  - P012 (`cli check`) : `label` ou `description` absent de `en.ftl`.

---

## 4. Ce que `pack` charge, et ce qu'il ne charge pas

- **Fichiers logiques** (chargés en mémoire au montage, petits) : `pack.toml`, `ids.toml`, `party.toml`,
  `choices.toml`, `theme.toml`, `phases/**`, `strats/**`, `locales/**`, `waymarks/**`, `tests/**`,
  `game/index.toml`.
- **Fichiers du jeu et joueurs** (`game/**` sauf l'index, `players/**`) : jamais lus par `pack` ; il fournit
  seulement la résolution en couches d'un chemin (`Pack::resolve_game_path`) pour `xivformats`.
- Sources : dossier (natif), mémoire (tests, navigateur). Navigateur : la liste des fichiers logiques vient d'un
  `manifest.json` (chemins + SHA-256) écrit par `cli pack manifest` et servi à côté du pack ; le navigateur télécharge
  ces fichiers puis monte une source mémoire. Zip : plus tard (même trait).

---

## 5. Validation (`cli check`)

Chaque diagnostic : `sévérité code fichier:ligne:col message`. `error` fait échouer `check` ; `warn` non.

| Code | Sévérité | Règle |
|---|---|---|
| P001 | error | `pack.toml` absent, illisible, `format` non pris en charge |
| P002 | error | `[pack].id` différent du nom du dossier ; `base` introuvable ; base avec une base |
| P003 | error | `engine` incompatible avec la version d'API de `sim-script` |
| P010 | error | deux chemins égaux à la casse près |
| P011 | error | clé TOML inconnue, type faux, TOML invalide |
| I001 | error | nom en double dans `[action] [tether] [icon] [misc]` d'`ids.toml` (après fusion) |
| I002 | error | `[npc.*]` sans `oid`, ou `name_id = 0` sans `name` |
| C001 | error | clé de choix en double, `_` en tête, moins de 2 options, `default` hors plage |
| C002 | error | générateur d'options invalide (`k` hors plage, liste vide, `item_label` inconnu) |
| T001 | error | premier `[[start]]` avec `t != 0` ; `start` d'une mécanique inconnu ; `end <= t` du départ ; `reach` inconnu |
| T010 | error | `call` défini ni dans les Mécaniques de la phase, ni dans la Strat (vérifié **pour chaque strat** de `strats`) |
| T011 | error | nombre d'`args` différent du nombre de paramètres de la fonction appelée |
| T012 | error | `"ids::NOM"` inconnu dans `args` |
| T013 | error | `"p::NOM"` inconnu dans `t` ou `args`, ou de type non numérique dans `t` |
| T014 | error | `at` : id d'entrée inconnu, ou nombres de `repeat` différents entre l'ancre et l'entrée ; `"$…"` mal formé |
| T015 | error | entrée d'une timeline de strat dont le `call` n'est pas défini dans l'ensemble Strat |
| T020 | error | `t` d'un départ ou `end` non multiple de 1/60 s (à 1e-9 près) |
| T030 | error | `skip_to` compare son argument à un entier littéral (les départs sont des clés, §3.5) |
| S001 | error | erreur de compilation Rhai (fichier:ligne:col) |
| S002 | error | instruction au niveau racine d'un `.rhai` (autre que `fn`) |
| S003 | error | nom de fonction en double dans un ensemble |
| S004 | error | crochet avec une mauvaise arité (`setup()`, `skip_to(start_key)`, `on_tick()`, `may_overlap(a, b)`, `on_teardown()`) |
| S005 | error | appel d'une fonction réservée aux mécaniques dans `strats/*/bots/*.rhai` (analyse des noms appelés) |
| S006 | warn | littéral de chaîne qui ressemble à du texte affiché (`06` §5) |
| S007 | error | `this` à l'intérieur d'une fermeture `\|…\|` (analyse de l'AST de chaque fermeture ; `02` §3.4, règle 10) |
| S008 | error | fermeture passée à `bait_circle` / `bait_cone` / `after` (ces fonctions prennent un nom) |
| S009 | error | premier argument littéral de `after()`, `bait_*` (noms), `slide_to` (`on_done`) : fonction absente de l'ensemble, ou arité différente de la longueur du tableau d'arguments littéral |
| S010 | error | propriété `this.x` lue quelque part dans l'ensemble mais jamais affectée dans `setup()` (ni dans une fonction appelée en méthode depuis `setup()`, transitivement) |
| S011 | warn | itération sur `.keys()` / `.values()` d'une map, ou `for x in <map>` : ordre trié (pas l'ordre d'insertion Godot, `02` §9 règle 3) ; muet avec le commentaire `// sorted-ok` sur la ligne |
| G001 | error | `strat.toml` : table à clés de rôle sans ses 8 rôles (ou sans la liste `roles`) ; table à `keys` dont les clés diffèrent ; cadre inconnu ; nom de point inconnu dans une table |
| G002 | warn | phase listée dans `pack.toml` sans `strats/<s>/bots/<p>.rhai` pour une strat déclarée |
| G003 | error | un nom de `values` (`strat_value`) non défini dans l'ensemble Strat d'une des strats |
| G004 | error | `[<p>.params]` : carte rôle → rôle avec une clé ou une valeur qui n'est pas un rôle |
| G005 | error | `[[<p>.step]]` : `on` jamais appelé par la timeline, table / point / paramètre inconnu |
| G006 | warn | strat avec `base` : clés des genres de `expects` (défaut : points, tables, listes, étapes) encore héritées de la base et absentes de `shared` (§3.8.1), par phase ; les fonctions de bot sont rapportées par `sim-script` |
| G007 | info | strat avec `base` : par phase et par genre, nombre de clés héritées, liste des clés redéfinies et nouvelles |
| G008 | error | `base` inconnue ou cyclique, genre inconnu dans `expects` (avertissement : chemin de `shared` sans clé correspondante) |
| G009 | error | `[[<p>.guide]]` : mécanique inconnue, nom de `show` qui n'est ni point, ni table, ni liste, clé de `roles` qui n'est pas un rôle |
| L001 | error | clé référencée absente de `en.ftl` (champs `label`, `options`, `name` des TOML ; littéraux de `t("…")` dans les scripts) |
| L002 | error | `en.ftl` invalide (Fluent) ; clé du pack qui ne commence pas par `<id du pack>-` (sauf `common`) |
| L003 | warn | clé présente en `en` absente d'une autre langue (liste par langue, PLAN « Langues ») |
| H001 | error | couleur de thème hors [0, 1] ou sans 4 composantes |
| A001 | error | `game/` présent et fichier cité par `game/index.toml` absent |
| A002 | info | `game/` absent (diffusion publique) : la logique est vérifiée quand même |
| A003 | error | `players/` présent et dossier cité par `party.toml` absent |
| R001 | error | **essai à blanc** : chaque mécanique de chaque phase, pour chaque strat, pilotes bots, jusqu'à la fin, sans `ScriptError` ni dépassement de budget ; d'abord choix par défaut et graine 0, puis **chaque option de chaque choix déclaré** au moins une fois (balayage un facteur à la fois : les autres choix gardent leur défaut) |
| R002 | error | un `tests/*.toml` ne donne pas le résultat attendu |

`R001`/`R002` peuvent être sautés (`--no-run`). Seule l'exécution prouve qu'une clé de texte calculée existe (L001
ne voit que les littéraux) : une clé absente à l'exécution est une erreur du run (`06` §4). Coût de R001 : la somme
des nombres d'options des choix d'une mécanique, par strat (P1 « Opening + Tornadoes 1 » : 8 + 3 + 2 = 13 runs,
P1:142 ; P3 avec ses choix générés : plusieurs centaines) ; `--quick` limite R001 au run par défaut.

Le contrôle « ship propre » (aucune occurrence de mots liés à la couche de développement dans les packs) n'est
**pas** un code de `pack` : le binaire qui chercherait ces mots les contiendrait. Il vit dans `tools/ship-check`
(`07` §5.5), qui parcourt les chemins et contenus des packs diffusés.

---

## 6. Versions

- `format` (entier) : version de ce document. Le moteur lit les formats qu'il connaît, refuse les autres (P001).
- `[pack].version` (semver) : version du contenu, affichée, comparée en multijoueur.
- `[pack].engine` (exigence semver) : version de l'API de scripts (`sim_script::API_VERSION`, semver) ; une fonction
  ajoutée = mineure, une fonction retirée ou changée = majeure.
- **Hash de logique** (`[u8; 32]`, SHA-256) : sur la liste triée des `(chemin, octets)` des fichiers qui influencent la
  simulation, après montage des couches : `pack.toml`, `ids.toml`, `choices.toml`, `phases/**`, `strats/**` des deux
  couches. Exclus : `locales/**` (chaque client affiche dans sa langue), `theme.toml`, `party.toml`, `waymarks/**`,
  `tests/**`, `game/**`, `players/**`. C'est ce hash que la session compare (`04` §3) et que `RunDefs` porte
  (`01` §4.1).

---

## 7. Git et diffusion

- `.gitignore` actuel : `/packs/*/game/**` sauf `!/packs/*/game/index.toml`, et `/packs/*/players/`. Incohérence
  relevée : PLAN dit « `game/` et `players/` ne sont jamais commités », alors que `game/index.toml` est suivi
  (`docs/tech/collect.md` : l'index ne contient que des chemins). Décision ici : l'index est suivi (il ne contient
  aucune donnée du jeu, seulement des chemins), à confirmer par l'utilisateur.
- `locales/game.<lang>.toml` : **hors git par défaut** (ligne à ajouter au `.gitignore` par l'orchestrateur :
  `/packs/*/locales/game.*.toml`), tant que l'utilisateur n'a pas tranché le statut des noms issus de
  `ffxiv-datamining` / `v2.xivapi.com` (`docs/tech/i18n-sources.md` §5). Réversible.
- Diffusion privée = pack complet ; publique = sans `game/` ni `players/` (PLAN).
- Aucun fichier d'extension optionnelle dans un pack : ses scripts et presets vivent hors de `packs/` ; la
  vérification se fait par un outil séparé sur les packs diffusés, jamais par `pack` ni par `cli`.

---

## 8. API Rust de la crate

```rust
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackPath(String);                      // normalised, '/' separated, no leading '/'

pub trait PackSource {
    fn id_hint(&self) -> String;                  // folder name, for P002
    fn list(&self) -> Result<Vec<PackPath>, PackError>;
    fn read(&self, path: &PackPath) -> Result<Vec<u8>, PackError>;
}
pub struct DirSource { pub root: std::path::PathBuf }      // native only (cfg(not(target_arch = "wasm32")))
pub struct MemorySource { pub id: String, pub files: std::collections::BTreeMap<PackPath, Vec<u8>> }

pub struct ResolvedFile { pub path: PackPath, pub layer: String, pub bytes: std::sync::Arc<[u8]> }

pub struct Pack {
    pub manifest: PackManifest,                   // pack.toml of the fight layer (+ base id)
    pub files: std::collections::BTreeMap<PackPath, ResolvedFile>,   // logic files after layering
    pub ids: IdsDef,
    pub party: PartyDef,
    pub choices: Vec<xivsim_sim_core::ChoiceDecl>,
    pub phases: Vec<PhaseFiles>,                  // timeline + params + script paths per phase
    pub strats: std::collections::BTreeMap<String, StratDef>,
    pub theme: ThemeDef,
    pub locales: LocaleFiles,                     // raw .ftl and game.*.toml per language (06)
    pub logic_hash: [u8; 32],
}

pub fn mount(base: Option<&dyn PackSource>, fight: &dyn PackSource) -> Result<Pack, Vec<Diagnostic>>;

impl Pack {
    pub fn run_defs(&self, strat: &str) -> Result<xivsim_sim_core::RunDefs, Vec<Diagnostic>>;
    pub fn resolve_game_path(&self, game_path: &str) -> Option<(String /* layer */, PackPath)>;
    pub fn check_static(&self) -> Vec<Diagnostic>;   // codes P/I/C/T/G/L/H/A of §5 (S* = sim-script, R* = cli)
    pub fn sources(&self) -> impl Iterator<Item = (&PackPath, &str /* layer */)>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Severity { Error, Warn, Info }
#[derive(Clone, Debug)]
pub struct Diagnostic { pub severity: Severity, pub code: &'static str, pub file: String, pub line: u32, pub col: u32, pub message: String }

pub mod i18n;   // Localizer (06 §7)
```

---

## 9. Choix faits sans preuve (à vérifier)

1. Fusion des tableaux de tables par `id`/`key` : non spécifiée par le PLAN.
2. Pas de syntaxe pour supprimer une clé héritée de `common`.
3. Liste des fichiers du hash de logique (en particulier l'exclusion de `party.toml` et des `locales`).
4. `game.<lang>.toml` hors git en attendant la décision de l'utilisateur.
5. Format de `waymarks/*.json` non lu.
6. Liste des extensions reconnues comme chemins du jeu dans `game/index.toml`.
7. Contrôle « ship propre » appliqué aux packs : fait par un outil séparé, pas par `pack` (ancien code X001 retiré).
8. Générateurs d'options (§3.4) : ordre d'énumération à recopier des fonctions `_perms` / `_combos` de Godot (non lu).
9. Étapes déclaratives de strat et canal `strat_value` (§3.8) : schéma conçu à partir de P1 et des sites P2-P4 cités
   par la revue ; à compléter lors du portage de P2-P4.
10. Héritage de strat (§3.8.1) : granularité (table entière, étapes par `on`, timeline en fichier entier, fonction par
    nom), genres attendus par défaut et métadonnées de guide (§3.8.2) conçus cette nuit ; aucune source de jeu, aucune
    strat réelle avec des clés propres n'existe encore pour les éprouver (seuls les squelettes `naur` et `jp`, et des
    fixtures de test).
