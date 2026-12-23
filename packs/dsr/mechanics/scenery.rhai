// The simulator leaves a phase 0.5 s after its last scheduled entry.
// Keep the room on screen until the next replay anchor even when no
// actor performs an action during the last part of the transition.
fn transition_end() {}

// The two bodies are on the floor before Thordan arrives. The opening
// of P5 restores them on both direct starts and chained phase changes.
fn incarnation_dragons() {
    spawn_npc("darkscalevisual", "darkscale", v(85.0, 100.0), 90.0, #{ oid: 12647 });
    spawn_npc("vidofnirvisual", "vidofnir", v(111.0, 100.0), 270.0, #{ oid: 12648 });
    for dragon in ["darkscalevisual", "vidofnirvisual"] {
        npc_fx(dragon, "die", 0);
    }
}
