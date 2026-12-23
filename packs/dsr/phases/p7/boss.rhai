// P7: Dragon-king Thordan (FF Logs phase 8). The boss, the three Edges that open each series (Exaflare's, Akh Morn's, Gigaflare's), the sword (Flames / Ice of Ascalon), the Trinity autos and the
// enrage Morn Afah's Edge: the mechanics are in mechanics/*.rhai.
// Sources: FFL = FF Logs medians of the 5 kills (docs/tech/dsr-fflogs.md section P7, tools/fflogs/p7_data.py + p7_events.py), BM = BossMod DSW2 (P7*.cs, DSW2States.cs Phase7DragonKingThordan, DSW2Enums.cs),
// BMR = BossMod Reborn (same facts), LAY = the cross-check source (facts only), AS = AsuMech P7DragonKing (facts only), LPDU sheet and video (they win). See timeline.toml, params.toml and docs/tech/dsr-p7.md.
// He stays in the middle (FFL: every cast of the phase comes from (100 ; 100)) and faces the tank at the top of the enmity list when an Edge starts (AS "he stays in the middle facing the tank at the top of
// enmity"; LPDU "the boss must face the A marker or the 1 marker, so provoke after the cast bar shows"; FFL 28059 / 28051 / 28057 facing: north or south in 5 of 5 kills): every spot of the Edge turns with him.

fn setup() {
    weather(p::WEATHER, 0.0);
    spawn_npc("thordan", "dragonking", p::BOSS_AT, p::BOSS_FACING);
    npc_fx("thordan", "timeline", 7747);
    set_targetable("thordan", true);
    set_aggro("thordan", "t1");                                 // LPDU video: the main tank has him first (the first Trinity gives the main tank the dark stack)
    set_stationary("thordan", true);
    this.fl = [];
    this.over = false;                                          // the boss is dead (choice p7_enrage = 0)
    this.fire = false;                                          // the sword of the current Edge (glow: visible)
    this.turn = 0.0;                                          // compass bearing of his facing when the current Edge started
    this.edge = 0;
    if now() < p::ARRIVAL_TURN_S {
        lock_facing("thordan", true);
        after(p::ARRIVAL_TURN_S - now(), "edge_follow", [0]);
    }
    this.exa_init();
    this.akh_init();
    this.giga_init();
}

// ---- helpers ---------------------------------------------------------------------------------------------------------------------

fn is_tank(r) {
    r == "t1" || r == "t2"
}

// once per key: a role is failed once for each thing
fn once(key) {
    if this.fl.contains(key) {
        return false;
    }
    this.fl.push(key);
    true
}

// an offset (x east, z south) turned clockwise by a compass angle: spots are laid out for a boss facing north (bearing 0) and turn with him
fn rot_off(o, a) {
    let r = a * PI() / 180.0;
    v(o.x * r.cos() - o.z * r.sin(), o.x * r.sin() + o.z * r.cos())
}

// a spot of the Edge, laid out relative to the facing the boss had when the Edge started
fn edge_spot(o) {
    center() + this.rot_off(o, this.turn)
}

