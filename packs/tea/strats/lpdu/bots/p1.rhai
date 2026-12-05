// LPDU placements and bot decisions for P1. Positions: strat.toml [p1] (LPDU toolbox, P1:67-98).
// Source: tea_p1_seq.gd (P1); each function cites the lines it translates. Combat rules live in phases/p1.

// P1:168
fn setup() {
    teleport_all(frame("POS_PULL", 0.0));
}

// P1:178-197 (the boss reset, spawns and labels of P1:172-177, P1:186, P1:198-199 are the mechanics' skip_to)
fn skip_to(start) {
    let m = mech_state();
    if start == "tornadoes_1" {                                                             // P1:179-180 index 1
        teleport_all(frame("POS_PULL", 0.0));
    } else if start == "dolls" {                                                            // P1:181-189 index 2
        teleport_all(frame("POS_TORNADO_BAIT", m.north1));                                  // P1:182
        teleport("liquid", rel(point("BOSS_TORNADO_BAIT"), m.north1));                      // P1:183
        teleport("hand", rel(point("HAND_TORNADO_BAIT"), m.north1));                        // P1:184
        if m.hand_parting {                                                                 // P1:187
            teleport("hand", rel(point("HAND_PARTING"), m.north1));                         // P1:188
            teleport("t2", rel(spot("POS_DOLLS", "t2"), m.north1));                         // P1:189
        }
    } else if start == "protean_1" || start == "tank_tethers" {                             // P1:190 index 3, 4
        teleport_all(frame(if start == "protean_1" { "POS_PROTEAN_STACK" } else { "POS_TETHERS" }, m.north1));   // P1:191
        teleport("liquid", rel(point("BOSS_CENTER"), m.north1));                            // P1:192
        teleport("hand", rel(point("HAND_CENTER"), m.north1));                              // P1:193
    } else if start == "throttle" || start == "protean_2" {                                 // P1:194 index 5, 6
        teleport_all(frame("POS_P2_STACK", m.north2));                                      // P1:195
        teleport("liquid", rel(point("BOSS_CENTER"), m.north2));                            // P1:196
        teleport("hand", rel(point("HAND_CENTER"), m.north2));                              // P1:197
    }
}

// User ruling 2026-12-02 (R6, docs/night/user-rulings.md): the bosses follow their aggro holder (Living Liquid the
// MT, the Hand the OT, phases/p1/boss.rhai) as in the game. Godot moved them with npc_goto (P1:308, P1:353-354,
// P1:363, P1:493-494, P1:663-664); those explicit moves are gone: the tanks' own moves place the bosses.
//
// drag(): how a tank places its boss. The boss walks to its tank and stops `aggro_range` y short of it (hitbox +
// 0.5 + 2). So the tank walks `aggro_range` past the spot it wants for the boss (on the line from the boss through
// that spot), waits there until the boss has stopped on the spot, then steps to its own spot (the toolbox puts it
// about `aggro_range` from the boss spot, so the boss stays). The spots are the toolbox's (boss spot and tank spot).
// The tank gives up waiting after DRAG_MAX_WAIT_S (a cast roots the boss) and the drag ends if another move takes
// the tank elsewhere.
fn drag(tank, boss, boss_spot, tank_spot) {
    drag_and_hold(tank, boss, boss_spot, tank_spot, false);
}

// drag(), then (hold = true) the tank keeps the boss on that spot: set_stationary until the mechanic releases it.
fn drag_and_hold(tank, boss, boss_spot, tank_spot, hold) {
    if !exists(boss) {
        move(tank, tank_spot);
        return;
    }
    let d = boss_spot - pos(boss);
    if d.length() < sp::DRAG_ARRIVED_Y {
        move(tank, tank_spot);
        if hold { set_stationary(boss, true); }
        return;
    }
    let past = boss_spot + d.normalized() * aggro_range(boss);
    move(tank, past);
    after(sp::DRAG_POLL_S, "drag_wait", [tank, boss, boss_spot, past, tank_spot, hold, 0.0]);
}

