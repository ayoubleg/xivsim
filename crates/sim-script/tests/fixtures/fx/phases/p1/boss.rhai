// Fixture boss script: spawns, casts, tethers, markers, drawing, timers, choices.

fn setup() {
    this.side = choice("fx_side");
    this.pair = choice_items("fx_pair");
    this.pulses = [];
    this.cones = #{};
    this.order = [];
    spawn_npc("boss", v(100.0, 100.0), 180.0);
    follow("boss", "t1", 999.0);
    add_avoid_zone("boss_zone", v(100.0, 100.0), 2.0);
}

fn skip_to(start) {
    if start == "mid" {
        teleport("boss", v(100.0, 95.0));
        this.pulses.push(-1);
    }
}

fn open() {
    cast("boss", ids::AID_SWING, 1.0, #{ target: "t1" });
    spawn_npc("add1", "add", v(110.0, 100.0), 270.0, #{ name_id: 0 });
    tether("add1", "t2", ids::TETHER_X);
    headmarker("h1", ids::ICON_A);
    marker("h2", "LC_1");
    yell("boss", t("fx-yell-open"));
    show_circle(v(110.0, 100.0), 5.0, 1.5, "aoe");
    show_cone(pos("boss"), 0.0, 10.0, 90, #{ standin_of: "boss" });
    bait_circle(2.0, "pick_far", [], 4.0);
    after(0.5, "late_cast", [2]);
}

fn pick_far() {
    roles_by_distance(pos("boss"))[7]
}

fn late_cast(n) {
    this.order.push(n);
    helper_cast(p::SPOT, ids::AID_WAVE, 0.5);
}

fn pulse(k) {
    this.pulses.push(k);
}

fn pulse_after(k) {
    this.pulses.push(k);
}
