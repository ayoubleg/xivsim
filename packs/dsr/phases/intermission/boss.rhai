// Intermission "Rewind" (between P4 and P5): Ser Charibert, Ser Grinnaux, Ser Zephirin and the Spear of the Fury come back, then Haurchefant blocks the spear. State, spawns, Haurchefant, Pierce, end of the phase.
// The sequence of Planar Prison, Spear of the Fury, Shockwaves, Brightwing, Skyblind and Pure of Heart is the one of the end of P1 (mechanics/rewind.rhai). New here: Haurchefant, the tank LB3, the 27 mitigated Shockwaves, Pierce.
// Sources: see params.toml and docs/tech/dsr-intermission.md. FFL = FF Logs medians of the 5 kills (phase 5), BM = BossMod DSW2 (P4Intermission.cs, DSW2States.cs), LPDU = P4 + Rewind video transcript.

fn setup() {
    this.over = false;
    this.spear_mitigated = false;
    // ---- state of the running mechanics ----
    this.hit_wing = [];                                                             // roles already hit by a Brightwing cone
    this.sky_roles = [[], [], [], []];                                              // per Brightwing round: the 2 roles with Skyblind
    this.sky_pos = [[], [], [], []];                                                // per round: the puddle positions
    this.prison_outside = [];
    this.prison = v(p::PRISON_CENTER.x, p::PRISON_CENTER.z);

    // Both witnesses remain in the courtyard after the eyes disappear.
    weather(p::WEATHER_COURTYARD, 0.0);
    spawn_npc("estinien", center(), 180.0);
    spawn_npc("alphinaud", p::ALPHINAUD_EXIT, p::ALPHINAUD_FACING);
    set_targetable("estinien", false);
    set_targetable("alphinaud", false);
    model_state("estinien", 27, 0.0);
    model_state("alphinaud", 12, 0.0);
    npc_fx("estinien", "timeline", 4580);
    npc_fx("alphinaud", "timeline", 8956);

    // The knights appear together before the first Planar Prison cast.
    spawn_npc("charibert", v(p::CHARIBERT_PRISON.x, p::CHARIBERT_PRISON.z), 180.0);
    set_visible("charibert", false);
    set_targetable("charibert", false);
}

fn estinien_hidden() {
    set_visible("estinien", false);
}

fn witnesses_leave() {
    remove_npc("estinien");
    remove_npc("alphinaud");
}

fn return_to_bridge() {
    weather(p::WEATHER, 0.0);
}

// Haurchefant's replay root is at centre, facing east. The state 27 entrance
// animation moves him into the shield pose without moving that root.
fn haurchefant_appears() {
    if !exists("haurchefant") {
        spawn_npc("haurchefant", v(p::HAURCHEFANT_BLOCK.x, p::HAURCHEFANT_BLOCK.z), 90.0);
        set_targetable("haurchefant", false);
    }
}

// [Replay 06/12] SetModelState 27 starts the entrance and holds the shield pose.
fn haurchefant_pose() {
    if exists("haurchefant") {
        model_state("haurchefant", 27, 0.0);
    }
}

fn haurchefant_targetable() {
    if exists("haurchefant") {
        set_targetable("haurchefant", true);
    }
}

// [BM Phase4Intermission: "Spear appears" (ActorTargetable) 2.0 s after the Pure of Heart raidwide, then Pierce 2.7 s later (FFL 58.29 = 53.63 + 4.66; BM 4.7)] the party can attack the spear from here
fn spear_targetable() {
    if exists("spear") {
        // The simulated damage pace is selected by inter_enrage, as is the outcome of Pierce.
        set_hp_curve("spear", if choice("inter_enrage") == 0 { "rewind_spear_clear" } else { "rewind_spear_enrage" }, #{});
        set_targetable("spear", true);
    }
}

fn rewind_charibert_out() {
    set_targetable("charibert", false);
    knight_fades("charibert");
}

// [FFL 26971 begincast 58.29 in 5 of 5 kills, never completed; BM Pierce: SpearOfTheFury -> Haurchefant, 11.0 s cast, "kill target (enrage)"]
fn pierce_cast() {
    if exists("spear") && exists("haurchefant") {
        cast("spear", ids::AID_PIERCE, p::PIERCE_CAST_S, #{ target: "haurchefant" });
    }
}

// The sim resolves a successful spear kill 0.1 s before Pierce ends (R23).
fn spear_dies() {
    if choice("inter_enrage") == 0 {
        this.over = true;
        remove_npc("spear", #{ fx: "die" });
        if exists("haurchefant") {
            remove_status("haurchefant", "spear_guard");
            // In all 17 replays Haurchefant plays Pierce Success after the spear dies (median +0.17 s).
            after(0.17, "haurchefant_pierce_success");
            model_state("haurchefant", 28, p::HAURCHEFANT_RECOVERY_DELAY);
        }
    }
}

fn haurchefant_pierce_success() {
    if exists("haurchefant") {
        effect("haurchefant", ids::AID_PIERCE_SUCCESS, ["haurchefant"]);
    }
}

// [LPDU: "if Haurchefant dies and loses all his HP it's pretty much over"; cactbot "Pierce Enrage", Ascalon's Mercy Concealed from Thordan "if Haurchefant dies and it loops"; BM: Pierce is the kill-target enrage]
fn pierce_lands() {
    if !this.over && exists("haurchefant") {
        effect("spear", ids::AID_PIERCE, ["haurchefant"]);
        remove_npc("haurchefant", #{ fx: "die" });
        fail(t("dsr-inter-fail-pierce"));
    }
}

fn haurchefant_leaves() {
    if exists("haurchefant") {
        remove_npc("haurchefant");
    }
}

fn incarnation_room() {
    weather(p::WEATHER_INCARNATION, 1.0);
}

fn incarnation_arrival() {
    spawn_npc("thordan", "thordan_p5", center(), 0.0);
    set_targetable("thordan", false);
    npc_fx("thordan", "timeline", 7747);
}

// Keep Thordan and the two fallen dragons until the Incarnation cast opens P5.
fn inter_end() {
    for k in ["charibert", "grinnaux", "adelphel", "zephirin", "spear", "haurchefant"] {
        if exists(k) {
            remove_npc(k);
        }
    }
}
