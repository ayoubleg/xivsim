// P4 Perfect Alexander: choices, boss, shared helpers and the per-frame hook. Source: tea_p4_seq.gd (P4) of
// Waju-Sims, branch tea. Bot placements of the same functions: strats/<s>/bots/p4.rhai.
// Godot dictionaries iterated in insertion order keep that order in an explicit key array (02 §9 rule 3):
// fw_order_keys / alpha_order / beta_order for `fw`, `alpha`, `beta` (fixed keys first, then the dealt ones, P4:563-569),
// roam_order for `_roam` (spawn order, P4:1031-1050), prison_order for `_prison_status`.

// P4:499-510 (lockon_controller.pre_load P4:500 is display only; teleport_all(P_START) of P4:505 is the strat's setup();
// the --debug-p4 print of P4:506-510 is debug output only).
fn weather_fate_on() {
    weather(p::WEATHER_FATE, p::WEATHER_TRANSITION_S);
}

fn weather_fate_off() {
    weather(p::WEATHER, p::WEATHER_TRANSITION_S);
}

fn setup() {
    weather(p::WEATHER, p::WEATHER_TRANSITION_S);                             // replay: 71 -> 108 at the start of P4, 1.0 s
    this.roll_choices();                                                      // P4:501
    // Session state of P4:261-284 not set by roll_choices, P4:691-695, P4:1027-1028.
    this.beta_end = #{};                                                      // P4:277 (debug only: read by --debug-p4 prints)
    this.jump_landing = #{};                                                  // P4:280 clone index -> landing
    this.proj_text = #{};                                                     // P4:281 role -> revealed words
    this.opt_markers = [];                                                    // P4:282 [marker key, role]
    this.beta_tethers = [];                                                   // P4:283 [source, target]
    this.prison_status = #{};                                                 // P4:284
    this.prison_order = [];
    this.last_pos = #{};                                                      // P4:691 role -> [x, y, z] (yalms)
    this.speed = #{};                                                         // P4:692 role -> smoothed speed y/s
    this.roam = #{};                                                          // P4:1027 role -> #{ dest, speed?, pause_until? }
    this.roam_order = [];
    this.proj_frozen = #{};                                                   // alpha: role -> true, projection frozen, actor still on the ground until its Remove
    this.roam_pre = #{};                                                      // projection position before this frame's step (read by the strat's follow, P4:1196-1201)
    spawn_npc("pa", p::BOSS_POS, 0.0);                                        // P4:502-504 (spawn bearing 0, set_bearing(0.0))
    // User ruling 2026-12-02 (R6): the MT holds Perfect Alexander's aggro (the tankbusters and Inexorable Gravity
    // aim at t1; the tanks of the LPDU strat stand inside its 10.8 y hitbox, so it never has to walk).
    set_aggro("pa", "t1");
}

