// P3: Nidhogg. State, spawns, helpers, enrage and kill.
// Sources: FFL = FF Logs medians of the 5 kills (docs/tech/dsr-fflogs.md), BM2 = BossMod DSW2 (DSW2States.cs Phase3Nidhogg, P3DiveFromGrace.cs,
// P3DarkdragonDiveCounter.cs, DSW2.cs), AS = AsuMech P3Nidhogg ("[AS Sc:N]" scenario, "[AS St:N]" state; AGPL: facts only), LPDU sheet and P3 video
// transcript (the sheet and the video win). See timeline.toml, params.toml and docs/tech/dsr-p3.md. Bearings are compass degrees (0 = north).

fn setup() {
    // ---- choices (the random elements of the game, exposed in choices.toml) ----
    // Dive from Grace numbers [AS St:57-73; LPDU video: three players get 1, two get 2, three get 3, "completely random"]
    this.l1 = choice_items("p3_line1");                                  // the three players with 1
    let rest = [];
    for r in roles() {
        if !this.l1.contains(r) {
            rest.push(r);
        }
    }
    let ranks = choice_items("p3_line3");                                // which three of the five left (by rank, in role order) get 3
    this.l3 = [];
    this.l2 = [];
    for i in 0..5 {
        if ranks.contains((i + 1).to_string()) {
            this.l3.push(rest[i]);
        } else {
            this.l2.push(rest[i]);
        }
    }
    this.lines = [this.l1, this.l2, this.l3];
    this.line_of = #{};
    for n in 0..3 {
        for r in this.lines[n] {
            this.line_of[r] = n + 1;
        }
    }
    // Arrows [AS St:78-95]: a line has arrows (one up, one down, the third plants) or none (everybody plants)
    let arrow_sets = [[3], [1, 2], [2], [1], [2, 3], [1, 3]];
    let al = arrow_sets[choice("p3_arrow_lines")];
    this.arrow_lines = al;
    let pair2 = if choice("p3_arrows_2") == 0 { ["up", "down"] } else { ["down", "up"] };
    let perms = [choice_items("p3_arrows_1"), pair2, choice_items("p3_arrows_3")];
    this.arrow = #{};
    for n in 0..3 {
        for i in 0..this.lines[n].len() {
            this.arrow[this.lines[n][i]] = if al.contains(n + 1) { perms[n][i] } else { "plant" };
        }
    }
    // Gnash and Lash / Lash and Gnash [AS St:100-101; FFL: first and second casts differ in 5 of 5 kills]
    let w = choice("p3_wheels");
    this.lash_first = [[false, true, false, true][w], [true, false, false, true][w]];
    // Eye of the Tyrant: a player who is not diving in that round [AS St:StackTarget]
    this.eye_t = [];
    for k in 0..2 {
        let div = this.lines[[0, 2][k]];
        let nd = [];
        for r in roles() {
            if !div.contains(r) {
                nd.push(r);
            }
        }
        this.eye_t.push(nd[choice(["p3_eye_1", "p3_eye_2"][k])]);
    }
    // the four Darkdragon Dive towers (NE, SE, SW, NW) and the Soul Tethers [AS St:TowerSoakerSets, QuietTower, SoulTetherTargets]
    let set = p::TOWER4_SETS[choice("p3_tower_set")];
    let perm = choice_items("p3_tower_perm");
    this.need4 = [0, 0, 0, 0];
    for i in 0..4 {
        this.need4[parse_int(perm[i])] = set[i];
    }
    this.quiet = choice("p3_quiet_tower");
    this.tether_to = choice_items("p3_tethers");                         // [held by Nidhogg, held by the quiet tower's dragon]
    // ---- state of the running mechanics ----
    this.dtowers = [[], [], []];    // per dive: [[tower centre (Vec2), diver role], ...] (the tower is left where the dive lands)
    this.dives = [];                // dragon keys of the current dive round
    this.geir = [];                 // [[dragon key, origin, bearing]] Geirskogul axes locked at cast start
    this.eye_at = center();
    this.tk4 = [];                  // dragon keys of the four towers
    this.tethers = [];              // [[source key, holder role]]
    this.soul_inside = [[], []];    // players already inside each Soul Tether beam
    this.lance_b = 0.0;
    this.hit_by = #{};              // role -> number of dive circles on it

    weather(p::WEATHER, 0.0);

    // ---- Nidhogg: on the centre, hidden and untargetable until the Final Chorus raidwide [BM2 DSW2States P3FinalChorus: "Raidwide + Reappear"] ----
    spawn_npc("nidhogg", center(), 0.0);
    set_visible("nidhogg", false);
    set_targetable("nidhogg", false);
}

