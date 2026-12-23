// P5: Wrath of the Heavens (Trio 1): Spiral Pierce tethers, Skyward Leap, Twisting Dive, Chain Lightning, twisters, Ascalon's Mercy Revealed (proteans), Altar Flare, Liquid Heaven, Cauterize,
// Empty Dimension. Sources: FFL = FF Logs medians of 5 kills (instants: timeline.toml; positions: tools/fflogs/p5_wrath.py), BM = BossMod P5WrathOfTheHeavens.cs / DSW2States.cs, AS = AsuMech
// DsrP5WrathScenario.cs / DsrP5WrathState.cs (facts only), LPDU = fiche + P5 video, LAY = cross-check source preset (facts only). Constants and their sources: params.toml.
// Frame: north = Vedrfolnir (LPDU "the dragon with two drones"); every spot is a compass bearing from that dragon, converted to absolute coordinates here.

// ---- helpers -------------------------------------------------------------------------------------------------------------------

fn w_ring(bearing, r) {
    center() + bearing_dir(bearing) * r
}

// the first role from index i (in role order) that is not in `banned`
fn w_first_free(i, banned) {
    let rs = roles();
    for k in 0..8 {
        let r = rs[(i + k) % 8];
        if !banned.contains(r) {
            return r;
        }
    }
    rs[i]
}

// a failure is listed once per player and hazard
fn w_once(key) {
    if this.w_fl.contains(key) {
        return false;
    }
    this.w_fl.push(key);
    true
}

fn w_drag_at(off) {
    w_ring(this.w_db + off, p::DRAGON_R)
}

// ---- state ---------------------------------------------------------------------------------------------------------------------

// the rolls, from choices.toml; the constraints are those of the logs and of AS DsrP5WrathState (a tether holder is never the blue marker, the Cauterize bait is none of them, the Liquid Heaven
// baiter is a plain player). A role that breaks one takes the next free role in role order.
fn wrath_init() {
    let rs = roles();
    this.w_fl = [];
    this.w_db = choice("p5_dragon") * 90.0;                                     // [FFL: Vedrfolnir on a compass side in 5 of 5 kills]
    this.w_wb = this.w_db + (if choice("p5_mage") == 1 { 180.0 } else { 0.0 }); // [AS WarriorBearing; FFL: Grinnaux on the dragon side in 4 of 5 kills]
    this.w_tether = choice_items("p5_tether");
    this.w_blue = w_first_free(choice("p5_blue"), this.w_tether);
    this.w_caut = w_first_free(choice("p5_cauterize"), this.w_tether + [this.w_blue]);
    this.w_liquid = w_first_free(choice("p5_liquid"), this.w_tether + [this.w_blue, this.w_caut]);
    // LPDU guide, divebomb POV: the Cauterize target can also bait Altar Flare. The two
    // ground baiters are distinct (FFL: 5 of 5 kills).
    let not_marked = [];
    for r in rs {
        if !this.w_tether.contains(r) && r != this.w_blue && r != this.w_caut {
            not_marked.push(r);
        }
    }
    this.w_altar = w_first_free(choice("p5_altar"), not_marked);
    // the Chain Lightning players are never a baiter [FFL: 5 of 5 kills, the two Liquid Heaven / Altar Flare baiters and the two Chain Lightning players are four different players; AS rolls them
    // independently: to confirm]. A drawn member who is a baiter is replaced by the next free role in role order.
    let wanted = choice_items("p5_lightning");
    let taken = [this.w_altar, this.w_liquid];
    this.w_lightning = [];
    for w in wanted {
        let c = w;
        if taken.contains(c) || this.w_lightning.contains(c) {
            let at = 0;
            for i in 0..8 {
                if rs[i] == w {
                    at = i;
                }
            }
            c = w_first_free(at, taken + this.w_lightning + wanted);
        }
        this.w_lightning.push(c);
    }
    this.w_twisters = [];
    this.w_twisters_on = false;
    this.w_aim = center();
    this.w_tick_on = false;
    this.w_altar_at = [];
    this.w_active = false;
}

