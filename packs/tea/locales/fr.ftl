# Textes du pack TEA, français. Mêmes clés et mêmes variables que en.ftl.
# Règles : un nom d'action, de statut ou de PNJ du jeu est recopié depuis game.fr.toml (noms officiels, jamais traduits à
# la main) ; les textes propres au pack (menus, choix, messages d'erreur, points de départ) sont écrits comme le dirait un
# raider FR. Vocabulaire repris de la toolbox LPDU et du dépôt TEA de l'utilisateur : Protean, Dolls, Nisi, Chakram, stack,
# spread, balise lumineuse / sombre, trine, wipe.

tea-pack-name = L'Épopée d'Alexander (fatal)
tea-strat-lpdu = LPDU
tea-strat-naur = NAUR
tea-strat-jp = JP

## P1 Liquide vivant
tea-p1-name = [P1] Liquide vivant

## Points de départ
tea-p1-start-pull = Pull
tea-p1-start-tornadoes-1 = Tornades 1
tea-p1-start-dolls = Dolls
tea-p1-start-protean-1 = Protean 1
tea-p1-start-tank-tethers = Liens tanks
tea-p1-start-throttle = Throttle
tea-p1-start-protean-2 = Protean 2

## Mécaniques du menu
tea-p1-mech-opening-tornadoes-1 = Ouverture + Tornades 1
tea-p1-mech-dolls-exhaust = Dolls / Échappement
tea-p1-mech-protean-1 = Protean 1
tea-p1-mech-tank-tethers-drainage = Liens tanks / Drainage
tea-p1-mech-throttle = Throttle
tea-p1-mech-protean-2 = Protean 2

## Choix
tea-choice-p1-tornado1 = Tornades 1 : nord relatif
tea-choice-p1-hand1 = 1re Main
tea-choice-p1-embolus1 = Tornade sans Caillot (rel.)
tea-choice-p1-hand2 = 2e Main
tea-choice-p1-embolus2 = Tornade sans Caillot 2 (rel.)
tea-choice-p1-tornado2 = Tornades 2 : nord relatif
tea-choice-p1-throttle-a = Throttle : joueur épargné 1
tea-choice-p1-throttle-b = Throttle : joueur épargné 2
tea-opt-p1-hand-parting = Séparation (ensemble)
tea-opt-p1-hand-prayer = Prière (écartés)
tea-opt-west = Ouest
tea-opt-south = Sud
tea-opt-east = Est
tea-opt-role-t1 = MT
tea-opt-role-t2 = OT
tea-opt-role-h1 = H1
tea-opt-role-h2 = H2
tea-opt-role-m1 = M1
tea-opt-role-m2 = M2
tea-opt-role-r1 = R1
tea-opt-role-r2 = R2

## Noms de PNJ (noms officiels du jeu, game.fr.toml)
tea-npc-living-liquid = Liquide vivant
tea-npc-liquid-hand = Membre liquide
tea-npc-liquid-rage = Furie liquide
tea-npc-jagd-doll = Poupée jagd
tea-npc-embolus = Caillot

## Étiquettes au-dessus des PNJ
tea-p1-hand-label-parting = Membre liquide - SÉPARATION
tea-p1-hand-label-prayer = Membre liquide - PRIÈRE
tea-p1-hand-label = Membre liquide
tea-p1-liquid-label-defeated = Liquide vivant (vaincu)

## Noms de sorts utilisés dans les lignes d'erreur
tea-p1-fluid-swing = Coup fluide
tea-p1-fluid-strike = Frappe fluide
tea-p1-protean-wave-cones = cônes de Vague inconstante
tea-p1-invisible-protean-wave-cones = cônes de Vague inconstante invisible
tea-p1-exhausts = Échappements
tea-p1-protean-wave = Vague inconstante
tea-p1-invisible-protean-wave = Vague inconstante invisible
tea-p1-2nd-invisible-protean-wave = 2e Vague inconstante invisible
tea-p1-2nd-invisible-protean-wave-cones = cônes de la 2e Vague inconstante invisible
tea-p1-sluice-puddles = flaques d'Éclusage

