// P3: Drachenlance x2, the four Darkdragon Dive towers, Soul Tether. Then Revenge of the Horde (boss.rhai).
// Sources: BM / BMR (identical for P3) DSW2.cs P3Drachenlance / P3SoulTether, P3DarkdragonDiveCounter.cs, AS DsrP3NidhoggScenario.cs ("[AS Sc:N]"), FFL, LPDU video.

// [FFL 26379 begincast 67.05 (2.85 s), helper 26380 67.09 (3.48 s)] Drachenlance: cone 13, 90 degrees, in front of Nidhogg. The first one faces his tank
// [AS Sc:CastDrachenlance]; the last one always points south [LPDU video; AS Sc:CastDrachenlanceSouth].
fn lance_cast(n) {
    let o = pos("nidhogg");
    let b = 180.0;
    if n == 0 {
        let tank = aggro("nidhogg");
        if tank != "" && alive(tank) {
            b = bearing_of(pos(tank) - o);
        }
    }
    this.lance_b = b;
    set_bearing("nidhogg", b);
    cast("nidhogg", ids::AID_DRACHENLANCE, p::LANCE_WINDUP_S);
    show_cone(o, b, p::LANCE_R, p::LANCE_ANGLE, p::LANCE_CAST_S);
}

fn lance_hit() {
    let o = pos("nidhogg");
    let hit = [];
    let lb = this.lance_b;
    for r in roles_where(|q| in_cone(q, o, lb, p::LANCE_R, p::LANCE_ANGLE)) {
        if alive(r) {
            hit.push(r);
        }
    }
    effect("nidhogg", ids::AID_DRACHENLANCE_AOE, hit);
    for r in hit {
        fail(t("dsr-p3-fail-lance", #{ who: role_ref(r) }));
    }
}

fn tower4_pos(i) {
    ab(p::TOWER4_BEARINGS[i], p::TOWER4_R)
}

fn tower4_action(need) {
    [ids::AID_DARKDRAGON_DIVE1, ids::AID_DARKDRAGON_DIVE2, ids::AID_DARKDRAGON_DIVE3, ids::AID_DARKDRAGON_DIVE4][need - 1]
}

// [FFL 26391 / 26392 begincast 72.07, cast 77.06: 4.99 s] four towers on the intercardinals, each needing 1 to 4 players (the pillars) [BM P3DarkdragonDiveCounter: min = max = n]
fn tower4_cast() {
    this.tk4 = [];
    for i in 0..4 {
        let key = "tk" + i;
        rm(key);
        spawn_npc(key, "drake", tower4_pos(i), bearing_of(center() - tower4_pos(i)));
        this.tk4.push(key);
        set_label(key, t("dsr-p3-need", #{ n: this.need4[i] }));
        cast(key, tower4_action(this.need4[i]), p::TOWER4_CAST_S);
        show_circle(tower4_pos(i), p::TOWER_R, p::TOWER4_CAST_S);
    }
}

fn tower4_hit() {
    for i in 0..4 {
        let soakers = alive_in_circle(tower4_pos(i), p::TOWER_R);
        effect("tk" + i, tower4_action(this.need4[i]), soakers);
        if soakers.len() != this.need4[i] {
            fail(t("dsr-p3-fail-tower4", #{ need: this.need4[i], n: soakers.len() }));
        }
        for r in soakers {
            if has_status(r, "fire_resistance_down") {
                fail(t("dsr-p3-fail-tower-debuff", #{ who: role_ref(r) }));
            } else {
                add_status(r, "fire_resistance_down", p::FIRE_DOWN_S);
                add_status(r, "physical_vulnerability_up", p::TOWER_VULN_S);
            }
        }
        clear_label("tk" + i);
    }
}

// [AS Sc:TetherSoulTethers, 0.09 s before the towers] two non-tanks are tethered, one by Nidhogg and one by the quiet tower's dragon (tether id 84 = BM TetherID.HolyShieldBash)
fn soul_tethers() {
    this.tethers = [["nidhogg", this.tether_to[0]], ["tk" + this.quiet, this.tether_to[1]]];
    for s in this.tethers {
        tether(s[0], s[1], ids::TETHER_HOLY_SHIELD_BASH);
    }
}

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

// [AS Sc:PassSoulTether] a tank who steps into the beam (half width 0.5, not on the holder) takes the tether over; only a tank does. AS also asks for "more than 2 from the source":
// not kept, the LPDU sheet puts the tanks "under boss / add" and the FFL tanks stand 1.7 from their source (HAD7FL 33, 84.18).
fn soul_pass() {
    for i in 0..2 {
        let src = this.tethers[i][0];
        let holder = this.tethers[i][1];
        if is_tank(holder) || !alive(holder) {
            continue;
        }
        let a = pos(src);
        let b = pos(holder);
        let best = "";
        let bd = 9999.0;
        for r in ["t1", "t2"] {
            let busy = this.tethers[0][1] == r || this.tethers[1][1] == r;
            if alive(r) && r != holder && (!busy || is_human(r)) {
                let q = pos(r);
                if seg_dist(q, a, b) <= 0.5 + 0.5 && q.distance(b) > 0.5&& q.distance(b) < bd {
                    bd = q.distance(b);
                    best = r;
                }
            }
        }
        if best != "" {
            untether(src);
            tether(src, best, ids::TETHER_HOLY_SHIELD_BASH);
            this.tethers[i][1] = best;
        }
    }
}

// [FFL 26396 cast 84.09 x2; BM TankbusterTether radius 5; AS Sc:ResolveSoulTethers] the holder and everybody within 5: a non-tank is lethal, a tank hit by both is lethal
fn soul_hit() {
    let taken = #{};
    if debug_enabled("p3") { debug(`[P3 ${now()}] soul ${this.tethers} t1=${pos("t1")} t2=${pos("t2")} quiet=${this.quiet} src=${pos("tk" + this.quiet)}`); for s in this.tethers { debug(`  holder ${s[1]} at ${pos(s[1])}`); } }
    for s in this.tethers {
        let h = s[1];
        untether(s[0], #{ silent: true });
        if !alive(h) {
            continue;
        }
        show_circle(pos(h), p::SOUL_R, 0.6);
        let in_ = alive_in_circle(pos(h), p::SOUL_R);
        effect(s[0], ids::AID_SOUL_TETHER, in_);
        for r in in_ {
            if is_tank(r) {
                taken[r] = (if taken.contains(r) { taken[r] } else { 0 }) + 1;
            } else {
                fail(t("dsr-p3-fail-soul-nontank", #{ who: role_ref(r) }));
            }
        }
    }
    for r in ["t1", "t2"] {
        if taken.contains(r) && taken[r] > 1 {
            fail(t("dsr-p3-fail-soul-both", #{ who: role_ref(r) }));
        }
    }
    this.tethers = [];
}
