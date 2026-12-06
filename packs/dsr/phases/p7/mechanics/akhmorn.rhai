// P7: Akh Morn's Edge (three times) and Morn Afah's Edge (the enrage). Three towers of radius 4 on the three spots (front left, front right, behind him), each hit again and again by the players inside:
// 5 hits in all in the first series, 6 in the second, 7 in the third (FFL 28054 / 28055 clusters 4 / 5 / 6 after the first). Every tower must hold 1 to 6 players at every hit (BM Towers 1 .. 6).
// Sources: FFL 28051 begincast 25.27 cast 31.24, 29452 / 29453 / 29454 first hits 31.95 at (107.0 ; 96.0) (93.0 ; 96.0) (100.0 ; 108.0) with the boss facing north, 28054 / 28055 repeats 34.13 35.20 36.27 37.34
// (1.07 apart, 2.18 after the first); every kill and every series: G1 (h1 m1 r1) in the tower 29453 (left of the boss), G2 (h2 m2 r2) in 29452 (right), the two tanks in 29454 (behind): 3 / 3 / 2;
// BM P7AkhMornsEdge (towers 4, min 1, max 6; "TODO: assignments?"), LAY (preset "Highlight DPS towers": 29453 left, 29452 right, 29454 the tanks'), AS (6 / 1 / 1 for the later series: an alternative, not played),
// LPDU sheet ("Akh Morns: G1 left flank, G2 right flank (if doing 611, the group is on the left flank)") and video (3 towers, "lots of heals and mitigation").
// Morn Afah's Edge: BM MornAfahsEdge cast 10.0 s, three towers of radius 4 (MornAfahsEdgeFirst1 / 2 / 3, 10.7 s); AS "they kill whoever soaks them"; LPDU video: "if you do not soak at least all three towers it is
// an enrage".

fn akh_init() {
    this.akh_c = 0;
    this.akh_j = 0;
    this.akh_at = [];
}

fn akh_towers() {
    let out = [];
    for s in 0..3 {
        out.push(this.edge_spot(p::EXA_SPOT[s]));
    }
    out
}

// [FFL begincast 25.27 104.18 184.12; BM: the towers appear when the cast starts] drawn until the first hit (FFL 6.68 after the begincast)
fn akh_cast(c) {
    this.akh_c = c;
    this.akh_j = 0;
    this.akh_at = this.akh_towers();
    for q in this.akh_at {
        show_circle(q, p::TOWER_R, p::AKH_CAST_S + p::AKH_FIRST_S);
    }
}

// [FFL 28052 / 28053 / 28054 / 28055 / 29452 / 29453 / 29454: the first hit at 31.95 110.85 190.80, then every 1.07 s after 2.18] a hit of every tower
fn akh_hit() {
    let c = this.akh_c;
    let j = this.akh_j;
    this.akh_j += 1;
    effect("thordan", if j == 0 { ids::AID_AKH_MORNS_EDGE_AOE_FIRST_NORMAL1 } else { ids::AID_AKH_MORNS_EDGE_AOE_REST_NORMAL });
    this.tower_check(this.akh_at, "akh" + c + "_" + j, "dsr-p7-fail-tower-empty", "dsr-p7-fail-tower-full");
    if j < p::AKH_FOLLOW[c] {
        for q in this.akh_at {
            show_circle(q, p::TOWER_R, if j == 0 { p::TOWER_REST_FIRST } else { p::TOWER_REST_EVERY });
        }
    }
}

// the players in each tower: 1 to 6 [BM Towers.Add(pos, 4, 1, 6)]; an empty tower is the "tower fail" (FFL 28056 / 29455 fail raidwide, never seen in the 5 kills)
fn tower_check(towers, key, k_empty, k_full) {
    let i = 0;
    for q in towers {
        let inside = [];
        for r in roles_where(|x| in_circle(x, q, p::TOWER_R)) {
            if alive(r) {
                inside.push(r);
            }
        }
        if inside.len() < p::TOWER_MIN && this.once(key + "e" + i) {
            fail(t(k_empty, #{ n: i + 1 }));
        }
        if inside.len() > p::TOWER_MAX && this.once(key + "f" + i) {
            fail(t(k_full, #{ n: i + 1 }));
        }
        i += 1;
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
    this.akh_at = this.akh_towers();
    for q in this.akh_at {
        show_circle(q, p::TOWER_R, p::MORN_FIRST_S);
    }
}

// [BM MornAfahsEdgeFirst 10.7 s; AS: the towers kill whoever soaks them] the first towers: each needs somebody, whoever stands in one dies. The later hits (BM +3.2 s, +6.4 s) need the boss to be alive and are
// not played: the sim has no boss HP, and the phase ends here (as AS ends its scenario).
fn morn_land() {
    if this.over {
        return;
    }
    effect("thordan", ids::AID_MORN_AFAHS_EDGE_FIRST1);
    this.tower_check(this.akh_at, "morn", "dsr-p7-fail-morn-empty", "dsr-p7-fail-tower-full");
    for q in this.akh_at {
        for r in roles_where(|x| in_circle(x, q, p::TOWER_R)) {
            if alive(r) {
                kill(r, t("dsr-p7-dead-morn", #{ who: role_ref(r) }));
            }
        }
    }
}
