// P3 Inception: the Plasmaspheres chasing their tethered player, their Aetheroplasm / Electromagnetic Burst, and the
// Heavy zones each soaked orb leaves. Sources: tea_p3_seq.gd (P3) P3:960-1049 and tea_p3_slow_zones.gd (SZ).
// Where the tethered players wait and walk (P3:970-980, P3:988-994, P3:1042-1043) is the strat's.

// P3:960-971 (the moves of P3:971-980 are the strat's spheres_spawn())
fn spheres_spawn() {
    this.spheres = #{};                                                       // P3:961
    this.sphere_keys = [];
    this.sphere_spots = [];                                                   // P3:962
    for role in this.inc_tethered {                                           // P3:963
        let s = this.inc_sphere_of[role];
        let key = `sphere_${s}`;
        spawn_npc(key, "sphere", this.inc_a(p::INC_SPHERE_START[s]), 0.0);    // P3:966
        // P3:967 (`go` is a Rhai keyword: the field is `start`)
        this.spheres[key] = #{ role: role, alive: true, start: now() + p::SPHERE_IDLE_S };
        this.sphere_keys.push(key);
        tether(key, role, ids::TETHER_SPHERE);                                // P3:968-969
    }
}

// P3:997-1009 (called every frame from on_tick): the sphere walks to its player and explodes on contact.
fn update_spheres() {
    for key in this.sphere_keys {
        let s = this.spheres[key];
        if !s.alive || !exists(key) || now() < s.start { continue; }
        let target = pos(s.role);
        // P3:1004 npc.pos2().distance_to(target): float32 Vector2 in Godot, the sphere position being fed back frame
        // after frame in float32 (ORA p3/phase__default: a contact at 1.9999 y decided by the float32 track).
        let d = dist_f32(pos(key), target);
        // Explodes on contact: sphere hitbox 1.5 + player 0.5 [fflogs EU: explosions ~2 y from the bait] (P3:1005-1008).
        if d <= p::SPHERE_CONTACT_Y {
            this.sphere_explode(key);
            continue;
        }
        let step = p::SPHERE_SPEED_Y * dt();                                  // P3:1009 minf(d, yl(SPHERE_SPEED_Y) * delta)
        if d < step { step = d; }
        npc_step(key, target, step);                                          // P3:1009 global_position += ... (float32)
    }
}

// P3:1012-1043
fn sphere_explode(key) {
    this.spheres[key].alive = false;
    let role = this.spheres[key].role;
    let c = pos(role);
    // P3:1017 _dbg: debug print only
    show_circle(c, p::SPHERE_R, 0.5, "p3_sphere_explosion");
    let hits = roles_where(|q| in_circle(q, c, p::SPHERE_R));
    effect(key, ids::AID_AETHEROPLASM, hits, c);
    for r in hits {
        if r != role {
            kill(r, t("tea-p3-death-aetheroplasm", #{ who: role_ref(r), bait: role_ref(role) }));
        }
    }
    // Two explosions overlapping (other tethered player or previous explosion < 12 y) [BM] (P3:1024-1033).
    let others = [];
    for o in this.sphere_spots { others.push(o); }
    for k2 in this.sphere_keys {
        if k2 != key && this.spheres[k2].alive {
            others.push(pos(this.spheres[k2].role));
        }
    }
    for o in others {
        let d = dist(o, c);
        if d < p::SPHERE_BURST_DIST {
            fail(t("tea-p3-fail-em-burst", #{ who: role_ref(role), dist: num(d, 1) }));
            effect(key, ids::AID_EM_BURST, roles());
            break;
        }
    }
    this.sphere_spots.push(c);
    // The orb leaves a zone where it stood (not where the bait stood) [Log: Heavy 20 %, ~22 s] (P3:1035-1038).
    this.slow_zones_on = true;
    this.slow_zone_add(pos(key), now());
    untether(key, role);                                                      // P3:1039-1040
    remove_npc(key);                                                          // P3:1041
    // P3:1042-1043 "straight to the gathering under Alex": the strat moves `role` (sphere_done, read by its on_tick and
    // spheres_force).
    this.sphere_done.push(role);
}

// P3:1046-1049
fn spheres_force() {
    for key in this.sphere_keys {
        if this.spheres[key].alive {
            this.sphere_explode(key);
        }
    }
}

// --- Heavy zones (tea_p3_slow_zones.gd) ---

// SZ:31-39: a zone at `c` (position of the orb), alive for LIFE_S from `at` (phase time).
fn slow_zone_add(c, at) {
    let key = `slowzone${this.sz_next}`;
    this.sz_next += 1;
    this.sz_zones.push(#{ key: key, center: c, end: at + p::SLOW_LIFE_S });
    spawn_npc(key, "slow_zone", c, 0.0);
    // SZ:37-39: the usual ground circle stands in for the game effect when the client has none.
    show_circle(c, p::SLOW_ZONE_R, p::SLOW_LIFE_S, "p3_slow_zone", #{ standin_of: "slow_zone" });
}

// SZ:42-60 (every frame once a zone exists, P3:680-681)
fn slow_zones_update(at) {
    let keep = [];
    for z in this.sz_zones {                                                  // SZ:43-46 (on a copy)
        if at >= z.end {
            remove_npc(z.key);
        } else {
            keep.push(z);
        }
    }
    this.sz_zones = keep;
    let zones = this.sz_zones;
    for role in roles() {                                                     // SZ:47-60
        let q = pos(role);
        let inside = false;
        for z in zones {
            if in_circle(q, z.center, p::SLOW_ZONE_R) {
                inside = true;
                break;
            }
        }
        if inside && !(role in this.sz_slowed) {
            this.sz_slowed[role] = true;
            set_speed_factor(role, "heavy", 1.0 - p::SLOW_PERCENT / 100.0);   // SZ:57 _scale_speed(c, 0.8)
            add_status(role, "heavy", 9999.0);                                // SZ:58
        } else if !inside && role in this.sz_slowed {
            this.slow_release(role);
        }
    }
}

// SZ:63-66
fn slow_release(role) {
    this.sz_slowed.remove(role);
    clear_speed_factor(role, "heavy");                                        // SZ:65 _scale_speed(c, 1 / 0.8)
    remove_status(role, "heavy");                                             // SZ:66
}

// SZ:70-75: removes every zone and gives the speed back.
fn slow_zones_clear() {
    for z in this.sz_zones {
        remove_npc(z.key);
    }
    this.sz_zones = [];
    for role in roles() {                                                     // _slowed.keys(): insertion order
        if role in this.sz_slowed { this.slow_release(role); }
    }
}