fn norm(b) {
    let x = b % 360.0;
    if x < 0.0 {
        x += 360.0;
    }
    x
}

// point at a compass bearing and a distance from the centre
fn ab(bearing, r) {
    center() + bearing_dir(bearing) * r
}

fn rm(key) {
    if exists(key) {
        remove_npc(key);
    }
}

fn is_tank(r) {
    r == "t1" || r == "t2"
}

fn others(list, skip) {
    let out = [];
    for r in list {
        if r != skip {
            out.push(r);
        }
    }
    out
}

// roles alive and inside a circle
fn alive_in_circle(at, r) {
    let out = [];
    for q in roles_where(|x| in_circle(x, at, r)) {
        if alive(q) {
            out.push(q);
        }
    }
    out
}

// [FFL 26377 cast 2.32] Final Chorus raidwide; Nidhogg reappears with it [BM2 P3FinalChorus]
fn final_chorus_hit() {
    set_visible("nidhogg", true);
    helper_impact("final_chorus", ids::AID_FINAL_CHORUS_AOE, center(), 180.0, roles());
}

// [AS Sc:NidhoggEngages 10.00, 4.10 s before the first Attack] Nidhogg turns on the main tank and stays on the spot (the tank stands against his hitbox)
fn nidhogg_engage() {
    set_targetable("nidhogg", true);
    set_aggro("nidhogg", "t1");
    set_stationary("nidhogg", true);
}

// [BM2 DSW2.cs AutoAttackP3 / AS Sc:AutoAttack] his auto attack is a line through his target: 60 long, 3 wide. Only the tank may stand in it.
fn auto_attack() {
    let tank = aggro("nidhogg");
    if tank == "" || !alive(tank) {
        return;
    }
    let o = pos("nidhogg");
    let b = bearing_of(pos(tank) - o);
    if debug_enabled("p3") { debug(`[P3 ${now()}] auto b=${b} ${roles().map(|r| r + ":" + pos(r))}`); }
    face_point("nidhogg", pos(tank));
    effect("nidhogg", ids::AID_AUTO_ATTACK_P3, [tank]);
    for r in roles_where(|q| in_rect(q, o, b, p::AUTO_LEN, p::AUTO_HALF_W * 2.0)) {
        if alive(r) && r != tank && !is_tank(r) {
            fail(t("dsr-p3-fail-auto", #{ who: role_ref(r) }));
        }
    }
}

// [BM2 DSW2States Phase3Nidhogg: ActorCast(RevengeOfTheHordeP3, 1.5, 11, "Enrage")]
fn enrage_cast() {
    cast("nidhogg", ids::AID_REVENGE_OF_THE_HORDE_P3, p::REVENGE_CAST_S);
}

// R23: Nidhogg dies 0.1 s before the end of the Revenge of the Horde cast (FFL: the phase ends on his HP in every kill, before the cast ends)
fn nidhogg_dies() {
    remove_npc("nidhogg", #{ fx: "die" });
    for k in this.dives {
        rm(k);
    }
    for k in this.tk4 {
        rm(k);
    }
}

fn eyes_weather() {
    weather(p::WEATHER_EYES, 1.0);
}

fn alphinaud_appears() {
    spawn_npc("alphinaud", p::ALPHINAUD, 0.0);
    npc_fx("alphinaud", "timeline", 7756);
}

fn souls_appear() {
    spawn_npc("haurchefant", v(97.0, 102.0), 0.0);
    spawn_npc("ysayle", v(103.0, 102.0), 0.0);
    for key in ["haurchefant", "ysayle"] {
        npc_fx(key, "timeline", 7756);
    }
}
