// P2 Brute Justice + Cruise Chaser: bosses, start states, shared helpers and the per-tick hooks.
// Source: tea_p2_seq.gd (P2) of Waju-Sims, branch tea. Bot placements of the same functions: strats/<s>/bots/p2.rhai.
// Godot dictionaries iterated in insertion order keep that order in an explicit key array (02 §9 rule 3):
// nisi_order for `nisi`, judgment_order for `judgment`.

// P2:328-365 (the detour_extra of P2:357 and the party placement of P2:365 are the strat's setup()).
fn setup() {
    // P2:329-330 lockon_controller.pre_load: display only.
    // P2:331-341 Limit Cut numbers: the player's number can be forced, the rest is shuffled.
    let numbers = roll_shuffle("p2_lc_numbers", [1, 2, 3, 4, 5, 6, 7, 8]);   // P2:332-333
    let forced = choice("p2_lc_player") + 1;                                  // P2:334
    let idx = numbers.index_of(forced);                                       // P2:335
    let my_idx = roles().index_of(focus_role());                              // P2:336 Global.player_role_key
    if idx >= 0 && my_idx >= 0 {                                              // P2:337-339
        numbers[idx] = numbers[my_idx];
        numbers[my_idx] = forced;
    }
    this.lc_number = #{};                                                     // P2:140
    for i in 0..8 {                                                           // P2:340-341 (insertion order = ROLE_KEYS)
        this.lc_number[roles()[i]] = numbers[i];
    }
    this.blaster_start = p::AXIS_BEARING[choice("p2_blaster_axis")];          // P2:342
    this.nisi_on_dps = choice("p2_nisi_initial") == 0;                       // P2:343
    this.chakram_bearing = p::AXIS_BEARING[choice("p2_chakram_axis")];        // P2:344
    this.chakram_targets = two_random_roles("p2_chakram_t1", "p2_chakram_t2");   // P2:345
    this.ice_tank = p::ICE_TANKS[choice("p2_ice_tank")];                      // P2:346
    this.enum_holders = p::ENUM_PAIRS[choice("p2_enum")];                     // P2:347-348
    // P2:349-354: the 1st set is drawn (lightning first, then water: dictionary literal order). Who holds the
    // Lightning of the later sets is the strat's (P2:352-354 "[Log, LPDU]", 02 §3.4 strat -> mechanics channel).
    let lightning0 = p::LIGHTNING_DPS[choice("p2_lightning_dps")];            // P2:350
    let water0 = p::WATER_HEALERS[choice("p2_water_healer")];                 // P2:351
    this.wl_sets = [#{ lightning: lightning0, water: water0 }];
    for k in 1..4 {                                                           // P2:352-354
        this.wl_sets.push(#{ lightning: strat_value("wl_lightning_holder", [k, water0]) });
    }
    // Session state of P2:139-159 (the strat's own state lives in the strat set).
    this.lc_hits = 0;                                                         // P2:142
    this.nisi = #{};                                                          // P2:146 role -> #{ letter, end }
    this.nisi_order = [];                                                     // insertion order of P2:146
    this.judgment = #{};                                                      // P2:147 role -> letter
    this.judgment_order = [];                                                 // insertion order of P2:147
    this.chakram_aims = [];                                                   // P2:150 [npc key, aim]
    this.hawk_spots = [];                                                     // P2:152
    this.missile_spots = [];                                                  // P2:153
    this.mine_spots = [];                                                     // P2:154
    this.gaol_alive = false;                                                  // P2:157
    this.wl_vuln = #{};                                                       // P2:158 role -> #{ water: until, lightning: until }
    this.ot_dodges = true;                                                    // P2:1138 (read by the strat, see spin_crusher_cast)
    this.double_reported = #{};                                               // P2:833
    this.rage_reported = #{};                                                 // P2:1742
    this.rage_exempt = #{};                                                   // P2:1743
    spawn_npc("bj", v(94.0, 100.0), 90.0);                                    // P2:358
    spawn_npc("cc", v(104.0, 100.0), 270.0);                                  // P2:359
    // P2:360-362: untargetable during the Limit Cut intermission, until they take the tanks [Déduit].
    set_targetable("bj", false);
    set_targetable("cc", false);
    follow("bj", "t1", 999.0);                                                // P2:363
    follow("cc", "t2", 999.0);                                                // P2:364
}

// Godot start index of a [[start]] key (timeline.toml order), kept so each branch below reads as P2:368-461.
fn start_index(start) {
    ["limit_cut", "bosses", "chakrams", "wl_1", "missiles", "verdict", "wl_3", "gavel", "after_gavel",
     "before_pass_3"].index_of(start)
}

// P2:368-461 (the boss teleports, separation and party teleports of P2:384-389, P2:392-393, P2:396-447, P2:452 are
// the strat's skip_to()).
fn skip_to(start) {
    let index = this.start_index(start);
    if now() >= p::J_KICK_T { weather(p::WEATHER, 0.0); }                     // a start after the J Kick: already changed
    // P2:372-379: starting right at the end of the Limit Cut (33 s) the bosses become targetable a moment after.
    set_targetable("bj", index != 1);
    set_targetable("cc", index != 1);
    if index != 1 { this.grab_aggro(); }
    if index == 1 {
        // R22: the J-Kick is at 30.17 and the bosses turn targetable 3.0 s later (33.17); this start is at 33.0.
        after(p::J_KICK_T + p::BOSSES_TARGETABLE_DELAY - now(), "bosses_targetable");   // P2:376-379
    }
    // P2:380-383: starting after the Verdict line, report it as said earlier.
    let t0 = now();                                                           // = start_points()[index][1] (SEQ:132)
    if t0 > p::FINAL_JUDGMENT_YELL_T {
        this.final_judgment_yell_ago(t0 - p::FINAL_JUDGMENT_YELL_T);
    }
    this.skip_wl_vulns();                                                     // P2:390
    this.lc_hits = 8;                                                         // P2:391
    if index == 2 {
        // Starting at the Chakrams (50 s) skips the initial Nisi entry of 46.1 s: apply it here (no Godot counterpart
        // gave it, so the party reached the 1st pass with no Nisi and the Gavel check failed 8 times).
        this.apply_initial_nisi();
    }
    if index == 3 {                                                           // P2:397-400
        this.apply_initial_nisi();
        this.wl_apply(0);
    } else if index == 4 {                                                    // P2:401-407
        let d = strat_value("first_water_spot", []);
        this.spawn_tornado(0, d);
        this.wl_sets[0].water_pos = d;                                        // P2:405
        this.skip_nisi_after_pass(1);
        this.wl_apply(1);
    } else if index == 5 {                                                    // P2:408-430
        this.spawn_tornado(0, strat_value("first_water_spot", []));          // P2:427
        this.freeze_tornado(0);                                               // P2:428
        this.skip_nisi_after_pass(2);                                         // P2:429
        this.wl_apply(1);                                                     // P2:430
    } else if index == 6 {                                                    // P2:431-436
        this.freeze_tornado(0);
        this.wl_apply(2);
        this.assign_judgments();
        this.skip_nisi_after_pass3();
    } else if index == 7 {                                                    // P2:437-445
        this.freeze_tornado(0);
        this.assign_judgments();
        // Assume the 3rd pass was done: the receiving side holds its judgment letter.
        let on_dps = this.nisi_on_dps;
        for role in this.judgment_order {                                     // P2:442 (dict order)
            if (role in p::DPS) != on_dps {
                this.set_nisi(role, this.judgment[role], p::NISI_HOLD_UNTIL_7);
            }
        }
        this.refresh_nisi_icons();                                            // P2:445
    } else if index == 8 {                                                    // P2:446-449
        this.wl_apply(3);
        this.cleanse_lightning(3);                                            // a perfect BPOG cleansed it [user 22/11]
    } else if index == 9 {                                                    // P2:450-461
        this.freeze_tornado(0);
        this.wl_apply(2);
        this.assign_judgments();
        let initial = if this.nisi_on_dps { p::DPS } else { p::SUP };         // P2:456
        let letters = roll_shuffle("p2_nisi_letters", [0, 1, 2, 3]);          // P2:457-458
        for i in 0..4 {
            this.set_nisi(initial[i], letters[i], p::NISI_PASS_2_T + p::NISI_S);   // P2:459-460 101.8 + NISI_S
        }
        this.refresh_nisi_icons();
    }
}

// P2:376-379 (timer body)
fn bosses_targetable() {
    if exists("bj") { set_targetable("bj", true); }
    if exists("cc") { set_targetable("cc", true); }
    this.grab_aggro();
}

// User ruling 2026-12-02 (R6): a targetable boss follows the tank that holds its aggro (P2:363-364 follow(..., 999)
// only turned them). LPDU: the MT holds Brute Justice, the OT holds Cruise Chaser. They take the tanks when they become
// targetable (end of the Limit Cut intermission); before that they are untargetable and placed by the timeline.
fn grab_aggro() {
    if exists("bj") { set_aggro("bj", "t1"); }
    if exists("cc") { set_aggro("cc", "t2"); }
}

// P2:466-475: late start after the 3rd pass (125.6 s).
fn skip_nisi_after_pass3() {
    let initial = if this.nisi_on_dps { p::DPS } else { p::SUP };
    let letters = roll_shuffle("p2_nisi_letters", [0, 1, 2, 3]);              // P2:468-469
    for i in 0..4 {
        this.set_nisi(initial[i], letters[i], p::NISI_PASS_2_T + p::NISI_S);   // P2:470-471
    }
    for role in this.judgment_order {                                         // P2:472 (dict order)
        if !(role in initial) {
            this.set_nisi(role, this.judgment[role], p::NISI_PASS_3_T + p::NISI_S);   // P2:473-474
        }
    }
    this.refresh_nisi_icons();
}

// P2:478-495: Nisi state right after pass n (1 or 2), partners sharing letters. The pairs are the strat's (NISI_PARTNER,
// P2:97 "LPDU Nisi partners"), in the source dictionary order.
fn skip_nisi_after_pass(n) {
    let letters = roll_shuffle("p2_nisi_letters", [0, 1, 2, 3]);              // P2:480-481
    let pass_time = if n == 1 { p::NISI_PASS_1_T } else { p::NISI_PASS_2_T };   // P2:483
    let i = 0;
    for pair in strat_value("nisi_pairs", []) {                              // P2:484
        let dps = pair[0];
        let sup = pair[1];                                                    // P2:485
        let receiver_is_dps = this.nisi_on_dps == (n == 2);                   // P2:486
        let holder = if receiver_is_dps { dps } else { sup };                 // P2:487
        this.set_nisi(holder, letters[i], pass_time + p::NISI_S);             // P2:488
        if n == 2 {                                                           // P2:489-493
            let other = if holder == dps { sup } else { dps };
            this.set_nisi(other, letters[i], p::NISI_PASS_1_T + p::NISI_S);
        }
        i += 1;
    }
    this.refresh_nisi_icons();
}

// `nisi[role] = {"letter": l, "until": u}` keeping the dictionary insertion order (`until` is a Rhai keyword: the
// field is `end`).
fn set_nisi(role, letter, end) {
    if !(role in this.nisi) { this.nisi_order.push(role); }
    this.nisi[role] = #{ letter: letter, end: end };
}

// --- Helpers (P2:498-520) ---

// P2:511-512
fn bearing_pos(bearing, dist_y) {
    center() + bearing_dir(bearing) * dist_y
}

// Godot angle_difference(from, to) in degrees: the signed difference in (-180, 180].
fn angle_difference(from, to) {
    let d = fmod(to - from, 360.0);
    fmod(2.0 * d, 360.0) - d
}

// fposmod for floats
fn fmod(x, m) {
    let r = x % m;
    if r < 0.0 { r + m } else { r }
}

// P2:519-520
fn raidwide(aid) {
    effect("bj", aid, roles());
}

// P2:634-638
fn role_of_number(n) {
    for role in roles() {                                                     // lc_number insertion order = ROLE_KEYS
        if this.lc_number[role] == n { return role; }
    }
    "t1"
}

// P2:781-782
fn has_nisi(role) {
    role in this.nisi && this.nisi[role].end > now()
}

// P2:911-912
fn wl_vuln_of(role, kind) {
    if !(role in this.wl_vuln) { return false; }
    let m = this.wl_vuln[role];
    kind in m && m[kind] > now()
}

// Message key of a Nisi letter (LETTERS P2:61).
fn letter_key(l) {
    `tea-p2-letter-${l}`
}

// P2:734-735
fn whirlwind_cast() {
    cast("cc", ids::AID_WHIRLWIND, 4.0);
}

// P2:852-853
fn link_up_cast() {
    cast("bj", ids::AID_LINK_UP, 3.0, #{ bar: false });
}

// P2:1068-1069
fn optical_sight() {
    cast("cc", ids::AID_OPTICAL_SIGHT, 2.0);
}

// P2:1094-1095
fn photon_cast() {
    cast("cc", ids::AID_PHOTON, 3.0);
}

// P2:1151-1153 (the npc_goto of P2:1153 is the strat's missile_command())
fn missile_command() {
    cast("bj", ids::AID_MISSILE_COMMAND, 3.0);
}

// P2:1327-1328
fn verdict_cast() {
    cast("bj", ids::AID_VERDICT, 4.0);
}

// P2:1333-1336 (timeline entry without argument)
fn final_judgment_yell() {
    this.final_judgment_yell_ago(0.0);
}

// P2:1335-1336: `ago` = said that many seconds before now (late start, P2:382-383).
fn final_judgment_yell_ago(ago) {
    yell("cc", t("tea-p2-yell-final-judgment"), ago);
}

// P2:1375-1376
fn flarethrower_cast() {
    cast("bj", ids::AID_FLARETHROWER, 3.9);
}

// P2:1379-1380
fn limit_cut_cc() {
    cast("cc", ids::AID_LIMIT_CUT, 2.0, #{ bar: false });
}

// P2:1579-1581
fn propeller_cast() {
    cast("cc", ids::AID_PROPELLER, 6.0);
}

// P2:1584-1585
fn gavel_cast() {
    cast("bj", ids::AID_GAVEL, 5.0, #{ bar: false });
}

// P2:1661-1662
fn drp_cast() {
    cast("bj", ids::AID_DRP, 4.0);
}

// P2:1680-1681
fn super_jump_cast() {
    cast("bj", ids::AID_SUPER_JUMP, 3.9);
}

// User ruling R22 (docs/night/user-rulings.md) + replay `2026.12.02 23.12.50`, op 373 category 0x36 = targetable 1 / 0:
// Cruise Chaser goes to 0 at 280.86 s of the replay, Brute Justice at 291.41 s (the replay's P2 time 0 is 95.06 s: its
// Whirlwind cast starts at 133.41 = the pack's 38.35). A boss that reached 1 HP is untargetable and nobody holds it.
fn cc_untargetable() {
    if exists("cc") { set_targetable("cc", false); clear_aggro("cc"); }
}

// R23 (end of P2): Final Sentence (BJ, 18518) and Eternal Darkness (CC, 18490), 8.0 s each [BM] (cactbot 4856 / 483A).
fn bj_enrage_cast() {
    if exists("bj") { cast("bj", ids::AID_FINAL_SENTENCE, 8.0); }
}

fn cc_enrage_cast() {
    if exists("cc") { cast("cc", ids::AID_ETERNAL_DARKNESS_P2, 8.0); }
}

fn bj_untargetable() {
    if exists("bj") { set_targetable("bj", false); clear_aggro("bj"); }
}

// P2:1727-1728
fn phase_end() {
    weather(p::WEATHER_END, p::WEATHER_TRANSITION_S);
    lock_facing("bj", false);
}

// P2:1731-1736 `_process`, after the generic per-frame work of SEQ:166-174 (01 §2.5 step 7), in the source order.
fn on_tick() {
    if now() > p::NISI_CHECK_FROM {                                           // P2:1733
        this.nisi_contact_tick();                                             // P2:1734 (mechanics/nisi.rhai)
    }
    this.rage_touch_tick();                                                   // P2:1736 (mechanics/water_lightning.rhai)
}
