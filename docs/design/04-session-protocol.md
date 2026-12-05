# 04 — Session hôte-autoritaire et protocole

Statut : contrat d'implémentation. Crate `crates/session`, paquet `xivsim-session`. Dépend de `xivsim-sim-core`,
`xivsim-sim-script`, `xivsim-pack`, `serde`, `postcard`. Pas de Bevy. Compile en WASM. Phase 1 : transport en
mémoire seulement ; les transports réseau arrivent en phase 7 derrière le même trait.

Sources : `PLAN` §« Session et multijoueur », §« Vérification / Session » ; `01`, `02`, `03`.

---

## 1. Principes

- **L'hôte fait foi** : lui seul possède `Sim` + `ScriptHost`. Les clients envoient des intentions
  (`PlayerCommand` sans siège) et reçoivent état + événements ; ils n'exécutent ni sim ni script, seulement une
  interpolation d'affichage (PLAN). Pas de lockstep, donc pas de dépendance au déterminisme flottant entre machines.
- **Solo = session locale** : l'application crée un `Host` et un `Client` reliés par `MemoryTransport::pair()`. Même
  code, même protocole, mêmes messages (sérialisés aussi en mémoire, pour que le chemin solo teste le chemin réseau).
  Le solo ne demande pas de pseudo. **Paramètres du chemin local** (même code, réglages différents, §5.2) : envoi à
  chaque tick et aucun délai d'interpolation, pour que le personnage réponde au clavier sans les ~100 ms du réseau.
- **Piloté par sondage** : `Host::poll(now)` et `Client::poll(now)` font tout le travail ; aucun fil interne. Marche
  dans un onglet WASM (un seul fil) comme dans l'exe (l'exe peut faire tourner l'hôte sur son propre fil).

---

## 2. Transport

```rust
pub type PeerId = u32;            // 0 = host

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel { Reliable, Unreliable }   // Unreliable may drop / reorder; never used in phase 1

pub enum TransportEvent {
    Connected(PeerId),
    Disconnected(PeerId),
    Message { from: PeerId, channel: Channel, bytes: Vec<u8> },
}

pub trait Transport {
    fn local_id(&self) -> PeerId;
    fn send(&mut self, to: PeerId, channel: Channel, bytes: Vec<u8>) -> Result<(), TransportError>;
    fn broadcast(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), TransportError>;   // host side
    fn poll(&mut self, out: &mut Vec<TransportEvent>);
    fn close(&mut self, peer: PeerId);
}

pub struct MemoryTransport { /* two VecDeque, Rc<RefCell<…>> shared by the pair */ }
impl MemoryTransport { pub fn pair() -> (MemoryTransport /* host */, MemoryTransport /* client */); }

/// Which kind of peers a transport carries. `Local` = the host application's own UI (and solo): its client has the
/// host rights. `Remote` = everybody else (WebRTC, TCP/WebSocket, simulated hub clients).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportRole { Local, Remote }
```

Un hôte porte **plusieurs** transports (`Host::add_transport`, §8) : la paire mémoire de sa propre interface plus un
ou plusieurs transports distants. La session donne à chaque pair un `ClientId` unique, indépendant des `PeerId` de
chaque transport (table `(indice du transport, PeerId) → ClientId`). Le droit `is_host` vient du rôle du transport
(`Local`), **jamais** de l'ordre d'arrivée. Hôte sans interface (`cli host`, serveur) : pas de transport `Local` ;
les `HostCtl` ne sont acceptés que d'un client qui présente le jeton d'administration de la configuration
(`HostConfig::admin_token`, dans `Hello`).

| Transport | Phase | Notes |
|---|---|---|
| `MemoryTransport` | 1 | solo, tests ; `pair()` et `hub(n)` (hôte + n clients simulés, pour le test « hôte + 7 clients », PLAN) ; injection de latence et de pertes pour les tests de la phase 7 |
| WebRTC pair-à-pair (crate `matchbox_socket`, 0.15.0 au 01/12 sur crates.io) | 7 | sans ouverture de port ; compatibilité avec Bevy 0.20 à vérifier (PLAN) ; canaux fiable + non fiable |
| IP directe / réseau local (TCP natif, WebSocket côté navigateur) | 7 | |
| Invitation par code échangé à la main | 7 | l'offre et la réponse WebRTC (SDP) encodées en texte copiable ; aucun serveur |

