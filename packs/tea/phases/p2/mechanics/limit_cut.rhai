// P2 intermission: Limit Cut numbers, Hawk Blaster salvos, Cruise Chaser's Alpha Sword / Super Blassty Charge, J Kick.
// Source: tea_p2_seq.gd (P2). Where the numbers stand (LC spots, groups following the explosions, the pair holding
// still, Arm's Length) is the strat's (strats/<s>/bots/p2.rhai, same function names).

// P2:525-530 (the move_all of P2:530 is the strat's intermission_start())
fn intermission_start() {
    set_visible("cc", false);                                                  // P2:526
    // P2:527-528 "The Limit Cut still happens in the P1 arena and BJ is not there yet" [tester 22/11]
    set_visible("bj", false);
    // P2:529 arena.apply_visual(TeaVisuals.arena_for(0)): arena look only, no logic (no script primitive yet,
    // see docs/design/09-implementation-notes.md "tea-p2").
}

// P2:533-539
fn lc_numbers() {
    for role in roles() {                                                      // P2:536 (dict order = ROLE_KEYS)
        let n = this.lc_number[role];
        marker(role, `limit_cut_${n}`);                                        // P2:538 LockonController.LC_<n> (display)
        vfx(role, `vfx/lockon/eff/m0361trg_a${n}t.avfx`);                       // P2:539
    }
}

// P2:543-544: salvo k: 0-3 and 5-8 = pairs (45° clockwise each, the 2nd series restarts), 4 and 9 = centre.
fn salvo_bearing(k) {
    this.blaster_start + 45.0 * (if k < 4 { k } else { k - 5 })
}

// P2:547-557
fn hawk_telegraph(k) {
    if k == 4 || k == 9 {                                                      // P2:549-552
        show_circle(center(), p::HAWK_R, 1.95, "p2_hawk_telegraph");
        add_avoid_zone(`hawk${k}_0`, center(), p::HAWK_R);
        return;
    }
    let b = this.salvo_bearing(k);                                             // P2:553
    for i in 0..2 {                                                            // P2:554-557
        let spot = this.bearing_pos(b + 180.0 * i, p::HAWK_DIST);
        show_circle(spot, p::HAWK_R, 1.95, "p2_hawk_telegraph");
        add_avoid_zone(`hawk${k}_${i}`, spot, p::HAWK_R);
    }
}