// P4:513-550 _roll_choices, in the source order (the order of the draws).
fn roll_choices() {
    // Final Word: 1 light beacon, 1 dark beacon, 3 light + 3 dark followers [Tb step 3, Log] (P4:515-516).
    let b = two_roles("p4_fw_light", "p4_fw_dark");
    let fixed = #{};
    fixed[b[0]] = "lb";
    fixed[b[1]] = "db";
    let d = deal(fixed, [b[0], b[1]], "p4_fw_light_followers", "lf", "df");
    this.fw = d[0];
    this.fw_keys = d[1];
    this.fw_order = if choice("p4_fw_ordained") == 0 { ["stillness", "motion"] } else { ["motion", "stillness"] };   // P4:517
    // Optical Sight: one of each, the 2nd is the opposite of the 1st [Tb step 5] (P4:519).
    this.opt_order = if choice("p4_opt_order") == 0 { ["stack", "spread"] } else { ["spread", "stack"] };
    let t = two_roles("p4_opt_t1", "p4_opt_t2");                              // P4:520
    // The stack markers land on 1 light + 1 dark player (Final Word colours) [user 22/11]: the 2nd target moves to the
    // next player of the other colour when both have the same (P4:521-530).
    let fw = this.fw;
    if is_light(fw, t[0]) == is_light(fw, t[1]) {
        let rs = roles();
        let k = rs.index_of(t[1]);
        for n in 0..8 {
            let r = rs[(k + n) % 8];
            if is_light(fw, r) != is_light(fw, t[0]) {
                t[1] = r;
                break;
            }
        }
    }
    this.opt_targets = t;
    // Fate alpha: 1 Shared Sentence, 1 Defamation, 3 Aggravated Assault, 3 nothing [spec] (P4:532-533).
    let a = two_roles("p4_alpha_ss", "p4_alpha_def");
    let fixed_a = #{};
    fixed_a[a[0]] = "ss";
    fixed_a[a[1]] = "def";
    let da = deal(fixed_a, [a[0], a[1]], "p4_alpha_assault", "aa", "none");
    this.alpha = da[0];
    this.alpha_order = da[1];
    this.alpha_soak = choice("p4_alpha_soak");                                // P4:534 choice_or(.., 4, 0)
    this.alpha_safe = 1 + choice("p4_alpha_safe");                            // P4:535 index into CLONES
    this.alpha_ord = [["motion", "stillness"][choice("p4_alpha_ord1")], ["motion", "stillness"][choice("p4_alpha_ord2")]];   // P4:536
    // Fate beta: projection indices 0..7 (even dark, odd light) [spec, cactbot] (P4:538-539).
    let bb = two_roles("p4_beta_db", "p4_beta_lb");
    let fixed_b = #{};
    fixed_b[bb[0]] = 0;
    fixed_b[bb[1]] = 1;
    let db = deal_beta(fixed_b, [bb[0], bb[1]]);
    this.beta = db[0];
    this.beta_order = db[1];
    this.beta_stack = choice("p4_beta_mech") == 1;                            // P4:540
    this.beta_nnw_jumps = choice("p4_beta_jumper") == 1;                      // P4:541
    this.beta_donut = choice("p4_beta_donut");                                // P4:542
    this.beta_light_west = choice("p4_beta_light_arrow") == 0;                // P4:543
    // The tether / tap outcomes are mechanic choices (default: the march breaks both pairs and the tap kills, user 30/11)
    // (P4:544-548).
    this.beta_short_holds = choice("p4_beta_short") == 1;                     // choice_or(.., 2, 0)
    this.beta_long_holds = choice("p4_beta_long") == 1;                       // choice_or(.., 2, 0)
    this.beta_tap_kills = choice("p4_beta_tap") == 0;                         // choice_or(.., 2, 0)
    this.aj_orders = [p::AJ_ORDERS[choice("p4_aj1_order")], p::AJ_ORDERS[choice("p4_aj2_order")]];   // P4:550
    this.ig_target = "";   // Set by each Irresistible Grace cast, never inherited across phase entries.
}

// P4:523 `fw[r] in ["lb", "lf"]`
fn is_light(fw, r) {
    fw[r] == "lb" || fw[r] == "lf"
}

// P4:553-559 _two_roles: two distinct roles from two role choices (the 2nd moves to the NEXT role if both are equal;
// P4's own rule, not SEQ's _two_random_roles).
fn two_roles(key_a, key_b) {
    let a = choice(key_a);
    let b = choice(key_b);
    if b == a {
        b = (b + 1) % 8;
    }
    [roles()[a], roles()[b]]
}

// The roles not in `fixed`, in role order (the six players who are not beacons / not marked).
fn others_of(fixed) {
    let others = [];
    for r in roles() {
        if !(r in fixed) { others.push(r); }
    }
    others
}

