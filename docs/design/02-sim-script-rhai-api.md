# 02 — `sim-script` : hôte Rhai et API des scripts de pack

Statut : contrat d'implémentation (phase 1). Crate `crates/sim-script`, paquet `xivsim-sim-script`. Dépend de
`xivsim-sim-core`, `xivsim-pack`, `rhai`. Pas de Bevy. Compile en WASM.

Sources : `SPEC` / `INV` / abréviations Godot comme dans `01-sim-core.md`. `RHAI` = sources de `rhai 1.27.0`
téléchargées par `cargo info rhai@1.27.0` (`%USERPROFILE%\.cargo\registry\src\index.crates.io-…\rhai-1.27.0\`),
lues cette nuit.

---

## 1. Rôle

`sim-script` implémente le trait `sim_core::Scripts` (`01` §17) : il compile les scripts `.rhai` d'un pack, appelle
les crochets et les fonctions de timeline, et expose aux scripts les primitives de `sim-core` sous forme de fonctions
Rhai. Les scripts ne gardent **aucun état caché** : tout leur état vit dans `World::script` (`01` §4.2), donc un
instantané du monde suffit au retour arrière.

## 2. Configuration de Rhai

`Cargo.toml` de la crate (le workspace déclare aujourd'hui `rhai = { version = "1.27", default-features = false }`
sans `std` ; la crate doit ajouter les features) :

```toml
[dependencies]
rhai = { workspace = true, features = ["std", "no_time", "no_custom_syntax"] }
```

- `std` : nécessaire (sinon il faut `no_std`).
- `no_time` : retire `timestamp()` (horloge murale, RHAI `src/packages/time_basic.rs:41`) — déterminisme, et
  `Instant` n'existe pas dans un onglet WASM.
- **pas** de `sync` : le moteur appartient au fil qui fait tourner la sim (l'hôte de session est piloté par
  sondage, `04` §8) ; **pas** de `f32_float` : `FLOAT = f64`, comme `sim-core`.
- `ahash` reste en graine de compilation (la feature par défaut `ahash/runtime-rng` est désactivée par
  `default-features = false`) : aucun hasard d'exécution dans le moteur de script.
- Les maps Rhai sont des `BTreeMap` (RHAI `src/lib.rs:328`) : `.keys()` / `.values()` rendent l'ordre trié par clé,
  **pas l'ordre d'insertion** ; `for k in map` est une **erreur d'exécution** (« For loop expects iterable type »,
  exécuté le 02/12 avec rhai 1.27.0). Le `Cargo.toml` de rhai 1.27.0 ne mentionne pas `indexmap` (recherche du
  02/12) : pas de map en ordre d'insertion. Voir règle de traduction 3 et le contrôle S011 (§9).

Réglages du moteur (`Engine::new()` puis) :

| Réglage | Valeur | Source / raison |
|---|---|---|
| `set_strict_variables(true)` | variable non déclarée = erreur de compilation | RHAI `api/options.rs:248` |
| `set_fail_on_invalid_map_property(true)` | lire `this.x` absent = erreur (attrape les fautes de frappe) | RHAI `api/options.rs:268` |
| `disable_symbol("eval")` | pas d'évaluation de chaîne | RHAI `api/mod.rs:149` |
| `set_module_resolver(DummyModuleResolver)` | `import` interdit ; seuls les modules statiques existent | RHAI `api/mod.rs:104` |
| `on_print` / `on_debug` | vers le journal du moteur avec fichier:ligne, jamais `stdout` | RHAI `api/events.rs:276, 323` |
| `set_max_call_levels(32)` | récursion bornée | RHAI `api/limits.rs:155` |
| `set_max_expr_depths(64, 32)` | | RHAI `api/limits.rs:244` |
| `set_max_string_size(16384)`, `set_max_array_size(4096)`, `set_max_map_size(1024)` | mémoire bornée | RHAI `api/limits.rs:285-328` |
| `set_max_operations(n)` + `on_progress` | budget d'opérations, §6 | RHAI `api/limits.rs:173`, `api/events.rs:244` |

Valeurs numériques des limites : choisies sans mesure (§13), **mais toujours fixées explicitement** : les valeurs par
défaut de Rhai changent entre build debug et release (RHAI `src/api/limits.rs:10-38` : profondeur d'expression 32/16
et pile d'appels 8 en debug, 64/32 et 64 en release). Vérifié cette nuit : l'exemple `protean.rhai` du §10.6 ne
compile **pas** avec `Engine::new()` en build debug (« Expression exceeds maximum complexity », fermeture dans
`lists.push(roles_where(|q| …))`) et compile avec `set_max_expr_depths(64, 32)` (crate de test dans le dossier de
travail temporaire, `rhai = "=1.27.0"`, features `std`, `no_time`, `no_custom_syntax`, `set_strict_variables(true)`,
modules statiques `p` et `ids` enregistrés).

## 3. Organisation des scripts d'une phase

### 3.1 Deux ensembles par phase

| Ensemble | Fichiers (chemins de pack, après fusion des couches, `03`) | `this` des fonctions |
|---|---|---|
| **Mécaniques** (`ScriptTarget::Mechanics`) | `phases/<p>/boss.rhai` + `phases/<p>/mechanics/*.rhai` (ordre alphabétique des chemins) | `World::script.mech` (lecture / écriture) |
| **Strat** (`ScriptTarget::Strat`) | `strats/<strat>/bots/<p>.rhai` (+ `strats/<strat>/phases/<p>/timeline.toml` pour ses entrées propres, `03` §3.5) | `World::script.strat` (lecture / écriture) |

- Chaque fichier est compilé seul (`Engine::compile`, source = chemin de pack), puis les AST d'un ensemble sont
  fusionnés (`AST::merge`, RHAI `ast/ast.rs:341`). Le niveau racine d'un fichier ne contient que des `fn` (pas
  d'instruction, pas de `let`, pas de `const`) : vérifié par `cli check`.
- Un nom de fonction est **unique** dans un ensemble (vérifié) ; l'index `nom de fonction → fichier` construit à la
  compilation sert aux messages d'erreur (§7).
- Les constantes ne sont pas écrites en Rhai : elles viennent de TOML et sont exposées en **modules statiques**
  (`Engine::register_static_module`, RHAI `api/register.rs:673`), visibles partout, y compris dans les fonctions et
  les fermetures :

| Module | Contenu | Fichier |
|---|---|---|
| `ids::` | constantes d'identifiants du jeu : `ids::AID_FLUID_SWING`, `ids::TETHER_DOLL`, `ids::OID_…` | `ids.toml` (`03` §3.3) |
| `p::` | constantes de la phase (tailles, durées, seuils) : `p::PROTEAN_R` | `phases/<p>/params.toml` |
| `sp::` | paramètres **de la strat** pour la phase (délais de réaction, rôles, cartes rôle → rôle) : `sp::SPREAD_DELAY` ; ensemble Strat seulement | `strats/<s>/strat.toml` `[<p>.params]` (`03` §3.8) |

  Raison : dans Rhai, une fonction ne voit pas les variables du niveau racine, et l'accès aux constantes globales
  passe par `global::` avec une sémantique liée à l'évaluation de l'AST (RHAI `src/eval/expr.rs:174-196`) ; les
  modules statiques n'ont pas cette subtilité. Chaque valeur TOML garde sa source en commentaire (règle PLAN).

### 3.2 Appel d'une entrée de timeline

Pour `{ t, call = "x", args = [...] }` de la timeline de phase : `Mechanics.x(args)` s'il existe, puis `Strat.x(args)`
s'il existe. Au moins l'un des deux doit exister (vérifié par `cli check`). Les deux voient le même `phase_time`. Une
entrée de la timeline **de la strat** (`03` §3.5) n'appelle que `Strat.x` (T015). Une chaîne d'argument de la forme
`"ids::NOM"` ou `"p::NOM"` est remplacée au chargement par la valeur de `ids.toml` / `params.toml` (vérifié, T012 /
T013) ; `t` accepte aussi `"p::NOM"`.

### 3.3 Crochets (fonctions appelées par le moteur si elles existent)

| Crochet | Ensembles | Quand (`01`) | Équivalent Godot |
|---|---|---|---|
| `setup()` | Mécaniques puis Strat | démarrage de phase, étape 2 (§15.1) | `setup()` (SEQ:124-125) ; partie places de `setup` (ex. P1:168) → Strat |
| `skip_to(start_key)` | Mécaniques puis Strat | départ à un point > 0 en mode `reach = "script"` (`01` §15.1) ; reçoit la **clé** du `[[start]]` (chaîne), jamais son rang | `skip_to(index)` |
| `on_tick()` | Mécaniques puis Strat | étape 7 de chaque tick | `_process` des phases (P1:716-753 …) |
| `may_overlap(a, b) -> bool` | Mécaniques | séparation des bots (`01` §14.4) | `_may_overlap` (P2:787-792) |
| `on_teardown()` | Mécaniques | fin de phase, avant le nettoyage automatique | `teardown` (P4:603-606) |

### 3.4 État : `this`

- Les fonctions sont appelées avec `this` lié à la map d'état de leur ensemble
  (`CallFnOptions::bind_this_ptr`, RHAI `api/call_fn.rs:81-94`), sans réévaluer l'AST (`eval_ast(false)`).
- Au démarrage de phase, `this = #{}`. `setup()` doit initialiser **toutes** les propriétés (lecture d'une propriété
  absente = erreur, §2).
- Une fonction qui en appelle une autre ayant besoin de l'état l'appelle **en méthode** : `this.spawn_tornadoes(n)`.
  Un appel simple `spawn_tornadoes(n)` n'a pas de `this`.
- **Une fermeture `|…| …` ne voit pas `this`** : `fn a() { [1, 2, 3].filter(|r| r < this.n) }` compile puis échoue à
  l'exécution (« 'this' not bound », exécuté le 02/12 avec rhai 1.27.0 et les réglages du §2) ; `let n = this.n;`
  avant la fermeture fonctionne. Règle 10 du §9 et contrôle statique S007.
- Valeurs permises dans l'état : `()`, bool, entier, flottant, chaîne, `Vec2`, tableau, map (conversion
  `Dynamic ↔ sim_core::Value` à l'entrée et à la sortie de chaque appel). Un `Text`, une fermeture ou un autre type
  dans l'état = erreur (l'état doit rester sérialisable).
- Les fonctions **Strat** lisent l'état des mécaniques avec `mech_state()` (copie, lecture seule).
- **Canal strat → mécaniques** : un fait que la source attribue à la strat mais que la mécanique utilise (ex. qui
  prend le Lightning : P2:349-354 `wl_sets[...]["lightning"]` « [Log, LPDU] », P2:928/937/945 `light_partner`) n'est
  pas codé dans les mécaniques. La mécanique appelle `strat_value(name, args) -> Dynamic` ; le moteur appelle la
  fonction `name(args…)` de l'ensemble Strat **en lecture seule** : `this` lié à une copie jetée après l'appel, toute
  native qui modifie le monde (`move`, `after`, `teleport`…) lève « not allowed in strat_value ». Les noms
  disponibles sont déclarés dans `strat.toml` (`[<p>] values = [...]`, `03` §3.8) et chaque strat doit les définir
  (G003). Le résultat doit être une valeur d'état (§3.4) ; il est recalculé à chaque appel (aucun cache).

---

## 4. Types exposés

| Type Rhai | Rust | Remarques |
|---|---|---|
| `INT` (i64), `FLOAT` (f64), `bool`, `String`, `Array`, `Map` | natifs Rhai | |
| `Vec2` | `sim_core::Vec2` | champs `x`, `z` (lecture/écriture) ; `+ - ` entre `Vec2`, `* /` par `FLOAT` ; méthodes `length()`, `normalized()`, `dot(v)`, `distance(v)`, `rotated(deg)` (sens de `rel`), `to_string()` |
| `Text` | `sim_core::Text` | construit seulement par `t()` (`06`) ; refusé dans l'état |
| `TextArg` spéciaux | `TextArg::Role`, `TextArg::Game` | construits par `role_ref()`, `game_ref()` |
| `FnPtr` / fermeture | | pour `roles_where` seulement, vit le temps d'**un** appel ; jamais stockée (état, monde, minuterie, aperçu) ; `bait_*` et `after` prennent un **nom** de fonction + arguments |

Désignation des entités : une **chaîne** — clé de rôle `"t1"`…`"r2"` pour un joueur, clé de script pour un PNJ
(`"liquid"`). Les fonctions qui prennent `who` acceptent les deux. Unités : yalms et coordonnées XIV (`01` §3) ;
caps en degrés boussole ; durées en secondes.

---

## 5. API des scripts

Notation : `fn nom(param: Type, …) -> Retour`. `[S]` = autorisé aussi dans l'ensemble Strat ; sans marque =
Mécaniques seulement (un appel depuis une strat lève l'erreur « not allowed in a strat script » avec fichier:ligne :
règle PLAN « les strats ne contiennent que des places et des décisions, jamais de règles de combat »).

### 5.1 Temps, minuteries, débogage

| Fonction | Sémantique | Source |
|---|---|---|
| `now() -> FLOAT` [S] | `phase_time` au moment de l'appel (`k/60` dans une entrée de timeline, `(k+1)/60` dans `on_tick`) | `TeaEvents.phase_time` |
| `pull_time() -> FLOAT` [S] | `pull_offset + now()` | EVT:31-35 |
| `after(delay: FLOAT, fn_name: String)` [S] / `after(delay, fn_name, args: Array)` [S] | minuterie (`01` §2.4) qui appelle `fn_name(args…)` **dans le même ensemble** avec son `this` ; retourne un id `INT`. Un nom littéral est vérifié par `cli check` (S009 : la fonction existe dans l'ensemble, avec `len(args)` paramètres) | remplace `create_timer` (26 sites, INV §6) |
| `cancel(timer_id: INT)` [S] | annule | — |
| `dt() -> FLOAT` [S] | durée d'un tick, `1/60` (le `delta` de `_process`, ex. P4:699-708) | `01` §2.1 |
| `debug_enabled(tag: String) -> bool` [S] | vrai si `tag ∈ RunConfig::debug_tags` | remplace `OS.get_cmdline_user_args().has("--debug-p1")` (P1:552) |
| `debug(msg: String)` [S] | journal du moteur (jamais affiché aux joueurs ; exempté du contrôle de texte en dur) | `print` de débogage |

### 5.2 Choix

| Fonction | Sémantique | Source |
|---|---|---|
| `choice(key: String) -> INT` | tire (ou relit) la clé déclarée dans `choices.toml` ; le nombre d'options vient de la déclaration ; `default = k` dans `choices.toml` remplace `choice_or` | SEQ:636-639, SEQ:658-666 |
| `roll(key: String, count: INT) -> INT` | tirage caché, clé `"_" + key` | SEQ:643-644 |
| `roll_shuffle(key: String, items: Array) -> Array` | Fisher-Yates de tirages cachés, **retourne** le tableau mélangé (les tableaux Rhai sont passés par valeur) | SEQ:648-653 |
| `two_random_roles(key1: String, key2: String) -> Array` | `[a, b]` rôles distincts, `b = (a + 1 + roll(key2 + "_alt", 7)) % 8` si égalité | SEQ:694-699 |
| `choice_items(key: String) -> Array` [S si déjà tiré] | l'option choisie d'un choix **généré** (`03` §3.4) : le tuple de rôles / d'éléments (ex. `["t1","h2","m1","r2"]` pour une combinaison) ; l'énumération n'existe qu'à un endroit, la déclaration | P3:495-513 (`_perms(...)[choice(k, 24)]`, `_combos(...)[choice(k, 70)]`) |
| `choice_value(key: String) -> INT` [S] | valeur **déjà** tirée (erreur sinon) : une strat lit, ne tire pas | — |
| `focus_role() -> String` [S] | siège « toi » (`RunConfig::focus`) | `Global.player_role_key` (P2:336, P3:526, P4:570) |
| `strat_id() -> String` [S] | strat du run | `strat()` (SEQ:94-95) |

### 5.3 Lecture du monde et géométrie

| Fonction | Sémantique | Source |
|---|---|---|
| `v(x: FLOAT, z: FLOAT) -> Vec2` [S] | constructeur ; coordonnées XIV : remplace `xv()` | SEQ:328-329 |
| `CENTER` → `center() -> Vec2` [S] | (100, 100) | GLO:11-12 |
| `rel(offset: Vec2, north: FLOAT) -> Vec2` [S], `rel(offset, north, center: Vec2)` [S] | `01` §3 | SEQ:671-673 |
| `bearing_of(d: Vec2) -> FLOAT` [S], `bearing_dir(deg: FLOAT) -> Vec2` [S] | | GLO:153-174 |
| `roles() -> Array` [S] | `["t1","t2","h1","h2","m1","m2","r1","r2"]` | `Global.ROLE_KEYS` |
| `pos(who: String) -> Vec2` [S] | position au sol | `pos_of` SEQ:349-350, `npc.pos2()` |
| `face(who: String) -> FLOAT` [S] | cap ; joueur sans orientation : erreur. Pour un siège humain, cap du modèle (P3:783-787) | `npc.bearing`, modèle du joueur |
| `height(who) -> FLOAT` [S] | hauteur `y` en yalms (saut) | `global_position.y` (P4:703) |
| `velocity(who) -> Vec2` [S] | `Player::vel` **brute** (horizontale, non lissée, `01` §5.2) | `c.velocity` |
| `move_speed(role) -> FLOAT` [S] | vitesse effective en yalms/s (base × 1,25 en sprint × facteurs, `01` §14.3) | `pc(role).move_speed / TeaGlobal.y(1.0)` (P2:1475) |
| `at_target(role) -> bool` [S] | `BotNav::at_target` (arrivé) | `c.at_target` (P2:646, P2:1277, P4:725, P4:738) |
| `walk_target(role) -> Vec2 \| ()` [S] | `BotNav::target` : cible de marche **courante** (le waypoint si détour) ; `()` sans cible | `Vector2(c.target.x, c.target.z)` (P2:646, P4:726) |
| `hitbox(npc: String) -> FLOAT` [S] | | `npc.hitbox_y` |
| `exists(npc: String) -> bool` [S] | | `npcs.has(key)` |
| `dist(a: Vec2, b: Vec2) -> FLOAT` [S] | yalms | `dist_y` SEQ:689-690 |
| `roles_by_distance(point: Vec2) -> Array` [S], `roles_by_distance(point, keys: Array)` [S] | tri stable (`01` §12) | SEQ:629-633 |
| `roles_where(test: FnPtr) -> Array` [S] | rôles (ordre des sièges) dont `test(pos)` est vrai, **morts compris**. La native lit les 8 positions, **rend l'accès au monde**, puis appelle la fermeture par rôle (§12) : la fermeture peut appeler `in_cone`, `pos`… | SEQ:741-742 |
| `faces(role, point: Vec2) -> bool` [S], `faces(role, point, half_deg: FLOAT)` [S] | défaut 45° | SEQ:703-712 |
| `in_circle(p, c, r) -> bool` [S] | `01` §10.3 | SEQ:715-716 |
| `in_cone(p, origin, bearing, r, angle_deg) -> bool` [S] | | SEQ:719-728 |
| `in_rect(p, origin, bearing, length, width) -> bool` [S] | | SEQ:732-738 |
| `in_donut(p, c, inner, outer) -> bool` [S] | à valider contre P4:2149 | — |
| `arena_contains(p: Vec2) -> bool` [S] | | tea_arena.gd:165-169 |
| `alive(role) -> bool` [S], `fail_count() -> INT` [S] | | `dead`, `fail_count` (P3/P4 accès directs) |
| `is_human(role) -> bool` [S] | siège piloté par un humain | `c.is_player() and not Global.spectate_mode` |
| `has_status(who, status: String) -> bool` [S] | par nom logique, toutes variantes | `has_debuff` |
| `status_variant(who, status) -> INT \| ()` [S] | variante du **premier** statut de ce nom (`01` §8.1) | `nisi[role]["letter"]` ↔ `NISI_SID[letter]` (P2:768-769) |
| `bot_destination(role) -> Vec2 \| ()` [S] | `final_dest` s'il existe (détour en cours), sinon `walk_target(role)` : exactement `_final_dest.get(r, Vector2(c.target.x, c.target.z))` (P2:1278) | `_final_dest` (P2/P3/P4, 1 accès chacun) |

Vitesse « bouge / ne bouge pas » de P4 (Ordained Motion / Stillness, P4:698-710, P4:743-745) : **calculée dans le
script P4** à `on_tick` (étape 7, après la physique, comme `super._process` en P4:699) avec la récurrence exacte de la
source : `inst = |p3 - last3| / dt()` sur la position 3D (`pos(r)` + `height(r)` : un saut compte), puis
`speed = speed + (inst - speed) * min(1, dt() * 8)` (`lerpf`) ; premier échantillon d'un rôle : seulement mémoriser
`last3`. Aucune native « vitesse lissée » : la formule est propre à P4.

### 5.4 Boss, adds, PNJ (Mécaniques ; `npc_goto`/`teleport` aussi en Strat)

| Fonction | Sémantique | Source |
|---|---|---|
| `spawn_npc(key, pos: Vec2, bearing: FLOAT)` ; `spawn_npc(key, def: String, pos, bearing)` ; `spawn_npc(key, def, pos, bearing, opts: Map)` | crée depuis `ids.toml [npc.<def>]` (OID, `name_id`/nom, hitbox, couleur, hauteur) ; `NpcSpawned`. `opts` : `oid: INT` (OID calculé, ex. `OID_WORMHOLE + step`, P3:1832), `name_id: INT`, `body_of: role` (le PNJ porte le modèle du joueur de ce siège, P4:1043-1046 : choix d'affichage, transmis au client) | SEQ:353-361 |
| `remove_npc(key)` ; `remove_npc(key, opts: Map)` | `NpcRemoved` ; le PNJ quitte le **monde** tout de suite. `opts` (affichage seulement) : `fx: "die"` + `linger: secs` (le client joue l'animation de mort et garde le corps `linger` s, P4:1241-1262) ; `fx: "explode"` (le client garde les effets du PNJ jusqu'à leur fin, ce que P3 obtient en reparentant les porteurs d'effet, P3:1843-1858) | SEQ:364-370 |
| `rename_npc(old, new)` | change la clé de script d'un PNJ vivant (`NpcRekeyed`) ; `new` existant = erreur | `npcs["wormhole%d" % h] = npcs["wormhole%d_next" % h]` (P3:1855-1858) |
| `set_name_id(npc, id: INT)` | change le `name_id` affiché d'un PNJ vivant (`NpcNameId`) | `.name_id = NAME_SAFE_CLONE` (P4:1352) |
| `npc_fx(npc, fx: String, step: INT)` | événement de présentation pur (`NpcFx`), ex. déclencher l'effet d'un pas de Wormhole sur l'objet vivant | `inst._spawn_by_trigger(rec)` (P3:1804-1825) |
| `npc_goto(key, pos)` [S] | interpolation à 6 y/s | SEQ:677-681 |
| `npc_move(key, pos, secs: FLOAT)` | interpolation de durée donnée | `TeaNpc.move_to` (NPC:521-525) |
| `teleport(key, pos)` [S] | annule l'interpolation | `TeaNpc.teleport` (NPC:515-518) |
| `set_bearing(key, deg)`, `face_point(key, pos)` | | NPC:528-534 |
| `follow(npc, role, dist: FLOAT)`, `stop_follow(npc)`, `lock_facing(npc, bool)` | `01` §14.4 | SEQ:252-280 |
| `set_label(npc, text: Text)`, `clear_label(npc)` | texte au-dessus du PNJ | `TeaNpc.set_label` |
| `set_visible(npc, bool)`, `set_targetable(npc, bool)` | | NPC:457-491 |
| `npc_tint(npc, color_key)` ; `npc_tint(npc, color_key, secs: FLOAT)` ; `npc_rim(npc, color_key)` | couleur (avec durée de fondu, P3:1116, P3:1169) et liseré (P4:1748) : `NpcLook`, affichage seulement | NPC:457-491 |

**Affichage : ce que les scripts ne lisent jamais.** Un script ne lit ni l'état du rendu (« un effet du jeu remplace
ce télégraphe ? », `TeaVisuals.game_effect_replaces`, P3:1526-1530, P3:1862, tea_p3_slow_zones.gd:46) ni un réglage
de spectateur (`show_clone_text`, P4:1345) : la sim serait différente d'un client à l'autre. Le script émet toujours
la forme ou l'étiquette, et la marque : `show_circle(..., #{ standin_of: "wormhole" })` = « dessin de remplacement
d'un effet du jeu » ; le **client** le cache quand il a l'effet du jeu pour cette définition. `set_label` est toujours
appelé, avec une étiquette de filtre : `set_label(npc, text, #{ tag: "clone_text" })` ; le client cache les
étiquettes de ce tag selon le réglage du spectateur (P4:1345-1347 : rien quand le réglage est coupé).

### 5.5 Événements de combat (Mécaniques)

| Fonction | Sémantique | Source |
|---|---|---|
| `cast(src, aid: INT, secs: FLOAT)` ; `cast(src, aid, secs, opts: Map)` | `opts` : `target: String`, `bar: bool` (défaut `true`) ; `CastStarted` | SEQ:374-378 |
| `effect(src, aid)` ; `effect(src, aid, targets: Array)` ; `effect(src, aid, targets, pos: Vec2)` | `ActionEffect` ; sans `pos` = `None` | SEQ:381-382 |
| `helper_cast(pos, aid, secs)` | | SEQ:389-401 |
| `yell(src, text: Text)` ; `yell(src, text, ago: FLOAT)` | `NpcYell` | SEQ:406-407 |
| `add_status(who, status: String, secs: FLOAT)` ; `add_status(who, status, secs, opts: Map)` | `status` = clé `ids.toml [status.*]` ; `opts` : `stacks: INT`, `variant: INT` (index dans `ids = [...]`, ex. la lettre de Nisi, `01` §8.1) | SEQ:410-413, P2:768-769 |
| `remove_status(who, status)` | | SEQ:416-418 |
| `status_param(who, status, param: INT)` | `StatusParam`, à émettre juste avant `add_status` | P4:1744 |
| `tether(src, tgt, tether_id: INT)` | attache (visuel + `TetherCreated`) | `tether_controller.spawn_tether` + `tether_created.emit` |
| `untether(src)` ; `untether(src, tgt)` ; `untether_all()` | retire la **première** attache de `src` (tether_controller.gd:49-50) ; toujours `TetherRemoved` (`01` §20) | |
| `headmarker(who, icon: INT)` ; `clear_headmarker(who, icon)` | `Headmarker` (ids du jeu) | P2:1220-1221 … |
| `marker(who, key: String)` ; `clear_marker(who, key)` | marqueur **visuel seulement** sans id du jeu (`LC_1`… de Waju) ; aucun événement | `lockon_controller.*` |
| `vfx(who, path: String)` | `VfxSpawned` | P2:539, P3:1461 |
| `director_update(category: INT)` | jamais utilisé par TEA (EVT:26) | |
| `knockback(role, dist, from: Vec2)` ; `knockback(role, dist, from, secs)` | `01` §14.2 | PCH:98-110 |
| `set_kb_resist(role, secs)` [S] | Arm's Length d'un bot = décision de strat | P1:417-419 |
| `freeze(role, bool)` | | player.gd:83-111 (P3:790-801) |
| `slide_to(role, dest: Vec2, secs: FLOAT)` ; `slide_to(role, dest, secs, on_done: String, args: Array)` | marche forcée linéaire, humains et bots, ignore la résistance aux reculs ; `on_done` (fonction du même ensemble) appelée à l'arrivée avant de rejouer le `move` gardé (`01` §14.2) | P4:776-797 |
| `set_facing(role, deg)` [S] ; `face_toward(role, point: Vec2)` [S] | oriente un bot une fois ; sans effet sur un siège humain (`01` §14.2) | `c.look_at_direction(...)` P3:771, P3:1618 |
| `set_speed_factor(role, key: String, f: FLOAT)` ; `clear_speed_factor(role, key)` | facteur de vitesse nommé, multiplicatif (`01` §14.2) | tea_p3_slow_zones.gd:78-83 |

### 5.6 Touches, fails, règles (Mécaniques)

| Fonction | Sémantique | Source |
|---|---|---|
| `fail(text: Text)` | | SEQ:622-625 |
| `kill(role, reason: Text)` | compté **et** listé | SEQ:880-882 |
| `count_death(role, console: Text)` | mort comptée **sans** ligne de liste (`01` §11) ; texte en console seulement | P3:683-688 |
| `hit(roles: Array, spell: Text)` ; `hit(roles, spell, vuln: Map)` | `vuln` : `#{ vuln: "clé", secs: FLOAT }` (+ `status: "clé"` si différente de `vuln`) | SEQ:861-873 |
| `has_vuln(role, key) -> bool` | | SEQ:876-877 |
| `check_overlaps(lists: Array, spell: Text)` ; `check_overlaps(lists, spell, max_hits: INT)` | | SEQ:886-893 |
| `resolve(rule_key: String, hits: Array, spell: Text)` | règle déclarative `01` §11.1 ; `hits` = `[#{ aimed_at: "t1", roles: [...] }]` | FailRules.cs |
| `targets(rule: Map, origin: Vec2) -> Array` | `01` §12 ; `#{ closest: 4 }`, `#{ furthest: 4 }`, `#{ roles: [...] }`, `#{ all: true }`, `#{ choice: "clé", pool: [...], count: 1 }` | TargetRules.cs |

### 5.7 Dessin (Mécaniques)

| Fonction | Sémantique | Source |
|---|---|---|
| `show_circle(center, r)` ; `(center, r, life)` ; `(center, r, life, color: String)` | télégraphe visuel, défauts 0,6 s / `"aoe"` | SEQ:827-830 |
| `show_cone(origin, bearing, r, angle_deg [, life [, color]])` | | SEQ:833-840 |
| `show_rect(origin, bearing, length, width [, life [, color]])` | largeur totale | SEQ:843-850 |
| `bait_circle(secs, pick: String, pick_args: Array, r [, color])` | `pick` = **nom** d'une fonction du même ensemble, appelée chaque tick avec `pick_args`, qui renvoie un rôle ou `""` | SEQ:753-756 |
| `bait_cone(secs, origin: String, origin_args: Array, pick: String, pick_args: Array, r, angle_deg)` | `origin` renvoie un `Vec2` | SEQ:760-763 |

`color` = clé de `theme.toml` (`03` §3.9) ; un littéral RGBA n'est jamais accepté. Les formes `show_*` acceptent en
dernier argument une map d'options : `#{ standin_of: "<def de PNJ ou d'effet>" }` (§5.4). Une fermeture passée à
`bait_*` est refusée avec un message explicite (« bait_* takes a function name; captured values go in the args
array ») : l'aperçu est stocké dans le monde, donc sous forme de données (`01` §10.2). Traduction :
`bait_circle(5.0, func(): return r, …)` (P4:892) → `bait_circle(5.0, "pick_role", [r], …)` avec
`fn pick_role(r) { r }`.

### 5.8 Bots et strat ([S] partout)

| Fonction | Sémantique | Source |
|---|---|---|
| `move(role, pos)` | `01` §14.2 | SEQ:473-486 |
| `move_all(positions: Map)` | ordre des sièges | SEQ:611-615 |
| `teleport_all(positions: Map)` | | SEQ:616-619 |
| `move_via(role, points: Array)` | | SEQ:447-470 |
| `bot_sprint(roles: Array)` | | SEQ:424-438 |
| `add_avoid_zone(key, center, r)` ; `add_avoid_zone(key, center, r, soft: bool)` ; `remove_avoid_zone(key)` | zones de danger = faits du combat : aussi en Mécaniques | SEQ:491-502 |
| `set_detour_extra(role, y)` | | SEQ:505-507 |
| `set_separation(y)` ; `allow_contact(a, b, secs)` | | SEQ:203-211 |
| `hold_moves(role, bool)` | | P4:714-719 |
| `stop_all_bots()` | | SEQ:152-157 |
| `table(name) -> Map` | table de places de la strat pour la phase (valeurs brutes) ; clés = rôles **ou** les clés déclarées de la table (`"1"`…`"8"`, `"WN"`…, `03` §3.8) | `POS_*`, `WH_ACTIVE` (P3:188), `INC_SPHERE_START` (P3:153) |
| `point(name) -> Vec2` | point unique de la strat (brut) | `BOSS_CENTER` … |
| `spot(table, key) -> Vec2` | une entrée brute (rôle ou autre clé) | `POS_X[role]` |
| `points(name) -> Array` | liste ordonnée de points de la strat (`[<p>.lists]`) | `WH_WAIT_W` (P3:194), `CLONES` (P4:133) |
| `sp::NOM` (module) ; `strat_param(name) -> Dynamic` | paramètres de la strat (`[<p>.params]`) : nombres, chaînes, tableaux, cartes (ex. rôle → rôle) ; `strat_param` pour un nom calculé | `NISI_PARTNER` (P2:97), délais de réaction (§10.7) |
| `frame(table, north) -> Map` | positions absolues : `rel()` (cadre `rel`) ou rotation autour du centre (cadre `xiv`) | `_frame` (P1:260-264) |
| `move_step(table, north)` | `move_all(frame(table, north))` | `_move_step` (P1:267-268) |
| `mech_state() -> Map` | copie de l'état des mécaniques | — |
| `strat_value(name, args: Array) -> Dynamic` (Mécaniques seulement) | appelle la fonction Strat `name` en lecture seule (§3.4) | P2:349-354, P2:928-945 |
| `party_order() -> Array` | ordre de la liste d'équipe du run : `RunConfig::party_order` (`01` §13.4), fixé au lancement, identique au rejeu | `SavedVariables…pt_list_order` (P1:679 ; défaut = ordre des sièges, saved_variables.gd:42) |

**Étapes déclaratives** (`[[<p>.step]]` de `strat.toml`, `03` §3.8) : « à l'appel de la timeline `X`, si
condition, après `d` s, déplacer selon la table `T` dans le repère nord `N`, avec ces exceptions » est une donnée, pas
une fonction. Le moteur la compile en `after(d, …)` + `move_step` dans l'ensemble Strat, **après** la fonction Strat
`X` si elle existe ; le nord est lu au déclenchement (comme P1:534). Rhai reste pour les vraies décisions.

### 5.9 Texte

| Fonction | Sémantique |
|---|---|
| `t(key: String) -> Text` [S] ; `t(key, args: Map) -> Text` [S] | clé Fluent + arguments (`06` §2) ; seule façon de produire un texte |
| `role_ref(role) -> TextArg` [S] | nom de rôle localisé (« Tank 1 ») |
| `game_ref(sheet: String, id: INT) -> TextArg` [S] | nom du jeu par id (`"Action"`, `"Status"`, `"BNpcName"`…) |
| `num(value: FLOAT, decimals: INT) -> TextArg` [S] | nombre à virgule formaté avec `decimals` chiffres (remplace `%.1f`, `%.0f`) ; un `FLOAT` nu dans les arguments est refusé |

Arguments d'un `t()` : `INT` → entier ; `String` → identifiant brut non traduit (ex. la clé de vulnérabilité que
Godot affiche telle quelle, SEQ:867) ; `Text` → texte imbriqué ; `role_ref`, `game_ref`, `num` ci-dessus (`06` §2).

Toute fonction dont un paramètre est de type `Text` refuse une `String` (« text parameter needs t("key") ») : c'est
la garantie d'exécution contre le texte en dur (`06` §5).

---

## 6. Bac à sable et budget

- Pas d'E/S : Rhai n'a ni fichier ni réseau sans paquets externes ; `import` désactivé, `eval` désactivé, pas
  d'horloge (`no_time`), pas de hasard (aucun paquet `rand` enregistré).
- **Budget par tick** : `TICK_OPS_BUDGET = 250_000` opérations Rhai pour **tous** les appels d'un tick (timeline,
  minuteries, `on_tick`, aperçus, `may_overlap`). Mise en œuvre : `on_progress(|ops| …)` (RHAI `api/events.rs:244`)
  compare au reste du budget du tick, conservé dans un compteur de l'hôte remis à zéro par `Scripts::begin_tick` ;
  après chaque appel, le compteur décroît du dernier `ops` vu. Rhai recompte depuis zéro à chaque appel
  (`new_global_runtime_state` par appel, RHAI `api/call_fn.rs:121`).
- `setup()` et `skip_to()` (hors tick) : `SETUP_OPS_BUDGET = 2_000_000`.
- Dépassement : l'appel est interrompu, `ScriptError` (« operation budget exceeded ») avec la position de l'instruction
  en cours ; le run passe en `RunState::ScriptError` (arrêt automatique, `01` §15.3).
- Valeurs de budget choisies sans mesure (§13) : `cli run --profile-scripts` affiche le maximum d'opérations par tick
  pour les ajuster.

## 7. Erreurs avec fichier:ligne

```rust
pub struct ScriptErrorInfo { pub file: String, pub line: u32, pub col: u32, pub function: Option<String>, pub message: String }
```
- `file` = chemin de pack **résolu** avec sa couche, ex. `tea:phases/p1/mechanics/protean.rhai` ou
  `common:bots/generic.rhai` (`03` §2).
- Compilation : `ParseError` porte la position ; la source = chemin passé à `AST::set_source`.
- Exécution : la position vient de `EvalAltResult::position()` ; pour une erreur imbriquée
  (`ErrorInFunctionCall(nom, source, erreur, pos)`), on descend jusqu'à l'erreur la plus interne et on retrouve le
  fichier par l'index `nom de fonction → fichier` (§3.1), ce qui ne dépend pas de la conservation de la source par
  `AST::merge`.
- Affichage : bandeau d'erreur dans l'application (PLAN « Pour l'auteur de packs »), ligne `SCRIPT ERROR <file>:<line>:<col> <message>`
  dans `cli`, événement `ScriptError` dans le journal.

## 8. Rechargement à chaud

- Natif : le dossier du pack est sondé toutes les 500 ms (date de modification de chaque fichier logique ; pas de
  dépendance `notify`) ; navigateur : rechargement sur demande (bouton).
- Sur changement : rechargement des fichiers logiques du pack (`03`), validation, recompilation. En cas d'erreur :
  bandeau, **l'ancienne version reste active**.
- En cas de succès, l'hôte applique la politique choisie (défaut : redémarrer la mécanique courante à son point de
  départ, mêmes choix ; option : rejouer depuis le début du run jusqu'au tick courant avec les mêmes commandes,
  `04` §6). L'état des scripts n'est jamais « migré » : un rejeu le reconstruit. Tous les instantanés pris avec
  l'ancien hash de logique sont jetés (leur `World::script` a la forme de l'ancien code) ; le rejeu part du début du
  run avec le journal de commandes gardé (`04` §6, `Retry { keep_log: true }`).
- Le hash de logique change (`03` §8) : en multijoueur, les clients reçoivent un nouveau `RunStarted`.

## 9. Règles de traduction GDScript → Rhai (pour les agents de traduction)

1. Chaque nombre garde sa source : dans `params.toml`/`ids.toml`/`strat.toml` en commentaire `# P1:50 [BM]`, et chaque
   fonction Rhai cite les lignes GDScript qu'elle traduit.
2. `xv(x, z)` → `v(x, z)` ; `yl(y)` disparaît (tout est en yalms) ; `pc(role)` → la clé de rôle elle-même ;
   `npcs[key]` → la clé ; `Global.ROLE_NAMES[r]` → `role_ref(r)`.
3. **Itération d'un `Dictionary` GDScript** : ordre d'insertion en Godot ; en Rhai, `for k in map` est une erreur
   d'exécution et `map.keys()` / `map.values()` sont triés par clé (§2). Toujours itérer sur un tableau ordonné
   explicite (`roles()`, ou un tableau de clés gardé dans l'état dans l'ordre d'insertion Godot) et indexer la map.
   Cas où l'ordre change le résultat : P2:1422-1439 (`nisi_pass_3` prend le **premier** porteur d'une lettre puis
   `break` ; deux porteurs peuvent avoir la même lettre après la passe 2, P2:489-493). Contrôle S011.
4. `create_timer(d).timeout.connect(f)` → `after(d, "nom_de_f", [args])` ; les valeurs capturées par la lambda
   deviennent des arguments (si figées à la création) ou sont relues dans l'état (si lues au déclenchement, comme en
   GDScript où la lambda lit le membre au moment de l'appel).
5. Une fonction de timeline qui mélange combat et places est coupée en deux fonctions **de même nom** : partie combat
   en Mécaniques, partie places en Strat (appelée juste après, §3.2). Si les deux parties créaient des minuteries de
   même échéance, leur ordre relatif doit être conservé (signaler le cas).
6. Une lambda passée à `roles_where` → fermeture Rhai `|q| in_cone(q, …)` ; les variables locales capturées sont
   copiées (pas `this`, règle 10). Une lambda passée à `bait_*` ou `create_timer` → une fonction **nommée** et ses
   arguments (§5.1, §5.7).
7. `fail("%s was hit…" % ROLE_NAMES[r])` → `fail(t("tea-p1-fail-…", #{ who: role_ref(r) }))` et la phrase anglaise
   exacte va dans `locales/en.ftl` (parité du journal, `06` §4).
8. Les `if OS.get_cmdline_user_args().has("--debug-x")` → `if debug_enabled("x") { debug(…) }`.
9. Les comportements Godot non génériques réutilisés (ex. `_series2()`) restent des fonctions du script ; un seuil
   (`90.0`) va dans `params.toml`.
10. **Jamais `this` dans une fermeture** : copier dans une variable locale ce dont la fermeture a besoin avant de
    l'écrire (`let fixed = this.protean_fixed; roles_where(|q| in_cone(q, boss, fixed, …))`, §10.6) ; ne jamais
    écrire `this.x` ni appeler `this.f()` entre `|…|`. Une lambda GDScript qui appelle une méthode lisant un membre
    (ex. P2:864 `options.filter(func(r): … _wl_vuln(r, "water") …)`, `_wl_vuln` lit `wl_vuln`) : lire le membre
    dans une locale, puis appeler une fonction **simple** (sans `this`) avec cette locale en argument. Contrôle S007.
11. Un décalage de temps « propre à la strat » (délai de réaction, `after(0.3, …)`) va dans `[<p>.params]` de
    `strat.toml` (`sp::`), jamais en littéral dans le `.rhai`.
12. Un fait attribué à la strat par la source (« [LPDU] », « [Log, LPDU] ») et utilisé par une mécanique passe par
    `strat_value` (§3.4), jamais en dur dans la mécanique.
13. Un script ne lit jamais l'état du rendu ni un réglage de spectateur (§5.4).

---

## 10. Exemple complet : P1 « Protean 1 » (mécanique 3) et placement LPDU

Mécanique du menu : `["Protean 1", 3, 76.0, ["p1_tornado1"]]` (P1:144), point de départ 3 « Protean 1 » à 63,0
(P1:152). Entrées jouées entre 63,0 et 76,0 (P1:226-232). Journal oracle de référence :
`oracle/p1/m3_protean_1__*.jsonl` (9 fichiers, verdict `clean` pour le défaut).

### 10.1 `packs/tea/phases/p1/timeline.toml` (extrait)

```toml
# P1 Living Liquid. Source: tea_p1_seq.gd timeline() P1:202-255, start_points() P1:151-153, mechanics() P1:140-148.
# The full file has the 51 entries of P1:204-254; only the "Protean 1" part is shown here.

[[start]]
key = "protean_1"
label = "tea-p1-start-protean-1"        # "Protean 1" (P1:152)
t = 63.0                                # P1:152
reach = "script"                        # skip_to("protean_1"), needed for oracle parity (01 §15.1)

[[mechanic]]
key = "protean_1"
label = "tea-p1-mech-protean-1"         # "Protean 1" (P1:144)
start = "protean_1"
end = 76.0                              # P1:144
choices = ["p1_tornado1"]               # P1:144

[[entry]]
t = 63.5
call = "protean_stack"                  # strat only
args = [1]                              # P1:226

[[entry]]
t = 66.06
call = "protean_visible_cast"           # mechanics + strat (P1:227)

[[entry]]
t = 66.23
call = "hand_of_pain"                   # P1:228

[[entry]]
t = 69.04
call = "protean_visible_hit"            # P1:229

[[entry]]
t = 71.14
call = "protean_invisible_a"            # mechanics + strat (P1:230)

[[entry]]
t = 74.12
call = "sluice_hit"                     # P1:231

[[entry]]
t = 74.21
call = "protean_invisible_b"            # P1:232
```

### 10.2 `packs/tea/phases/p1/params.toml` (extrait)

```toml
# Constants of the P1 scripts, exposed as p::NAME. Sizes in yalms [BM / Log] (P1:42-61).
PROTEAN_R = 40.0            # P1:50
PROTEAN_ANGLE = 30.0        # P1:51
SLUICE_R = 5.0              # P1:52
TORNADO_VOID_R = 7.6        # P1:49 [BM], "to confirm"
TORNADO_DIST = 15.0         # P1:55
WATER_VULN_S = 4.0          # P1:59
SERIES2_AFTER = 90.0        # P1:301-302: _series2() is phase_time > 90.0
```

### 10.3 `packs/tea/ids.toml` (extrait)

```toml
[action]
AID_HAND_OF_PAIN = 18477          # P1:21 [BM]
AID_PROTEAN_VISIBLE = 18466       # P1:25 [BM]
AID_PROTEAN_INVIS_FIXED = 18467   # P1:26 [BM]
AID_SLUICE = 18865                # P1:27 [BM]

[status.water_res_down]           # logical name used by hit() (P1:273)
id = 1025                         # SID_WATER_RES_DOWN, P1:31 [BM]

[npc.liquid]
oid = 0x2C47                      # OID_LIQUID, P1:36
name = "tea-npc-living-liquid"    # "Living Liquid" (P1:166); BNpcName id unknown -> name_id = 0 as in the oracle
hitbox = 3.5                      # P1:166
height = 6.0                      # P1:166
color = "p1_liquid"               # Color(0.3, 0.55, 1.0) P1:166, theme.toml

[npc.hand]
oid = 0x2C48                      # OID_HAND, P1:37
name = "tea-npc-liquid-hand"      # P1:278
hitbox = 1.6                      # P1:278
height = 4.0                      # P1:278
color = "p1_liquid"               # P1:278

[npc.rage]
oid = 0x2C49                      # OID_RAGE, P1:38
name = "tea-npc-liquid-rage"      # P1:289
hitbox = 4.0                      # P1:289
height = 8.0                      # P1:289
color = "p1_rage"                 # Color(0.4, 0.7, 1.0) P1:289
```

### 10.4 `packs/tea/choices.toml` (extrait)

```toml
[[choice]]
key = "p1_tornado1"                          # P1:131
label = "tea-choice-p1-tornado1"             # "Tornadoes 1: relative north"
options = ["compass-n", "compass-ne", "compass-e", "compass-se",
           "compass-s", "compass-sw", "compass-w", "compass-nw"]   # COMPASS, P1:62
default = "random"

[[choice]]
key = "p1_hand1"                             # P1:132
label = "tea-choice-p1-hand1"                # "1st Hand"
options = ["tea-opt-hand-parting", "tea-opt-hand-prayer"]
default = 0                                  # choice_or("p1_hand1", 2, 0), P1:159

[[choice]]
key = "p1_throttle_b"                        # P1:136
label = "tea-choice-p1-throttle-b"           # "Throttle: spared player 2"
options = "roles"                            # T1..R2 (P1:129)
default = "random"
```

### 10.5 `packs/tea/phases/p1/boss.rhai` (extrait)

```rhai
// P1 Living Liquid: bosses, adds, start states. Source: tea_p1_seq.gd (P1).

// P1:156-167 (the party placement of P1:168 is in strats/lpdu/bots/p1.rhai setup()).
fn setup() {
    this.north1 = choice("p1_tornado1") * 45.0;                    // P1:157
    this.north2 = choice("p1_tornado2") * 45.0;                    // P1:158
    this.hand_parting = choice("p1_hand1") == 0;                   // P1:159
    this.embolus_skip = choice("p1_embolus1");                     // P1:160
    let a = choice("p1_throttle_a");                               // P1:161
    let b = choice("p1_throttle_b");                               // P1:162
    if b == a { b = (a + 1 + roll("p1_throttle_b2", 7)) % 8; }     // P1:163-164
    this.throttle_spared = [roles()[a], roles()[b]];               // P1:165
    // State of P1:100-117, initialised here (reading a missing property is an error).
    this.tornadoes = []; this.tornado_targets = #{}; this.dolls = #{}; this.doll_keys = []; this.doll_fed = #{};
    this.embolus = []; this.protean_cones = #{}; this.protean_fixed = 0.0; this.sluice_spots = [];
    this.drainage_targets = []; this.throttled = []; this.void_warned = #{}; this.void_time = #{};
    spawn_npc("liquid", v(100.02, 85.37), 180.0);                  // P1:166
    follow("liquid", "t1", 999.0);                                 // P1:167 faces its tank
}

// P1:171-177 and P1:186, P1:198-199 (positions of P1:178-197 are in the strat).
// Start keys (timeline.toml, named after the labels of P1:151-153 "Pull", "Tornadoes 1", "Dolls", "Protean 1",
// "Tank tethers", "Throttle", "Protean 2"): pull, tornadoes_1, dolls, protean_1, tank_tethers, throttle, protean_2.
// Godot tests indices (P1:173-176); the key sets below are the same starts, named. skip_to is never called for "pull".
fn skip_to(start) {
    teleport("liquid", v(100.0, 100.0));                           // P1:172
    if start in ["tornadoes_1", "dolls", "protean_1", "tank_tethers"] {  // P1:173 (index 1..4)
        this.spawn_hand();                                         // P1:174
        this.spawn_tornadoes(this.north1);                         // P1:175
    } else {                                                       // P1:176 (index >= 5: throttle, protean_2)
        this.spawn_hand();                                         // P1:177
    }
    if start == "dolls" {                                          // P1:186 (index 2)
        set_label("hand", t(if this.hand_parting { "tea-p1-hand-parting" } else { "tea-p1-hand-prayer" }));
    }
    if start == "protean_2" { this.spawn_tornadoes(this.north2); } // P1:198-199 (index 6)
}

// P1:276-279
fn spawn_hand() {
    if !exists("hand") {
        spawn_npc("hand", v(100.0, 100.0), 0.0);                   // P1:278
        follow("hand", "t2", 999.0);                               // P1:279
    }
}

// P1:282-291: three tornadoes W / S / E of the relative north, 15 y from the centre [Log].
fn spawn_tornadoes(north) {
    this.tornadoes = [];                                           // P1:283
    for i in 0..3 {                                                // P1:285
        let bearing = north + [270.0, 180.0, 90.0][i];             // P1:286
        let key = `rage${i}`;                                      // P1:287
        let at = center() + bearing_dir(bearing) * p::TORNADO_DIST;  // P1:288
        spawn_npc(key, "rage", at, bearing + 180.0);               // P1:289
        this.tornadoes.push(key);                                  // P1:290
        add_avoid_zone(key, at, p::TORNADO_VOID_R);                // P1:291
    }
}

// P1:473-475
fn hand_of_pain() {
    if exists("hand") { cast("hand", ids::AID_HAND_OF_PAIN, 3.0); }
}
```

### 10.6 `packs/tea/phases/p1/mechanics/protean.rhai`

```rhai
// P1 Protean Wave series (visible + invisible cones) and Sluice puddles. Source: tea_p1_seq.gd (P1).
// Bot moves of the same timeline methods: strats/<strat>/bots/p1.rhai.

// P1:271-273 (shared by Fluid Swing / Strike, which live in mechanics/fluid.rhai in the full pack).
fn water_hit(roles, spell) {
    hit(roles, spell, #{ vuln: "water_res_down", secs: p::WATER_VULN_S });
}

// P1:519-528
fn protean_visible_cast() {
    this.protean_fixed = face("liquid");                     // P1:521 frozen for the whole series [BM InvisFixed]
    lock_facing("liquid", true);                             // P1:522
    cast("liquid", ids::AID_PROTEAN_VISIBLE, 3.0);           // P1:523
    this.protean_cones = #{};                                // P1:524
    let boss = pos("liquid");
    for role in roles() {                                    // P1:525
        let b = bearing_of(pos(role) - boss);                // P1:526
        this.protean_cones[role] = b;                        // P1:527
        show_cone(boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE, 2.95, "p1_protean_cast");   // P1:528
    }
}

// P1:543-558
fn protean_visible_hit() {
    let boss = pos("liquid");
    let lists = [];
    for role in roles() {                                    // P1:546 (Dictionary order = ROLE_KEYS order)
        if !(role in this.protean_cones) { continue; }
        let b = this.protean_cones[role];                    // P1:547 (a local: the closure below cannot read this, §9 rule 10)
        show_cone(boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE, 0.4);                        // P1:548
        lists.push(roles_where(|q| in_cone(q, boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE)));  // P1:549
    }
    effect("liquid", ids::AID_PROTEAN_VISIBLE);              // P1:550
    check_overlaps(lists, t("tea-p1-protean-wave-cones"));   // P1:551
    if debug_enabled("p1") { debug(`[P1 ${now()}] visible Protean cones: ${lists}`); }   // P1:552-553
    let all = [];
    for l in lists { all += l; }                             // P1:554-556
    water_hit(all, t("tea-p1-protean-wave"));                // P1:557
    this.protean_cones = #{};                                // P1:558
}

// P1:561-579 ; spell_key / cones_key replace `spell` and `spell + " cones"` (P1:573).
fn protean_invisible(spell_key, cones_key) {
    let boss = pos("liquid");
    let lists = [];
    let fixed = this.protean_fixed;
    show_cone(boss, fixed, p::PROTEAN_R, p::PROTEAN_ANGLE, 0.4);                                 // P1:564
    lists.push(roles_where(|q| in_cone(q, boss, fixed, p::PROTEAN_R, p::PROTEAN_ANGLE)));       // P1:565
    for role in roles_by_distance(boss).extract(0, 4) {                                          // P1:566
        let b = bearing_of(pos(role) - boss);                                                    // P1:567
        show_cone(boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE, 0.4);                                 // P1:568
        lists.push(roles_where(|q| in_cone(q, boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE)));       // P1:569
    }
    // All the cones are drawn BEFORE the effect (P1:570-571, VFX player note H59).
    effect("liquid", ids::AID_PROTEAN_INVIS_FIXED);                                              // P1:572
    check_overlaps(lists, t(cones_key));                                                         // P1:573
    if debug_enabled("p1") { debug(`[P1 ${now()}] ${spell_key} fixed ${fixed}, cones: ${lists}`); }  // P1:574-575
    let all = [];
    for l in lists { all += l; }                                                                 // P1:576-578
    water_hit(all, t(spell_key));                                                                // P1:579
}

// P1:582-593 (P1:594-596 is the strat part)
fn protean_invisible_a() {
    this.protean_invisible("tea-p1-invisible-protean-wave", "tea-p1-invisible-protean-wave-cones");   // P1:583
    // Sluice: circles on the 4 players farthest from the boss at the start of the cast.
    let boss = pos("liquid");                                            // P1:585
    this.sluice_spots = [];                                              // P1:586
    let far = roles_by_distance(boss);                                   // P1:587
    far.reverse();                                                       // P1:588
    for role in far.extract(0, 4) {                                      // P1:589
        let spot = pos(role);                                            // P1:590
        this.sluice_spots.push(spot);                                    // P1:591
        show_circle(spot, p::SLUICE_R, 2.95, "p1_sluice_cast");          // P1:592
    }
    cast("liquid", ids::AID_SLUICE, 3.0, #{ bar: false });               // P1:593
}

// P1:599-607
fn sluice_hit() {
    let lists = [];
    for spot in this.sluice_spots {                                      // P1:601
        show_circle(spot, p::SLUICE_R, 0.4);                             // P1:602
        effect("liquid", ids::AID_SLUICE, [], spot);                     // P1:604 (detonates where baited)
        lists.push(roles_where(|q| in_circle(q, spot, p::SLUICE_R)));    // P1:605
    }
    check_overlaps(lists, t("tea-p1-sluice-puddles"));                   // P1:606
    this.sluice_spots = [];                                              // P1:607
}

// P1:610-612
fn protean_invisible_b() {
    this.protean_invisible("tea-p1-2nd-invisible-protean-wave", "tea-p1-2nd-invisible-protean-wave-cones");  // P1:611
    lock_facing("liquid", false);                                        // P1:612
}
```

### 10.7 `packs/tea/strats/lpdu/strat.toml` (extrait)

```toml
[strat]
key = "lpdu"
label = "tea-strat-lpdu"
phases = ["p1", "p2", "p3", "p4"]
source = "LPDU toolbox \"Tea P1 LPDU\" (ref/toolbox/p1.md), see P1:8-9"

[p1]
frame = "rel"   # offsets in yalms, relative north up, rotated by rel() (P1:67-68, SEQ:671-673)
# t1 = MT (WAR), t2 = OT (DRK), h1 = regen healer, h2 = shield healer (toolbox slots swapped, P1:67-68)

[p1.points]
BOSS_CENTER = [-0.1, -1.6]      # P1:97 toolbox "Main Boss"
HAND_CENTER = [-0.2, 0.8]       # P1:98 toolbox "Add 1"
# P1:539 literal; P1:538: "3.0 y: with the player hitbox counted in cones, 2.4 y left M1 1° inside R1's cone"
M1_P2_SIDESTEP = [3.0, 3.3]

[p1.tables.POS_PULL]            # P1:69-70
t1 = [-0.1, -7.3]
t2 = [-0.1, 0.8]
h1 = [0.4, 3.3]
h2 = [2.5, 3.2]
m1 = [2.4, 1.0]
m2 = [-2.5, 1.0]
r1 = [-3.1, 3.6]
r2 = [-1.6, 3.3]

[p1.tables.POS_PROTEAN_STACK]   # P1:77-78
t1 = [0.4, 3.8]
t2 = [0.1, 5.0]
h1 = [-0.8, -3.7]
h2 = [0.8, -5.0]
m1 = [-0.4, -4.6]
m2 = [0.5, -3.7]
r1 = [-0.2, -7.2]
r2 = [-0.3, -6.2]

[p1.tables.POS_PROTEAN_A]       # P1:79-80
t1 = [3.1, 3.6]
t2 = [-2.8, 3.5]
h1 = [-8.5, -7.8]
h2 = [11.8, -8.8]
m1 = [-4.4, 0.3]
m2 = [4.2, 0.6]
r1 = [10.2, -8.0]
r2 = [-10.6, -8.9]

[p1.tables.POS_PROTEAN_B]       # P1:81-82
t1 = [5.1, 5.9]
t2 = [-5.1, 5.8]
h1 = [-3.3, -1.7]
h2 = [2.6, -1.7]
m1 = [-6.4, 7.5]
m2 = [6.5, 7.8]
r1 = [3.8, 0.8]
r2 = [-4.7, 1.0]

[p1.tables.POS_TETHERS]         # P1:83-84
t1 = [5.1, 5.9]
t2 = [-5.1, 5.8]
h1 = [-1.1, -6.3]
h2 = [0.2, -7.4]
m1 = [-1.2, -6.9]
m2 = [0.0, -8.2]
r1 = [-0.3, -8.4]
r2 = [-1.0, -8.7]

[p1.tables.POS_P2_STACK]        # P1:85-86
t1 = [-0.6, -6.8]
t2 = [0.6, 6.6]
h1 = [-0.3, -5.1]
h2 = [0.1, 3.7]
m1 = [-0.6, 4.5]
m2 = [-0.4, 5.9]
r1 = [0.7, 4.8]
r2 = [-0.3, -8.3]

[p1.tables.POS_P2_A]            # P1:87-88
t1 = [2.9, -2.8]
t2 = [-4.8, 0.3]
h1 = [-12.3, -7.7]
h2 = [-8.1, 14.5]
m1 = [0.1, 4.4]
m2 = [3.6, -0.8]
r1 = [15.4, 8.2]
r2 = [-11.6, -9.0]

[p1.params]                     # module sp:: (strat reaction delays, seconds)
PROTEAN1_SPREAD_DELAY = 0.3     # P1:534
PROTEAN2_SPREAD_DELAY = 1.2     # P1:536 ("the party leaves ~1.3 s after the cast", ACT log pull 27, P1:531-532)
PROTEAN2_M1_BACK_DELAY = 3.1    # P1:540
PROTEAN1_RETURN_DELAY = 0.2     # P1:596

# Pure choreography: on a timeline call, after a delay, move a table in a relative-north frame (02 §5.8).
[[p1.step]]                     # P1:533-534, series 1
on = "protean_visible_cast"
when = { phase_time_le = "p::SERIES2_AFTER" }   # not _series2() (P1:301-302)
delay = "sp::PROTEAN1_SPREAD_DELAY"
table = "POS_PROTEAN_A"
north = "mech.north1"           # read when the step fires (P1:534 lambda reads the member then)

[[p1.step]]                     # P1:536-539, series 2
on = "protean_visible_cast"
when = { phase_time_gt = "p::SERIES2_AFTER" }
delay = "sp::PROTEAN2_SPREAD_DELAY"
table = "POS_P2_A"
north = "mech.north2"
override = { m1 = "M1_P2_SIDESTEP" }            # after the table move (P1:537), m1 gets a second move to this
                                                # [p1.points] entry (P1:539), same order as Godot

[[p1.step]]                     # P1:540
on = "protean_visible_cast"
when = { phase_time_gt = "p::SERIES2_AFTER" }
delay = "sp::PROTEAN2_M1_BACK_DELAY"
table = "POS_P2_A"
roles = ["m1"]                  # only these roles move
north = "mech.north2"

[[p1.step]]                     # P1:594-596
on = "protean_invisible_a"
when = { phase_time_le = "p::SERIES2_AFTER" }
delay = "sp::PROTEAN1_RETURN_DELAY"
table = "POS_PROTEAN_B"
north = "mech.north1"
```

Ordre : les étapes d'un même `on` créent leurs minuteries dans l'ordre du fichier, après la fonction Strat `on` si elle
existe (ici il n'y en a plus pour `protean_visible_cast` / `protean_invisible_a`). Godot crée ses minuteries dans le
même ordre (P1:534-540 puis P1:596), donc l'ordre `(fire_tick, seq)` est conservé (`01` §2.4).

### 10.8 `packs/tea/strats/lpdu/bots/p1.rhai` (extrait)

```rhai
// LPDU placements for P1. Positions: strat.toml [p1] (LPDU toolbox, P1:67-98).

// P1:168
fn setup() {
    teleport_all(frame("POS_PULL", 0.0));
}

// P1:178-197 ("protean_1" and "tank_tethers" shown; the other starts follow the same pattern).
fn skip_to(start) {
    let m = mech_state();
    if start == "protean_1" || start == "tank_tethers" {                               // P1:190 (index 3, 4)
        teleport_all(frame(if start == "protean_1" { "POS_PROTEAN_STACK" } else { "POS_TETHERS" }, m.north1));  // P1:191
        teleport("liquid", rel(point("BOSS_CENTER"), m.north1));                        // P1:192
        teleport("hand", rel(point("HAND_CENTER"), m.north1));                          // P1:193
    }
}

// P1:515-516 (timeline 63.5 with 1, 89.0 with 2)
fn protean_stack(series) {
    let m = mech_state();
    if series == 1 { move_step("POS_PROTEAN_STACK", m.north1); } else { move_step("POS_P2_STACK", m.north2); }
}

// The pure choreography of P1:529-540 and P1:594-596 (after delta, move table T, relative north N, one exception)
// is declared as [[p1.step]] data in strat.toml (§10.7): no Rhai function is needed for it.
```

Équivalent Rhai (ce que le moteur génère à partir des étapes, montré pour la lecture ; un auteur ne l'écrit pas) :
`protean_visible_cast` (Strat) → si `now() <= p::SERIES2_AFTER` : `after(sp::PROTEAN1_SPREAD_DELAY, …)` puis
`move_step("POS_PROTEAN_A", mech_state().north1)` au déclenchement (P1:534) ; sinon `after(1.2, …)` →
`move_step("POS_P2_A", north2)` + `move("m1", rel(point("M1_P2_SIDESTEP"), north2))` (P1:536-539) et `after(3.1, …)`
→ `move("m1", rel(spot("POS_P2_A", "m1"), north2))` (P1:540).

### 10.9 Textes et couleurs

`packs/tea/locales/en.ftl` (extrait ; phrases exactes de P1 pour la parité du journal) :
```ftl
tea-p1-start-protean-1 = Protean 1
tea-p1-mech-protean-1 = Protean 1
tea-p1-protean-wave = Protean Wave
tea-p1-protean-wave-cones = Protean Wave cones
tea-p1-invisible-protean-wave = invisible Protean Wave
tea-p1-invisible-protean-wave-cones = invisible Protean Wave cones
tea-p1-2nd-invisible-protean-wave = 2nd invisible Protean Wave
tea-p1-2nd-invisible-protean-wave-cones = 2nd invisible Protean Wave cones
tea-p1-sluice-puddles = Sluice puddles
tea-npc-living-liquid = Living Liquid
```

`packs/common/locales/en.ftl` (extrait) : messages génériques de SEQ (`06` §3) :
```ftl
fail-death = DEATH: { $reason }
fail-hit-with-vuln = { $who } (hit by { $spell } with { $vuln })
fail-hit-by-n = { $who } hit by { $count } { $spell }
end-clean = Mechanic clean.
end-over = Mechanic over: { $count } error(s).
role-t1 = Tank 1
```

`packs/tea/theme.toml` (extrait) :
```toml
[telegraph]
p1_protean_cast = [0.3, 0.6, 1.0, 0.3]    # P1:528
p1_sluice_cast = [0.3, 0.6, 1.0, 0.35]    # P1:592
[npc]
p1_liquid = [0.3, 0.55, 1.0, 1.0]         # P1:166, P1:278
p1_rage = [0.4, 0.7, 1.0, 1.0]            # P1:289
```

### 10.10 `packs/tea/tests/p1_protean_1.toml`

```toml
[run]
phase = "p1"
mechanic = "protean_1"
strat = "lpdu"
choices = { p1_tornado1 = 1 }          # value of the oracle default run (header "rolled")

[expect]
clean = true                            # oracle verdict, m3_protean_1__default.jsonl
fail_count = 0
oracle = "oracle/p1/m3_protean_1__default.jsonl"   # optional: parity check when the file exists (not in git)
```

### 10.11 Ce que l'exemple vérifie à l'œil du comparateur

- `cast_started` (18466) à `f = 184`, `t = 66.0667` ; `action_effect` 18466 à `f = 363` ; `action_effect` 18467 et
  quatre `status_added` 1025 à `f = 489` (ORA m3 défaut, mesuré) : produits par §10.6 avec la quantification `01` §2.3.
- Départ des bots à `f = 202` (minuterie 0,3 s, `01` §2.4) : produit par l'étape déclarative de §10.7.
- Changement d'orientation de tous les bots à `f = 30` (entrée `protean_stack` à 63,5 jouée avant la physique du
  tick, `01` §2.5) : produit par §10.8.
- Ordre des `status_added` dans le journal : `m1, m2, t2, t1` (mesuré) = ordre des rôles dans la liste concaténée
  `all` de `_protean_invisible` (cône fixe puis cônes baités) : c'est pourquoi `hit` traite la liste **dans l'ordre et
  avec ses doublons** (`01` §11).

---

## 11. Couverture « aide Godot → API Rhai »

Toutes les aides du tableau d'usage SPEC §3.15 (sites d'appel P1/P2/P3/P4) et les accès directs.

| Aide / accès Godot | Sites P1/P2/P3/P4 | API Rhai |
|---|---|---|
| `xv` | 7/50/4/9 | `v(x, z)` |
| `yl` | 3/16/12/40 | supprimé (yalms partout) |
| `v3` / `v2` | 0/0/3/1 ; 0 | supprimés (2D) ; `height(who)` pour P4 |
| `pc` | 22/75/84/63 | la clé de rôle |
| `pos_of` | 10/43/32/26 | `pos(who)` |
| `rel` | 26/1/0/0 | `rel(o, north[, center])` |
| `dist_y` | 4/6/10/15 | `dist(a, b)` |
| `roles_by_distance` | 4/4/10/2 | `roles_by_distance(point[, keys])` |
| `roles_where` | 10/16/18/11 | `roles_where(\|q\| …)` |
| `faces` | 0/1/1/0 | `faces(role, point[, half_deg])` |
| `in_circle` / `in_cone` / `in_rect` | 3/9/8/10 ; 7/6/6/0 ; 0/2/3/0 | mêmes noms |
| `show_circle` / `show_cone` / `show_rect` | 4/15/9/12 ; 9/4/5/0 ; 0/3/4/1 | mêmes noms, couleur = clé de thème |
| `bait_circle` / `bait_cone` | 0/2/1/3 ; 0/1/1/0 | mêmes noms, fonction **nommée** + arguments (pas de fermeture, §5.7) |
| `fail` / `kill` | 7/11/6/2 ; 4/14/21/17 | `fail(t(..))`, `kill(role, t(..))` |
| `dead[role] = true; fail_count += 1` sans ligne de liste (P3:683-688) | 0/0/1/0 | `count_death(role, t(..))` |
| `c.at_target`, `c.target` | P2:646, P2:1277-1278, P4:725-726, P4:738 | `at_target(role)`, `walk_target(role)` |
| `pc(role).move_speed` | P2:1475 | `move_speed(role)` (vitesse effective) |
| `c.move_speed *= f` (zones lentes P3) | tea_p3_slow_zones.gd:78-83 | `set_speed_factor(role, key, f)` / `clear_speed_factor` |
| `c.look_at_direction(...)` (bots) | P3:771, P3:1618 | `face_toward(role, point)` / `set_facing(role, deg)` |
| `_march` (tween linéaire, `sliding`, P4:776-797) | P4 | `slide_to(role, dest, secs[, on_done, args])` |
| `_speed` lissé 3D (P4:698-710) | P4 | calculé en script dans `on_tick` avec `pos`, `height`, `dt()` (§5.3) |
| `add_status(…, "nisi", NISI_SID[l], …)` | P2:768-769, P2:777-778 | `add_status(who, "nisi", secs, #{ variant: l })`, `status_variant` |
| `npcs[new] = npcs[old]` (re-clé) | P3:1855-1858 | `rename_npc(old, new)` |
| `.name_id = …` | P4:1352 | `set_name_id(npc, id)` |
| `replace_body`, mort avec animation, `rim`, `tint(c, d)` | P4:1043-1046, P4:1241-1262, P4:1748, P3:1116 | `spawn_npc(…, #{ body_of })`, `remove_npc(k, #{ fx, linger })`, `npc_rim`, `npc_tint(k, c, secs)` |
| `TeaVisuals.game_effect_replaces`, `TeaSavedVariables.get_data("settings", …)` | P3:1526-1530, P3:1862, P4:1345 | interdit en script : `#{ standin_of }`, `set_label(…, #{ tag })`, filtrés par le client (§5.4) |
| `hit` | 1/1/8/0 | `hit(roles, spell[, #{vuln, secs, status}])` |
| `check_overlaps` | 6/1/0/1 | `check_overlaps(lists, spell[, max_hits])` |
| `cast` | 5/15/20/15 | `cast(src, aid, secs[, #{target, bar}])` (le nom affiché vient de l'AID) |
| `effect` | 14/15/35/33 | `effect(src, aid[, targets[, pos]])` |
| `helper_cast` | 0/1/0/1 | `helper_cast(pos, aid, secs)` |
| `yell` | 0/1/1/0 | `yell(src, t(..)[, ago])` (EN/FR dans les `.ftl`) |
| `add_status` / `remove_status` | 1/9/9/5 ; 1/3/1/2 | `add_status(who, status, secs[, stacks])`, `remove_status(who, status)` |
| `spawn_npc` / `remove_npc` | 5/6/18/3 ; 6/6/8/3 | `spawn_npc(key[, def], pos, bearing)`, `remove_npc(key)` |
| `npc_goto` | 8/15/2/0 | `npc_goto(key, pos)` |
| `follow` / `stop_follow` / `lock_facing` | 3/2/0/0 ; 1/0/0/0 ; 2/8/0/1 | mêmes noms |
| `move` / `move_all` / `teleport_all` | 6/30/50/14 ; 1/11/9/14 ; 6/9/7/5 | mêmes noms |
| `move_via` | 0/1/0/0 | `move_via(role, points)` |
| `bot_sprint` | 0/1/1/0 | `bot_sprint(roles)` |
| `add_avoid_zone` / `remove_avoid_zone` | 1/5/1/0 ; 1/6/1/0 | mêmes noms |
| `allow_contact` | 0/3/0/0 | `allow_contact(a, b, secs)` |
| `choice` / `choice_or` | 5/10/15/14 ; 1/2/1/4 | `choice(key)` ; `choice_or` = `default = k` dans `choices.toml` |
| `roll` / `roll_shuffle` | 1/0/0/0 ; 0/7/1/2 | `roll(key, n)`, `roll_shuffle(key, items) -> Array` |
| `_two_random_roles` | 0/1/1/0 | `two_random_roles(k1, k2)` (la variante P4 `_two_roles`, P4:554-559, reste en script P4) |
| `has_vuln`, `strat`, `v2` | 0/0/0/0 | `has_vuln`, `strat_id()` ; `v2` supprimé |
| `TeaEvents.<signal>.emit` | 2/3/13/12 | `tether`, `untether`, `headmarker`, `vfx`, `status_param`, `director_update` |
| `tether_controller.*` | 4/0/9/11 | `tether`, `untether`, `untether_all` |
| `lockon_controller.*` | 0/3/8/3 | `headmarker(who, icon)` (id du jeu) ou `marker(who, key)` (visuel Waju sans id) |
| `.knockback(` | 1/2/2/0 | `knockback(role, dist, from[, secs])` |
| `kb_resist` | 2/2/2/0 | `set_kb_resist(role, secs)` (strat) |
| `separation_y` | 0/4/0/0 | `set_separation(y)` |
| `_final_dest` | 0/1/1/1 | `bot_destination(role)` (= `final_dest`, sinon `walk_target`) |
| `dead` / `fail_count` | P3 écrit, P4 lit | P3:683-688 → `count_death` (pas `kill`/`fail`, qui listeraient la ligne) ; `alive(role)`, `fail_count()` |
| `Global.spectate_mode` | 1/2/4/2 | `is_human(role)` |
| `Global.player_role_key` | 0/1/1/1 | `focus_role()` |
| `create_timer` | 11/7/5/3 | `after(secs, fn[, args])` |
| `OS.get_cmdline_user_args` | 2/9/7/2 | `debug_enabled(tag)` |
| `.teleport(` / `.set_bearing(` / `.face_point(` | 8/7/13/4 ; 0/6/16/1 ; 0/2/11/3 | `teleport`, `set_bearing`, `face_point` |
| `TeaIcons.get_icon` + `_icon(` | 2/8/12/1 | supprimé : statut = `ids.toml [status.*]`, icône = `game/index.toml` |
| `has_debuff` | 0/4/1/2 | `has_status(who, status)` |
| `detour_extra` (P2:357) | | `set_detour_extra(role, y)` |
| `TeaNpc` : `move_to`, `set_label`, `visible`, `targetable`, `tint`/`rim`, `pos2`, `forward`, `bearing`, `hitbox_y` | | `npc_move`, `set_label`/`clear_label`, `set_visible`, `set_targetable`, `npc_tint`, `pos`, `bearing_dir(face(k))`, `face`, `hitbox` |
| `freeze_player` / `unfreeze_player` (P3:790-801) | | `freeze(role, bool)` |
| `SavedVariables…pt_list_order` (P1:679) | | `party_order()` (lit `RunConfig::party_order`) |
| `NISI_PARTNER`, `WH_ACTIVE`, `WH_PRE`, `INC_SPHERE_START`, `INC_TETHER_SPOTS`, `WH_WAIT_*`, `BETA_W*`, `CLONES` | P2:97, P3:150-195, P4:133, P4:203-208 | `strat.toml` : `[<p>.params]`, tables à clés déclarées, `[<p>.lists]` (`03` §3.8) |
| Surcharge `_process` | 4 phases | crochet `on_tick()` |
| Surcharge `_may_overlap` (P2:787) | | crochet `may_overlap(a, b)` |
| Surcharge `move` (P4:714) | | `hold_moves(role, bool)` |
| Surcharge `teardown` (P4:603) | | crochet `on_teardown()` + nettoyage automatique (`01` §15.3) |
| `arena.setup(20.0)` (4 phases) | | `pack.toml [[phase]] arena` |
| `TeaEvents.phase_time` / `pull_time` | | `now()`, `pull_time()` |

---

## 12. API Rust de la crate

```rust
pub struct ScriptHost { /* engine, compiled sets per phase, fn->file index, budget counters */ }