fn drag_wait(tank, boss, boss_spot, past, tank_spot, hold, waited) {
    let dest = bot_destination(tank);
    if dest == () || dest.distance(past) > 0.01 {
        return;                                    // a later move sent the tank elsewhere: that drag is over
    }
    // placed: the tank is past the spot and the boss has stopped behind it (on the spot, up to the approach angle)
    let here = pos(tank);
    let placed = exists(boss) && here.distance(past) < sp::DRAG_ARRIVED_Y
        && pos(boss).distance(here) <= aggro_range(boss) + 0.05;
    if placed || !exists(boss) || waited >= sp::DRAG_MAX_WAIT_S {
        move(tank, tank_spot);
        if hold && exists(boss) { set_stationary(boss, true); }
    } else {
        after(sp::DRAG_POLL_S, "drag_wait", [tank, boss, boss_spot, past, tank_spot, hold, waited + sp::DRAG_POLL_S]);
    }
}

// P1:307-309 (P1:308 npc_goto of Living Liquid dropped: it walks to the MT)
fn pull() {
    move_step("POS_PULL", 0.0);                                                             // P1:309
}

// P1:350-354 (after the spawns of P1:348-349). P1:351-354 (the bosses dragged out 1.5 s later by npc_goto) replaced
// by the tanks dragging them to the same toolbox spots (toolbox P1 steps 3-4).
fn tornadoes_1() {
    let m = mech_state();
    move_step("POS_TORNADO_BAIT", m.north1);                                                // P1:350
    // The MT walks straight to its bait spot (its overshoot point for BOSS_TORNADO_BAIT would stand in the Liquid
    // Rage void zone): Living Liquid ends about 2 y west of the toolbox spot. The OT drags the Hand.
    drag("t2", "hand", rel(point("HAND_TORNADO_BAIT"), m.north1), rel(spot("POS_TORNADO_BAIT", "t2"), m.north1));
}

// P1:360-363 (after the label of P1:359): Parting, the OT brings the Hand back next to Living Liquid (P1:363
// npc_goto replaced by the OT dragging it to HAND_PARTING, toolbox step 5).
fn hand_posture() {
    let m = mech_state();
    if m.hand_parting {                                                                     // P1:360
        drag("t2", "hand", rel(point("HAND_PARTING"), m.north1), rel(spot("POS_DOLLS", "t2"), m.north1));   // P1:362-363
    }
}

// P1:380-389: each DPS grabs the doll closest to their LPDU spot. Returns [role, doll index] in pick order.
// strat_value (read only), called by the mechanics' dolls_spawn().
fn doll_picks(doll_pos) {
    let m = mech_state();
    let free = [0, 1, 2, 3];                                                                // P1:381
    let out = [];
    for role in sp::DOLL_DPS {                                                              // P1:382
        let at = rel(spot("POS_DOLLS", role), m.north1);                                    // P1:383
        let best = -1;                                                                      // P1:384
        for i in free {                                                                     // P1:385
            if best == -1 || doll_pos[i].distance(at) < doll_pos[best].distance(at) {       // P1:386-387
                best = i;                                                                   // P1:388
            }
        }
        free.retain(|x| x != best);                                                         // P1:389
        out.push([role, best]);
    }
    out
}

// P1:396-397
fn dolls_go() {
    let m = mech_state();
    let ot_dest = bot_destination("t2");
    move_step("POS_DOLLS", m.north1);
    if m.hand_parting && ot_dest != () {
        move("t2", ot_dest);                       // R6: the OT is still dragging the Hand (hand_posture): let it finish
    }
    // User rulings 2026-12-02 (R1, R6, docs/night/user-rulings.md): the OT keeps the Hand and the Hand follows it. With
    // Prayer the bosses must still be apart at the check (34.80), so the OT holds the Hand at its tornado-bait spot,
    // north-east, outside the Hand (toolbox P1 steps 3-4), through Fluid Swing / Fluid Strike (36.80): the cone points
    // outward. It brings the Hand back to Living Liquid when both tanks drag the bosses to the middle (bosses_center,
    // 43.0; toolbox step 5 "OT vokes hand back after fluid swing"). Bringing it back right after the strike (36.9, via
    // HAND_PARTING) sweeps the Hand past M1's doll, fed too early (tested: "fed above 25% HP" in the 8 Prayer runs).
    // The healers go straight to the middle (toolbox step 5, user script "Heals : milieu").
    if !m.hand_parting {
        move("t2", rel(spot("POS_TORNADO_BAIT", "t2"), m.north1));
    }
}

