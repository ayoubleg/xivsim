# TEA pack texts, English base (06-i18n.md). Sentences copied exactly from the Godot sim (journal parity, 06 §4):
# P1 = scenes/tea/p1/tea_p1_seq.gd. Game names (actions, statuses) come from game.<lang>.toml, not from here.

tea-pack-name = The Epic of Alexander (Ultimate)
tea-strat-lpdu = LPDU
tea-strat-naur = NAUR
tea-strat-jp = JP

## P1 Living Liquid
# P1:6 "TEA P1 - Living Liquid"
tea-p1-name = [P1] Living Liquid

## Start points (P1:152-153)
tea-p1-start-pull = Pull
tea-p1-start-tornadoes-1 = Tornadoes 1
tea-p1-start-dolls = Dolls
tea-p1-start-protean-1 = Protean 1
tea-p1-start-tank-tethers = Tank tethers
tea-p1-start-throttle = Throttle
tea-p1-start-protean-2 = Protean 2

## Menu mechanics (P1:142-147)
tea-p1-mech-opening-tornadoes-1 = Opening + Tornadoes 1
tea-p1-mech-dolls-exhaust = Dolls / Exhaust
tea-p1-mech-protean-1 = Protean 1
tea-p1-mech-tank-tethers-drainage = Tank tethers / Drainage
tea-p1-mech-throttle = Throttle
tea-p1-mech-protean-2 = Protean 2

## Choices (P1:131-136)
tea-choice-p1-tornado1 = Tornadoes 1: relative north
tea-choice-p1-hand1 = 1st Hand
tea-choice-p1-embolus1 = Tornado without Embolus (rel.)
tea-choice-p1-hand2 = 2nd Hand
tea-choice-p1-embolus2 = Tornado without Embolus 2 (rel.)
tea-choice-p1-tornado2 = Tornadoes 2: relative north
tea-choice-p1-throttle-a = Throttle: spared player 1
tea-choice-p1-throttle-b = Throttle: spared player 2
# P1:132
tea-opt-p1-hand-parting = Parting (together)
tea-opt-p1-hand-prayer = Prayer (apart)
# P1:133
tea-opt-west = West
tea-opt-south = South
tea-opt-east = East
# P1:129 Global.ROLE_KEYS upper-cased
tea-opt-role-t1 = MT
tea-opt-role-t2 = OT
tea-opt-role-h1 = H1
tea-opt-role-h2 = H2
tea-opt-role-m1 = M1
tea-opt-role-m2 = M2
tea-opt-role-r1 = R1
tea-opt-role-r2 = R2

## NPC names (spawn_npc display names; no BNpcName id in the source)
# P1:166
tea-npc-living-liquid = Living Liquid
# P1:278
tea-npc-liquid-hand = Liquid Hand
# P1:289
tea-npc-liquid-rage = Liquid Rage
# P1:391
tea-npc-jagd-doll = Jagd Doll
# P1:486
tea-npc-embolus = Embolus

## Labels above NPCs
# P1:186, P1:359 "Liquid Hand - %s" % ("PARTING" if hand_parting else "PRAYER")
tea-p1-hand-label-parting = Liquid Hand - PARTING
tea-p1-hand-label-prayer = Liquid Hand - PRAYER
# P1:374
tea-p1-hand-label = Liquid Hand
# P1:711
tea-p1-liquid-label-defeated = Living Liquid (defeated)

## Spell names used in fail lines (hit / check_overlaps, SEQ:867, SEQ:893)
# P1:321
tea-p1-fluid-swing = Fluid Swing
# P1:336
tea-p1-fluid-strike = Fluid Strike
# P1:441, P1:551
tea-p1-protean-wave-cones = Protean Wave cones
# P1:458, P1:573 (spell + " cones")
tea-p1-invisible-protean-wave-cones = invisible Protean Wave cones
# P1:470
tea-p1-exhausts = Exhausts
# P1:557
tea-p1-protean-wave = Protean Wave
# P1:583
tea-p1-invisible-protean-wave = invisible Protean Wave
# P1:611
tea-p1-2nd-invisible-protean-wave = 2nd invisible Protean Wave
tea-p1-2nd-invisible-protean-wave-cones = 2nd invisible Protean Wave cones
# P1:606
tea-p1-sluice-puddles = Sluice puddles

