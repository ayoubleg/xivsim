// 25540. The action starts at the departure point. C094 hides the body
// during C117 (frames 12..19), then C011 and the landing effect coincide.
fn thordan_jump(at, bearing) {
    clear_aggro("thordan");
    effect("thordan", ids::AID_TELEPORT_P2, [], at);
    after(12.0 / 30.0, "thordan_leaves");
    after(19.0 / 30.0, "thordan_lands", [at, bearing]);
}

fn thordan_leaves() {
    set_visible("thordan", false);
}

fn thordan_lands(at, bearing) {
    teleport("thordan", at);
    set_bearing("thordan", bearing);
    set_visible("thordan", true);
}