Adresse du serveur de mise en relation configurable (PLAN) ; aucune dépendance au serveur pour le solo, le LAN et le
code d'invitation.

---

## 3. Connexion, pseudo, version de pack

### 3.1 Pseudo
- Obligatoire pour héberger ou rejoindre une session réseau ; mémorisé localement par l'application (pas par la
  session).
- Validation (côté client avant envoi, refaite côté hôte) : espaces de début et de fin retirés ; 2 à 20 caractères
  Unicode (valeurs scalaires) ; lettres, chiffres, espace, `-`, `_`, `.` ; pas uniquement des espaces. Valeurs
  choisies sans source (PLAN dit seulement « longueur et caractères validés », §10).
- Doublon dans la session : suffixe automatique ` (2)`, ` (3)`… (PLAN), appliqué par l'hôte et renvoyé dans
  `Welcome`.

### 3.2 Contrôle de version
Le client envoie, pour chaque pack qu'il a : `PackVersion { id, version, logic_hash }` (`03` §6). Au lancement d'un
combat, l'hôte exige que chaque client **assis** ait le même `logic_hash` pour ce pack (et pour `common`). Sinon :
- phase 1-7 : le client reste spectateur de ce combat et reçoit `PackMismatch` (il voit les positions, mais la frise
  et les textes du pack peuvent manquer) ;
- plus tard (option) : envoi des fichiers **logiques** par l'hôte (`PackLogicOffer`, morceaux de 16 Kio), jamais de
  `game/` ni de `players/` (PLAN). Hors phase 1.
- `PROTOCOL_VERSION: u16 = 1` : différent → `Reject(ProtocolMismatch)`.

---

## 4. Messages

Encodage : `postcard` (serde, binaire compact, `no_std`-compatible) ; une trame = un message. Tous les messages
passent par `Channel::Reliable` en phase 1.