## Fails (fail() lines) and deaths (kill() reasons, printed after "DEATH: ")
# P1:320
tea-p1-fail-fluid-swing = { $who } was hit by Fluid Swing.
# P1:335
tea-p1-fail-fluid-strike = { $who } was hit by Fluid Strike.
# P1:371 "%.1f"
tea-p1-fail-hand-parting = Hand of Parting: bosses { $dist } y apart (must be together).
# P1:373 "%.1f"
tea-p1-fail-hand-prayer = Hand of Prayer: bosses { $dist } y apart (must be pulled apart).
# P1:437
tea-p1-death-tornado-wave = { $who } was hit by a Protean Wave aimed at { $target }.
# P1:456
tea-p1-death-invisible-tornado-wave = { $who } was hit by an invisible Protean Wave aimed at { $target }.
# P1:653
tea-p1-death-drainage = { $who } was hit by Drainage (tankbuster on { $target }).
# P1:695
tea-p1-death-throttle = { $who }: Throttle expired (not cleansed).
# P1:729
tea-p1-fail-embolus = { $who } touched an Embolus (Outburst).
# P1:751
tea-p1-fail-void-zone = { $who } stood in a Liquid Rage void zone.
# P1:768 "Doll of %s fed above 25%% HP (Reducible Complexity)."
tea-p1-fail-doll-fed-early = Doll of { $who } fed above 25% HP (Reducible Complexity).
# hp.toml [[gap]] (user ruling 2026-12-02): more than 5 % HP between the two bosses at a Hand of Pain
tea-p1-wipe-hand-of-pain-gap = WIPE: Hand of Pain with { $gap }% HP between Living Liquid ({ $a }%) and Liquid Hand ({ $b }%), above { $max }%.

## P2 Brute Justice + Cruise Chaser (P2 = scenes/tea/p2/tea_p2_seq.gd)
# P2:6 "TEA P2 - Brute Justice + Cruise Chaser"
tea-p2-name = [P2] Brute Justice + Cruise Chaser

## Start points (P2:208-210)
tea-p2-start-limit-cut = Intermission (Limit Cut)
tea-p2-start-bosses = Bosses (Nisi)
tea-p2-start-chakrams = Chakrams
tea-p2-start-wl-1 = 1st Water/Lightning
tea-p2-start-missiles = Missiles / Enumeration
tea-p2-start-verdict = Verdict
tea-p2-start-wl-3 = 3rd Water/Lightning
tea-p2-start-gavel = Gavel
tea-p2-start-after-gavel = After Gavel
tea-p2-start-before-pass-3 = Before the 3rd pass

## Menu mechanics (P2:197-203)
tea-p2-mech-limit-cut = Intermission (Limit Cut)
tea-p2-mech-nisi-chakrams-wl-1 = Nisi + Chakrams + Water/Lightning 1
tea-p2-mech-missiles-enumeration = Missiles / Enumeration
tea-p2-mech-verdict-wl-2 = Verdict + Water/Lightning 2
tea-p2-mech-pass-3-wl-3-gavel = 3rd pass + Water/Lightning 3 + Gavel
tea-p2-mech-after-gavel = After Gavel (BPOG)

## Choices (P2:177-191)
tea-choice-p2-lc-low = Limit Cut: the four roles with 1 to 4
tea-choice-p2-lc-low-order = Limit Cut: numbers 1 to 4 of those four roles (in role order)
tea-choice-p2-lc-high-order = Limit Cut: numbers 5 to 8 of the four other roles (in role order)
tea-choice-p2-lc-numbers = Limit Cut: number of each role
tea-choice-p2-blaster-axis = Hawk Blaster: 1st axis
tea-choice-p2-nisi-initial = Initial Nisi on
tea-choice-p2-lightning-dps = 1st Lightning (DPS)
tea-choice-p2-water-healer = 1st Water (healer)
tea-choice-p2-chakram-axis = Chakrams axis
tea-choice-p2-chakram-t1 = Chakram 1 aims at
tea-choice-p2-chakram-t2 = Chakram 2 aims at (another player)
tea-choice-p2-ot-cleave = OT vs Spin Crusher (cleave)
tea-choice-p2-ot-shield = OT aim of the Plasma Shield
tea-choice-p2-ice-tank = Ice Missile (tank)
tea-choice-p2-enum = Enumerations (2 DPS)
tea-choice-p2-water2 = 2nd Water (non-tank)
tea-choice-p2-water3 = 3rd Water (non-tank)
tea-choice-p2-water4 = 4th Water (non-tank)
# AXES P2:93
tea-opt-axis-nw-se = NW-SE
tea-opt-axis-n-s = N-S
tea-opt-axis-ne-sw = NE-SW
tea-opt-axis-e-w = E-W
# P2:179
tea-opt-p2-nisi-dps = 4 DPS
tea-opt-p2-nisi-supports = 4 supports
# P2:185
tea-opt-p2-ot-cleave-dodge = Dodges
tea-opt-p2-ot-cleave-fail = Fails (stays in front)
# P2:186
tea-opt-p2-ot-shield-middle = At the middle
tea-opt-p2-ot-shield-10 = 10° off (OK)
tea-opt-p2-ot-shield-35 = 50° off (fail)
# P2:187
tea-opt-p2-ice-mt = MT (BJ)
tea-opt-p2-ice-ot = OT (CC)
# P2:188
tea-opt-p2-enum-m1-m2 = M1+M2
tea-opt-p2-enum-m1-r1 = M1+R1
tea-opt-p2-enum-m1-r2 = M1+R2
tea-opt-p2-enum-m2-r1 = M2+R1
tea-opt-p2-enum-m2-r2 = M2+R2
tea-opt-p2-enum-r1-r2 = R1+R2

