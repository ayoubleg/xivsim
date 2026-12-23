// P7: Exaflare's Edge (three times). Three exaflares start 8 from the centre on the three spots (front left, front right, behind him) and each one explodes in place, then walks 7 yalms ahead and 7 to
// each side every ~1.9 s, 6 explosions per line (9 lines). The heading of each of the three is random (45 degree steps, choices p7_exa<n>_a / _b / _c: front left, front right, behind).
// Sources: FFL 28059 cast (the boss) begincast 4.06 cast 10.03, 28060 first explosion 10.93 from the three helpers at (93.0 ; 96.0) (107.0 ; 96.0) (100.0 ; 108.0) with the boss facing north, in 5 of 5 kills,
// 28061 explosions 12.87 14.74 16.61 18.49 20.35 (the headings in the 5 kills are multiples of 45 degrees; kill HAD7: front left heading south, lines to (93.0 ; 102.8) (86.2 ; 95.5) (100.1 ; 96.0));
// BM P7ExaflaresEdge (3 lines per exaflare: ahead, left, right; advance 7; radius 6; 6 explosions), AS DsrP7DragonKingState (headings 0..7 times 45 degrees, delays 0 1.92 3.79 5.65 7.52 9.39),
// LAY (preset "Exaflare's Edge": the starts, the paths and the second / third telegraph shown as soon as it is safe to move). LPDU video: "no matter what the pattern is, walk to where the first exaflare
// behind the boss went, then forward between the lines".

fn exa_init() {
    this.exa_h = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
    this.exa_c = 0;
    this.exa_k = 0;
}

// The direction of each line relative to the locked boss heading: ahead, +90°, -90°.
fn exa_bearing(c, s, d) {
    this.turn + 180.0 - 45.0 * this.exa_h[c][s] + [0.0, 90.0, -90.0][d]
}

fn exa_helper(s, d) {
    "p7_exa_" + s + "_" + d
}

// s is front left, front right or behind; k is the number of steps from the start.
fn exa_point(c, s, d, k) {
    let o = this.edge_spot(p::EXA_SPOT[s]);
    o + bearing_dir(this.exa_bearing(c, s, d)) * (p::EXA_STEP * k)
}

// 28060 begins alongside the boss cast. The starting caster later follows the -90° line.
fn exa_cast(c) {
    this.exa_c = c;
    this.exa_k = 0;
    let n = c + 1;
    this.exa_h[c] = [choice("p7_exa" + n + "_a"), choice("p7_exa" + n + "_b"), choice("p7_exa" + n + "_c")];
    for s in 0..3 {
        let q = this.exa_point(c, s, 0, 0);
        let h = this.exa_helper(s, 2);
        spawn_npc(h, "helper", q, this.exa_bearing(c, s, 0));
        cast(h, ids::AID_EXAFLARES_EDGE_FIRST, p::EXA_HELPER_CAST_S, #{ target: h, bar: false });
        show_circle(q, p::EXA_R, p::EXA_FIRST_S);
    }
}

// 28061 has an instantaneous effect at each moving helper. Keep the next step visible as a practice circle.
fn exa_step() {
    let c = this.exa_c;
    let k = this.exa_k;
    this.exa_k += 1;
    let aid = if k == 0 { ids::AID_EXAFLARES_EDGE_FIRST } else { ids::AID_EXAFLARES_EDGE_REST };
    for s in 0..3 {
        for d in (if k == 0 { 2 } else { 0 })..3 {
            let q = this.exa_point(c, s, d, k);
            let h = this.exa_helper(s, d);
            let hit = [];
            for r in roles_where(|x| in_circle(x, q, p::EXA_R)) {
                if alive(r) {
                    hit.push(r);
                }
            }
            if in_circle(q, center(), p::EXA_EFFECT_MAX_R) {
                if k == 1 && d != 2 {
                    spawn_npc(h, "helper", q, this.exa_bearing(c, s, d));
                } else if k > 0 {
                    teleport(h, q);
                    set_bearing(h, this.exa_bearing(c, s, d));
                }
                effect(h, aid, hit, q);
                if k + 1 == p::EXA_STEPS || !in_circle(this.exa_point(c, s, d, k + 1), center(), p::EXA_EFFECT_MAX_R) {
                    remove_npc(h);
                }
            }
            for r in hit {
                if this.once("exa" + c + k + r) {
                    fail(t("dsr-p7-fail-exaflare", #{ who: role_ref(r) }));
                }
            }
        }
        if k + 1 < p::EXA_STEPS {
            for d in 0..3 {
                show_circle(this.exa_point(c, s, d, k + 1), p::EXA_R, p::EXA_AT[k + 1] - p::EXA_AT[k]);
            }
        }
    }
}
