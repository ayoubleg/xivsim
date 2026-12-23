// P3: Dive from Grace (numbers, arrows, jumps, towers, Geirskogul), Gnash and Lash / Lash and Gnash, Eye of the Tyrant.
// Sources: BM2 P3DiveFromGrace.cs / P3GnashAndLash.cs / P3Geirskogul, AS DsrP3NidhoggScenario.cs ("[AS Sc:N]"), FFL instants (timeline.toml), LPDU video.
// Shapes and rules marked [AS] are AsuMech facts; none of them is contradicted by BM2 or the logs.

// [AS Sc:MarkLines, FFL 26381 begincast 15.52] Nidhogg stops hitting his tank; the three numbers (icons 319-321 = AS LockonId, statuses 3004-3006 = BM2)
fn lines_mark() {
    clear_aggro("nidhogg");
    for r in roles() {
        let n = this.line_of[r];
        headmarker(r, [ids::ICON_JUMP1, ids::ICON_JUMP2, ids::ICON_JUMP3][n - 1]);
        add_status(r, ["jump1", "jump2", "jump3"][n - 1], 47.13);       // until Nidhogg turns back to his tank (62.65) [AS Sc:ClearLines]
    }
}

fn lines_clear() {
    for r in roles() {
        for k in ["jump1", "jump2", "jump3"] {
            if has_status(r, k) {
                remove_status(r, k);
            }
        }
    }
}

fn dive_cast() {
    cast("nidhogg", ids::AID_DIVE_FROM_GRACE, p::DIVE_CAST_S);
}

fn dive_hit() {
    effect("nidhogg", ids::AID_DIVE_FROM_GRACE, roles());
}

// [AS Sc:GiveArrows; FFL: 21.33 = jump - duration] High Jump Target (plant) / Spineshatter Dive Target (up, forward) / Elusive Jump Target (down, backward),
// 9 / 19 / 30 s according to the number
fn arrows_give() {
    for r in roles() {
        let a = this.arrow[r];
        let k = if a == "up" { "jump_forward" } else if a == "down" { "jump_backward" } else { "jump_center" };
        add_status(r, k, p::ARROW_S[this.line_of[r] - 1]);
    }
}

fn dive_action(a) {
    if a == "up" {
        ids::AID_DARK_SPINESHATTER_DIVE
    } else if a == "down" {
        ids::AID_DARK_ELUSIVE_JUMP
    } else {
        ids::AID_DARK_HIGH_JUMP
    }
}