## NPC names (spawn_npc display names; no BNpcName id in the source)
# P2:358
tea-npc-brute-justice = Brute Justice
# P2:359
tea-npc-cruise-chaser = Cruise Chaser
# P2:1019
tea-npc-steam-chakram = Steam Chakram
# P2:1006
tea-npc-gelid-gaol = Gelid Gaol
# P2:1415
tea-npc-plasma-shield = Plasma Shield

## Boss lines (yell, text_en / text_fr of the source)
# P2:1336
tea-p2-yell-final-judgment = Initiating new combat protocol... Commence final judgment!

## Nisi letters (LETTERS P2:61)
tea-p2-letter-0 = α
tea-p2-letter-1 = β
tea-p2-letter-2 = γ
tea-p2-letter-3 = δ
# P2:1610 "no Nisi"
tea-p2-no-nisi = no Nisi
# P2:980 kind
tea-p2-kind-water = water
tea-p2-kind-lightning = lightning

## Spell names used in fail lines (hit / check_overlaps, SEQ:867, SEQ:893)
# P2:663
tea-p2-alpha-sword = Alpha Sword
# P2:676
tea-p2-super-blassty-charge = Super Blassty Charge
# P2:1090
tea-p2-hawk-blasters = Hawk Blasters
# P2:969
tea-p2-crashing-wave = Crashing Wave
tea-p2-crashing-thunder = Crashing Thunder

## Fails (fail() lines) and deaths (kill() reasons, printed after "DEATH: ")
# P2:569
tea-p2-death-hawk-blaster = { $who } was hit by Hawk Blaster.
# P2:701
tea-p2-death-lc-aimed = { $who } was hit by { $spell } aimed at { $target }.
# P2:759-760
tea-p2-wipe-2nd-nisi = WIPE: { $who } got a 2nd Final Decree Nisi ({ $given } on top of { $held }).
# P2:827-828
tea-p2-death-nisi-touch = { $a } ({ $la }) and { $b } ({ $lb }) touched with different Nisi.
# P2:975
tea-p2-fail-water-count = { $spell }: { $count } players in the stack (3 to 6 needed).
# P2:977
tea-p2-fail-lightning-count = { $spell }: { $count } players in the stack (exactly 2 needed).
# P2:980
tea-p2-death-stack-vuln = { $who } was hit by { $spell } with the { $kind } vulnerability.
# P2:1063
tea-p2-death-chakram = { $who } was hit by Eye of the Chakram.
# P2:1147
tea-p2-death-spin-crusher = { $who } was hit by Spin Crusher.
# P2:1248
tea-p2-death-earth-missile = { $who } was hit by an Earth Missile.
# P2:1294
tea-p2-death-enumeration = Enumeration on { $holder } had { $count } players (exactly 3 needed).
# P2:1303
tea-p2-death-ice-missile = { $who } was hit by the Ice Missile.
# P2:1307
tea-p2-fail-tornado-not-frozen = The 1st tornado was not frozen by the Ice Missile (no Gelid Gaol for Propeller Wind).
# P2:1324
tea-p2-fail-mine-not-soaked = Hidden Mine { $n } not soaked (Shrapnel).
# P2:1394
tea-p2-death-flarethrower = { $who } was hit by Flarethrower.
# P2:1400
tea-p2-fail-flare-missed = Flarethrower missed the 2nd tornado (it stays and wipes later).
# P2:1414 "%.0f° off, max %.0f°"
tea-p2-fail-plasma-shield = Plasma Shield not facing the middle of the arena ({ $off }° off, max { $max }°): the group can only hit it from the front.
# user ruling 2026-12-02: a shield turned away from the group cannot be damaged, Cruise Chaser enrages
tea-p2-wipe-plasma-shield = WIPE: Plasma Shield not turned toward the group ({ $off }° off, max { $max }°): it cannot be damaged, Cruise Chaser's enrage wipes the party.
# P2:1599
tea-p2-death-propeller = { $who } was hit by Propeller Wind (not behind the Gelid Gaol).
# P2:1609-1610
tea-p2-fail-gavel = Gavel: { $who } holds { $holds }, Judgment { $judgment }.
# P2:1671
tea-p2-death-drp = { $who } was hit by Double Rocket Punch.
# P2:1673
tea-p2-fail-drp-not-shared = Double Rocket Punch not shared by both tanks.
# P2:1700
tea-p2-death-super-jump = { $who } was hit by Super Jump on { $target }.
# P2:1724
tea-p2-fail-apoc-ray = { $who } was hit by Apocalyptic Ray.
# P2:1763
tea-p2-fail-rage-touch = WIPE: { $who } walked into the Liquid Rage tornado.

