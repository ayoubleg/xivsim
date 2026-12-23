// P3 Alexander Prime: bosses, start states, shared helpers and the per-tick hook.
// Source: tea_p3_seq.gd (P3) of Waju-Sims, branch tea; the Heavy zones of tea_p3_slow_zones.gd (SZ) are in
// mechanics/spheres.rhai. Bot placements of the same functions: strats/<s>/bots/p3.rhai.
// Godot dictionaries iterated in insertion order keep that order in an explicit key array (02 §9 rule 3):
// stasis_order for `stasis_debuff`, inc_debuff_order for `inc_debuff`, sphere_keys for `_spheres`.

// P3:488-543 (teleport_all(P_START) of P3:538 is the strat's setup(); the --debug-p3 print of P3:539-542 is debug
// output only).
fn setup() {
    weather(p::WEATHER, 0.0);
    // P3:489-491 lockon_controller.pre_load: display only.
    // Temporal Stasis: each debuff on 1 support + 1 DPS [Log, LPDU] (P3:492-498).
    this.stasis_cc_east = choice("p3_stasis_cc") == 0;                        // P3:493
    let sp = choice_items("p3_stasis_sup");                                   // P3:494 _perms(SUP_ROLE_KEYS)[choice]
    let dp = choice_items("p3_stasis_dps");                                   // P3:495 _perms(DPS_ROLE_KEYS)[choice]
    this.stasis_debuff = #{};                                                 // P3:203
    this.stasis_order = [];
    for i in 0..4 {                                                           // P3:496-498 (insertion order sp0, dp0, sp1 ...)
        this.stasis_debuff[sp[i]] = p::STASIS_KINDS[i];
        this.stasis_order.push(sp[i]);
        this.stasis_debuff[dp[i]] = p::STASIS_KINDS[i];
        this.stasis_order.push(dp[i]);
    }
    // Inception (P3:499-518)
    this.inc_alex_south = choice("p3_inc_alex") == 1;                         // P3:500
    this.inc_bj_east = choice("p3_inc_bj") == 1;                              // P3:501 choice_or(.., 2, 0)
    this.inc_tethered = choice_items("p3_inc_tethers");                       // P3:502 _combos(ROLE_KEYS, 4)[choice]
    let sph = choice_items("p3_inc_spheres");                                 // P3:503
    this.inc_sphere_of = #{};                                                 // P3:207
    for i in 0..4 {                                                           // P3:504-505
        this.inc_sphere_of[this.inc_tethered[i]] = sph[i];
    }
    this.inc_crystals = [];                                                   // P3:506 ROLE_KEYS minus the tethered
    for r in roles() {
        if !(r in this.inc_tethered) { this.inc_crystals.push(r); }
    }
    this.heart_bearing = p::HEART_FIRST_DEG + p::HEART_STEP_DEG * choice("p3_heart_dir");   // P3:507
    this.inc_descend = choice("p3_inc_descend");                              // P3:508
    // Inception debuffs [TB step 13, Log] (P3:509-518): RO on 1 tank + 1 DPS, SS and AA on the other DPS.
    let tank = p::TANKS[choice("p3_inc_tank")];                               // P3:511
    let dps = choice_items("p3_inc_dps");                                     // P3:512 _inc_dps_options()[choice]
    this.inc_debuff = #{};                                                    // P3:211
    this.inc_debuff_order = [];
    this.set_inc_debuff(tank, "ro");                                          // P3:513
    this.set_inc_debuff(dps[0], "ro");                                        // P3:514
    this.set_inc_debuff(dps[1], "ss");                                        // P3:515
    for r in p::DPS {                                                         // P3:516-518
        if !(r in this.inc_debuff) { this.set_inc_debuff(r, "aa"); }
    }
    // Wormhole (P3:519-531)
    this.wh_bj_ne = choice("p3_wh_bj") == 1;                                  // P3:520
    this.wh_layout = choice("p3_wh_layout");                                  // P3:521
    // P3:522-531 numbers: a permutation of 1..8 over the eight roles, from three choices (the four roles with 1 to 4, then
    // the numbers of each group in role order); no role is the player's.
    let low = choice_items("p3_wh_low");
    let low_n = choice_items("p3_wh_low_order");
    let high_n = choice_items("p3_wh_high_order");
    this.lc_number = #{};                                                     // P3:214
    let li = 0;
    let hi = 0;
    for r in roles() {                                                        // P3:530-531 (insertion order = ROLE_KEYS)
        if low.contains(r) {
            this.lc_number[r] = parse_int(low_n[li]);
            li += 1;
        } else {
            this.lc_number[r] = parse_int(high_n[hi]);
            hi += 1;
        }
    }
    this.ih_target = roles()[choice("p3_ih_target")];                         // P3:532
    this.enum_holders = p::ENUM_PAIRS[choice("p3_enum")];                     // P3:533-534
    // Session state of P3:217-227, P3:775, P3:837, P3:1625, P3:1724.
    this.frozen = false;                                                      // P3:217
    this.slow_zones_on = false;                                               // P3:219 `_slow_zones != null`
    this.sz_zones = [];                                                       // SZ:19
    this.sz_slowed = #{};                                                     // SZ:20
    this.sz_next = 0;                                                         // SZ:22
    this.spheres = #{};                                                       // P3:220
    this.sphere_keys = [];
    this.sphere_spots = [];                                                   // P3:221
    this.sphere_done = [];                                                    // roles whose sphere went off (read by the strat, P3:1043)
    this.flare_hits = 0;                                                      // P3:222
    this.hearts_burst = 0;                                                    // R24: crystals the True Heart has touched and set off
    this.alpha_targets = [];                                                  // P3:223
    this.apoc_hit = #{};                                                      // P3:224
    this.oob = #{};                                                           // P3:225
    this.lc_markers = #{};                                                    // P3:226
    this.chakrams = [];                                                       // P3:227
    this.odd_facing = 0.0;                                                    // P3:1625
    this.ray_locked = false;                                                  // P3:1724
    this.apoc_preview_end = 0.0;                                              // end of the Apocalyptic Ray preview (P3:1723)
    spawn_npc("alex", p::ALEX_STASIS, 180.0);                                 // P3:536
    // User ruling 2026-12-02 (R6): the MT holds Alexander's aggro (LPDU, Chastening Heat: the MT holds Alex). It follows
    // the MT unless it casts or a scripted move (npc_goto of the strat, teleports of the timeline) is under way; it
    // has no holder while it is untargetable (Inception, Summon Alexander).
    set_aggro("alex", "t1");
    set_stationary("alex", true);   // Temporal Stasis: it stays on its cast spot until the MT pulls it (alex_to_tank_spot)
    lock_facing("alex", true);      // Retain the Stasis bearing until Alexander begins following the MT.
    set_targetable("alex", false);  // R22: untargetable until 26.72 (timeline `alex_targetable`), replay 23.12.50 op 373 0x36
    this.spawn_stasis_robots();                                               // P3:537
}