// R26 (user: "fais le provoke"; toolbox step 5 "OT vokes hand back after fluid swing", LPDU cheatsheet "MT provokes Hand & uses
// invuln for first set of busters"): right after the Prayer / Parting check the MT provokes the Hand (the Hand now follows and
// faces him) and uses his invulnerability, takes Fluid Swing + Fluid Strike (36.8) with it, then the OT provokes the Hand back.
// Bots only: a human tank does his own.
// The MT may stand out of Provoke's 25 y (the OT holds the Hand north-east, the MT is west): he steps toward it until in range
// (retries every 0.1 s, 1.5 s at most), provokes, then goes back to the spot he was walking to.
fn hand_swap_mt() {
    if !exists("hand") || is_human("t1") {
        return;
    }
    use_action("t1", "holmgang");
    hand_swap_try(bot_destination("t1"), 0.0);
}

fn hand_swap_try(back, waited) {
    if !exists("hand") || aggro("hand") == "t1" {
        return;
    }
    if use_action("t1", "provoke", "hand") {
        if back != () { move("t1", back); }
        return;
    }
    if waited >= 1.5 {
        if back != () { move("t1", back); }
        return;
    }
    let h = pos("hand");
    let me = pos("t1");
    if me.distance(h) > 22.0 {
        move("t1", h + (me - h).normalized() * 22.0);
    }
    after(0.1, "hand_swap_try", [back, waited + 0.1]);
}

fn hand_swap_back() {
    if !exists("hand") || is_human("t2") {
        return;
    }
    use_action("t2", "provoke", "hand");
}

// P1:416-419: bots press their anti-knockback on a tornado bait (the human player has it on bar 2). R7 (user ruling
// 2026-12-02): through the action (Arm's Length or Surecast, recast 120 s), no longer a granted kb_resist.
// Only for the 1st wave (the baits hug their tornado, toolbox step 3); the 2nd wave (series 2) is dodged by walking out
// of the cones (move_p2_b): pressing it there would only spend the cooldown (in a full pull, h1 / h2 would then lack
// Surecast for Limit Cut, recast 120 s, tested).
fn tornado_wave_cast() {
    if now() > p::SERIES2_AFTER {
        return;
    }
    for aim in mech_state().tornado_targets {                                               // P1:411, P1:415
        let target = aim[2];
        if !is_human(target) {                                                              // P1:417
            use_action(target, anti_kb_action(target));                                    // P1:418-419
        }
    }
}

// P1:490-498: tanks drag the bosses back to the middle; melee DPS feed their dolls on the way.
fn bosses_center() {
    let m = mech_state();
    let n = m.north1;
    move_step("POS_CENTER", n);                                                             // P1:492
    let boss = rel(point("BOSS_CENTER"), n);
    // P1:493-494 npc_goto of both bosses replaced (R6) by the tanks dragging them to the same spots.
    drag("t1", "liquid", boss, rel(spot("POS_CENTER", "t1"), n));
    drag("t2", "hand", rel(point("HAND_CENTER"), n), rel(spot("POS_CENTER", "t2"), n));
    for key in m.doll_keys {                                                                // P1:495 (dict order)
        let role = m.dolls[key];                                                            // P1:496
        if role in sp::MELEE_FEEDERS {                                                      // P1:497
            let turn = if role == "m2" { sp::MELEE_FEED_TURN } else { -sp::MELEE_FEED_TURN };
            move(role, rel(point("FEED_OFFSET"), n + turn, boss));                          // P1:498
        }
    }
}

// P1:501-506
fn ranged_feed() {
    let m = mech_state();
    let n = m.north1;
    let boss = rel(point("BOSS_CENTER"), n);
    for key in m.doll_keys {                                                                // P1:502 (dict order)
        let role = m.dolls[key];                                                            // P1:503
        if role in sp::RANGED_FEEDERS && !(key in m.doll_fed) {                             // P1:504
            let turn = if role == "r1" { sp::RANGED_FEED_TURN } else { -sp::RANGED_FEED_TURN };
            move(role, rel(point("FEED_OFFSET"), n + turn, boss));                          // P1:505
            after(sp::RANGED_FEED_BACK_DELAY, "ranged_back", [role]);                       // P1:506
        }
    }
}

