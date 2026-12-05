// P2: King Thordan (AS Scenarios/Dsr/P2Thordan, BM2 DSW2 Phase2Thordan). State, spawns, helpers, enrage and kill.
// Sources: AS = AsuMech DsrP2ThordanScenario.cs / DsrP2ThordanState.cs ("[AS Sc:N]" / "[AS St:N]"), BM2 = BossMod DSW2 (P2*.cs), LPDU sheet and P2 video
// transcript (the sheet wins). See timeline.toml, params.toml and docs/tech/dsr-p2.md. Bearings are compass degrees from the centre (0 = north).

fn setup() {
    // ---- choices (the random elements of the game, exposed in choices.toml) ----
    // Strength of the Ward [AS St:69-91]
    this.t_b = choice("p2_thordan_bearing") * 45.0;                 // bearing where Thordan lands (second half of Strength); the paladins stand at +120 / +240
    this.safe_line = choice("p2_safe_line") * 45.0;                 // 0/45/90/135: the line no knight dashes along; its letter waymark is at this bearing
    let bits = choice("p2_dash_ends");                              // bit i = the dasher on the i-th other line starts on the far end
    let lines = [];
    for l in [0.0, 45.0, 90.0, 135.0] {
        if l != this.safe_line {
            lines.push(l);
        }
    }
    this.dash_b = [];
    for i in 0..3 {
        let end = (bits / [1, 2, 4][i]) % 2;
        this.dash_b.push(lines[i] + 180.0 * end);                   // bearing of the dasher's start (radius DASH_R); it charges across the centre
    }
    this.g_b = choice("p2_guerrique") * 90.0;                       // Guerrique on a cardinal, radius GUERRIQUE_R
    this.defam = choice_items("p2_defamations");                    // the three non-tanks with the Skyward Leap lock-on
    this.stackers = [];
    for r in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        if !this.defam.contains(r) {
            this.stackers.push(r);
        }
    }
    this.stack_target = this.stackers[choice("p2_stack_target")];   // Dragon's Rage stack, one of the three others
    let pair = [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]][choice("p2_bash_holders")];
    this.bash_h = [this.stackers[pair[0]], this.stackers[pair[1]]]; // [AS St:82] the two non-tanks Adelphel / Janlenoux tether first
    // Sanctity of the Ward [AS St:84-91]
    this.sgn = if choice("p2_sanctity_dir") == 0 { 1.0 } else { -1.0 };   // +1: Adelphel starts east, the knights charge clockwise
    this.dk_b = 45.0 + 90.0 * choice("p2_dk_bearing");              // bearing of the Dark Knight (Zephirin), radius DARK_KNIGHT_R
    this.st_b = choice("p2_sanctity_thordan") * 45.0;               // Thordan (gaze) at radius SANCTITY_THORDAN_R
    this.eye_b = norm(this.st_b + 45.0 * (1 + choice("p2_eye_offset")));   // the eye at radius EYE_R
    this.swords = choice_items("p2_swords");                        // [one sword, two swords]: the first and second Sacred Sever targets
    this.away = [];                                                 // LPDU sheet: G1 away from the Dark Knight, G2 towards; one sword -> away, two swords -> towards,
    this.behind = [];                                               // a player who changes side swaps with its role partner
    let g1 = ["t1", "h1", "m1", "r1"];
    let g2 = ["t2", "h2", "m2", "r2"];
    for i in 0..4 {
        let swap = this.swords[1] == g1[i] || this.swords[0] == g2[i];
        if swap {
            this.away.push(g2[i]);
            this.behind.push(g1[i]);
        } else {
            this.away.push(g1[i]);
            this.behind.push(g2[i]);
        }
    }
    // Meteors [AS St:93-102]: two supports or two DPS get the Prey
    this.meteors = if choice("p2_meteor_class") == 0 { choice_items("p2_meteor_supports") } else { choice_items("p2_meteor_dps") };
    this.towers1 = build_towers1();                      // [[bearing, radius], ...] first Sanctity towers [AS St:134-148]
    // Broad Swing [AS Sc:1285, St:104]
    this.swing_face = [0.0, 0.0];
    this.swing_rf = [choice("p2_swing_dir_1") == 0, choice("p2_swing_dir_2") == 0];   // true = right first
    // ---- state of the running mechanics ----
    this.mercy = [];                // [[role, bearing]] snapshot of the cones
    this.mercy_origin = center();
    this.puddles = [];              // Dimensional Collapse portals (Vec2)
    this.towers = [];               // Strength towers (Vec2)
    this.leap_at = [];              // positions of the Skyward Leap circles
    this.bash_len = [0.0, 0.0];
    this.tw1 = [];                  // first Sanctity towers (Vec2)
    this.tw2 = [];                  // second Sanctity towers (Vec2)
    this.fire_c = [];               // fire puddle centres (Vec2)
    this.ice_c = [];                // ice puddle centres (Vec2)
    this.bled = [];                 // roles that stood in a puddle
    this.sev_t = #{};               // role -> time of its last Sacred Sever
    this.comets = [];               // comet positions (Vec2)
    this.kb_until = -1.0;           // until then a player is flying (no puddle check)
    this.gaze_srcs = [];            // Dragon's Gaze sources (Vec2)

    weather(p::WEATHER, 0.0);       // [AS DsrZone.cs:20, :27] 45 Oppression for the whole phase

    // ---- Thordan: on the centre, untargetable until 2.60 [AS Sc:190, :192]; he faces the centre (rotation PI = north) ----
    spawn_npc("thordan", center(), 0.0);
    set_targetable("thordan", false);
}