// P3:509-518 `inc_debuff[role] = kind`, keeping the dictionary insertion order.
fn set_inc_debuff(role, kind) {
    if !(role in this.inc_debuff) { this.inc_debuff_order.push(role); }
    this.inc_debuff[role] = kind;
}

// P3:545-549: BJ / CC at centre +- 6 y; which one is east is random [BM][Log].
fn spawn_stasis_robots() {
    let cc_x = if this.stasis_cc_east { 100.0 + p::STASIS_ROBOT_DX } else { 100.0 - p::STASIS_ROBOT_DX };   // 106 / 94
    spawn_npc("bj", v(200.0 - cc_x, 100.0), 180.0);
    spawn_npc("cc", v(cc_x, 100.0), 180.0);
    this.robots_untargetable();
}

// R22: Brute Justice / Cruise Chaser of the Stasis, Inception and Wormhole parts are never targetable: no op 373 0x36 = 1
// on them between 297.86 and 514.02 s of the replay 23.12.50 (the two adds of Divine Judgment get it, see `adds_targetable`).
fn robots_untargetable() {
    for key in ["bj", "cc"] {
        if exists(key) { set_targetable(key, false); clear_aggro(key); }
    }
}

// R22 / replay 23.12.50 op 373 0x36 = 1 on Alexander Prime (see the comment of the timeline's first `alex_targetable`).
fn alex_targetable() {
    if exists("alex") {
        set_targetable("alex", true);
        set_aggro("alex", "t1");                                              // R6: the MT takes it (it stays put while `stationary`)
    }
}

