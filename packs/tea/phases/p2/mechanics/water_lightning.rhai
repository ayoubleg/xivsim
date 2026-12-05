// P2 Compressed Water / Lightning stacks (4 sets), the Liquid Rage tornadoes they leave and the Gelid Gaol.
// Source: tea_p2_seq.gd (P2). Where the stacks are taken is the strat's wl_positions(); who holds the Lightning of
// sets 2-4 is the strat's wl_lightning_holder (P2:352-354 "[Log, LPDU]").

// P2:856-877
fn wl_apply(set_index) {
    let s = this.wl_sets[set_index];
    if !("water" in s) {                                                       // P2:858
        let options = p::WATER_OPTIONS;                                        // P2:859
        let pick = options[choice(`p2_water${set_index + 1}`)];                // P2:860
        // P2:861-866: the game hands the Water to ONE random player hit by the previous explosion [user 30/11]: the
        // pick stays in that stack (no previous explosion on a late start: the old free pick). --xold-water-pick is
        // a dev flag, never set.
        let prev = [];
        if set_index > 0 {
            let before = this.wl_sets[set_index - 1];
            if "water_hits" in before { prev = before.water_hits; }
        }
        let lightning = if "lightning" in s { s.lightning } else { "" };
        let zone = [];
        for r in options {
            if r in prev && !this.wl_vuln_of(r, "water") && r != lightning { zone.push(r); }
        }
        if zone.len() > 0 && !(pick in zone) {
            pick = zone[options.index_of(pick) % zone.len()];
        }
        // P2:867-871: never on someone under Water vulnerability or holding the Lightning.
        let tries = 0;
        while (this.wl_vuln_of(pick, "water") || pick == lightning) && tries < p::WATER_PICK_TRIES {
            pick = options[(options.index_of(pick) + 1) % options.len()];
            tries += 1;
        }
        s.water = pick;                                                        // P2:872
        this.wl_sets[set_index] = s;
    }
    // P2:873-874 late start: only what is left of the debuff (applied at WL_APPLY_T in a full run).
    let late = now() - p::WL_APPLY_T[set_index];
    let left = p::WL_S - (if late > 0.0 { late } else { 0.0 });
    add_status(s.water, "water", left);                                        // P2:875
    add_status(s.lightning, "lightning", left);                                // P2:876-877
}

