// Planar Prison, shared by P1 and Rewind. Clock relative to 25313.
// The 13 recorded casts contain 104 Attract1(89) + Stun(149) pairs.
// The pull ends when hitboxes touch. A closer player stays in place.

// Layout 0x14 in P1 and Rewind. All 27 DAT sequences show 7747 for three
// knights at the same instant as Zephirin's 4562. Later prison calls reuse
// the actors, so only the first call starts the four entrance clips.
fn pure_appear() {
    teleport("charibert", v(p::CHARIBERT_PRISON.x, p::CHARIBERT_PRISON.z));
    face_point("charibert", v(p::CHARIBERT_PRISON.x, p::CHARIBERT_PRISON.z + 10.0));
    set_visible("charibert", true);
    set_targetable("charibert", true);
    set_stationary("charibert", true);
    if !exists("grinnaux") {
        spawn_npc("grinnaux", v(p::GRINNAUX_PRISON.x, p::GRINNAUX_PRISON.z), 90.0);
        set_targetable("grinnaux", false);
    }
    let entering = !exists("zephirin");
    if entering {
        spawn_npc("zephirin", "zephirin", v(p::ZEPHIRIN_POS.x, p::ZEPHIRIN_POS.z), 270.0);
        knight_appears("zephirin");
    }
    if !exists("adelphel") {
        spawn_npc("adelphel", v(p::ADELPHEL_PRISON.x, p::ADELPHEL_PRISON.z), 180.0);
        set_targetable("adelphel", false);
    }
    if entering {
        for k in ["adelphel", "grinnaux", "charibert"] {
            npc_fx(k, "timeline", 7747);
        }
    }
}

fn planar_prison() {
    pure_appear();
    effect("grinnaux", ids::AID_PLANAR_PRISON, roles());
    effect("adelphel", ids::AID_BRIGHTWINGED_FLIGHT, ["charibert"]);
    after(0.45, "prison_pull");
    after(0.65, "prison_seal");
    after(1.50, "prison_mobile");
    after(1.95, "prison_check", [0]);
    after(33.0, "prison_release");
    after(33.12, "prison_knights_out");
    after(36.2, "prison_fade");
}

// In both versions the three guards withdraw together, before Charibert.
fn prison_knights_out() {
    for k in ["adelphel", "grinnaux", "zephirin"] { knight_fades(k); }
}

fn prison_pull() {
    let edge = hitbox("grinnaux") + 0.5;
    for r in roles() {
        if alive(r) {
            tether(r, "grinnaux", ids::TETHER_PLANAR_PRISON);
            freeze(r, true);
            add_status(r, "stun", 1.0);
            let here = pos(r);
            let gap = here.distance(this.prison) - edge;
            if gap > 0.0 {
                // Attract row 89, max travel 50 yalms at 50 yalms/s.
                let travel = if gap < 50.0 { gap } else { 50.0 };
                slide_to(r, here + (this.prison - here).normalized() * travel, travel / 50.0);
            }
        }
    }
}

fn prison_seal() {
    // EObj 0x1EB681, not the on-hit particle of 25580.
    spawn_npc("planar_prison", this.prison, 0.0);
    for r in roles() {
        if alive(r) {
            status_param(r, "planar_imprisonment", 10);
            add_status(r, "planar_imprisonment", 32.35);
            set_speed_factor(r, "planar_imprisonment", 0.90);
        }
    }
}

fn prison_mobile() {
    for r in roles() {
        if alive(r) { freeze(r, false); }
    }
}

// 87 or 88 pulses on the two recordings. The clear has 87 at +1.947..+32.689.
// Empty pulses have no targets and no hit particle. In immortal practice a
// single excursion across the boundary must not count as dozens of deaths.
fn prison_check(i) {
    let outside = [];
    for r in roles() {
        if alive(r) && pos(r).distance(this.prison) > p::PRISON_R {
            outside.push(r);
            if !this.prison_outside.contains(r) {
                if !exists("prison_pulse") {
                    spawn_npc("prison_pulse", "helper", this.prison, 0.0);
                }
                effect("prison_pulse", ids::AID_PLANAR_PRISON_AOE, [r]);
                kill(r, t("dsr-death-prison", #{ who: role_ref(r) }));
            }
        }
    }
    this.prison_outside = outside;
    if i < 86 {
        // Distribute 1844 fixed ticks across 86 intervals without drift.
        let dt = ((i + 1) * 1844 / 86) - (i * 1844 / 86);
        after(dt / 60.0, "prison_check", [i + 1]);
    }
}

fn prison_release() {
    for r in roles() {
        untether(r, "grinnaux");
        clear_speed_factor(r, "planar_imprisonment");
        if has_status(r, "planar_imprisonment") {
            remove_status(r, "planar_imprisonment");
        }
    }
    if exists("prison_pulse") { remove_npc("prison_pulse"); }
}

fn prison_fade() {
    if exists("planar_prison") { remove_npc("planar_prison"); }
}
