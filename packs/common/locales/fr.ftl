# Textes génériques de la simulation, français (06-i18n.md §3.1). Mêmes clés et mêmes variables que en.ftl.
# Vocabulaire : celui des raiders FR (MT/OT, H1/H2, M1/M2, R1/R2 gardés tels quels, "stack", "wipe").

## Noms de rôles
role-t1 = Tank 1
role-t2 = Tank 2
role-h1 = Soigneur 1
role-h2 = Soigneur 2
role-m1 = Mêlée 1
role-m2 = Mêlée 2
role-r1 = Distance 1
role-r2 = Distance 2

## Étiquettes courtes de rôles (étiquettes de choix générées)
role-short-t1 = MT
role-short-t2 = OT
role-short-h1 = H1
role-short-h2 = H2
role-short-m1 = M1
role-short-m2 = M2
role-short-r1 = R1
role-short-r2 = R2

## Liste des erreurs
fail-death = MORT : { $reason }
fail-hit-with-vuln = { $who } (touché par { $spell } avec { $vuln })
fail-hit-by-n = { $who } touché par { $count } × { $spell }
fail-deathwall = { $who } a touché le mur mortel.
fail-hit-foreign = { $who } (touché par { $spell } visant un autre joueur)
fail-stack-too-small = { $who } ({ $spell } partagé à { $count }, { $min } requis)

## Noms de nœuds affichés par le mur mortel
node-name-bot = { $role } (Bot)
node-name-human = Joueur

## Fin d'une mécanique
end-clean = Mécanique propre.
end-over = Mécanique terminée : { $count } erreur(s).

## Points cardinaux
compass-n = N
compass-ne = NE
compass-e = E
compass-se = SE
compass-s = S
compass-sw = SO
compass-w = O
compass-nw = NO

## Choix
choice-random = Au hasard

## Noms de PNJ donnés par le moteur
game-name = { $name }
npc-helper = Assistant
