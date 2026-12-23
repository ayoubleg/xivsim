// P4: the Eyes (Left Eye = east, Right Eye = west, Estinien in the middle). State, spawns, helpers, souls, auto attacks, Resentment, Hatebound, end of the phase.
// Sources: FFL = FF Logs medians of the 5 kills (docs/tech/dsr-fflogs.md, tools/fflogs/p4_positions.py), BM = BossMod DSW2 (DSW2States.cs Phase4Eyes, P4Hatebound.cs), BMR = BossMod
// Reborn (same facts), LAY = the cross-check source, preset and script (facts only, see docs/tech/dsr-p4.md), AS = AsuMech P4Eyes ("[AS Sc:N]" scenario, "[AS Ai:N]" bot; AGPL: facts only), LPDU sheet and P4 video transcript
// (the sheet and the video win). See timeline.toml, params.toml and docs/tech/dsr-p4.md. Compass bearings are degrees (0 = north).

fn setup() {
    // ---- choices (the random elements of the game, exposed in choices.toml) ----
    this.soul_to = roles()[choice("p4_soul")];                           // [AS St:SoulMarked]
    this.red = #{};                                                      // role -> true while it holds the red tether (Clawbound)
    let first = choice_items("p4_red");                                  // [AS St:FirstRed]
    for r in roles() {
        this.red[r] = first.contains(r);
    }
    this.dive_pick = [];                                                 // [AS St:DivePicks] ranks of the two red holders dived, per Mirage Dive
    for k in 1..5 {
        this.dive_pick.push(choice_items("p4_dive" + k));
    }
    // ---- state of the running mechanics ----
    this.orbs = [];                 // [#{ key, at, gilded, popped, stage }]
    this.orb_t0 = 0.0;
    this.tethered = false;          // the red / blue tethers exist (Hatebound -> end of the phase)
    this.dive_hits = [];            // per Mirage Dive: the roles it was aimed at (visible to the players: the circles and the debuff)
    this.dive_pos = [];             // per Mirage Dive: [[role, position at the hit]]
    this.dive_keys = [];            // dragon keys of the dives in flight

    weather(p::WEATHER, 0.0);

    // ---- the eyes stand together at the centre until they drift apart [FFL 29050 TeleportEye 0.00: (97.98 ; 99.99) and (102.00 ; 100.00)]; Estinien stands between them ----
    show_eyes();
    spawn_npc("alphinaud", p::ALPHINAUD, 0.0);   // [AS Sc:SpawnAlphinaud facing north]
    spawn_npc("haurchefant", v(97.0, 102.0), 0.0);                       // [AS Sc:SpawnYsayleAndHaurchefant (-3 ; 2) and (3 ; 2)]
    spawn_npc("ysayle", v(103.0, 102.0), 0.0);
}

// ---- helpers -------------------------------------------------------------------------------------------------------------------

fn rm(key) {
    if exists(key) {
        remove_npc(key);
    }
}

fn is_tank(r) {
    r == "t1" || r == "t2"
}

fn alive_in_circle(at, r) {
    let out = [];
    for q in roles_where(|x| in_circle(x, at, r)) {
        if alive(q) {
            out.push(q);
        }
    }
    out
}

// ---- start of the phase ----------------------------------------------------------------------------------------------------------

// [FFL 29050 at 0.00; AS Sc:EyesDriftApart 14.46 = FFL 0.01] the eyes drift apart to their spots; [AS Sc:MarkSouls 12.36 = FFL -2.09: before the phase clock starts, shown at 0.00]
// C/D: Haurchefant and Ysayle link up before the phase clock starts. Show both Soul links and icons at the existing phase-start cue.
fn eyes_appear() {
    separate_eyes();
    headmarker(this.soul_to, ids::ICON_SOUL_OF_FRIENDSHIP);
    tether("haurchefant", this.soul_to, ids::TETHER_SOUL_OF_FRIENDSHIP_DEVOTION);
    headmarker("alphinaud", ids::ICON_SOUL_OF_DEVOTION);
    tether("ysayle", "alphinaud", ids::TETHER_SOUL_OF_FRIENDSHIP_DEVOTION);
}

// [AS Sc:EyesEngage 17.30 = FFL 2.85] the eyes become targetable; each tank holds one eye: the main tank the west one (FFL: the Warrior is hit by the eye at (89.98 ; 99.99) in the kill where the
// two eyes are told apart) and the off tank the east one [to confirm: the logs only show one tank per eye]
fn eyes_engage() {
    set_targetable("eye_w", true);
    set_targetable("eye_e", true);
    set_aggro("eye_w", "t1");
    set_aggro("eye_e", "t2");
    set_stationary("eye_w", true);
    set_stationary("eye_e", true);
}

