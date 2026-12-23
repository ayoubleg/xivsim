// P7: Gigaflare's Edge (twice). Three sources 14 from the centre, on the three spots (front left, front right, behind him), blast one after the other 4 s apart: a proximity damage, nobody may be within 20 of
// the source that blasts. The order of the sources is random (choices p7_giga1 / p7_giga2: the six orders).
// The three helpers start 28058 / 28114 / 28115 alongside the boss cast in the 12 December recordings.

fn giga_init() {
    this.giga_order = [0, 1, 2];                // the spot (0 front left, 1 front right, 2 behind) of the 1st, 2nd and 3rd blast
    this.giga_at = [];
    this.giga_i = 0;
}

// the six orders of the three sources
fn giga_perm(i) {
    [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]][i]
}

fn giga_aid(i) {
    [ids::AID_GIGAFLARES_EDGE_AOE1, ids::AID_GIGAFLARES_EDGE_AOE2, ids::AID_GIGAFLARES_EDGE_AOE3][i]
}

fn giga_cast(c) {
    this.giga_order = this.giga_perm(choice("p7_giga" + (c + 1)));
    this.giga_i = 0;
    this.giga_at = [];
    for i in 0..3 {
        let q = this.edge_spot(p::EXA_SPOT[this.giga_order[i]] * (p::GIGA_AT / p::HITBOX));
        this.giga_at.push(q);
        let h = "p7_giga_" + i;
        spawn_npc(h, "helper", q, p::HELPER_SOUTH);
        cast(h, this.giga_aid(i), p::GIGA_HELPER_CAST_S[i], #{ target: h, bar: false });
        after(p::GIGA_GUIDE_STAGGER * i, "giga_guide", [i]);
    }
}

// The practice circles indicate the unsafe proximity radius and the order.
fn giga_guide(i) {
    show_circle(this.giga_at[i], p::GIGA_R, p::GIGA_FIRST_S + p::GIGA_HITS[i] - p::GIGA_GUIDE_STAGGER * i);
}

// [FFL 58.70 62.70 66.70] a blast
fn giga_hit() {
    let i = this.giga_i;
    this.giga_i += 1;
    let src = this.giga_at[i];
    let hit = [];
    for r in roles_where(|x| in_circle(x, src, p::GIGA_EFFECT_R)) {
        if alive(r) {
            hit.push(r);
        }
    }
    let h = "p7_giga_" + i;
    effect(h, this.giga_aid(i), hit, src);
    remove_npc(h);
    for r in roles_where(|x| in_circle(x, src, p::GIGA_R)) {
        if alive(r) && this.once("giga" + this.edge + i + r) {
            fail(t("dsr-p7-fail-gigaflare", #{ who: role_ref(r) }));
        }
    }
}
