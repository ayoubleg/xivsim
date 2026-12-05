// P3 Wormhole Formation: Limit Cut numbers, Steam Chakrams, Super Jump, Cruise Chaser's Alpha Sword / Super Blassty
// Charge (knockback on each hit), Apocalyptic Ray, Repentance soaks, Sacrament. Source: tea_p3_seq.gd (P3)
// P3:1416-1888. Every bot spot (numbers, waiting spots, soaks, Arm's Length) is the strat's.

// P3:1422-1423 [Log] (84.8, 84.8) / (115.2, 84.8)
fn wh_bj_pos() {
    this.bearing_pos(if this.wh_bj_ne { 45.0 } else { 315.0 }, p::EDGE_Y)
}

// P3:1426-1435 (the move_all of P3:1435 is the strat's wormhole_formation())
fn wormhole_formation() {
    teleport("alex", p::ALEX_WORMHOLE);
    set_bearing("alex", 0.0);
    // R6: Alex stays on its south spot with its cross facing north through the Wormhole (it holds the Sacrament cross);
    // it walks to the MT again after alex_center().
    set_stationary("alex", true);
    lock_facing("alex", true);
    spawn_npc("bj", this.wh_bj_pos(), 0.0);
    spawn_npc("cc", this.bearing_pos(if this.wh_bj_ne { 315.0 } else { 45.0 }, p::EDGE_Y), 0.0);
    face_point("bj", center());
    face_point("cc", center());
    set_visible("bj", false);                                                 // R22 / replay 23.12.50: drawn from 442.97 = 151.61 (`pair_show`)
    set_visible("cc", false);
    this.robots_untargetable();                                               // R22
}

// P3:1455-1461
fn lc_numbers() {
    for role in roles() {                                                     // P3:1456 (dict order = ROLE_KEYS)
        let n = this.lc_number[role];
        marker(role, `limit_cut_${n}`);                                       // P3:1458 LockonController.LC_<n> (display)
        this.lc_markers[role] = n;                                            // P3:1459
        headmarker(role, p::LC_HEADMARKER_BASE + n);                          // P3:1460
        vfx(role, `vfx/lockon/eff/m0361trg_a${n}t.avfx`);                     // P3:1461
    }
}

// P3:1473-1479: chakrams on the two cardinals next to BJ [TB step 2][Log (78.5, 100)].
fn chakrams_spawn() {
    this.chakrams = [];
    let bearings = if this.wh_bj_ne { [0.0, 90.0] } else { [0.0, 270.0] };
    for i in 0..2 {
        spawn_npc(`chakram${i}`, "chakram", this.bearing_pos(bearings[i], p::EDGE_Y), bearings[i] + 180.0);
    }
}

