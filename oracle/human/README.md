# Oracle du siège humain : journaux Godot avec un joueur au clavier

Les journaux de `oracle/p1..p4` et `oracle/seat_t1` sont tous en `--spectate` : les huit personnages sont des bots,
donc aucun fail causé par un humain mal placé n'y est comparé. Ce dossier ajoute des runs **sans `--spectate`** : le
siège `--oracle-role=` (ici `r1`) est un vrai siège au clavier, que les bots ne déplacent jamais, et un fichier d'entrées
scriptées lui fait tenir des touches.

## D'où viennent les entrées

- Lanceur : `waju-sim/extensions/oracle/tea_oracle_input.gd` sur la branche `oracle-export` de Waju-Sims (commit
  `a780b0b`), ajouté par `tea_oracle.gd` seulement si `--oracle-input=<fichier>` est passé. Aucun fichier existant du sim
  n'est modifié.
- Chemin des touches : les **actions** du singleton `Input` (`Input.action_press` / `action_release` de
  `move_forward`, `move_left`, `move_backward`, `move_right`), c'est-à-dire le chemin d'une touche W / A / S / D :
  `PlayerMovementController._physics_process` les lit avec `Input.get_vector` (player_movement_controller.gd:121). Le
  nœud d'entrée passe avant tous les autres nœuds de l'image (`process_physics_priority` très bas) : le contrôleur voit
  les touches dans la même image, comme une touche reçue en début d'image.
- Format du fichier : une ligne par changement, `<temps de phase en s> <touches>` (`W`, `WD`, `SA`… ou `-` pour aucune),
  `#` pour un commentaire. Une ligne s'applique à la première image physique dont `TeaEvents.phase_time` (valeur laissée
  par l'image précédente) atteint son temps.
- Journal : chaque ligne appliquée devient un événement `input` (`f`, `seat`, `at`, `keys`, `input` = valeur de
  `Input.get_vector`, `dir` = direction monde [x, z] que le contrôleur en tire, `twist` = lacet de la caméra) et l'en-tête
  porte `input_script` (`path`, `entries`). `spectate` vaut `false` et `human_controlled` nomme le siège.

## Rejeu côté xivsim

`xivsim-cli parity packs\tea --oracle-dir oracle\human` (ou `journal oracle <fichier>`) : le siège de
`human_controlled` devient un siège humain (`Pilot::Human`, sans entrée = immobile), chaque événement `input` devient
une commande `Move { dir }` appliquée avant le tick de la même image, et le rejeu joue le client pour le cap du modèle
(une commande `Face` par image, PMC:131-169 : décalage selon les touches, `lerp_angle(…, 0.15)`). L'événement `input`
lui-même est ignoré par le comparateur (ce n'est pas un événement du jeu).

## Régénérer

```powershell
git -C $env:WAJU_DIR switch oracle-export
& oracle\human\generate_human.ps1            # -Only <morceau de nom>, -Role, -Parallel
git -C $env:WAJU_DIR switch tea
```

Les `.jsonl` ne sont pas versionnés (comme tous les journaux) ; `inputs/*.txt` et le script le sont.

## Journaux (seed 1, choix par défaut, siège r1)

| Journal | Mécanique | Entrées | Verdict Godot |
|---|---|---|---|
| `p1_m3_protean_1__still` | P1 #3 Protean 1 | aucune | 8 fails, r1 mort (6 Protean dans la même image) |
| `p1_m5_throttle__walk` | P1 #5 Throttle | W 1 s, S 0,8 s | propre |
| `p2_m3_missiles_enumeration__still` | P2 #3 Missiles / Enumeration | aucune | 2 fails, r1 mort |
| `p2_m3_missiles_enumeration__walk` | idem | D 1,5 s (sort de l'arène) | 2 fails + ligne du mur de mort |
| `p2_m3_missiles_enumeration__exit_s` | idem | S 3 s (sort et tombe du sol à 35 y) | mur listé, non compté |
| `p2_m3_missiles_enumeration__exit_sd` | idem | S+D 3 s | 2 fails + mur |
| `p2_m3_missiles_enumeration__exit_sa` | idem | S+A 3 s | 2 fails + mur (et un bot poussé hors de l'arène) |
| `p3_m1_temporal_stasis__still` | P3 #1 Temporal Stasis | aucune | 10 fails, 5 morts |
| `p3_m2_chastening_heat_divine_spear__still` | P3 #2 Chastening Heat / Divine Spear | aucune | propre |
| `p3_m2_chastening_heat_divine_spear__walk` | idem | W+A 1,2 s | propre |
| `p4_m2_optical_sight__still` | P4 #2 Optical Sight | aucune | 3 fails, t1 et r1 morts |
| `p4_m4_ordained_capital_punishment_1__still` | P4 #4 OCP 1 | aucune | propre |
| `p4_m4_ordained_capital_punishment_1__walk` | idem | D 1,5 s | propre |

Résultat de parité : `oracle/parity/ALL.md` (11 / 13 dans la tolérance ; les 2 DIFF : cap de t2 en Optical Sight,
cause A, et la chute hors du sol, cause D).

Limites : un seul siège humain par journal (le rejeu refuse plusieurs) ; rotation du modèle humain pendant un gel ou un
glissement (retour anticipé de PMC:113) non rejouée ; sauts, Sprint, Dash et caméra non scriptés (touches de
déplacement seulement).