## Erreurs et morts
tea-p1-fail-fluid-swing = { $who } s'est pris Coup fluide.
tea-p1-fail-fluid-strike = { $who } s'est pris Frappe fluide.
tea-p1-fail-hand-parting = Main de séparation : boss à { $dist } y l'un de l'autre (doivent être collés).
tea-p1-fail-hand-prayer = Main de prière : boss à { $dist } y l'un de l'autre (doivent être écartés).
tea-p1-death-tornado-wave = { $who } s'est pris une Vague inconstante visant { $target }.
tea-p1-death-invisible-tornado-wave = { $who } s'est pris une Vague inconstante invisible visant { $target }.
tea-p1-death-drainage = { $who } s'est pris Drainage (tank buster sur { $target }).
tea-p1-death-throttle = { $who } : Suffocation expirée (non purgée).
tea-p1-fail-embolus = { $who } a touché un Caillot (explosion).
tea-p1-fail-void-zone = { $who } est resté dans une zone vide de Furie liquide.
tea-p1-fail-doll-fed-early = Doll de { $who } nourrie au-dessus de 25 % PV (Complexité réductible).
tea-p1-wipe-hand-of-pain-gap = WIPE : Hand of Pain avec { $gap } % de PV d'écart entre Liquide vivant ({ $a } %) et Membre liquide ({ $b } %), plus de { $max } %.

## P2 Justicier + Croiseur-chasseur
tea-p2-name = [P2] Justicier + Croiseur-chasseur

## Points de départ
tea-p2-start-limit-cut = Intermission (Dépassement de limites)
tea-p2-start-bosses = Boss (Nisi)
tea-p2-start-chakrams = Chakrams
tea-p2-start-wl-1 = 1re Eau/Foudre
tea-p2-start-missiles = Missiles / Compte
tea-p2-start-verdict = Ouverture de procès
tea-p2-start-wl-3 = 3e Eau/Foudre
tea-p2-start-gavel = Conclusion de procès
tea-p2-start-after-gavel = Après Conclusion de procès
tea-p2-start-before-pass-3 = Avant la 3e passe

## Mécaniques du menu
tea-p2-mech-limit-cut = Intermission (Dépassement de limites)
tea-p2-mech-nisi-chakrams-wl-1 = Nisi + Chakrams + Eau/Foudre 1
tea-p2-mech-missiles-enumeration = Missiles / Compte
tea-p2-mech-verdict-wl-2 = Ouverture de procès + Eau/Foudre 2
tea-p2-mech-pass-3-wl-3-gavel = 3e passe + Eau/Foudre 3 + Conclusion de procès
tea-p2-mech-after-gavel = Après Conclusion de procès (BPOG)

