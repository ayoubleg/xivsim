# Oracle : journaux du sim Godot (Waju-Sims)

Ce dossier contient les **journaux de référence** que le nouveau moteur doit reproduire. Chaque journal est un fichier
JSONL (une ligne JSON par enregistrement) produit par le sim Godot TEA en mode test sans affichage, pour une mécanique
(ou une phase entière) et une combinaison de choix.

Les fichiers `*.jsonl` ne sont pas versionnés (`.gitignore` : `/oracle/**/*.jsonl`) : on les régénère avec
`generate.ps1`. Seuls ce README, `generate.ps1` et les index `index_p<N>.csv` / `index_seat_t1_p<N>.csv` sont commités.

## D'où vient le journal

- Code : `<Waju-Sims>\waju-sim\extensions\oracle\tea_oracle.gd` (lanceur) et `tea_oracle_recorder.gd`
  (enregistreur), sur la branche **`oracle-export`** de Waju-Sims (commit `25b47e7`, posé sur `tea` = `7a074b0`).
- Aucun fichier existant du sim n'est modifié. Le lanceur ne s'exécute que si on le passe à Godot avec `--script` ;
  sans lui, le sim se comporte exactement comme avant. Le dossier `extensions/*` est exclu de l'export « TEA Ship »
  (`export_presets.cfg`, `exclude_filter`) et `TeaGlobal._load_extensions` ne charge que les `.tscn` à la racine de
  `extensions/`, jamais ce sous-dossier.
- Le lanceur charge `res://scenes/tea/tea_phase.tscn` comme scène principale, comme le fait
  `tools\tea_test_all.ps1`, et ajoute l'enregistreur **avant** la scène pour qu'il voie tout, dès le premier spawn.
- L'enregistreur ne fait qu'écouter (signaux `TeaEvents`, `SceneTree.node_added`) et lire l'état. Il écrit le fichier
  d'un coup, à la fin (l'en-tête en premier : les choix ne sont connus qu'une fois tirés par la séquence).
- **Sonde RNG (schéma 2)** : `extensions/oracle/tea_oracle_rng_probe.gd` (commit `e294406`, sur `oracle-export`).
  L'enregistreur la pose, au démarrage, sur le nœud autoload `TeaSavedVariables` déjà vivant (`Node.set_script`, en
  mémoire seulement : aucun fichier du sim n'est modifié, `tea_saved_variables.gd` n'est pas touché). La sonde
  **étend** le vrai script et enveloppe `pick`, `roll` et `get_choice` en appelant `super` en premier : mêmes résultats,
  même flux du RNG global. Elle rapporte chaque appel à l'enregistreur avec la pile d'appels GDScript (`get_stack()`,
  disponible car le binaire Godot utilisé est un build éditeur/debug). Preuve de transparence : le journal d'une
  mécanique P2, sans les nouvelles lignes `rng_draw` / `config_read` et sans l'en-tête, est identique ligne à ligne au
  journal de schéma 1 (3101 lignes, 0 différence) ; voir « Preuves » plus bas pour les 22 `default`.
- **Épinglage de la config** : commit `962b469` sur `oracle-export` (`tea_oracle.gd`, `tea_oracle_recorder.gd`). Les
  journaux ont été produits avec ce code avant son commit : leur `git_commit` d'en-tête vaut `e294406` (le commit parent).

## Horloge : temps du sim, jamais l'horloge murale

- Godot est lancé avec l'argument moteur **`--fixed-fps 60`** : chaque frame avance le sim d'exactement 1/60 s,
  quelle que soit la vitesse réelle de la machine. Le temps de phase (`TeaEvents.phase_time`, avancé par
  `TeaSeq._process`, `tea_seq.gd:166-168`) et les minuteries Godot en découlent.
- Le projet tourne à 60 ticks physiques par seconde (valeur par défaut de Godot, pas de surcharge dans
  `project.godot`). Donc **une frame = un tick physique = 1/60 s**, et le journal contient **une ligne `tick` par
  frame**, prise après que tous les nœuds ont été traités (`process_priority` maximal). Raison : c'est la plus petite
  unité de temps du sim (déplacement des bots en physique, timeline en process), et le nouveau moteur tournera à un
  tick fixe.
- Chaque verdict contient `dt_min` / `dt_max` (durée mesurée des frames) et l'en-tête `clock.fixed` : s'ils diffèrent
  de 1/60, le run n'était pas à horloge fixe et le journal n'est pas une référence.
- L'enregistreur force `Engine.max_fps = 0` à chaque frame : cela ne change que le rythme réel (le run va plus vite que
  le temps réel), pas le temps du sim.

## Schéma, champ par champ

Toutes les lignes ont un champ `type`. Les clés sont toujours dans le même ordre. Les flottants sont arrondis à
4 décimales (`snappedf(x, 0.0001)`), `-0` est écrit `0.0`.