// P1:506 (timer body; the lambda reads north1 when it fires)
fn ranged_back(role) {
    move(role, rel(spot("POS_CENTER", role), mech_state().north1));
}

// P1:515-516 (timeline 63.5 with 1, 89.0 with 2)
fn protean_stack(series) {
    let m = mech_state();
    if series == 1 { move_step("POS_PROTEAN_STACK", m.north1); } else { move_step("POS_P2_STACK", m.north2); }
    // R6: from the stack to the end of the Protean series, the MT holds Living Liquid (the protean spots of the
    // toolbox are drawn around a boss that does not move; the mechanic pins it from the visible cast, protean.rhai).
    // Series 1: it is already on its centre spot (bosses_center), the MT holds it there. Series 2: the MT first drags
    // it to the centre spot of north 2 (P1:663-664, Godot's npc_goto at tornadoes_2), then holds it.
    if series == 1 {
        set_stationary("liquid", true);
    } else {
        drag_and_hold("t1", "liquid", rel(point("BOSS_CENTER"), m.north2), rel(spot("POS_P2_STACK", "t1"), m.north2), true);
    }
}

// The delayed moves of protean_visible_cast (P1:529-540) and protean_invisible_a (P1:594-596) are [[p1.step]]
// entries of strat.toml.

// P1:615-616
fn move_tethers() {
    move_step("POS_TETHERS", mech_state().north1);
}

// P1:623-624
fn move_p2_b() {
    move_step("POS_P2_B", mech_state().north2);
}

// R23 (end of P1), 2nd Hand of Parting / Prayer, toolbox step 14 "MT drags LL relative North East, OT watches hand of parting
// before dragging hand back to middle": Prayer (bosses apart): everyone on POS_P2_C (the toolbox table), the MT holds Living
// Liquid on BOSS_P2_C (north-east) and the OT the Hand on HAND_P2_C (south-west), 21 y apart. Parting (bosses together): the OT
// brings the Hand back to the middle and the MT Living Liquid with it (same spots as the 1st centre, bosses_center()).
fn hand_posture_2() {
    let m = mech_state();
    let n = m.north2;
    move_step("POS_P2_C", n);
    if m.hand_parting2 {
        drag("t1", "liquid", rel(point("BOSS_CENTER"), n), rel(spot("POS_CENTER", "t1"), n));
        drag("t2", "hand", rel(point("HAND_CENTER"), n), rel(spot("POS_CENTER", "t2"), n));
    } else {
        drag("t1", "liquid", rel(point("BOSS_P2_C"), n), rel(spot("POS_P2_C", "t1"), n));
        drag("t2", "hand", rel(point("HAND_P2_C"), n), rel(spot("POS_P2_C", "t2"), n));
    }
}

// R23, toolbox step 15 "Both bosses center" (the spots of the 1st centre, POS_CENTER: the toolbox's step-15 table stacks
// everyone on the bosses, which the Fluid Swing that follows in the full fight would hit).
fn bosses_center_2() {
    let n = mech_state().north2;
    move_step("POS_CENTER", n);
    drag("t1", "liquid", rel(point("BOSS_CENTER"), n), rel(spot("POS_CENTER", "t1"), n));
    drag("t2", "hand", rel(point("HAND_CENTER"), n), rel(spot("POS_CENTER", "t2"), n));
}

// P1:663-664 (after the spawns of P1:662)
fn tornadoes_2() {
    // P1:663-664 npc_goto of both bosses to the centre spots of north 2 dropped (R6): the bosses stay on their tanks.
    // Living Liquid is already held at its centre spot of north 1 (protean_stack, 1.6 y from the centre either way):
    // a drag here makes the MT late for the stack and the 2nd Protean series (tested: 6 of 16 runs fail).
}

// P1:677-683: LPDU Esuna order: regen healer (H1) self first then top to bottom of the party list,
// shield healer (H2) self first then bottom to top. strat_value (read only), called by the mechanics' throttle().
fn esuna_plan() {
    let order = party_order();                                                              // P1:679
    let bottom_up = party_order();                                                          // P1:680
    bottom_up.reverse();                                                                    // P1:681
    #{ queues: [["h1"] + order, ["h2"] + bottom_up], first: sp::ESUNA_FIRST_DELAY }         // P1:682-683
}
