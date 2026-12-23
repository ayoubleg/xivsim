// P7: Akh Morn's Edge (three times) and Morn Afah's Edge (the enrage). Three towers of radius 4 on the three spots (front left, front right, behind him), each hit again and again by the players inside:
// 5 hits in all in the first series, 6 in the second, 7 in the third (FFL 28054 / 28055 clusters 4 / 5 / 6 after the first). Every tower must hold 1 to 6 players at every hit (BM Towers 1 .. 6).
// Sources: FFL 28051 begincast 25.27 cast 31.24, 29452 / 29453 / 29454 first hits 31.95 at (107.0 ; 96.0) (93.0 ; 96.0) (100.0 ; 108.0) with the boss facing north, 28054 / 28055 repeats 34.13 35.20 36.27 37.34
// (1.07 apart, 2.18 after the first); every kill and every series: G1 (h1 m1 r1) in the tower 29453 (left of the boss), G2 (h2 m2 r2) in 29452 (right), the two tanks in 29454 (behind): 3 / 3 / 2;
// BM P7AkhMornsEdge (towers 4, min 1, max 6; "TODO: assignments?"), LAY (preset "Highlight DPS towers": 29453 left, 29452 right, 29454 the tanks'), AS (6 / 1 / 1 for the later series: an alternative, not played),
// LPDU sheet ("Akh Morns: G1 left flank, G2 right flank (if doing 611, the group is on the left flank)") and video (3 towers, "lots of heals and mitigation").
// Morn Afah's Edge: boss bar 9.7 s and helper bars 10.4 s in the second 12 December recording; BM impact at 10.7 s; AS "they kill whoever soaks them"; LPDU video: "if you do not soak at least all three towers it is
// an enrage".

fn akh_init() {
    this.akh_c = 0;
    this.akh_j = 0;
    this.akh_at = [];
}

fn tower_helper(group, i) {
    "p7_tower_" + group + "_" + i
}

fn akh_first_aids() {
    [ids::AID_AKH_MORNS_EDGE_AOE_FIRST_NORMAL2, ids::AID_AKH_MORNS_EDGE_AOE_FIRST_NORMAL1, ids::AID_AKH_MORNS_EDGE_AOE_FIRST_TANKS]
}

fn morn_first_aids() {
    [ids::AID_MORN_AFAHS_EDGE_FIRST2, ids::AID_MORN_AFAHS_EDGE_FIRST1, ids::AID_MORN_AFAHS_EDGE_FIRST3]
}

