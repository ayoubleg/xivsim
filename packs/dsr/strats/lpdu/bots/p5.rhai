// LPDU decisions of the 8 bots for P5 (King Thordan II). A bot is a player: it moves and uses its own actions (Provoke). Combat rules live in phases/p5.
// Stage 1: the sheet and the videos are not read yet for P5, so the bots only stand where the FF Logs kills show the players (positions in strat.toml [p5.params]) and swap tanks after
// Heavenly Heel (LPDU P2 video rule: the debuffed tank must not take the next Ascalon's Might; the logs show the swap) [to confirm for P5].
// Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = melee A, m2 = melee B, r1 = phys ranged, r2 = caster. Order in roles(): t1 t2 h1 h2 m1 m2 r1 r2.

fn setup() {
    let rs = roles();
    let mp = #{};
    mp["t1"] = v(sp::TANK_AT[0], sp::TANK_AT[1]);
    mp["t2"] = v(sp::OT_AT[0], sp::OT_AT[1]);
    for i in 2..8 {
        // [ours] spacing of the six players in the stack (the logs show them within 0.6 of each other)
        mp[rs[i]] = v(sp::STACK[0], sp::STACK[1]) + v(0.5 * (((i - 2) % 3) - 1), 0.5 * (((i - 2) / 3) - 0.5));
    }
    teleport_all(mp);
}

// the tank who holds Thordan stands north of him against his hitbox (FFL 25541 hits, strat.toml [p5.params])
fn bot_north() {
    let h = aggro("thordan");
    if h == "t1" {
        move("t1", v(sp::TANK_AT[0], sp::TANK_AT[1]));
    } else if h == "t2" {
        move("t2", v(sp::OT_AT[0], sp::OT_AT[1]));
    }
}

// LPDU P2 video: after Heavenly Heel the tanks swap (the debuffed tank must not take the next Ascalon's Might)
fn heel_hit() {
    after(0.5, "tank_swap");
}

fn tank_swap() {
    let tank = if aggro("thordan") == "t1" { "t2" } else { "t1" };
    use_action(tank, "provoke", "thordan");
}