### 4.1 Client → hôte

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ClientMsg {
    Hello { protocol: u16, app_version: String, nickname: String, packs: Vec<PackVersion>, rejoin_token: Option<u64>,
            admin_token: Option<String> },
    /// Free seating: ask for a seat (None = stand up / spectate).
    TakeSeat { slot: Option<Slot> },
    /// Inputs for the seat the host gave this client. `seq` increases by 1 per message.
    Input { seq: u32, cmds: Vec<CommandKind> },
    /// Host-only messages are rejected (`Error(NotHost)`) when sent by a non-host client.
    HostCtl(HostCtl),
    Ack { last_tick: u64 },
    Ping { nonce: u32 },
    Bye,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum HostCtl {
    SetSeatPolicy(SeatPolicy),
    AssignSeat { client: ClientId, slot: Option<Slot> },
    FillBots,                                 // every empty seat -> Bot
    Kick { client: ClientId },
    StartRun(RunRequest),                     // fight / mechanic / start point / strat / choice tokens
    StopRun,                                  // back to the lobby
    Pause, Resume,
    SetSpeed { num: u16, den: u16 },          // 1/4 .. 4/1
    SeekTo { tick: u64 },                     // rewind or fast-forward (§6)
    SetChoice { key: String, setting: ChoiceSetting },   // token for the NEXT attempt
    SetPartyOrder([Slot; 8]),                 // party-list order of the NEXT attempt (RunConfig::party_order, 01 §13.4)
    /// Restart the current run (same tokens), optionally new seed. keep_log = true: the command log is kept and
    /// replayed (hot reload, "replay up to here", §6) ; false: a fresh attempt (user retry).
    Retry { new_seed: bool, keep_log: bool },
}
```
Dans l'application de l'hôte, l'interface de l'hôte est un client comme un autre, arrivé par le transport `Local`
(§2), qui a le droit `is_host`.

**Validation à la réception** (l'hôte ne fait pas confiance au client ; `01` §6 assainit aussi) : valeurs non finies
refusées (message ignoré, compteur d'abus) ; `Move.dir` ramené à `|dir| <= 1` ; caps pris modulo 360 ; au plus 16
commandes par `Input` et 120 commandes par seconde et par client (au-delà : ignorées) ; `seq` strictement croissant
(un `Input` en double ou en retard est ignoré). Valeurs 16 et 120 choisies sans mesure (§10).

**Vie du client** : sans `Input` ni `Ping` pendant 2 s, l'hôte remet le `Move` du siège à zéro (commande journalisée
`Move { dir: 0 }`) ; après 10 s, il traite le client comme déconnecté (siège → bot, §7). Le client envoie
`Move { dir: 0 }` quand sa fenêtre perd le focus ou que l'onglet devient caché. Délais choisis sans mesure (§10).

### 4.2 Hôte → client

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum HostMsg {
    Welcome { client: ClientId, nickname: String, rejoin_token: u64, host_app_version: String,
              packs: Vec<PackVersion>, lobby: LobbyState },
    Reject(RejectReason),
    Lobby(LobbyState),
    PackMismatch { pack: String, host: PackVersion, yours: Option<PackVersion> },
    /// New run (start, retry, mechanic switch, hot reload). Clients reset their view.
    RunStarted { run_id: u32, config: RunConfig, pack: PackVersion, state: WorldView },
    /// One batch per send period (§5): events of every simulated tick since the last batch + the state delta.
    Frame { run_id: u32, seek_epoch: u32, tick: u64, events: Vec<StampedEvent>, delta: ViewDelta },
    /// Full state after a seek (rewind / fast-forward), a resync request, or a late join.
    FullState { run_id: u32, seek_epoch: u32, tick: u64, state: WorldView },
    Time(TimeState),
    Kicked,
    Pong { nonce: u32 },
    Error(ProtocolError),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum RejectReason { ProtocolMismatch { host: u16 }, NicknameMissing, NicknameInvalid, SessionFull, Kicked, LobbyLocked }

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct TimeState { pub paused: bool, pub speed_num: u16, pub speed_den: u16, pub tick: u64, pub seeking: bool,
                       pub seek_epoch: u32, pub branch_end: Option<u64> /* last tick of the kept future branch, §6 */ }
```
`seek_epoch` augmente à chaque restauration (retour arrière, avance rapide, `Retry`). Un client qui voit un nouvel
epoch vide son tampon d'interpolation et sa file d'événements non lus, puis repart du `FullState` ; un `Frame` d'un
ancien epoch est jeté. Les données de débriefing (liste des fails, résumé) viennent de l'hôte (`FullState`), jamais
d'un cumul côté client.

Les événements transportent des **clés de texte et des ids** (`Text`, `GameRef`), jamais de texte rendu : chaque
client affiche dans sa langue (PLAN « Langues / Multijoueur »).

### 4.3 Lobby

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LobbyState {
    pub phase: SessionPhase,
    pub seat_policy: SeatPolicy,
    pub seats: [Seat; 8],                    // Slot order
    pub clients: Vec<ClientInfo>,            // id, nickname, is_host, seat, ping_ms, pack_ok
    pub run: Option<RunRequest>,             // selected fight / mechanic / strat / tokens
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SessionPhase { Lobby, Running, Paused, Seeking }
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SeatPolicy { Free, HostAssigns }
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Seat { Empty, Bot, Human(ClientId) }
```

---

## 5. Diffusion de l'état

### 5.1 Vue client
`WorldView` (`sim_core::view`) = projection du `World` utile à l'affichage : joueurs (position, hauteur, cap, vivant,
statuts, cast), PNJ (idem + visible, ciblable, étiquette), télégraphes, aperçus d'appât, attaches, marqueurs, zones
d'évitement (calque de débogage), destinations fantômes de la strat (`BotNav::ghost` et destinations des bots),
liste des fails, choix résolus (jetons), horloge. **Pas** l'état des scripts, ni les minuteries. Chaque statut porte
`sid`, `name`, `variant`, `stacks`, `duration`, `applied_tick`, `param` (de quoi recalculer `rem` / `tick_left` du
journal, `01` §8.3, pour l'adaptateur de la couche de développement, `07` §5.3) ; chaque joueur porte aussi sa
vitesse effective et `sliding`.

### 5.2 Deltas
- Période d'envoi : `HostConfig::send_every_ticks` par client : **2 ticks (30 Hz)** pour un client distant, **1 tick**
  pour le client local (transport `Local`, solo). Les événements de chaque tick simulé sont tous envoyés (aucun n'est
  perdu, canal fiable). Choix de 30 Hz sans mesure (§10).
- `ViewDelta` : pour chaque entité dont la position, la hauteur ou le cap a changé depuis le dernier envoi accusé
  (`Ack`) : `id` (1 octet de varint), `x`, `z` relatifs au centre en 1/512 y (`i16`, ± 64 y), `y` en 1/512 y (`i16`),
  cap en 1/65536 de tour (`u16`), drapeaux (1 octet).
- **Listes d'état complètes, versionnées** : statuts (par entité), casts, télégraphes, aperçus d'appât, attaches,
  marqueurs, étiquettes, fails. Chaque liste a un numéro de version ; quand elle change pendant la période, elle est
  renvoyée **en entier** dans le `Frame` (elles sont petites). Le client ne **déduit** jamais ces listes des
  événements : plusieurs retraits n'ont pas d'événement côté Godot (remplacement de vulnérabilité, `01` §8.1 ;
  expiration, §8.3 ; fin de cast, §9 ; fin de vie d'un télégraphe, §10.1). Les événements servent au HUD, aux
  sons et au débriefing, pas à reconstruire l'état.
- Quantification de transport (1/512 y ≈ 0,002 y) : sans effet sur la sim (l'hôte garde ses `f64`), seulement sur
  l'affichage des clients distants.
- Interpolation client : délai réglable par client (`ClientConfig::interp_delay_s`). Client distant : 100 ms
  (3 envois) au départ, puis ajusté au RTT mesuré par `Ping`/`Pong` (au moins 1,5 période d'envoi). Client local :
  **0** (on dessine le dernier état reçu, sans attente). Interpolation linéaire des positions et du cap (plus court
  chemin angulaire).
- Test : latence touche → image en solo (mesurée en ticks entre l'`Input` et le premier `Frame` qui montre le
  déplacement) ≤ 2 ticks.

### 5.3 Estimation de bande passante (8 joueurs)
- Entités : 8 joueurs + ≤ 15 PNJ visibles (P3 en a le plus, INV §3) ≈ 23 entités × 9 octets ≈ 210 o par `Frame`,
  plus ~20 o d'en-tête et d'événements moyens → **≈ 230 o par envoi**.
- 30 envois/s → ≈ 7 Kio/s par client ; hôte avec 7 clients distants → ≈ 48 Kio/s ≈ 0,4 Mbit/s en sortie.
- Surcoût WebRTC (DTLS/SCTP/UDP/IP, de l'ordre de 50-80 o par paquet) : ≈ 2 Kio/s de plus par client.
- Montée client → hôte : quelques `Input` par seconde (changement de direction, orientation), ≈ 20 o chacun : < 2 Kio/s.
- `FullState` (rejoindre, retour arrière) : ≈ 23 × 40 o + télégraphes + fails ≈ 2 à 5 Kio, ponctuel.
- Ces chiffres sont des estimations de taille de message, pas des mesures ; le test de la phase 7 les mesure.

---

## 6. Contrôle du temps (hôte seulement)

Règle de base : **le monde ne change que dans `Sim::step`**, et tout ce qui entre dans `step` est dans le journal des
commandes. Aucune autre écriture dans `World` (ni l'entrée d'un siège en pause, ni un pilote changé par une avance
rapide).

- **Horloge** : accumulateur `réel × vitesse` → ticks ; au plus 8 ticks par `poll` en lecture normale (évite la
  spirale si la machine rame). Pause = on ne tick plus. Les `Input` reçus en pause sont **gardés en tampon** et
  journalisés au tick de reprise (appliqués à l'étape 0 du premier tick après `Resume`, `01` §2.5) ; seul le dernier
  `Move`/`Face` de chaque siège est gardé, les actions ponctuelles (`Jump`, `Sprint`…) reçues en pause sont jetées.
- **Journal des commandes** : l'hôte garde `Vec<(tick, PlayerCommand)>` du run (siège tamponné par l'hôte d'après la
  connexion : un client ne peut pas piloter un autre siège), plus **tous** les `SetPilot` émis par la session (sièges,
  avance rapide, restauration).
- **Sièges : le lobby fait foi.** `Seat` (lobby) dit qui pilote ; `Player::pilot` (monde) en est la copie journalisée.
  Après **toute** restauration (retour arrière, avance, rechargement), l'hôte compare les 8 pilotes du monde restauré
  au lobby courant et, pour chaque écart, journalise `SetPilot` au tick de reprise, comme premières commandes de la
  nouvelle branche. Les anciens `SetPilot` du journal ne sont rejoués que jusqu'à la cible. Test : un client
  s'assoit à `t = 5000`, retour arrière à 3000 : le siège est toujours piloté par lui (pas ignoré comme un `Bot`,
  `01` §6).
- **Instantanés** : `world.clone()` tous les 60 ticks (1 s), anneau de 30 minutes de jeu au plus (≈ 1 800 instantanés ;
  taille à mesurer, `01` §21). L'instantané **0** (début du run, après `setup`/`skip_to`) est épinglé : jamais évincé
  par l'anneau. Chaque instantané porte le hash de logique ; quand il change (rechargement à chaud), tous les
  instantanés sauf le 0 sont jetés (leur `World::script` a la forme de l'ancien code, `02` §8), et le 0 est recalculé
  par un nouveau démarrage.
- **Retour arrière** vers `T` : restaurer le dernier instantané `≤ T`, rejouer les ticks jusqu'à `T` avec le journal
  des commandes, réconcilier les pilotes (ci-dessus), incrémenter `seek_epoch`, envoyer `FullState`. Le
  déterminisme garanti sur l'hôte (`01` §16) rend le rejeu exact.
- **Branche future gardée (troncature paresseuse)** : le journal et les instantanés au-delà de `T` ne sont **pas**
  effacés au retour arrière ; ils restent comme branche future (`TimeState::branch_end`) tant que rien ne diverge. Une
  avance rapide vers `T' <= branch_end` rejoue exactement cette branche (entrées humaines comprises). La branche est
  coupée à `T` seulement quand une divergence est créée à la tête : une commande humaine reçue en lecture, un
  changement de pilote, un changement de choix, un rechargement. Faire glisser le curseur en arrière pour regarder,
  puis en avant, ne perd donc rien.
- **Avance rapide** vers `T` au-delà de la branche gardée : simuler sans limite de 8 ticks, par tranches de 600 ticks
  par `poll` (`SessionPhase::Seeking`, l'interface affiche une progression), puis `FullState`. **Par défaut, tous les
  sièges humains sont pilotés par les bots pendant l'avance** : `SetPilot(Bot)` journalisé au tick de départ de
  l'avance, `SetPilot(Human)` journalisé au tick d'arrivée (les humains immobiles mourraient dans chaque mécanique
  sautée, et morts, fails et statuts suivent dans la suite du run, `01` §15.3). Option de l'hôte « garder les
  humains immobiles pendant l'avance » : `Move { dir: 0 }` journalisé au départ.
- **Vitesse** : 1/4 à 4.
- **Réessayer** : nouveau `RunStarted` avec les mêmes jetons ; `new_seed` tire une nouvelle graine (affichée).
  `keep_log = false` (essai utilisateur) : journal vidé, instantanés vidés. `keep_log = true` : journal gardé,
  rejeu depuis l'instantané 0.
- **Rechargement à chaud** (`02` §8) : nouveau `RunStarted` ; politique « rejouer jusqu'ici » =
  `Retry { new_seed: false, keep_log: true }` puis `SeekTo` (rejeu depuis l'instantané 0 recalculé, avec le journal
  gardé).

---

## 7. Machine à états du lobby et des sièges

```
            Hello valide                StartRun (packs OK)
 (aucun) ─────────────► Lobby ─────────────────────────────► Running ◄──── Resume ──── Paused
                         ▲   ▲                                │  │  ▲                    ▲
                         │   └──────── StopRun / fin ─────────┘  │  └── SeekTo terminé ──┤
                         │                                       │                       │
                         └───────────── StopRun ─────────── Pause ───────────────────────┘
                                                            SeekTo ──► Seeking
```

- **Arrivée** : `Hello` → contrôles (§3) → `Welcome` → client spectateur. Accepté en `Lobby`, `Running`, `Paused`
  (rejoindre en cours de session : `RunStarted` + `FullState` immédiats).
- **Sièges** :
  - `Free` : `TakeSeat(Some(slot))` accepté si le siège est `Empty` ou `Bot` ; refusé si `Human`.
  - `HostAssigns` : seul `AssignSeat` (l'hôte glisse un pseudo sur un siège, PLAN « Salon multi ») change les sièges.
  - Un siège qui passe à `Human` pendant un run : la session insère `SetPilot(Human)` au prochain tick ; un siège qui
    se libère (départ, exclusion, déconnexion) : `SetPilot(Bot)`. Le bot repart vers la dernière destination que la
    strat a donnée à ce siège (`BotNav::ghost`, règle `SetPilot(Bot)` de `01` §6), pas seulement à la prochaine
    entrée de timeline. Test : exclure un humain pendant Protean 1 ; le bot atteint sa place LPDU.
  - `FillBots` : tous les `Empty` → `Bot`. Au démarrage d'un run, un `Empty` restant est traité comme `Bot` (un combat
    a toujours 8 personnages).
- **Exclusion** : `Kick` → `Kicked` puis fermeture ; le siège repasse en bot. Le client peut revenir sauf si l'hôte a
  verrouillé le lobby (`LobbyLocked`).
- **Déconnexion** : siège → bot immédiatement ; `rejoin_token` (dans `Welcome`) permet de récupérer son siège et son
  pseudo pendant la session.
- **Changer de combat / de mécanique** : `StartRun(RunRequest)` depuis `Lobby` ou pendant un run (le run en cours est
  abandonné, nouveau `RunStarted`). Les sièges sont conservés.

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RunRequest {
    pub pack: String,
    pub mode: RunMode,                                  // 01 §13.4
    pub strat: String,
    pub choices: BTreeMap<String, ChoiceSetting>,       // tokens
    pub seed: Option<u64>,                              // None = new seed drawn by the host (OS entropy), shown to all
    pub focus: Option<Slot>,                            // "your" slot; default = host's seat, else T1
    pub party_order: [Slot; 8],                         // -> RunConfig::party_order ; shown in the lobby ; default
                                                        // seat order (saved_variables.gd:42)
}
```

La graine d'un run est tirée par l'hôte hors de la sim (entropie du système), puis **affichée et enregistrée**
(en-tête de journal, jeton « graine ») : c'est la seule source de hasard, jamais cachée (PLAN « Hasard »).

---

## 8. API Rust de la crate

```rust
pub struct Host { /* transport, lobby, Option<RunCtx { sim, scripts, cmd_log, snapshots }>, packs */ }

pub struct HostConfig { pub app_version: String, pub nickname: Option<String>, pub max_clients: u8,
                         pub send_every_ticks_remote: u32 /* 2 */, pub send_every_ticks_local: u32 /* 1 */,
                         pub admin_token: Option<String> /* headless host only, §2 */ }

impl Host {
    pub fn new(config: HostConfig, packs: PackLibrary) -> Host;
    /// Adds a transport; peers are mapped to unique ClientIds. Several transports per host (§2).
    pub fn add_transport(&mut self, transport: Box<dyn Transport>, role: TransportRole) -> usize;
    /// Processes messages, advances time, sends frames. `now_s`: monotonic seconds from the caller.
    pub fn poll(&mut self, now_s: f64);
    pub fn lobby(&self) -> &LobbyState;
    /// Headless helpers (cli, tests): run as fast as possible until the run ends.
    pub fn run_to_end(&mut self) -> RunSummary;
    pub fn command_log(&self) -> &[(u64, PlayerCommand)];
}

pub struct Client { /* transport, latest view, interpolation buffer, event queue, seek_epoch */ }

pub struct ClientConfig { pub interp_delay_s: Option<f64> /* None = from RTT (remote) ; Some(0.0) = local */ }

impl Client {
    pub fn new(transport: Box<dyn Transport>, hello: ClientHello, config: ClientConfig) -> Client;
    pub fn poll(&mut self, now_s: f64);
    pub fn send_input(&mut self, cmds: Vec<CommandKind>);
    pub fn host_ctl(&mut self, ctl: HostCtl);
    pub fn view_at(&self, now_s: f64) -> InterpolatedView;     // what the app draws
    pub fn drain_events(&mut self) -> Vec<StampedEvent>;       // HUD, fail list, debrief, dev overlays
    pub fn seek_epoch(&self) -> u32;                           // changes on every restore (§4.2)
    pub fn lobby(&self) -> Option<&LobbyState>;
}

pub struct PackLibrary { /* id -> Pack (mounted), shared by Arc */ }

/// Solo: host + one local client over a MemoryTransport pair added with TransportRole::Local (no nickname,
/// send every tick, interpolation delay 0).
pub fn solo(packs: PackLibrary, app_version: &str) -> (Host, Client);
```

`Client::drain_events()` et `view_at()` sont le point d'entrée de toute couche d'affichage, y compris la couche
de développement optionnelle : elle tourne donc côté client, en solo comme en multijoueur, et ne peut rien
envoyer à la sim.

---

## 9. Tests prévus (repris du PLAN « Session »)

- Rejoindre sans pseudo : `Reject(NicknameMissing)` ; deux pseudos identiques : le second reçoit ` (2)`.
- Une mécanique jouée en solo et en `MemoryTransport::hub(7)` (hôte + 7 clients simulés) donne **le même journal**.
- Retour arrière à `T` puis lecture jusqu'à la fin donne le même journal qu'une lecture directe (même journal de
  commandes).
- Latence et pertes injectées dans `MemoryTransport` (phase 7) : l'interpolation reste continue, aucun événement perdu.
- Siège pris à `t = 5000`, retour arrière à 3000 : le siège reste piloté par l'humain (§6).
- Retour arrière à `T`, puis avance rapide jusqu'à l'ancienne tête sans rien toucher : même journal que la lecture
  directe, entrées humaines comprises (branche gardée, §6).
- Pause, `Input` reçus en pause, reprise, puis retour arrière avant la pause et rejeu : même journal (entrées
  journalisées au tick de reprise).
- Retour arrière par-dessus une frontière de phase (`FullPull`) puis rejeu : même journal (`02` §12).
- Rechargement à chaud avec `keep_log` : aucun instantané de l'ancien hash n'est restauré.
- Exclusion d'un humain pendant Protean 1 : le bot rejoint sa place LPDU (§7).
- Deux transports (paire locale + `hub(7)`) sur un même hôte : `ClientId` uniques, `is_host` seulement pour le local.
- `Input` avec NaN, `|dir| = 50`, 1 000 commandes : ignorés / ramenés (§4.1) ; client muet 2 s : `Move` remis à zéro.
- Latence touche → image en solo ≤ 2 ticks (§5.2).

---

## 10. Choix faits sans preuve (à vérifier)

1. Règles exactes du pseudo (2-20 caractères, jeu de caractères).
2. Période d'envoi 30 Hz et tampon d'interpolation 100 ms.
3. Quantification de transport 1/512 y et 1/65536 de tour.
4. Instantané toutes les secondes, anneau de 30 minutes.
5. Un siège libéré repasse en bot immédiatement (plutôt qu'un délai de grâce).
6. Pas de prédiction locale du mouvement de son propre personnage : conforme au PLAN (« interpolation seulement »),
   mais la latence d'Internet se sentira ; à réévaluer en phase 7.
7. `postcard` : version stable 1.x visée ; `cargo search` du 01/12 affiche `2.0.0-rc.2` comme dernière version
   (pré-version), à trancher à l'implémentation.
8. Limites d'entrée (16 commandes par `Input`, 120 par seconde) et délais de vie (2 s, 10 s), §4.1.
9. Délai d'interpolation ajusté au RTT (au moins 1,5 période d'envoi), §5.2.
10. Humains pilotés par les bots pendant une avance rapide par défaut, §6.