// [FFL cactbot "Soul of Friendship" 3.0; AS Sc:GrantSouls 17.49 = FFL 3.04] Haurchefant's Soul reaches whoever stands within 5 of the marked player, Ysayle's whoever stands within 5 of Alphinaud;
// only a player under both can hurt the eyes (AS: the others die; kept as a fail, the sim does not compute the damage to the eyes)
fn souls_grant() {
    let friend_at = pos(this.soul_to);
    // Replay 26821 / 26822: one impact per marked actor. The surrounding
    // players receive both statuses without repeating the two large effects.
    effect("haurchefant", ids::AID_SOUL_OF_FRIENDSHIP, [this.soul_to]);
    effect("ysayle", ids::AID_SOUL_OF_DEVOTION, ["alphinaud"]);
    for r in roles() {
        if !alive(r) {
            continue;
        }
        let f = in_circle(pos(r), friend_at, p::SOUL_R);
        let d = in_circle(pos(r), p::ALPHINAUD, p::SOUL_R);
        if f {
            add_status(r, "soul_of_friendship", p::SOUL_S);
        }
        if d {
            add_status(r, "soul_of_devotion", p::SOUL_S);
        }
        if !f || !d {
            fail(t("dsr-p4-fail-soul", #{ who: role_ref(r) }));
        }
    }
    untether("haurchefant");
    untether("ysayle", "alphinaud");
    clear_headmarker(this.soul_to, ids::ICON_SOUL_OF_FRIENDSHIP);
    clear_headmarker("alphinaud", ids::ICON_SOUL_OF_DEVOTION);
}

// [AS Sc:SpawnYsayleAndHaurchefant fade 19.30 = FFL 4.85]
fn souls_leave() {
    rm("haurchefant");
    rm("ysayle");
}

// The soul check still uses the original south position. The NPC walks
// to the casting spot after it, then assists the party with visual spells.
fn alphinaud_approach() {
    face_point("alphinaud", p::ALPHINAUD_CAST_AT);
    npc_move("alphinaud", p::ALPHINAUD_CAST_AT, 1.28);
}

fn alphinaud_aim(west) {
    face_point("alphinaud", if west { p::EYE_W } else { p::EYE_E });
}

fn alphinaud_cast(second, eye) {
    let aid = if second { ids::AID_ALPHINAUD_VISUAL2 } else { ids::AID_ALPHINAUD_VISUAL1 };
    cast("alphinaud", aid, 1.7, #{ target: eye });
    after(1.95, "alphinaud_hit", [aid, eye]);
}

fn alphinaud_hit(aid, eye) {
    effect("alphinaud", aid, [eye]);
}

fn alphinaud_instant(eye) {
    effect("alphinaud", ids::AID_ALPHINAUD_VISUAL3, [eye]);
}

fn estinien_pose() {
    model_state("estinien", 27, 0.0);
}

// [FFL 26811 median of the 5 kills, 14 per eye; the 15th of one kill is not kept] the eyes hit their tanks: one tank each, from the first Attack to the last before the Steep in Rage
fn eye_auto() {
    for k in ["eye_w", "eye_e"] {
        let tank = aggro(k);
        if tank != "" && alive(tank) && exists(k) {
            effect(k, ids::AID_AUTO_ATTACK_EYE, [tank]);
        }
    }
}

// [FFL 26810 cast 10.25, source Estinien at (100 ; 100); BM P4Resentment "Raidwide"; AS: Bleeding after it] raidwide with a bleed
fn resentment() {
    effect("estinien", ids::AID_RESENTMENT, roles());
    for r in roles() {
        if alive(r) {
            add_status(r, "bleeding", p::BLEED_S);
        }
    }
}

// [FFL 26814 begincast 15.64, cast 18.62 (2.98 s); BM: both eyes cast it at the same time] Hatebound
fn hatebound_cast() {
    cast("eye_w", ids::AID_HATEBOUND, p::HATEBOUND_CAST_S);
    cast("eye_e", ids::AID_HATEBOUND, p::HATEBOUND_CAST_S);
}

fn hatebound_hit() {
    effect("eye_w", ids::AID_HATEBOUND);
    effect("eye_e", ids::AID_HATEBOUND);
}

// [FFL 26813 begincast 64.70, 6.0 s cast (BM)] Steep in Rage: the LPDU video kills both eyes before the cast ends ("we kill it here before it actually goes through"); the sim does not compute damage,
// so the eyes die at the FFL median end of the phase (timeline.toml eyes_die), before the raidwide
fn steep_cast() {
    cast("eye_w", ids::AID_STEEP_IN_RAGE, p::STEEP_CAST_S);
    cast("eye_e", ids::AID_STEEP_IN_RAGE, p::STEEP_CAST_S);
}

// [FFL: phase 4 lasts 68.5 to 72.0 s, median 69.31 s, on the HP of the eyes] both eyes die; the tethers, the debuffs and the orbs go with them (R23: a mechanic stops drawing when it ends)
fn eyes_die() {
    untether_all();
    for r in roles() {
        for k in ["clawbound", "fangbound", "soul_of_friendship", "soul_of_devotion", "bound_and_determined"] {
            if has_status(r, k) {
                remove_status(r, k);
            }
        }
    }
    this.tethered = false;
    for o in this.orbs {
        rm(o.key);
    }
    for k in this.dive_keys {
        rm(k);
    }
    remove_npc("eye_w", #{ fx: "die" });
    remove_npc("eye_e", #{ fx: "die" });
    // The two witnesses remain here until their own Rewind exit animations.
    rm("haurchefant");
    rm("ysayle");
}
