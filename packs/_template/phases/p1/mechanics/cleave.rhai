// Une mecanique : cone frontal sur le tank. Les fonctions Mecaniques ont acces a toute l'API ; les strats seulement
// aux fonctions marquees [S] dans le guide.

fn cleave() {
    let boss = pos("boss");
    let bearing = bearing_of(pos(this.tank) - boss);
    show_cone(boss, bearing, p::CLEAVE_R, p::CLEAVE_ANGLE, 0.5);       // telegraphe : origine, cap, rayon, angle, duree
    effect("boss", ids::AID_CLEAVE, [this.tank]);                     // l'action touche : source, action, cibles
    // la fermeture ne voit pas `this` (S007) : on lit this.tank avant
    let hits = roles_where(|q| in_cone(q, boss, bearing, p::CLEAVE_R, p::CLEAVE_ANGLE));
    let tank = this.tank;
    for role in hits {
        if role != tank {
            fail(t("tpl-fail-cleave", #{ who: role_ref(role) }));
        }
    }
    hit(hits, t("tpl-spell-cleave"), #{ vuln: "cleave_vuln", secs: p::VULN_S });
}