fn norm(b) {
    let x = b % 360.0;
    if x < 0.0 {
        x += 360.0;
    }
    x
}

// point at a compass bearing and a distance from the centre
fn ab(bearing, r) {
    center() + bearing_dir(bearing) * r
}

fn rm(key) {
    if exists(key) {
        remove_npc(key);
    }
}

fn is_tank(r) {
    r == "t1" || r == "t2"
}

// shortest distance from p to the segment a-b
fn seg_dist(p, a, b) {
    let d = b - a;
    let l2 = d.dot(d);
    if l2 < 0.0001 {
        return p.distance(a);
    }
    let u = (p - a).dot(d) / l2;
    if u < 0.0 {
        u = 0.0;
    }
    if u > 1.0 {
        u = 1.0;
    }
    p.distance(a + d * u)
}

// first Sanctity towers [AS St:134-148 RollFirstTowers]: every cardinal quadrant holds two wall towers, or one wall tower plus a middle tower.
// The wall slots of a cardinal c are c-30, c, c+30; a double omits one slot (choice), a single uses one.
fn build_towers1() {
    let single_sets = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3], [0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]];
    let singles = single_sets[choice("p2_tw_set")];
    let slot = [choice("p2_tw_slot_n"), choice("p2_tw_slot_e"), choice("p2_tw_slot_s"), choice("p2_tw_slot_w")];
    let out = [];
    for c in 0..4 {
        let cb = 90.0 * c;
        let offs = [-30.0, 0.0, 30.0];
        for j in 0..3 {
            let keep = if singles.contains(c) { j == slot[c] } else { j != slot[c] };
            if keep {
                out.push([norm(cb + offs[j]), p::OUTER_TOWER_R]);
            }
        }
    }
    let inner = choice_items("p2_tw_inner");
    for i in 0..singles.len() {
        out.push([parse_int(inner[i]) * 1.0, p::INNER_TOWER_R]);
    }
    out
}

// 2.60 and 66.84 [AS Sc:192, :274]: Thordan engages the main tank. He stays on the spot (the tank stands against his hitbox).
fn thordan_engage() {
    set_targetable("thordan", true);
    set_aggro("thordan", "t1");
    set_stationary("thordan", true);
}

// [AS Sc:542-555] 24.50 / 64.92 / 92.41: he leaps back to the centre, without a target, facing north
fn thordan_to_center() {
    clear_aggro("thordan");
    teleport("thordan", center());
    set_bearing("thordan", 0.0);
}

// [AS Sc:669-673] 52.58: he leaps to the wall at the bearing he lands on, facing the centre
fn thordan_to_wall() {
    clear_aggro("thordan");
    let at = ab(this.t_b, p::THORDAN_LEAP_R);
    teleport("thordan", at);
    face_point("thordan", center());
}

// [AS Sc:385] Aetheric Burst, 6.0 s cast (BM2 DSW2States.cs: "Enrage")
fn enrage_cast() {
    cast("thordan", ids::AID_AETHERIC_BURST_P2, p::BURST_CAST_S);
}

// R23 / [AS Sc:386]: Thordan dies 0.1 s before the end of the Aetheric Burst cast; whatever is left of the phase goes with him
fn thordan_dies() {
    remove_npc("thordan", #{ fx: "die" });
    for k in ["uk0", "uk1", "uk2", "uk3", "uk4", "uk5", "uk6", "uk7", "uk8", "uk9", "uk10", "uk11"] {
        rm(k);
    }
}
