// P4: Hatebound (red / blue tethers and their trade), the yellow orbs (Flare Nova) and the blue orbs (Flare Star).
// Sources: BM P4Hatebound.cs (colours, orbs, "Pop yellow orbs" / "Pop blue orbs"), AS DsrP4EyesScenario.cs ("[AS Sc:N]": Bind, PassTethers, orbs, Scorch), FFL instants (timeline.toml) and positions
// (params.toml), LPDU video: red tether = yellow orbs, blue tether = blue orbs, a red and a blue holder in contact trade tethers, the tank / melee give red to the healers / ranged after the yellow
// orbs so that the healers / ranged pop the blue orbs with red.

// the tether of a role: red = Clawbound to the Left Eye (east), blue = Fangbound to the Right Eye (west) [BM TetherID 52 / 51, status 2775 / 2776]
fn bind(r, red) {
    this.red[r] = red;
    for k in ["clawbound", "fangbound"] {
        if has_status(r, k) {
            remove_status(r, k);
        }
    }
    // Remove the previous eye link before creating its replacement. Do not
    // touch unrelated tethers and do not rely on a second copy of the colour.
    untether(r, "eye_e");
    untether(r, "eye_w");
    if red {
        add_status(r, "clawbound", 90.0);
        tether(r, "eye_e", ids::TETHER_CLAWBOUND);
    } else {
        add_status(r, "fangbound", 90.0);
        tether(r, "eye_w", ids::TETHER_FANGBOUND);
    }
}

// [FFL Hatebound cast 18.62; BM "Colors" 0.8 s later] the eight players get a tether
fn colors() {
    this.tethered = true;
    for r in roles() {
        if alive(r) {
            this.bind(r, this.red[r]);
        }
    }
}

// Opposite colours within PASS_RANGE trade once. Status 2777 locks both players.
fn pass_tick() {
    if !this.tethered {
        return;
    }
    let free = [];
    for r in roles() {
        if alive(r) && !has_status(r, "bound_and_determined") {
            free.push(r);
        }
    }
    let traded = [];
    for a in free {
        if !this.red[a] || traded.contains(a) {
            continue;
        }
        let best = "";
        let bd = 9999.0;
        for b in free {
            if this.red[b] || traded.contains(b) {
                continue;
            }
            let d = pos(a).distance(pos(b));
            if d <= p::PASS_RANGE && d < bd {
                bd = d;
                best = b;
            }
        }
        if best != "" {
            traded.push(a);
            traded.push(best);
            this.bind(a, false);
            this.bind(best, true);
            add_status(a, "bound_and_determined", p::BOUND_S);
            add_status(best, "bound_and_determined", p::BOUND_S);
        }
    }
}

// every 0.2 s from the tethers to the last Mirage Dive [AS Tick: PassTethers then TouchOrbs]
fn tick() {
    this.pass_tick();
    this.orbs_tick();
}

// ---- orbs ------------------------------------------------------------------------------------------------------------------