// P4:562-579 _deal: deals `label_a` to three of the roles not in `fixed` and `label_b` to the three others. The choice
// `key` holds the ranks (1 to 6, role order, the fixed roles left out) of the three that get `label_a`; no role is the
// player's. Returns [table, key order] (Godot dictionary insertion order: the fixed keys, then the others in ROLE_KEYS order).
fn deal(fixed, fixed_keys, key, label_a, label_b) {
    let out = fixed;
    let others = others_of(fixed);
    let ranks = choice_items(key);
    for i in 0..others.len() {
        out[others[i]] = if ranks.contains((i + 1).to_string()) { label_a } else { label_b };
    }
    [out, fixed_keys + others]
}

// P4:538-539: the projection indices 2 to 7 of the six roles not in `fixed`. p4_beta_light_ranks gives the ranks (1 to 6,
// role order) of the three light ones (odd indices 3, 5, 7), the three others are dark (2, 4, 6); p4_beta_light_kinds /
// p4_beta_dark_kinds give, for the indices (3, 5, 7) / (2, 4, 6) in that order, the rank (1 to 3, role order) among the
// lights / the darks of the role that holds it. Same return as `deal`.
fn deal_beta(fixed, fixed_keys) {
    let out = fixed;
    let others = others_of(fixed);
    let ranks = choice_items("p4_beta_light_ranks");
    let lights = [];
    let darks = [];
    for i in 0..others.len() {
        if ranks.contains((i + 1).to_string()) { lights.push(others[i]); } else { darks.push(others[i]); }
        out[others[i]] = 0;                                                   // keeps the insertion order (role order)
    }
    let light_kinds = choice_items("p4_beta_light_kinds");
    let dark_kinds = choice_items("p4_beta_dark_kinds");
    for k in 0..3 {
        out[lights[parse_int(light_kinds[k]) - 1]] = 3 + 2 * k;
        out[darks[parse_int(dark_kinds[k]) - 1]] = 2 + 2 * k;
    }
    [out, fixed_keys + others]
}

// P4:603-606 teardown (only reached when a full pull chains past P4, which never happens: P4 is the last phase).
// `tether_controller.remove_all_tethers()` emits no event; the engine's phase teardown removes what is left.
fn on_teardown() {
    this.clear_markers();
}

// --- Helpers (P4:609-686) ---

// P4:604-605, P4:683-686
fn clear_markers() {
    for m in this.opt_markers {
        clear_marker(m[1], m[0]);
    }
    this.opt_markers = [];
}

// P4:1604-1608 _role_with: the first key (insertion order) whose value is `label`.
fn role_with(table, keys, label) {
    for r in keys {
        if table[r] == label { return r; }
    }
    ""
}

// P4:1732-1733
fn beta_role(idx) {
    role_with(this.beta, this.beta_order, idx)
}

// P4:1736-1737 _proj(idx): the projection key of slot `idx`, "" when it is gone.
fn proj(idx) {
    let r = role_with(this.beta, this.beta_order, idx);
    if r != "" && exists("proj_" + r) { "proj_" + r } else { "" }
}

// P4:654-658 in_cross: two infinite bands of half-width `half_w` + the player hitbox (P4's own test).
fn in_cross(q, origin, bearing, half_w) {
    let fwd = bearing_dir(bearing);
    let rel = q - origin;
    let side = v(-fwd.z, fwd.x);
    let w = half_w + p::PLAYER_HITBOX_Y;
    rel.dot(side).abs() <= w || rel.dot(fwd).abs() <= w
}

// P4:661-663 show_cross: 4 rects of 45 y.
fn show_cross(origin, bearing, half_w, life, color) {
    for k in 0..4 {
        show_rect(origin, bearing + 90.0 * k, p::CROSS_ARM_DRAW, 2.0 * half_w, life, color);
    }
}

// P4:634-635 _alive()
fn alive_roles() {
    let out = [];
    for r in roles() {
        if alive(r) { out.push(r); }
    }
    out
}

