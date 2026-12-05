// Fixture strat: placements and decisions only.

fn setup() {
    this.count = 0;
    teleport_all(frame("START", 0.0));
}

fn skip_to(start) {
    let m = mech_state();
    teleport_all(frame("START", m.side * 90.0));
}

fn open() {
    move_step("STACK", 0.0);
    // R7: no granted knockback resistance any more; the fixture pack declares no action, so nothing to press
    let ready = action_ready("t1", "sprint");
}

fn strat_only(n) {
    this.count += n;
    move("r1", rel(point("FAR"), 0.0));
    move_via("r2", points("PATH"));
}

fn lightning_holder() {
    sp::LIGHT_ROLE
}
