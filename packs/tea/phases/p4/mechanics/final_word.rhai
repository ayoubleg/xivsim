// P4 The Final Word: light / dark beacons and followers, two Ordained casts (Motion / Stillness) and the forced march.
// Source: tea_p4_seq.gd (P4) P4:824-875 (+ the shared rules of boss.rhai: ordained_resolve, forced_march). Where the
// party stands (P4:836-845) and the Motion steps of the bots (P4:853-855) are the strat's.

// P4:91-99 FW_STATUS / ORD_STATUS: debuff label -> status (logical names of ids.toml).
fn fw_status(kind) {
    if kind == "lb" { return "contact_regulation"; }
    if kind == "lf" { return "contact_prohibition"; }
    if kind == "db" { return "escape_detection"; }
    "escape_prohibition"
}

fn ord_status(kind) {
    if kind == "lb" { return "contact_regulation_ordained"; }
    if kind == "lf" { return "contact_prohibition_ordained"; }
    if kind == "db" { return "escape_detection_ordained"; }
    "escape_prohibition_ordained"
}

// P4:826-827
fn fw_cast() {
    cast("pa", ids::AID_FINAL_WORD, p::FW_CAST_S);
}

// P4:830-833 (the icon colour LIGHT / DARK of the Godot icon is the client's)
fn fw_debuffs() {
    for role in roles() {
        add_status(role, fw_status(this.fw[role]), p::FW_STATUS_S);
    }
}

// P4:848-850
fn ordained_cast(i) {
    let motion = this.fw_order[i] == "motion";
    cast("pa", if motion { ids::AID_ORD_MOTION } else { ids::AID_ORD_STILLNESS }, p::ORD_CAST_S);
}

// P4:858-859
fn ordained_check(i) {
    this.ordained_resolve(this.fw_order[i], "tea-p4-what-final-word");
}

// P4:862-875
fn fw_march() {
    let lb = "";
    let db = "";
    for role in roles() {
        let s = fw_status(this.fw[role]);
        if has_status(role, s) {                                              // P4:867-868
            remove_status(role, s);
        }
        add_status(role, ord_status(this.fw[role]), p::ORD_STATUS_S);         // P4:869-870
        if this.fw[role] == "lb" {
            lb = role;
        } else if this.fw[role] == "db" {
            db = role;
        }
    }
    this.forced_march(this.fw, lb, db);                                       // P4:875
}