fn tower_casts(aids, cast_s, tower_s) {
    this.akh_at = [];
    for i in 0..3 {
        let q = this.edge_spot(p::EXA_SPOT[i]);
        this.akh_at.push(q);
        let h = this.tower_helper(0, i);
        spawn_npc(h, "helper", q, p::HELPER_SOUTH);
        cast(h, aids[i], cast_s, #{ target: h, bar: false });
        show_circle(q, p::TOWER_R, tower_s);
    }
}

// [FFL begincast 25.27 104.18 184.12; BM: the towers appear when the cast starts]
// Keep the fallback footprint at each fixed position until the final hit.
fn akh_cast(c) {
    this.akh_c = c;
    this.akh_j = 0;
    let tower_s = p::AKH_CAST_S + p::AKH_FIRST_S + p::TOWER_REST_FIRST + p::TOWER_REST_EVERY * (p::AKH_FOLLOW[c] - 1) + p::AKH_TOWER_TAIL_S;
    this.tower_casts(this.akh_first_aids(), p::AKH_HELPER_CAST_S, tower_s);
}

// [FFL 28052 / 28053 / 28054 / 28055 / 29452 / 29453 / 29454: the first hit at 31.95 110.85 190.80, then every 1.07 s after 2.18] a hit of every tower
fn akh_hit() {
    let c = this.akh_c;
    let j = this.akh_j;
    let last = p::AKH_FOLLOW[c];
    this.akh_j += 1;
    if j == last {
        after(p::FOLLOW_AFTER_TOWERS_S, "edge_follow", [this.edge]);
    } else {
        // The boss winds up the next blast ahead of the three simultaneous helper hits.
        let next_hit_s = if j == 0 { p::TOWER_REST_FIRST } else { p::TOWER_REST_EVERY };
        let next_is_last = j + 1 == last;
        let lead_s = if next_is_last { p::AKH_VISUAL_LAST_LEAD_S } else { p::AKH_VISUAL_LEAD_S };
        let aid = if next_is_last { ids::AID_AKH_MORNS_EDGE_VISUAL2 } else { ids::AID_AKH_MORNS_EDGE_VISUAL1 };
        after(next_hit_s - lead_s, "edge_release", [aid]);
    }
    let first = this.akh_first_aids();
    // The first follow-up uses the casters of the opening towers, then the two groups alternate.
    let group = if j == 0 { 0 } else { (j - 1) % 2 };
    for i in 0..3 {
        let q = this.akh_at[i];
        let h = this.tower_helper(group, i);
        if j == 2 {
            spawn_npc(h, "helper", q, p::HELPER_SOUTH);
        }
        let aid = if j == 0 {
            first[i]
        } else if i == 2 {
            ids::AID_AKH_MORNS_EDGE_AOE_REST_TANKS
        } else {
            ids::AID_AKH_MORNS_EDGE_AOE_REST_NORMAL
        };
        let inside = this.tower_players(q);
        effect(h, aid, inside, q);
        this.tower_check(inside, i, "akh" + c + "_" + j, "dsr-p7-fail-tower-empty", "dsr-p7-fail-tower-full");
        if j == last {
            remove_npc(this.tower_helper(0, i));
            remove_npc(this.tower_helper(1, i));
        }
    }
}

fn tower_players(q) {
    let inside = [];
    for r in roles_where(|x| in_circle(x, q, p::TOWER_R)) {
        if alive(r) {
            inside.push(r);
        }
    }
    inside
}

// Each tower holds 1 to 6 players.
fn tower_check(inside, i, key, k_empty, k_full) {
    if inside.len() < p::TOWER_MIN && this.once(key + "e" + i) {
        fail(t(k_empty, #{ n: i + 1 }));
    }
    if inside.len() > p::TOWER_MAX && this.once(key + "f" + i) {
        fail(t(k_full, #{ n: i + 1 }));
    }
}

// [BM MornAfahsEdge 10.0 s cast; AS cast 246.91 on its clock = FFL 210.74, BM: 1.9 s after the second Trinity of the third series]
fn morn_cast() {
    if this.over {
        return;
    }
    let top = aggro("thordan");
    lock_facing("thordan", false);
    if top != "" && alive(top) {
        face_point("thordan", pos(top));
        this.turn = bearing_of(pos(top) - center());
    }
    lock_facing("thordan", true);
    cast("thordan", ids::AID_MORN_AFAHS_EDGE, p::MORN_CAST_S);
    after(p::MORN_RELEASE_S, "edge_release", [ids::AID_MORN_AFAHS_EDGE]);
    this.tower_casts(this.morn_first_aids(), p::MORN_HELPER_CAST_S, p::MORN_FIRST_S);
}

// [BM MornAfahsEdgeFirst 10.7 s; AS: the towers kill whoever soaks them] the first towers: each needs somebody, whoever stands in one dies. The later hits (BM +3.2 s, +6.4 s) need the boss to be alive and are
// not played: the sim has no boss HP, and the phase ends here (as AS ends its scenario).
fn morn_land() {
    if this.over {
        return;
    }
    let aids = this.morn_first_aids();
    let soaked = [];
    for i in 0..3 {
        let q = this.akh_at[i];
        let h = this.tower_helper(0, i);
        let inside = this.tower_players(q);
        effect(h, aids[i], inside, q);
        remove_npc(h);
        this.tower_check(inside, i, "morn", "dsr-p7-fail-morn-empty", "dsr-p7-fail-tower-full");
        for r in inside {
            soaked.push(r);
        }
    }
    for r in soaked {
        kill(r, t("dsr-p7-dead-morn", #{ who: role_ref(r) }));
    }
}
