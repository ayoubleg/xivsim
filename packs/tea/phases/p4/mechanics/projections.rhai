// P4 Fate Projections (the "film" of Fate Calibration alpha and beta): spawn, scripted walks, deaths and words.
// Source: tea_p4_seq.gd (P4) P4:1018-1348, P4:1385-1392, P4:1522-1523. Projections spawn ON their player, wear its
// model, and only make the few scripted moves of the ACT log at 6.0 y/s (P4:1018-1025); the bots follow their own one
// (the strat's on_tick, P4:1196-1201).

// P4:1031-1055 _spawn_projections: projections in DESCENDING index order (P4:1033, the indices are all different, so
// the unstable sort_custom has one result), then the 4 Perfect Alexander clones. `index_of` = role -> index map.
fn spawn_projections(index_of) {
    let order = [];
    for r in roles() {                                                        // insertion sort, descending index
        let i = 0;
        while i < order.len() && index_of[order[i]] > index_of[r] { i += 1; }
        order.insert(i, r);
    }
    this.roam = #{};                                                          // P4:1034 _roam.clear()
    this.roam_order = [];
    this.roam_pre = #{};
    this.proj_frozen = #{};
    for role in order {
        let key = "proj_" + role;
        let spot = pos(role);
        spawn_npc(key, "proj", spot, bearing_of(center() - spot), #{ body_of: role });   // P4:1040-1046
        this.proj_text[role] = [];                                            // P4:1047
        this.proj_label(role);                                                // P4:1048
        tether(role, key, ids::TETHER_PROJECTION);                            // P4:1049 (drawn as two arrows by the client)
        this.roam[role] = #{ dest: spot };                                    // P4:1050 {"dest": spot, "n": 0} ("n" is never read)
        this.roam_order.push(role);
    }
    for i in 0..4 {                                                           // P4:1051-1055
        let q = p::CLONES[i];
        spawn_npc("clone" + i, "pa", q, bearing_of(center() - q));
        lock_facing("clone" + i, true);
    }
}

// P4:1186-1210 _update_roam (projection part): projections walk to their current destination in Godot float32 steps
// (npc.global_position += v3(dir * step), P4:1209); arrived = within 0.1 y, they then stay until the next scripted move.
fn update_roam(dt) {
    let keep = [];
    for role in this.roam_order {
        let key = "proj_" + role;
        if !exists(key) {                                                     // P4:1190-1192
            this.roam.remove(role);
            continue;
        }
        keep.push(role);
        let r = this.roam[role];
        let here = pos(key);
        this.roam_pre[role] = here;                                           // read by the strat's follow (P4:1196-1201)
        if "pause_until" in r && now() < r.pause_until {                      // P4:1202-1203
            continue;
        }
        let dest = r.dest;
        let d = dist_f32(here, dest);
        if d < p::PROJ_ARRIVED_Y {                                            // P4:1206-1207
            continue;
        }
        let speed = if "speed" in r { r.speed } else { p::PROJ_SPEED_Y };
        let step = speed * dt;                                                // P4:1208 minf(distance, yl(speed) * delta)
        if d < step { step = d; }
        npc_step(key, dest, step);                                            // P4:1209
        face_point(key, dest);                                                // P4:1210
    }
    this.roam_order = keep;
}

// A projection that "dies" (alpha: Shared Sentence, Aggravated Assault; beta: the per-slot kills, the tap, the beacons)
// leaves the scripts' world at the freeze (tether gone, no more walk, no longer counted) and plays its death clip now
// (the user's verdict 09/12: they die with an animation); the body then lies on the ground until the replay's
// `261 Remove` (ref p4_actlog/alpha.md section 5 and beta.md sections 1 + 6: the log has no death record, only Removes,
// and "corpses stay ~10 s").
fn proj_freeze(role) {
    if !exists("proj_" + role) || this.proj_frozen.contains(role) {
        return;
    }
    this.proj_leave_world(role);
    this.proj_frozen[role] = true;
    npc_fx("proj_" + role, "die", 0);                                        // docs/tech/animation.md 2.1: the clip plays now, the body stays down
}

// The replay's `261 Remove` of a projection: the (lying) actor is gone at once, no fade (animation.md 2.1).
fn proj_vanish(role) {
    let key = "proj_" + role;
    if !exists(key) {
        return;
    }
    if !this.proj_frozen.contains(role) {
        this.proj_leave_world(role);
    }
    this.proj_frozen.remove(role);
    remove_npc(key);
}

fn proj_leave_world(role) {
    let key = "proj_" + role;
    untether(role, key);                                                      // P4:1226-1227 remove_tether(pc(role)) + tether_removed(pc(role), npc)
    let i = this.beta_tethers.len() - 1;                                      // P4:1228-1234, last pair first
    while i >= 0 {
        let pair = this.beta_tethers[i];
        if pair[0] == key || pair[1] == key {
            if exists(pair[0]) { untether(pair[0], #{ silent: true }); }      // P4:1231-1232 is_instance_valid + remove_tether
            emit_tether_removed(pair[0], pair[1]);                            // P4:1233
            this.beta_tethers.remove(i);
        }
        i -= 1;
    }
    this.roam.remove(role);                                                   // P4:1235
    this.roam_order = this.roam_order.filter(|r| r != role);
}

// Beta: a kill (the ability snapshot happens now): hit points zero = the freeze `delay` later, then the actor stays until
// its Remove, BETA_REMOVE_AFTER_KILL_S after the snapshot (beta.md sections 1 + 6; see params.toml).
fn proj_corpse_later(role, delay) {
    after(delay, "proj_freeze", [role]);
    after(p::BETA_REMOVE_AFTER_KILL_S, "proj_vanish", [role]);
}

// Alpha: the freeze at the Shared Sentence / Aggravated Assault (see proj_freeze).
fn proj_freeze_later(role, delay) {
    after(delay, "proj_freeze", [role]);
}

// P4:1331-1332
fn proj_alive(role) {
    exists("proj_" + role) && !this.proj_frozen.contains(role)
}

// P4:1385-1392 _proj_remove: a projection that leaves the game without dying (tether away, actor removed).
fn proj_remove(role) {
    if !this.proj_alive(role) {
        return;
    }
    untether(role, "proj_" + role);                                           // P4:1389-1390
    this.roam.remove(role);                                                   // P4:1391
    this.roam_order = this.roam_order.filter(|r| r != role);
    remove_npc("proj_" + role);                                               // P4:1392
}

// P4:1336-1338 _proj_say: a revealed word of a projection.
fn proj_say(role, word) {
    this.proj_text[role].push(word);
    this.proj_label(role);
}

// P4:1341-1347 _proj_label: "<name>: <word> > <word>", shown only with the pack option "show_clone_text" (R9,
// pack.toml [[option]]; Godot: TeaSavedVariables show_clone_text, P4:1345): off -> no label (Godot: ""). The label
// keeps the tag "clone_text".
fn proj_label(role) {
    let key = "proj_" + role;
    if !exists(key) {
        return;
    }
    if !option("show_clone_text") {
        clear_label(key);
        return;
    }
    let w = this.proj_text[role];
    let n = w.len();
    let text = if n == 0 {
        t("tea-p4-clone-label-0", #{ who: role_ref(role) })
    } else if n == 1 {
        t("tea-p4-clone-label-1", #{ who: role_ref(role), w1: t(w[0]) })
    } else if n == 2 {
        t("tea-p4-clone-label-2", #{ who: role_ref(role), w1: t(w[0]), w2: t(w[1]) })
    } else {
        t("tea-p4-clone-label-3", #{ who: role_ref(role), w1: t(w[0]), w2: t(w[1]), w3: t(w[n - 1]) })
    };
    set_label(key, text, #{ tag: "clone_text" });
}
