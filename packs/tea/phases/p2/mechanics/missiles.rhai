// P2 Missile Command: Earth Missiles, Hidden Minefield, Enumeration, Ice Missile (freezes the 1st tornado).
// Source: tea_p2_seq.gd (P2). The bait spots and soakers (move_missiles, move_mines, ice_and_soakers,
// enum_positions, ot_mine) are the strat's.

// P2:1172-1179: the 2 players farthest from BJ when the cast starts [BM, Log].
fn earth_missiles_cast() {
    this.missile_spots = [];
    let far = roles_by_distance(pos("bj"));
    far.reverse();
    for role in far.extract(0, 2) {
        let spot = pos(role);
        this.missile_spots.push(spot);
        show_circle(spot, p::MISSILE_R, 2.95, "p2_missile_cast");
    }
}

// P2:1217-1227
fn icons() {
    // Enumeration (65) and Ice Missile (67) are head markers in game [BM IconID].
    for role in this.enum_holders { headmarker(role, ids::ICON_ENUMERATION); }   // P2:1219-1220
    headmarker(this.ice_tank, ids::ICON_ICE_MISSILE);                          // P2:1221
    for role in this.enum_holders { add_status(role, "enumeration", p::ENUM_ICON_S); }   // P2:1222-1223
    add_status(this.ice_tank, "ice_missile", p::ENUM_ICON_S);                  // P2:1224
    // P2:1225-1227: in game the Ice shows as a big area around the tank until it drops [tester 22/11].
    bait_circle(96.78 - 91.66, "ice_bait_pick", [this.ice_tank], p::ICE_R, "p2_ice_bait");
}

// P2:1227 `func(): return tank`
fn ice_bait_pick(tank) {
    tank
}

// P2:1230-1239: baited by the same 2 players as the Earth Missiles, at their position now [Déduit, log].
fn minefield_cast() {
    this.mine_spots = [];
    let far = roles_by_distance(pos("bj"));
    far.reverse();
    for role in far.extract(0, 2) {
        let spot = pos(role);
        this.mine_spots.push(spot);
        show_circle(spot, p::MINE_R, 2.95, "p2_missile_cast");
        // [BM] Hidden Minefield = Helper->self, 3.0 s cast at the baited spot; its effect places the mine.
        helper_cast(spot, ids::AID_MINEFIELD, 3.0);
    }
}

// P2:1242-1249
fn earth_missiles_hit() {
    for i in 0..this.missile_spots.len() {
        let spot = this.missile_spots[i];
        show_circle(spot, p::MISSILE_R, 0.4);                                  // P2:1245
        effect("bj", ids::AID_EARTH_MISSILE, [], spot);                        // P2:1246 lava puddle
        for role in roles_where(|q| in_circle(q, spot, p::MISSILE_R)) {        // P2:1247-1248
            kill(role, t("tea-p2-death-earth-missile", #{ who: role_ref(role) }));
        }
        add_avoid_zone(`fire${i}`, spot, p::MISSILE_R);                        // P2:1249
    }
}

// P2:1252-1255
fn minefield_placed() {
    for spot in this.mine_spots {
        show_circle(spot, p::MINE_SOAK_R, 4.0, "p2_mine_soak");
    }
}

// P2:1281-1307 (the removal of the Enumeration zones, P2:1295-1296, and the MT going back north, P2:1299-1300, are
// the strat's enum_ice_resolve())
fn enum_ice_resolve() {
    // P2:1282-1286 --debug-enum print
    if debug_enabled("enum") { debug(`[ENUM] holders=${this.enum_holders} ice=${this.ice_tank}`); }
    for holder in this.enum_holders {                                          // P2:1287
        let c = pos(holder);
        show_circle(c, p::ENUM_R, 0.4, "p2_enumeration");                      // P2:1289
        let hits = roles_where(|q| in_circle(q, c, p::ENUM_R));                // P2:1290
        effect(holder, ids::AID_ENUMERATION, hits);                            // P2:1291
        if hits.len() != p::ENUM_NEEDED {                                      // P2:1292-1294
            for role in hits {
                kill(role, t("tea-p2-death-enumeration", #{ holder: role_ref(holder), count: hits.len() }));
            }
        }
    }
    let tank = this.ice_tank;
    let ice = pos(tank);                                                       // P2:1297
    show_circle(ice, p::ICE_R, 0.5, "p2_ice");                                 // P2:1298
    for role in roles_where(|q| in_circle(q, ice, p::ICE_R)) {                 // P2:1301-1303
        if role != tank {
            kill(role, t("tea-p2-death-ice-missile", #{ who: role_ref(role) }));
        }
    }
    if exists("rage0") && dist(pos("rage0"), ice) <= p::GAOL_FREEZE_Y {        // P2:1304-1305
        after(p::GAOL_FREEZE_DELAY, "freeze_tornado", [0]);
    } else {
        // the ice grows once (AsuMech: the small ice at 69.65, the large one at 73.55, each with its own reach)
        after(p::ICE_GROW_S, "ice_grown", [ice]);
    }
}

// The grown ice reaches the tornado, or nothing froze it.
fn ice_grown(ice) {
    if exists("rage0") && dist(pos("rage0"), ice) <= p::GAOL_FREEZE_LARGE_Y {
        after(p::GAOL_FREEZE_DELAY, "freeze_tornado", [0]);
    } else {
        fail(t("tea-p2-fail-tornado-not-frozen"));                             // P2:1306-1307
    }
}

// P2:1315-1324
fn mine_soak(i) {
    if i >= this.mine_spots.len() { return; }
    let spot = this.mine_spots[i];
    show_circle(spot, p::MINE_SOAK_R, 0.4);                                    // P2:1319
    let soakers = roles_where(|q| in_circle(q, spot, p::MINE_SOAK_R));         // P2:1320
    let aid = if soakers.len() > 0 { ids::AID_HIDDEN_MINE } else { ids::AID_MINE_SHRAPNEL };
    effect("bj", aid, soakers, spot);                                          // P2:1321-1322
    if soakers.len() == 0 {
        fail(t("tea-p2-fail-mine-not-soaked", #{ n: i + 1 }));                 // P2:1323-1324
    }
}
