// P4: Mirage Dive x4. Each dive is aimed at two of the four players holding the red tether; the circle of 4 around each hits whoever stands in it; a player hit again while he still holds
// Piercing Resistance Down dies. The tether has to be passed to a player who was not hit (tanks first, then melee, then the players of the first dive: LPDU sheet and video).
// Sources: BM P4MirageDive (range 4 circle, the last four targets are "forbidden", red holders are the baiters), AS Sc:MirageDive (two of the red holders, Piercing Resistance Down 12.96 s, a second
// hit kills), LAY (red circle of 4 around the red players), FFL instants (26819 begincast 41.70, cast 44.68; 26820 at 45.49 / 50.61 / 55.75 / 60.87).

// [FFL 26819 begincast 41.70, cast 44.68 (2.98 s); BM: both eyes cast it at the same time]
fn dive_cast() {
    cast("eye_w", ids::AID_MIRAGE_DIVE, p::DIVE_CAST_S);
    cast("eye_e", ids::AID_MIRAGE_DIVE, p::DIVE_CAST_S);
}

fn dive_effect() {
    effect("eye_w", ids::AID_MIRAGE_DIVE);
    effect("eye_e", ids::AID_MIRAGE_DIVE);
}

// the red holders in role order, then the two of this dive [AS St:DivePicks, ranks into the red holders]
fn dive_targets(n) {
    let reds = [];
    for r in roles() {
        if alive(r) && this.red[r] {
            reds.push(r);
        }
    }
    let out = [];
    if reds.len() == 0 {
        return out;
    }
    for s in this.dive_pick[n] {
        let who = reds[(parse_int(s) - 1) % reds.len()];
        if !out.contains(who) {
            out.push(who);
        }
    }
    out
}

fn rm_dives() {
    for k in this.dive_keys {
        rm(k);
    }
    this.dive_keys = [];
}

// [FFL 26820 cast 45.49 / 50.61 / 55.75 / 60.87; BM range 4 circle] a dragon dives on each target; whoever is in a circle is hit; a player hit while holding Piercing Resistance Down dies [AS Sc:MirageDive]
// and a player hit without being a target is a mistake [BM hint "GTFO from baiters!"]
fn dive_hit(n) {
    let targets = this.dive_targets(n);
    let hit = [];
    let spots = [];
    for i in 0..targets.len() {
        let at = pos(targets[i]);
        spots.push([targets[i], at]);
        let key = "md" + n + "_" + i;
        rm(key);
        spawn_npc(key, "drake", at, bearing_of(center() - at));
        this.dive_keys.push(key);
        let inside = alive_in_circle(at, p::DIVE_R);
        player_aoe(key, ids::AID_MIRAGE_DIVE_AOE, targets[i], inside);
        show_circle(at, p::DIVE_R, 0.6);
        for r in inside {
            if !hit.contains(r) {
                hit.push(r);
            }
        }
    }
    if debug_enabled("p4") { let rd = this.red; debug(`[P4 ${now()}] dive ${n} targets=${targets} ` + roles().map(|r| r + ":" + pos(r) + (if rd[r] { "R" } else { "B" }) + (if has_status(r, "piercing_resistance_down") { "P" } else { "" }))); }
    this.dive_hits.push(targets);
    this.dive_pos.push(spots);
    for r in hit {
        if has_status(r, "piercing_resistance_down") {
            fail(t("dsr-p4-fail-dive-twice", #{ who: role_ref(r) }));
        } else {
            if !targets.contains(r) {
                fail(t("dsr-p4-fail-dive-splash", #{ who: role_ref(r) }));
            }
            add_status(r, "piercing_resistance_down", p::PIERCING_S);
        }
    }
    after(0.6, "rm_dives");
}