impl ScriptHost {
    /// Compiles every script set of the pack for the given strat. Errors carry file:line:col.
    pub fn load(pack: &xivsim_pack::Pack, strat: &str) -> Result<ScriptHost, Vec<ScriptErrorInfo>>;
    /// Static checks used by `cli check`: S001-S011 (03 §5): root-level statements, duplicate fn names, timeline calls
    /// resolvable, hook arities, displayed-text literals (06 §5), `this` in closures, after() names, setup
    /// initialisation, map iteration order.
    pub fn check(pack: &xivsim_pack::Pack) -> Vec<xivsim_pack::Diagnostic>;
    pub fn max_ops_last_tick(&self) -> u64;
}

impl xivsim_sim_core::Scripts for ScriptHost { /* 01 §17 */ }
```

**Pas d'état de run dans l'hôte de scripts** : l'ensemble de scripts actif est choisi à **chaque** appel d'après
`world.clock.phase` (il n'y a pas de `set_phase`) ; seuls les AST compilés (immuables pour un hash de logique donné)
et le compteur de budget du tick (remis à zéro par `begin_tick`) y vivent. Une restauration d'instantané, même
d'une autre phase, est donc complète (`01` §17 `Sim::restore`). Test : retour arrière par-dessus une frontière de
phase en `FullPull`, puis rejeu, même journal.

Accès au monde depuis les fonctions natives : pendant un appel, `ScriptHost` place `&mut World` et `&RunDefs` dans
un emplacement local au fil, à portée limitée (`scoped`), lu par chaque fonction native ; c'est le seul bloc
`unsafe` de la crate, encapsulé dans une fonction `with_world(|w, d| …)`. Règles :
- une native n'emprunte le monde **que** pendant son propre corps ; elle ne rappelle **jamais** du script (fermeture,
  fonction nommée) en tenant l'emprunt. `roles_where` lit d'abord les 8 positions, rend l'emprunt, puis appelle la
  fermeture pour chaque rôle ; les natives appelées dans la fermeture (`in_cone`, `pos`…) reprennent l'emprunt
  chacune à leur tour ;
- les natives de géométrie (`in_circle`, `in_cone`, `in_rect`, `in_donut`, `dist`, `rel`, `bearing_*`) sont pures :
  elles ne lisent que `RunDefs::player_hitbox`, gardé dans l'hôte, pas le monde ;
- `with_world` refuse un emprunt **imbriqué** (deux emprunts actifs en même temps) : avec les deux règles ci-dessus
  cela ne peut arriver que par un bogue de `sim-script`, jamais par un script.
Vérifié le 02/12 (rhai 1.27.0, crate d'essai) : une native qui appelle une fermeture via `FnPtr::call_within_context`
peut voir cette fermeture appeler une autre native ; si la première garde un verrou pendant l'appel, la seconde le
voit pris, ce qui rejetterait l'exemple du §10.6. Test unitaire obligatoire : l'expression exacte
`roles_where(|q| in_cone(q, boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE))` du §10.6.
Raison du schéma : Rhai sans `sync` ne permet pas d'emprunter le monde dans les fermetures enregistrées ; il évite de
cloner le monde à chaque appel.

---

## 13. Choix faits sans preuve (à vérifier)

1. Budgets d'opérations (250 000 par tick, 2 000 000 pour `setup`/`skip_to`) et limites de taille : non mesurés.
2. Disposition des strats `strats/<strat>/bots/<phase>.rhai` au lieu d'un seul `bots.rhai` (PLAN) : imposée par
   l'unicité des noms de fonction (chaque phase a son `skip_to`). Écart au PLAN, à valider.
3. Les strats peuvent appeler `npc_goto` / `teleport` (le tank qui tire le boss est une décision de placement) : à
   valider par l'utilisateur (PLAN : « jamais de règles de combat »).
4. `party_order()` : valeur par défaut = ordre des sièges, **lue** le 02/12 dans `scripts/autoload/saved_variables.gd:42`
   (`"pt_list_order": ["t1", "t2", "h1", "h2", "m1", "m2", "r1", "r2"]`) ; c'est un champ de `RunConfig`, fixé au
   lancement (point résolu).
7. Étapes déclaratives de strat (§5.8, `03` §3.8) : le jeu de conditions (`phase_time_le`, `phase_time_gt`) et
   d'options (`table`, `north`, `roles`, `override`) couvre les étapes de P1 lues ; P2-P4 pourront demander d'autres
   options (à ajouter au schéma, pas en code).
8. `strat_value` en lecture seule (§3.4) : coût d'un appel Strat à chaque lecture, non mesuré.
5. `AST::merge` peut ne pas garder la source par fonction : contourné par l'index `fn → fichier` (non vérifié en
   exécutant Rhai).
6. Le message d'erreur exact de Rhai pour `set_fail_on_invalid_map_property` n'a pas été lu.