// P2:885-908: late start: the sets resolved before now left their vulnerabilities [tester 22/11].
fn skip_wl_vulns() {
    for i in 0..4 {
        if p::WL_RESOLVE_T[i] >= now() { break; }                              // P2:887-888
        let s = this.wl_sets[i];
        if !("water" in s) {                                                   // P2:890-897
            let options = p::WATER_OPTIONS;
            let pick = options[choice(`p2_water${i + 1}`)];
            let lightning = if "lightning" in s { s.lightning } else { "" };
            let tries = 0;
            while (this.wl_vuln_of(pick, "water") || pick == lightning) && tries < p::WATER_PICK_TRIES {
                pick = options[(options.index_of(pick) + 1) % options.len()];
                tries += 1;
            }
            s.water = pick;
            this.wl_sets[i] = s;
        }
        for kind in ["water", "lightning"] {                                   // P2:898-908
            let holder = s[kind];
            let end = p::WL_RESOLVE_T[i] + p::WL_VULN_S;                       // `until` in the source
            if end <= now() { continue; }
            if !(holder in this.wl_vuln) { this.wl_vuln[holder] = #{}; }
            this.wl_vuln[holder][kind] = end;
            add_status(holder, `${kind}_vuln`, end - now());
        }
    }
}

// P2:959-988
fn wl_resolve(set_index) {
    let s = this.wl_sets[set_index];
    // Start "Gavel" (144 s): set 4 was never applied (wl_apply(3) is at 141.43 s, skip_to(7) skips it); P2:964
    // `s["water"]` raises a GDScript error that aborts the whole call in Godot: nothing resolves.
    if !("water" in s) { return; }
    for kind in ["water", "lightning"] {                                       // P2:961
        if kind == "lightning" && "cleansed" in s && s.cleansed { continue; }  // P2:962-963
        let holder = s[kind];                                                  // P2:964
        let c = pos(holder);                                                   // P2:965
        let is_water = kind == "water";
        show_circle(c, p::STACK_R, 0.5, if is_water { "p2_water" } else { "p2_lightning" });   // P2:966
        let hits = roles_where(|q| in_circle(q, c, p::STACK_R));               // P2:967
        effect(holder, if is_water { ids::AID_CRASHING_WAVE } else { ids::AID_CRASHING_THUNDER }, hits);   // P2:968
        let spell = if is_water { "tea-p2-crashing-wave" } else { "tea-p2-crashing-thunder" };   // P2:969
        if is_water {                                                          // P2:970-971
            s.water_hits = hits;
            this.wl_sets[set_index] = s;
        }
        // P2:972-973 --debug-p2 print
        if debug_enabled("p2") { debug(`[P2 ${now()}] ${spell} holder=${holder} stack=${hits}`); }
        if is_water && (hits.len() < p::WATER_MIN || hits.len() > p::WATER_MAX) {   // P2:974-975
            fail(t("tea-p2-fail-water-count", #{ spell: t(spell), count: hits.len() }));
        }
        if !is_water && hits.len() != p::LIGHTNING_NEEDED {                    // P2:976-977
            fail(t("tea-p2-fail-lightning-count", #{ spell: t(spell), count: hits.len() }));
        }
        for role in hits {                                                     // P2:978-980
            if this.wl_vuln_of(role, kind) {
                kill(role, t("tea-p2-death-stack-vuln", #{ who: role_ref(role), spell: t(spell), kind: t(`tea-p2-kind-${kind}`) }));
            }
        }
        if !(holder in this.wl_vuln) { this.wl_vuln[holder] = #{}; }           // P2:981-983
        this.wl_vuln[holder][kind] = now() + p::WL_VULN_S;
        remove_status(holder, kind);                                           // P2:984
        add_status(holder, `${kind}_vuln`, p::WL_VULN_S);                      // P2:985-987
    }
    s = this.wl_sets[set_index];
    s.water_pos = pos(s.water);                                                // P2:988
    this.wl_sets[set_index] = s;
}

// P2:991-992
fn tornado_spawn(set_index) {
    this.spawn_tornado(set_index, this.wl_sets[set_index].water_pos);
}

// P2:995-998
fn spawn_tornado(index, at) {
    let key = `rage${index}`;
    spawn_npc(key, "rage", at, 0.0);                                           // P2:997
    add_avoid_zone(key, at, p::RAGE_ZONE_R);                                   // P2:998
}

// P2:1001-1007
fn freeze_tornado(index) {
    let key = `rage${index}`;
    let at = if exists(key) { pos(key) } else { strat_value("first_water_spot", []) };   // P2:1003 (WM_D)
    remove_npc(key);                                                           // P2:1004
    remove_avoid_zone(key);                                                    // P2:1005
    spawn_npc("gaol", "gaol", at, 0.0);                                        // P2:1006
    this.gaol_alive = true;                                                    // P2:1007
}

// P2:1617-1622: a perfect BPOG cleanses the Lightning [user 22/11]: it no longer resolves at 170.4 s.
fn cleanse_lightning(set_index) {
    let s = this.wl_sets[set_index];
    s.cleansed = true;                                                         // P2:1619
    this.wl_sets[set_index] = s;
    let holder = if "lightning" in s { s.lightning } else { "" };              // P2:1620
    if holder != "" && has_status(holder, "lightning") {                       // P2:1621-1622
        remove_status(holder, "lightning");
    }
}

// P2:1739-1764: walking into a Liquid Rage tornado (before it is frozen) sets it off: wipe [tester 22/11; radius
// Déduit]. Whoever stands there at the spawn only counts once they have left it.
fn rage_touch_tick() {
    for i in 0..p::RAGE_COUNT {                                                // P2:1746
        let key = `rage${i}`;
        if !exists(key) || key in this.rage_reported { continue; }             // P2:1748-1749
        let at = pos(key);
        if !(key in this.rage_exempt) {                                        // P2:1750-1754
            let ex = #{};
            for role in roles() {
                if dist(pos(role), at) <= p::RAGE_TOUCH_Y { ex[role] = true; }
            }
            this.rage_exempt[key] = ex;
        }
        let ex = this.rage_exempt[key];
        for role in roles() {                                                  // P2:1755-1764
            let inside = dist(pos(role), at) <= p::RAGE_TOUCH_Y;
            if role in ex {
                if !inside { ex.remove(role); }
                continue;
            }
            if inside {
                this.rage_reported[key] = true;
                fail(t("tea-p2-fail-rage-touch", #{ who: role_ref(role) }));
                break;
            }
        }
        this.rage_exempt[key] = ex;
    }
}