Coordonnées : **coordonnées du jeu en yalms** (`TeaGlobal.sim_to_xiv`, `tea_global.gd:158` : centre de l'arène
(100, 100), `x` vers l'est, `z` vers le sud), `y` = hauteur en yalms. Orientation `face` = cap en degrés
(0 = nord, 90 = est), comme `TeaGlobal.bearing_of` (`tea_global.gd:173`).

Identifiants stables :
- joueurs : la clé de rôle du sim, `t1 t2 h1 h2 m1 m2 r1 r2` (`Global.ROLE_KEYS`, `global.gd:24`) ;
- PNJ (boss, adds, helpers) : `<OID en hexadécimal>#<n>`, `n` = rang d'apparition de cet OID dans le run, à partir de 0
  (ex. `2C49#2` = 3ᵉ Liquid Rage, `233C#5` = 6ᵉ Helper) ;
- un nœud inconnu (ni joueur ni PNJ annoncé) : `?<nom du nœud>` ; aucun dans les journaux P1.

### 1. En-tête (`"type":"header"`, 1ʳᵉ ligne)

| Champ | Contenu |
|---|---|
| `schema` | version du format (**2** ; le passage 1 → 2 n'ajoute que des champs d'en-tête et les événements `rng_draw` / `config_read` : rien n'est retiré ni changé) |
| `game_phase` | phase du jeu, 1 à 4 (1ʳᵉ séquence du run) |
| `mode` | `mechanic` (une mécanique), `phase` (phase entière) ou `full_pull` |
| `mechanic` | `{index (1-based), name, end}` (fin de la mécanique en temps de phase, `-1` = fin de phase) ; `null` en mode phase |
| `start` | point de départ `{index, name, t}` (`start_points()` de la phase) |
| `seed` | valeur de `--seed` (sert aux tirages non forcés) |
| `choices` | choix de la mécanique : `{key, label, value (index), option (libellé), forced (forcé par --choice)}` |
| `rolled` | **toutes** les valeurs tirées par `choice()` / `choice_or()` dans le run, `"P<phase>.<clé>": index` (dernière valeur par clé ; ne contient PAS les tirages cachés `roll` / `roll_shuffle`, ils sont dans `draws`) |
| `draws` | **schéma 2** : résumé, dans l'ordre des appels, de tous les tirages et lectures de config du run (`i`, `t`, `kind`, `key`, `n`, `result`, `source`) ; le détail complet est dans les événements `rng_draw` / `config_read` |
| `rng` | **schéma 2** : `probe` (la sonde était posée), `journaled` (nombre de lignes de `draws`), `global_rng_draws` (tirages ayant vraiment consommé le RNG global, `source = "rng"`), `unobserved_global_rng_consumers` (voir « Couverture ») |
| `config` | **schéma 2** : config lue par la logique en dehors des tirages : `pinned` (**les valeurs imposées par l'oracle**, voir « Config épinglée »), `pt_list_order` (ordre de la liste de groupe, lu par P1 Throttle pour l'ordre des Esuna), `player_role` (index 0-7 dans `t1 t2 h1 h2 m1 m2 r1 r2`), `tea_choices` (section `[choices]` de `tea_config.cfg`, toujours `{}` depuis l'épinglage), `tea_settings`, `test_flag` |
| `strat` | strat jouée (`LPDU`) |
| `git_commit` | commit de Waju-Sims au moment du run |
| `clock` | `frame_dt_min`, `frame_dt_max`, `fixed`, `fps`, `physics_ticks_per_second`, `sample` (texte) |
| `coords` | rappel du repère (texte) |
| `player_role` | rôle « joueur » de la config locale (`SavedVariables`, `config.cfg`) ; sans effet en `--spectate` |
| `spectate` | `true` : les 8 personnages sont des bots |
| `human_controlled` | rôles pilotés au clavier (vide en spectate) |
| `graphics` | `game_anims`, `tea_snapshots` lus dans la config graphique locale (affichage seulement) |
| `args` | arguments utilisateur du run (sans `--oracle-*`) |
| `godot` | version de Godot |

### 2. Événements (`"type":"event"`)

Champs communs : `f` (numéro de frame depuis le lancement), `t` (temps de phase, s), `pt` (temps depuis le pull, s),
`ev` (nom). Les noms et charges sont ceux des signaux de `TeaEvents` (`tea_events.gd:12-29`), les nœuds remplacés par
leurs identifiants :

| `ev` | Charge |
|---|---|
| `phase_started` | `phase` (**index 0-based** de `TeaEvents`, tel quel) |
| `npc_spawned` | `id`, `oid`, `name`, `name_id`, `hitbox` (yalms), `visible`, `targetable`, `x`, `z`, `y`, `face` |
| `npc_removed` | `id` |
| `cast_started` | `src`, `aid` (action), `cast` (s), `tgt` (ou `null`) |
| `action_effect` | `src`, `aid`, `targets` (liste d'ids), `pos` `[x, z]` (voir limites) |
| `status_param` | `tgt`, `sid`, `param` |
| `status_added` | `tgt`, `sid`, `dur` (s), `src` |
| `status_removed` | `tgt`, `sid` |
| `tether_created` | `src`, `tgt`, `tether` |
| `tether_removed` | `src`, `tgt` |
| `headmarker` | `tgt`, `icon` |
| `vfx_spawned` | `tgt`, `path` |
| `director_update` | `category` |
| `npc_yell` | `src`, `text_en`, `text_fr`, `ago` |

Événements ajoutés par l'oracle (pas des signaux du jeu) :

| `ev` | Charge |
|---|---|
| `fail` | `text` : une ligne ajoutée à la liste des fails (`FailList.add_fail`), dans l'ordre : fails de `TeaSeq.fail()` (`tea_seq.gd:622`), morts (`DEATH: …`, `tea_seq.gd:880`), sortie d'arène (`tea_arena.gd:176`) |
| `end_summary` | `text` : le résumé `Mechanic clean.` / `Mechanic over: N error(s).` que `TeaSeq._mechanic_end` met aussi dans la liste (`tea_seq.gd:158-159`) ; pas un fail |
| `seq_finished` | `game_phase`, `fail_count` : la séquence a émis `finished` |
| `rng_draw` | **schéma 2** : un appel de `TeaSavedVariables.pick()` (voir ci-dessous) |
| `config_read` | **schéma 2** : un appel de `TeaSavedVariables.get_choice()` (voir ci-dessous) |

#### `rng_draw` : un tirage (choix de menu ou tirage caché)

Un événement par appel de `TeaSavedVariables.pick()`, dans l'ordre exact des appels (`f`, `t`, `pt` = horloge du sim au
moment de l'appel ; les tirages du `setup` d'une séquence ont `f = 0`, `t = 0` : ils sont faits au chargement).

| Champ | Contenu |
|---|---|
| `i` | rang du tirage / de la lecture dans le run (0, 1, 2…, partagé avec `config_read`) |
| `kind` | `choice` (`TeaSeq.choice`), `choice_or` (`choice_or` qui est allé jusqu'à un tirage), `roll` (`TeaSeq.roll`, tirage caché hors menu), `roll_shuffle` (un tour de `TeaSeq.roll_shuffle`), `pick` (appel direct d'ailleurs ; aucun dans le sim actuel) |
| `key` | clé du tirage, **sans** le `_` que `roll()` ajoute devant la clé de `pick` (ex. `p2_lc_numbers_7`, `p1_throttle_b2`) |
| `n` | nombre de candidats : le résultat est un indice dans `[0, n)` (`randi_range(0, n-1)`) |
| `options` | libellés des candidats quand la clé est un choix de menu (`TeaSeq.choices()`), sinon `null` |
| `result` | indice tiré (ou forcé) |
| `source` | d'où vient `result` : `rng` (`randi_range` : le flux du RNG global a avancé), `forced` (`--choice=clé=v`), `config` (choix enregistré dans le menu ; jamais en `--test`), `replay` (« replay the same resolution » ; jamais en `--test`) |
| `phase` | phase du jeu (1-4) de la séquence en cours |
| `via` | fonctions-relais de `tea_seq.gd` traversées : `choice`, `choice_or`, `roll`, `roll_shuffle`, `_two_random_roles` |
| `site` | point d'appel dans le script de la séquence, `fichier:ligne fonction` (chemin relatif à `scenes/tea/`) |
| `callers` | jusqu'à 2 appelants au-dessus du point d'appel |
| `shuffle` | seulement pour `roll_shuffle` : `{key, i}` ; le tour `i` est `j = roll("<key>_<i>", i + 1)` puis échange `items[i] ↔ items[j]` (Fisher-Yates, `i` de `n-1` à 1, `tea_seq.gd:648-653`) |

Un `roll_shuffle` donne donc, pour un tableau de départ connu par le code de la séquence (`site`), `n-1` lignes
consécutives de même `shuffle.key` ; le moteur doit rejouer les `j` journalisés dans cet ordre. Le contenu avant / après
du tableau n'est pas visible depuis l'extérieur (tableau local de la séquence) ; ses effets (numéros de Limit Cut,
lettres de Nisi…) se lisent dans les `status_added` / `status_param` qui suivent.

#### `config_read` : une lecture de la config enregistrée

Un événement par appel de `TeaSavedVariables.get_choice()` en dehors du menu (les lectures de `scenes/tea/ui/` ne sont pas
journalisées). Champs : `i`, `kind` = `config_read`, `key`, `default` (valeur par défaut passée à `get_choice`), `stored`
(valeur enregistrée dans `tea_config.cfg` `[choices]`, `null` si la clé n'y est pas), `forced` (`--choice=clé=` présent),
`logic` (`true` : lecture faite par `choice_or`, donc elle décide de la logique ; `false` : le mode de caméra
`cam_mode` de `tea_top_cam.gd`, affichage seulement), `via`, `site`, `callers`.
Pour une lecture `logic` : `outcome` vaut `pick` (config présente ou valeur forcée : un `rng_draw` suit juste après) ou
`default` (clé jamais définie et non forcée : `choice_or` rend **sa valeur par défaut fixe sans aucun tirage**, et
`result` donne cette valeur ; c'est le cas normal de `p1_hand1`, `p2_ot_cleave`, `p2_ot_shield`, `p3_inc_bj`, `p4_alpha_soak`,
`p4_beta_short|long|tap`, lus avec les valeurs fixes des logs).

### 3. État à chaque frame (`"type":"tick"`)

`f`, `t`, `pt`, `phase` (1-4), puis `ents` : tous les joueurs (ordre `t1…r2`) puis tous les PNJ vivants (ordre
d'apparition).

Joueur : `id`, `x`, `z`, `y`, `face` (cap du modèle : axe −Z de sa base, comme `TeaSeq.faces()`, `tea_seq.gd:703-712`),
`alive` (`false` une fois dans `TeaSeq.dead`), `speed` (vitesse de course en yalms/s : `move_speed / 2.3`, le sprint
la multiplie par 1,25, `tea_seq.gd:424`), `st` = statuts affichés dans la liste de groupe :
`{sid, name, stacks, rem, tick_left}`.
- `sid` : id de statut du jeu, apparié au `status_added` qui a créé l'icône (`TeaSeq.add_status` émet le signal puis
  crée l'icône juste après, `tea_seq.gd:410-413`) ; `0` si non apparié (aucun cas en P1).
- `rem` : durée restante **telle que le sim la gère** : entiers, décrémentés une fois par seconde par la minuterie de
  l'icône, l'icône disparaît au tick qui suit `rem = 1` (`debuff.gd:87-96`) ; `tick_left` = temps avant ce prochain
  décrément. Une durée ≥ 3600 s signifie « jusqu'à résolution ».

PNJ : `id`, `x`, `z`, `y`, `face` (`bearing`, cap logique), `alive` (toujours `true` : un PNJ retiré disparaît de la
liste), `visible`, `targetable`, `st` = statuts reçus par événement `{sid, dur, since, param}` (les PNJ n'ont pas
d'icônes ; un statut de PNJ n'expire que par `status_removed`).

### 4. Verdict (`"type":"verdict"`, dernière ligne)

`f`, `t`, `pt`, `ended` (fin normale atteinte), `reason` (`end`, `timeout` = plus de `--oracle-max-s` secondes de sim,
`quit_before_end`), `clean` (`ended` et `fail_count == 0`, même règle que la ligne `END Mechanic clean.` utilisée par
`tea_test_all.ps1`), `fail_count` (somme des `TeaSeq.fail_count`), `fails_listed` (lignes `fail` du journal ; peut
dépasser `fail_count` : la sortie d'arène est listée sans être comptée, `tea_arena.gd:176`), `dead` (rôles morts),
`dt_min`, `dt_max`. Rien n'est enregistré après le verdict.

## Régénérer

Prérequis : Waju-Sims sur la branche `oracle-export` (le lanceur n'existe que là).

```powershell
$env:GODOT_EXE = "<Godot_v4.x_mono_console.exe>"; $env:WAJU_DIR = "<dossier Waju-Sims>"
git -C $env:WAJU_DIR switch oracle-export
& ".\oracle\generate.ps1" -Phases 1,2,3,4 -Parallel 6    # tout, + 2ᵉ siège + déterminisme
git -C $env:WAJU_DIR switch tea
```

## Config épinglée : un journal ne dépend plus de la machine

Avant l'épinglage, la logique lisait la config locale de l'utilisateur (`%APPDATA%\Waju Sims\config.cfg` et
`tea_config.cfg`) : `player_role` (siège du « joueur »), `pt_list_order` et la section `[choices]` (lue par
`choice_or` : valeur enregistrée => tirage, absente => valeur fixe). Les journaux de P4 d'origine avaient ainsi `r1`, les
copies de schéma 2 faites par les agents de traduction `t1`, et des choix `p4_alpha_*`, `p3_wh_*`… enregistrés dans le
menu faisaient varier les `default`.

Désormais le lanceur épingle **en mémoire** (`tea_oracle_recorder.gd`, `_pin_config`, dans `_ready`, avant que la
séquence ne tire) : `settings.player_role` (donné par `--oracle-role=`, jamais lu de la config), `settings.pt_list_order`
(ordre par défaut), `choices` et `last_pick` (vides), `replay_same = false`, `immortal = false`, `strat = LPDU`,
`show_resolution` / `show_clone_text = false`. Rien n'est écrit : `config.cfg` / `tea_config.cfg` de l'utilisateur ne sont
ni lus dans le journal ni modifiés, aucun fichier existant du sim ne change. La liste exacte est dans
`header.config.pinned` de chaque journal. Reste non épinglé, affichage seulement : `GraphicsSettings` (`header.graphics`)
et `cam_mode` (`config_read` avec `logic: false`).

**Siège du jeu principal : `r1`** (`generate.ps1 -Role`). Raisons : (1) c'est le siège du `config.cfg` de l'utilisateur
(index 6) avec lequel P1-P3 et les journaux P4 d'origine ont été produits, donc les journaux restent comparables à
l'existant ; (2) `r1` est un DPS à distance, dernier tiers de la liste : la logique liée au siège (échange de numéro de Limit Cut
P2 / P3, distribution `_deal` de P4 : Final Word, Fate alpha / bêta) y est exercée sur un rôle différent de `t1` (les
journaux `r1` et `t1` d'une même mécanique diffèrent presque partout, voir ci-dessous) ; (3) `t1` est exercé en plus
(ci-dessous), ce qui couvre l'autre extrémité, le tank de tête de liste. Le choix de `r1` repose surtout sur (1) : il
n'a pas été établi que `r1` est le siège le plus riche ; `-Role` permet d'en changer.

**Second siège : `t1`** (`generate.ps1 -AltRole`, dossier `seat_t1\p<N>\`, index `index_seat_t1_p<N>.csv`) pour 19 journaux :
P1 Protean 1 et Throttle (témoin : P1 n'a pas de logique liée au siège ; les journaux diffèrent quand même à cause de la
hauteur `y` du joueur au tick 1, 0,0044 yalm, et, pour Protean 1, de la trajectoire du bot joueur ; Throttle est
identique hors `y`), P2 Limit Cut et Missiles / Enumeration, P3 Temporal Stasis et Wormhole, et les 13 journaux de P4
(les 12 comparés par `packs\tea\tests\p4_*.toml` + Temporal Interference). Ceux de P4 sont identiques, hors
la ligne `cam_mode` d'affichage, aux copies `parity\p4_schema2` (faites avec `t1`).

Un seul run, à la main :

```powershell
$g = $env:GODOT_EXE
& $g --headless --fixed-fps 60 --path "$env:WAJU_DIR\waju-sim" --script res://extensions/oracle/tea_oracle.gd `
  -- --spectate --quit-at-end --test --strat=LPDU --seed=1 --phase=1 --mech=3 `
  --choice=p1_tornado1=2 "--oracle-out=$env:TEMP\protean1.jsonl"
```

Ce que fait `generate.ps1` :
- lit la liste des mécaniques et de leurs choix dans le sim (`--list-choices`, comme `tea_test_all.ps1`) ;
- pour chaque mécanique : un journal `default` (aucun `--choice`, `--seed=1`) puis des combinaisons **forcées**
  (`--choice=clé=valeur` pour chaque choix de la mécanique). Combinaison `i`, choix `k` : valeur
  `(i × pas_k + k) mod nb_k`, `pas_k` premier avec `nb_k` ; nombre de combinaisons = max(3, min(8, plus grand nombre
  d'options)), donc les mécaniques à un seul choix de 8 valeurs sont couvertes en entier. Deux choix « rôle » d'une
  même mécanique ne désignent jamais le même joueur (règle de `tea_test_all.ps1`) ;
- pour la phase entière : `default` + 3 combinaisons de tous ses choix ;
- nom du fichier : `p<N>\<mécanique>__<choix>.jsonl`, `<choix>` = `default` ou `clé-valeur+clé-valeur…`
  (`combo_<valeurs>` si le nom dépasse 140 caractères) ;
- écrit `index_p<N>.csv` (séparateur `;`) : fichier, verdict, fails, lignes, durée réelle, déterminisme, choix, SHA-256 ;
- `-Verify` (actif par défaut, `-NoVerify` pour l'enlever) : rejoue chaque journal `default` dans un dossier temporaire
  et compare les SHA-256.

Options : `-Phases`, `-MaxCombos` (8), `-PhaseCombos` (3), `-Parallel` (8), `-TimeoutSec` (1800), `-Godot`, `-Waju`.

## Preuve de déterminisme

- Premier essai : P1 #3 (Protean 1), `--seed=1`, lancé deux fois **en même temps** → deux fichiers identiques
  (SHA-256 `821BD417…C2C47D`, 808 lignes).
- `generate.ps1 -Phases 1` : les 7 journaux `default` de P1 (6 mécaniques + phase entière) rejoués une 2ᵉ fois en
  parallèle avec 9 autres Godot → **7 / 7 identiques** (colonne `determinism` de `index_p1.csv`).
- Toutes les lignes de verdict P1 ont `dt_min = dt_max = 0.0167` (horloge fixe).
- **Régénération complète en schéma 2 avec config épinglée** : `generate.ps1 -Phases 1,2,3,4` rejoue chaque journal
  `default` une 2ᵉ fois : **32 / 32 identiques** (SHA-256) : 7 en P1, 7 en P2, 8 en P3, 10 en P4 (colonne
  `determinism` des `index_p<N>.csv`, aucun `DIFFERENT`). Les 19 journaux du 2ᵉ siège ne sont pas rejoués.
- Validation de tous les fichiers (223 : 204 du jeu principal + 19 du siège `t1`) : chaque ligne est un objet JSON
  complet (683 592 lignes, 0 ligne tronquée), 1ʳᵉ ligne `header` de `schema` 2 avec `config.pinned`, dernière ligne
  `verdict`.

## Temps de calcul (machine de l'utilisateur, 10 Godot en parallèle ; mesure du 1ᵉʳ passage, schéma 1)

La régénération complète de nuit (6 Godot en parallèle, machine partagée avec des compilations) a donné des temps réels
par run 2 à 5 fois plus longs ; ils sont dans la colonne `wall_s` des index (non comparables entre eux : charge variable).

| Mécanique P1 | Temps de sim | Temps réel par run |
|---|---|---|
| #1 Opening + Tornadoes 1 | 0 → 32 s | ≈ 61-65 s |
| #2 Dolls / Exhaust | 32 → 63 s | ≈ 54-76 s |
| #3 Protean 1 | 63 → 76 s | ≈ 41-45 s |
| #4 Tank tethers / Drainage | 76 → 90 s | ≈ 36-40 s |
| #5 Throttle | 90 → 101 s | ≈ 37-46 s |
| #6 Protean 2 | 101 s → fin | ≈ 43-50 s |
| Phase entière | 0 → 113,0 s | ≈ 108-115 s |

P1 complet (65 runs, dont 7 de vérification) : ≈ 7 min. Taille : ≈ 127 Mo pour P1 (≈ 2,2 Mo par mécanique, 7,5 Mo
par phase entière).

## Journaux produits

Le détail (verdict, fails, SHA-256, choix résolus) est dans `index_p<N>.csv`.

### P1 : 58 journaux, tous terminés (`ended`)

| Mécanique | Journaux | Verdict |
|---|---|---|
| m1_opening_tornadoes_1 | default + 8 | 9 propres |
| m2_dolls_exhaust | default + 8 | 5 propres, **4 en échec** : tous ceux avec `p1_hand1=1` (Prayer) |
| m3_protean_1 | default + 8 (les 8 nords) | 9 propres |
| m4_tank_tethers_drainage | default + 8 (les 8 nords) | 9 propres |
| m5_throttle | default + 8 | 9 propres |
| m6_protean_2 | default + 8 (les 8 nords) | 9 propres |
| phase | default + 3 | 2 propres, **2 en échec** : ceux avec `p1_hand1=1` |

Avec les choix par défaut, **toutes les mécaniques de P1 et la phase entière finissent propres**.

Échec trouvé (non corrigé : le sim Godot n'est pas modifié ici) : Dolls / Exhaust avec la 1ʳᵉ Hand en « Prayer
(apart) » donne deux fails à 36,8 s de phase : `Healer 1 was hit by Fluid Strike.` et `Healer 2 was hit by Fluid
Strike.` (quel que soit le nord des tornades). Avec « Parting » (défaut, `choice_or(…, 0)`, `tea_p1_seq.gd:159`) il
n'y a rien.

### P2 à P4 (même méthode)

Décompte courant (schéma 2, config épinglée, siège `r1`) : 204 journaux du jeu principal + 19 du siège `t1`. Tous
terminés (`ended`), **tous les `default` propres et identiques à leur rejeu (32 / 32)**. Les 14 journaux en échec sont des
choix forcés seulement (P1 : 6, P2 : 8), les mêmes échecs que ci-dessous ; les 19 journaux `t1` sont propres.

| Phase | Journaux | Propres | Taille |
|---|---|---|---|
| P1 | 58 | 52 | 127 Mo |
| P2 | 46 | 38 | 231 Mo |
| P3 | 43 | 43 | 227 Mo |
| P4 | 57 | 57 | 294 Mo |
| siège `t1` | 19 | 19 | 82 Mo |

Les tableaux « P1 » plus haut (58 journaux) et les échecs P2 plus bas sont toujours exacts : l'épinglage n'a pas changé
un seul verdict, les journaux P1 d'avant et d'après ont les mêmes verdicts et nombres de fails.

Temps réel par run : de ≈ 35 s (P3 Chastening Heat) à ≈ 160 s (P3 Mega Holy / J-Storm) ; phase entière ≈ 270 s (P2),
≈ 340-360 s (P3), ≈ 280-290 s (P4). Détail dans les `index_p<N>.csv`.

Échecs trouvés en P2 (choix forcés seulement) :
- Nisi / Chakrams / Water / Lightning 1 : les 4 combinaisons avec `p2_nisi_initial=1` (et `p2_ot_cleave=1`) donnent
  `DEATH: Tank 2 was hit by Spin Crusher.` à 76,75 s de phase ; aussi dans `phase__combo_1_…`.
- Verdict / Water / Lightning 2 : les 2 combinaisons avec `p2_ot_shield=2` donnent `Plasma Shield not facing the
  middle of the arena (35° off, max 23°)…` à 120,97 s ; aussi dans `phase__combo_2_…`.

Mécaniques sans aucun choix dans le menu (seul le `default` existe, rien à faire varier hors seed) : P3 #2 Chastening
Heat / Divine Spear, P3 #4 Chastening Heat 2, P3 #7 Mega Holy / J-Storm, P4 #4 et #6 Ordained Capital Punishment,
P4 #9 Temporal Interference / Prison. P2 #6 After Gavel / BPOG n'a qu'un choix à 2 valeurs (donc 2 combinaisons).

Statuts sans id de jeu : en P2 #3 (Missiles / Enumeration), le sim pose `enumeration` et `ice_missile` avec
`status_id = 0` (`tea_p2_seq.gd:1223-1224`) : le `sid` 0 des ticks est donc la vraie valeur, pas un défaut
d'appariement.

## Couverture : toutes les sources d'aléa et de config du sim TEA

Recherche faite par `grep` dans tout `waju-sim` (`randf|randi|randf_range|randi_range|randfn|shuffle|pick_random|
RandomNumberGenerator|randomize|seed(|rand_from_seed`, `.gd/.cs/.tscn/.gdshader`) et dans `scenes/tea` (`choice_or|roll|
roll_shuffle|_two_random_roles|get_choice|get_data|SavedVariables|save_data|get_cmdline_user_args|Time.get_|OS.get_unix`) :

| Source | Où | Couvert ? |
|---|---|---|
| `TeaSavedVariables.pick` (via `TeaSeq.choice`, `_two_random_roles`, `choice_or`) | tous les `*_seq.gd` | **oui**, `rng_draw` (`choice` / `choice_or`) |
| `TeaSavedVariables.roll` (via `TeaSeq.roll`) | `p1` `throttle_b2`, `_two_random_roles` (`<clé>_alt`) | **oui**, `rng_draw` `roll` |
| `TeaSeq.roll_shuffle` | P2 `p2_lc_numbers`, `p2_nisi_letters` (×4 appels), `p2_judgment_a/b` ; P3 `p3_lc_numbers` ; P4 `deal_<clé>`, `p4_alpha_octagon` | **oui**, `rng_draw` `roll_shuffle` (1 ligne par tour) |
| `TeaSavedVariables.get_choice` appelé par `choice_or` | `p1_hand1`, `p2_ot_cleave`, `p2_ot_shield`, `p3_inc_bj`, `p4_alpha_soak`, `p4_beta_short/long/tap` | **oui**, `config_read` (`logic: true`) |
| `TeaSavedVariables.get_choice` du menu | `ui/tea_encounter_menu.gd` | volontairement non journalisé (ne touche pas la logique) |
| `TeaSavedVariables.get_choice("cam_mode")` | `tea_top_cam.gd:39` | oui, `config_read` avec `logic: false` (caméra seulement) |
| `SavedVariables.save_data[settings][pt_list_order]` | `tea_p1_seq.gd:679` | valeur dans `header.config` (accès direct, pas d'événement) |
| `--seed` | `tea_saved_variables.gd:50-54` : `seed(N)` du RNG global | valeur dans `header.seed` |
| `randf()` global | `tea_npc.gd:170` (déphasage d'animation, par PNJ) | **non observable** (consomme le flux global, visuel) ; signalé dans `header.rng` |
| `RandomNumberGenerator.new()` locaux | `xiv_vfx_emitter.gd`, `xiv_vfx_mesh_particle.gd` (particules) | non journalisé : générateurs séparés, graine aléatoire, effets visuels seulement, ne touchent pas le RNG global |
| `randf/randi/seed` des dossiers `visuals/xiv_vfx/tests/` | scripts de test de rendu, jamais chargés par une séquence | hors sujet |
| Arguments de ligne de commande | `--debug-*`, `--x*`, `--test-crystal-*`, `--old-detour`… | pas aléatoires ; les `--debug-p3`, `--test-crystal-touch|off` (`tea_p3_seq.gd:976-978`) changent la logique de P3 mais ne sont jamais passés par `generate.ps1` ; `header.args` les listerait |
| `GraphicsSettings tea_snapshots` | `tea_seq.gd`, `tea_p3_seq.gd:1728` (indicateurs d'aperçu) | dans `header.graphics` (affichage seulement) |
| Horloge murale (`Time.get_ticks_msec`) | seulement `tea_players_swap.gd:144-150` (dev, test de marche) | sans effet sur la logique |

Aucun autre `randf` / `randi` / `shuffle` / `pick_random` n'existe dans `scenes/tea` en dehors des fichiers ci-dessus
(les autres rencontres FRU / DSR / DMU ont les leurs, jamais exécutées dans un run TEA).

## Limites connues (à garder en tête en comparant)

- **Tirages cachés (corrigé en schéma 2)** : `TeaSeq.roll()` / `roll_shuffle()` (`tea_seq.gd:643-653`) ne passent pas par
  `choice()` et n'étaient pas journalisés. Ils le sont maintenant (événements `rng_draw` de `kind` `roll` /
  `roll_shuffle`, résumé dans `header.draws`). Exemple P1 : si les deux joueurs épargnés de Throttle tombent sur le même
  rôle, le 2ᵉ est re-tiré (`tea_p1_seq.gd:163-164`, clé `p1_throttle_b2`) ; `rolled["P1.p1_throttle_b"]` garde la
  valeur **avant** re-tirage, mais le `rng_draw` `p1_throttle_b2` donne le re-tirage.
- **Config locale lue même en `--test`** : `choice_or()` (`tea_seq.gd:658-666`) lit `TeaSavedVariables.get_choice`
  (fichier `%APPDATA%\Waju Sims\tea_config.cfg`, section `[choices]`) pour décider entre « valeur par défaut fixe » et
  « tirage ». **Corrigé : la config est épinglée en mémoire** (voir « Config épinglée »), `[choices]` est vide dans tous
  les journaux. Avant, un journal `default` changeait d'une machine à l'autre pour les clés passées à `choice_or`.
  **Schéma 2 : chaque lecture est journalisée** (événement `config_read`, champs `stored` / `outcome` / `result`) et la
  config entière lue est dans `header.config`. Les journaux à choix forcés ne dépendent pas de la config. L'autre lecture
  de config qui touche la logique, `SavedVariables.save_data["settings"]["pt_list_order"]` (`tea_p1_seq.gd:679`, ordre
  des Esuna de Throttle), est un accès direct à un dictionnaire : pas d'événement, mais sa valeur est dans
  `header.config.pt_list_order` (config machine, ici l'ordre par défaut `t1 t2 h1 h2 m1 m2 r1 r2`).
- **Flux du RNG global partagé avec l'affichage** : `TeaNpc._ready` (`tea_npc.gd:170`) appelle `randf()` (déphasage
  d'animation) sur le **même** RNG global que les tirages de la logique, une fois par PNJ créé. Le nombre de PNJ créés
  avant un tirage change donc la valeur qu'un `--seed` donne à ce tirage. Valeur non observable depuis l'extérieur
  (listée dans `header.rng.unobserved_global_rng_consumers`) ; sans conséquence pour la parité, puisque ce sont les
  résultats journalisés (`rng_draw.result`) qui font foi, jamais une re-dérivation depuis la graine.
- `player_role` est maintenant imposé (`--oracle-role=`, `header.config.pinned.player_role`) ; contrairement à ce qu'on
  croyait, il agit sur la logique (P2 / P3 / P4) et même sur les journaux P1 (hauteur `y` du joueur, et la trajectoire
  du bot joueur de Protean 1), alors qu'on est en `--spectate`. `graphics` n'agit pas.
- **Les copies `parity\p3_schema2` et `parity\p4_schema2` sont conservées** : 13 `packs\tea\tests\*.toml` et
  `crates\cli\tests\tea_pack.rs` les citent. Le jeu principal ne les remplace pas octet pour octet (siège `r1` au lieu de
  `t1` en P4, et copies P3 faites avec les choix enregistrés du menu de l'utilisateur) ; pour P4 le dossier `seat_t1`
  les reproduit exactement (hors ligne `cam_mode`). À supprimer une fois les tests repointés vers `seat_t1\p4` (P4) et
  vers un journal du jeu principal qui leur correspond (P3).
- `action_effect.pos` : la séquence passe `Vector2.ZERO` (sim) quand l'action n'a pas de position
  (`tea_seq.gd:381`), ce qui s'écrit `[100.0, 100.0]` : on ne distingue pas « pas de position » de « centre de
  l'arène ».
- Les fails sont lus dans la liste de fails (texte affiché, en anglais), pas dans la sortie console.
- La ligne `tick` est prise une fois par frame ; un événement émis pendant la frame `f` a le même `f` et apparaît avant
  la ligne `tick` de cette frame.
