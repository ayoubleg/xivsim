// P2 after the Gavel: Double Rocket Punch, Super Jump, Apocalyptic Ray. Source: tea_p2_seq.gd (P2).
// The west spots, the Super Jump bait and the ray dodge (move_west, super_jump_bait, apoc_dodge) are the strat's.

// P2:1665-1673
fn drp_hit() {
    let c = pos("t1");
    show_circle(c, p::DRP_R, 0.4);                                             // P2:1667
    let hits = roles_where(|q| in_circle(q, c, p::DRP_R));                     // P2:1668
    for role in hits {                                                         // P2:1669-1671
        if !(role in ["t1", "t2"]) {
            kill(role, t("tea-p2-death-drp", #{ who: role_ref(role) }));
        }
    }
    if !("t2" in hits) {                                                       // P2:1672-1673
        fail(t("tea-p2-fail-drp-not-shared"));
    }
}

// P2:1684-1686: bait preview, ~3 s before the snapshot (SEQ:748 BAIT_PREVIEW_S).
fn super_jump_preview() {
    bait_circle(p::BAIT_PREVIEW_S, "farthest_from_bj", [], p::SUPER_JUMP_R);
}

// P2:1686 `func(): return roles_by_distance(npcs["bj"].pos2())[-1]`
fn farthest_from_bj() {
    let r = roles_by_distance(pos("bj"));
    r[r.len() - 1]
}

// P2:1693-1702
fn super_jump_hit() {
    let target = this.farthest_from_bj();                                      // P2:1694
    let c = pos(target);
    show_circle(c, p::SUPER_JUMP_R, 0.4);                                      // P2:1696
    let hits = roles_where(|q| in_circle(q, c, p::SUPER_JUMP_R));              // P2:1697
    for role in hits {                                                         // P2:1698-1700
        if role != target {
            kill(role, t("tea-p2-death-super-jump", #{ who: role_ref(role), target: role_ref(target) }));
        }
    }
    teleport("bj", c);                                                         // P2:1701
    // R6: BJ lands and casts the Apocalyptic Ray where it landed (a cast roots it), then goes back to its tank.
    set_stationary("bj", true);
    effect("bj", ids::AID_SUPER_JUMP_AOE, hits, c);                            // P2:1702
}

// P2:1712-1724
fn apoc_ray() {
    let bearing = bearing_of(pos("t1") - pos("bj"));                           // P2:1714
    lock_facing("bj", true);                                                   // P2:1715
    set_bearing("bj", bearing);                                                // P2:1716
    effect("bj", ids::AID_APOC_RAY);                                           // P2:1717
    for i in 0..p::APOC_HITS {                                                 // P2:1718-1719
        after(p::APOC_EVERY * (i + 1), "apoc_hit", [bearing]);
    }
    after(p::APOC_EVERY * p::APOC_HITS + 0.05, "apoc_done");
}

// R6: end of the Apocalyptic Ray, BJ walks to its aggro holder again.
fn apoc_done() {
    if exists("bj") { set_stationary("bj", false); }
}

// P2:1719-1724 (timer body; BJ's position is read when it fires)
fn apoc_hit(bearing) {
    let bj = pos("bj");
    show_cone(bj, bearing, p::APOC_R, p::APOC_ANGLE, 0.3);
    let hits = roles_where(|q| in_cone(q, bj, bearing, p::APOC_R, p::APOC_ANGLE));
    effect("bj", ids::AID_APOC_RAY_AOE, hits, bj);
    for role in hits {
        fail(t("tea-p2-fail-apoc-ray", #{ who: role_ref(role) }));
    }
}
