// Both appearances use the same positions and eye links. TeleportEye
// has no combat targets. Its C117 starts on the first frame of the clip.
fn show_eyes() {
    spawn_npc("eye_w", "right_eye", p::EYE_START_W, 90.0);
    spawn_npc("eye_e", "left_eye", p::EYE_START_E, 270.0);
    set_targetable("eye_w", false);
    set_targetable("eye_e", false);
    spawn_npc("estinien", p::ESTINIEN, 180.0);
    tether("eye_e", "estinien", ids::TETHER_LEFT_EYE);
    tether("eye_w", "estinien", ids::TETHER_RIGHT_EYE);
}

fn separate_eyes() {
    for pair in [["eye_w", p::EYE_W], ["eye_e", p::EYE_E]] {
        let eye = pair[0];
        face_point(eye, pair[1]);
        effect(eye, ids::AID_TELEPORT_EYE, [], pair[1]);
        npc_move(eye, pair[1], p::EYE_DRIFT_S);
    }
    after(p::EYE_DRIFT_S, "eyes_face_in");
}

fn eyes_face_in() {
    for eye in ["eye_w", "eye_e"] { face_point(eye, center()); }
}
