// Heavensflame ("Playstation"): Charibert marks the 8 players with 4 symbols (2 each) and chains the pairs; Faith Unmoving
// knocks everybody back 16 from Grinnaux; the chains must be broken (pair 32 apart) by the end of the cast, then everyone takes
// a range 10 circle (spread). Sources: BM1 Heavensflame.cs (icons 281-284, tether 9, ranges), CB (81.2 cast, 86.2 knockback,
// 88.2 cast end), LPDU P1 video (who can get which symbol) and BM1 DSW1Config "LPDU" hints (the spots).

// BM1 "icons appear just before cast start". Allowed pairs (LPDU video): circle = two DPS, triangle = healer + DPS,
// cross = healer + tank, square = tank + DPS. Which role gets which is a choice (choices.toml).
fn flame_icons() {
    let hc = ["h1", "h2"][choice("p1_flame_healer")];
    let ho = if hc == "h1" { "h2" } else { "h1" };
    let tc = ["t1", "t2"][choice("p1_flame_tank")];
    let to = if tc == "t1" { "t2" } else { "t1" };
    let d = choice_items("p1_flame_dps");           // circle, circle, triangle, square
    // compass bearing of the post-knockback spot from the centre (BM1 LPDU hints: circle E/W, triangle SE (healer) / NW,
    // cross S (healer) / N (tank), square NE (tank) / SW)
    this.flame_pairs = [[d[0], d[1]], [ho, d[2]], [hc, tc], [to, d[3]]];
    this.flame_bearing = #{};
    this.flame_bearing[d[0]] = 90.0;
    this.flame_bearing[d[1]] = 270.0;
    this.flame_bearing[ho] = 135.0;
    this.flame_bearing[d[2]] = 315.0;
    this.flame_bearing[hc] = 180.0;
    this.flame_bearing[tc] = 0.0;
    this.flame_bearing[to] = 45.0;
    this.flame_bearing[d[3]] = 225.0;
    let icons = [ids::ICON_HEAVENSFLAME_CIRCLE, ids::ICON_HEAVENSFLAME_TRIANGLE, ids::ICON_HEAVENSFLAME_CROSS, ids::ICON_HEAVENSFLAME_SQUARE];
    this.flame_icon = #{};
    for i in 0..4 {
        let pair = this.flame_pairs[i];
        for r in pair {
            headmarker(r, icons[i]);
            this.flame_icon[r] = icons[i];
        }
    }
    teleport("charibert", v(p::CHARIBERT_DOOR.x, p::CHARIBERT_DOOR.z));
    set_visible("charibert", true);
}

// [AS :179] the chains (tether id 9) appear 4.0 s after the symbols, 1.06 s before the second Faith Unmoving knockback
fn flame_tethers() {
    for pair in this.flame_pairs {
        tether(pair[0], pair[1], ids::TETHER_HEAVENSFLAME);
    }
}

fn heavensflame_cast() {
    cast("charibert", ids::AID_HEAVENSFLAME, p::FLAME_CAST_S);
}

// BM1 HolyChain: "hit if player's tether is not broken by Heavensflame cast end". Break distance 32 [BM1 TODO verify].
fn heavensflame_end() {
    effect("charibert", ids::AID_HEAVENSFLAME, []);
    for pair in this.flame_pairs {
        let a = pair[0];
        let b = pair[1];
        if pos(a).distance(pos(b)) >= p::CHAIN_BREAK {
            untether(a);
        } else {
            effect("charibert", ids::AID_HOLY_CHAIN, pair);
            fail(t("dsr-p1-fail-chain", #{ a: role_ref(a), b: role_ref(b) }));
            untether(a);
        }
    }
}

// BM1 HeavensflameAOE: range 10 around everyone (spread)
fn heavensflame_aoe() {
    effect("charibert", ids::AID_HEAVENSFLAME_AOE, roles());
    let rs = roles();
    for i in 0..rs.len() {
        let a = rs[i];
        if !alive(a) {
            continue;
        }
        show_circle(pos(a), p::FLAME_AOE_R, 0.5);
        for j in (i + 1)..rs.len() {
            let b = rs[j];
            if alive(b) && pos(a).distance(pos(b)) <= p::FLAME_AOE_R {
                fail(t("dsr-p1-fail-spread", #{ a: role_ref(a), b: role_ref(b) }));
            }
        }
    }
    for r in rs {
        clear_headmarker(r, this.flame_icon[r]);
    }
    set_visible("charibert", false);
}