## P3 Alexander Prime (P3 = scenes/tea/p3/tea_p3_seq.gd, SZ = scenes/tea/p3/tea_p3_slow_zones.gd)
# P3:6 "TEA P3 - Alexander Prime (Temporal Stasis, Inception, Wormhole, J Storm)."
tea-p3-name = [P3] Alexander Prime

## Start points (P3:331-333)
tea-p3-start-temporal-stasis = Temporal Stasis
tea-p3-start-chastening-heat-1 = Chastening Heat 1
tea-p3-start-inception = Inception
tea-p3-start-inception-flarethrowers = Inception: Flarethrowers
tea-p3-start-inception-debuffs = Inception: debuffs
tea-p3-start-chastening-heat-2 = Chastening Heat 2
tea-p3-start-wormhole = Wormhole
tea-p3-start-ih-enumeration = Incinerating Heat / Enumeration
tea-p3-start-mega-holy-j-storm = Mega Holy / J Storm

## Menu mechanics (P3:319-326)
tea-p3-mech-temporal-stasis = Temporal Stasis
tea-p3-mech-chastening-heat-divine-spear = Chastening Heat / Divine Spear
tea-p3-mech-inception = Inception
tea-p3-mech-chastening-heat-2 = Chastening Heat 2
tea-p3-mech-wormhole = Wormhole
tea-p3-mech-ih-enumeration = Incinerating Heat / Enumeration
tea-p3-mech-mega-holy-j-storm = Mega Holy / J Storm

