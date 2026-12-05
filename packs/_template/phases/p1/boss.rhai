// Boss, adds et etat de depart de la phase. Seulement des `fn` a la racine (S002) ; l'etat vit dans `this` et doit etre
// initialise en entier dans setup() (S010).

fn setup() {
    // roles() = ["t1","t2","h1","h2","m1","m2","r1","r2"] ; le choix donne un index
    this.tank = roles()[choice("tpl_cleave_target")];
    spawn_npc("boss", v(100.0, 90.0), 180.0);   // cle, position XIV (x, z), cap en degres boussole (180 = sud)
    set_aggro("boss", this.tank);               // le boss suit et regarde celui qui l'a (aggro), comme en jeu
}

fn cleave_cast() {
    cast("boss", ids::AID_CLEAVE, 4.0);         // debut de cast : action, duree en secondes
}

fn boss_dies() {
    set_label("boss", t("tpl-boss-label-defeated"));
}
