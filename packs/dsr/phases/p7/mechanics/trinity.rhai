// P7: Trinity (the autos of Dragon-king Thordan, two swings after each Edge). Each swing is a triple hit: the tank at the top of the enmity list (circle 3, Dark Resistance Down), the other tank (circle 3, Light
// Resistance Down) and the living player closest to the arena centre (circle 3, both resistances and a 60 s vulnerability). A player cannot take more than two stacks of either resistance (37 s), so the tanks swap the top of
// the enmity list with Provoke once per Edge, and the non-tank who takes the auto changes: melee, then ranged, then healers (LPDU).
// Sources: FFL 28062 cast (the boss, 18.19 22.24 ...), 28063 (dark, top enmity) / 28064 (light, second) / 28065 (the closest) 1.07 later at (100 ; 100) for the closest in 5 of 5 kills; statuses 3135 / 3136
// 37.0 s with stacks, 2940 60.0 s on the third hit; the top tank alternates every Edge; the closest were M1 then M2, R1 then R2, H1 then H2 (every pair of 5 kills); BM P7Trinity (circle 3, both tanks and the
// closest player), BM AID TrinityAOE1 "dark, mt", 2 "light, ot", 3 "dark + light, closest"; AS (the third stack kills: UNVERIFIED there, the LPDU video says "you cannot receive more than two");
// LPDU sheet ("Trinity: melee > ranged > healers, G1 taking the first auto") and video.

// 47 swings in the two DATs and 15 in the BMR. Each is a self action
// without a bar. The three helper hits come about 1.07 s later.
fn trinity_swing() {
    if this.over {
        return;
    }
    effect("thordan", ids::AID_TRINITY, ["thordan"]);
}

// Each helper hits its primary first, followed by any other living players in the circle.
fn trinity_circle(target, aid, helper) {
    if target == "" || !alive(target) {
        return [];
    }
    let at = pos(target);
    let hit = [target];
    for r in roles_where(|q| in_circle(q, at, p::TRINITY_R)) {
        if r != target && alive(r) {
            hit.push(r);
        }
    }
    spawn_npc(helper, "helper", at, 0.0);
    effect(helper, aid, hit, at);
    remove_npc(helper);
    show_circle(at, p::TRINITY_R, 0.6);
    for r in hit {
        if r != target && this.once("trh" + now() + r) {
            fail(t("dsr-p7-fail-trinity-hit", #{ who: role_ref(r) }));
        }
    }
    hit
}

// Every hit refreshes the 37-second timer for all stacks of that resistance.
fn trinity_resistance(hit, status) {
    for r in hit {
        if stack_status(r, status, p::TRINITY_RES_S, 1) > p::TRINITY_MAX && this.once("trs" + now() + r) {
            fail(t("dsr-p7-fail-trinity-stacks", #{ who: role_ref(r) }));
        }
    }
}

// [FFL 28063 / 28064 / 28065 at +1.07] the three hits
fn trinity_hit() {
    if this.over {
        return;
    }
    let top = aggro("thordan");
    // The engine exposes only the aggro head. Keep the pack's tank proxy
    // for the runner-up. Do not aim at a KO or infer a DPS threat ranking.
    let other = if top == "t1" { "t2" } else if top == "t2" || alive("t1") { "t1" } else { "t2" };
    let closest = "";
    for r in roles_by_distance(center()) {
        if alive(r) {
            closest = r;
            break;
        }
    }
    let darks = this.trinity_circle(top, ids::AID_TRINITY_AOE1, "trinity_0");
    let lights = this.trinity_circle(other, ids::AID_TRINITY_AOE2, "trinity_1");
    let both = this.trinity_circle(closest, ids::AID_TRINITY_AOE3, "trinity_2");
    // Separate helper hits each grant a stack, even on overlapping circles.
    for r in both {
        darks.push(r);
        lights.push(r);
    }
    this.trinity_resistance(darks, "trinity_dark");
    this.trinity_resistance(lights, "trinity_light");
    for r in both {
        if has_status(r, "trinity_vuln") && this.once("trv" + now() + r) {
            fail(t("dsr-p7-fail-trinity-vuln", #{ who: role_ref(r) }));
        }
        add_status(r, "trinity_vuln", p::TRINITY_VULN_S);
    }
}
