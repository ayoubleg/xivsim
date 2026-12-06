// P7: Trinity (the autos of Dragon-king Thordan, two swings after each Edge). Each swing is a triple hit: the tank at the top of the enmity list (circle 3, Dark Resistance Down), the other tank (circle 3, Light
// Resistance Down) and the non-tank closest to him (circle 3, both resistances and a 60 s vulnerability). A player cannot take more than two stacks of either resistance (37 s), so the tanks swap the top of
// the enmity list with Provoke once per Edge, and the non-tank who takes the auto changes: melee, then ranged, then healers (LPDU).
// Sources: FFL 28062 cast (the boss, 18.19 22.24 ...), 28063 (dark, top enmity) / 28064 (light, second) / 28065 (the closest) 1.07 later at (100 ; 100) for the closest in 5 of 5 kills; statuses 3135 / 3136
// 37.0 s with stacks, 2940 60.0 s on the closest only; the top tank alternates every Edge; the closest were M1 then M2, R1 then R2, H1 then H2 (every pair of 5 kills); BM P7Trinity (circle 3, both tanks and the
// closest non-tank), BM AID TrinityAOE1 "dark, mt", 2 "light, ot", 3 "dark + light, closest"; AS (the third stack kills: UNVERIFIED there, the LPDU video says "you cannot receive more than two");
// LPDU sheet ("Trinity: melee > ranged > healers, G1 taking the first auto") and video.

fn trinity_init() {
    this.tr_d = #{};                // per role, expiry instants of its Dark Resistance stacks
    this.tr_l = #{};
}

fn tr_count(m, r) {
    let n = 0;
    if m.contains(r) {
        for e in m[r] {
            if e > now() {
                n += 1;
            }
        }
    }
    n
}

fn tr_add(m, r) {
    let live = [];
    if m.contains(r) {
        for e in m[r] {
            if e > now() {
                live.push(e);
            }
        }
    }
    live.push(now() + p::TRINITY_RES_S);
    m[r] = live;
}

// [FFL 28062 cast, the hits 1.07 later] the boss starts a swing
fn trinity_cast() {
    if this.over {
        return;
    }
    cast("thordan", ids::AID_TRINITY, p::TRINITY_S);
}

// [FFL 28063 / 28064 / 28065 at +1.07] the three hits
fn trinity_hit() {
    if this.over {
        return;
    }
    let top = aggro("thordan");
    let other = if top == "t1" { "t2" } else { "t1" };
    let closest = "";
    for r in roles_by_distance(center()) {
        if alive(r) && !is_tank(r) && closest == "" {
            closest = r;
        }
    }
    let targets = [top, other];
    if closest != "" {
        targets.push(closest);
    }
    effect("thordan", ids::AID_TRINITY_AOE1, [top]);
    effect("thordan", ids::AID_TRINITY_AOE2, [other]);
    if closest != "" {
        effect("thordan", ids::AID_TRINITY_AOE3, [closest]);
    }
    // statuses and stacks: dark on the top of the enmity list and on the closest, light on the other tank and on the closest
    let darks = [top];
    let lights = [other];
    if closest != "" {
        darks.push(closest);
        lights.push(closest);
    }
    for r in darks {
        if alive(r) {
            this.tr_add(this.tr_d, r);
            let n = this.tr_count(this.tr_d, r);
            add_status(r, "trinity_dark", p::TRINITY_RES_S, #{ stacks: n });
            if n > p::TRINITY_MAX && this.once("trd" + now() + r) {
                fail(t("dsr-p7-fail-trinity-stacks", #{ who: role_ref(r) }));
            }
        }
    }
    for r in lights {
        if alive(r) {
            this.tr_add(this.tr_l, r);
            let n = this.tr_count(this.tr_l, r);
            add_status(r, "trinity_light", p::TRINITY_RES_S, #{ stacks: n });
            if n > p::TRINITY_MAX && this.once("trl" + now() + r) {
                fail(t("dsr-p7-fail-trinity-stacks", #{ who: role_ref(r) }));
            }
        }
    }
    if closest != "" {
        // the vulnerability of the one before (60 s): the same player cannot soak two swings in a row
        if has_status(closest, "trinity_vuln") && this.once("trv" + now() + closest) {
            fail(t("dsr-p7-fail-trinity-vuln", #{ who: role_ref(closest) }));
        }
        add_status(closest, "trinity_vuln", p::TRINITY_VULN_S);
    }
    // nobody else may stand in a circle
    for x in targets {
        show_circle(pos(x), p::TRINITY_R, 0.6);
        for r in roles_where(|q| in_circle(q, pos(x), p::TRINITY_R)) {
            if alive(r) && !targets.contains(r) && this.once("trh" + now() + r) {
                fail(t("dsr-p7-fail-trinity-hit", #{ who: role_ref(r) }));
            }
        }
    }
}