## Choix
tea-choice-p2-lc-low = Dépassement de limites : les quatre rôles avec 1 à 4
tea-choice-p2-lc-low-order = Dépassement de limites : numéros 1 à 4 de ces quatre rôles (dans l'ordre des rôles)
tea-choice-p2-lc-high-order = Dépassement de limites : numéros 5 à 8 des quatre autres rôles (dans l'ordre des rôles)
tea-choice-p2-lc-numbers = Dépassement de limites : numéro de chaque rôle
tea-choice-p2-blaster-axis = Canon faucon : 1er axe
tea-choice-p2-nisi-initial = Nisi initial sur
tea-choice-p2-lightning-dps = 1re Foudre (DPS)
tea-choice-p2-water-healer = 1re Eau (healer)
tea-choice-p2-chakram-axis = Axe des chakrams
tea-choice-p2-chakram-t1 = Le chakram 1 vise
tea-choice-p2-chakram-t2 = Le chakram 2 vise (un autre joueur)
tea-choice-p2-ot-cleave = OT vs Écrasement tournoyant (cleave)
tea-choice-p2-ot-shield = Visée de l'OT du Bouclier plasma
tea-choice-p2-ice-tank = Missile de glace (tank)
tea-choice-p2-enum = Compte (2 DPS)
tea-choice-p2-water2 = 2e Eau (hors tank)
tea-choice-p2-water3 = 3e Eau (hors tank)
tea-choice-p2-water4 = 4e Eau (hors tank)
tea-opt-axis-nw-se = NO-SE
tea-opt-axis-n-s = N-S
tea-opt-axis-ne-sw = NE-SO
tea-opt-axis-e-w = E-O
tea-opt-p2-nisi-dps = 4 DPS
tea-opt-p2-nisi-supports = 4 supports
tea-opt-p2-ot-cleave-dodge = Esquive
tea-opt-p2-ot-cleave-fail = Rate (reste devant)
tea-opt-p2-ot-shield-middle = Au milieu
tea-opt-p2-ot-shield-10 = 10° d'écart (OK)
tea-opt-p2-ot-shield-35 = 50° d'écart (raté)
tea-opt-p2-ice-mt = MT (BJ)
tea-opt-p2-ice-ot = OT (CC)
tea-opt-p2-enum-m1-m2 = M1+M2
tea-opt-p2-enum-m1-r1 = M1+R1
tea-opt-p2-enum-m1-r2 = M1+R2
tea-opt-p2-enum-m2-r1 = M2+R1
tea-opt-p2-enum-m2-r2 = M2+R2
tea-opt-p2-enum-r1-r2 = R1+R2

## Noms de PNJ (noms officiels du jeu, game.fr.toml)
tea-npc-brute-justice = Justicier
tea-npc-cruise-chaser = Croiseur-chasseur
tea-npc-steam-chakram = Chakram de vapeur
tea-npc-gelid-gaol = Geôle de glace
tea-npc-plasma-shield = Bouclier plasma

## Répliques de boss
# P2:1336 yell(npcs["cc"], "Initiating new combat protocol... Commence final judgment!", "Mode Justice ultime")
tea-p2-yell-final-judgment = Unités de combat... Mode “Justice ultime” !

## Lettres des Nisi
tea-p2-letter-0 = α
tea-p2-letter-1 = β
tea-p2-letter-2 = γ
tea-p2-letter-3 = δ
tea-p2-no-nisi = pas de Nisi
tea-p2-kind-water = eau
tea-p2-kind-lightning = foudre

## Noms de sorts utilisés dans les lignes d'erreur
tea-p2-alpha-sword = Épée alpha
tea-p2-super-blassty-charge = Super charge Blassty
tea-p2-hawk-blasters = Canons faucon
tea-p2-crashing-wave = Vague percutante
tea-p2-crashing-thunder = Éclair percutant

## Erreurs et morts
tea-p2-death-hawk-blaster = { $who } s'est pris Canon faucon.
tea-p2-death-lc-aimed = { $who } s'est pris { $spell } visant { $target }.
tea-p2-wipe-2nd-nisi = WIPE : { $who } a reçu une 2e Peine provisoire ultime ({ $given } en plus de { $held }).
tea-p2-death-nisi-touch = { $a } ({ $la }) et { $b } ({ $lb }) se sont touchés avec des Nisi différents.
tea-p2-fail-water-count = { $spell } : { $count } joueurs dans le stack (3 à 6 requis).
tea-p2-fail-lightning-count = { $spell } : { $count } joueurs dans le stack (exactement 2 requis).
tea-p2-death-stack-vuln = { $who } s'est pris { $spell } avec la vulnérabilité { $kind }.
tea-p2-death-chakram = { $who } s'est pris Œil du chakram.
tea-p2-death-spin-crusher = { $who } s'est pris Écrasement tournoyant.
tea-p2-death-earth-missile = { $who } s'est pris un Missile de terre.
tea-p2-death-enumeration = Compte sur { $holder } : { $count } joueurs (exactement 3 requis).
tea-p2-death-ice-missile = { $who } s'est pris le Missile de glace.
tea-p2-fail-tornado-not-frozen = La 1re tornade n'a pas été gelée par le Missile de glace (pas de Geôle de glace pour Vent turbine).
tea-p2-fail-mine-not-soaked = Mine cachée { $n } non prise (Déflagration de mine).
tea-p2-death-flarethrower = { $who } s'est pris Lance-brasiers.
tea-p2-fail-flare-missed = Lance-brasiers a raté la 2e tornade (elle reste et wipe plus tard).
tea-p2-fail-plasma-shield = Bouclier plasma pas orienté vers le milieu de l'arène ({ $off }° d'écart, max { $max }°) : le groupe ne peut le frapper que de face.
# décision du 2026-12-02 : un bouclier tourné dos au groupe est intouchable, l'enrage du Croiseur-chasseur wipe le groupe
tea-p2-wipe-plasma-shield = WIPE : Bouclier plasma pas tourné vers le groupe ({ $off }° d'écart, max { $max }°) : il est intouchable, l'enrage du Croiseur-chasseur wipe le groupe.
tea-p2-death-propeller = { $who } s'est pris Vent turbine (pas derrière la Geôle de glace).
tea-p2-fail-gavel = Conclusion de procès : { $who } porte { $holds }, Jugement { $judgment }.
tea-p2-death-drp = { $who } s'est pris Double coup de roquette.
tea-p2-fail-drp-not-shared = Double coup de roquette pas partagé par les deux tanks.
tea-p2-death-super-jump = { $who } s'est pris Super saut sur { $target }.
tea-p2-fail-apoc-ray = { $who } s'est pris Rayon apocalyptique.
tea-p2-fail-rage-touch = WIPE : { $who } a touché la tornade de Furie liquide.

## P3 Primo-Alexander
tea-p3-name = [P3] Primo-Alexander

## Points de départ
tea-p3-start-temporal-stasis = Stase temporelle
tea-p3-start-chastening-heat-1 = Chaleur de l'ordalie 1
tea-p3-start-inception = Commencement
tea-p3-start-inception-flarethrowers = Commencement : Lance-brasiers
tea-p3-start-inception-debuffs = Commencement : debuffs
tea-p3-start-chastening-heat-2 = Chaleur de l'ordalie 2
tea-p3-start-wormhole = Wormhole
tea-p3-start-ih-enumeration = Chaleur purifiante / Compte
tea-p3-start-mega-holy-j-storm = Méga Miracle / Tempête justicière

## Mécaniques du menu
tea-p3-mech-temporal-stasis = Stase temporelle
tea-p3-mech-chastening-heat-divine-spear = Chaleur de l'ordalie / Épieu divin
tea-p3-mech-inception = Commencement
tea-p3-mech-chastening-heat-2 = Chaleur de l'ordalie 2
tea-p3-mech-wormhole = Wormhole
tea-p3-mech-ih-enumeration = Chaleur purifiante / Compte
tea-p3-mech-mega-holy-j-storm = Méga Miracle / Tempête justicière

## Choix
tea-choice-p3-stasis-cc = Stase temporelle : Croiseur-chasseur
tea-choice-p3-stasis-sup = Stase temporelle : supports
tea-choice-p3-stasis-dps = Stase temporelle : DPS
tea-choice-p3-inc-alex = Commencement : Alexander
tea-choice-p3-inc-bj = Commencement : Justicier
tea-choice-p3-inc-tethers = Commencement : liens des sphères
tea-choice-p3-inc-spheres = Commencement : sphères des joueurs liés (ordre des rôles ; N = côté Alex)
tea-choice-p3-inc-descend = Commencement : appât de sphère qui descend (chaque côté)
tea-choice-p3-heart-dir = Commencement : sortie du cœur
tea-choice-p3-inc-tank = Commencement : tank du Jugement : éloignement
tea-choice-p3-inc-dps = Commencement : debuffs DPS (les autres : Jugement : peine sévère)
tea-choice-p3-wh-bj = Wormhole : Justicier
tea-choice-p3-chakram-t1 = Wormhole : le chakram 1 vise
tea-choice-p3-chakram-t2 = Wormhole : le chakram 2 vise (un autre joueur)
tea-choice-p3-wh-layout = Wormhole : trous
tea-choice-p3-wh-low = Wormhole : les quatre rôles avec 1 à 4
tea-choice-p3-wh-low-order = Wormhole : numéros 1 à 4 de ces quatre rôles (dans l'ordre des rôles)
tea-choice-p3-wh-high-order = Wormhole : numéros 5 à 8 des quatre autres rôles (dans l'ordre des rôles)
tea-choice-p3-wh-numbers = Wormhole : numéro de chaque rôle
tea-choice-p3-ih-target = Cible de Chaleur purifiante
tea-choice-p3-enum = Compte (2 DPS)
tea-opt-north = Nord
tea-opt-north-west = Nord-ouest
tea-opt-north-east = Nord-est
tea-opt-p3-stasis = Bleu (écartés) { $a } · Vert (proches) { $b } · AA { $c } · Rien { $d }
tea-opt-p3-inc-dps = Lien { $a } · Collective { $b }
tea-opt-p3-descend-1st = 1er dans l'ordre des rôles
tea-opt-p3-descend-2nd = 2e dans l'ordre des rôles
tea-opt-nne = NNE
tea-opt-ene = ENE
tea-opt-ese = ESE
tea-opt-sse = SSE
tea-opt-ssw = SSO
tea-opt-wsw = OSO
tea-opt-wnw = ONO
tea-opt-nnw = NNO
tea-opt-p3-wh-layout-0 = ONO + ESE (9h45 / 3h45)
tea-opt-p3-wh-layout-1 = OSO + ENE (8h15 / 2h15)

## Noms de PNJ (noms officiels du jeu, game.fr.toml ; la fracture n'a pas de nom BNpcName)
tea-npc-alexander-prime = Primo-Alexander
tea-npc-plasmasphere = Sphère de plasma
tea-npc-shanoa = Chat-noir
tea-npc-true-heart = Affection féline
tea-npc-judgment-crystal = Cristal du jugement
tea-npc-wormhole = Fracture dimensionnelle
tea-npc-plasmasphere-zone = Zone de sphère de plasma

## Répliques de boss
# P3:700-701 yell(npcs["alex"], "I am Alexander...the Creator. ...", "Le Créateur mécanique")
tea-p3-yell-creator = Je suis Alexander... Le Créateur mécanique... Que mon jugement vous conduise vers l'utopie !

## Noms de sorts utilisés dans les lignes d'erreur
tea-p3-alpha-sword = Épée alpha
tea-p3-flarethrower = Lance-brasiers
tea-p3-plaint-of-severity = Ordalie de la sévérité
tea-p3-plaint-of-solidarity = Ordalie de la solidarité
tea-p3-super-blassty-charge = Super charge Blassty

## Erreurs et morts
tea-p3-death-house-arrest = { $who } : lien Jugement : rapprochement trop long ({ $dist } y > 5).
tea-p3-death-restraining-order = { $who } : lien Jugement : éloignement trop court ({ $dist } y < 30).
tea-p3-death-aimed = { $who } s'est pris { $spell } visant { $target }.
tea-p3-death-aa-baited = { $who } (Jugement : peine sévère) a baité { $spell }.
tea-p3-death-chastening = { $who } s'est pris Chaleur de l'ordalie sur { $target }.
tea-p3-death-divine-spear = { $who } s'est pris Épieu divin.
tea-p3-death-aetheroplasm = { $who } s'est pris l'Éthéroplasma de { $bait }.
tea-p3-fail-em-burst = WIPE : Déflagration électromagnétique (l'Éthéroplasma de { $who } chevauche un autre, { $dist } y).
tea-p3-fail-crystals-touch = WIPE : les zones de Cristal du jugement se touchent ({ $a } / { $b } : { $dist } y < { $min }).
tea-p3-fail-crystal-off-path = WIPE : le Cristal du jugement de { $who } est hors du chemin du cœur ({ $dist } y de sa ligne > { $max }).
tea-p3-death-judgment-crystal = { $who } s'est pris le Cristal du jugement de { $bearer }.
tea-p3-death-shared-sentence = Jugement : peine collective sur { $holder } : { $count } joueurs (3 requis).
tea-p3-death-aa-in-shared = { $who } (Jugement : peine sévère) était dans la peine collective.
tea-p3-death-sacrament = { $who } s'est pris Sacrement.
tea-p3-death-super-jump = { $who } s'est pris Super saut sur { $target }.
tea-p3-death-chakram = { $who } s'est pris Œil du chakram.
tea-p3-fail-lc-missed = { $spell } a raté { $target } (mauvaise position).
tea-p3-death-apocalyptic-ray = { $who } s'est pris Rayon apocalyptique.
tea-p3-fail-confession-west = WIPE : Confession (fracture ouest non prise au Repentir { $n }).
tea-p3-fail-confession-east = WIPE : Confession (fracture est non prise au Repentir { $n }).
tea-p3-death-wormhole-soak = { $who } (#{ $number }) était dans la fracture au Repentir { $n }.
tea-p3-fail-incinerating-heat = Chaleur purifiante sur { $who } : { $count }/8 joueurs dans le stack.
tea-p3-death-incinerating-heat = { $who } : Chaleur purifiante partagée par seulement { $count } joueurs.
tea-p3-death-enumeration = Compte sur { $holder } : { $count } joueurs (exactement 3 requis).
tea-p3-console-left-arena = { $who } est sorti de l'arène.

## P4 Alexander parfait
tea-p4-name = [P4] Alexander parfait

## Points de départ
tea-p4-start-final-word = Prononcé du jugement
tea-p4-start-optical-sight = Visée optique
tea-p4-start-fate-alpha = Bilan futurologique α
tea-p4-start-ocp-1 = Châtiment exemplaire 1
tea-p4-start-fate-beta = Bilan futurologique β
tea-p4-start-ocp-2 = Châtiment exemplaire 2
tea-p4-start-aj-1 = Sentence divine 1
tea-p4-start-aj-2 = Sentence divine 2
tea-p4-start-temporal-interference = Interférences spatio-temporelles

## Mécaniques du menu
tea-p4-mech-final-word = Prononcé du jugement
tea-p4-mech-optical-sight = Visée optique
tea-p4-mech-fate-alpha = Bilan futurologique α
tea-p4-mech-ocp-1 = Châtiment exemplaire 1
tea-p4-mech-fate-beta = Bilan futurologique β
tea-p4-mech-ocp-2 = Châtiment exemplaire 2
tea-p4-mech-aj-1 = Sentence divine 1
tea-p4-mech-aj-2 = Sentence divine 2
tea-p4-mech-temporal-interference-prison = Interférences spatio-temporelles / Geôle

## Choix
tea-choice-p4-fw-light = Prononcé du jugement : balise lumineuse
tea-choice-p4-fw-dark = Prononcé du jugement : balise sombre
tea-choice-p4-fw-light-followers = Prononcé du jugement : les trois suiveurs lumière (rangs parmi les six non-balises, dans l'ordre des rôles)
tea-choice-p4-fw-ordained = Prononcé du jugement : ordre des Défenses
tea-choice-p4-opt-order = Ordre de Visée optique
tea-choice-p4-opt-t1 = Visée optique : cible du stack 1
tea-choice-p4-opt-t2 = Visée optique : cible du stack 2 (l'autre couleur)
tea-choice-p4-alpha-ss = Fate α : Peine collective
tea-choice-p4-alpha-def = Fate α : Diffamation
tea-choice-p4-alpha-assault = Fate α : les trois avec Jugement : peine sévère (rangs parmi les six autres, dans l'ordre des rôles)
tea-choice-p4-alpha-soak = Fate α : clones qui prennent la Peine collective (film)
tea-choice-p4-alpha-safe = Fate α : clone sûr
tea-choice-p4-alpha-ord1 = Fate α : 1re Défense
tea-choice-p4-alpha-ord2 = Fate α : 2e Défense
tea-choice-p4-beta-lb = Fate β : balise lumineuse
tea-choice-p4-beta-db = Fate β : balise sombre
tea-choice-p4-beta-light-ranks = Fate β : les trois suiveurs lumière (rangs parmi les six non-balises, dans l'ordre des rôles)
tea-choice-p4-beta-light-kinds = Fate β : liens des suiveurs lumière (rangs parmi les trois lumières)
tea-choice-p4-beta-dark-kinds = Fate β : liens des suiveurs ténèbres (rangs parmi les trois ténèbres)
tea-choice-p4-beta-mech = Fate β : après les sauts
tea-choice-p4-beta-jumper = Fate β : clone nord qui saute
tea-choice-p4-beta-donut = Fate β : clone donut
tea-choice-p4-beta-light-arrow = Fate β : flèches des clones (balise lumineuse / paire sombre / sombre rien)
tea-choice-p4-beta-short = Fate β : paire de liens courts des clones après la marche
tea-choice-p4-beta-long = Fate β : paire de liens longs des clones après la marche
tea-choice-p4-beta-tap = Fate β : tap de la balise lumineuse sur la dernière lumière attirée
tea-choice-p4-aj1-order = Sentence divine 1 : ordre des trines
tea-choice-p4-aj2-order = Sentence divine 2 : ordre des trines
tea-opt-p4-still-motion = Immobilité > Mouvement
tea-opt-p4-motion-still = Mouvement > Immobilité
tea-opt-p4-stack-spread = Stack > Spread
tea-opt-p4-spread-stack = Spread > Stack
tea-opt-p4-soak-0 = Personne (clone Collective seul)
tea-opt-p4-soak-1 = 1 clone
tea-opt-p4-soak-2 = 2 clones
tea-opt-p4-soak-3 = 3 clones
tea-opt-p4-motion = Mouvement
tea-opt-p4-stillness = Immobilité
tea-opt-p4-beta-light-kinds = Lumière, sans lien (Peine collective) { $a } · Lumière, lien court { $b } · Lumière, lien long { $c }
tea-opt-p4-beta-dark-kinds = Ténèbres, sans lien { $a } · Ténèbres, lien court { $b } · Ténèbres, lien long { $c }
tea-opt-p4-spread = Spread
tea-opt-p4-stack = Stack
tea-opt-p4-jumper-nne = NNE (NNO : Visée optique)
tea-opt-p4-jumper-nnw = NNO (NNE : Visée optique)
tea-opt-p4-arrow-west = Lumière sur 1 (mur ouest), ténèbres sur 3, ténèbres rien finit sur 2
tea-opt-p4-arrow-east = Lumière sur 2 (mur est), ténèbres sur 4, ténèbres rien finit sur 1
tea-opt-p4-tether-breaks = Casse (les deux clones meurent)
tea-opt-p4-tether-holds = Tient (les deux survivent)
tea-opt-p4-tap-kills = Le tue
tea-opt-p4-tap-misses = Rate (hors de portée)
tea-opt-p4-aj-0 = 1 > 4 > S
tea-opt-p4-aj-1 = 1 > S > 4
tea-opt-p4-aj-2 = 4 > 1 > S
tea-opt-p4-aj-3 = 4 > S > 1
tea-opt-p4-aj-4 = S > 1 > 4
tea-opt-p4-aj-5 = S > 4 > 1

## Noms de PNJ (noms officiels du jeu, game.fr.toml ; la projection n'a pas de nom BNpcName)
tea-npc-perfect-alexander = Alexander parfait
tea-npc-fate-projection = Étude futurologique

## Étiquettes au-dessus des PNJ
tea-p4-clone-label-0 = { $who }
tea-p4-clone-label-1 = { $who } : { $w1 }
tea-p4-clone-label-2 = { $who } : { $w1 } > { $w2 }
tea-p4-clone-label-3 = { $who } : { $w1 } > { $w2 } > { $w3 }
tea-p4-word-move = Bouge
tea-p4-word-stop = Stop
tea-p4-word-defamation = Diffamation
tea-p4-word-nothing = Rien
tea-p4-word-shared = Collective
tea-p4-word-aggravated = Sévère
tea-p4-word-light = Lumière
tea-p4-word-dark = Ténèbres
tea-p4-word-short-tether = lien court
tea-p4-word-long-tether = lien long
tea-p4-word-beacon = Balise
tea-p4-word-no-tether = sans lien
tea-p4-label-pa-stack = Alexander parfait : STACK
tea-p4-label-pa-spread = Alexander parfait : SPREAD
tea-p4-label-pa-donut = Alexander parfait : DONUT ({ $dir })

## Noms de sorts utilisés dans les lignes d'erreur
tea-p4-collective-reprobation = Réprobation collective
tea-p4-individual-reprobation = Réprobation individuelle

## Erreurs et morts
tea-p4-death-ordained = { $who } { $verb } pendant { $what } ({ $order }).
tea-p4-word-stood-still = est resté immobile
tea-p4-word-moved = a bougé
tea-p4-what-final-word = Prononcé du jugement
tea-p4-what-fate-alpha = Bilan futurologique α
tea-p4-ordained-motion = Défense de s'arrêter
tea-p4-ordained-stillness = Défense de bouger
tea-p4-death-marched-out = { $who } a été expulsé de l'arène par la marche forcée.
tea-p4-death-march-light = { $who } a commencé la marche forcée à { $dist } y de la balise lumineuse (>= { $min } requis).
tea-p4-death-march-dark = { $who } a commencé la marche forcée à { $dist } y de la balise sombre (<= { $max } requis).
tea-p4-death-spread = { $who } s'est pris { $spell } de { $src }.
tea-p4-death-stack = { $spell } sur { $src } : { $count } joueurs ({ $needed } requis).
tea-p4-death-obloquy = { $who } s'est pris la diffamation de { $holder } (Ordalie de l'infamie).
tea-p4-death-shared = Jugement : peine collective sur { $holder } : { $count } joueurs ({ $needed } requis).
tea-p4-death-aa-shared = { $who } (Jugement : peine sévère) a pris la peine collective.
tea-p4-death-sacrament = { $who } s'est pris Sacrement (clone { $clone }).
tea-p4-death-ocp = { $who } s'est pris Châtiment exemplaire sur { $target }.
tea-p4-fail-ocp-mt = Châtiment exemplaire { $n } (coup { $k }) non partagé par le MT.
tea-p4-death-op = { $who } s'est pris Châtiment sur { $target }.
tea-p4-death-house-arrest = { $who } : lien Jugement : rapprochement étiré à { $dist } y (<= { $max }).
tea-p4-death-restraining = { $who } : lien Jugement : éloignement de seulement { $dist } y (>= { $min }).
tea-p4-death-jjump = { $who } s'est pris Bond justicier sur { $target }.
tea-p4-death-radiant = { $who } s'est pris Sacrement rayonnant ({ $dist } y du clone, rayon intérieur { $inner }).
tea-p4-death-aj = { $who } s'est pris Sentence divine (vague { $wave }).
tea-p4-fail-ig = { $who } a raté le stack { $n } de Peines interdépendantes.
# Options du pack (décision R9 du 02/12/2026)
tea-option-lc-numbers-aid = Numéros de Limit Cut persistants (aide)
tea-option-lc-numbers-aid-desc = Garde les numéros de Limit Cut du sim au-dessus des têtes pendant toute la mécanique (Limit Cut de P2, Wormhole de P3), même quand les effets de numéro du jeu sont affichés.
tea-option-show-clone-text = Texte au-dessus des clones P4 (aide)
tea-option-show-clone-text-desc = Affiche au-dessus de chaque projection de Fate en P4 ce que demande son clone (les mots au fur et à mesure).

tea-choice-p4-ig1-target = Peines interdépendantes 1 : cible du partage
tea-choice-p4-ig2-target = Peines interdépendantes 2 : cible du partage
tea-p4-fail-ig-no-target = Peines interdépendantes { $n } : aucune cible vivante.
