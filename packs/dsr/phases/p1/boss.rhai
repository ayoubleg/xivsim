// P1: Ser Adelphel, Ser Grinnaux (door boss), Ser Charibert, Ser Zephirin. State, spawns, enrage and kill.
// Sources: BM1 = BossMod DSW1 (DSW1States.cs, components), CB = cactbot timeline (see timeline.toml and docs/tech/dsr-p1.md).

fn setup() {
    // ---- choices (random elements of the game, exposed in choices.toml) ----
    this.bash_tank = p::BASH_TANK;                                                  // LPDU video: the OT takes the tether
    this.blaze_target = ["h1", "h2", "m1", "m2", "r1", "r2"][choice("p1_blaze_target")];
    this.slash_first = choice_items("p1_slash_first");                              // the 4 roles marked first
    let rest = [];
    for r in roles() {
        if !this.slash_first.contains(r) {
            rest.push(r);
        }
    }
    this.slash_second = rest;                                                       // BM1/LPDU: the other 4 are marked the second time
    this.adelphel_card = choice("p1_adelphel_cardinal") * 90.0;                    // 0 N, 90 E, 180 S, 270 W (bearing of the cardinal Adelphel jumps to)
    this.adelphel_sgn = if choice("p1_adelphel_dash") == 0 { 1.0 } else { -1.0 }; // +1 = dashes clockwise to the next cardinal, -1 = counter-clockwise
    this.dim_kind = 0;                                                              // 0 = Empty Dimension (donut), 1 = Full Dimension (circle)
    this.dimension2 = choice("p1_dimension2");
    // ---- state of the running mechanics ----
    this.marked = [];                                                               // roles holding the Hyperdimensional Slash icon
    this.tears = [];                                                                // Aetherial Tear positions (Vec2)
    this.blade_stage = 0;                                                           // 0 before Adelphel's first return, 1 after, 2 after the Execution
    this.flares = [];                                                               // 11 Bright Flare offsets from the centre (BM1 ShiningBladeFlares)
    this.flame_bearing = #{};                                                       // role -> compass bearing of its Heavensflame spot (LPDU)
    this.flame_icon = #{};                                                          // role -> icon id
    this.flame_pairs = [];                                                          // [[a, b], ...] chained pairs
    this.hit_wing = [];                                                             // roles already hit by a Brightwing cone
    this.sky_roles = [[], [], [], []];                                              // per Brightwing round: the 2 roles with Skyblind
    this.sky_pos = [[], [], [], []];                                                // per round: the puddle positions
    this.prison = v(p::PRISON_CENTER.x, p::PRISON_CENTER.z);

    weather(p::WEATHER_START, 0.0);                                                 // [AS DsrZone.cs:19, :26] P1 = weather 2 (fair skies)

    // ---- the knights. LPDU sheet: MT (t1) takes Grinnaux, OT (t2) takes Adelphel. Both start on the centre facing north [AS :300-301] ----
    spawn_npc("adelphel", v(p::ADELPHEL_START.x, p::ADELPHEL_START.z), 0.0);
    spawn_npc("grinnaux", v(p::GRINNAUX_START.x, p::GRINNAUX_START.z), 0.0);
    set_aggro("adelphel", "t2");
    set_aggro("grinnaux", "t1");
    // BM1 OID comment: Charibert is initially untargetable; he is shown by his casts.
    spawn_npc("charibert", v(p::CHARIBERT_DOOR.x, p::CHARIBERT_DOOR.z), 180.0);
    set_visible("charibert", false);
    set_targetable("charibert", false);
}

// CB 127.4 "The Bull's Steel" / "Brightblade's Steel" (soft enrage), BM1 3.0 s casts started together on the timeout
fn enrage_cast() {
    cast("adelphel", ids::AID_BRIGHTBLADES_STEEL, p::ENRAGE_CAST_S);
    cast("grinnaux", ids::AID_THE_BULLS_STEEL, p::ENRAGE_CAST_S);
}

// R23: both knights die 0.1 s before the end of the enrage cast. Everything they drew or marked goes with them.
fn doors_die() {
    remove_npc("adelphel", #{ fx: "die" });
    remove_npc("grinnaux", #{ fx: "die" });
    this.clear_tears();
}

fn clear_tears() {
    let n = this.tears.len();
    for i in 1..(n + 1) {
        if exists("tear_" + i) {
            remove_npc("tear_" + i);
        }
    }
    this.tears = [];
}

// Aetherial Tear position of a Hyperdimensional Slash target: BM1 TearPosition = centre + ClampToBounds(50 * direction)
// in the square arena of half side 22 (the direction scaled until its larger coordinate is 22).
fn tear_pos(at) {
    let c = center();
    let d = at - c;
    if d.length() < 0.01 {
        d = v(0.0, -1.0);
    }
    let m = if d.x.abs() > d.z.abs() { d.x.abs() } else { d.z.abs() };
    c + d * (p::TEAR_EDGE / m)
}

// [AS :225-227] Thordan arrives: Layout 0x1E + Map 765 + weather 45 (Oppression), 42.81 s after the kill (decor: not scripted here).
// Transition time is [inferred] (AS switches at once).
fn weather_thordan() {
    weather(p::WEATHER_THORDAN, 1.0);
}