// [FFL: the 5 kills end at 197.43 197.92 199.04 202.95 206.17 s (phase length), i.e. during or just after the last hits of the third Akh Morn's Edge (last hit 198.33): the Trinity swings after it and Morn Afah's Edge
// never happen in a log. The sim has no boss HP (docs/tech/dsr-p7.md: engine functions missing), so the choice p7_enrage decides: 0 = the party kills him at the FFL median, 1 = it does not and the enrage plays.]
fn boss_dies() {
    if choice("p7_enrage") == 0 {
        this.over = true;
        clear_label("thordan");
        remove_npc("thordan", #{ fx: "die" });
    }
}

// ---- the Edge, the sword -----------------------------------------------------------------------------------------------------------

// [FFL begincast 4.06 25.27 49.72 82.96 104.18 129.70 162.91 184.12: Exaflare's, Akh Morn's, Gigaflare's Edge, three series, the third without Gigaflare's] e = 0 .. 7 in that order.
// He turns to the tank at the top of the enmity list and cannot turn until the Edge resolves (AS facingHeld).
fn edge_cast(e) {
    let top = aggro("thordan");
    lock_facing("thordan", false);
    if top != "" && alive(top) {
        face_point("thordan", pos(top));
        this.turn = bearing_of(pos(top) - center());
    }
    lock_facing("thordan", true);
    this.edge = e;
    let k = e % 3;
    let c = e / 3;
    if k == 0 {
        cast("thordan", ids::AID_EXAFLARES_EDGE, p::EXA_CAST_S);
        after(5.97, "edge_release", [ids::AID_EXAFLARES_EDGE]);
        this.exa_cast(c);
    } else if k == 1 {
        cast("thordan", ids::AID_AKH_MORNS_EDGE, p::AKH_CAST_S);
        after(5.98, "edge_release", [ids::AID_AKH_MORNS_EDGE]);
        this.akh_cast(c);
    } else {
        cast("thordan", ids::AID_GIGAFLARES_EDGE, p::GIGA_CAST_S);
        after(7.99, "edge_release", [ids::AID_GIGAFLARES_EDGE]);
        this.giga_cast(c);
    }
    after(p::GLOW_AFTER_CAST, "asc_glow", [e]);
}

// Orientation changes were seen in every complete gap between casts (23/23).
// Only unlock the actor: locations of already placed attacks keep this.turn.
fn edge_follow(e) {
    if !this.over && e == this.edge && exists("thordan") {
        lock_facing("thordan", false);
    }
}

// The cast animation on Thordan resolves before the first helper hit.
// Median delays from 10, 10 and 6 casts in the two DATs, respectively.
fn edge_release(aid) {
    if !this.over && exists("thordan") { effect("thordan", aid, ["thordan"]); }
}

// is the sword of this Edge on fire (Flames: stay out of the circle) or ice (Ice: stay inside)? choice p7_asc<e>: 0 = Flames, 1 = Ice
fn asc_fire(e) {
    choice("p7_asc" + e) == 0
}

// DAT: 26 matching 2056 gains. The param chooses the loop in StatusLoopVFX.
// The plate is a training hint, separate from the effect on the model.
fn asc_glow(e) {
    this.fire = this.asc_fire(e);
    status_param("thordan", "generic_mechanic", if this.fire { 298 } else { 299 });
    add_status("thordan", "generic_mechanic", 9.0);
    set_label("thordan", t(if this.fire { "dsr-p7-glow-fire" } else { "dsr-p7-glow-ice" }), #{ tag: "guide" });
}

// [FFL 28049 Flames / 28050 Ice of Ascalon cast 11.20 32.04 58.86 90.09 110.99 138.84 (first hit of the Edge + 0.09 to 0.27); BM circle 8 and donut 8 to 50]
// the sword goes off: Flames hit inside the circle of 8, Ice everywhere outside it
fn asc_land(e) {
    // Approximation from the first observed change after each sword, not a
    // measured client lock duration. Akh Morn holds until after its last hit.
    if e % 3 != 1 {
        after(p::FOLLOW_AFTER_SWORD_S, "edge_follow", [e]);
    }
    let fire = this.asc_fire(e);
    remove_status("thordan", "generic_mechanic");
    let hit = roles_where(|q| if fire { in_circle(q, center(), p::ASC_R) } else { in_donut(q, center(), p::ASC_R, p::ASC_OUTER) });
    spawn_npc("ascalon", "helper", center(), 180.0);
    effect("ascalon", if fire { ids::AID_FLAMES_OF_ASCALON } else { ids::AID_ICE_OF_ASCALON }, hit, center());
    remove_npc("ascalon");
    clear_label("thordan");
    if fire {
        show_circle(center(), p::ASC_R, 0.6);
        for r in hit {
            if alive(r) && this.once("asc" + e + r) {
                fail(t("dsr-p7-fail-flames", #{ who: role_ref(r) }));
            }
        }
    } else {
        for r in hit {
            if alive(r) && this.once("asc" + e + r) {
                fail(t("dsr-p7-fail-ice", #{ who: role_ref(r) }));
            }
        }
        show_donut(center(), p::ASC_R, p::ASC_OUTER, 0.6);
    }
}