// P3:1484-1493: each chakram locks on the position of one of 2 random players [Tessan guide, user 22/11].
fn chakram_cast() {
    let targets = two_random_roles("p3_chakram_t1", "p3_chakram_t2");
    for i in 0..2 {
        let key = `chakram${i}`;
        let at = pos(key);
        let aim = bearing_of(pos(targets[i]) - at);
        set_bearing(key, aim);
        this.chakrams.push([key, aim]);
        cast(key, ids::AID_EYE_CHAKRAM, p::CHAKRAM_CAST_S, #{ bar: false });
        show_rect(at, aim, p::CHAKRAM_LEN, p::CHAKRAM_W, p::CHAKRAM_CAST_S, "p2_chakram_cast");
    }
}

// P3:1520-1523
fn wormholes_spawn() {
    for i in 0..2 {
        spawn_npc(`wormhole${i}`, "wormhole", this.hole(i), 0.0);
    }
    this.show_wormholes(0, p::WH_FIRST_SHOW_S);
}

// P3:1526-1530 (drawn only as a stand-in for the hole's game effect, P3:1861-1863)
fn show_wormholes(i, life) {
    for h in 0..2 {
        show_circle(this.hole(h), p::WORMHOLE_R[i], life, "p3_wormhole", #{ standin_of: "wormhole" });
    }
}

// P3:1534-1535: hole-related spots are written for the 292.5° / 112.5° layout and mirrored N <-> S for the other.
fn wh(q) {
    if this.wh_layout == 1 { v(q.x, 200.0 - q.z) } else { q }
}

// P3:1538-1539
fn hole(h) {
    this.wh(p::WH_HOLES[h])
}

// P3:1552-1560 (the moves of P3:1561-1564 are the strat's chakram_hit())
fn chakram_hit() {
    for c in this.chakrams {
        let key = c[0];
        let aim = c[1];
        let at = pos(key);
        show_rect(at, aim, p::CHAKRAM_LEN, p::CHAKRAM_W, 0.4);
        effect(key, ids::AID_EYE_CHAKRAM);
        for role in roles_where(|q| in_rect(q, at, aim, p::CHAKRAM_LEN, p::CHAKRAM_W)) {
            kill(role, t("tea-p3-death-chakram", #{ who: role_ref(role) }));
        }
        remove_npc(key);
    }
    this.chakrams = [];
}

// P3:1567-1568
fn wh_super_jump() {
    this.super_jump();
}

// P3:1606-1622: CC appears behind the odd number (players face outside, cactbot) and cleaves outwards [Déduit].
fn cc_teleport(n) {
    let role = this.role_of_number(n);
    let at = pos(role);
    // R7 (user ruling 2026-12-02: a bot is a player): every seat's own facing, the bot's included (the strat turns it
    // outward, lc_lock_pair). Godot read the model facing of the human (P3:1612-1615) and, for a bot, turned it outward
    // here (P3:1618) and used the outward direction.
    let facing = bearing_dir(face(role));
    this.odd_facing = bearing_of(facing);                                     // P3:1619
    teleport("cc", at - facing * p::CC_BEHIND_Y);                             // P3:1621
    face_point("cc", at);                                                     // P3:1622
}

// P3:1628-1638: cone 90° / 30 y in the odd's facing direction [user rule], knockback 5 y on everyone hit.
fn lc_alpha(n) {
    let at = pos("cc");
    let target = this.role_of_number(n);
    let bearing = this.odd_facing;
    set_bearing("cc", bearing);
    show_cone(at, bearing, p::ALPHA_R, p::CONE_DEG, 0.4);
    let hits = roles_where(|q| in_cone(q, at, bearing, p::ALPHA_R, p::CONE_DEG));
    this.lc_hit(hits, target, "tea-p3-alpha-sword");
    effect("cc", ids::AID_ALPHA_SWORD, [target]);
    for r in hits {
        knockback(r, p::ALPHA_KB, at, p::ALPHA_KB_S);
    }
}

// P3:1641-1653: the charge only knocks back those who are not facing CC [Tessan guide, user 22/11].
fn lc_blassty(n) {
    let at = pos("cc");
    let target = this.role_of_number(n);
    let bearing = bearing_of(pos(target) - at);
    set_bearing("cc", bearing);
    show_rect(at, bearing, p::BLASSTY_LEN, p::BLASSTY_W, 0.4);
    let hits = roles_where(|q| in_rect(q, at, bearing, p::BLASSTY_LEN, p::BLASSTY_W));
    this.lc_hit(hits, target, "tea-p3-super-blassty-charge");
    effect("cc", ids::AID_BLASSTY_P3, [target]);
    for r in hits {
        if !faces(r, at) {
            knockback(r, p::BLASSTY_KB, at, p::BLASSTY_KB_S);
        }
    }
}

// P3:1656-1666
fn lc_hit(hits, target, spell_key) {
    // P3:1657 _dbg: debug print only
    for r in hits {
        if r != target {
            kill(r, t("tea-p3-death-aimed", #{ who: role_ref(r), spell: t(spell_key), target: role_ref(target) }));
        }
    }
    if !(target in hits) {
        fail(t("tea-p3-fail-lc-missed", #{ spell: t(spell_key), target: role_ref(target) }));
    }
    hit(hits, t(spell_key), this.phys_vuln());
    if target in this.lc_markers {
        clear_marker(target, `limit_cut_${this.lc_markers[target]}`);
        this.lc_markers.remove(target);
    }
}

// P3:1700-1706
fn sacrament_wh_hit() {
    let at = pos("alex");
    let b = face("alex");
    this.show_cross(at, b, 0.5, "aoe");
    let hits = roles_where(|q| in_cross(q, at, b));
    effect("alex", ids::AID_SACRAMENT_WORMHOLE, hits);
    for role in hits {
        kill(role, t("tea-p3-death-sacrament", #{ who: role_ref(role) }));
    }
}

// P3:1711-1716: BJ turns to the farthest player and fires 5 times; the direction is locked at the cast [user 29/11].
fn apoc_ray() {
    face_point("bj", pos(farthest_from(pos("bj"))));
    this.ray_locked = true;                                                   // P3:1714
    effect("bj", ids::AID_APOC_RAY);
    this.apoc_hit = #{};
}

// P3:1727-1748: preview of the ray (snapshot indicator, display only): the 90° sector of 25.5 y follows the farthest
// player from BJ's landing until the cast (169.0 s, apoc_ray), then stays on BJ's real bearing until the 5th hit.
fn apoc_preview() {
    this.ray_locked = false;
    this.apoc_preview_end = now() + p::APOC_PREVIEW_S;
    bait_cone(p::APOC_LOCK_T - now(), "bj_origin", [], "farthest_from_bj", [], p::APOC_R, p::CONE_DEG);
    after(p::APOC_LOCK_T - now(), "apoc_preview_locked");
}

// P3:1738-1739 the locked part of the preview (mi.rotation.y = -bj.bearing), until APOC_PREVIEW_S after the start
fn apoc_preview_locked() {
    if exists("bj") {
        show_cone(pos("bj"), face("bj"), p::APOC_R, p::CONE_DEG, this.apoc_preview_end - now(), "bait");
    }
}

// P3:1754-1764
fn apoc_hit(k) {
    // P3:1756-1758 debug print only (--debug-p3)
    let at = pos("bj");
    let b = face("bj");
    let hits = roles_where(|q| in_cone(q, at, b, p::APOC_R, p::CONE_DEG));
    effect("bj", ids::AID_APOC_RAY_AOE, hits);
    for r in hits {
        if !(r in this.apoc_hit) {
            this.apoc_hit[r] = true;
            kill(r, t("tea-p3-death-apocalyptic-ray", #{ who: role_ref(r) }));
        }
    }
}

// P3:1767-1781
fn repentance(i) {
    // P3:1768 _dbg: debug print only
    let aid = [ids::AID_REPENTANCE_1, ids::AID_REPENTANCE_2, ids::AID_REPENTANCE_3][i];
    let r = p::WORMHOLE_R[i];
    let allowed = [p::WH_SOAKER_W[i], p::WH_SOAKER_E[i]];
    for h in 0..2 {
        let c = this.hole(h);
        show_circle(c, r, 0.4, "p3_repentance", #{ standin_of: "wormhole" });
        let inside = roles_where(|q| in_circle(q, c, r));
        let src = if exists(`wormhole${h}`) { `wormhole${h}` } else { "alex" };
        effect(src, aid, inside, c);
        if inside.is_empty() {
            fail(t(if h == 0 { "tea-p3-fail-confession-west" } else { "tea-p3-fail-confession-east" }, #{ n: i + 1 }));
            effect("alex", ids::AID_CONFESSION, roles());
        }
        for q in inside {
            if !(this.lc_number[q] in allowed) {
                kill(q, t("tea-p3-death-wormhole-soak", #{ who: role_ref(q), number: this.lc_number[q], n: i + 1 }));
            }
        }
    }
}

// P3:1817-1825: at the hole's (4, 8) time its effect gets the trigger of its explosion (scheduler trigger record 0,
// `_wh_records` P3:1804): a presentation event on the live object.
fn wormhole_explode(step) {
    for h in 0..2 {
        let key = `wormhole${h}`;
        if exists(key) { npc_fx(key, "trigger", 0); }
    }
}

// P3:1828-1832: the next (smaller) hole object, OID_WORMHOLE + step, spawned at the explosion call [user 1/12].
fn wormhole_next(step) {
    for h in 0..2 {
        let key = `wormhole${h}_next`;
        remove_npc(key);
        spawn_npc(key, "wormhole", this.hole(h), 0.0, #{ oid: 0x1EA1DF + step });
    }
}

// P3:1844-1858: the old object leaves (its effect plays to its end, P3:1847-1853: fx "explode") and the successor
// takes its key.
fn wormhole_swap(step) {
    for h in 0..2 {
        let key = `wormhole${h}`;
        if exists(key) { remove_npc(key, #{ fx: "explode" }); }
        let next = `wormhole${h}_next`;
        if exists(next) { rename_npc(next, key); }
    }
}

// P3:1880, P3:1886 (the sprint and the moves of P3:1869-1885 are the strat's after_repentance())
fn after_repentance(i) {
    if i < 2 {
        this.show_wormholes(i + 1, p::WH_SHOW_S[i + 1]);
    }
}
