// Holiest of Holy (raidwide of Adelphel) and Holiest Hallowing (interruptible heal). Sources: BM1 AID comments, CB timeline.

// BM1 HoliestOfHoly 4.0 s cast; CB 62D4 (cast end = ability time)
fn holiest_cast(n) {
    cast("adelphel", ids::AID_HOLIEST_OF_HOLY, p::HOLIEST_CAST_S);
}

fn holiest_hit(n) {
    effect("adelphel", ids::AID_HOLIEST_OF_HOLY, roles());
}

// BM1 HoliestHallowing: Adelphel->Grinnaux, 4.0 s cast, "heal (interruptible)". LPDU: MT interrupts the first, the physical
// ranged the second, the OT the third. The sim has no interrupt action (engine gap, docs/tech/dsr-p1.md), so only the cast
// is shown; nobody is failed for it. TODO when the engine has an interrupt: the heal must go off if nobody interrupts.
fn hallowing_cast(n) {
    if exists("adelphel") {
        cast("adelphel", ids::AID_HOLIEST_HALLOWING, p::HALLOWING_CAST_S, #{ target: "grinnaux" });
    }
}

fn hallowing_end(n) {
}