## Choices (P3:296-313)
tea-choice-p3-stasis-cc = Temporal Stasis: Cruise Chaser
tea-choice-p3-stasis-sup = Temporal Stasis: supports
tea-choice-p3-stasis-dps = Temporal Stasis: DPS
tea-choice-p3-inc-alex = Inception: Alexander
tea-choice-p3-inc-bj = Inception: Brute Justice
tea-choice-p3-inc-tethers = Inception: sphere tethers
tea-choice-p3-inc-spheres = Inception: spheres of the tethered (role order; N = Alex side)
tea-choice-p3-inc-descend = Inception: sphere bait moving down (each side)
tea-choice-p3-heart-dir = Inception: heart exit
tea-choice-p3-inc-tank = Inception: Restraining Order tank
tea-choice-p3-inc-dps = Inception: DPS debuffs (others: Aggravated Assault)
tea-choice-p3-wh-bj = Wormhole: Brute Justice
tea-choice-p3-chakram-t1 = Wormhole: chakram 1 aims at
tea-choice-p3-chakram-t2 = Wormhole: chakram 2 aims at (another player)
tea-choice-p3-wh-layout = Wormhole: holes
tea-choice-p3-wh-low = Wormhole: the four roles with 1 to 4
tea-choice-p3-wh-low-order = Wormhole: numbers 1 to 4 of those four roles (in role order)
tea-choice-p3-wh-high-order = Wormhole: numbers 5 to 8 of the four other roles (in role order)
tea-choice-p3-wh-numbers = Wormhole: number of each role
tea-choice-p3-ih-target = Incinerating Heat target
tea-choice-p3-enum = Enumerations (2 DPS)
# P3:299
tea-opt-north = North
# P3:307
tea-opt-north-west = North-west
tea-opt-north-east = North-east
# P3:271 _stasis_labels: $a .. $d = the short role labels (role-short-*) of the permutation, STASIS_KINDS order
tea-opt-p3-stasis = Blue (apart) { $a } · Green (close) { $b } · AA { $c } · None { $d }
# P3:293 _inc_dps_options labels: $a = tether DPS, $b = Shared Sentence DPS (short role labels)
tea-opt-p3-inc-dps = Tether { $a } · Shared { $b }
# P3:303
tea-opt-p3-descend-1st = 1st in role order
tea-opt-p3-descend-2nd = 2nd in role order
# HEART_DIRS P3:132
tea-opt-nne = NNE
tea-opt-ene = ENE
tea-opt-ese = ESE
tea-opt-sse = SSE
tea-opt-ssw = SSW
tea-opt-wsw = WSW
tea-opt-wnw = WNW
tea-opt-nnw = NNW
# P3:310
tea-opt-p3-wh-layout-0 = WNW + ESE (9:45 / 3:45)
tea-opt-p3-wh-layout-1 = WSW + ENE (8:15 / 2:15)

## NPC names (spawn_npc display names; no BNpcName id in the source)
# P3:536
tea-npc-alexander-prime = Alexander Prime
# P3:966
tea-npc-plasmasphere = Plasmasphere
# P3:1065
tea-npc-shanoa = Shanoa
# P3:1114
tea-npc-true-heart = True Heart
# P3:1100
tea-npc-judgment-crystal = Judgment Crystal
# P3:1522
tea-npc-wormhole = Wormhole
# SZ:36
tea-npc-plasmasphere-zone = Plasmasphere zone

## Boss lines (yell, text_en of the source)
# P3:700
tea-p3-yell-creator = I am Alexander...the Creator. You...who would prove yourself worthy of your utopia...will be judged.

## Spell names used in fail lines (hit, SEQ:867)
# P3:835, P3:1378, P3:1635
tea-p3-alpha-sword = Alpha Sword
# P3:841, P3:1189
tea-p3-flarethrower = Flarethrower
# P3:825, P3:1309
tea-p3-plaint-of-severity = Plaint of Severity
# P3:1306
tea-p3-plaint-of-solidarity = Plaint of Solidarity
# P3:1648
tea-p3-super-blassty-charge = Super Blassty Charge

