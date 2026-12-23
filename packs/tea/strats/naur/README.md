# Strat NAUR de TEA : squelette à remplir

**État : squelette.** `strat.toml` déclare `base = "lpdu"` : toutes les positions, tables, listes, paramètres, étapes
déclaratives et fonctions de bot sont **héritées du strat LPDU**, clé par clé (docs/design/03-pack-format.md §3.8.1).
Ce strat se comporte donc aujourd'hui exactement comme LPDU (même journal). Aucune position NAUR n'est inventée ici.

Pour décrire le strat NAUR : ajouter dans `strat.toml` seulement les clés qui diffèrent (même nom que dans
`../lpdu/strat.toml`, même forme), et dans `bots/p<N>.rhai` seulement les fonctions qui diffèrent (même nom, même nombre
de paramètres). Tout le reste reste hérité. `xivsim-cli check packs/tea --no-run` affiche :

- `G006` (avertissement) : par phase, les clés attendues (positions, listes, étapes, fonctions) encore héritées de LPDU,
  c'est-à-dire ce qu'il reste à décrire ; une clé volontairement identique à LPDU se déclare dans `shared = [...]` de
  `[strat]` (ex. `"p1.points.BOSS_PULL"`) et n'est plus signalée ;
- `G007` (info) : par phase, le nombre de clés héritées et la liste de celles qui sont redéfinies (`overridden`) ou
  nouvelles (`new`).

