# 01 — `sim-core` : cœur de simulation déterministe

Statut : contrat d'implémentation (phase 1). Crate `crates/sim-core`, paquet `xivsim-sim-core`, bibliothèque
`xivsim_sim_core`. Aucune dépendance Bevy, aucun Rhai, compile en `wasm32-unknown-unknown`.

Sources citées : `SPEC` = `docs/spec/sim-core-spec.md` ; `INV` = `docs/spec/tea-inventory.md` ; chemins Godot relatifs à
`<dossier Waju-Sims>\waju-sim\` avec les abréviations de SPEC (`SEQ`, `PCH`, `P1`…) ; `REC` =
`extensions/oracle/tea_oracle_recorder.gd` (branche `oracle-export`) ; `ORA` = journaux `xivsim/oracle/p1/*.jsonl`.
« (mesuré) » = vérifié cette nuit en lisant un journal oracle avec PowerShell ; le reste est lu dans le code.

---

## 1. Périmètre

`sim-core` fait avancer **un** monde, tick par tick, à partir de commandes joueur. Il contient : horloge, entités,
statuts, casts, formes et tests de touche exacts, vulnérabilités / fails / morts, ciblage, choix, primitives de
déplacement des bots, bus d'événements, écriture du journal. Il ne contient **pas** : le langage de script (il appelle
un trait `Scripts`, implémenté par `sim-script`), le chargement de pack (il reçoit des définitions déjà validées), le
réseau, l'affichage, le texte localisé (il transporte des clés, cf. `06-i18n.md`).

Règle générale : tout ce qui est « générique » dans `tea_seq.gd` (SPEC §3) devient du Rust ici ; tout ce qui est
propre à une phase devient du script de pack (`02-sim-script-rhai-api.md`).

---

## 2. Horloge et tick

### 2.1 Fréquence : 60 Hz fixes

- `TICK_HZ = 60`, `DT = 1.0 / 60.0` s.
- Justification : les journaux oracle sont enregistrés avec `--fixed-fps 60` (une image = 1/60 s) et le projet Godot
  garde la cadence physique par défaut de 60 tics/s (SPEC §1.3 ; en-tête ORA : `"fps":60,
  "physics_ticks_per_second":60`, `"frame_dt_min":0.0167,"frame_dt_max":0.0167`). Une ligne `tick` du journal = une
  image Godot = un tick du nouveau moteur : la comparaison se fait image par image, sans rééchantillonnage.
- Toute autre fréquence obligerait à interpoler les positions oracle et casserait l'égalité des instants d'événements
  (voir 2.3). 60 Hz est donc imposé par la parité, pas choisi.

### 2.2 Représentation du temps

- Le temps est un **compteur entier** : `phase_tick: u64` (ticks depuis le début de la phase). Les secondes sont
  dérivées : `phase_time = phase_tick as f64 / 60.0`. Pas d'accumulation flottante (Godot accumule
  `phase_time += delta`, EVT:47-49 ; l'écart est de l'ordre de 1e-12 s et sans effet une fois quantifié, voir 2.3).
- `pull_time = pull_offset + phase_time`, `pull_offset` donné par la phase dans `pack.toml` (P1 0, P2 112,9, P3 484,5,
  **P4 0**, SPEC §1.2 et incohérence SPEC §12.1 reproduite telle quelle pour la parité, cf. §20).
- Un point de départ à `start_s` fixe `phase_tick = round(start_s * 60)`. Tous les points de départ de TEA sont des
  multiples de 1/60 s (une décimale au plus, INV §1-4).
- **Une seule horloge** : la position de timeline et `phase_time` sont la même valeur (SPEC §1.2 demande de supprimer
  les deux horloges Godot).

### 2.3 Quantification des entrées de timeline (mesuré)

Une entrée de timeline à l'instant `T` (secondes de phase) se déclenche au tick

```
fire_tick(T) = ceil(T * 60 - 1e-6)
```

et les événements qu'elle émet portent `t = fire_tick / 60`. Vérifié sur ORA `p1/m3_protean_1__default.jsonl` :
`protean_visible_cast` (T = 66,06, P1:227) → événement `cast_started` à `f = 184`, `t = 66.0667` ;
`protean_visible_hit` (69,04) → `t = 69.05`, `f = 363` ; `protean_invisible_a` (71,14) → `t = 71.15`, `f = 489`
(départ de mécanique à 63,0 : `f = fire_tick - 3780`). Le `- 1e-6` absorbe `0.05 * 60 = 3.0000000000000004` : l'entrée
`pull` (0,05, P1:204) sort à `f = 3`, `t = 0.05` (mesuré dans `m1_opening_tornadoes_1__default.jsonl`).

Plusieurs entrées au même tick s'exécutent dans l'ordre (temps croissant, puis timeline de phase avant timeline de
strat, puis ordre de déclaration après expansion des `repeat`, `03` §3.5) ; Godot écrasait les doublons exacts (SPEC §1.1), aucune timeline TEA n'en contient (SPEC §1.1,
exécuté).

### 2.4 Minuteries (`after`) : quantification (mesuré)

Une minuterie créée au tick `k` avec un délai `d` s'exécute au tick

```
k + max(1, ceil(d * 60 - 1e-6))
```

**au début** de ce tick (étape 1 de 2.5), avant tout déplacement. Les événements qu'elle émet portent
`t = (k + n) / 60`. Vérifié : la minuterie 0,3 s de `protean_visible_cast` (P1:534) est créée à `f = 184` ; le healer
`h1` bouge pour la première fois dans la ligne `tick` `f = 202` = 184 + 18 (mesuré). C'est le comportement de
`create_timer` Godot (minuteries traitées après les nœuds, donc avant la physique de l'image suivante) ; ce modèle
remplace les 26 sites `create_timer` (INV §6) et rend les minuteries pausables, accélérables et rejouables.
Ce cas ne départage pas l'ordre minuteries / entrées de timeline : les deux passent avant la physique (2.5).

### 2.5 Ordre exact des opérations dans un tick

État au début du tick `k` : `phase_tick = k`. Correspondance avec une image Godot entre crochets.

| Étape | Contenu | Temps des événements | Correspondance Godot |
|---|---|---|---|
| 0 | Appliquer les `PlayerCommand` du tick (ordre : `slot` croissant, puis ordre de réception) | — | entrées clavier |
| 1 | Minuteries dues (`fire_tick == k`, ordre `(fire_tick, seq)`), puis interpolations (`Tween` : `npc_goto`, knockback, `slide_to`) d'un pas `DT` | `k/60` | fin de l'image précédente : `process_timers` puis `process_tweens` |
| 2 | Entrées de timeline dues (`fire_tick(T) == k`), puis marqueur de fin de mécanique | `k/60` | `AnimationPlayer` (piste méthode) : appel exécuté **avant** la physique de l'image qui porte ses événements (mesuré, ci-dessous) |
| 3 | Physique des personnages : gravité, marche des bots, déplacement humain, orientation, arrivée | — | `_physics_process` (PCH:167-203, PMC) |
| 4 | Avance de l'horloge : `phase_tick = k + 1` | — | `TeaEvents.advance` (SEQ:166-168) |
| 5 | Suivis de PNJ, détours, routes, séparation (dans cet ordre) | `(k+1)/60` | `_update_followers`, `_update_detours`, `_update_via`, `_separate_bots` (SEQ:166-174) |
| 6 | Décompte des statuts (expiration, 8.3) | `(k+1)/60` | minuteries des icônes (`debuff.gd:85-93`) |
| 7 | Crochet `on_tick` des scripts (contrôles continus) | `(k+1)/60` | `_process` de la phase (ex. P1:716-753) |
| 8 | Échantillon du journal : ligne `tick` d'indice `f`, `t = (k+1)/60` | — | `REC._tick` (priorité 1000000, REC:41, REC:220-252) |

Points mesurés qui fixent cet ordre :
- la première ligne `tick` d'un départ à 63,0 porte `t = 63.0167` (ORA m3, `f = 0`) : l'échantillon est pris
  **après** l'avance d'horloge ;
- un `npc_goto` émis au tick 3 (`pull`, P1:308) déplace le boss pour la première fois dans la ligne `f = 4`
  (ORA m1 : `z` 85,37 → 85,47) : l'interpolation démarre à l'étape 1 du tick suivant ;
- les fails émis par les contrôles continus portent `t = (k+1)/60` (l'horloge est déjà avancée quand `_process`
  de la phase tourne, SEQ:166-174 puis P1:716) ;
- **une entrée de timeline passe avant la physique du même tick** (mesuré le 02/12, revue `08` n° 1) : ORA
  `m2_dolls_exhaust__default.jsonl` (départ 32,0 = tick 1920) : `dolls_go` (T = 33,0, P1:212) a `fire_tick = 1980`,
  donc `f = 60` ; `t1` reste à x = 82,6052 de `f = 56` à `f = 59` et a déjà fait un pas complet dans l'échantillon
  `f = 60` (82,6627 ; 105,1774, soit 6,2174 / 60 = 0,1036 y). ORA `m3_protean_1__default.jsonl` : `protean_stack`
  (T = 63,5, P1:226) a `f = 30` ; dans l'échantillon `f = 30`, `r1` passe de 135° à 223,4089° (orientation d'arrivée
  vers le centre) à position inchangée. Avec la physique avant les entrées, ces deux changements apparaîtraient en
  `f = 61` et `f = 31`. Les estampilles d'événements restent `k/60` (`cast_started` de `m2` : `f = 45`, `t = 32.75`).
  Cause probable (hypothèse, non vérifiée dans les sources Godot) : les appels de piste méthode de l'`AnimationPlayer`
  sont différés à la fin de l'image précédente ;
- `npc_goto` émis par l'entrée `pull` (tick 3) bouge le boss en `f = 4` (ci-dessus) : l'interpolation créée à
  l'étape 2 fait son premier pas à l'étape 1 du tick suivant, ce qui impose « interpolations avant entrées ».

Test de parité obligatoire (vague 2) : pour ORA m2 et m3, le premier échantillon où un bot bouge ou tourne après
`dolls_go` et `protean_stack` est `f = 60` et `f = 30`.

Non vérifié par mesure (choix, §21) : la place de l'étape 6 par rapport à l'étape 5 et 7 (les icônes Godot sont des
nœuds d'interface dont l'ordre de traitement relatif à la séquence n'a pas été établi) ; l'ordre relatif d'une
minuterie et d'une entrée de timeline dues au **même** tick (choix : minuteries d'abord ; à mesurer sur le premier
journal oracle où les deux coïncident).

### 2.6 Indice d'image `f` du journal

`f` = nombre d'échantillons déjà écrits depuis le lancement du run (REC:71-79 : `_tick()` puis `_frame += 1`). Les
événements émis avant le premier échantillon (démarrage, §15) ont `f = 0` ; un événement émis pendant le tick qui
produira l'échantillon `f` porte ce même `f`. `World::frame` suit cette règle.

---

## 3. Unités, repères, angles

- Coordonnées internes = **coordonnées du jeu en yalms** : `x` vers l'est, `z` vers le sud, centre de l'arène
  (100, 100). C'est le repère du journal (en-tête ORA `"coords"`) et des tables XIV de P2-P4. Godot travaille en
  « unités sim » = yalms × 2,3 centrées sur 0 (GLO:7, GLO:11-12) : le Rust n'a pas cette échelle.
- Conversion d'une constante Godot exprimée en unités sim : longueur `/ 2.3`, aire `/ (2.3 * 2.3)`. Le code Rust écrit
  la conversion en clair à côté de la source, par exemple `const ARRIVE_DIST2: f64 = 0.1 / (2.3 * 2.3); // PCH:178`.
- Hauteur `y` en yalms (journal : `"y"` en yalms, REC:285-287). Elle n'entre dans aucune règle sauf P4 (saut = bouger,
  SPEC §2).
- Cap (bearing) en degrés boussole : 0 = nord (-z), 90 = est. `bearing_dir(deg) = (sin, -cos)` ;
  `bearing_of(v) = fposmod(deg(atan2(v.x, -v.z)), 360)` (GLO:153-174).
- `rel(offset, north, center)` : `offset` en yalms dans un repère « nord relatif en haut », tourné de `north` degrés
  dans le sens horaire vu du dessus puis ajouté à `center` (défaut (100, 100)) :
  `x' = o.x cos θ - o.z sin θ`, `z' = o.x sin θ + o.z cos θ` (SEQ:671-673, `Vector2.rotated`).
- `angle_difference(a, b)` = différence enveloppée dans [-π, π] (fonction Godot utilisée par SEQ:725).

---

## 4. Monde par instance, instantanés

### 4.1 Séparation statique / dynamique

```rust
/// Static data of one run, built by `pack` + `sim-script` from a validated pack. Never mutated, never serialized
/// into snapshots (restored by re-loading the same pack, whose logic hash is checked, 03-pack-format.md §8).
pub struct RunDefs {
    pub pack_id: String,
    pub logic_hash: [u8; 32],
    pub phases: Vec<PhaseDef>,                 // pack.toml order; index = TeaEvents phase index (0-based)
    pub choices: Vec<ChoiceDecl>,              // choices.toml
    pub npc_defs: BTreeMap<String, NpcDef>,    // ids.toml [npc.*]
    pub status_defs: BTreeMap<String, StatusDef>, // ids.toml [status.*]
    pub arena: ArenaDef,                       // per phase override possible (PhaseDef::arena)
    pub player_hitbox: f64,                    // 0.5 y (SEQ:686)
}

pub struct PhaseDef {
    pub id: String,                // "p1"
    pub index: u8,                 // 0..=3 for TEA
    pub pull_offset: f64,          // seconds
    pub arena: ArenaDef,
    pub starts: Vec<StartPoint>,   // timeline.toml [[start]]
    pub mechanics: Vec<MechanicDef>, // timeline.toml [[mechanic]]
    pub entries: Vec<TimelineEntry>, // phase timeline + strat timeline, expanded (repeat, anchors, p::), then
                                     // sorted by (fire_tick, source, declaration index) (03 §3.5)
}

pub struct TimelineEntry { pub t: f64, pub fire_tick: u64, pub call: String, pub args: Vec<Value>, pub decl: u32,
                           pub source: EntrySource }
pub enum EntrySource { Phase, Strat }      // strat entries call the Strat set only (03 §3.5, T015)
pub struct StartPoint { pub key: String, pub label: String /* i18n key */, pub t: f64, pub reach: StartReach }
/// How a start point > 0 is reached (03 §3.5): `Script` calls skip_to(key) (TEA, needed for oracle parity),
/// `Replay` simulates from the phase start with every seat on bots, as fast as possible (default for new packs).
pub enum StartReach { Script, Replay }
pub struct MechanicDef { pub key: String, pub label: String, pub start: usize, pub end: Option<f64>, pub choices: Vec<String> }

