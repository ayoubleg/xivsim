// Decisions des bots pour la phase. Un bot est un joueur : il n'a que les commandes d'un joueur (move, use_action...).
fn setup() {
    teleport_all(frame("POS_START", 0.0));   // table de la strat, repere "xiv", nord 0
}

// appelee a la meme entree de frise que la fonction Mecaniques du meme nom (cleave_cast)
fn cleave_cast() {
    let m = mech_state();                    // copie de l'etat des mecaniques (lecture seule)
    move(m.tank, point("TANK_SPOT"));
}
