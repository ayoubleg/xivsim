# 05 — `cli` : runner sans affichage

Statut : contrat d'implémentation (phase 1). Crate `crates/cli`, paquet `xivsim-cli`, binaire `xivsim-cli`. Dépend
de `xivsim-sim-core`, `xivsim-sim-script`, `xivsim-pack`, `xivsim-session`, `clap` (4.x), `serde_json`. Pas de Bevy,
pas de GPU : tourne en CI sur les trois OS (PLAN « Plateformes »).

Sources : `SPEC` §9 (mode test Godot) ; `oracle/generate.ps1` ; `REC` (`tea_oracle_recorder.gd`) ; `01`-`04`.

---

## 1. Conventions

- Chemin d'un pack = son dossier (`packs/tea`). La base est lue dans `pack.toml` (`base = "common"`) et cherchée à côté
  (`packs/common`) ; `--base <dossier>` la remplace.
- Sélection d'une mécanique ou d'un départ : par **clé** (`--mech protean_1`) ou par **numéro 1-based du menu**
  (`--mech-index 3`, comme `--mech=3` de Godot, RUN:66-82). Pas de dépendance à l'ordre des options (le piège
  « `--mech` avant `--phase` annulé », RUN:67-79, n'est pas reproduit).
- Sortie console : lignes `[SIM <phase_time %.2f>] FAIL <texte anglais>` et `[SIM <t>] END Mechanic clean.` /
  `END Mechanic over: N error(s).`, même forme que `[TEA %.2f] FAIL …` (SEQ:625, SEQ:160) pour réutiliser les
  habitudes de lecture ; l'événement `SilentFail` (mort comptée sans ligne de liste, `01` §11) s'imprime aussi en
  `FAIL <texte>` (P3:688 l'imprime en console) ; `SCRIPT ERROR <fichier>:<ligne>:<col> <message>` (`02` §7).
- Codes de sortie (Godot sortait toujours 0, SPEC §9.4) :

| Code | Sens |
|---|---|
| 0 | run terminé sans fail / commande réussie / journaux identiques à la tolérance |
| 1 | run terminé avec fails / écarts de journal / tests en échec |
| 2 | usage, pack invalide, fichier illisible |
| 3 | erreur de script (`RunState::ScriptError`) |
| 4 | délai dépassé (`--max-s`, défaut 1500 s de jeu comme `--oracle-max-s`, REC:22) |

---

## 2. Commandes

### 2.1 `run`

```
xivsim-cli run <PACK> --phase <id> [--mech <key> | --mech-index <n> | --start <key> | --full-pull]
               [--strat <id>] [--seed <u64>] [--choice <key>=<n>]... [--journal <out.jsonl>]
               [--lang <en>] [--debug <tag>]... [--max-s <s>] [--profile-scripts] [--quiet]
```
- Tous les sièges en bots (= Godot `--spectate`, SPEC §9.2). Pas d'entrée humaine en ligne de commande.
- `--choice` force un choix ou un tirage caché (`--choice _p1_throttle_b2=3`), comme Godot (SAV:100-103).
- `--seed` : graine du run (défaut 0) ; imprimée avec la résolution :
  `[SIM] resolution: seed=0 · p1_tornado1=1 (compass-ne, fixed) · …`.
- `--journal` : écrit le journal au schéma oracle 1 (`01` §18), textes rendus en `--lang` (défaut `en` ; le journal
  oracle est en anglais).
- `--profile-scripts` : imprime le maximum d'opérations Rhai par tick et par crochet (`02` §6).
- Passe par une session locale (`session::solo`) : même chemin que l'application (PLAN « dès cette phase, tout passe
  par une session »).

### 2.2 `check`

```
xivsim-cli check <PACK> [--base <dir>] [--no-run] [--quick] [--show-sources] [--show-timeline <phase>] [--json] [--werror]
```
Toutes les règles de `03` §5 (statiques de `pack`, scripts de `sim-script`, essais à blanc R001, tests R002).
`--show-sources` liste chaque fichier logique résolu avec sa couche (`common:` / `tea:`) (PLAN). `--show-timeline`
imprime la timeline d'une phase après expansion (`repeat`, ancres, `p::`, entrées de strat) et tri (`03` §3.5).
`--quick` limite R001 au run par défaut (sans balayage des options). `--werror` fait échouer sur les avertissements.
Sortie JSON : tableau de `Diagnostic`.

### 2.3 `test`

```
xivsim-cli test <PACK> [<filtre de nom>] [--oracle-root <dir>]
```
Exécute `tests/*.toml` ; quand `expect.oracle` est donné et que le fichier existe, enchaîne `journal diff`.

### 2.4 `choices`