// [AS Sc:SpawnOrbs; FFL 26817 / 26815 cast positions] two yellow orbs east and west, four blue orbs at the corners of the two eyes
fn orbs_spawn() {
    this.orb_t0 = now();
    this.orbs = [];
    for i in 0..2 {
        let at = p::GILDED_SPOTS[i];
        let key = "og" + i;
        rm(key);
        spawn_npc(key, "gilded_young", at, bearing_of(center() - at));
        this.orbs.push(#{ key: key, at: at, gilded: true, popped: false });
    }
    for i in 0..4 {
        let at = p::AZURE_SPOTS[i];
        let key = "oa" + i;
        rm(key);
        spawn_npc(key, "azure_young", at, bearing_of(center() - at));
        this.orbs.push(#{ key: key, at: at, gilded: false, popped: false });
    }
}

fn orb_steps(gilded) {
    if gilded { p::ORB_STEPS_GILDED } else { p::ORB_STEPS_AZURE }
}

// [AS Orbs.Radius] radius of an orb at an age
fn orb_radius(gilded, age) {
    let r = p::ORB_SEED_R;
    for s in orb_steps(gilded) {
        if age >= s.x {
            r = s.z;
        }
    }
    r
}

// [AS Orbs.Ripe: radius at its 1.525 step; BM OrbReady: hitbox above 1.501]
fn orb_ripe(gilded, age) {
    age >= orb_steps(gilded)[2].x
}

// the orb the players read grows: ripe (1.525) then full (2.0) [AS Orbs; the 1.025 / 1.5 steps only move the touch radius]
fn orb_grow(gilded, stage) {
    let def = (if gilded { "gilded_" } else { "azure_" }) + (if stage == 1 { "ripe" } else { "full" });
    for o in this.orbs {
        if o.gilded == gilded && !o.popped && exists(o.key) {
            remove_npc(o.key);
            spawn_npc(o.key, def, o.at, bearing_of(center() - o.at));
        }
    }
}

// an orb is touched by a player within its radius plus 1 [AS Sc:TouchOrbs]; it pops with a blast of 6 [BM range 6; AS OrbBlastRadius]. A player in it without the red tether dies [AS Sc:Scorch],
// and so does one who already holds Fire Resistance Down; one who popped it before it was ripe dies [AS Sc:Pop]
fn orbs_tick() {
    let age = now() - this.orb_t0;
    for i in 0..this.orbs.len() {
        let o = this.orbs[i];
        if o.popped {
            continue;
        }
        // centre to centre, as AS FlatDistance (in_circle would add the player hitbox)
        let touch_r = orb_radius(o.gilded, age) + p::ORB_TOUCH;
        let touchers = [];
        for r in roles() {
            if alive(r) && pos(r).distance(o.at) <= touch_r {
                touchers.push(r);
            }
        }
        if touchers.len() == 0 {
            continue;
        }
        this.orbs[i].popped = true;
        let hit = alive_in_circle(o.at, p::ORB_BLAST_R);
        if debug_enabled("p4") { let rd = this.red; debug(`[P4 ${now()}] pop ${o.key} age=${age} touchers=${touchers} ` + roles().map(|r| r + ":" + pos(r) + (if rd[r] { "R" } else { "B" }))); }
        let aid = if o.gilded { ids::AID_FLARE_NOVA } else { ids::AID_FLARE_STAR };
        // The orb can grow and vanish between render frames. Keep its origin on the impact.
        effect(o.key, aid, hit, o.at);
        show_circle(o.at, p::ORB_BLAST_R, 0.6);
        let early = !orb_ripe(o.gilded, age);
        for r in hit {
            if early && touchers.contains(r) {
                fail(t("dsr-p4-fail-orb-early", #{ who: role_ref(r) }));
            } else if !this.red[r] {
                fail(t("dsr-p4-fail-orb-blue", #{ who: role_ref(r) }));
            } else if has_status(r, "fire_resistance_down") {
                fail(t("dsr-p4-fail-orb-twice", #{ who: role_ref(r) }));
            } else {
                add_status(r, "fire_resistance_down", p::FIRE_DOWN_S);
            }
        }
        remove_npc(o.key, #{ fx: "explode" });
    }
}

// [AS Orbs.GildedBursts / AzureBursts; BM FlareNovaFail / FlareStarFail range 65] an orb nobody popped bursts over the whole arena
fn orbs_burst(gilded) {
    for i in 0..this.orbs.len() {
        let o = this.orbs[i];
        if o.gilded == gilded && !o.popped {
            this.orbs[i].popped = true;
            effect(o.key, if gilded { ids::AID_FLARE_NOVA_FAIL } else { ids::AID_FLARE_STAR_FAIL }, roles(), o.at);
            fail(t("dsr-p4-fail-orb-burst", #{}));
            remove_npc(o.key, #{ fx: "explode" });
        }
    }
}