// P2:560-571 (the explosion directions followed by the groups and the moves of P2:572-584 are the strat's
// hawk_salvo()).
fn hawk_salvo(k) {
    let spots = if k == 4 || k == 9 {                                          // P2:561-562
        [center()]
    } else {
        let b = this.salvo_bearing(k);
        [this.bearing_pos(b, p::HAWK_DIST), this.bearing_pos(b + 180.0, p::HAWK_DIST)]
    };
    // Log: hits up to 10.28 y from the centre -> radius 10 + ~0.3 of hitbox (P2:567).
    let r = p::HAWK_R - p::HAWK_HIT_SHRINK;
    for spot in spots {                                                        // P2:563
        show_circle(spot, p::HAWK_R, 0.4);                                     // P2:564
        effect("bj", ids::AID_HAWK_INTER, [], spot);                           // P2:565
        // P2:566 _lc_debug: debug print only (--debug-lc)
        for role in roles_where(|q| in_circle(q, spot, r)) {                   // P2:568
            kill(role, t("tea-p2-death-hawk-blaster", #{ who: role_ref(role) }));   // P2:569
        }
    }
    for i in 0..2 {                                                            // P2:570-571
        remove_avoid_zone(`hawk${k}_${i}`);
    }
}

// P2:591-592
fn lc_group(n) {
    if n in [1, 2, 5, 6] { 0 } else { 1 }
}

// P2:641-653: CC appears ~2 y from the odd number, same radius, ~9° anticlockwise [Log p30], from where the odd bot is
// GOING, not where it is [user 22/11].
fn cc_teleport(n) {
    let role = this.role_of_number(n);                                         // P2:645
    let target = walk_target(role);
    let walking = !at_target(role) && !is_human(role) && type_of(target) == "Vec2";
    let spot = if walking { target } else { pos(role) };                       // P2:646-647
    let off = spot - center();                                                 // P2:648
    set_visible("cc", true);                                                   // P2:650
    teleport("cc", center() + off.rotated(p::CC_TELEPORT_TURN));               // P2:651
    lock_facing("cc", true);                                                   // P2:652
    face_point("cc", pos(this.role_of_number(n)));                             // P2:653
}

// P2:656-666
fn alpha_sword(n) {
    let target = this.role_of_number(n);                                       // P2:658
    let cc = pos("cc");
    let bearing = bearing_of(pos(target) - cc);                                // P2:659
    set_bearing("cc", bearing);                                                // P2:660
    show_cone(cc, bearing, p::ALPHA_R, p::ALPHA_ANGLE, 0.4);                   // P2:661
    let hits = roles_where(|q| in_cone(q, cc, bearing, p::ALPHA_R, p::ALPHA_ANGLE));   // P2:662
    this.lc_hit(hits, target, "tea-p2-alpha-sword");                           // P2:663
    effect("cc", ids::AID_ALPHA_SWORD, [target]);                              // P2:664
    for role in hits {                                                         // P2:665-666
        knockback(role, p::ALPHA_KB, cc, p::ALPHA_KB_S);
    }
}

// P2:669-684 (the clear of the held pair and the moves of P2:683-684 are the strat's blassty())
fn blassty(n) {
    let target = this.role_of_number(n);                                       // P2:671
    let cc = pos("cc");
    let bearing = bearing_of(pos(target) - cc);                                // P2:672 exact position of the even [Log]
    set_bearing("cc", bearing);                                                // P2:673
    show_rect(cc, bearing, p::BLASSTY_LEN, p::BLASSTY_W, 0.4);                 // P2:674
    let hits = roles_where(|q| in_rect(q, cc, bearing, p::BLASSTY_LEN, p::BLASSTY_W));   // P2:675
    this.lc_hit(hits, target, "tea-p2-super-blassty-charge");                  // P2:676
    effect("cc", ids::AID_BLASSTY, [target]);                                  // P2:677
    // P2:678-681: the charge only knocks back those who are not facing CC [Tessan guide, user 22/11].
    for role in hits {
        if !faces(role, cc) {
            knockback(role, p::BLASSTY_KB, cc, p::BLASSTY_KB_S);
        }
    }
    this.lc_hits = n;                                                          // P2:682
}

// R27 (docs/night/user-rulings.md): "after its dash he disappears at the end of the animation until he teleports for the
// next cone and dash, or for the rest of the phase". Replay 2026.12.02 23.12.50, Cruise Chaser (0x4000c0a9), phase time =
// replay - 95.065 (J Kick 125.235 = 30.17): no presence packet at all during the Limit Cut (op 681 comes at 128.319 only,
// with the targetable flag); each pair is op 939 (position: 105.398 / 110.069 / 114.723 / 119.378 s, 1.12 to 1.23 s before
// the Alpha Sword hit = cc_teleport) then op 373 category 0x197 timeline 7747 (warp in) 0.04 to 0.12 s later, op 939 again
// (facing) 0.06 s before each hit. The disappearance is the dash's own action timeline (game/index.toml action 19279:
// chara/action/mon_sp/m0361/hide/mon_sp002.tmb, 25 frames at 30 fps, started by the hit packet): entry C094 at frame 18
// fades the model from 1.0 to 0.0 in 3 frames, C094 at frame 21 holds 0.0 -> hidden 0.70 s after the hit (timeline entry
// `cc_vanish`), i.e. 1.23 to 1.33 s before the next teleport and 2.39 s before the pair arrives for the J Kick.
fn cc_vanish() {
    set_visible("cc", false);
}

// Replay: op 939 on both at 125.108 s (Cruise Chaser (104 ; 100), Brute Justice (94 ; 100)), timeline 7747 on Cruise
// Chaser at 125.176, J Kick hit at 125.235.
fn lc_pair_arrives() {
    teleport("cc", v(104.0, 100.0));                                           // P2:712
    set_bearing("cc", 0.0);                                                    // P2:713
    lock_facing("cc", false);                                                  // P2:714
    set_visible("cc", true);
    set_visible("bj", true);                                                   // P2:715
}

// P2:697-703
fn lc_hit(hits, target, spell_key) {
    // P2:698 _lc_debug: debug print only
    for role in hits {                                                         // P2:699-701
        if role != target {
            kill(role, t("tea-p2-death-lc-aimed", #{ who: role_ref(role), spell: t(spell_key), target: role_ref(target) }));
        }
    }
    // P2:702-703 magic vuln 10 s + physical vuln 17 s on everyone hit [Log]: a second hit is a death.
    hit(hits, t(spell_key), #{ vuln: "lc_vuln", secs: 17.0 });
}

// P2:706-717
fn j_kick() {
    weather(p::WEATHER, p::WEATHER_TRANSITION_S);                              // replay: on the J Kick hit, with the decor order
    for role in roles() {                                                      // P2:709-710 (dict order)
        clear_marker(role, `limit_cut_${this.lc_number[role]}`);
    }
    // P2:712-715 (the pair set in the middle): lc_pair_arrives(), 0.13 s earlier (replay).
    after(p::BOSSES_TARGETABLE_DELAY, "bosses_targetable");                    // R22: targetable 3.0 s after the J-Kick
    // P2:716 arena.apply_visual(TeaVisuals.arena_for(phase_index())): arena look only (see intermission_start)
    this.raidwide(ids::AID_J_KICK);                                            // P2:717
}

// P2:720-722 (the move_all of P2:723 is the strat's bosses_take())
fn bosses_take() {
    // P2:721-722 made them targetable and gave them their tanks here (30.5). Replay `2026.12.02 23.12.50` (user ruling
    // R22): op 373 category 0x36 = 1 at 128.25 s, 3.0 s after the J-Kick (BOSSES_TARGETABLE_DELAY): the timeline entry
    // `bosses_targetable` does it, at 33.2.
}