Règles de résolution : un **point**, une **liste**, un **paramètre** (`sp::`) se remplace seul ; une **table** se
remplace en entier (les 8 rôles, ou la même liste `keys` / `roles`) ; les **étapes** `[[<p>.step]]` se remplacent par
valeur de `on` (toutes les étapes d'un même `on` ensemble) ; une **fonction de bot** se remplace par son nom. La
timeline propre au strat (`phases/<p>/timeline.toml`) se remplace en entier pour la phase. Les repères sont résolus
après fusion : une étape héritée qui cite `POS_PROTEAN_A` utilise la table de NAUR si elle la redéfinit.

Cadre des coordonnées : P1 est en cadre relatif (`frame = "rel"`, décalages en yalms par rapport au centre, nord
relatif en haut, tournés par `rel()` selon le nord tiré) ; P2, P3 et P4 sont en coordonnées XIV absolues
(`frame = "xiv"`, centre (100, 100)). Un strat peut changer le cadre d'une phase (`frame = ...`), mais alors toutes les
tables qu'il écrit dans cette phase sont lues dans ce cadre.

Sources à citer pour chaque valeur ajoutée (règle du projet : rien « à l'œil ») : le guide ou la diapositive NAUR,
la vidéo, ou le journal de combat ; une ligne de commentaire par clé, comme dans `../lpdu/strat.toml`.

Ce fichier est généré à partir de la structure des fichiers LPDU (fonctions de `../lpdu/bots/*.rhai`, timelines des
phases, `../lpdu/strat.toml`) ; le rattachement fonction -> mécanique suit les appels de la timeline (une fonction
rattachée à plusieurs mécaniques apparaît dans chacune).

---

## P1 : Living Liquid

Cadre : `rel`. Fichiers à compléter : `strat.toml` (section `[p1]`), `bots/p1.rhai`.

### Opening + Tornadoes 1 (`opening_tornadoes_1`, 0 s à 32 s)

- Fonctions de `bots/p1.rhai` à décrire : `drag_bosses_out`, `hand_posture`, `pull`, `tornadoes_1`
- Tables : `POS_DOLLS`, `POS_PULL`, `POS_TORNADO_BAIT`
- Points : `BOSS_PULL`, `BOSS_TORNADO_BAIT`, `HAND_PARTING`, `HAND_TORNADO_BAIT`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `TORNADO_DRAG_DELAY`

### Dolls / Exhaust (`dolls_exhaust`, 32 s à 63 s)

- Fonctions de `bots/p1.rhai` à décrire : `bosses_center`, `doll_picks`, `dolls_go`, `ranged_back`, `ranged_feed`, `tornado_wave_cast`  (valeurs de strat lues par les mécaniques : `doll_picks`)
- Tables : `POS_CENTER`, `POS_DOLLS`
- Points : `BOSS_CENTER`, `FEED_OFFSET`, `HAND_CENTER`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ARMS_LENGTH_S`, `DOLL_DPS`, `MELEE_FEEDERS`, `MELEE_FEED_TURN`, `RANGED_FEEDERS`, `RANGED_FEED_BACK_DELAY`, `RANGED_FEED_TURN`

### Protean 1 (`protean_1`, 63 s à 76 s)

- Fonctions de `bots/p1.rhai` à décrire : `protean_stack`
- Tables : `POS_P2_A`, `POS_P2_STACK`, `POS_PROTEAN_A`, `POS_PROTEAN_B`, `POS_PROTEAN_STACK`
- Points : `M1_P2_SIDESTEP`
- Étapes déclaratives (`[[p1.step]]`, remplacées par valeur de `on`) : `protean_visible_cast` -> `POS_PROTEAN_A`, `protean_visible_cast` -> `POS_P2_A`, `protean_visible_cast` -> `POS_P2_A`, `protean_invisible_a` -> `POS_PROTEAN_B`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `PROTEAN1_RETURN_DELAY`, `PROTEAN1_SPREAD_DELAY`, `PROTEAN2_M1_BACK_DELAY`, `PROTEAN2_SPREAD_DELAY`

### Tank tethers / Drainage (`tank_tethers_drainage`, 76 s à 90 s)

- Fonctions de `bots/p1.rhai` à décrire : `move_tethers`, `protean_stack`
- Tables : `POS_P2_STACK`, `POS_PROTEAN_STACK`, `POS_TETHERS`

### Throttle (`throttle`, 90 s à 101 s)

- Fonctions de `bots/p1.rhai` à décrire : `esuna_plan`, `tornadoes_2`  (valeurs de strat lues par les mécaniques : `esuna_plan`)
- Points : `BOSS_CENTER`, `HAND_CENTER`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ESUNA_FIRST_DELAY`

### Protean 2 (`protean_2`, 101 s à 113 s)

- Fonctions de `bots/p1.rhai` à décrire : `move_p2_b`, `tornado_wave_cast`
- Tables : `POS_P2_A`, `POS_P2_B`, `POS_PROTEAN_A`, `POS_PROTEAN_B`
- Points : `M1_P2_SIDESTEP`
- Étapes déclaratives (`[[p1.step]]`, remplacées par valeur de `on`) : `protean_visible_cast` -> `POS_PROTEAN_A`, `protean_visible_cast` -> `POS_P2_A`, `protean_visible_cast` -> `POS_P2_A`, `protean_invisible_a` -> `POS_PROTEAN_B`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ARMS_LENGTH_S`, `PROTEAN1_RETURN_DELAY`, `PROTEAN1_SPREAD_DELAY`, `PROTEAN2_M1_BACK_DELAY`, `PROTEAN2_SPREAD_DELAY`

### P1 : hors fenêtre de mécanique

Fonctions, tables et paramètres que le rattachement par la timeline n'a placés dans aucune mécanique ci-dessus (accrochés à toute la phase, appelés depuis les mécaniques, ou utilisés par un départ tardif `skip_to`) :

- Fonctions : `setup`, `skip_to`

## P2 : Brute Justice + Cruise Chaser

Cadre : `xiv`. Fichiers à compléter : `strat.toml` (section `[p2]`), `bots/p2.rhai`.

### Limit Cut (`limit_cut`, 0 s à 33 s)

- Fonctions de `bots/p2.rhai` à décrire : `bearing_pos`, `blassty`, `bosses_take`, `hawk_salvo`, `intermission_start`, `lc_group`, `lc_lock_pair`, `lc_positions`, `lc_spot`, `role_of_number`, `salvo_bearing`
- Tables : `P_START`
- Points : `LC_ACTIVE`, `LC_EVEN`, `LC_ODD`, `LC_WALL`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ARMS_LENGTH_S`

### Nisi + Chakrams + Water/Lightning 1 (`nisi_chakrams_water_lightning_1`, 33 s à 84 s)

- Fonctions de `bots/p2.rhai` à décrire : `bearing_pos`, `bj_north`, `bj_north_y`, `cc_south`, `cc_to_ot`, `chakram_dodge`, `move_missiles`, `mt_north`, `nisi_apply`, `nisi_pass_back`, `nisi_pass_go`, `on_bj`, `optical_back`, `ot_cleave_dodge`, `ot_south`, `rot_abs`, `spin_crusher_cast`, `spread`, `wl_light_y`, `wl_positions`, `wl_vuln_of`
- Tables : `P_CHAKRAM_DODGE`, `P_MISSILES`, `P_OPTICAL_BACK`, `P_SPREAD`
- Points : `BJ_CHAKRAM_DODGE`, `BJ_OPTICAL`, `BJ_SPREAD`, `CC_CHAKRAM_DODGE`, `CC_OPTICAL`, `CC_SPREAD`, `WL_LIGHT_2`, `WL_M1_0`, `WL_M1_1`, `WL_M2_0`, `WL_M2_1`, `WL_MT_2`, `WL_OT_1`, `WM_B`, `WM_D`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `BJ_HITBOX_Y`, `BJ_LOG_Y`, `CC_HITBOX_Y`, `CHAKRAM_CLEAR`, `LIGHT_PARTNER_Y`, `NISI_PAIRS`, `NISI_PASS_CONTACT_S`, `NISI_PASS_STOP_Y`, `NISI_SEPARATION_Y`, `OT_CLEAVE_DODGE_DEG`, `OT_CLEAVE_DODGE_DELAY`, `PLAYER_HITBOX`, `TANK_REACH_Y`, `TANK_WALL_Y`, `WATER_SOAK_TURN`, `WATER_SOAK_Y`, `WL_B_SHIFT_X`, `WL_LIGHT_ABOVE_WALL`, `WL_LIGHT_X`

### Missiles / Enumeration (`missiles_enumeration`, 84 s à 104 s)

- Fonctions de `bots/p2.rhai` à décrire : `bj_north`, `bj_north_y`, `enum_ice_resolve`, `enum_positions`, `ice_and_soakers`, `ice_spot`, `missile_command`, `move_mines`, `mt_north`, `nisi_pass_go`, `on_bj`, `ot_mine`
- Tables : `P_MINES`
- Points : `ENUM_LEFT`, `ENUM_RIGHT`, `ICE_SPOT`, `WM_D`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `BJ_HITBOX_Y`, `BJ_LOG_Y`, `ENUM_RING_TURN`, `ENUM_RING_Y`, `ENUM_ZONE_EXTRA`, `NISI_PAIRS`, `NISI_PASS_CONTACT_S`, `NISI_PASS_STOP_Y`, `TANK_REACH_Y`, `TANK_WALL_Y`

### Verdict + Water/Lightning 2 (`verdict_water_lightning_2`, 104 s à 132 s)

- Fonctions de `bots/p2.rhai` à décrire : `bearing_pos`, `bj_north_y`, `flare_positions`, `has_nisi`, `nisi_pass_3`, `nisi_pass_back`, `on_bj`, `ot_south`, `shield_cc_spot`, `walk_back`, `wl_light_y`, `wl_positions`, `wl_vuln_of`  (valeurs de strat lues par les mécaniques : `shield_cc_spot`)
- Tables : `P_FLARE`
- Points : `WL_LIGHT_2`, `WL_M1_0`, `WL_M1_1`, `WL_M2_0`, `WL_M2_1`, `WL_MT_2`, `WL_OT_1`, `WM_B`, `WM_D`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `BJ_HITBOX_Y`, `BJ_LOG_Y`, `CC_HITBOX_Y`, `FLARE_MT_STEP`, `LIGHT_PARTNER_Y`, `NISI_PAIRS`, `NISI_PASS_STOP_Y`, `PASS3_BACK_DELAY`, `PASS3_CONTACT_S`, `SHIELD_SPOT_BEARING`, `TANK_REACH_Y`, `TANK_WALL_Y`, `WATER_SOAK_TURN`, `WATER_SOAK_Y`, `WL_B_SHIFT_X`, `WL_LIGHT_ABOVE_WALL`, `WL_LIGHT_X`

### 3rd pass + Water/Lightning 3 + Gavel (`third_pass_water_lightning_3_gavel`, 124 s à 163.5 s)

- Fonctions de `bots/p2.rhai` à décrire : `bj_north_y`, `bpog_lineup`, `bpog_route`, `has_nisi`, `nisi_clear`, `nisi_pass_3`, `nisi_pass_4`, `on_bj`, `ot_south`, `pass4_retry`, `pre_bpog`, `walk_back`, `wl_light_y`, `wl_positions`, `wl_vuln_of`
- Tables : `P_PRE_BPOG`
- Points : `BJ_PRE_BPOG`, `CC_PRE_BPOG`, `WL_LIGHT_2`, `WL_M1_0`, `WL_M1_1`, `WL_M2_0`, `WL_M2_1`, `WL_MT_2`, `WL_OT_1`, `WM_B`, `WM_D`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `BJ_HITBOX_Y`, `BJ_LOG_Y`, `BPOG_CLEAR_Y`, `BPOG_END_SLACK`, `BPOG_PASS4_T`, `BPOG_ROW_SLACK`, `BPOG_SLOT`, `BPOG_SPRINT_MARGIN`, `BPOG_XS`, `BPOG_Y_HOLD`, `BPOG_Y_WAIT`, `LIGHT_PARTNER_Y`, `NISI_PASS_STOP_Y`, `PASS3_BACK_DELAY`, `PASS3_CONTACT_S`, `PASS4_CONTACT_S`, `PASS4_FALLBACK_Z`, `PASS4_RETRY_S`, `PASS4_STEP_Z`, `TANK_REACH_Y`, `TANK_WALL_Y`, `WATER_SOAK_TURN`, `WATER_SOAK_Y`, `WL_B_SHIFT_X`, `WL_LIGHT_ABOVE_WALL`, `WL_LIGHT_X`

### After Gavel (BPOG) (`after_gavel_bpog`, 163.5 s à 205.5 s)

- Fonctions de `bots/p2.rhai` à décrire : `apoc_dodge`, `move_west`, `super_jump_bait`, `wl_vuln_of`
- Tables : `APOC_DODGE`, `P_WEST`
- Points : `BJ_WEST`, `CC_WEST`, `SUPER_JUMP_BAIT`, `WEST_VULN`, `WEST_WATER`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `WEST_SHIFT_X`, `WEST_TANK_SHIFT_Z`

### P2 : hors fenêtre de mécanique

Fonctions, tables et paramètres que le rattachement par la timeline n'a placés dans aucune mécanique ci-dessus (accrochés à toute la phase, appelés depuis les mécaniques, ou utilisés par un départ tardif `skip_to`) :

- Fonctions : `first_water_spot`, `nisi_pairs`, `setup`, `skip_to`, `wl_lightning_holder`
- Tables : `P_SKIP_104`, `P_SKIP_132`
- Points : `SKIP_104_M1`, `SKIP_104_MT`
- Paramètres `sp::` : `DETOUR_EXTRA`

## P3 : Alexander Prime

Cadre : `xiv`. Fichiers à compléter : `strat.toml` (section `[p3]`), `bots/p3.rhai`.

### Temporal Stasis (`temporal_stasis`, 0 s à 26.2 s)

- Fonctions de `bots/p3.rhai` à décrire : `ring`, `stasis_debuffs`, `stasis_freeze`, `stasis_spot`, `stasis_unfreeze`, `tank_spot_dict`
- Points : `CH_MT`, `CH_OT`, `CH_PARTY`, `STASIS_AA_DPS_E`, `STASIS_AA_DPS_W`, `STASIS_AA_SUP_E`, `STASIS_AA_SUP_W`, `STASIS_BLUE_DPS_CC_E`, `STASIS_BLUE_DPS_CC_W`, `STASIS_BLUE_SUP_CC_E`, `STASIS_BLUE_SUP_CC_W`, `STASIS_GREEN_DPS`, `STASIS_GREEN_SUP`, `STASIS_NONE_DPS`, `STASIS_NONE_SUP`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `LOOK_AHEAD_Y`, `STASIS_BACK_COUNT`, `TANK_RING_Y`

### Chastening Heat / Divine Spear (`chastening_heat_divine_spear`, 26.2 s à 47 s)

- Fonctions de `bots/p3.rhai` à décrire : `alex_to_tank_spot`, `ring`, `tank_swap`, `to_mid`
- Points : `CH_MT`, `CH_MT_AFTER`, `TO_MID`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `MID_RING_Y`

### Inception (`inception`, 47 s à 116.8 s)

- Fonctions de `bots/p3.rhai` à décrire : `alex_return`, `bearing_pos`, `flare_gather`, `flare_step`, `heart_travel_bearing`, `inc`, `inc_a`, `inc_b`, `inc_box`, `inc_north`, `inc_north_spots`, `inception_formation`, `inception_mid`, `inception_split`, `post_sacrament`, `ring`, `sphere_descend`, `sphere_moves`, `spheres_force`, `spheres_spawn`, `tank_spot_dict`
- Tables : `INC_TETHER_SPOTS` (clés `W`, `E`)
- Points : `CH_MT`, `CH_OT`, `CH_PARTY`, `INC_GROUP`, `INC_GROUP_E`, `INC_H1_S`, `INC_H2_N`, `INC_MT_FLARE2`, `INC_MT_MID`, `INC_MT_WAIT`, `INC_OT_FLARE1`, `INC_OT_JUMP`, `INC_OT_MID`, `INC_TETHER_W`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `FLARE_RING_Y`, `INC_BOX_DX`, `INC_BOX_Y_FAR`, `INC_BOX_Y_NEAR`, `MID_RING_Y`, `NORTH_RING_Y`, `POST_SAC_BACK_X`, `POST_SAC_DY`, `POST_SAC_Y0`, `SPLIT_SPREAD_TURN`, `SPLIT_SPREAD_Y`, `SPLIT_Y`, `TANK_RING_Y`

### Chastening Heat 2 (`chastening_heat_2`, 116.8 s à 139 s)

- Fonctions de `bots/p3.rhai` à décrire : `ring`, `tank_swap`, `to_mid`
- Points : `CH_MT`, `CH_MT_AFTER`, `TO_MID`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `MID_RING_Y`

### Wormhole (`wormhole`, 139 s à 181 s)

- Fonctions de `bots/p3.rhai` à décrire : `after_repentance`, `bearing_pos`, `chakram_hit`, `corner`, `hole`, `ih_positions`, `jump_number`, `jump_wall_spot`, `lc3_wait`, `lc_after`, `lc_lock_pair`, `ring`, `role_of_number`, `soak`, `wh`, `wh_after_jump`, `wh_jump_north`, `wh_prespots`, `wormhole_formation`
- Tables : `WH_ACTIVE` (clés `1`, `2`, `5`, `6`), `WH_PRE` (clés `5`, `6`, `7`, `8`)
- Points : `LC3_LAYOUT1_WAIT`
- Listes : `WH_WAIT_E`, `WH_WAIT_W`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ARMS_LENGTH_S`, `IH_RING_Y`, `JUMP_HOLE_MARGIN`, `JUMP_STEPS`, `JUMP_WALL_Y`, `LC3_WAIT_DELAY`, `WH_CORNER_JUMP`, `WH_CORNER_OTHER`, `WH_RING_Y`, `WH_SOAK_D`

### Incinerating Heat / Enumeration (`incinerating_heat_enumeration`, 181 s à 191.5 s)

- Fonctions de `bots/p3.rhai` à décrire : `enum_positions`, `ring`, `uptime`
- Points : `ENUM_E`, `ENUM_W`
- Listes : `ENUM_OUT`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ENUM_STACK_DZ`, `MID_RING_Y`

### Mega Holy / J Storm (`mega_holy_j_storm`, 191.5 s à 277.8 s)

- Fonctions de `bots/p3.rhai` à décrire : `ring`, `summon`
- Points : `SUMMON_STACK`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `MID_RING_Y`

### P3 : hors fenêtre de mécanique

Fonctions, tables et paramètres que le rattachement par la timeline n'a placés dans aucune mécanique ci-dessus (accrochés à toute la phase, appelés depuis les mécaniques, ou utilisés par un départ tardif `skip_to`) :

- Fonctions : `on_tick`, `setup`, `skip_to`
- Tables : `P_START`
- Paramètres `sp::` : `SKIP3_RING_Y`

## P4 : Perfect Alexander

Cadre : `xiv`. Fichiers à compléter : `strat.toml` (section `[p4]`), `bots/p4.rhai`.

### Final Word (`final_word`, 0 s à 36 s)

- Fonctions de `bots/p4.rhai` à décrire : `fw_positions`, `ordained_prep`, `start_jiggle`
- Points : `FW_DB`, `FW_FOLLOW`, `FW_LB`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `FW_FOLLOW_RING_Y`, `FW_FOLLOW_TURN`, `JIGGLE_TAIL_S`, `JIGGLE_Y`

### Optical Sight (`optical_sight`, 36 s à 55 s)

- Fonctions de `bots/p4.rhai` à décrire : `cluster`, `optical_cast`, `optical_spread_spots`, `optical_stack_spots`
- Points : `OPT_STACK_E`, `OPT_STACK_W`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `OPT_CLOCK`, `OPT_CLOCK_ORDER`, `OPT_FLEX_E`, `OPT_FLEX_W`, `OPT_GROUP_E`, `OPT_GROUP_W`, `OPT_SPREAD_Y`, `OPT_STACK_RING_Y`

### Fate Calibration α (`fate_calibration_alpha`, 55 s à 104 s)

- Fonctions de `bots/p4.rhai` à décrire : `alpha_ord_prep`, `alpha_positions`, `alpha_spawn`, `alpha_spots`, `post_positions`, `post_spots`
- Tables : `P_POST` (clés `h1`, `h2`, `m1`, `m2`, `r1`, `r2`)
- Points : `TANK_EAST`, `TANK_FRONT`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `ALPHA_DEF_Y`, `ALPHA_FAR_STEP_Y`, `ALPHA_FAR_Y`, `ALPHA_JIGGLE_Y`, `ALPHA_SIDE_Y`, `JIGGLE_TAIL_S`

### Ordained Capital Punishment 1 (`ordained_capital_punishment_1`, 104 s à 129 s)

- Fonctions de `bots/p4.rhai` à décrire : `beta_pre_positions`, `ocp_cast`, `ocp_hit`, `op_target`  (valeurs de strat lues par les mécaniques : `op_target`)
- Tables : `P_BETA_PRE`
- Points : `TANK_EAST`, `TANK_SHARE`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `OP_TARGET`

### Fate Calibration β (`fate_calibration_beta`, 129 s à 206 s)

- Fonctions de `bots/p4.rhai` à décrire : `beta_donut_positions`, `beta_first_spots`, `beta_march`, `beta_optical_positions`, `beta_role_of`, `beta_spawn`, `cluster`, `first_spots`, `post_positions`, `post_spots`
- Tables : `BETA_SPREAD` (clés `1`, `3`, `5`, `7`, `4`), `P_POST` (clés `h1`, `h2`, `m1`, `m2`, `r1`, `r2`)
- Points : `BETA_DARK_STACK`, `BETA_DB`, `BETA_LB`, `BETA_LIGHT_STACK`, `BETA_S_WALL`, `TANK_EAST`, `TANK_FRONT`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `BETA_CORNER_SIDE_Y`, `BETA_CORNER_Y`, `BETA_STACK_RING_Y`, `DONUT_IN_Y`, `DONUT_RING_Y`

### Ordained Capital Punishment 2 (`ordained_capital_punishment_2`, 206 s à 228 s)

- Fonctions de `bots/p4.rhai` à décrire : `aj_wait`, `cluster`, `ocp_cast`, `ocp_hit`, `op_target`  (valeurs de strat lues par les mécaniques : `op_target`)
- Points : `AJ_WAIT`, `TANK_EAST`, `TANK_SHARE`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `AJ_WAIT_RING_Y`, `OP_TARGET`

### Almighty Judgment 1 (`almighty_judgment_1`, 228 s à 271 s)

- Fonctions de `bots/p4.rhai` à décrire : `aj_cell`, `aj_leg2`, `aj_marker`, `aj_plan`, `aj_to_b`, `aj_wait`, `aj_waypoint`, `cluster`, `ocp_cast`, `ocp_hit`, `op_target`, `post_positions`, `post_spots`, `seg_dist`  (valeurs de strat lues par les mécaniques : `op_target`)
- Tables : `P_POST` (clés `h1`, `h2`, `m1`, `m2`, `r1`, `r2`)
- Points : `AJ_MARKER_1`, `AJ_MARKER_4`, `AJ_MARKER_S`, `AJ_WAIT`, `TANK_EAST`, `TANK_FRONT`, `TANK_SHARE`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `AJ_MARGIN_Y`, `AJ_PACK_Y`, `AJ_WAIT_RING_Y`, `AJ_WAYPOINT_MAX_Y`, `AJ_WAYPOINT_STEP_Y`, `BOT_SPEED_Y`, `OP_TARGET`

### Almighty Judgment 2 (`almighty_judgment_2`, 271 s à 297 s)

- Fonctions de `bots/p4.rhai` à décrire : `aj_cell`, `aj_leg2`, `aj_marker`, `aj_plan`, `aj_to_b`, `aj_waypoint`, `cluster`, `seg_dist`
- Points : `AJ_MARKER_1`, `AJ_MARKER_4`, `AJ_MARKER_S`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `AJ_MARGIN_Y`, `AJ_PACK_Y`, `AJ_WAYPOINT_MAX_Y`, `AJ_WAYPOINT_STEP_Y`, `BOT_SPEED_Y`

### Temporal Interference / Prison (`temporal_interference_prison`, 297 s à 353 s)

- Fonctions de `bots/p4.rhai` à décrire : `prison_positions`, `prison_spot`  (valeurs de strat lues par les mécaniques : `prison_spot`)
- Tables : `PRISON_SPOTS` (clés `t1`, `t2`, `h1`, `h2`, `m1`, `r1`, `r2`)
- Points : `PRISON_M2`
- Paramètres `sp::` lus (délais, rayons ; à ne redéfinir que s'ils diffèrent) : `PRISON_ORDER`

### P4 : hors fenêtre de mécanique

Fonctions, tables et paramètres que le rattachement par la timeline n'a placés dans aucune mécanique ci-dessus (accrochés à toute la phase, appelés depuis les mécaniques, ou utilisés par un départ tardif `skip_to`) :

- Fonctions : `beta_first_spot_table`, `ocp_target`, `on_tick`, `setup`, `skip_to`, `update_follow`, `update_jiggle`
- Tables : `P_START`
- Points : `FW_SKIP_FOLLOW`
- Paramètres `sp::` : `FOLLOW_EVERY_S`, `FOLLOW_GAP_Y`, `FOLLOW_KEEP_Y`, `OCP_TARGET`
