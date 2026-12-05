// Fixture mechanic: closures, hits, statuses, rules, strat values, text arguments.

fn wave() {
    let boss = pos("boss");
    let lists = [];
    let b = face("boss");
    lists.push(roles_where(|q| in_cone(q, boss, b, p::CONE_R, p::CONE_ANGLE)));
    effect("boss", ids::AID_WAVE);
    check_overlaps(lists, t("fx-wave-cones"));
    let all = [];
    for l in lists { all += l; }
    hit(all, t("fx-wave"), #{ vuln: "vuln_water", secs: 4.0 });
    add_status("m1", "mark", 10.0, #{ variant: 1 });
    this.cones.first = all;
}

fn resolve_all() {
    let tgts = targets(#{ closest: 2 }, pos("boss"));
    resolve("fx_wave", [#{ aimed_at: tgts[0], roles: tgts }], t("fx-wave"));
    let holder = strat_value("lightning_holder", []);
    kill(holder, t("fx-fail-lightning", #{ who: role_ref(holder), n: 2, d: num(1.25, 1) }));
    remove_npc("add1", #{ fx: "die", linger: 1.0 });
    untether_all();
}

fn on_tick() {
}
