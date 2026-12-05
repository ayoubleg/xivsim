# Parité TEA P1-P4 : pack `packs/tea` contre l'oracle Godot régénéré (schéma 2, config épinglée)

> **Mise à jour du 02/12 (décisions de l'utilisateur, `docs/night/user-rulings.md`)** : A, B, C, E approuvés et
> appliqués comme exceptions bornées ; boss de P1 qui suivent leur tank (R6), OT qui garde la Main en Prayer (R1), P4 `pull_offset` 818,8 (R3), WIPE du
> Plasma Shield (R2) et mur de mort à l'image du franchissement (R5) déclarés de même dans
> `packs/tea/tests/oracle_divergences.toml`. Nouveau statut `approved_divergence` (tous les écarts du journal dans la
> portée d'une exception approuvée). Résultat : **236 / 236 conformes : 50 dans la tolérance, 186 écarts approuvés,
> 0 DIFF** (P1 0/58/0, P2 26/20/0, P3 20/23/0, P4 0/57/0, siège t1 1/18/0, humain 3/10/0). En P1, les positions et
> caps des deux boss, des deux tanks et des poupées ne sont plus comparés (R6) ; les actions de joueur (Sprint, Arm's
> Length, Surecast) sont des ajouts approuvés partout et leurs suites sont bornées journal par journal (R7, Limit Cut
> et phases P2, Stasis, Wormhole, Fate β). Les tables ci-dessous sont celles d'avant ces décisions.

Mesuré le 02/12 (nuit, lot 4) avec `xivsim-cli parity` sur **l'oracle régénéré** : `oracle/p1..p4` (jeu principal,
siège `r1`), `oracle/seat_t1/p1..p4` (2ᵉ siège `t1`) et le nouveau `oracle/human` (siège humain au clavier, entrées
scriptées). Remplace les tables partielles `p1.md` … `p4.md` (mesurées sur l'ancien oracle et sur les copies
`parity/p3_schema2`, `parity/p4_schema2`).

Commandes (une par dossier) :

```powershell
target\debug\xivsim-cli.exe parity packs\tea --oracle-dir oracle\p4 -j 10 --csv <fichier.csv>
target\debug\xivsim-cli.exe parity packs\tea --oracle-dir oracle\human -j 13     # siège humain
target\debug\xivsim-cli.exe journal oracle oracle\p4\<journal>.jsonl --pack packs\tea   # détail d'un journal
```

Tolérances du comparateur : position 0,002 y, cap 0,5°, hauteur 0,05 y. Toujours ignorés : `status_expired` et
les événements qui n'existent que d'un côté (`05` §4.4) ; l'événement `input` de l'oracle humain (rejoué en commandes).
Aucun journal n'est « identique » au caractère près : tous les verdicts « tolérance » ont un écart de position
≤ 0,0017 y et les mêmes événements, fails, tirages et verdicts que Godot.

## Résumé

| Jeu | Journaux | Tolérance | DIFF | Causes des DIFF |
|---|---|---|---|---|
| P1 (`oracle/p1`) | 58 | **58** | 0 | |
| P2 (`oracle/p2`) | 46 | **44** | 2 | C ×2 |
| P3 (`oracle/p3`) | 43 | **42** | 1 | E |
| P4 (`oracle/p4`) | 57 | **42** | 15 | A ×5, B ×10 |
| siège `t1` (`oracle/seat_t1`) | 19 | **18** | 1 | B |
| siège humain (`oracle/human`, nouveau) | 13 | **11** | 2 | A, D |
| **Total** | **236** | **215** | **21** | |

- P1 : 58 / 58 dans la tolérance.
- P2 : 44 / 46 ; les 2 DIFF sont des contacts de séparation de bots (cause C), dont un décale une passe de Nisi d'une image.
- P3 : 42 / 43 ; le DIFF est le seuil d'arrivée de r1 en Inception (cause E), sans événement différent.
- P4 : 42 / 57 ; les 15 DIFF ne portent **que sur le cap d'un bot** pendant 3 à 128 images (positions ≤ 2,3e-4 y,
  événements, fails et tirages identiques).
