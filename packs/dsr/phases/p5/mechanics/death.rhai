// P5: Death of the Heavens (Trio 2): Dooms (Deathstorm), Heavy Impact rings from Ser Guerrique, Lightning Storm (spread), Spear of the Fury / Twisting Dive / Cauterize through the centre, twisters,
// Wings of Salvation (cleansing puddles), Heavensflame (Playstation symbols + chains), Faith Unmoving (knockback 16), Dragon's Gaze (Thordan + the eye on the wall), Holy Meteor (8 meteors).
// Sources: FFL = FF Logs medians of the 5 kills (instants: timeline.toml; positions and statuses: tools/fflogs/p5_death.py + p5_death_buffs.py), BM / BMR = BossMod P5DeathOfTheHeavens.cs + DSW2States.cs,
// AS = AsuMech DsrP5DeathScenario / State (facts only), LAY = cross-check source (facts only, docs/tech/dsr-p5.md), LPDU = sheet + P5 video. Constants and their sources: params.toml.
// Frame: north = the warrior (Ser Guerrique, at radius 9 from the centre; LPDU "WAR relative"), east = 90 degrees clockwise from it. FFL: Spear / Twisting Dive / Cauterize / Charibert hold the same
// places in that frame in 5 of 5 kills, whatever the side of the warrior.

// ---- helpers -------------------------------------------------------------------------------------------------------------------

// a place in the warrior frame: e to the east, n towards the warrior
fn d_at(e, n) {
    center() + bearing_dir(this.d_wb) * n + bearing_dir(this.d_wb + 90.0) * e
}

// a place at a bearing from the warrior (clockwise, 0 = towards him) and a radius from the centre
fn d_ring(bearing, r) {
    center() + bearing_dir(this.d_wb + bearing) * r
}

fn d_once(key) {
    if this.d_fl.contains(key) {
        return false;
    }
    this.d_fl.push(key);
    true
}

fn d_alive_list() {
    let out = [];
    for r in roles() {
        if alive(r) {
            out.push(r);
        }
    }
    out
}

// the first role from index i (in role order) that is not in `banned`
fn d_first_free(i, banned) {
    let rs = roles();
    for k in 0..8 {
        let r = rs[(i + k) % 8];
        if !banned.contains(r) {
            return r;
        }
    }
    rs[i]
}

// ---- rolls (choices.toml) ---------------------------------------------------------------------------------------------------

// the Doom holders, the sides of the warrior / Thordan / the eye, and the symbols [AS DsrP5DeathState: WarriorBearing, Dooms, ThordanBearing, EyeBearing, FirstDoomSquare, NonDoomOrder].
// A drawn cross player who is not a plain player in the end is replaced when the symbols are handed out.
fn death_init() {
    this.d_fl = [];
    this.d_wb = choice("p5_warrior") * 90.0;                    // [AS: one of the four compass sides; FFL: east, north, east, east, north]
    this.d_doom = choice_items("p5_doom");                      // [FFL: 4 players per kill; BM / AS: 4]
    this.d_tb = choice("p5_thordan") * 45.0;                    // [AS: Thordan on one of 8 bearings at radius 25 (FFL: N, NE, NW, NE, N in 5 kills)]
    this.d_eb = choice("p5_eye") * 45.0;                        // [AS EyeBearing; BM: the eye on the wall at radius 40, map effect index 0..7]
    this.d_sym = #{};
    this.d_pairs = [];
    this.d_pud = [];
    this.d_pud_on = false;
    this.d_need = #{};
    this.d_twisters = [];
    this.d_tw_on = false;
    this.d_tick_on = false;
    this.d_meteors = [];
    this.d_active = false;
}

// ---- the arrival (FFL 27538 cast end 90.12; BM untargetable +3.1; AS: Thordan leaps +7.04, the knights and dragons warp in +8.6) --------------------

fn death_leave() {
    this.d_active = true;
    set_targetable("thordan", false);
    clear_aggro("thordan");
}