// P4:666-667
fn boss_visible(on) {
    // R23 point 5: no op 681 (presence) packet exists for Perfect Alexander (c0aa) at its absences in replay 23.12.50 (the only one
    // is a "spawn" at 630.7; the op 681 = 0 packets of that replay are the Brute Justice / Cruise Chaser pair, the clones and the
    // Liquid Hand): the game keeps it drawn and only makes it untargetable (op 373 0x36 = 0), so it is no longer hidden here
    // (P4:666-667 did set_visible(on)).
    // R22: untargetable while it is away. Replay `2026.12.02 23.12.50`, op 373 category 0x36 on Perfect Alexander (c0aa): 0
    // at 721.73 and 809.53, 1 at 630.01, 735.92 and 835.69 = P4 time 92.36 / 180.16 / 0.64 / 106.55 / 206.32 (Final Word
    // cast 640.17 = 10.8), i.e. Fate Calibration start (696.67 / 771.52) + 25.06 / 38.01 and + 39.25 / 64.17; this
    // function runs at 92.67 / 107.0 / 180.7 / 207.0 (0.1 to 0.7 s later than the replay).
    set_targetable("pa", on);
    set_stationary("pa", !on);                                                // R6: a hidden boss does not walk
}

// P4:670-671
fn phase_start() {
    set_visible("pa", true);
}

// --- Per-frame hook (P4:698-711; no anim.is_playing() guard: it keeps running after the end, sim-core-spec) ---

// P4:698-710, after the generic per-frame work of SEQ:166-174 (01 §2.5 step 7). `_update_jiggle` (P4:709) is the
// strat's on_tick (it only moves bots, and runs right after this hook in the same tick); `_update_roam` (P4:710) is
// split: the projection steps here, the bots' follow in the strat's on_tick from `roam_pre` (the projection position
// the follow of P4:1199-1201 reads, before its own step of P4:1202-1210).
fn on_tick() {
    let dt = dt();
    for role in roles() {
        // 3D: a jump counts as moving (Ordained Motion / Stillness) [tester 22/11] (P4:703-708).
        let q = pos(role);
        let y = height(role);
        if role in this.last_pos {
            let l = this.last_pos[role];
            let dx = q.x - l[0];
            let dy = y - l[1];
            let dz = q.z - l[2];
            let inst = (dx * dx + dy * dy + dz * dz).sqrt() / dt;
            let old = if role in this.speed { this.speed[role] } else { 0.0 };
            let w = dt * p::SPEED_SMOOTH;
            if w > 1.0 { w = 1.0; }
            this.speed[role] = old + (inst - old) * w;                         // lerpf(speed, inst, minf(1.0, delta * 8.0))
        }
        this.last_pos[role] = [q.x, y, q.z];
    }
    this.update_roam(dt);                                                     // P4:710 (mechanics/projections.rhai)
}

// P4:743-744
fn is_moving(role) {
    let s = if role in this.speed { this.speed[role] } else { 0.0 };
    s > p::MOVING_Y_S
}

// P4:747-756 Ordained Motion: be moving when the cast resolves; Stillness: be still [BM StayMove].
fn ordained_resolve(kind, what_key) {
    for role in this.alive_roles() {
        let moving = this.is_moving(role);
        let ok = if kind == "motion" { moving } else { !moving };
        let aid = if kind == "motion" {
            if ok { ids::AID_MOTION_OK } else { ids::AID_MOTION_FAIL }
        } else {
            if ok { ids::AID_STILL_OK } else { ids::AID_STILL_FAIL }
        };
        effect("pa", aid, [role]);
        if !ok {
            kill(role, t("tea-p4-death-ordained", #{
                who: role_ref(role),
                verb: t(if kind == "motion" { "tea-p4-word-stood-still" } else { "tea-p4-word-moved" }),
                what: t(what_key),
                order: t(if kind == "motion" { "tea-p4-ordained-motion" } else { "tea-p4-ordained-stillness" }),
            }));
        }
    }
}