- Siège humain : 11 / 13 ; les fails causés par un joueur immobile ou mal placé (morts de Protean, de Temporal
  Stasis, d'Optical Sight, lignes du mur de mort) sont aux mêmes images que dans Godot.

Évolution pendant le lot : au départ (même oracle, code d'avant ce lot) P1 58/58, P2 44/46, P3 42/43, P4 42/57
(identique ligne à ligne à la fin : les corrections de ce lot ne changent aucun des 204 journaux du jeu principal).
Pour le siège humain, les premiers rejeux divergeaient sur le cap de départ du modèle humain (135° contre 0°), le nombre
d'icônes après six coups dans la même image (1 contre 5), le délai de la ligne du mur de mort (1 image trop tôt) et la
rotation du modèle en marche : corrigé, voir `docs/night/parity.md`.

## Causes

- **A. Demi-tour de t2 vers sa place d'Optical Sight** (5 journaux P4 + 1 humain). Godot calcule la place plein sud
  `xv(100, 100) + bearing_dir(180) * yl(10)` (P4:905) en unités du sim autour de 0 : x garde le résidu
  23 · sin(π) = +2,8e-15, le but de la marche est 180° − ε et le modèle tourne par l'est (9,0003°). xivsim ajoute ce
  décalage au centre 100,0 (ulp 1,4e-14) et le perd : demi-tour exact, rotation par l'ouest (351,0°). Vérifié par un
  rejeu float32 de la chaîne de Godot 4.7 (base, quaternion, `slerp`, Euler) : résidu +2,8e-15 → 9,0003°, résidu 0 →
  350,9997°. Écart de cap seulement, jusqu'à ~2 s.
- **B. Demi-tour sur l'axe de Fate α** (10 journaux P4 + 1 du siège `t1`). Le pas d'Ordained Motion (P4:1589-1596,
  P4:731-740) part de l'arrivée (regard vers le centre) dans l'axe opposé ; le sens dépend des derniers bits float32 de la
  position du bot après sa marche. Cap seulement, 3 à 25 images.
- **C. Contacts de séparation** (2 journaux P2). Pendant la ligne BPOG, les poussées image par image amplifient l'écart
  float32 / float64 de la marche (1e-4 y à 150,4 s, puis jusqu'à 0,12 y) ; `m5 … water3-2+water4-5` : une Nisi passe une
  image plus tôt chez nous.
- **D. Bord du sol** (1 journal humain). Le joueur sort de l'arène et atteint 35 y du centre : Godot le fait tomber (sol
  de collision de rayon r + 15 y, tea_arena.gd:15, 115-123), xivsim n'a pas de bord de sol.
- **E. Seuil d'arrivée** (1 journal P3). `distance_squared_to(target) < 0.1` (PCH:178) décidé à 1,1e-5 sim² près : r1
  fait un pas de plus dans Godot (0,08 y ensuite, aucun événement différent).

B, C et E demandent une marche bit à bit identique à `move_and_slide` de Godot (et la hauteur de repos exacte) : non
borné, non fait. A demande des places calculées autour du centre de l'arène. Les cinq sont listés comme **candidats**
dans `packs/tea/tests/oracle_divergences.toml` (`[[candidate]]`, `approved_by` vide).

## Tables

Colonnes : journal (nom du fichier sans `.jsonl`, coupé à 90 caractères), verdict de l'oracle (`clean` ou nombre de
fails), résultat, écart de position maximal (y), première divergence (catégorie, image, entité, champ ; nombre de
divergences ; cause).

### P1 (`oracle/p1`, 58 journaux : 58 dans la tolérance)

| Journal | Oracle | Résultat | Écart pos. max (y) | Première divergence (cause) |
|---|---|---|---|---|
| `m1_opening_tornadoes_1__default` | clean | tolérance | 0.000141 |  |
| `m1_opening_tornadoes_1__p1_tornado1-0+p1_embolus1-1+p1_hand1-0` | clean | tolérance | 0.000141 |  |
| `m1_opening_tornadoes_1__p1_tornado1-1+p1_embolus1-0+p1_hand1-1` | clean | tolérance | 0.000141 |  |
| `m1_opening_tornadoes_1__p1_tornado1-2+p1_embolus1-2+p1_hand1-0` | clean | tolérance | 0.000141 |  |
| `m1_opening_tornadoes_1__p1_tornado1-3+p1_embolus1-1+p1_hand1-1` | clean | tolérance | 0.000100 |  |
| `m1_opening_tornadoes_1__p1_tornado1-4+p1_embolus1-0+p1_hand1-0` | clean | tolérance | 0.000100 |  |
| `m1_opening_tornadoes_1__p1_tornado1-5+p1_embolus1-2+p1_hand1-1` | clean | tolérance | 0.000141 |  |
| `m1_opening_tornadoes_1__p1_tornado1-6+p1_embolus1-1+p1_hand1-0` | clean | tolérance | 0.000100 |  |
| `m1_opening_tornadoes_1__p1_tornado1-7+p1_embolus1-0+p1_hand1-1` | clean | tolérance | 0.000141 |  |
| `m2_dolls_exhaust__default` | clean | tolérance | 0.000141 |  |
| `m2_dolls_exhaust__p1_tornado1-0+p1_hand1-1` | fails 2 | tolérance | 0.000200 |  |
| `m2_dolls_exhaust__p1_tornado1-1+p1_hand1-0` | clean | tolérance | 0.000141 |  |
| `m2_dolls_exhaust__p1_tornado1-2+p1_hand1-1` | fails 2 | tolérance | 0.000200 |  |
| `m2_dolls_exhaust__p1_tornado1-3+p1_hand1-0` | clean | tolérance | 0.000141 |  |
| `m2_dolls_exhaust__p1_tornado1-4+p1_hand1-1` | fails 2 | tolérance | 0.000200 |  |
| `m2_dolls_exhaust__p1_tornado1-5+p1_hand1-0` | clean | tolérance | 0.000141 |  |
| `m2_dolls_exhaust__p1_tornado1-6+p1_hand1-1` | fails 2 | tolérance | 0.000200 |  |
| `m2_dolls_exhaust__p1_tornado1-7+p1_hand1-0` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__default` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-0` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-1` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-2` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-3` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-4` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-5` | clean | tolérance | 0.000100 |  |
| `m3_protean_1__p1_tornado1-6` | clean | tolérance | 0.000141 |  |
| `m3_protean_1__p1_tornado1-7` | clean | tolérance | 0.000141 |  |
| `m4_tank_tethers_drainage__default` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-0` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-1` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-2` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-3` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-4` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-5` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-6` | clean | tolérance | 0.000100 |  |
| `m4_tank_tethers_drainage__p1_tornado2-7` | clean | tolérance | 0.000100 |  |
| `m5_throttle__default` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-0+p1_throttle_b-1` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-1+p1_throttle_b-4` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-2+p1_throttle_b-7` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-3+p1_throttle_b-2` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-4+p1_throttle_b-5` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-5+p1_throttle_b-0` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-6+p1_throttle_b-3` | clean | tolérance | 0.000000 |  |
| `m5_throttle__p1_throttle_a-7+p1_throttle_b-6` | clean | tolérance | 0.000000 |  |
| `m6_protean_2__default` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-0` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-1` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-2` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-3` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-4` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-5` | clean | tolérance | 0.000141 |  |
| `m6_protean_2__p1_tornado2-6` | clean | tolérance | 0.000224 |  |
| `m6_protean_2__p1_tornado2-7` | clean | tolérance | 0.000100 |  |
| `phase__default` | clean | tolérance | 0.000141 |  |
| `phase__p1_tornado1-0+p1_hand1-1+p1_embolus1-2+p1_tornado2-3+p1_throttle_a-4+p1_throttle…` | fails 2 | tolérance | 0.000200 |  |
| `phase__p1_tornado1-1+p1_hand1-0+p1_embolus1-0+p1_tornado2-0+p1_throttle_a-1+p1_throttle…` | clean | tolérance | 0.000141 |  |
| `phase__p1_tornado1-2+p1_hand1-1+p1_embolus1-1+p1_tornado2-5+p1_throttle_a-6+p1_throttle…` | fails 2 | tolérance | 0.000200 |  |

### P2 (`oracle/p2`, 46 journaux : 44 dans la tolérance, 2 DIFF)

| Journal | Oracle | Résultat | Écart pos. max (y) | Première divergence (cause) |
|---|---|---|---|---|
| `m1_limit_cut__default` | clean | tolérance | 0.000224 |  |
| `m1_limit_cut__p2_lc_player-0+p2_blaster_axis-1` | clean | tolérance | 0.000141 |  |
| `m1_limit_cut__p2_lc_player-1+p2_blaster_axis-0` | clean | tolérance | 0.000224 |  |
| `m1_limit_cut__p2_lc_player-2+p2_blaster_axis-3` | clean | tolérance | 0.000141 |  |
| `m1_limit_cut__p2_lc_player-3+p2_blaster_axis-2` | clean | tolérance | 0.000141 |  |
| `m1_limit_cut__p2_lc_player-4+p2_blaster_axis-1` | clean | tolérance | 0.000141 |  |
| `m1_limit_cut__p2_lc_player-5+p2_blaster_axis-0` | clean | tolérance | 0.000224 |  |
| `m1_limit_cut__p2_lc_player-6+p2_blaster_axis-3` | clean | tolérance | 0.000224 |  |
| `m1_limit_cut__p2_lc_player-7+p2_blaster_axis-2` | clean | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__default` | clean | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-0+p2_chakram_axis-1+p2_chakram_t1-2…` | clean | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-0+p2_chakram_axis-1+p2_chakram_t1-6…` | clean | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-0+p2_chakram_axis-3+p2_chakram_t1-0…` | clean | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-0+p2_chakram_axis-3+p2_chakram_t1-4…` | clean | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-1+p2_chakram_axis-0+p2_chakram_t1-1…` | fails 1 | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-1+p2_chakram_axis-0+p2_chakram_t1-5…` | fails 1 | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-1+p2_chakram_axis-2+p2_chakram_t1-3…` | fails 1 | tolérance | 0.000141 |  |
| `m2_nisi_chakrams_water_lightning_1__p2_nisi_initial-1+p2_chakram_axis-2+p2_chakram_t1-7…` | fails 1 | tolérance | 0.000141 |  |
| `m3_missiles_enumeration__default` | clean | tolérance | 0.000224 |  |
| `m3_missiles_enumeration__p2_ice_tank-0+p2_enum-1+p2_nisi_initial-0` | clean | tolérance | 0.000224 |  |
| `m3_missiles_enumeration__p2_ice_tank-0+p2_enum-3+p2_nisi_initial-0` | clean | tolérance | 0.000224 |  |
| `m3_missiles_enumeration__p2_ice_tank-0+p2_enum-5+p2_nisi_initial-0` | clean | tolérance | 0.000224 |  |
| `m3_missiles_enumeration__p2_ice_tank-1+p2_enum-0+p2_nisi_initial-1` | clean | tolérance | 0.000224 |  |
| `m3_missiles_enumeration__p2_ice_tank-1+p2_enum-2+p2_nisi_initial-1` | clean | tolérance | 0.000224 |  |
| `m3_missiles_enumeration__p2_ice_tank-1+p2_enum-4+p2_nisi_initial-1` | clean | tolérance | 0.000224 |  |
| `m4_verdict_water_lightning_2__default` | clean | tolérance | 0.000141 |  |
| `m4_verdict_water_lightning_2__p2_water2-0+p2_nisi_initial-1+p2_ot_shield-2` | fails 1 | tolérance | 0.000141 |  |
| `m4_verdict_water_lightning_2__p2_water2-1+p2_nisi_initial-0+p2_ot_shield-0` | clean | tolérance | 0.001676 |  |
| `m4_verdict_water_lightning_2__p2_water2-2+p2_nisi_initial-1+p2_ot_shield-1` | clean | tolérance | 0.000224 |  |
| `m4_verdict_water_lightning_2__p2_water2-3+p2_nisi_initial-0+p2_ot_shield-2` | fails 1 | tolérance | 0.000224 |  |
| `m4_verdict_water_lightning_2__p2_water2-4+p2_nisi_initial-1+p2_ot_shield-0` | clean | tolérance | 0.000141 |  |
| `m4_verdict_water_lightning_2__p2_water2-5+p2_nisi_initial-0+p2_ot_shield-1` | clean | tolérance | 0.000141 |  |
| `m5_3rd_pass_water_lightning_3_gavel__default` | clean | tolérance | 0.000141 |  |
| `m5_3rd_pass_water_lightning_3_gavel__p2_water3-0+p2_water4-1+p2_nisi_initial-0` | clean | tolérance | 0.001404 |  |
| `m5_3rd_pass_water_lightning_3_gavel__p2_water3-1+p2_water4-0+p2_nisi_initial-1` | clean | tolérance | 0.000141 |  |
| `m5_3rd_pass_water_lightning_3_gavel__p2_water3-2+p2_water4-5+p2_nisi_initial-0` | clean | **DIFF** | 0.118989 | position f=1632 h2 x, 2831 div. (C) |
| `m5_3rd_pass_water_lightning_3_gavel__p2_water3-3+p2_water4-4+p2_nisi_initial-1` | clean | tolérance | 0.000141 |  |
| `m5_3rd_pass_water_lightning_3_gavel__p2_water3-4+p2_water4-3+p2_nisi_initial-0` | clean | tolérance | 0.000316 |  |
| `m5_3rd_pass_water_lightning_3_gavel__p2_water3-5+p2_water4-2+p2_nisi_initial-1` | clean | tolérance | 0.000141 |  |
| `m6_after_gavel_bpog__default` | clean | tolérance | 0.000100 |  |
| `m6_after_gavel_bpog__p2_nisi_initial-0` | clean | tolérance | 0.000100 |  |
| `m6_after_gavel_bpog__p2_nisi_initial-1` | clean | tolérance | 0.000100 |  |
| `phase__combo_0_1_0_3_0_1_6_7_0_0_0_5_0_1_2` | clean | tolérance | 0.001552 |  |
| `phase__combo_1_0_1_0_1_0_5_0_1_1_1_0_1_0_1` | fails 1 | **DIFF** | 0.003008 | position f=8763 m2 z, 206 div. (C) |
| `phase__combo_2_3_0_1_0_3_4_1_0_2_0_1_2_5_0` | fails 1 | tolérance | 0.000700 |  |
| `phase__default` | clean | tolérance | 0.000283 |  |

### P3 (`oracle/p3`, 43 journaux : 42 dans la tolérance, 1 DIFF)

| Journal | Oracle | Résultat | Écart pos. max (y) | Première divergence (cause) |
|---|---|---|---|---|
| `m1_temporal_stasis__default` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-0+p3_stasis_sup-1+p3_stasis_dps-2` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-0+p3_stasis_sup-11+p3_stasis_dps-12` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-0+p3_stasis_sup-21+p3_stasis_dps-22` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-0+p3_stasis_sup-7+p3_stasis_dps-8` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-1+p3_stasis_sup-12+p3_stasis_dps-13` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-1+p3_stasis_sup-16+p3_stasis_dps-17` | clean | tolérance | 0.000100 |  |
| `m1_temporal_stasis__p3_stasis_cc-1+p3_stasis_sup-2+p3_stasis_dps-3` | clean | tolérance | 0.000141 |  |
| `m1_temporal_stasis__p3_stasis_cc-1+p3_stasis_sup-6+p3_stasis_dps-7` | clean | tolérance | 0.000100 |  |
| `m2_chastening_heat_divine_spear__default` | clean | tolérance | 0.000100 |  |
| `m3_inception__default` | clean | tolérance | 0.000141 |  |
| `m3_inception__p3_inc_alex-0+p3_inc_bj-1+p3_inc_tethers-14+p3_inc_spheres-23+p3_inc_desc…` | clean | tolérance | 0.000141 |  |
| `m3_inception__p3_inc_alex-0+p3_inc_bj-1+p3_inc_tethers-2+p3_inc_spheres-3+p3_inc_descen…` | clean | tolérance | 0.000224 |  |
| `m3_inception__p3_inc_alex-0+p3_inc_bj-1+p3_inc_tethers-20+p3_inc_spheres-9+p3_inc_desce…` | clean | tolérance | 0.000224 |  |
| `m3_inception__p3_inc_alex-0+p3_inc_bj-1+p3_inc_tethers-8+p3_inc_spheres-13+p3_inc_desce…` | clean | tolérance | 0.000224 |  |
| `m3_inception__p3_inc_alex-1+p3_inc_bj-0+p3_inc_tethers-11+p3_inc_spheres-18+p3_inc_desc…` | clean | tolérance | 0.000283 |  |
| `m3_inception__p3_inc_alex-1+p3_inc_bj-0+p3_inc_tethers-17+p3_inc_spheres-4+p3_inc_desce…` | clean | tolérance | 0.000224 |  |
| `m3_inception__p3_inc_alex-1+p3_inc_bj-0+p3_inc_tethers-23+p3_inc_spheres-14+p3_inc_desc…` | clean | **DIFF** | 0.082120 | cap f=2164 r1, 2528 div. (E) |
| `m3_inception__p3_inc_alex-1+p3_inc_bj-0+p3_inc_tethers-5+p3_inc_spheres-8+p3_inc_descen…` | clean | tolérance | 0.000300 |  |
| `m4_chastening_heat_2__default` | clean | tolérance | 0.000100 |  |
| `m5_wormhole__default` | clean | tolérance | 0.000224 |  |
| `m5_wormhole__p3_wh_bj-0+p3_wh_layout-1+p3_wh_player-0+p3_chakram_t1-5+p3_chakram_t2-6` | clean | tolérance | 0.000141 |  |
| `m5_wormhole__p3_wh_bj-0+p3_wh_layout-1+p3_wh_player-2+p3_chakram_t1-3+p3_chakram_t2-4` | clean | tolérance | 0.000141 |  |
| `m5_wormhole__p3_wh_bj-0+p3_wh_layout-1+p3_wh_player-4+p3_chakram_t1-1+p3_chakram_t2-2` | clean | tolérance | 0.000141 |  |
| `m5_wormhole__p3_wh_bj-0+p3_wh_layout-1+p3_wh_player-6+p3_chakram_t1-7+p3_chakram_t2-0` | clean | tolérance | 0.000224 |  |
| `m5_wormhole__p3_wh_bj-1+p3_wh_layout-0+p3_wh_player-1+p3_chakram_t1-4+p3_chakram_t2-5` | clean | tolérance | 0.000141 |  |
| `m5_wormhole__p3_wh_bj-1+p3_wh_layout-0+p3_wh_player-3+p3_chakram_t1-2+p3_chakram_t2-3` | clean | tolérance | 0.000141 |  |
| `m5_wormhole__p3_wh_bj-1+p3_wh_layout-0+p3_wh_player-5+p3_chakram_t1-0+p3_chakram_t2-1` | clean | tolérance | 0.000224 |  |
| `m5_wormhole__p3_wh_bj-1+p3_wh_layout-0+p3_wh_player-7+p3_chakram_t1-6+p3_chakram_t2-7` | clean | tolérance | 0.000300 |  |
| `m6_incinerating_heat_enumeration__default` | clean | tolérance | 0.000141 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-0+p3_enum-1` | clean | tolérance | 0.000100 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-1+p3_enum-0` | clean | tolérance | 0.000100 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-2+p3_enum-5` | clean | tolérance | 0.000100 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-3+p3_enum-4` | clean | tolérance | 0.000141 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-4+p3_enum-3` | clean | tolérance | 0.000100 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-5+p3_enum-2` | clean | tolérance | 0.000141 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-6+p3_enum-1` | clean | tolérance | 0.000100 |  |
| `m6_incinerating_heat_enumeration__p3_ih_target-7+p3_enum-0` | clean | tolérance | 0.000100 |  |
| `m7_mega_holy_j_storm__default` | clean | tolérance | 0.000100 |  |
| `phase__combo_0_11_12_1_0_23_20_1_2_1_8_1_6_3_0_1_2_1` | clean | tolérance | 0.000141 |  |
| `phase__combo_0_1_2_1_0_5_6_1_0_1_10_1_4_5_0_7_0_5` | clean | tolérance | 0.000141 |  |
| `phase__combo_1_6_7_0_1_14_13_0_1_0_9_0_1_4_1_0_2_0` | clean | tolérance | 0.000141 |  |
| `phase__default` | clean | tolérance | 0.000141 |  |

### P4 (`oracle/p4`, 57 journaux : 42 dans la tolérance, 15 DIFF de cap seulement)

| Journal | Oracle | Résultat | Écart pos. max (y) | Première divergence (cause) |
|---|---|---|---|---|
| `m1_final_word__default` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-0+p4_fw_dark-1+p4_fw_player-0+p4_fw_ordained-1` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-1+p4_fw_dark-4+p4_fw_player-1+p4_fw_ordained-0` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-2+p4_fw_dark-7+p4_fw_player-0+p4_fw_ordained-1` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-3+p4_fw_dark-2+p4_fw_player-1+p4_fw_ordained-0` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-4+p4_fw_dark-5+p4_fw_player-0+p4_fw_ordained-1` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-5+p4_fw_dark-0+p4_fw_player-1+p4_fw_ordained-0` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-6+p4_fw_dark-3+p4_fw_player-0+p4_fw_ordained-1` | clean | tolérance | 0.000141 |  |
| `m1_final_word__p4_fw_light-7+p4_fw_dark-6+p4_fw_player-1+p4_fw_ordained-0` | clean | tolérance | 0.000141 |  |
| `m2_optical_sight__default` | clean | **DIFF** | 0.000100 | cap f=258 t2, 128 div. (A) |
| `m2_optical_sight__p4_opt_order-0+p4_opt_t1-1+p4_opt_t2-2` | clean | tolérance | 0.000100 |  |
| `m2_optical_sight__p4_opt_order-0+p4_opt_t1-3+p4_opt_t2-4` | clean | tolérance | 0.000141 |  |
| `m2_optical_sight__p4_opt_order-0+p4_opt_t1-5+p4_opt_t2-6` | clean | tolérance | 0.000100 |  |
| `m2_optical_sight__p4_opt_order-0+p4_opt_t1-7+p4_opt_t2-0` | clean | tolérance | 0.000141 |  |
| `m2_optical_sight__p4_opt_order-1+p4_opt_t1-0+p4_opt_t2-1` | clean | **DIFF** | 0.000100 | cap f=258 t2, 128 div. (A) |
| `m2_optical_sight__p4_opt_order-1+p4_opt_t1-2+p4_opt_t2-3` | clean | **DIFF** | 0.000100 | cap f=258 t2, 128 div. (A) |
| `m2_optical_sight__p4_opt_order-1+p4_opt_t1-4+p4_opt_t2-5` | clean | **DIFF** | 0.000100 | cap f=258 t2, 128 div. (A) |
| `m2_optical_sight__p4_opt_order-1+p4_opt_t1-6+p4_opt_t2-7` | clean | **DIFF** | 0.000100 | cap f=258 t2, 128 div. (A) |
| `m3_fate_calibration__default` | clean | **DIFF** | 0.000141 | cap f=2470 r2, 25 div. (B) |
| `m3_fate_calibration__p4_alpha_ss-0+p4_alpha_def-1+p4_alpha_player-0+p4_alpha_soak-3+p4_…` | clean | tolérance | 0.000141 |  |
| `m3_fate_calibration__p4_alpha_ss-1+p4_alpha_def-4+p4_alpha_player-1+p4_alpha_soak-0+p4_…` | clean | tolérance | 0.000141 |  |
| `m3_fate_calibration__p4_alpha_ss-2+p4_alpha_def-7+p4_alpha_player-0+p4_alpha_soak-1+p4_…` | clean | **DIFF** | 0.000141 | cap f=2746 r2, 9 div. (B) |
| `m3_fate_calibration__p4_alpha_ss-3+p4_alpha_def-2+p4_alpha_player-1+p4_alpha_soak-2+p4_…` | clean | **DIFF** | 0.000141 | cap f=2494 h1, 9 div. (B) |
| `m3_fate_calibration__p4_alpha_ss-4+p4_alpha_def-5+p4_alpha_player-0+p4_alpha_soak-3+p4_…` | clean | **DIFF** | 0.000141 | cap f=2726 m2, 18 div. (B) |
| `m3_fate_calibration__p4_alpha_ss-5+p4_alpha_def-0+p4_alpha_player-1+p4_alpha_soak-0+p4_…` | clean | **DIFF** | 0.000141 | cap f=2474 t1, 18 div. (B) |
| `m3_fate_calibration__p4_alpha_ss-6+p4_alpha_def-3+p4_alpha_player-0+p4_alpha_soak-1+p4_…` | clean | **DIFF** | 0.000141 | cap f=2766 h2, 3 div. (B) |
| `m3_fate_calibration__p4_alpha_ss-7+p4_alpha_def-6+p4_alpha_player-1+p4_alpha_soak-2+p4_…` | clean | **DIFF** | 0.000141 | cap f=2473 r1, 18 div. (B) |
| `m4_ordained_capital_punishment_1__default` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_0_1_2_1_0_2_0_1_0_1` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_1_4_1_0_1_0_1_0_1_0` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_2_7_0_1_0_1_0_1_0_1` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_3_2_5_0_1_2_1_0_1_0` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_4_5_4_1_0_0_0_1_0_1` | clean | tolérance | 0.000224 |  |
| `m5_fate_calibration__combo_5_0_3_0_1_1_1_0_1_0` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_6_3_2_1_0_2_0_1_0_1` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__combo_7_6_1_0_1_0_1_0_1_0` | clean | tolérance | 0.000141 |  |
| `m5_fate_calibration__default` | clean | tolérance | 0.000141 |  |
| `m6_ordained_capital_punishment_2__default` | clean | tolérance | 0.000100 |  |
| `m7_almighty_judgment_1__default` | clean | tolérance | 0.000141 |  |
| `m7_almighty_judgment_1__p4_aj1_order-0` | clean | tolérance | 0.000141 |  |
| `m7_almighty_judgment_1__p4_aj1_order-1` | clean | tolérance | 0.000141 |  |
| `m7_almighty_judgment_1__p4_aj1_order-2` | clean | tolérance | 0.000224 |  |
| `m7_almighty_judgment_1__p4_aj1_order-3` | clean | tolérance | 0.000141 |  |
| `m7_almighty_judgment_1__p4_aj1_order-4` | clean | tolérance | 0.000141 |  |
| `m7_almighty_judgment_1__p4_aj1_order-5` | clean | tolérance | 0.000141 |  |
| `m8_almighty_judgment_2__default` | clean | tolérance | 0.000141 |  |
| `m8_almighty_judgment_2__p4_aj2_order-0` | clean | tolérance | 0.000141 |  |
| `m8_almighty_judgment_2__p4_aj2_order-1` | clean | tolérance | 0.000100 |  |
| `m8_almighty_judgment_2__p4_aj2_order-2` | clean | tolérance | 0.000141 |  |
| `m8_almighty_judgment_2__p4_aj2_order-3` | clean | tolérance | 0.000141 |  |
| `m8_almighty_judgment_2__p4_aj2_order-4` | clean | tolérance | 0.000141 |  |
| `m8_almighty_judgment_2__p4_aj2_order-5` | clean | tolérance | 0.000141 |  |
| `m9_temporal_interference_prison__default` | clean | tolérance | 0.000100 |  |
| `phase__combo_0_1_0_1_0_5_6_7_2_1_2_1_0_1_3_4_4_1_0_1_0_1_0_1_0_1` | clean | **DIFF** | 0.000141 | cap f=5775 h1, 18 div. (B) |
| `phase__combo_1_4_1_0_1_5_6_0_2_0_1_0_1_0_7_3_3_0_1_0_1_0_1_0_1_0` | clean | **DIFF** | 0.000141 | cap f=6026 h1, 9 div. (B) |
| `phase__combo_2_7_0_1_0_3_4_1_5_1_0_1_0_1_6_0_2_1_0_2_0_1_0_1_2_5` | clean | tolérance | 0.000141 |  |
| `phase__default` | clean | **DIFF** | 0.000141 | cap f=5754 r2, 18 div. (B) |

### Siège `t1` (`oracle/seat_t1/p1..p4`, 19 journaux : 18 dans la tolérance, 1 DIFF)

| Journal | Oracle | Résultat | Écart pos. max (y) | Première divergence (cause) |
|---|---|---|---|---|
| `p1/m3_protean_1__default` | clean | tolérance | 0.000141 |  |
| `p1/m5_throttle__default` | clean | tolérance | 0.000000 |  |
| `p2/m1_limit_cut__default` | clean | tolérance | 0.000224 |  |
| `p2/m3_missiles_enumeration__default` | clean | tolérance | 0.000100 |  |
| `p3/m1_temporal_stasis__default` | clean | tolérance | 0.000100 |  |
| `p3/m5_wormhole__default` | clean | tolérance | 0.000141 |  |
| `p4/m1_final_word__default` | clean | tolérance | 0.000224 |  |
| `p4/m1_final_word__p4_fw_light-1+p4_fw_dark-4+p4_fw_player-1+p4_fw_ordained-0` | clean | tolérance | 0.000141 |  |
| `p4/m2_optical_sight__p4_opt_order-0+p4_opt_t1-1+p4_opt_t2-2` | clean | tolérance | 0.000100 |  |
| `p4/m3_fate_calibration__default` | clean | **DIFF** | 0.000224 | cap f=2746 h1, 9 div. (B) |
| `p4/m3_fate_calibration__p4_alpha_ss-1+p4_alpha_def-4+p4_alpha_player-1+p4_alpha_soak-0+p4_…` | clean | tolérance | 0.000224 |  |
| `p4/m4_ordained_capital_punishment_1__default` | clean | tolérance | 0.000141 |  |
| `p4/m5_fate_calibration__combo_1_4_1_0_1_0_1_0_1_0` | clean | tolérance | 0.000500 |  |
| `p4/m5_fate_calibration__default` | clean | tolérance | 0.001118 |  |
| `p4/m6_ordained_capital_punishment_2__default` | clean | tolérance | 0.000141 |  |
| `p4/m7_almighty_judgment_1__p4_aj1_order-0` | clean | tolérance | 0.000141 |  |
| `p4/m8_almighty_judgment_2__p4_aj2_order-5` | clean | tolérance | 0.000224 |  |
| `p4/m9_temporal_interference_prison__default` | clean | tolérance | 0.000100 |  |
| `p4/phase__combo_2_7_0_1_0_3_4_1_5_1_0_1_0_1_6_0_2_1_0_2_0_1_0_1_2_5` | clean | tolérance | 0.000224 |  |

### Siège humain (`oracle/human`, 13 journaux : 11 dans la tolérance, 2 DIFF)

Godot sans `--spectate`, siège `r1` au clavier, entrées de `oracle/human/inputs/*.txt` (voir `oracle/human/README.md`) ;
« still » = aucune touche, « walk » / « exit » = marche scriptée.

| Journal | Oracle | Résultat | Écart pos. max (y) | Première divergence (cause) |
|---|---|---|---|---|
| `p1_m3_protean_1__still` | fails 8 | tolérance | 0.000141 |  |
| `p1_m5_throttle__walk` | clean | tolérance | 0.000100 |  |
| `p2_m3_missiles_enumeration__exit_s` | clean (mur listé) | **DIFF** | 36.099749 | hauteur f=296 r1, 3192 div. (D) |
| `p2_m3_missiles_enumeration__exit_sa` | fails 2 | tolérance | 0.000141 |  |
| `p2_m3_missiles_enumeration__exit_sd` | fails 2 | tolérance | 0.000100 |  |
| `p2_m3_missiles_enumeration__still` | fails 2 | tolérance | 0.000100 |  |
| `p2_m3_missiles_enumeration__walk` | fails 2 | tolérance | 0.000100 |  |
| `p3_m1_temporal_stasis__still` | fails 10 | tolérance | 0.000141 |  |
| `p3_m2_chastening_heat_divine_spear__still` | clean | tolérance | 0.000100 |  |
| `p3_m2_chastening_heat_divine_spear__walk` | clean | tolérance | 0.000100 |  |
| `p4_m2_optical_sight__still` | fails 3 | **DIFF** | 0.000100 | cap f=258 t2, 128 div. (A) |
| `p4_m4_ordained_capital_punishment_1__still` | clean | tolérance | 0.000141 |  |
| `p4_m4_ordained_capital_punishment_1__walk` | clean | tolérance | 0.000141 |  |