/// One running simulation.
pub struct Sim {
    pub defs: std::sync::Arc<RunDefs>,
    pub world: World,
}
```

### 4.2 `World` : tout l'état dynamique, sérialisable, clonable

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct World {
    pub config: RunConfig,              // §13.4 ; immutable during the run
    pub clock: Clock,
    pub frame: u64,                     // journal `f` (§2.6)
    pub run_state: RunState,
    pub players: [Player; 8],           // index = Slot::index()
    pub npcs: Vec<NpcSlot>,             // slab, see §5.3
    pub npc_keys: BTreeMap<String, NpcId>,
    pub oid_spawns: BTreeMap<u32, u32>, // OID -> spawns so far (journal ids, §5.3)
    pub tethers: Vec<Tether>,
    pub headmarkers: Vec<Headmarker>,
    pub telegraphs: Vec<Telegraph>,     // visual only (§10.1)
    pub baits: Vec<BaitPreview>,        // visual only (§10.2)
    pub avoid_zones: Vec<AvoidZone>,    // insertion order matters (SEQ:511-545)
    pub timers: Vec<Timer>,             // sorted by (fire_tick, seq)
    pub tweens: Vec<Tween>,
    pub vulns: BTreeMap<(Slot, String), u64>, // (slot, vuln key) -> expiry phase_tick (SEQ:855)
    pub fails: Vec<FailRecord>,
    pub fail_count: u32,
    pub choices: ChoiceState,
    pub bots: BotGlobals,
    pub script: ScriptState,
    pub next_seq: u64,                  // monotonic id for timers / tweens / telegraphs
    #[serde(skip)]
    pub pending_events: Vec<StampedEvent>, // drained by the caller after each step
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Clock { pub phase: u8, pub phase_tick: u64, pub pull_offset: f64, pub paused_by_end: bool }

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RunState { Running, Ended { clean: bool }, ScriptError }

/// Script-owned state (mechanics `this` map and strat `this` map), stored here so a snapshot is complete.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScriptState { pub mech: Value, pub strat: Value }

/// Script-neutral value tree (no Rhai types in sim-core). Maps are ordered (BTreeMap) like Rhai's Map.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Value {
    Unit, Bool(bool), Int(i64), Float(f64), Str(String), Vec2(Vec2),
    Array(Vec<Value>), Map(BTreeMap<String, Value>),
}
```

- **Pas de global** : aucun `static mut`, `thread_local!` ni singleton dans `sim-core`. Deux `Sim` coexistent dans un même
  processus (tests, rejeu, hôte multi-sessions).