// [AS Death + 7.04 leap, +0.35 landing; FFL 25548 sources: Thordan at radius 25 (117.7 ; 82.3), (82.3 ; 82.3), (100 ; 75)] he is the first gaze source
fn death_thordan_land() {
    let at = d_ring_abs(this.d_tb, p::DEATH_THORDAN_R);
    teleport("thordan", at);
    face_point("thordan", center());
    effect("thordan", ids::AID_TELEPORT_P2);
}

fn d_ring_abs(bearing, r) {
    center() + bearing_dir(bearing) * r
}

// [AS Death + 8.6: Guerrique, Zephirin, Vedrfolnir, Vidofnir, Darkscale; FFL 27539 / 27531 / 27533 sources, warrior frame: Zephirin (-19.9 ; -11.5), Vedrfolnir (-19.9 ; +11.5), Darkscale (0 ; -23);
// Guerrique at radius 9 (FFL 25558 source), Vidofnir between the two on the west side (AS Wings bearing 270: not in the logs) [to confirm]]
fn death_spawn() {
    spawn_npc("guerrique", "guerrique", this.d_at(0.0, p::CASTER_R), this.d_wb + 180.0);
    spawn_npc("zephirin", "zephirin", this.d_at(p::DEATH_ZEPHIRIN.x, p::DEATH_ZEPHIRIN.z), 0.0);
    spawn_npc("vedrfolnir", "vedrfolnir", this.d_at(p::DEATH_VEDRFOLNIR.x, p::DEATH_VEDRFOLNIR.z), 0.0);
    spawn_npc("darkscale", "darkscale", this.d_at(0.0, -p::DRAGON_R), 0.0);
    spawn_npc("vidofnir", "vidofnir", this.d_at(-p::DRAGON_R, 0.0), 0.0);
    for k in ["zephirin", "vedrfolnir", "darkscale", "vidofnir"] {
        face_point(k, center());
        set_targetable(k, false);
    }
    face_point("guerrique", center());
    set_targetable("guerrique", false);
    // [LAY: circles of 6, 12, 18 and 24 around Ser Guerrique, drawn for the whole mechanic] the five Heavy Impact rings are 6 wide
    let w = this.d_at(0.0, p::CASTER_R);
    for k in 1..5 {
        show_circle(w, 6.0 * k, 22.0);
    }
}

// ---- Dooms (FFL 27540 cast 97.08 by Darkscale; Doom status 2976 applied from 97.88, 0.13 s apart, 26 s) ------------------------------------

fn death_deathstorm() {
    effect("darkscale", ids::AID_DEATHSTORM, this.d_doom);
}

fn death_dooms() {
    for k in 0..this.d_doom.len() {
        if k == 0 {
            this.death_doom_one(this.d_doom[0]);
        } else {
            after(0.13 * k, "death_doom_one", [this.d_doom[k]]);
        }
    }
}

fn death_doom_one(r) {
    if alive(r) {
        add_status(r, "doom", p::DOOM_S);
    }
}