fn alex_untargetable() {
    if exists("alex") {
        set_targetable("alex", false);
        clear_aggro("alex");                                                  // R6: untargetable, nobody holds it
    }
}

// R22 / replay op 681 = 0 (hidden) at 474.80 (CC) and 477.81 (BJ) = 183.44 / 186.45: the Wormhole pair is gone before the
// Mega Holy.
fn pair_show() {
    for key in ["bj", "cc"] {
        if exists(key) { set_visible(key, true); }
    }
}

fn cc_leave() { this.robot_leave("cc"); }
fn bj_leave() { this.robot_leave("bj"); }

fn robot_leave(key) {
    if exists(key) {
        untether(key, #{ silent: true });
        remove_npc(key);
    }
}

// R22 / replay op 373 0x36 = 0 on the two adds of Divine Judgment (535.04 and 553.77 = 243.68 / 262.41).
fn cc_untargetable() {
    if exists("cc") { set_targetable("cc", false); }
}

fn bj_untargetable() {
    if exists("bj") { set_targetable("bj", false); }
}

// Godot start index of a [[start]] key (timeline.toml order), kept so each branch below reads as P3:552-579.
// (Not `index_of(start)`: Rhai's `index_of` with a string argument calls the script function of that name as a
// predicate, and "inception_debuffs" is one.)
fn start_index(start) {
    let keys = ["temporal_stasis", "chastening_heat_1", "inception", "inception_flarethrowers", "inception_debuffs",
                "chastening_heat_2", "wormhole", "incinerating_heat_enumeration", "mega_holy_j_storm"];
    for i in 0..keys.len() {
        if keys[i] == start { return i; }
    }
    -1
}

// P3:552-579 (the teleport_all of each branch is the strat's skip_to()).
fn skip_to(start) {
    let index = this.start_index(start);
    this.robots_leave();                                                      // P3:553
    if index > 0 {                                                           // R6: the stasis hold is over
        set_stationary("alex", false);
        lock_facing("alex", false);
    }
    // R22: targetable from 26.72, not during Inception (56.57 - 116.18) nor from the Wormhole to 189.79 (timeline).
    if index > 0 { set_targetable("alex", !(index == 3 || index == 4 || index == 7)); }
    if index == 1 || index == 5 {                                             // P3:556-559
        teleport("alex", p::ALEX_TANK);
        set_bearing("alex", 0.0);
    } else if index == 2 || index == 6 {                                      // P3:560-562
        teleport("alex", p::ALEX_TANK);
    } else if index == 3 || index == 4 {                                      // P3:563-569
        this.place_inception_npcs();
        this.spawn_heart_late();
        clear_aggro("alex");                                                  // R6: as in inception_formation
    } else if index == 7 {                                                    // P3:570-575
        // R22: Alexander is still on the south edge during the enumerations (replay 23.12.50), not in the middle.
        teleport("alex", p::ALEX_WORMHOLE);
        set_bearing("alex", 0.0);
        set_stationary("alex", true);
        lock_facing("alex", true);
        clear_aggro("alex");
        spawn_npc("bj", p::SKIP7_BJ, 180.0);
        this.robots_untargetable();
        this.ih_cast();
    } else if index == 8 {                                                    // P3:576-579
        teleport("alex", center());
        set_bearing("alex", 0.0);
        set_aggro("alex", "t1");
    }
}

// --- Helpers (P3:582-689) ---

// P3:610-611
fn bearing_pos(bearing, dist_y) {
    center() + bearing_dir(bearing) * dist_y
}

// P3:596-597 Inception frame "Alex north, BJ west" -> real case.
fn inc(p) {
    v(if this.inc_bj_east { 200.0 - p.x } else { p.x }, if this.inc_alex_south { 200.0 - p.z } else { p.z })
}

// P3:601-602 Inception frame "Alex north" (only the Alex side matters).
fn inc_a(p) {
    v(p.x, if this.inc_alex_south { 200.0 - p.z } else { p.z })
}

// P3:633-634 role -> display name is role_ref(role) in texts.

// P3:641-642
fn raidwide(aid) {
    effect("alex", aid, roles());
}

// P3:654-657: full line through `origin` (both directions) along `bearing`.
fn in_line(q, origin, bearing, len_y, width_y) {
    let from = origin - bearing_dir(bearing) * len_y;
    in_rect(q, from, bearing, 2.0 * len_y, width_y)
}

// P3:660-662
fn in_cross(q, origin, bearing) {
    in_line(q, origin, bearing, p::CROSS_LEN, 2.0 * p::CROSS_HALF_W)
        || in_line(q, origin, bearing + 90.0, p::CROSS_LEN, 2.0 * p::CROSS_HALF_W)
}

// P3:665-667
fn show_cross(origin, bearing, life, color) {
    for i in 0..4 {
        show_rect(origin, bearing + 90.0 * i, p::CROSS_ARM_DRAW, 2.0 * p::CROSS_HALF_W, life, color);
    }
}

// P3:670-672
fn remove_status_if(role, status) {
    if has_status(role, status) { remove_status(role, status); }
}

// P3:1464-1468
fn role_of_number(n) {
    for role in roles() {                                                     // lc_number insertion order = ROLE_KEYS
        if this.lc_number[role] == n { return role; }
    }
    "t1"
}

// Last element of roles_by_distance (GDScript `[-1]`).
fn farthest_from(at) {
    let l = roles_by_distance(at);
    l[l.len() - 1]
}

// Vuln maps of hit() (P3:625-630): "phys_vuln" 17 s (SID 695), "fire_vuln" 6 s (SID 2098).
fn phys_vuln() { #{ vuln: "phys_vuln", secs: p::PHYS_VULN_S } }
fn fire_vuln() { #{ vuln: "fire_vuln", secs: p::FIRE_VULN_S } }

// P3:868-872
fn robots_leave() {
    for key in ["bj", "cc"] {
        // tether_controller.remove_tether(npcs[key]) emits no tether_removed (P3:871; the Divine Judgment tethers of
        // P3:2002-2003 go away silently at 251.6 s).
        if exists(key) { untether(key, #{ silent: true }); }
        remove_npc(key);
    }
}

// P3:675-688 `_process`, after the generic per-frame work of SEQ:166-174 (01 §2.5 step 7), in the source order.
fn on_tick() {
    this.update_spheres();                                                    // P3:679 (mechanics/spheres.rhai)
    if this.slow_zones_on {                                                   // P3:680-681
        this.slow_zones_update(now());
    }
    // P3:682-688 leaving the arena (the death wall only reports to the fail list): counted, printed, not listed.
    for role in roles() {
        if !(role in this.oob) && dist(pos(role), center()) > 20.0 {
            this.oob[role] = true;
            count_death(role, t("tea-p3-console-left-arena", #{ who: role_ref(role) }));
        }
    }
}

// --- Casts and simple events ---

// P3:693-694
fn p3_start() {
    set_bearing("alex", 180.0);
}

// P3:699-701
fn creator_yell() {
    yell("alex", t("tea-p3-yell-creator"));
}

// P3:750-751
fn weather_stasis_on() {
    weather(p::WEATHER_STASIS, p::WEATHER_TRANSITION_S);
}

fn weather_stasis_off() {
    weather(p::WEATHER, p::WEATHER_TRANSITION_S);
}

// P3:750-751
fn stasis_cast() {
    cast("alex", ids::AID_TEMPORAL_STASIS, 8.0);
    after(p::WEATHER_STASIS_ON_S, "weather_stasis_on");
    after(p::WEATHER_STASIS_OFF_S, "weather_stasis_off");
    // User ruling R18 (2026-12-03, docs/night/user-rulings.md): the time stops. Players cannot move, the level's
    // animations and VFX, its tethers and every actor but the three below hold still; Alexander Prime, Brute Justice and
    // Cruise Chaser keep moving and playing their VFX. The window is the replays' (docs/tech/decor-re/stasis-freeze.md,
    // the decor orders of op 334, the same in 4 replays): from the start of the cast + 9.07 s (replay 307.93 s, cast
    // 298.86 s) to + 18.05 s (replay 316.91 s). They are the two `stasis_cast` orders of decor.toml, which keep the
    // level's timelines in step. The debuff that holds the players in game is not identified (the id is not read yet):
    // the status of `stasis_freeze` is the sim's.
    time_stop(9.07, 18.05, ["alex", "bj", "cc"]);
}

// P3:754-755
fn stasis_effect() {
    effect("alex", ids::AID_TEMPORAL_STASIS);
}

// P3:927-928
fn inception_formation_cast() {
    cast("alex", ids::AID_INCEPTION_FORMATION, 4.0);
}

// P3:956-957
fn cc_18545() {
    effect("cc", ids::AID_CC_18545);
}

// P3:1052-1053
fn judgment_crystal_cast() {
    cast("alex", ids::AID_JUDGMENT_CRYSTAL, 3.0);
}

// P3:1172-1173
fn effect_19023() {
    effect("alex", ids::AID_19023);
}

// P3:1223-1224
fn inception_cast() {
    cast("alex", ids::AID_INCEPTION, 5.0);
}

// P3:1355-1356
fn super_jump_cast() {
    cast("bj", ids::AID_SUPER_JUMP, 3.9);
}

// P3:1418-1419
fn wormhole_formation_cast() {
    cast("alex", ids::AID_WORMHOLE_FORMATION, 4.0);
}

// P3:1438-1439
fn limit_cut_cast() {
    cast("cc", ids::AID_LIMIT_CUT_P3, 2.0, #{ bar: false });
}

// P3:1442-1443
fn link_up_cast() {
    cast("bj", ids::AID_LINK_UP, 3.0, #{ bar: false });
}

// P3:1446-1447
fn void_cast() {
    cast("alex", ids::AID_VOID_OF_REPENTANCE, 3.0);
}

// P3:1548-1549
fn wh_super_jump_cast() {
    cast("bj", ids::AID_SUPER_JUMP, 3.9);
}

// P3:1694-1697
fn sacrament_wh_cast() {
    cast("alex", ids::AID_SACRAMENT_WORMHOLE, 6.0);
    this.show_cross(pos("alex"), face("alex"), p::SACRAMENT_WH_SHOW_S, "p3_sacrament_cast");
}

// P3:1891-1892
fn missile_command_cast() {
    cast("bj", ids::AID_MISSILE_COMMAND, 3.0, #{ bar: false });
}

// P3:1961-1962
fn mega_holy_cast() {
    cast("alex", ids::AID_MEGA_HOLY, 4.0);
}

// P3:1965-1966
fn summon_cast() {
    cast("alex", ids::AID_SUMMON_ALEXANDER, 3.0);
}

// P3:1987-1990: after the Wormhole Alex comes back to the middle [tester 22/11].
fn alex_center() {
    teleport("alex", center());
    set_bearing("alex", 0.0);
    set_stationary("alex", false);                                            // R6: back to its aggro holder
    lock_facing("alex", false);
}

// P3:1993-1994
fn j_storm() {
    effect("bj", ids::AID_J_STORM, roles());
}

// P3:1997-2003
fn divine_judgment_cast() {
    // R22 / replay 23.12.50 op 373 0x36 = 1 at 514.02 (Alexander, CC) and 514.99 (BJ) = 222.66 / 223.63 (the cast starts
    // at 514.15 = 222.79): back and targetable for the rest of the phase, and the two adds with it.
    set_targetable("alex", true);                                             // (no aggro: Alexander holds its spot, as before)
    for key in ["bj", "cc"] {
        if exists(key) { set_targetable(key, true); }
    }
    cast("alex", ids::AID_DIVINE_JUDGMENT, 74.7);
    cast("cc", ids::AID_ETERNAL_DARKNESS, 24.7, #{ bar: false });
    for key in ["bj", "cc"] {
        tether(key, "alex", ids::TETHER_SPHERE);
    }
}

// P3:2006-2010 (`cast_bar.clear_casts()` drops the 75 s cast bar: display only, the cast bar is the client's).
fn divine_judgment_success() {
    effect("alex", ids::AID_DIVINE_JUDGMENT_SUCCESS, roles());
}

// P3:2013-2014
fn cast_19034() {
    cast("alex", ids::AID_19034, 4.7, #{ bar: false });
}

// P3:2017-2020
fn down_for_the_count() {
    for role in roles() {
        add_status(role, "down_for_the_count", 57.0);
    }
}
