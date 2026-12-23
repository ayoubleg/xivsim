// P6: Mortal Vow (application on a random DPS, then the passes) and Akh Afah (two stacks on the healers). Sources: FFL = FF Logs (27952 apply 25.55, 27953 passes 59.63 / 93.68 / 127.73, statuses 2896 / 2897,
// the vow lasts 34.0 s: 25.62 -> 59.63), BM = BossMod P6MortalVow.cs / P6AkhAfah.cs, AS = AsuMech DsrP6DoubleDragonsScenario.cs (radii, durations, kill rules; facts only), LPDU sheet + video
// ("random DPS > main tank > off tank > M1 (M2 if M1 was the first) > caster", "Vow passes are in the middle of the arena, excluding the last one", "if the Mortal Vow is given to more than one player the
// dragon enrages", "G1 slightly north, G2 slightly south" for Akh Afah). Constants and their sources: params.toml.

// ---- state ---------------------------------------------------------------------------------------------------------------------

fn vow_init() {
    let dps = ["m1", "m2", "r1", "r2"];
    this.v_first = dps[choice("p6_vow")];                     // [LPDU "a random DPS"; BM: Spreads on the damage dealers; FFL: Dragoon at 25.62 in the kill read]
    this.v_holder = "";
    this.v_n = 0;                                             // passes done
    this.v_fl = [];
}

fn v_once(key) {
    if this.v_fl.contains(key) {
        return false;
    }
    this.v_fl.push(key);
    true
}

// the alive players in a circle, in role order
fn alive_in_circle(at, r) {
    let out = [];
    for q in roles_where(|x| in_circle(x, at, r)) {
        if alive(q) {
            out.push(q);
        }
    }
    out
}

// who takes the n-th pass (n = 1 .. 4) [LPDU: main tank, off tank, M1 (M2 if M1 was the random DPS), caster; BM DetermineNextPassTarget: MT, OT, M1 else M2, R2 (caster) / R1]
fn vow_taker(n) {
    if n == 1 {
        "t1"
    } else if n == 2 {
        "t2"
    } else if n == 3 {
        if this.v_first == "m1" { "m2" } else { "m1" }
    } else {
        if this.v_first == "r2" { "r1" } else { "r2" }
    }
}

// ---- Mortal Vow ----------------------------------------------------------------------------------------------------------------

// [FFL 27952 cast 25.55 (status 2896 at 25.62); BM MortalVowApply: range 5 circle on a damage dealer; AS ApplyMortalVow: everybody else within 5 y is lost]
fn vow_apply() {
    let h = this.v_first;
    this.v_holder = h;
    effect("nidhogg", ids::AID_MORTAL_VOW_APPLY, [h]);
    let at = pos(h);
    show_circle(at, p::VOW_R, 0.8);
    add_status(h, "mortal_vow", p::VOW_S);
    for r in alive_in_circle(at, p::VOW_R) {
        if r != h && this.v_once("vs:" + r) {
            fail(t("dsr-p6-fail-vow-spread", #{ who: role_ref(r) }));
        }
    }
}

// [FFL 27953 cast 59.63 / 93.68 / 127.73 (34.05 after each application); BM 4th pass 2.3 s after the start of Revenge of the Horde (161.8; FFL has none in the 5 kills: to confirm);
// BM stack radius 5, exactly 2 players; AS PassMortalVow: nobody = Nidhogg enrages, two or more = both lost, the taker must not carry Mortal Atonement (100 s)]
fn vow_pass() {
    let h = this.v_holder;
    if h == "" || !alive(h) {
        return;
    }
    this.v_n += 1;
    let at = pos(h);
    show_circle(at, p::VOW_R, 0.6);
    let hits = [];
    for r in alive_in_circle(at, p::VOW_R) {
        if r != h {
            hits.push(r);
        }
    }
    helper_impact("vow_pass_" + this.v_n, ids::AID_MORTAL_VOW_PASS, at, face(h), hits);
    if hits.len() == 0 {
        fail(t("dsr-p6-fail-vow-none", #{ who: role_ref(h) }));
        return;
    }
    if hits.len() > 1 {
        fail(t("dsr-p6-fail-vow-many", #{ who: role_ref(h) }));
        return;
    }
    let next = hits[0];
    if has_status(next, "mortal_atonement") {
        fail(t("dsr-p6-fail-vow-atoned", #{ who: role_ref(next) }));
        return;
    }
    remove_status(h, "mortal_vow");
    add_status(h, "mortal_atonement", p::ATONE_S);
    add_status(next, "mortal_vow", p::VOW_S);
    this.v_holder = next;
}

// ---- Akh Afah ------------------------------------------------------------------------------------------------------------------

// [FFL 27970 (Hraesvelgr) / 27972 (Nidhogg) cast 36.91 and 106.13; BM AkhAfah: stack radius 4 on each healer, 4 players at least (UniformStackSpread(4, 0, 4)); AS: 3 (UNVERIFIED), a player in both stacks is lost;
// LPDU: "G1 slightly north, G2 slightly south" = G1 (t1 h1 m1 r1) on h1, G2 (t2 h2 m2 r2) on h2. The 3 % HP check of the two dragons is not simulated (no function reads / sets a boss HP)]
fn akh_afah_land() {
    let s1 = alive_in_circle(pos("h1"), p::AKH_R);
    let s2 = alive_in_circle(pos("h2"), p::AKH_R);
    player_aoe("nidhogg", ids::AID_AKH_AFAH_N_AOE, "h1", s1);
    player_aoe("hraesvelgr", ids::AID_AKH_AFAH_H_AOE, "h2", s2);
    show_circle(pos("h1"), p::AKH_R, 0.6);
    show_circle(pos("h2"), p::AKH_R, 0.6);
    for r in s1 {
        if s2.contains(r) && this.v_once("ab:" + r + ":" + now()) {
            fail(t("dsr-p6-fail-akh-both", #{ who: role_ref(r) }));
        }
    }
    for s in [s1, s2] {
        if s.len() < p::AKH_MIN {
            fail(t("dsr-p6-fail-akh-small", #{ n: s.len() }));
        }
    }
}