// ---- the arrival (AS: Wrath + 8.30 spawn, 9.79 tethers; BM: "icons + tethers" 2.7 s after Trio 1; FFL 34.7 Twisting Dive begincast) ------------------------

// [BM ActorTargetable false "Trio 1" 3.1 s after the Wrath cast = FFL 31.9; AS: untargetable 7.07 s after the cast starts, invisible 7.52 s]
fn wrath_leave() {
    this.w_active = true;
    set_targetable("thordan", false);
    clear_aggro("thordan");
}

// [AS Wrath + 8.30: the dragons and the knights appear (FFL 33.1); positions FFL 27531 / 27530 / 27535 sources and AS state: dragon on the axis, the two dragoons 30 deg either side of it, Paulecrain
// opposite, Darkscale to the west (FFL (-23 ; 0)) and Vidofnir to the east (not in the logs, AS symmetric)]
fn wrath_spawn() {
    spawn_npc("vedrfolnir", "vedrfolnir", this.w_drag_at(0.0), this.w_db + 180.0);
    spawn_npc("ignasse", "ignasse", this.w_drag_at(p::KNIGHT_ANGLE), this.w_db + 180.0);
    spawn_npc("vellguine", "vellguine", this.w_drag_at(-p::KNIGHT_ANGLE), this.w_db + 180.0);
    spawn_npc("paulecrain", "paulecrain", this.w_drag_at(180.0), this.w_db);
    spawn_npc("darkscale", "darkscale", this.w_drag_at(-90.0), this.w_db + 90.0);
    spawn_npc("vidofnir", "vidofnir", this.w_drag_at(90.0), this.w_db - 90.0);
    // The dragon actors only become visible on their separate 7748 cues.
    set_visible("darkscale", false);
    set_visible("vidofnir", false);
    face_point("ignasse", center());
    face_point("vellguine", center());
    npc_fx("vedrfolnir", "timeline", 7747);
}

// [BM: the tethers and the blue marker appear together; AS: Ignasse ties the first holder, Vellguine the second] 34.6
fn wrath_tethers() {
    tether("ignasse", this.w_tether[0], ids::TETHER_SPIRAL_PIERCE);
    tether("vellguine", this.w_tether[1], ids::TETHER_SPIRAL_PIERCE);
    headmarker(this.w_blue, ids::ICON_SKYWARD_LEAP_P5);
}

// [FFL 27531 begincast 34.70, cast 40.68 (5.98 s)]
fn wrath_dive_cast() {
    cast("vedrfolnir", ids::AID_TWISTING_DIVE, p::DIVE_S);
}

// [FFL 27535 cast 38.31 from Darkscale; AS: the debuff lasts 15 s] the two Chain Lightning players
fn wrath_lightning() {
    effect("darkscale", ids::AID_CHAIN_LIGHTNING, this.w_lightning);
    for r in this.w_lightning {
        add_status(r, "thunderstruck", p::THUNDERSTRUCK_S);
    }
}

// [AS Wrath + 14.50 / 15.00 (FFL 39.3 / 39.8); FFL 25572 / 25306 sources at (0 ; +-9): Grinnaux on the warrior bearing, Charibert opposite]
fn wrath_casters() {
    spawn_npc("grinnaux", "grinnaux", w_ring(this.w_wb, p::CASTER_R), this.w_wb + 180.0);
    spawn_npc("charibert", "charibert", w_ring(this.w_wb + 180.0, p::CASTER_R), this.w_wb);
    set_targetable("grinnaux", false);
    set_targetable("charibert", false);
}

// ---- the dive, the charges and the leap (FFL 40.68 to 40.77) -------------------------------------------------------------------