// the status runs out: a doomed player who did not cleanse it dies [BM Doom / AS DoomFalls; LPDU "if you don't cleanse the Doom you die"; FFL: all 20 dooms cleansed 1.5 s before the end]
fn death_doom_end() {
    for r in this.d_doom {
        if alive(r) && has_status(r, "doom") {
            if this.d_once("dm:" + r) {
                fail(t("dsr-p5-fail-d-doom", #{ who: role_ref(r) }));
            }
            remove_status(r, "doom");
        }
    }
}

// ---- Heavy Impact (FFL 25558 hit 105.29, 25559 / 25560 / 25561 / 25562 hits 107.20 / 109.08 / 110.95 / 112.82; BM HeavyImpact: circle 6 then donuts 6 wide) ----------

fn death_heavy_cast() {
    cast("guerrique", ids::AID_HEAVY_IMPACT, p::HEAVY_WINDUP_S);
}

fn death_heavy_hit(k) {
    let w = this.d_at(0.0, p::CASTER_R);
    let aids = [ids::AID_HEAVY_IMPACT_HIT1, ids::AID_HEAVY_IMPACT_HIT2, ids::AID_HEAVY_IMPACT_HIT3, ids::AID_HEAVY_IMPACT_HIT4, ids::AID_HEAVY_IMPACT_HIT5];
    let inner = k * p::HEAVY_RING_W;
    let outer = inner + p::HEAVY_RING_W;
    show_circle(w, outer, 0.4);
    effect("guerrique", aids[k], []);
    for r in roles_where(|q| in_donut(q, w, inner, outer)) {
        if alive(r) && this.d_once("hi:" + r) {
            fail(t("dsr-p5-fail-d-heavy", #{ who: role_ref(r) }));
        }
    }
}

// ---- the casts and the dives (FFL: Lightning Storm 25548 cast 106.85, the three dives 107.15 (BM +0.3); BM / FFL 5.7 s cast) ------------------------------

fn death_storm_cast() {
    cast("thordan", ids::AID_LIGHTNING_STORM, p::DEATH_STORM_CAST_S);
    cast("vidofnir", ids::AID_WINGS_OF_SALVATION, p::WINGS_CAST_S);
}

fn death_dive_cast() {
    let casts = [["zephirin", ids::AID_SPEAR_OF_THE_FURY_P5, p::SPEAR_LEN, p::SPEAR_W], ["vedrfolnir", ids::AID_TWISTING_DIVE, p::DIVE_RECT_LEN, p::DIVE_RECT_W],
                 ["darkscale", ids::AID_CAUTERIZE1, p::CAUTERIZE_LEN, p::CAUTERIZE_W]];
    for c in casts {
        let o = pos(c[0]);
        cast(c[0], c[1], p::DEATH_DIVE_CAST_S);
        show_rect(o, bearing_of(center() - o), c[2], c[3], p::DEATH_DIVE_CAST_S);          // [AS: the omen is on the floor for the whole cast]
    }
}

// [FFL 27539 / 27531 / 27533 cast 107.15; BM P5SpearOfTheFury rect(50, 5), P5TwistingDive rect(60, 5), P5Cauterize1 rect(48, 10); the dragons fly through the centre (AS)]
fn death_dives() {
    let casts = [["zephirin", ids::AID_SPEAR_OF_THE_FURY_P5, p::SPEAR_LEN, p::SPEAR_W, "dsr-p5-fail-d-spear"], ["vedrfolnir", ids::AID_TWISTING_DIVE, p::DIVE_RECT_LEN, p::DIVE_RECT_W, "dsr-p5-fail-dive"],
                 ["darkscale", ids::AID_CAUTERIZE1, p::CAUTERIZE_LEN, p::CAUTERIZE_W, "dsr-p5-fail-cauterize"]];
    for c in casts {
        let o = pos(c[0]);
        let b = bearing_of(center() - o);
        effect(c[0], c[1]);
        for r in roles() {
            if alive(r) && in_rect(pos(r), o, b, c[2], c[3]) && this.d_once(c[0] + ":" + r) {
                fail(t(c[4], #{ who: role_ref(r) }));
            }
        }
    }
    // [BM: twisters under everybody, as in Wrath; AS: "the twister dragon drops a twister under everyone" at the landing]
    this.d_twisters = [];
    for r in d_alive_list() {
        this.d_twisters.push(pos(r));
    }
}

// the plain players drop a cleansing puddle under their place at the Lightning Storm [AS DropPuddles; BM WingsOfSalvationAOE at the cast location, 10.0 s cast, range 4; FFL 27542 cast end 117.23;
// LPDU: "the non-dooms drop a puddle"]
fn death_puddles() {
    this.d_pud = [];
    for r in d_alive_list() {
        if !this.d_doom.contains(r) {
            this.d_pud.push(pos(r));
        }
    }
    for at in this.d_pud {
        show_circle(at, p::WINGS_R, p::WINGS_DROP_S);
    }
}

// [FFL 25549 x8 107.34; BM UniformStackSpread spread 5; AS: overlapping another player's circle is lethal]
fn death_storm_hit() {
    let live = d_alive_list();
    effect("thordan", ids::AID_LIGHTNING_STORM_AOE, live);
    for r in live {
        show_circle(pos(r), p::DEATH_STORM_R, 0.6);
    }
    for r in live {
        for o in live {
            if o != r && pos(o).distance(pos(r)) < p::DEATH_STORM_R && this.d_once("ls:" + r) {
                fail(t("dsr-p5-fail-d-storm", #{ who: role_ref(r) }));
            }
        }
    }
}

// ---- twisters (BM: Twisters 1.1 s after the spreads = dive + 1.3, as in Wrath (FFL armed +1.32); AS: spawn +1.09, armed +2.11 UNVERIFIED; gone with ring 5 + 0.6 (BM), AS 113.05) -----------------

fn death_twisters_show() {
    for at in this.d_twisters {
        show_circle(at, p::TWISTER_R, p::DEATH_TWISTER_LIFE_S);
    }
}

fn death_twisters_arm() {
    this.d_tw_on = true;
    this.d_tick_on = true;
    this.death_tick();
}

fn death_twisters_end() {
    this.d_tw_on = false;
    this.d_twisters = [];
}

fn death_tick() {
    if !this.d_tick_on {
        return;
    }
    if this.d_tw_on {
        for at in this.d_twisters {
            for r in alive_in_circle(at, p::TWISTER_R) {
                if this.d_once("tw:" + r) {
                    fail(t("dsr-p5-fail-twister", #{ who: role_ref(r) }));
                }
            }
        }
    }
    // a doomed player stands in a puddle: the Doom is gone and the puddle is used up [AS CleanseInPuddles; BM puddle range 4]
    let i = 0;
    while i < this.d_pud.len() {
        let at = this.d_pud[i];
        let used = false;
        if this.d_pud_on {
            for r in alive_in_circle(at, p::WINGS_R) {
                if !used && has_status(r, "doom") {
                    remove_status(r, "doom");
                    used = true;
                }
            }
        }
        if used {
            this.d_pud.remove(i);
        } else {
            i += 1;
        }
    }
    after(0.25, "death_tick");
}

// ---- the knights of the Playstation (AS Death + 27.5; FFL 25310 source: Charibert at radius 9, east of the warrior in 5 of 5 kills; Noudenet: AS bearing 180 from the warrior, not in the logs) ---------

fn death_knights() {
    spawn_npc("charibert", "charibert", this.d_at(p::CASTER_R, 0.0), this.d_wb + 270.0);
    spawn_npc("noudenet", "noudenet", this.d_at(0.0, -p::CASTER_R), this.d_wb);
    spawn_npc("grinnaux", "grinnaux", center(), this.d_wb);
    for k in ["charibert", "noudenet", "grinnaux"] {
        set_targetable(k, false);
    }
}

// the puddles open [AS PuddleOpens Death + 31.3 = FFL 117.45; BM voidzones +2.6 after the gaze cast start = 117.95; FFL 27542 cast end 117.23]
fn death_puddles_open() {
    this.d_pud_on = true;
    for at in this.d_pud {
        show_circle(at, p::WINGS_R, p::WINGS_OPEN_S);
    }
}

// ---- Heavensflame: the symbols (AS SymbolsMarked FFL 115.2; BM "icons ~0.1 s before the cast start") -----------------------------------------------------

// [AS HandOutSymbols: the two players farthest from the centre take the circles; a doom takes a square or a triangle (random order), the plain players the crosses and what is left. FFL: the circles were on
// the two outer dooms and the crosses on two plain players in 5 of 5 kills; LPDU sheet: "far dooms bait circle"; the rule "farthest from the centre" is AS only [to confirm]]
fn death_marks() {
    let live = d_alive_list();
    this.d_sym = #{};
    this.d_need = #{ circle: 2, triangle: 2, cross: 2, square: 2 };
    // the two farthest from the centre, farthest first (insertion sort: 8 entries)
    let order = [];
    for r in live {
        let at = order.len();
        for i in 0..order.len() {
            if at == order.len() && pos(r).distance(center()) > pos(order[i]).distance(center()) {
                at = i;
            }
        }
        order.insert(at, r);
    }
    for i in 0..2 {
        if i < order.len() {
            this.d_take(order[i], "circle");
        }
    }
    let rest = [];
    for r in live {
        if !this.d_sym.contains(r) {
            rest.push(r);
        }
    }
    let first = if choice("p5_flame_square") == 0 { "square" } else { "triangle" };
    let second = if first == "square" { "triangle" } else { "square" };
    let sq = [first, second];
    // the dooms in the rest: square, triangle (a third or fourth takes what is left)
    let k = 0;
    for r in rest {
        if this.d_doom.contains(r) {
            let s = if k < 2 { sq[k] } else { "cross" };
            if this.d_need[s] > 0 {
                this.d_take(r, s);
            }
            k += 1;
        }
    }
    // the plain players: the drawn cross pair first (when they are plain players), then the others in role order (reversed when the partner roll says so)
    let crosses = choice_items("p5_flame_cross");
    let plain = [];
    let others = [];
    for r in rest {
        if !this.d_sym.contains(r) {
            if crosses.contains(r) {
                plain.push(r);
            } else {
                others.push(r);
            }
        }
    }
    if choice("p5_flame_swap") == 1 {
        others.reverse();
    }
    for r in plain + others {
        let pick = "";
        for s in ["cross", sq[0], sq[1], "circle"] {
            if pick == "" && this.d_need[s] > 0 {
                pick = s;
            }
        }
        if pick != "" {
            this.d_take(r, pick);
        }
    }
    for r in live {
        if this.d_sym.contains(r) {
            headmarker(r, this.d_icon(this.d_sym[r]));
        }
    }
    if debug_enabled("p5") { debug(`[P5 ${now()}] death marks doom=${this.d_doom} sym=${this.d_sym} pos=` + roles().map(|r| r + ":" + pos(r))); }
}

fn d_take(r, s) {
    this.d_sym[r] = s;
    this.d_need[s] = this.d_need[s] - 1;
}

fn d_icon(s) {
    if s == "circle" {
        ids::ICON_HEAVENSFLAME_CIRCLE
    } else if s == "triangle" {
        ids::ICON_HEAVENSFLAME_TRIANGLE
    } else if s == "cross" {
        ids::ICON_HEAVENSFLAME_CROSS
    } else {
        ids::ICON_HEAVENSFLAME_SQUARE
    }
}

fn death_flame_cast() {
    cast("charibert", ids::AID_HEAVENSFLAME, p::FLAME_CAST_S);
}

fn death_gaze_cast() {
    cast("thordan", ids::AID_DRAGONS_GAZE, p::GAZE_CAST_S);
}

fn death_faith_cast() {
    cast("grinnaux", ids::AID_FAITH_UNMOVING, p::FAITH_CAST_S);
    cast("noudenet", ids::AID_HOLY_METEOR, p::HOLY_METEOR_CAST_S);                // [BM: Faith Unmoving and Holy Meteor casts start together, 1.1 s after the gaze cast; BM 8.0 s]
}

// the chains: pairs with the same symbol [BM: "chains appear just as the gaze cast ends"; FFL status 769 15 s at 119.27; tether 9 as in P1]
fn death_chains() {
    this.d_pairs = [];
    let by = #{};
    for r in roles() {
        if this.d_sym.contains(r) && alive(r) {
            let s = this.d_sym[r];
            if !by.contains(s) {
                by[s] = [];
            }
            by[s].push(r);
        }
    }
    for s in ["circle", "triangle", "cross", "square"] {
        if !by.contains(s) {
            continue;
        }
        let g = by[s];
        if g.len() == 2 {
            this.d_pairs.push(g);
            tether(g[0], g[1], ids::TETHER_HEAVENSFLAME);
            add_status(g[0], "burning_chains", p::CHAINS_S);
            add_status(g[1], "burning_chains", p::CHAINS_S);
        }
    }
}

// ---- Faith Unmoving (FFL 25308 cast 120.42 from the centre) and the gaze (FFL 25553 120.46: Thordan at radius 25 and the eye at radius 40) ------------------------------------------------

fn death_faith() {
    effect("grinnaux", ids::AID_FAITH_UNMOVING, roles());
    for r in d_alive_list() {
        knockback(r, p::FAITH_KB, center());
    }
}

fn d_gaze_sources() {
    [pos("thordan"), d_ring_abs(this.d_eb, p::DEATH_EYE_R)]
}

// [AS: a gaze whose source is inside the front 90 degree arc is lethal (UNVERIFIED as lethal: the game gives Hysteria); BM GenericGaze: "face away from the caster"; P2 uses the same test]
fn death_gaze() {
    effect("thordan", ids::AID_DRAGONS_GAZE_AOE, []);
    for r in d_alive_list() {
        for s in this.d_gaze_sources() {
            if faces(r, s, p::GAZE_ARC / 2.0) && this.d_once("gz:" + r) {
                fail(t("dsr-p5-fail-d-gaze", #{ who: role_ref(r) }));
            }
        }
    }
}

// the chain still unbroken at the end of the Heavensflame cast [BM HolyChain "hit if the tether is not broken at the cast end", break distance 32; FFL: all chains gone 1.4 s after the knockback]
fn death_chain_end() {
    for g in this.d_pairs {
        let a = g[0];
        let b = g[1];
        if alive(a) && alive(b) && pos(a).distance(pos(b)) < p::CHAIN_BREAK {
            effect("charibert", ids::AID_HOLY_CHAIN, g);
            fail(t("dsr-p5-fail-d-chain", #{ a: role_ref(a), b: role_ref(b) }));
        }
        untether(a);
        remove_status(a, "burning_chains");
        remove_status(b, "burning_chains");
    }
    this.d_pairs = [];
}

// [FFL 25311 x8 at 122.97; BM HeavensflameAOE spread range 10; AS: a player inside two circles takes a lethal hit]
fn death_flame_hit() {
    let live = d_alive_list();
    effect("charibert", ids::AID_HEAVENSFLAME_AOE, live);
    for r in live {
        show_circle(pos(r), p::FLAME_AOE_R, 0.6);
        if this.d_sym.contains(r) {
            clear_headmarker(r, this.d_icon(this.d_sym[r]));
        }
    }
    for r in live {
        for o in live {
            if o != r && pos(o).distance(pos(r)) <= p::FLAME_AOE_R && this.d_once("hf:" + r) {
                fail(t("dsr-p5-fail-d-flame", #{ who: role_ref(r) }));
            }
        }
    }
}

// ---- the meteors (BM HolyMeteor 8.0 s cast: 8 Meteor Circle actors; AS: 8 at radius 14, 45 degrees apart; the sim has no damage: they go with the return of Thordan) -----------------------

fn death_meteors() {
    for i in 0..8 {
        let key = "meteor" + i;
        spawn_npc(key, "meteor_circle", d_ring_abs(45.0 * i, p::DEATH_METEOR_R), 0.0);
        set_targetable(key, false);
        this.d_meteors.push(key);
    }
}

// [cactbot: "Meteors targetable" when the last meteor is dead, then Ancient Quaga; FFL Quaga begincast 138.26: Thordan is back 0.35 s before, as after Wrath (to confirm: the timing depends on the
// damage of the group, which the sim has not)]
fn death_back() {
    for k in this.d_meteors {
        if exists(k) {
            remove_npc(k);
        }
    }
    this.d_meteors = [];
    for k in ["guerrique", "zephirin", "vedrfolnir", "darkscale", "vidofnir", "charibert", "noudenet", "grinnaux"] {
        if exists(k) {
            remove_npc(k);
        }
    }
    this.d_tick_on = false;
    this.d_active = false;
    clear_aggro("thordan");
    teleport("thordan", p::BOSS_AT);
    set_bearing("thordan", 0.0);
    set_targetable("thordan", true);
    set_aggro("thordan", this.holder);
    set_stationary("thordan", true);
}
