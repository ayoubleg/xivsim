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

// the point of the line s (0 front left, 1 front right, 2 behind) at explosion k (k = 0: the start), side d: 0 ahead, 1 and 2 at a right angle
fn exa_point(c, s, d, k) {
    let o = this.edge_spot(p::EXA_SPOT[s]);
    if k == 0 {
        return o;
    }
    // [AS: rotation = heading * 45 degrees + his facing, direction (sin, cos) of the map where z is south: compass bearing 180 - heading * 45; the two side lines are 90 degrees to each side]
    let b = this.turn + 180.0 - 45.0 * this.exa_h[c][s] + (if d == 0 { 0.0 } else if d == 1 { 90.0 } else { -90.0 });
    o + bearing_dir(b) * (p::EXA_STEP * k)
}

// every circle of the explosion k
fn exa_points(c, k) {
    let out = [];
    for s in 0..3 {
        if k == 0 {
            out.push(this.exa_point(c, s, 0, 0));
        } else {
            for d in 0..3 {
                out.push(this.exa_point(c, s, d, k));
            }
        }
    }
    out
}

// [FFL begincast 4.06 82.96 162.91; the telegraph of the starts is on the floor for the whole cast (6.87 s up to the first explosion)]
fn exa_cast(c) {
    this.exa_c = c;
    this.exa_k = 0;
    let n = c + 1;
    this.exa_h[c] = [choice("p7_exa" + n + "_a"), choice("p7_exa" + n + "_b"), choice("p7_exa" + n + "_c")];
    for q in this.exa_points(c, 0) {
        show_circle(q, p::EXA_R, p::EXA_FIRST_S);
    }
}

// [FFL 28060 / 28061 at 10.93 12.87 14.74 16.61 18.49 20.35 and the same after 78.9 and 159.0 s] one explosion of every line; the next ones are drawn (BM MaxShownExplosions 1: only the next one is shown)
fn exa_step() {
    let c = this.exa_c;
    let k = this.exa_k;
    this.exa_k += 1;
    effect("thordan", if k == 0 { ids::AID_EXAFLARES_EDGE_FIRST } else { ids::AID_EXAFLARES_EDGE_REST });
    for q in this.exa_points(c, k) {
        for r in roles_where(|x| in_circle(x, q, p::EXA_R)) {
            if alive(r) && this.once("exa" + c + k + r) {
                fail(t("dsr-p7-fail-exaflare", #{ who: role_ref(r) }));
            }
        }
    }
    if k + 1 < p::EXA_STEPS {
        for q in this.exa_points(c, k + 1) {
            show_circle(q, p::EXA_R, p::EXA_AT[k + 1] - p::EXA_AT[k]);
        }
    }
}