// [FFL 27531 cast 40.68; BM rect(60, 5): the dragon cuts a line through the centre; AS: everyone in it dies, the twisters are placed under everyone as it lands]
fn wrath_dive() {
    let o = pos("vedrfolnir");
    let b = bearing_of(center() - o);
    effect("vedrfolnir", ids::AID_TWISTING_DIVE);
    show_rect(o, b, p::DIVE_RECT_LEN, p::DIVE_RECT_W, 0.6);
    for r in roles() {
        if alive(r) && in_rect(pos(r), o, b, p::DIVE_RECT_LEN, p::DIVE_RECT_W) && this.w_once("dv:" + r) {
            fail(t("dsr-p5-fail-dive", #{ who: role_ref(r) }));
        }
    }
    this.w_twisters = [];
    for r in roles() {
        if alive(r) {
            this.w_twisters.push(pos(r));
        }
    }
}

fn wrath_show(key) {
    set_visible(key, true);
    npc_fx(key, "timeline", if key == "thordan" { 7747 } else { 7748 });
}

// [AS Wrath + 15.90 (FFL 40.74); BM: "icon appears right as spiral pierces complete"]
fn wrath_cauterize_icon() {
    headmarker(this.w_caut, ids::ICON_CAUTERIZE);
}

// [FFL 27530 cast 40.77 from the two dragoons; BM BaitAwayTethers rect(50, 8): a charge 16 wide from the knight through its holder, anybody else in it is hit (AS: dies)]
fn wrath_pierce() {
    let keys = ["ignasse", "vellguine"];
    for i in 0..2 {
        let holder = this.w_tether[i];
        let o = pos(keys[i]);
        let b = bearing_of(pos(holder) - o);
        untether(keys[i], holder);
        effect(keys[i], ids::AID_SPIRAL_PIERCE, [holder]);
        show_rect(o, b, p::PIERCE_LEN, p::PIERCE_W, 0.6);
        for r in roles() {
            if alive(r) && r != holder && in_rect(pos(r), o, b, p::PIERCE_LEN, p::PIERCE_W) && this.w_once("sp:" + r) {
                fail(t("dsr-p5-fail-pierce", #{ who: role_ref(r) }));
            }
        }
    }
}

// [FFL 29346 cast 40.73; BM UniformStackSpread spread 24; AS: anybody in 24 of the blue player is hit, and dies when a dragoon's Magic Vulnerability is on him]
fn wrath_leap() {
    let blue = this.w_blue;
    clear_headmarker(blue, ids::ICON_SKYWARD_LEAP_P5);
    let at = pos(blue);
    let inside = alive_in_circle(at, p::LEAP_R);
    player_aoe("paulecrain", ids::AID_SKYWARD_LEAP_P5, blue, inside);
    show_circle(at, p::LEAP_R, 0.6);
    for r in inside {
        if r != blue && this.w_once("lp:" + r) {
            fail(t("dsr-p5-fail-leap", #{ who: role_ref(r) }));
        }
    }
}

// ---- twisters (AS: spawn 41.44 under everyone's place at the landing, armed 42.04; BM: gone with the proteans) --------------------------------

fn wrath_twisters_show() {
    for i in 0..this.w_twisters.len() {
        let at = this.w_twisters[i];
        show_circle(at, p::TWISTER_R, 5.6);
        // The helper hint precedes the game object. It forms at the snapshot position.
        after(0.55, "ground_object", ["wrath_twister_" + i, "twister", at, 4.85]);
    }
}

fn wrath_twisters_arm() {
    this.w_twisters_on = true;
    this.w_tick_on = true;
    this.wrath_tick();
}

fn wrath_knights_leave() {
    for k in ["ignasse", "vellguine", "paulecrain"] {
        knight_leaves(k);
    }
}

// every 0.25 s while the twisters are on the floor
fn wrath_tick() {
    if !this.w_tick_on {
        return;
    }
    if this.w_twisters_on {
        for at in this.w_twisters {
            for r in alive_in_circle(at, p::TWISTER_R) {
                if this.w_once("tw:" + r) {
                    fail(t("dsr-p5-fail-twister", #{ who: role_ref(r) }));
                }
            }
        }
    }
    after(0.25, "wrath_tick");
}

// ---- proteans (FFL 25546 begincast 42.96, cast 46.22, 25547 x8 at 47.03; BM cone(50, 15 deg half-angle), every player is a target) ----------------

fn wrath_mercy_cast() {
    windup("thordan", ids::AID_ASCALONS_MERCY_REVEALED, p::MERCY_CAST_S, 3.25);
}

fn wrath_mercy() {
    this.w_twisters_on = false;                                    // [BM: the twisters disappear together with the protean hits]
    this.w_twisters = [];
    let o = pos("thordan");
    let alive_roles = [];
    for r in roles() {
        if alive(r) {
            alive_roles.push(r);
        }
    }
    for tgt in alive_roles {
        let b = bearing_of(pos(tgt) - o);
        show_cone(o, b, p::MERCY_R, p::MERCY_HALF * 2.0, 0.6);
        let victims = [tgt];
        for r in alive_roles {
            if r != tgt && in_cone(pos(r), o, b, p::MERCY_R, p::MERCY_HALF * 2.0) {
                victims.push(r);
                if this.w_once("mc:" + r) {
                    fail(t("dsr-p5-fail-mercy", #{ who: role_ref(r) }));
                }
            }
        }
        helper_impact("wrath_mercy_hit_" + tgt, ids::AID_ASCALONS_MERCY_REVEALED_AOE, o, b, victims);
    }
}

// ---- Altar Flare (FFL 25572 Charibert 47.03; 25573 puddles begincast 47.03 / 48.54 / 50.06 / 51.57, cast +3.97) and Liquid Heaven (FFL 27537 at 47.07 + k * 1.16) -------

fn wrath_altar_cast() {
    windup("charibert", ids::AID_ALTAR_FLARE, 3.2, 3.52);
}

// a puddle is placed where the baiter stands when the cast begins [AS: "each eruption lands where its target stood as it began"]; it bursts 3.97 s later
fn wrath_altar(k) {
    let at = pos(this.w_altar);
    let h = "altar_" + k;
    spawn_npc(h, "helper", at, 180.0);
    cast(h, ids::AID_ALTAR_FLARE_AOE, 3.7, #{ bar: false });
    show_circle(at, p::ALTAR_R, 3.7);
    after(p::ALTAR_S, "wrath_altar_hit", [h, at]);
}

fn wrath_altar_hit(h, at) {
    let rolls = #{ altar: this.w_altar, liquid: this.w_liquid, caut: this.w_caut, tether: this.w_tether, blue: this.w_blue };
    if debug_enabled("p5") { debug(`[P5 ${now()}] altar at=${at} ${rolls} ` + roles().map(|r| r + ":" + pos(r))); }
    let victims = alive_in_circle(at, p::ALTAR_R);
    effect(h, ids::AID_ALTAR_FLARE_AOE, victims, at);
    remove_npc(h);
    for r in victims {
        if this.w_once("af:" + r) {
            fail(t("dsr-p5-fail-altar", #{ who: role_ref(r) }));
        }
    }
}

// a drop where the baiter stands; whoever else is in it is hit [AS: damage to everybody in 6]; a puddle stays [BM voidzone, AS 12 s] and is armed 1.5 s later [AS, UNVERIFIED]
fn wrath_liquid(k) {
    let at = pos(this.w_liquid);
    effect("vedrfolnir", ids::AID_LIQUID_HEAVEN, [this.w_liquid], at);
    show_circle(at, p::LIQUID_R, p::LIQUID_LIFE_S);
    after(0.18, "ground_object", ["liquid_" + k, "voidzone_liquid_heaven", at, p::LIQUID_LIFE_S]);
    for r in alive_in_circle(at, p::LIQUID_R) {
        if r != this.w_liquid && this.w_once("ld:" + r) {
            fail(t("dsr-p5-fail-liquid-drop", #{ who: role_ref(r) }));
        }
    }
    // the puddle left behind is drawn but hurts nobody: BM draws a voidzone, AS does not model it (UNVERIFIED) and FFL shows no damage from one in 5 of 5 kills, the baiter ending next to his earlier
    // puddles [to confirm]
}

// ---- Cauterize (FFL 27533 begincast 47.92, cast 53.89; Darkscale from (-23 ; 0)) and Empty Dimension (FFL 25306 begincast 49.12, cast 54.11) ------------------

// [AS CastCauterize: both dragons dive through where the marked player stood as the casts began]
fn wrath_cauterize_cast() {
    this.w_aim = pos(this.w_caut);
    clear_headmarker(this.w_caut, ids::ICON_CAUTERIZE);
    face_point("darkscale", this.w_aim);
    face_point("vidofnir", this.w_aim);
    cast("darkscale", ids::AID_CAUTERIZE1, p::CAUTERIZE_S);
    cast("vidofnir", ids::AID_CAUTERIZE2, p::CAUTERIZE_S);
}

fn wrath_cauterize() {
    let keys = ["darkscale", "vidofnir"];
    let aids = [ids::AID_CAUTERIZE1, ids::AID_CAUTERIZE2];
    for i in 0..2 {
        let o = pos(keys[i]);
        let b = bearing_of(this.w_aim - o);
        effect(keys[i], aids[i]);
        show_rect(o, b, p::CAUTERIZE_LEN, p::CAUTERIZE_W, 0.6);
        for r in roles() {
            if alive(r) && in_rect(pos(r), o, b, p::CAUTERIZE_LEN, p::CAUTERIZE_W) && this.w_once("ct:" + r) {
                fail(t("dsr-p5-fail-cauterize", #{ who: role_ref(r) }));
            }
        }
    }
}

fn wrath_empty_cast() {
    cast("grinnaux", ids::AID_EMPTY_DIMENSION, p::EMPTY_S);
    show_donut(pos("grinnaux"), p::EMPTY_INNER, p::EMPTY_OUTER, p::EMPTY_S);
}

// [BM donut(6, 70); LAY: the safe spot is the circle on Grinnaux] everybody must be in the circle
fn wrath_empty() {
    let g = pos("grinnaux");
    let rolls = #{ altar: this.w_altar, liquid: this.w_liquid, light: this.w_lightning };
    if debug_enabled("p5") { debug(`[P5 ${now()}] empty g=${g} ${rolls} ` + roles().map(|r| r + ":" + pos(r).distance(g))); }
    let victims = roles().filter(|r| alive(r) && in_donut(pos(r), g, p::EMPTY_INNER, p::EMPTY_OUTER));
    effect("grinnaux", ids::AID_EMPTY_DIMENSION, victims, g);
    for r in victims {
        if this.w_once("ed:" + r) {
            fail(t("dsr-p5-fail-empty", #{ who: role_ref(r) }));
        }
    }
}

// [AS ThunderstruckEnds: each carrier bursts as the debuff ends, FFL 54.2; BM: right after the donuts; BM spread 5] another player in a burst is hit (AS: twice = dead)
fn wrath_bursts() {
    if debug_enabled("p5") { debug(`[P5 ${now()}] bursts ` + roles().map(|r| r + ":" + pos(r))); }
    for c in this.w_lightning {
        if !alive(c) {
            continue;
        }
        let at = pos(c);
        let victims = alive_in_circle(at, p::LIGHTNING_R).filter(|r| r != c);
        helper_impact("wrath_lightning_hit_" + c, ids::AID_CHAIN_LIGHTNING_AOE, at, face(c), victims);
        show_circle(at, p::LIGHTNING_R, 0.6);
        remove_status(c, "thunderstruck");
        for r in victims {
            if this.w_once("lg:" + r) {
                fail(t("dsr-p5-fail-lightning", #{ who: role_ref(r) }));
            }
        }
    }
}

// Thordan appeared on 7747 at 40.85. Only targetability returns here.
fn wrath_back() {
    set_targetable("thordan", true);
    set_aggro("thordan", this.holder);
    set_stationary("thordan", true);
}

// Close the mechanic. The knights retire at the end of their own hide clips.
fn wrath_end() {
    this.w_tick_on = false;
    this.w_active = false;
    for k in ["vedrfolnir", "darkscale", "vidofnir"] {
        if exists(k) {
            remove_npc(k);
        }
    }
}
