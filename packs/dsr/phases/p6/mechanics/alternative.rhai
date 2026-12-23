// The dragon, eyes and helpers all have independent visibility windows.
// The P7 combat actor enters at layout 0x50, well after the change of map.
fn nidhogg_gone() {
    remove_npc("nidhogg_exit");
}

fn alphinaud_appears() {
    spawn_npc("alphinaud", p::ALPHINAUD, 0.0);
    npc_fx("alphinaud", "timeline", 7756);
}

fn eyes_drift() {
    separate_eyes();
    effect("estinien", ids::AID_RESENTMENT, roles());
}

fn estinien_pose() {
    model_state("estinien", 27, 0.0);
}

fn alphinaud_approach() {
    face_point("alphinaud", p::ALPHINAUD_CAST_AT);
    npc_move("alphinaud", p::ALPHINAUD_CAST_AT, 1.22);
    after(1.22, "alphinaud_aim");
}

fn alphinaud_aim() {
    face_point("alphinaud", p::EYE_E);
}

fn alphinaud_cast() {
    cast("alphinaud", ids::AID_ALPHINAUD_VISUAL1, 1.7, #{ target: "eye_e" });
}

fn alphinaud_hit() {
    effect("alphinaud", ids::AID_ALPHINAUD_VISUAL1, ["eye_e"]);
}

fn alphinaud_turn() {
    face_point("alphinaud", p::ESTINIEN);
}

fn alphinaud_react() {
    npc_fx("alphinaud", "timeline", 10602);
}

fn shockwave_sky() {
    weather(p::WEATHER_SHOCKWAVE, 3.0);
}

fn shockwave() {
    model_state("alphinaud", 12, 0.0);
    model_state("estinien", 6, 0.0);
    helper_impact("alt_shockwave", ids::AID_SHOCKWAVE_P7, p::ABSORB_AT, 180.0, roles());
    npc_fx("estinien", "timeline", 10508);
    npc_fx("alphinaud", "timeline", 8956);
}

// 12611 at (100,88) is the recorded target of all four effects. No
// targetable Dragon-king at this spot. His 7747 is at the centre in P7.
fn absorption_target() {
    spawn_npc("absorb", "thordan_p5", p::ABSORB_AT, 180.0);
    set_targetable("absorb", false);
    set_visible("absorb", false);
}

fn southern_eyes() {
    spawn_npc("eye_s", "left_eye", v(104.0, 122.0), 0.0);
    spawn_npc("eye_se", "left_eye", v(105.0, 120.5), 0.0);
    for key in ["eye_s", "eye_se"] {
        set_targetable(key, false);
        face_point(key, p::ABSORB_AT);
    }
}

fn absorb_eye(eye, action, last_frame) {
    if eye == "eye_e" || eye == "eye_w" { untether(eye, "estinien"); }
    face_point(eye, p::ABSORB_AT);
    effect(eye, action, ["absorb"], p::ABSORB_AT);
    after(last_frame / 30.0, "hide_absorbed_eye", [eye]);
}

fn hide_absorbed_eye(eye) {
    set_visible(eye, false);
}

fn eyes_gone() {
    for key in ["eye_w", "eye_e", "eye_s", "eye_se"] { remove_npc(key); }
}

fn alternative_end() {
    helper_impact("alt_end", ids::AID_ALTERNATIVE_END, p::ABSORB_AT, 180.0, roles());
}

fn final_platform() {
    weather(p::WEATHER_FINAL, 0.0);
}

fn witnesses_leave() {
    remove_npc("estinien");
    remove_npc("alphinaud");
}

fn retire_absorption_target() {
    remove_npc("absorb");
}