## Fails (fail() lines) and deaths (kill() reasons, printed after "DEATH: ")
# P3:813 "%.1f"
tea-p3-death-house-arrest = { $who }: House Arrest tether too long ({ $dist } y > 5).
# P3:820, P3:1291 "%.1f"
tea-p3-death-restraining-order = { $who }: Restraining Order tether too short ({ $dist } y < 30).
# P3:854, P3:1377, P3:1660
tea-p3-death-aimed = { $who } was hit by { $spell } aimed at { $target }.
# P3:856
tea-p3-death-aa-baited = { $who } (Aggravated Assault) baited { $spell }.
# P3:902
tea-p3-death-chastening = { $who } was hit by Chastening Heat on { $target }.
# P3:918
tea-p3-death-divine-spear = { $who } was hit by Divine Spear.
# P3:1023
tea-p3-death-aetheroplasm = { $who } was hit by { $bait }'s Aetheroplasm.
# P3:1031 "%.1f"
tea-p3-fail-em-burst = WIPE: Electromagnetic Burst (Aetheroplasm on { $who } overlaps another one, { $dist } y).
# P3:1076 "%.1f" ($a, $b = short role labels)
tea-p3-fail-crystals-touch = WIPE: Judgment Crystal zones touch ({ $a } / { $b }: { $dist } y < { $min }).
# P3:1083 "%.1f" ($who = short role label)
tea-p3-fail-crystal-off-path = WIPE: { $who }'s Judgment Crystal is off the heart's path ({ $dist } y from its line > { $max }).
# P3:1098
tea-p3-death-judgment-crystal = { $who } was hit by { $bearer }'s Judgment Crystal.
# P3:1302 "%d"
tea-p3-death-shared-sentence = Shared Sentence on { $holder } had { $count } players (3 needed).
# P3:1305
tea-p3-death-aa-in-shared = { $who } (Aggravated Assault) stood in the Shared Sentence.
# P3:1322, P3:1706
tea-p3-death-sacrament = { $who } was hit by Sacrament.
# P3:1405
tea-p3-death-super-jump = { $who } was hit by Super Jump on { $target }.
# P3:1558
tea-p3-death-chakram = { $who } was hit by Eye of the Chakram.
# P3:1662
tea-p3-fail-lc-missed = { $spell } missed { $target } (wrong position).
# P3:1764
tea-p3-death-apocalyptic-ray = { $who } was hit by Apocalyptic Ray.
# P3:1777 "west" / "east", "%d"
tea-p3-fail-confession-west = WIPE: Confession (wormhole west not soaked at Repentance { $n }).
tea-p3-fail-confession-east = WIPE: Confession (wormhole east not soaked at Repentance { $n }).
# P3:1781 "%s (#%d) stood in the wormhole at Repentance %d."
tea-p3-death-wormhole-soak = { $who } (#{ $number }) stood in the wormhole at Repentance { $n }.
# P3:1921 "%d/8"
tea-p3-fail-incinerating-heat = Incinerating Heat on { $who }: { $count }/8 players in the stack.
# P3:1923
tea-p3-death-incinerating-heat = { $who }: Incinerating Heat shared by only { $count } players.
# P3:1953
tea-p3-death-enumeration = Enumeration on { $holder } had { $count } players (exactly 3 needed).
# P3:688 console line only ("FAIL DEATH: %s left the arena."), never in the fail list
tea-p3-console-left-arena = { $who } left the arena.

## P4 Perfect Alexander (P4 = scenes/tea/p4/tea_p4_seq.gd)
# P4:6 "TEA P4 - Perfect Alexander."
tea-p4-name = [P4] Perfect Alexander

## Start points (P4:347-350)
tea-p4-start-final-word = Final Word
tea-p4-start-optical-sight = Optical Sight
tea-p4-start-fate-alpha = Fate Calibration α
tea-p4-start-ocp-1 = Ordained Capital Punishment 1
tea-p4-start-fate-beta = Fate Calibration β
tea-p4-start-ocp-2 = Ordained Capital Punishment 2
tea-p4-start-aj-1 = Almighty Judgment 1
tea-p4-start-aj-2 = Almighty Judgment 2
tea-p4-start-temporal-interference = Temporal Interference

## Menu mechanics (P4:332-342)
tea-p4-mech-final-word = Final Word
tea-p4-mech-optical-sight = Optical Sight
tea-p4-mech-fate-alpha = Fate Calibration α
tea-p4-mech-ocp-1 = Ordained Capital Punishment 1
tea-p4-mech-fate-beta = Fate Calibration β
tea-p4-mech-ocp-2 = Ordained Capital Punishment 2
tea-p4-mech-aj-1 = Almighty Judgment 1
tea-p4-mech-aj-2 = Almighty Judgment 2
tea-p4-mech-temporal-interference-prison = Temporal Interference / Prison

## Choices (P4:298-326)
tea-choice-p4-fw-light = Final Word: light beacon
tea-choice-p4-fw-dark = Final Word: dark beacon
tea-choice-p4-fw-light-followers = Final Word: the three light followers (ranks among the six non-beacons, in role order)
tea-choice-p4-fw-ordained = Final Word: Ordained order
tea-choice-p4-opt-order = Optical Sight order
tea-choice-p4-opt-t1 = Optical Sight: stack target 1
tea-choice-p4-opt-t2 = Optical Sight: stack target 2 (other colour)
tea-choice-p4-alpha-ss = Fate α: Shared Sentence
tea-choice-p4-alpha-def = Fate α: Defamation
tea-choice-p4-alpha-assault = Fate α: the three with Aggravated Assault (ranks among the six others, in role order)
tea-choice-p4-alpha-soak = Fate α: clones soaking the Shared Sentence (film)
tea-choice-p4-alpha-safe = Fate α: safe clone
tea-choice-p4-alpha-ord1 = Fate α: 1st Ordained
tea-choice-p4-alpha-ord2 = Fate α: 2nd Ordained
tea-choice-p4-beta-lb = Fate β: light beacon
tea-choice-p4-beta-db = Fate β: dark beacon
tea-choice-p4-beta-light-ranks = Fate β: the three light followers (ranks among the six non-beacons, in role order)
tea-choice-p4-beta-light-kinds = Fate β: tethers of the light followers (ranks among the three lights)
tea-choice-p4-beta-dark-kinds = Fate β: tethers of the dark followers (ranks among the three darks)
tea-choice-p4-beta-mech = Fate β: after the jumps
tea-choice-p4-beta-jumper = Fate β: north clone that jumps
tea-choice-p4-beta-donut = Fate β: donut clone
tea-choice-p4-beta-light-arrow = Fate β: clones' arrows (light beacon / dark pair / dark nothing)
tea-choice-p4-beta-short = Fate β: clones' short tether pair after the march
tea-choice-p4-beta-long = Fate β: clones' long tether pair after the march
tea-choice-p4-beta-tap = Fate β: light beacon's tap on the last light attracted
tea-choice-p4-aj1-order = Almighty Judgment 1: trine order
tea-choice-p4-aj2-order = Almighty Judgment 2: trine order
# P4:301
tea-opt-p4-still-motion = Stillness > Motion
tea-opt-p4-motion-still = Motion > Stillness
# P4:302
tea-opt-p4-stack-spread = Stack > Spread
tea-opt-p4-spread-stack = Spread > Stack
# P4:308-309
tea-opt-p4-soak-0 = Nobody (Shared clone alone)
tea-opt-p4-soak-1 = 1 clone
tea-opt-p4-soak-2 = 2 clones
tea-opt-p4-soak-3 = 3 clones
# P4:311-312
tea-opt-p4-motion = Motion
tea-opt-p4-stillness = Stillness
# P4:538-539: $a, $b, $c = the rank (among the lights / the darks, role order) of the role holding the projection 3, 5, 7 / 2, 4, 6
tea-opt-p4-beta-light-kinds = Light, no tether (Shared Sentence) { $a } · Light short tether { $b } · Light long tether { $c }
tea-opt-p4-beta-dark-kinds = Dark, no tether { $a } · Dark short tether { $b } · Dark long tether { $c }
# P4:317
tea-opt-p4-spread = Spread
tea-opt-p4-stack = Stack
# P4:318
tea-opt-p4-jumper-nne = NNE (NNW: Optical Sight)
tea-opt-p4-jumper-nnw = NNW (NNE: Optical Sight)
# P4:320-321
tea-opt-p4-arrow-west = Light on 1 (west wall), darks on 3, dark nothing ends on 2
tea-opt-p4-arrow-east = Light on 2 (east wall), darks on 4, dark nothing ends on 1
# P4:322-323
tea-opt-p4-tether-breaks = Breaks (both clones die)
tea-opt-p4-tether-holds = Holds (both live)
# P4:324
tea-opt-p4-tap-kills = Kills it
tea-opt-p4-tap-misses = Misses (out of reach)
# P4:296 AJ_ORDERS (P4:247) joined " > "
tea-opt-p4-aj-0 = 1 > 4 > S
tea-opt-p4-aj-1 = 1 > S > 4
tea-opt-p4-aj-2 = 4 > 1 > S
tea-opt-p4-aj-3 = 4 > S > 1
tea-opt-p4-aj-4 = S > 1 > 4
tea-opt-p4-aj-5 = S > 4 > 1

## NPC names (spawn_npc display names; no BNpcName id in the source)
# P4:502, P4:1053
tea-npc-perfect-alexander = Perfect Alexander
# P4:1040
tea-npc-fate-projection = Fate Projection

## Labels above NPCs
# P4:1346 "%s: %s" (role name, the revealed words joined " > "); only shown with the spectator setting show_clone_text
tea-p4-clone-label-0 = { $who }
tea-p4-clone-label-1 = { $who }: { $w1 }
tea-p4-clone-label-2 = { $who }: { $w1 } > { $w2 }
tea-p4-clone-label-3 = { $who }: { $w1 } > { $w2 } > { $w3 }
# P4:1372, P4:1405, P4:1417, P4:1422, P4:1446, P4:1746, P4:1755-1756, P4:1784, P4:1945, P4:1949
tea-p4-word-move = Move
tea-p4-word-stop = Stop
tea-p4-word-defamation = Defamation
tea-p4-word-nothing = Nothing
tea-p4-word-shared = Shared
tea-p4-word-aggravated = Aggravated
tea-p4-word-light = Light
tea-p4-word-dark = Dark
tea-p4-word-short-tether = short tether
tea-p4-word-long-tether = long tether
tea-p4-word-beacon = Beacon
tea-p4-word-no-tether = no tether
# P4:1930
tea-p4-label-pa-stack = Perfect Alexander: STACK
tea-p4-label-pa-spread = Perfect Alexander: SPREAD
# P4:1974 ($dir = East / West / South)
tea-p4-label-pa-donut = Perfect Alexander: DONUT ({ $dir })

## Spell names used in fail lines
# P4:954, P4:2122
tea-p4-collective-reprobation = Collective Reprobation
# P4:956, P4:2124
tea-p4-individual-reprobation = Individual Reprobation

## Fails (fail() lines) and deaths (kill() reasons, printed after "DEATH: ")
# P4:755 "%s %s during %s (%s)."
tea-p4-death-ordained = { $who } { $verb } during { $what } ({ $order }).
tea-p4-word-stood-still = stood still
tea-p4-word-moved = moved
tea-p4-what-final-word = Final Word
tea-p4-what-fate-alpha = Fate Calibration α
tea-p4-ordained-motion = Ordained Motion
tea-p4-ordained-stillness = Ordained Stillness
# P4:793
tea-p4-death-marched-out = { $who } was marched out of the arena.
# P4:813 "%.1f", "%.0f"
tea-p4-death-march-light = { $who } started the forced march { $dist } y from the light beacon (>= { $min } needed).
# P4:819 "%.1f", "%.0f"
tea-p4-death-march-dark = { $who } started the forced march { $dist } y from the dark beacon (<= { $max } needed).
# P4:967
tea-p4-death-spread = { $who } was hit by { $src }'s { $spell }.
# P4:980 "%d"
tea-p4-death-stack = { $spell } on { $src } had { $count } players ({ $needed } needed).
# P4:1618
tea-p4-death-obloquy = { $who } was hit by { $holder }'s defamation (Plaint of Obloquy).
# P4:1633 "%d"
tea-p4-death-shared = Shared Sentence on { $holder } had { $count } players ({ $needed } needed).
# P4:1636
tea-p4-death-aa-shared = { $who } (Aggravated Assault) took the Shared Sentence.
# P4:1649 "%d"
tea-p4-death-sacrament = { $who } was hit by Sacrament (clone { $clone }).
# P4:1692
tea-p4-death-ocp = { $who } was hit by Ordained Capital Punishment on { $target }.
# P4:1694 "%d"
tea-p4-fail-ocp-mt = Ordained Capital Punishment { $n } (hit { $k }) not shared by the MT.
# P4:1710
tea-p4-death-op = { $who } was hit by Ordained Punishment on { $target }.
# P4:2054 "%.1f", "%.0f"
tea-p4-death-house-arrest = { $who }: House Arrest tether stretched to { $dist } y (<= { $max }).
# P4:2058 "%.1f", "%.0f"
tea-p4-death-restraining = { $who }: Restraining Order tether only { $dist } y (>= { $min }).
# P4:2080
tea-p4-death-jjump = { $who } was hit by J Jump on { $target }.
# P4:2149 "%.1f", "%.0f"
tea-p4-death-radiant = { $who } was hit by Radiant Sacrament ({ $dist } y from the clone, inner radius { $inner }).
# P4:2260 "%d"
tea-p4-death-aj = { $who } was hit by Almighty Judgment (wave { $wave }).
# P4:2275 "%d"
tea-p4-fail-ig = { $who } missed the Irresistible Grace stack { $n }.
# Pack options (user ruling 2026-12-02 R9; Godot control_menu.gd:170-171)
tea-option-lc-numbers-aid = Persistent Limit Cut numbers (training aid)
tea-option-lc-numbers-aid-desc = Keeps the sim's own Limit Cut numbers above the heads for the whole mechanic (P2 Limit Cut, P3 Wormhole), even when the game's number effects are shown.
tea-option-show-clone-text = Text above P4 clones (training aid)
tea-option-show-clone-text-desc = Shows above each Fate projection of P4 what its clone asks (the words as they are revealed).

tea-choice-p4-ig1-target = Irresistible Grace 1: stack target
tea-choice-p4-ig2-target = Irresistible Grace 2: stack target
tea-p4-fail-ig-no-target = Irresistible Grace { $n } had no living target.