```
xivsim-cli choices <PACK> [--json]
```
Liste phases, mécaniques et choix (clé, nombre d'options, défaut). `--json` écrit le même format que
`--list-choices` de Godot (`{"phases":[{"phase","mechanics":[{"name","choices":[…]}],"choices"}]}`, GLO:75-97),
pour que `oracle/generate.ps1` puisse comparer les deux catalogues.

### 2.5 `journal`

```
xivsim-cli journal diff <A.jsonl> <B.jsonl> [--pos-tol 0.002] [--face-tol 0.5] [--y-tol 0.05 | --no-height]
                        [--ignore <event>[@<phase>]]... [--divergences <file.toml>] [--compare-names]
                        [--max-report 50] [--json]
xivsim-cli journal oracle <ORACLE.jsonl> --pack <PACK> [diff options]      # run our sim with the oracle's config, then diff
xivsim-cli journal parity <ORACLE_DIR> --pack <PACK> [-j <threads>] [--csv <out.csv>] [diff options]
xivsim-cli journal show <FILE.jsonl> [--frame <f>] [--entity <id>]
```
Détail au §4.

### 2.6 `pack manifest`

```
xivsim-cli pack manifest <PACK>
```
Écrit `<PACK>/manifest.json` : liste des fichiers logiques (`03` §4) avec SHA-256, pour le chargement par HTTP.

### 2.7 `host`

```
xivsim-cli host <PACK> --nickname <name> [--memory-clients <n>] [--listen <addr>]
```
- Phase 1 : `--memory-clients n` crée `n` clients simulés sur `MemoryTransport::hub(n)` (test « hôte + 7 clients »,
  `04` §9) et joue la mécanique demandée (mêmes options de sélection que `run`).
- `--listen` est réservé aux transports réseau (phase 7) ; en phase 1 il répond « transport not available yet »
  (code 2).

---

## 3. Lien avec le mode test de Godot

| Godot (SPEC §9.2) | `xivsim-cli` |
|---|---|
| `--spectate` | implicite (tous bots) |
| `--quit-at-end` | implicite |
| `--test` | implicite (rien n'est sauvegardé) |
| `--seed=N` | `--seed N` (graine des flux par clé, pas le RNG Godot : valeurs différentes, `01` §13.3) |
| `--choice=k=v` | `--choice k=v` |
| `--phase=N --mech=M --start=K --full-pull` | `--phase pN --mech-index M` / `--start <key>` / `--full-pull` |
| `--strat=X` | `--strat x` |
| `--dump-at=t,…` | `journal show --frame` sur un journal |
| `--debug-p1` … | `--debug p1` |
| `--list-choices=<f>` | `choices --json > f` |
| `--old-detour`, `--xold-*` | non portés |

---

## 4. Comparaison de journaux (parité avec l'oracle)

### 4.1 `journal oracle` : reproduire la configuration d'un journal Godot
À partir de l'en-tête oracle (exemple réel : `"mode":"mechanic","game_phase":1,"mechanic":{"index":3,…},
"start":{"index":3,…},"choices":[…],"rolled":{"P1.p1_tornado1":1,…},"strat":"LPDU","spectate":true`) :
- `mode` → `RunMode` ; `game_phase` → n-ième `[[phase]]` ; `mechanic.index` (1-based) → n-ième `[[mechanic]]` de la
  phase ; `start.index` (0-based) → n-ième `[[start]]` ; le libellé anglais rendu doit être égal à `mechanic.name` /
  `start.name` (contrôle de cohérence, erreur sinon) ;
- **toutes** les valeurs `rolled` sont forcées (`Fixed`) ; les tirages cachés (`roll`) n'y sont pas (REC:320-323) :
  pour les mécaniques qui en tirent, la commande s'arrête avec « hidden rolls missing in oracle header » tant que
  l'enregistreur Godot ne les écrit pas (blocage connu, `01` §13.3) ; P1 n'en a qu'un, `p1_throttle_b2`, utilisé
  seulement si `throttle_a == throttle_b` (P1:163-164) ;
- `strat` en minuscules ; `spectate: true` → tous bots.

### 4.2 Alignement
Les deux journaux sont lus en flux. Les lignes sont groupées par `f`. L'en-tête est comparé sur `mode`,
`game_phase`, `mechanic.index`, `start.index` et les valeurs de choix ; une différence d'en-tête arrête la
comparaison (code 1, rapport « config mismatch »).

### 4.3 Règles par type de ligne

| Ligne | Champs | Règle |
|---|---|---|
| `event` | `ev`, ids (`src`, `tgt`, `id`, `targets`), entiers (`aid`, `sid`, `oid`, `tether`, `icon`, `phase`, `param`) | égalité exacte, **dans l'ordre** d'émission à l'intérieur d'une même image |
| `event` | `t`, `pt`, `cast`, `dur`, `ago`, `hitbox` | écart ≤ 1e-4 (les deux côtés sont arrondis à 1e-4, REC:295-299) |
| `event` | `pos`, `x`, `z` | écart ≤ `--pos-tol` (défaut 0,002 y) |
| `event` | `y` | ≤ `--y-tol` (défaut 0,05 y) ou ignoré (`--no-height`) |
| `event` | `face` | écart angulaire ≤ `--face-tol` (défaut 0,5°) |
| `event` | `text` (`fail`, `end_summary`), `text_en`, `text_fr`, `path` | égalité exacte |
| `event` | `name` (`npc_spawned`) | ignoré sauf `--compare-names` (noms Godot écrits à la main, `name_id` = 0, `01` §7) |
| `tick` | ensemble des `id` | égalité (même apparition / disparition au même `f`) |
| `tick` | `x`, `z` / `y` / `face` | mêmes tolérances ; `null` contre un nombre = écart |
| `tick` | `alive`, `visible`, `targetable` | exact |
| `tick` | `speed` | ≤ 1e-3 |
| `tick` | `st` (joueurs) | même longueur et ordre ; `sid`, `name`, `stacks`, `rem` exacts ; `tick_left` ≤ 1/60 + 1e-4 |
| `tick` | `st` (PNJ) | `sid`, `param` exacts ; `dur`, `since` ≤ 1e-4 |
| `verdict` | `ended`, `reason`, `clean`, `fail_count`, `fails_listed`, `dead` | exacts ; `dt_min`/`dt_max` ignorés |

### 4.4 Événements ignorés
- Toujours : `status_expired`, `script_error`, `silent_fail`, `status_replaced`, `cast_cleared`, `npc_rekeyed`,
  `npc_name_id`, `npc_look`, `npc_fx` (n'existent pas côté Godot, `01` §7). `silent_fail` n'a pas de ligne oracle :
  sa conséquence visible est le `fail_count` du verdict, comparé exactement.
- `--ignore tether_removed@1` : ignore cet événement pour la phase de jeu 1.
- Fichier d'exceptions déclarées par pack : `packs/<id>/tests/oracle_divergences.toml`, lu par `journal oracle` et
  `journal parity` :

```toml
[[ignore]]
event = "tether_removed"
game_phase = 1
reason = "P1 removes its tethers without emitting tether_removed (SPEC §12.5, P1:650, P1:762); xivsim always emits it."
approved_by = ""          # empty until the user validates this exception
```
Une exception sans `approved_by` est appliquée mais signalée dans le rapport (« unapproved divergence »), pour que
« zéro écart » (PLAN « Vérification ») reste vérifiable.

### 4.5 Rapport
- Première divergence de chaque catégorie (événements, positions, statuts, verdict) : `f`, `t`, ligne des deux
  fichiers, champ, deux valeurs, écart.
- Par entité : écart de position maximal et l'image où il a lieu ; nombre d'images hors tolérance.
- Pour chaque fail présent d'un seul côté : la distance au bord de la forme en cause quand elle est connue (le
  journal ne la contient pas : la commande `journal oracle` relance notre sim avec `--debug geom` qui journalise
  chaque test de forme proche du seuil).
- `journal parity` écrit un CSV par phase au format proche de `oracle/index_p<N>.csv` (`file;verdict;fail_count;…`)
  avec en plus `parity` (`identical` / `within_tol` / `DIFF`) et l'écart de position maximal.

### 4.6 Tolérances par défaut
`pos 0,002 y`, `face 0,5°`, `y 0,05 y` : **choisies sans mesure**. Raisonnement : Godot stocke les vecteurs en `f32`
(`01` §16) ; l'erreur `f32` par opération à 46 unités sim est ≈ 2e-6 y, l'arrondi du journal est 1e-4. La hauteur
dépend du modèle de sol (`01` §14.3, calibration à faire). À resserrer après la première passe de parité sur P1.

---

## 5. Commandes de l'extension optionnelle (feature de compilation seulement)

Une extension optionnelle de développement ajoute des sous-commandes quand le binaire est compilé avec sa feature ;
elles sont absentes du binaire standard (aucune sous-commande, aucune chaîne d'aide, aucune dépendance). Elles ne
font pas partie du contrat public de `xivsim-cli`.

- Le contrôle « ship propre » (absence de toute trace de l'extension dans les binaires, le build web, les packs et
  les sources des crates diffusées) n'est **pas** une commande de `xivsim-cli`, ni une règle de `cli check` / `pack` :
  c'est un outil séparé.

---

## 6. Choix faits sans preuve (à vérifier)

1. Tolérances par défaut (§4.6).
2. Codes de sortie (Godot n'en avait pas).
3. Format de la ligne de résolution.
4. Préfixe console `[SIM …]` (les scripts qui lisaient `[TEA …]` sont à adapter).
