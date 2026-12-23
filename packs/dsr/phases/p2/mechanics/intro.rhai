// Thordan's opening and tank mechanics: auto attacks, Ascalon's Mercy Concealed, Ascalon's Might, Ancient Quaga, Heavenly Heel.
// Sources: AS Sc:494-540 (autos, Mercy, Might), :851-863 (Heel), BM2 DSW2.cs (cone shapes), LPDU video (the tanks swap after Heavenly Heel).

// [AS Sc:494-501] his auto attack cleaves whoever stands in front of his target; damage only (not lethal): no fail
fn auto_attack() {
    let tank = aggro("thordan");
    if tank == "" || !alive(tank) {
        return;
    }
    let tp = pos("thordan");
    face_point("thordan", pos(tank));
    effect("thordan", ids::AID_AUTO_ATTACK_P2, [tank]);
}

// [AS Sc:199] Ascalon's Mercy Concealed: 2.7 s cast on himself. Each player will get a cone aimed at where it stands when the bar ends.
fn mercy_cast(n) {
    cast("thordan", ids::AID_ASCALONS_MERCY_CONCEALED, p::MERCY_CAST_S);
}

// [AS Sc:504-512] cast ends: one cone per living player, from Thordan towards that player
fn mercy_snapshot() {
    effect("thordan", ids::AID_ASCALONS_MERCY_CONCEALED, ["thordan"]);
    let o = pos("thordan");
    this.mercy_origin = o;
    this.mercy = [];
    for r in roles() {
        if alive(r) {
            this.mercy.push([r, bearing_of(pos(r) - o)]);
        }
    }
}

// [AS Sc:514-518] the cones are cast for 1.2 s (the omen shows)
fn mercy_cones_cast() {
    for m in this.mercy {
        ground_cast("mercy_" + m[0], this.mercy_origin, m[1], ids::AID_ASCALONS_MERCY_CONCEALED_AOE, p::MERCY_CONE_CAST_S);
        show_cone(this.mercy_origin, m[1], p::MERCY_R, p::MERCY_ANGLE, p::MERCY_CONE_CAST_S);
    }
}

// [AS Sc:520-530] lethal to anybody inside a cone, its owner included (BM2: AOEShapeCone(50, 15 deg half))
fn mercy_hit() {
    let o = this.mercy_origin;
    let hit = [];
    for m in this.mercy {
        let b = m[1];
        let victims = [];
        for r in roles_where(|q| in_cone(q, o, b, p::MERCY_R, p::MERCY_ANGLE)) {
            if alive(r) {
                victims.push(r);
                if !hit.contains(r) { hit.push(r); }
            }
        }
        ground_hit("mercy_" + m[0], ids::AID_ASCALONS_MERCY_CONCEALED_AOE, victims);
    }
    for r in hit {
        fail(t("dsr-p2-fail-mercy", #{ who: role_ref(r) }));
    }
    this.mercy = [];
}

// [AS Sc:532-540] Ascalon's Might cleaves towards the current aggro holder. LPDU swaps after Heavenly Heel, then the debuffed tank moves out of the cone.
fn ascalons_might() {
    let tank = aggro("thordan");
    if tank == "" || !alive(tank) {
        return;
    }
    let o = pos("thordan");
    let b = bearing_of(pos(tank) - o);
    face_point("thordan", pos(tank));
    let victims = [tank];
    for r in roles_where(|q| in_cone(q, o, b, p::MIGHT_R, p::MIGHT_ANGLE)) {
        if alive(r) && r != tank {
            victims.push(r);
        }
    }
    effect("thordan", ids::AID_ASCALONS_MIGHT, victims);
    for r in victims {
        if has_status(r, "slashing_down") {
            kill(r, t("dsr-p2-fail-might-resdown", #{ who: role_ref(r) }));
        } else if !is_tank(r) {
            fail(t("dsr-p2-fail-might", #{ who: role_ref(r) }));
        }
    }
}

// [AS Sc:275] Ancient Quaga, 5.7 s cast, then a raidwide at 72.94 [AS Sc:278]
fn quaga_cast() {
    cast("thordan", ids::AID_ANCIENT_QUAGA, p::QUAGA_CAST_S);
}

fn quaga_hit() {
    effect("thordan", ids::AID_ANCIENT_QUAGA, roles());
}

// [AS Sc:851-863] Heavenly Heel: 3.7 s cast on the tank he faces, tank buster + Slashing Resistance Down 15 s [AS Co:StatusId 0xC3A, Sc:115]
fn heel_cast() {
    let tank = aggro("thordan");
    this.heel_target = tank;
    if tank != "" {
        cast("thordan", ids::AID_HEAVENLY_HEEL, p::HEEL_CAST_S, #{ target: tank });
    }
}

fn heel_hit() {
    let tank = this.heel_target;
    this.heel_target = "";
    if tank != "" && alive(tank) {
        effect("thordan", ids::AID_HEAVENLY_HEEL, [tank]);
        add_status(tank, "slashing_down", 15.0);
    }
}