// --- Forced march (P4:759-821) ---

// P4:775-797 _march: forced walk to `dest` at MARCH_SPEED_Y, bots and player alike (`sliding`, moves held and replayed
// at the end: the P4 `move` override of P4:713-719 is the engine's hold of slide_to). `_walk_anim` (P4:783) faces the
// way it goes; `_jiggle.erase` (P4:778) never meets a live jiggle (the marches start 3.9 s / 50 s after the last one
// ends) and is not reproduced.
fn march(role, dest) {
    let from = pos(role);
    let dur = dist_f32(from, dest) / p::MARCH_SPEED_Y;                       // P4:782 dist_y: float32 Vector2.distance_to
    if dur < p::MARCH_MIN_S { dur = p::MARCH_MIN_S; }
    if (dest - from).length() > 0.01 / 2.3 {                                  // P4:769 dir.length() > 0.01 (sim units)
        face_toward(role, dest);                                              // P4:771 model.basis = Basis.looking_at(dir)
    }
    slide_to(role, dest, dur, "march_done", [role, dest]);                    // P4:784-785
}

// P4:786-797 the tween's end (sliding off, at_target, velocity 0 and the held move are the engine's).
fn march_done(role, dest) {
    if dist(dest, center()) > p::MARCH_OUT_Y {                                // P4:792 dest.length() > yl(20.0)
        kill(role, t("tea-p4-death-marched-out", #{ who: role_ref(role) }));
    }
}

// P4:800-821 Final Word rules [BM P4ForcedMarchDebuffs]: light followers walk 20 y to the light beacon (stop on it if
// closer) and must start >= 18 y away; dark followers walk 20 y away from the dark beacon and must start <= 5 y from it.
// Beacons do not move [Déduit]. Distances and destinations in Godot float32 (dist_y, Vector2 arithmetic on xv() points):
// the march duration dist / 4 decides the frame it ends (ORA p4/m5: the dark nothing, 20 y, ended one frame late).
fn forced_march(kinds, light_beacon, dark_beacon) {
    let lb = pos(light_beacon);
    let db = pos(dark_beacon);
    for role in roles() {
        let q = pos(role);
        let k = kinds[role];
        if k == "lf" {
            let d = dist_f32(q, lb);
            if d < p::MIN_LIGHT_Y {                                           // P4:811-813
                effect("pa", ids::AID_DIVINE_RETRIBUTION, [role]);
                kill(role, t("tea-p4-death-march-light", #{ who: role_ref(role), dist: num(d, 1), min: num(p::MIN_LIGHT_Y, 0) }));
            }
            let len = if p::MARCH_Y < d { p::MARCH_Y } else { d };
            this.march(role, offset_f32(q, q, lb, len));                      // P4:814 p + (lb - p).normalized() * yl(..)
        } else if k == "df" {
            let d = dist_f32(q, db);
            if d > p::MAX_DARK_Y {                                            // P4:817-819
                effect("pa", ids::AID_DIVINE_RETRIBUTION, [role]);
                kill(role, t("tea-p4-death-march-dark", #{ who: role_ref(role), dist: num(d, 1), max: num(p::MAX_DARK_Y, 0) }));
            }
            let dest = if d > 0.01 {                                          // P4:820-821
                offset_f32(q, db, q, p::MARCH_Y)
            } else {
                offset_f32(q, v(0.0, 0.0), v(0.0, -1.0), p::MARCH_Y)          // Vector2(0, -1): north
            };
            this.march(role, dest);
        }
    }
}

// --- Casts and simple events ---

// P4:987-988
fn fp_prepare() {
    effect("pa", ids::AID_FP_PREPARE);
}

// P4:1652-1654
fn remove_clones() {
    for i in 0..4 {
        remove_npc("clone" + i);
    }
}