- **Instantané** = `world.clone()`. Taille estimée : 8 joueurs + ≤ 30 PNJ (P3 en crée 18 sites, INV §3.15) + quelques
  dizaines de télégraphes / minuteries, sans tableau volumineux : de l'ordre de quelques dizaines de kilo-octets.
  Le clone ne fait que copier des `Vec` et `BTreeMap` (pas d'`Rc`, pas de pointeur partagé). Mesure à faire au premier
  prototype (§21).
- Sérialisation : `serde` (JSON pour les tests et le débogage, `postcard` pour le réseau et les instantanés compacts,
  cf. `04-session-protocol.md`).
- `pending_events` n'est pas sérialisé : un instantané est pris entre deux ticks, file vide.

---

## 5. Entités et identifiants

### 5.1 Sièges joueurs

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Slot { T1, T2, H1, H2, M1, M2, R1, R2 }   // ROLE_KEYS order (G:16-34)

impl Slot {
    pub const ALL: [Slot; 8];
    pub fn index(self) -> usize;               // 0..8, ROLE_KEYS order
    pub fn key(self) -> &'static str;          // "t1".."r2" (journal ids, script role keys)
    pub fn from_key(key: &str) -> Option<Slot>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Pilot { Bot, Human }
```

`Pilot::Human` remplace toutes les lectures « joueur humain » de SPEC §7 (`is_player() and not spectate_mode`).
Le mode spectateur Godot = tous les sièges en `Bot`.

### 5.2 Joueur

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Player {
    pub slot: Slot,
    pub pilot: Pilot,
    pub pos: Vec2,                 // ground position (x, z), yalms
    pub y: f64,                    // height, yalms
    pub vy: f64,                   // vertical speed, yalms/s
    pub on_floor: bool,
    pub face: Option<f64>,         // compass deg; None = no model (REC:274-281 writes null)
    pub vel: Vec2,                 // horizontal velocity (humans: smoothed input, bots: walk)
    pub move_speed: f64,           // BASE speed, yalms/s, 14.3 / 2.3 (PCH:10)
    pub speed_factors: Vec<(String, f64)>, // keyed multipliers (P3 heavy slow zones, tea_p3_slow_zones.gd:78-83)
    // effective speed (journal "speed", script move_speed()) = move_speed * 1.25 if sprinting * product(factors):
    // multiplicative on purpose, it commutes with Sprint (tea_p3_slow_zones.gd:79)
    pub wall_out: bool,            // death-wall edge state (§11.2)
    pub nav: BotNav,               // bot steering state (§14)
    pub sliding: bool,             // knockback / slide in progress (PCH:38)
    pub kb_resist_until: Option<u64>,  // phase_tick ; Arm's Length (PMC:278-284, P1:417-419)
    pub sprint_until: Option<u64>, // bot_sprint / Sprint x1.25 10 s (SEQ:424-438)
    pub frozen: bool,              // P3 Temporal Stasis freeze (player.gd:83-111)
    pub statuses: Vec<Status>,     // ordered by application (party-list order)
    pub input: InputState,         // last human input (§6)
    pub dead: bool,                // SEQ:856 ; a dead player keeps playing (SPEC §3.4)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Vec2 { pub x: f64, pub z: f64 }
```

### 5.3 PNJ (boss, adds, objets, helper)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct NpcId { pub index: u32, pub gen: u32 }

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct NpcSlot { pub gen: u32, pub npc: Option<Npc> }

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Npc {
    pub key: String,               // script key ("liquid", "rage0")
    pub def: String,               // ids.toml [npc.<def>]
    pub oid: u32,
    pub name_id: u32,              // BNpcName id, 0 = unknown (journal "name_id")
    pub journal_id: String,        // format!("{:X}#{}", oid, n) (REC:87-104)
    pub pos: Vec2,
    pub y: f64,
    pub face: f64,                 // compass deg, default 180 (NPC:19)
    pub hitbox: f64,               // yalms (SEQ:353-354)
    pub visible: bool,
    pub targetable: bool,
    pub label: Option<Text>,       // text above the NPC (set_label)
    pub follow: Option<Follow>,    // SEQ:252-280
    pub facing_locked: bool,
    pub statuses: Vec<Status>,
    pub cast: Option<CastState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum EntityRef { Player(Slot), Npc(NpcId) }
```

- Identifiant de journal d'un PNJ : `"<OID en hexadécimal majuscule>#<n>"`, `n` = nombre de PNJ de cet OID déjà
  apparus **depuis le début du run** (compteur non remis à zéro entre phases, REC:100-104). Exemple : `2C47#0`,
  helper `233C#3`. Joueurs : `"t1"`…`"r2"` (REC:94-96).
- Clé de script : une clé déjà utilisée est **écrasée** sans retirer l'ancien PNJ (SEQ:353-361). Le moteur reproduit ce
  comportement (l'ancien reste dans la table des PNJ, sans clé) et `cli check` le signale en avertissement à l'exécution.
- Le helper `OID 0x233C` (SEQ:387-401) n'est pas un cas spécial : c'est un PNJ invisible, non ciblable, hitbox 0,5,
  déclaré dans `packs/common/ids.toml` (`[npc.helper]`).

---

## 6. L'unique entrée : `PlayerCommand`

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlayerCommand { pub slot: Slot, pub kind: CommandKind }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CommandKind {
    /// Held movement input in WORLD space (the client resolves the camera). Zero = stop. Persists until changed.
    Move { dir: Vec2 },
    /// Model facing, compass deg (the model follows the camera, PMC:196-204).
    Face { bearing: f64 },
    Jump,                                  // PMC:172-177
    Sprint,                                // x1.25 for 10 s (PMC:287-300)
    ArmsLength,                            // kb resist 6 s (PMC:278-284)
    Dash { bearing: f64 },                 // 15 sim = 6.52 y forward in 0.5 s (PMC:268-275)
    /// Who drives the slot. Issued by the session (join, leave, bot fill), never by a client directly.
    SetPilot(Pilot),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InputState { pub dir: Vec2, pub jump_queued: bool }
```

- C'est la **seule** entrée du monde. Le ciblage (clic, Tab, PMC:245-247, target_controller.gd:26) n'a aucun effet
  de mécanique (SPEC §7) : il reste côté client. Pause, vitesse, retour arrière sont des ordres de **session**, pas
  des commandes (cf. `04`).
- Commandes d'un siège `Bot` : ignorées sauf `SetPilot`.
- **Assainissement** (défense en profondeur ; l'hôte valide aussi à la réception, `04` §4.1) : une commande avec une
  valeur non finie (NaN, ±inf) est ignorée ; `Move.dir` est ramené à `|dir| <= 1` ; `Face`/`Dash.bearing` est pris
  modulo 360. Ainsi une entrée hostile ne peut ni accélérer un personnage ni empoisonner sa position (et le rejeu).
- `SetPilot(Bot)` sur un siège jusque-là `Human` : `nav.target = nav.ghost` (dernière destination ordonnée par la
  strat pour ce siège, §14.1) ou la position courante s'il n'y en a pas ; `nav.final_dest = nav.ghost` ;
  `nav.at_target = false` ; `input` remis à zéro. Le bot reprend donc immédiatement la place que la strat lui
  donne, sans attendre la prochaine entrée de timeline (revue `08` n° 31). `SetPilot(Human)` : `nav.ghost` garde la
  dernière cible du bot.
- Rejeu exact = `RunConfig` + liste `(tick, PlayerCommand)` (cf. `04` §6).
- Mouvement humain : vitesse horizontale lissée `vel = vel.lerp(dir * speed, 20 * DT)` (PMC:117-128, accélération 20),
  bloqué si `frozen` ou `sliding` (PMC:113) ; saut 13 sim/s puis gravité 37 sim/s² (PMC:172-177), convertis en yalms.

---

## 7. Bus d'événements

Mêmes noms et mêmes charges que `TeaEvents` (EVT:12-29) et que le journal oracle (REC:47-66), plus les trois
événements que l'enregistreur tire de l'interface (`fail`, `end_summary`, `seq_finished`, REC:161-175).

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StampedEvent { pub frame: u64, pub phase_tick: u64, pub pull_offset: f64, pub ev: SimEvent }
// t = phase_tick / 60 ; pt = pull_offset + t   (journal "t", "pt")

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SimEvent {
    PhaseStarted { phase: u8 },                                              // EVT phase_started (0-based)
    NpcSpawned { id: NpcId, oid: u32, name_id: u32, name: Text, hitbox: f64,
                 visible: bool, targetable: bool, pos: Vec2, y: f64, face: f64 },
    NpcRemoved { id: NpcId },
    CastStarted { src: EntityRef, aid: u32, cast_s: f64, tgt: Option<EntityRef> },
    ActionEffect { src: EntityRef, aid: u32, targets: Vec<EntityRef>, pos: Option<Vec2> },
    StatusAdded { tgt: EntityRef, sid: u32, dur: f64, src: Option<EntityRef> },
    StatusParam { tgt: EntityRef, sid: u32, param: u32 },                    // P4 only (P4:1744)
    StatusRemoved { tgt: EntityRef, sid: u32 },
    TetherCreated { src: EntityRef, tgt: EntityRef, tether: u32 },
    TetherRemoved { src: EntityRef, tgt: EntityRef },
    Headmarker { tgt: EntityRef, icon: u32 },
    VfxSpawned { tgt: EntityRef, path: String },
    DirectorUpdate { category: u32 },                                        // declared, never emitted (EVT:26)
    NpcYell { src: EntityRef, text: Text, ago: f64 },
    Fail { text: Text },                                                     // fail-list line (REC:165-171)
    EndSummary { text: Text },                                               // "Mechanic clean." / "over"
    SeqFinished { game_phase: u8, fail_count: u32 },                         // 1-based, REC:174-175
    // --- not in TeaEvents (journal diff ignores them by default, 05-cli.md §4.4) ---
    StatusExpired { tgt: EntityRef, sid: u32 },                              // SPEC §12.7
    ScriptError { error: ScriptErrorInfo },
    /// Death counted but NOT in the fail list (P3:683-688 prints it to the console only). cli prints it as a FAIL line.
    SilentFail { text: Text },
    /// Silent removals made visible to clients (01 §8.1 replace_status_silently, §9 cast cleared). Not journaled.
    StatusReplaced { tgt: EntityRef, sid: u32 },
    CastCleared { src: EntityRef },
    /// Presentation only (02 §5.4): never read by any rule, ignored by the journal diff.
    NpcRekeyed { id: NpcId, key: String },
    NpcNameId { id: NpcId, name_id: u32 },
    NpcLook { id: NpcId, look: NpcLook },          // tint (colour key, secs), rim (colour key), body_of (slot)
    NpcFx { id: NpcId, fx: String, step: u32 },    // e.g. "explode" of a Wormhole step (P3:1804-1858)
}
```

Règle : tout changement d'état visible par un client a un événement, ou est porté par une liste complète de la vue
(`04` §5.2). Aucun retrait « silencieux » côté client.

Correspondances délicates (toutes nécessaires pour la parité du journal) :
- `ActionEffect.pos = None` s'écrit `"pos":[100.0,100.0]` dans le journal : Godot passe `Vector2.ZERO` (sim) = centre
  XIV (SEQ:381 ; ORA m3 `action_effect … "pos":[100.0,100.0]`).
- `NpcYell` : le journal écrit `text_en` et `text_fr` ; le moteur porte une clé, le rédacteur de journal la rend en
  `en` et en `fr`.
- `NpcSpawned.name` : clé de texte (nom du jeu par `name_id` si connu, sinon clé du pack) ; rendue en anglais dans
  le journal. Les `name_id` de TEA valent 0 aujourd'hui (ORA m3) : la comparaison du champ `name` est optionnelle
  (`05-cli.md`).
- Le bus est **en sortie seulement** (SPEC §4 : aucune règle de mécanique ne s'y abonne). Les scripts n'écoutent pas
  le bus ; ils lisent l'état du monde.

---

## 8. Statuts

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    pub sid: u32,
    pub name: String,          // logical key (has/remove by name, SEQ:410-418) ; journal "name"
    pub variant: u8,           // index into StatusDef::ids (0 for single-id statuses), e.g. Nisi alpha..delta (P2:59-60)
    pub stacks: u32,           // 0 = not stackable (journal "stacks":0, mesuré)
    pub duration: f64,         // seconds ; 0 = permanent ; >= 3600 = "until resolved" (debuff.gd:14, 42-46)
    pub applied_tick: u64,     // phase_tick of application
    pub param: Option<u32>,
    pub source: Option<EntityRef>,
}
```

### 8.1 Pose et retrait
- `add_status(tgt, def, duration, stacks)` : émet `StatusAdded { src: None }` (source toujours `null`, SEQ:412), puis
  ajoute le statut. Si `stacks > 1` et qu'un statut de même nom existe : ajout de piles, sans nouvel événement de
  statut à l'interface (member_container.gd:46-57) — l'événement `StatusAdded` est quand même émis (il est émis avant,
  SEQ:412). Sinon un **nouveau** statut est ajouté même si le nom existe déjà (doublon possible, SPEC §3.7).
- `remove_status(tgt, def)` : émet `StatusRemoved` puis retire **le premier** statut de ce nom (SEQ:416-418), quelle
  que soit sa variante.
- **Variantes** : un nom logique peut porter plusieurs SID (`ids.toml` `ids = [...]`, `03` §3.3) : Godot pose le nom
  `"nisi"` avec `NISI_SID[letter]` (P2:768-769, P2:777-778 ; SEQ:410-418 : nom et SID sont deux arguments
  indépendants), idem `"judgment"` (P2:60). `add_status(tgt, def, duration, stacks, variant)` choisit le SID
  `ids[variant]` ; le journal garde `name = "nisi"` et le SID de la variante ; `has_status` par nom ignore la variante.
- `hit()` retire l'ancienne vulnérabilité **sans** événement (`character.remove_debuff`, SEQ:871-872) avant de la
  reposer avec `add_status` (événement `StatusAdded`) : primitive interne `replace_status_silently`.

### 8.2 Statuts des PNJ
Même structure, stockés dans `Npc::statuses` (REC:122-135 les dérive des événements).

### 8.3 Expiration (mesuré)
Soit `e = phase_tick_courant - applied_tick + 1` (le tick de pose compte, mesuré : `tick_left = 0.9833` dans
l'échantillon du tick de pose). Pour `duration = d` (0 < d < 3600) :
- `rem = ceil(d) - floor(e / 60)` ; `tick_left = 1 - (e mod 60) / 60` (champs du journal, REC:268-269) ;
- le statut disparaît à l'étape 6 du tick où `e = ceil(d) * 60`, avant l'échantillon.
Vérifié sur ORA m3 : `water_res_down` (d = 4) posé à `f = 489`, `rem` 4 → 1, dernier échantillon présent `f = 727`
(`tick_left = 0.0167`), absent à `f = 728` = 489 + 239.
- L'expiration **n'émet pas** `status_removed` (debuff.gd:85-90 ; SPEC §12.7). Le moteur émet `StatusExpired`, ignoré
  par défaut par le comparateur de journaux. L'expiration n'a aucun effet de jeu en soi (SPEC §3.7) : les
  conséquences sont programmées par les scripts (ex. P1:693-696).

---

## 9. Casts

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CastState { pub aid: u32, pub start_tick: u64, pub cast_s: f64, pub target: Option<EntityRef>, pub bar: bool }
```

- `cast(src, aid, cast_s, target, bar)` émet **toujours** `CastStarted` (SEQ:374-378) et pose `CastState` sur la source
  (pour la barre de cast du HUD). Aucun effet n'est programmé : l'effet est une autre entrée de timeline (SPEC §3.5).
- `bar = false` = la barre n'est pas affichée (paramètre `show_bar`, ex. P1:420, P1:593). La règle Godot « barre déjà
  occupée → pas de nouvelle barre » (SEQ:376) est de l'affichage : elle est appliquée par le client, pas par le monde.
- `CastState` est effacé quand `phase_tick >= start_tick + round(cast_s * 60)` (étape 6) ou au prochain `cast` de la
  même source. Aucun événement (le jeu n'en émet pas non plus dans TeaEvents).
- `effect(src, aid, targets, pos)` émet `ActionEffect` (SEQ:381-382).
- `helper_cast(pos, aid, cast_s)` (SEQ:389-401) : PNJ `helper` créé à `pos` → `NpcSpawned`, `CastStarted` ; minuterie
  `cast_s` → `ActionEffect { pos: Some(pos), targets: [] }`, `NpcRemoved`, suppression.

---

## 10. Zones, formes, tests de touche

Deux choses distinctes, comme dans Godot (SPEC §3.2-3.3) : le **dessin** (télégraphes, sans effet) et les **tests
exacts** (fonctions pures). Les scènes de zones Waju avec « fail conditions » ne servent pas (SPEC §3.3).

### 10.1 Télégraphes (visuel seulement)

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Telegraph {
    pub seq: u64,
    pub shape: Shape,
    pub origin: Vec2,
    pub bearing: f64,
    pub spawned_tick: u64,
    pub life_s: f64,
    pub color: String,        // theme key (03-pack-format.md, theme.toml), never an RGBA literal in scripts
    pub flash: bool,          // life < 1.0 s : "snapshot flash", hidden when the viewer turns snapshots off (SEQ:821-824)
    pub owner: Owner,
}
```

`show_circle/cone/rect` (SEQ:827-850) créent un `Telegraph` ; défauts `life = 0.6`, couleur `"aoe"` =
`(1, 0.45, 0.15, 0.6)` (SEQ:687). La conversion d'angle pour le maillage Waju (SEQ:838) n'est **pas** reprise : le
rendu dessine la forme exacte. Le réglage « snapshots » est propre à chaque spectateur (client), le monde garde tout.

### 10.2 Aperçus d'appât (visuel seulement)

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScriptCall { pub target: ScriptTarget, pub name: String, pub args: Vec<Value> }   // same shape as a timer
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BaitPreview { pub seq: u64, pub shape: Shape, pub duration_s: f64, pub start_tick: u64,
                         pub pick: ScriptCall, pub origin: Option<ScriptCall>, pub color: String, pub owner: Owner,
                         pub last_pick: Option<Slot>, pub last_origin: Option<Vec2> }
```
Chaque tick (étape 7), le moteur appelle la fonction nommée `pick` (rôle ou `""`) et `origin` avec leurs arguments
et range le résultat dans l'aperçu ; la durée ne s'écoule que si le monde avance (SEQ:766-783). Aucune incidence sur
la résolution. **Aucune fermeture n'est stockée dans `World`** : un nom de fonction et des arguments `Value` se
clonent, se sérialisent et survivent à un rechargement à chaud ou à une restauration sur un autre hôte (revue `08`
n° 22 et 26). Les sites Godot capturent des variables locales (P4:892, P4:2066, P2:1227) : elles deviennent des
arguments.

### 10.3 Formes et tests exacts

```rust
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Shape {
    Circle { r: f64 },
    Cone { r: f64, angle_deg: f64 },
    Rect { length: f64, width: f64 },          // from origin along bearing, full width
    Donut { inner: f64, outer: f64 },          // not generic in Godot (P4:2149), see below
}

pub mod geom {
    pub fn in_circle(p: Vec2, center: Vec2, r: f64, hitbox: f64) -> bool;
    pub fn in_cone(p: Vec2, origin: Vec2, bearing: f64, r: f64, angle_deg: f64, hitbox: f64) -> bool;
    pub fn in_rect(p: Vec2, origin: Vec2, bearing: f64, length: f64, width: f64, hitbox: f64) -> bool;
    pub fn in_donut(p: Vec2, center: Vec2, inner: f64, outer: f64, hitbox: f64) -> bool;
    pub fn segment_distance(a: Vec2, b: Vec2, c: Vec2) -> f64;
}
```

Formules (H = `player_hitbox` = 0,5 y, SEQ:686 ; tout en yalms) :
- `in_circle` : `|p - c| <= r + H` (SEQ:715-716).
- `in_cone` (SEQ:719-728) :
  ```
  d = p - origin ; L = |d|
  if L > r + H            -> false
  if L < 0.01 / 2.3       -> true          // 0.01 sim (SEQ:723)
  diff = |angle_difference(rad(bearing), rad(bearing_of(d)))|
  side = asin(clamp(H / L, 0, 1))
  return diff <= rad(angle_deg / 2) + side
  ```
- `in_rect` (SEQ:732-738) : `fwd = bearing_dir(bearing)`, `r = p - origin`, `along = r·fwd`,
  `side = |r·(-fwd.z, fwd.x)|` ; vrai si `-H <= along <= length + H` et `side <= width/2 + H`.
- `in_donut` : `inner - H <= |p - c| <= outer + H` — **à confronter** à la formule de P4:2149 lors du portage de P4
  (P4 teste le donut à la main, SPEC §3.2) ; non utilisé par P1.
- Variantes de phase (`in_line`/`in_cross` P3:655-662, `in_cross` P4:654-658) : écrites en script avec ces primitives
  ou ajoutées ici **avec leur formule source** quand P3/P4 sont portés.
- Les tests incluent les morts (`roles_where` inclut les morts, SEQ:741-742 ; SPEC §12.12).

### 10.4 Propriété des objets (`Owner`)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Owner { pub phase: u8 }
```
Chaque télégraphe, aperçu, minuterie, interpolation, zone d'évitement, attache, marqueur et PNJ porte la phase qui
l'a créé ; c'est ce qui permet l'arrêt automatique (§15.3).

---

## 11. Vulnérabilités, fails, morts

Primitives (signatures Rust ; l'API Rhai est dans `02`) :

```rust
impl World {
    /// SEQ:622-625. fail_count += 1, FailRecord pushed, Fail event.
    pub fn fail(&mut self, text: Text);
    /// SEQ:880-882. dead = true, then fail(Text "fail-death" { reason }).
    pub fn kill(&mut self, slot: Slot, reason: Text);
    /// SEQ:861-873. For each slot IN ORDER (duplicates processed twice):
    ///   if vulns[(slot,key)] > phase_tick -> kill(slot, "fail-hit-with-vuln" {who, spell, vuln: raw key})
    ///   vulns[(slot,key)] = phase_tick + round(secs * 60)
    ///   if status: replace_status_silently(slot, key) ; add_status(slot, status, secs)
    /// Does nothing when `vuln` is None (no damage is simulated).
    pub fn hit(&mut self, defs: &RunDefs, slots: &[Slot], spell: Text, vuln: Option<&VulnSpec>);
    pub fn has_vuln(&self, slot: Slot, key: &str) -> bool;                 // SEQ:876-877
    /// SEQ:886-893. Counts in FIRST-APPEARANCE order across lists, kills when count > max_hits
    /// with "fail-hit-by-n" { who, count, spell }.
    pub fn check_overlaps(&mut self, lists: &[Vec<Slot>], spell: Text, max_hits: u32);
    /// P3:683-688. dead = true, fail_count += 1, FailRecord { counted: true, listed: false }, SilentFail event
    /// (console line only, NO fail-list line, NO Fail event). Once-per-role flags stay in the script (P3 `_oob`).
    pub fn count_death(&mut self, slot: Slot, console: Text);
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VulnSpec { pub key: String, pub secs: f64, pub status: Option<String> /* ids.toml [status.*] */ }

/// counted: adds to fail_count ; listed: has a fail-list line (Fail event, journal `fail`).
/// fail/kill: counted + listed ; death wall (ListedNotCounted): listed only ; count_death: counted only.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FailRecord { pub phase_tick: u64, pub text: Text, pub counted: bool, pub listed: bool, pub death_of: Option<Slot> }
```

- La vulnérabilité compare `>` strictement `phase_tick` (SEQ:866 compare des secondes ; avec un temps entier, même
  résultat puisque les deux côtés sont des multiples de 1/60 s).
- Une mort ne retire pas le joueur : il continue de bouger, d'être compté dans les zones et de produire des fails
  (SEQ:856 ; SPEC §3.4). Seul P4 filtre les morts, en script (P4:634-635).
- Pas de déduplication générique des fails (SPEC §8.1) ; les scripts gardent leurs drapeaux.
- Mur de mort (SPEC §8.3, §12.4) : `ArenaDef { shape: Circle { r: 20.0 }, deathwall: DeathwallMode }` avec
  `DeathwallMode::ListedNotCounted` (comportement Godot, tea_arena.gd:172-176 : ligne dans la liste, compteur
  inchangé, `FailRecord { counted: false, listed: true }`) ou `Counted`. TEA garde `ListedNotCounted` pour la
  parité ; la règle inverse de P3 (mort comptée **sans** ligne, P3:683-688) passe par `count_death` (ci-dessus),
  appelée par le script P3.

### 11.2 Déclenchement du mur de mort (règle exacte)

Godot (tea_arena.gd:127-143) : `Area3D` cylindre de rayon `r`, masque 4 (personnages), signal `body_exited` ; le
gestionnaire (tea_arena.gd:172-176) revérifie que le **centre** est hors du disque (`contains`, tea_arena.gd:165-169)
puis écrit `"%s hit deathwall." % body.name`. Transcription :
- **sur front** : le fail est émis quand le **corps** du personnage quitte entièrement le cylindre, c'est-à-dire
  `|pos - centre| > r + R_corps` (rayon de la capsule : `bot.tscn:7` `radius = 0.3` sim = 0,1304 y ; `player.tscn:9`
  `radius = 0.01` sim = 0,0043 y ; échelle des nœuds 1, bot.tscn:15 et player.tscn:21), une seule fois par sortie
  (`wall_out = true`) ; réarmé quand le corps recoupe le cylindre (`|pos - centre| <= r + R_corps`) ;
- testé après la physique (étape 3), émis avec un **délai d'un tick** (les signaux d'aire Godot sont émis à la
  synchronisation physique suivante) : **non mesuré**, aucun journal oracle ne contient de mur de mort (recherche
  « deathwall » dans `oracle/` le 02/12 : 0 ligne). À calibrer sur un journal oracle avec une projection hors de
  l'arène (P1/P2/P3 ont des knockbacks), à générer ;
- texte : argument « nom de nœud » (`06` §3.1) : `"<nom de rôle> (Bot)"` pour un bot (bot.gd:14), `"Player"` pour le
  siège humain (nom du nœud racine de `player.tscn:12`, non renommé par party_controller.gd:69-77, lu, non mesuré).

### 11.1 Règles déclaratives (modèle `FailRules.cs`)

Les champs de `FailRule` (FailRules.cs:10-24) sont des combinaisons de ces primitives. Ils sont exposés comme
**données optionnelles** d'une mécanique, pour les nouveaux packs ; la traduction de TEA depuis Godot utilise les
primitives directement (la parité exige l'ordre exact des messages).

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FailRule {
    pub key: String,
    pub enabled: bool,          // FailRules.cs:13 ; toggled per run in RunConfig::rule_overrides
    pub max_hits: u32,          // check_overlaps(max_hits)       FailRules.cs:14
    pub vuln: Option<VulnSpec>, // hit(..., vuln)                  FailRules.cs:15-17
    pub kill_if_status: Option<String>,  // kill if the target has this status   FailRules.cs:19
    pub min_stack: u32,         // everyone in the zone dies if fewer       FailRules.cs:21
    pub foreign_kills: bool,    // hit by a shape aimed at someone else = death   FailRules.cs:23
}
pub fn resolve(world: &mut World, defs: &RunDefs, rule: &FailRule, hits: &[AimedHit], spell: Text);
pub struct AimedHit { pub aimed_at: Option<Slot>, pub slots: Vec<Slot> }
```
Ordre d'application dans `resolve` : `foreign_kills`, `min_stack`, `kill_if_status`, `vuln`, puis `max_hits`.
Choix sans source (FailRules.cs ne fixe pas d'ordre) : §21.

---

## 12. Ciblage (modèle `TargetRules.cs`)

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TargetRule {
    Closest { count: u32 },           // TargetRules.cs:44
    Furthest { count: u32 },          // TargetRules.cs:45
    Roles { slots: Vec<Slot> },       // TargetRules.cs:49
    All,                              // TargetRules.cs:50
    Choice { key: String, pool: Vec<Slot>, count: u32 }, // replaces Random (TargetRules.cs:46-48): a named choice
}
pub fn pick_targets(world: &World, rule: &TargetRule, origin: Vec2, include_dead: bool) -> Vec<Slot>;
pub fn slots_by_distance(world: &World, point: Vec2, among: &[Slot]) -> Vec<Slot>;
```

- `slots_by_distance` = `roles_by_distance` (SEQ:629-633) : tri par distance², **stable**, égalités départagées par
  l'ordre des sièges. Godot utilise `sort_custom` (ordre des ex-aequo non garanti, SPEC §3.1) : divergence possible
  seulement à égalité exacte.
- `Random` n'existe plus : un tirage est un **choix nommé** (§13). `Custom` (code C# compilé, TargetRules.cs:52-68)
  devient une fonction de script (`02`).
- `TargetRules.cs` ne garde que les vivants (`!IsDead`, TargetRules.cs:40) alors que le sim Godot inclut les morts
  (SEQ:741-742) : `include_dead` est explicite ; les traductions Godot passent `true`.

---

## 13. Choix (aucune graine cachée)

### 13.1 Déclaration (`choices.toml`, cf. `03`)

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ChoiceDecl {
    pub key: String,
    pub label: String,              // i18n key
    pub options: Vec<String>,       // i18n keys (or the "roles" shorthand expanded to role keys)
    pub default: ChoiceSetting,     // Random, or Fixed(i) (= choice_or default, SEQ:658-666)
    pub hidden: bool,               // roll()/roll_shuffle() keys, prefix "_" (SEQ:643-653)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChoiceSetting { Random, Fixed(u32) }
```

### 13.2 Résolution

```rust
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ChoiceState {
    pub seed: u64,                                   // per run, displayed in the UI and in the journal header
    pub settings: BTreeMap<String, ChoiceSetting>,  // user tokens: fixed value or die
    pub resolved: BTreeMap<String, ResolvedChoice>, // everything drawn in this run (tokens on the timeline)
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedChoice { pub value: u32, pub count: u32, pub drawn: bool, pub at_tick: u64 }

impl ChoiceState {
    /// First call: Fixed(v) with v < count -> v ; otherwise drawn from the key's own stream. Later calls return
    /// the cached value (error if `count` differs).
    pub fn draw(&mut self, key: &str, count: u32, at_tick: u64) -> Result<u32, SimError>;
}
```

- Règle de forçage identique à `pick` (SAV:95-115) : une valeur fixée hors plage retombe sur le tirage.
- **Flux par clé**, indépendants de l'ordre des tirages (Godot : un RNG global, l'ordre des tirages fait partie du
  contrat, SPEC §5.2 ; ici un tirage de plus ou de moins ne décale rien) :

```rust
pub fn fnv1a64(bytes: &[u8]) -> u64;                 // offset 0xcbf29ce484222325, prime 0x100000001b3
pub fn splitmix64(state: &mut u64) -> u64;          // += 0x9E3779B97F4A7C15 ; standard SplitMix64 mix
pub fn draw_index(seed: u64, key: &str, count: u32) -> u32 {
    let mut s = seed ^ fnv1a64(key.as_bytes());
    let n = count as u64;
    let zone = (u64::MAX / n) * n;                    // rejection: no modulo bias
    loop { let x = splitmix64(&mut s); if x < zone { return (x % n) as u32; } }
}
```
  Algorithme écrit dans le dépôt (pas `rand`) pour qu'aucune mise à jour de crate ne change les tirages.
- `roll(key, count)` tire la clé cachée `"_" + key` (SEQ:643-644) ; `roll_shuffle(key, items)` = Fisher-Yates
  `for i = n-1 .. 1 : j = roll(key + "_" + i, i + 1)` (SEQ:648-653). Mêmes noms de clés que Godot : un `--choice=_k=v`
  de l'oracle s'applique tel quel.
- Le RNG visuel (phases d'animation, NPC:170) n'existe pas dans `sim-core` : le client a le sien.
- « Rejouer la même résolution » : garder la graine, ou verrouiller les jetons (`Fixed`). « Dé » = nouvelle graine à
  chaque essai, tirée par la session (cf. `04`), écrite dans l'en-tête du journal.
- Choix dépendant du joueur (`p2_lc_player`, `p3_wh_player`, `p4_*_player`, SPEC §5.6) : le script lit
  `RunConfig::focus` (le siège « toi »), fixé par la session (§21).

### 13.3 Parité oracle
Les tirages Godot (`--seed=1`, RNG global) ne sont pas reproductibles : le comparateur lit les valeurs `rolled` de
l'en-tête oracle et les fixe toutes (`05-cli.md`). Les tirages **cachés** (`roll`) ne sont pas écrits dans l'en-tête
oracle (REC:320-323 ne lit que `_rolled`, alimenté par `choice`, SEQ:636-639) : bloquant pour la parité de P2-P4
(`p2_lc_numbers_*`, `p2_nisi_letters_*`…) tant que l'enregistreur Godot ne les journalise pas (§21, blocages).

### 13.4 Configuration d'un run

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunConfig {
    pub mode: RunMode,
    pub strat: String,                               // "lpdu"
    pub seed: u64,
    pub choices: BTreeMap<String, ChoiceSetting>,
    pub pilots: [Pilot; 8],
    pub focus: Slot,                                 // "your" slot for player-dependent choices
    pub party_order: [Slot; 8],                      // party-list order read by party_order() (P1:679) ; default =
                                                     // seat order (saved_variables.gd:42) ; fixed at RunStarted
    pub rule_overrides: BTreeMap<String, bool>,      // FailRule::enabled toggles
    pub debug_tags: BTreeSet<String>,                // replaces --debug-p1 etc. (SPEC §9.2)
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum RunMode {
    Mechanic { phase: String, mechanic: String },   // --phase=N --mech=M
    Phase { phase: String, start: String },         // --phase=N [--start=K]
    FullPull,                                       // --full-pull
}
```

---

## 14. Bots : primitives et comportements génériques

Tout ce bloc est du Rust générique, commun à toutes les strats (PLAN « Comportement générique des bots → sim-core »).

### 14.1 État de navigation

```rust
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BotNav {
    pub target: Option<Vec2>,       // current walk target (waypoint or final), PCH:44
    pub at_target: bool,            // PCH:45
    pub final_dest: Option<Vec2>,   // set when detouring (SEQ:473-486 `_final_dest`)
    pub via: Option<Via>,           // move_via route (SEQ:447-470)
    pub detour_extra: f64,          // y, SEQ:505-507
    pub ghost: Option<Vec2>,        // last destination ordered for a HUMAN slot (strat ghost, PLAN "Fantôme")
    pub held: Option<Vec2>,         // destination parked by hold_moves (generic P4:714-719)
    pub hold: bool,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Via { pub cur: Vec2, pub rest: Vec<Vec2> }

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BotGlobals {
    pub separation: f64,                          // y ; 0 = off (SEQ:203-243)
    pub allow_contact: Vec<(Slot, Slot, u64)>,    // pair, until phase_tick (SEQ:209-211)
    pub may_overlap_hook: bool,                   // script defines may_overlap(a, b) (P2:787-792)
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvoidZone { pub key: String, pub center: Vec2, pub r: f64, pub soft: bool, pub owner: Owner }
```

### 14.2 Primitives

| Rust (`impl World`) | Source | Sémantique |
|---|---|---|
| `move_to(slot, pos)` | SEQ:473-486 | annule `via` ; siège `Human` : ne bouge pas, `ghost = pos` ; `hold` : `held = pos` ; sinon `final_dest = pos`, `w = detour(pos_of(slot), pos, detour_extra)` ; `None` → cible = `pos`, `final_dest` effacé ; sinon cible = `w`. `at_target = false`. |
| `move_all(map)` | SEQ:611-615 | `move_to` dans l'ordre des sièges (pas l'ordre de la map). |
| `teleport_all(map)` | SEQ:616-619 | écrit `pos` (garde `y`), **y compris** pour un humain ; ne touche ni `target` ni `at_target`. |
| `move_via(slot, points)` | SEQ:447-470 | `move_to(points[0])` puis `via = { cur: points[0], rest }`. |
| `bot_sprint(slots)` | SEQ:424-438 | bots non déjà en sprint : vitesse × 1,25 pendant 10 s (minuterie). |
| `add_avoid_zone(key, center, r, soft)` / `remove_avoid_zone(key)` | SEQ:491-502 | ordre d'insertion conservé ; une clé existante est remplacée **à sa place**. |
| `set_detour_extra(slot, y)` | SEQ:505-507 | |
| `set_separation(y)`, `allow_contact(a, b, secs)` | SEQ:203-243 | |
| `knockback(slot, dist, from, time = 0.5)` | PCH:98-110 | ignoré si kb-résistant ; `sliding`, interpolation cubique (sortie) vers `pos + normalize(pos - from) * dist`, `y → 0` ; la cible de marche n'est **pas** annulée. |
| `set_kb_resist(slot, secs)` | P1:417-419 | `kb_resist_until`. |
| `hold_moves(slot, bool)` | P4:714-719 | `true` : les `move_to` suivants sont mis de côté ; `false` : rejoue le dernier. |
| `freeze(slot, bool)` | P3:790-801 | bloque déplacement humain et bot. |
| `stop_all_bots()` | SEQ:152-157 | efface `final_dest`, `via`, cible = position. |
| `slide_to(slot, dest, secs, on_done: Option<ScriptCall>)` | P4:776-797 | marche forcée (Final Word) : efface `final_dest`, `via` ; `sliding = true` ; interpolation **linéaire** de `pos` vers `dest` en `secs` (le script passe `max(dist / MARCH_SPEED_Y, 0.05)`, P4:782), `y` inchangé ; **ignore** la résistance aux reculs ; humains et bots ; `hold_moves(slot, true)` pendant la marche (les `move_to` reçus sont mis de côté, P4:714-719). À la fin (étape 1) : `sliding = false`, `at_target = true`, `vel = 0`, puis `on_done` (le script tue si hors arène, P4:792-793), puis `hold_moves(slot, false)` (rejoue le dernier `move_to` gardé, P4:794-797). Le choix de l'animation de marche (P4:783, P4:789) est de l'affichage : le client anime un personnage qui glisse avec `slide_walk = true`. |
| `set_facing(slot, deg)` / `face_toward(slot, point)` | P3:771, P3:1618, PCH:241-246 | oriente un **bot** une fois (le prochain pas de marche reprend l'orientation de marche, §14.3) ; sans effet sur un siège `Human` (PCH:242-243 ignore les joueurs humains). |
| `set_speed_factor(slot, key, f)` / `clear_speed_factor(slot, key)` | tea_p3_slow_zones.gd:78-83 | facteur multiplicatif nommé (humain et bot), cumulable avec le sprint ; une clé existante est remplacée. |

### 14.3 Marche d'un bot (étape 2), formules Godot converties

Pour chaque siège `Bot` (PCH:167-203) :
```
if !on_floor:            vy -= 25/2.3 * DT ; y += vy * DT ; if y <= FLOOR_Y { y = FLOOR_Y ; vy = 0 ; on_floor = true }
elif !at_target && !sliding && !frozen:
    d3 = (target.x - x, FLOOR_TARGET_Y - y, target.z - z) ; dir = d3 / |d3|      # direction 3D (PCH:189)
    pos += (dir.x, dir.z) * speed * DT                                            # PCH:190-191, 203
    face = face + 0.05 * angle_diff_deg(face, bearing_of(dir.xz))                 # basis slerp 0.05 (PCH:194)
    if (x-tx)² + (y-0)² + (z-tz)² < 0.1 / 2.3²:                                  # 3D, PCH:178
        at_target = true ; face = bearing_of((100,100) - pos)                    # look_direction = ZERO (PCH:46,179,241-246)
```
- `speed = 14.3 / 2.3 = 6.2174 y/s` (PCH:10 ; journal `"speed":6.2174`) × 1,25 en sprint × facteurs nommés
  (`speed_factors`, §5.2). Le mouvement humain (§6) utilise la même vitesse effective (PMC a sa propre `move_speed`,
  multipliée par les mêmes facteurs, tea_p3_slow_zones.gd:82-83).
- Le pas d'orientation 0,05 vérifié (mesuré, ORA m3 `h1`, `f = 202` : 212,7995° → 219,3112°, soit 5 % d'un écart de
  130,25°) ; l'orientation à l'arrivée vers le centre vérifiée (`r1`, `f = 30` : 223,4089° depuis (104,95 ; 94,77)).
- Gravité 25 sim/s² (PCH:12) ; apparition à y = 1 sim (party_controller.gd:13-16, journal `y = 0.4318` au premier
  échantillon = 1/2,3 - 25/2,3/60², mesuré). `FLOOR_Y` et l'instant où `on_floor` devient vrai **ne sont pas
  établis** : le journal montre un repos à -0,0181 / -0,0163 y (pénétration de `move_and_slide`). Point de
  calibration explicite (§21) : on prend `FLOOR_Y = 0` et on mesure sur ORA m1 le premier tick de marche après
  l'apparition.

### 14.4 Traitements par tick (étape 5, ordre SEQ:166-174)

1. **Suivis** (SEQ:267-280) pour chaque PNJ avec `follow = { slot, dist }`, dans l'ordre des clés d'insertion :
   ```
   d = |target - here| ; if d > dist + 0.2/2.3 { step = min(d - dist, 6.0 * DT) ; here += normalize(target - here) * step }
   if !facing_locked { face = bearing_of(target - here) }
   ```
2. **Détours** (SEQ:598-608) : pour chaque siège avec `final_dest` et `at_target` : `w = detour(pos, final_dest)` ;
   `None` → marche finale ; sinon waypoint suivant.
3. **Routes** (SEQ:447-470) : siège sans `final_dest`, `at_target` ou à moins de 0,8 y de `via.cur` → point suivant.
4. **Séparation** (SEQ:203-243) si `separation > 0` : paires `(i < j)` dans l'ordre des sièges, hors contacts autorisés
   et hors `may_overlap(a, b)` du script ; `share_a = 0.5`, ou 0/1 si un seul des deux est arrivé ; un siège `Human`
   n'est jamais poussé.

`detour(from, to, extra)` est la transcription exacte de SEQ:511-545 (pseudo-code SPEC §3.12, zones dans l'ordre
d'insertion, `_waypoint_ok` SEQ:549-561, `_alternative_waypoint` SEQ:572-587 avec les candidats
`{30, 50, 70, 90, 120}°`, rayons `{max(r*1.1, |from-c|), r*1.1, r*1.3}`, rejet hors `19.5` y, pénalité `100` y,
premier minimum strict). Les constantes en unités sim (`1e-4` sim² SEQ:523) sont converties (§3). L'option
`--old-detour` n'est pas portée.

### 14.5 Interpolations (`Tween`, étape 1)

```rust
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Tween { pub seq: u64, pub subject: EntityRef, pub from: Option<Vec2>, pub to: Vec2,
                   pub to_y: Option<f64>, pub duration_s: f64, pub elapsed_ticks: u32, pub ease: Ease, pub owner: Owner,
                   pub kind: TweenKind, pub on_done: Option<ScriptCall> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TweenKind { NpcMove, Knockback, Slide }   // Slide = slide_to (§14.2)
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Ease { Linear, CubicOut }
```
- `npc_goto(key, pos)` : linéaire, durée `max(dist / 6.0, 0.05)` s (SEQ:677-681, `NPC_SPEED_Y = 6.0` SEQ:248) ; un nouvel
  appel ou une téléportation remplace l'interpolation en cours (NPC:515-525). `from` est capturé au premier pas.
- Knockback : `CubicOut`, 0,5 s par défaut (PCH:105-110).
- `slide_to` : `Linear` (P4:785-786, `tween_property` sans `set_trans` ; transition linéaire = défaut de `Tween` Godot, connaissance générale non vérifiée sur 4.7.2).

---

## 15. Démarrage, points de départ, fin

### 15.1 Démarrage d'une phase (ordre de SEQ:119-144)

1. Créer les joueurs (positions de spawn de `party.toml`, `y = 1/2.3`).
2. Script `setup()` (mécaniques puis strat) : tirages, PNJ initiaux. Événements à `t = 0`, `pt = 0`.
3. `PhaseStarted { phase }` à `t = 0`.
4. `phase_tick = start_tick` **avant** `skip_to` (SEQ:131-132).
5. Si le point de départ n'est pas le premier et que son mode est `StartReach::Script` : script
   `skip_to(start_key)` (mécaniques puis strat ; la **clé** du `[[start]]`, jamais son rang dans le fichier). Événements
   à `t = start`, `pt = pull_offset` (le `pull_time` n'est mis à jour qu'après, SEQ:135-136 ; mesuré ORA m3 :
   `npc_spawned … "t":63.0,"pt":0.0`).
6. `pull_time` recalculé ; les entrées de timeline antérieures au départ ne sont **pas** jouées (seek
   `update_only`, SEQ:142-144). Entrée exactement au départ : jouée (§21).

Mode `StartReach::Replay` (défaut des nouveaux packs, `03` §3.5) : on démarre au point 0 avec tous les sièges en
bots, on simule sans affichage jusqu'à `start_tick` (≈ 12 300 ticks pour une phase de 205 s), puis les sièges
reprennent leurs pilotes (`SetPilot`, §6). Aucun code à écrire, mais le résultat dépend des choix et de la strat
jusqu'au départ.

Le `skip_to` écrit à la main reste nécessaire pour la parité des journaux par mécanique de TEA (les journaux oracle
partent de positions téléportées par `skip_to` Godot) : les départs de TEA sont donc en mode `Script`. Le « départ
d'ici » pendant une session (frise) utilise instantané + rejeu (`04` §6), qui ne dépend pas de `skip_to`.

### 15.2 Fin de mécanique (SEQ:148-163) et de phase

- La fin est un marqueur placé à `end` (timeline.toml), exécuté **après** les entrées du même tick (équivaut au
  décalage Godot des entrées à `end - 0,01`, SEQ:297-299 : `ceil((end - 0.01) * 60) == end * 60` pour tout `end`
  multiple de 1/60).
- Au marqueur : `RunState::Ended`, `stop_all_bots()`, `EndSummary` (`end-clean` si `fail_count == 0`, sinon
  `end-over { count }`), ligne de fail correspondante (SEQ:159), `SeqFinished { game_phase, fail_count }`, puis la
  ligne `verdict` du journal. **Pas** d'avance d'horloge ni d'échantillon pour ce tick (mesuré : dernier `tick` à
  `f = 779`, `verdict` à `f = 780`, ORA m3).
- Phase entière : la fin est la dernière entrée + 0,5 s (SEQ:306-307) ; en enchaînement (`FullPull`), le cumul des
  fails continue (RUN:129-140) et la phase suivante démarre au point 0.

### 15.3 Ce qui s'arrête automatiquement (règle « cesser de dessiner »)

| Moment | Arrêté / retiré par le moteur | Godot (différence) |
|---|---|---|
| Fin de run (`Ended`, `ScriptError`) | horloge, timeline, **toutes** les minuteries, interpolations, marche des bots, suivis, détours, séparation, `on_tick`, aperçus d'appât ; télégraphes retirés | minuteries, aperçus, `_process` P4 continuaient (SPEC §1.6, §12.9) ; sans effet sur les journaux, qui s'arrêtent à `END` |
| Fin de phase (enchaînement) | tout objet `Owner { phase }` de la phase : PNJ (`NpcRemoved`, comme SEQ:316-322), télégraphes, aperçus, minuteries, interpolations, zones d'évitement, suivis, attaches (`TetherRemoved`) et marqueurs | Godot ne retirait attaches et marqueurs qu'en P4 (P4:603-606) |
| Pause de session | rien n'avance (le monde n'est simplement pas « tické ») | `get_tree().paused` |

Restent d'une phase à l'autre : statuts des joueurs (comme la party list Godot), morts, fails, choix résolus.

---

## 16. Déterminisme

Garantie : même `RunDefs` (même hash de logique) + même `RunConfig` + même liste `(tick, PlayerCommand)` ⇒ même suite
d'états et d'événements, bit pour bit, **sur la même plateforme et le même binaire**. Entre plateformes, égalité à la
tolérance du comparateur seulement (fonctions trigonométriques de la bibliothèque système). Suffisant : l'hôte fait
seul le calcul (pas de lockstep, PLAN « Session »), le rejeu et le retour arrière ont lieu sur l'hôte.

Règles (vérifiées en revue de code et par un test « deux runs, même hash ») :
1. Temps entier (`u64` ticks), jamais d'horloge murale (`std::time` interdit dans `sim-core`/`sim-script`).
2. Itération ordonnée seulement : `Vec`, `BTreeMap`, `BTreeSet`. `HashMap`/`HashSet` interdits dans ces deux crates
   (`clippy.toml` : `disallowed-types`).
3. Tri avec ordre total : `f64::total_cmp`, égalités départagées par `Slot` puis `NpcId`.
4. Tout hasard passe par `ChoiceState::draw` (§13) ; aucun `rand` dans `sim-core`.
5. Ordre des scripts : mécaniques puis strat pour un même crochet ; minuteries par `(fire_tick, seq)`.
6. Pas de parallélisme à l'intérieur d'un tick.
7. Une fonction native de script ne lit **que** `World` et `RunDefs` (jamais un réglage de session, d'affichage ou de
   spectateur) : tout réglage qui influence la sim est un champ de `RunConfig` (ex. `party_order`, §13.4). Vérifié par
   revue de code de `sim-script` (liste des natives, `02` §5) ; aucun accès à un état global n'existe dans ces crates.
8. Flottants : **`f64` partout**. Godot stocke les vecteurs en `f32` (Vector2/Vector3 en précision simple dans les
   builds officiels — non vérifié cette nuit, §21) et les scalaires GDScript en `f64`. On ne reproduit pas
   l'arrondi `f32` : l'écart attendu (ulp `f32` à 46 unités sim ≈ 4e-6 sim ≈ 2e-6 y par opération) reste sous
   l'arrondi du journal (1e-4, REC:295-299) sauf accumulation longue, couverte par la tolérance du comparateur
   (`05` §4). Rhai calcule en `f64` par défaut (pas de feature `f32_float`) : pas de conversion à la frontière.
   Risque : un test de seuil exactement à la limite (cône, cercle) peut basculer ; le comparateur signale chaque
   fail divergent avec la distance au seuil.

---

## 17. API publique de la crate

```rust
pub use types::{Slot, Pilot, Vec2, NpcId, EntityRef, Value, Text, TextArg, GameRef, GameSheet};
pub use world::{World, Player, Npc, Status, CastState, Telegraph, BaitPreview, ScriptCall, Tether, Headmarker,
                AvoidZone, Timer, Tween, TweenKind, Ease, FailRecord, ChoiceState, ResolvedChoice, BotNav, BotGlobals,
                Owner, Clock, RunState};
pub use defs::{RunDefs, PhaseDef, TimelineEntry, EntrySource, StartPoint, StartReach, MechanicDef, ChoiceDecl,
               ChoiceSetting, NpcDef, StatusDef, ArenaDef, DeathwallMode};
pub use config::{RunConfig, RunMode};
pub use event::{SimEvent, StampedEvent};
pub use command::{PlayerCommand, CommandKind, InputState};
pub use rules::{FailRule, VulnSpec, TargetRule, AimedHit};
pub mod geom;      // §10.3
pub mod rng;       // fnv1a64, splitmix64, draw_index
pub mod journal;   // §18
pub mod view;      // WorldView, client projection (04 §5)

pub const TICK_HZ: u32 = 60;
pub const DT: f64 = 1.0 / 60.0;

/// Implemented by sim-script. sim-core never sees Rhai.
pub trait Scripts {
    /// Calls `name` in the mechanics set then in the strat set (each only if defined). Error stops the run.
    fn call_hook(&mut self, world: &mut World, defs: &RunDefs, name: &str, args: &[Value]) -> Result<(), ScriptErrorInfo>;
    /// Calls one script function (timer callback, bait pick, may_overlap). `target` says which set.
    fn call_fn(&mut self, world: &mut World, defs: &RunDefs, target: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo>;
    fn defines(&self, target: ScriptTarget, name: &str) -> bool;
    /// Start of a tick: resets the per-tick operation budget (02 §6).
    fn begin_tick(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScriptTarget { Mechanics, Strat }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScriptErrorInfo { pub file: String, pub line: u32, pub col: u32, pub function: Option<String>, pub message: String }

impl Sim {
    /// Runs the start sequence (§15.1). Events of the start are in `world.pending_events` (frame 0).
    pub fn start(defs: std::sync::Arc<RunDefs>, config: RunConfig, scripts: &mut dyn Scripts) -> Result<Sim, SimError>;
    /// One tick (§2.5). Does nothing once `run_state != Running`.
    pub fn step(&mut self, commands: &[PlayerCommand], scripts: &mut dyn Scripts) -> StepReport;
    pub fn drain_events(&mut self) -> Vec<StampedEvent>;
    pub fn snapshot(&self) -> World;                 // clone, between ticks only
    /// Replaces the world. Nothing else holds run state: ScriptHost derives the active phase from
    /// world.clock.phase on every call (02 §12), so a restore across a phase boundary is complete.
    pub fn restore(&mut self, world: World);
    pub fn phase_time(&self) -> f64;
    pub fn view(&self) -> view::WorldView;
}

pub struct StepReport { pub frame: u64, pub phase_tick: u64, pub ended: bool, pub script_error: Option<ScriptErrorInfo> }

#[derive(Debug, thiserror::Error)]
pub enum SimError {
    #[error("unknown phase/mechanic/start: {0}")] UnknownSelection(String),
    #[error("choice {key}: declared with {declared} options, drawn with {asked}")] ChoiceCount { key: String, declared: u32, asked: u32 },
    #[error("script error: {0:?}")] Script(ScriptErrorInfo),
}
```

Le monde expose aussi les primitives des §8-§14 en `pub fn` sur `World` : c'est la surface qu'appelle `sim-script`.

Les types `Text`, `TextArg`, `GameRef`, `GameSheet` (clés de texte et arguments, jamais de texte affiché) sont
définis dans `sim-core::types` ; leur définition exacte et leur rendu sont dans `06-i18n.md` §2.

---

## 18. Journal

- Module `journal` : écrit le format oracle **schéma 1** tel que produit par REC (en-tête, `event`, `tick`,
  `verdict`), pour pouvoir comparer ligne à ligne.
- Le rendu des textes (`fail`, `end_summary`, `name`, `text_en/text_fr`) passe par un trait :

```rust
pub trait TextRenderer { fn render(&self, lang: &str, text: &Text) -> String; }
pub struct JournalWriter<W: std::io::Write> { /* … */ }
impl<W: std::io::Write> JournalWriter<W> {
    pub fn new(out: W, header: journal::Header) -> Self;
    pub fn events(&mut self, events: &[StampedEvent], world: &World, text: &dyn TextRenderer) -> std::io::Result<()>;
    pub fn tick(&mut self, world: &World, text: &dyn TextRenderer) -> std::io::Result<()>;  // after step 7
    pub fn verdict(&mut self, world: &World) -> std::io::Result<()>;
}
```
- Arrondis identiques à REC : `snappedf(v, 0.0001)`, `-0.0` écrit `0.0` (REC:295-299) ; positions en yalms XIV ;
  `face` des joueurs `null` si pas d'orientation ; statuts des joueurs `{sid, name, stacks, rem, tick_left}`
  (REC:255-270), des PNJ `{sid, dur, since, param}` (REC:246-249) ; ordre des entités : sièges puis PNJ vivants par
  ordre d'apparition (REC:223-250).
- Le comparateur (`05` §4) vit dans `cli`.
- `JournalWriter` lit un `World` : il tourne là où vit la sim (hôte, `cli`). Un client n'a qu'une `WorldView` ; le
  flux au schéma oracle dont une extension optionnelle de développement a besoin est reconstruit côté client par un
  adaptateur séparé, qui utilise les champs de statut de la vue (`applied_tick`, `duration`, `04` §5.1).

---

## 19. Observateurs (interface, réseau, extension optionnelle)

`sim-core` n'a aucune notion de client, d'interface ou d'extension. Tout consommateur lit : `drain_events()` +
`view()` après chaque tick. La session (`04`) diffuse ces deux flux ; une extension optionnelle (feature de
compilation) les reçoit **côté client** comme l'interface, ce qui garantit structurellement que les bots (calculés sur
l'hôte dans `sim-core`) ne la voient jamais. Aucun nom, aucune chaîne, aucune option liée à une extension n'existe
dans `sim-core`.

---

## 20. Parité : comportements Godot reproduits volontairement

| Comportement Godot | Source | Décision |
|---|---|---|
| `pull_offset` de P4 = 0 | SPEC §12.1 | reproduit (donnée du pack, commentée) |
| expiration sans `status_removed` | SPEC §12.7 | reproduit + `StatusExpired` ignoré par le comparateur |
| mur de mort listé non compté | SPEC §12.4 | `DeathwallMode::ListedNotCounted`, déclenchement sur front §11.2 |
| P3 : sortie d'arène comptée non listée | P3:683-688, SPEC §8.3 | `count_death` + événement `SilentFail` (ignoré par le comparateur, imprimé par `cli`) |
| morts toujours actifs | SPEC §12.12 | reproduit |
| clé PNJ réutilisée sans retrait | SEQ:353-361 | reproduit + avertissement |
| P1 retire ses attaches sans `tether_removed` | SPEC §12.5 | **non** reproduit : le moteur émet toujours l'événement ; le comparateur porte une exception déclarée pour P1 (`05` §4.4). À valider par l'utilisateur. |
| `choice_or` lit le menu en mode test | SPEC §12.2 | non reproduit : `default = Fixed(v)` déterministe |
| minuteries actives après `END` | SPEC §12.9 | non reproduit (§15.3), sans effet sur les journaux |

---

## 21. Choix faits sans preuve (à vérifier)

1. Étape 6 (statuts) placée entre les étapes 5 et 7 : ordre relatif non mesuré.
2. `FLOOR_Y = 0` et instant d'atterrissage : à calibrer sur ORA m1 (premier tick de marche après l'apparition).
3. Entrée de timeline exactement au temps de départ : jouée (aucun cas en P1 ; à vérifier sur P2-P4).
4. Ordre d'application des champs de `FailRule` dans `resolve` (FailRules.cs n'en fixe pas).
5. Godot stocke les vecteurs en `f32` : connaissance générale de Godot 4, non vérifiée sur le binaire 4.7.2 utilisé.
6. Taille et coût d'un instantané : estimés, pas mesurés.
7. Siège « toi » (`focus`) pour les choix dépendant du joueur en multijoueur : le siège de l'hôte par défaut.
8. Tolérances de comparaison : fixées dans `05`, à resserrer après la première mesure de parité.
9. Ordre minuterie / entrée de timeline dues au même tick : minuteries d'abord (§2.5), non mesuré.
10. Mur de mort : délai d'un tick et rayon de corps (§11.2) lus dans les sources, pas mesurés (aucun cas oracle).
11. Nom de nœud du siège humain pour le texte du mur de mort (`"Player"`, §11.2) : lu dans `player.tscn`, pas mesuré.
