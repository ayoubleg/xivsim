// P7: Gigaflare's Edge (twice). Three sources 14 from the centre, on the three spots (front left, front right, behind him), blast one after the other 4 s apart: a proximity damage, nobody may be within 20 of
// the source that blasts. The order of the sources is random (choices p7_giga1 / p7_giga2: the six orders).
// Sources: FFL 28057 begincast 49.72 cast 57.70, 28058 / 28114 / 28115 blasts 58.70 62.70 66.70 (4.00 apart) from (100 ; 86) (87.9 ; 107.0) (112.1 ; 107.0) with the boss facing south, the order N, SW, SE in the first
// kill and SW, SE, N / SE, N, SW in the others (second series: both facings); every player is 19.8 or more from the source at the hit; BM P7GigaflaresEdge (circle 20, "TODO: verify falloff", AOE1 / 2 / 3 9 / 13 / 17 s
// casts), AS (radius 14, the omens come up one by one: UNVERIFIED), LPDU sheet ("Mario Kart, do not run through the middle or you might miss heals") and video ("see where the first one appears, go opposite").

fn giga_init() {
    this.giga_order = [0, 1, 2];                // the spot (0 front left, 1 front right, 2 behind) of the 1st, 2nd and 3rd blast
    this.giga_at = [];
    this.giga_i = 0;
}

// the six orders of the three sources
fn giga_perm(i) {
    [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]][i]
}

fn giga_cast(c) {
    this.giga_order = this.giga_perm(choice("p7_giga" + (c + 1)));
    this.giga_i = 0;
    this.giga_at = [];
    for i in 0..3 {
        this.giga_at.push(this.edge_spot(p::EXA_SPOT[this.giga_order[i]] * (p::GIGA_AT / p::HITBOX)));
        after(p::GIGA_OMEN_STAGGER * i, "giga_omen", [i]);
    }
}

// [AS, UNVERIFIED: the omens come up one by one] the telegraph of the i-th source, up to its blast
fn giga_omen(i) {
    show_circle(this.giga_at[i], p::GIGA_R, p::GIGA_FIRST_S + p::GIGA_HITS[i] - p::GIGA_OMEN_STAGGER * i);
}

// [FFL 58.70 62.70 66.70] a blast
fn giga_hit() {
    let i = this.giga_i;
    this.giga_i += 1;
    effect("thordan", if i == 0 { ids::AID_GIGAFLARES_EDGE_AOE1 } else if i == 1 { ids::AID_GIGAFLARES_EDGE_AOE2 } else { ids::AID_GIGAFLARES_EDGE_AOE3 });
    let src = this.giga_at[i];
    for r in roles_where(|x| in_circle(x, src, p::GIGA_R)) {
        if alive(r) && this.once("giga" + this.edge + i + r) {
            fail(t("dsr-p7-fail-gigaflare", #{ who: role_ref(r) }));
        }
    }
}