// [FFL 26382-26384 cast 30.33 / 40.36 / 51.33; AS Sc:Dive] each player of the number dives where he stands; a circle of 5 on him; the tower is left
// 14 ahead (up), 14 behind (down) or on him (plant), along the way he faces [BM2 _towerOffset 14]. Hit by two circles, or hit while holding Fire Resistance Down: lethal.
fn dive_jump(line) {
    let members = this.lines[line - 1];
    this.dtowers[line - 1] = [];
    let centres = [];
    for i in 0..members.len() {
        let r = members[i];
        if !alive(r) {
            continue;
        }
        let at = pos(r);
        let a = this.arrow[r];
        let off = if a == "up" { p::DIVE_OFFSET } else if a == "down" { -p::DIVE_OFFSET } else { 0.0 };
        let tp = at + bearing_dir(face(r)) * off;
        // A dead diver leaves no tower. All three follow-up casts use the
        // compact tower index, so a gap in the line must not skip a drake ID.
        let key = "dv" + line + "_" + this.dtowers[line - 1].len();
        this.dtowers[line - 1].push([tp, r]);
        rm(key);
        spawn_npc(key, "drake", at, face(r));
        this.dives.push(key);
        centres.push(at);
        effect(key, dive_action(a), [r]);
        show_circle(at, p::DIVE_R, 0.6);
    }
    for r in roles() {
        if !alive(r) {
            continue;
        }
        let n = 0;
        for c in centres {
            if in_circle(pos(r), c, p::DIVE_R) {
                n += 1;
            }
        }
        if n == 0 {
            continue;
        }
        if n > 1 || has_status(r, "fire_resistance_down") {
            fail(t("dsr-p3-fail-dive-double", #{ who: role_ref(r) }));
        } else {
            add_status(r, "fire_resistance_down", p::FIRE_DOWN_S);
            add_status(r, "physical_vulnerability_up", p::DIVE_VULN_S);
        }
    }
}

// [FFL 26385 begincast 34.42 / 44.46 / 55.43, cast 2.49 s] the dragons cast the towers where the dives landed
fn tower_cast(line) {
    let tw = this.dtowers[line - 1];
    for i in 0..tw.len() {
        let key = "dv" + line + "_" + i;
        teleport(key, tw[i][0]);
        cast(key, ids::AID_DARKDRAGON_DIVE, p::TOWER_CAST_S);
        show_circle(tw[i][0], p::TOWER_R, p::TOWER_CAST_S);
    }
}

// the towers go off: nobody inside = raidwide wipe [AS Sc:TowerWipe]; a soaker holding Fire Resistance Down dies [AS Sc:SoakTower]; a soak gives the debuff 11.96 s
fn tower_hit(line) {
    let tw = this.dtowers[line - 1];
    for i in 0..tw.len() {
        let key = "dv" + line + "_" + i;
        let soakers = alive_in_circle(tw[i][0], p::TOWER_R);
        effect(key, ids::AID_DARKDRAGON_DIVE, soakers);
        if soakers.len() == 0 {
            fail(t("dsr-p3-fail-tower-none", #{}));
        }
        for r in soakers {
            if has_status(r, "fire_resistance_down") {
                fail(t("dsr-p3-fail-tower-debuff", #{ who: role_ref(r) }));
            } else {
                add_status(r, "fire_resistance_down", p::FIRE_DOWN_S);
                add_status(r, "physical_vulnerability_up", p::TOWER_VULN_S);
            }
        }
    }
}

// each tower's dragon aims a Geirskogul (62 x 8) at the player closest to it as the cast starts [AS Sc:CastGeirskoguls; LPDU video: the line is fixed when the bar shows]
fn geir_cast(n) {
    this.geir = [];
    let srcs = [];                                     // [[key, position]]
    if n < 4 {
        let tw = this.dtowers[n - 1];
        for i in 0..tw.len() {
            srcs.push(["dv" + n + "_" + i, tw[i][0]]);
        }
    } else {
        for i in 0..4 {
            if i != this.quiet {
                srcs.push(["tk" + i, ab(p::TOWER4_BEARINGS[i], p::TOWER4_R)]);
            }
        }
    }
    for s in srcs {
        let who = roles_by_distance(s[1]);
        let target = "";
        for r in who {
            if alive(r) && target == "" {
                target = r;
            }
        }
        if target == "" {
            continue;
        }
        let b = bearing_of(pos(target) - s[1]);
        face_point(s[0], pos(target));
        this.geir.push([s[0], s[1], b]);
        cast(s[0], ids::AID_GEIRSKOGUL, p::GEIR_CAST_S);
        show_rect(s[1], b, p::GEIR_LEN, p::GEIR_WIDTH, p::GEIR_CAST_S);
    }
}

fn geir_hit() {
    let keys = [];
    let hit_roles = [];
    for g in this.geir {
        keys.push(g[0]);
        let hit = roles_where(|q| in_rect(q, g[1], g[2], p::GEIR_LEN, p::GEIR_WIDTH));
        let alive_hit = [];
        for r in hit {
            if alive(r) {
                alive_hit.push(r);
                if !hit_roles.contains(r) {
                    hit_roles.push(r);
                }
            }
        }
        effect(g[0], ids::AID_GEIRSKOGUL, alive_hit);
    }
    for r in hit_roles {
        kill(r, t("dsr-p3-fail-geir", #{ who: role_ref(r) }));
    }
    this.geir = [];
    after(2.1, "rm_keys", [keys]);                      // [AS Sc:DiverWarpsAfterGeirskogul 2.1]
}

fn rm_keys(keys) {
    for k in keys {
        rm(k);
    }
}

// [FFL 26386 / 26387 begincast 22.65 and 44.15, cast 7.58 s] Gnash and Lash: out then in; Lash and Gnash: in then out
fn wheel_cast(n) {
    let aid = if this.lash_first[n] { ids::AID_LASH_AND_GNASH } else { ids::AID_GNASH_AND_LASH };
    cast("nidhogg", aid, p::WHEEL_CAST_S);
    // DAT 12/12: the self action at ~7.55 s follows the 7.30 s bar.
    after(7.55, "wheel_release", [aid]);
}

fn wheel_release(aid) {
    effect("nidhogg", aid, ["nidhogg"], pos("nidhogg"));
}

// [FFL 26389 / 26390] k = 0 first hit, 1 second hit; Gnashing Wheel = circle 8, Lashing Wheel = donut 8 to 40 [BM2 P3GnashAndLash]
fn wheel_hit(n, k) {
    let lashing = this.lash_first[n] == (k == 0);
    let o = pos("nidhogg");
    let hit = [];
    if lashing {
        for r in roles_where(|q| in_donut(q, o, p::WHEEL_R, p::LASH_OUTER)) {
            if alive(r) {
                hit.push(r);
                fail(t("dsr-p3-fail-wheel-in", #{ who: role_ref(r) }));
            }
        }
        show_donut(o, p::WHEEL_R, p::LASH_OUTER, 0.6);
    } else {
        show_circle(o, p::WHEEL_R, 0.6);
        for r in roles_where(|q| in_circle(q, o, p::WHEEL_R)) {
            if alive(r) {
                hit.push(r);
                fail(t("dsr-p3-fail-wheel-out", #{ who: role_ref(r) }));
            }
        }
    }
    effect("nidhogg", if lashing { ids::AID_LASHING_WHEEL } else { ids::AID_GNASHING_WHEEL }, hit, o);
}

// [FFL 26388 cast 30.47 / 51.99; BM2 range 6 shared] stack on a player who is not diving; the five others of the round are inside
fn eye_hit(n) {
    let target = this.eye_t[n];
    if !alive(target) {
        return;
    }
    let at = pos(target);
    let inside = alive_in_circle(at, p::EYE_R);
    show_circle(at, p::EYE_R, 0.6);
    player_aoe("nidhogg", ids::AID_EYE_OF_THE_TYRANT, target, inside);
    if inside.len() < p::EYE_MIN {
        fail(t("dsr-p3-fail-eye", #{ who: role_ref(target), n: inside.len() }));
    }
}
