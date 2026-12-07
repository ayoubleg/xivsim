// Intermission "Rewind" (between P4 and P5): Ser Charibert, Ser Grinnaux, Ser Zephirin and the Spear of the Fury come back, then Haurchefant blocks the spear. State, spawns, Haurchefant, Pierce, end of the phase.
// The sequence of Planar Prison, Spear of the Fury, Shockwaves, Brightwing, Skyblind and Pure of Heart is the one of the end of P1 (mechanics/rewind.rhai). New here: Haurchefant, the tank LB3, the 27 mitigated Shockwaves, Pierce.
// Sources: see params.toml and docs/tech/dsr-intermission.md. FFL = FF Logs medians of the 5 kills (phase 5), BM = BossMod DSW2 (P4Intermission.cs, DSW2States.cs), LPDU = P4 + Rewind video transcript.

fn setup() {
    // ---- the only random element of the phase: does the party kill the spear before Pierce lands on Haurchefant? (the sim has no HP: choice inter_enrage, like p7_enrage) ----
    this.over = false;                                                              // the spear is dead (choice inter_enrage = 0, from the end of its Pierce cast)
    // ---- state of the running mechanics ----
    this.hit_wing = [];                                                             // roles already hit by a Brightwing cone
    this.sky_roles = [[], [], [], []];                                              // per Brightwing round: the 2 roles with Skyblind
    this.sky_pos = [[], [], [], []];                                                // per round: the puddle positions
    this.prison = v(p::PRISON_CENTER.x, p::PRISON_CENTER.z);

    weather(p::WEATHER, 0.0);                                                       // [user video] the scenery of P1

    // Charibert is shown by his first cast (as in P1); the others are spawned with the Planar Prison (nothing in the logs before it: the first event of the phase is at 17.58)
    spawn_npc("charibert", v(p::CHARIBERT_PRISON.x, p::CHARIBERT_PRISON.z), 180.0);
    set_visible("charibert", false);
    set_targetable("charibert", false);
}

// [BM DSW2States.cs P4IntermissionCharibert: Haurchefant appears 6.6 s after the Pure of Heart begincast (the "Tank LB3" state, Haurchefant timeline event 0x11D3); LPDU: he appears south on the 1 marker and runs to the middle to block
// the spear, the tank LB3 is used the moment he shows up] FFL: Pure of Heart begincast 18.15, so 24.75; the spear lands at 27.58, so the run lasts 2.83 s. The tank LB3 itself is not a player action of the engine (docs/tech/dsr-intermission.md).
fn haurchefant_appears() {
    if !exists("haurchefant") {
        spawn_npc("haurchefant", v(p::HAURCHEFANT_START.x, p::HAURCHEFANT_START.z), 270.0);
        set_targetable("haurchefant", false);
    }
    face_point("haurchefant", v(p::HAURCHEFANT_BLOCK.x, p::HAURCHEFANT_BLOCK.z));
    npc_move("haurchefant", v(p::HAURCHEFANT_BLOCK.x, p::HAURCHEFANT_BLOCK.z), p::HAURCHEFANT_RUN_S);
}

// [BM Phase4Intermission: "Spear appears" (ActorTargetable) 2.0 s after the Pure of Heart raidwide, then Pierce 2.7 s later (FFL 58.29 = 53.63 + 4.66; BM 4.7)] the party can attack the spear from here
fn spear_targetable() {
    pure_appear();
    if exists("spear") {
        set_targetable("spear", true);
    }
}

// [FFL 26971 begincast 58.29 in 5 of 5 kills, never completed; BM Pierce: SpearOfTheFury -> Haurchefant, 11.0 s cast, "kill target (enrage)"]
fn pierce_cast() {
    if exists("spear") && exists("haurchefant") {
        cast("spear", ids::AID_PIERCE, p::PIERCE_CAST_S, #{ target: "haurchefant" });
    }
}

// The party kills the spear (choice inter_enrage = 0). The kill time is not in any source (the logs hold no HP and no Pierce cast ever completes in 5 of 5 kills, so the spear dies before 69.29): the sim puts it
// at the last instant it can, 0.1 s before the end of the Pierce cast (rule R23 of the pack).
fn spear_dies() {
    if choice("inter_enrage") == 0 {
        this.over = true;
        remove_npc("spear", #{ fx: "die" });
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

// [FFL: phase length of the 5 kills, median 82.66 = the Incarnation begincast of P5] everything of the phase goes
fn inter_end() {
    for k in ["charibert", "grinnaux", "zephirin", "spear", "haurchefant"] {
        if exists(k) {
            remove_npc(k);
        }
    }
}
