# TEA-Pack-Texte, Deutsch (06-i18n.md). Übersetzt aus en.ftl. Spielnamen (Aktionen, Statuse, NPCs) aus game.de.toml.
# Mechanik-Vokabular: Sammeln (Stack), Verteilen (Spread), Tankbuster, Tether, Wipe.

tea-pack-name = The Epic of Alexander (Ultimate)
tea-strat-lpdu = LPDU
tea-strat-naur = NAUR
tea-strat-jp = JP

## P1 Belebt Wasser (Living Liquid)
# P1:6
tea-p1-name = [P1] Belebt Wasser

## Startpunkte (P1:152-153)
tea-p1-start-pull = Pull
tea-p1-start-tornadoes-1 = Wirbelwinde 1
tea-p1-start-dolls = Jagdpuppen
tea-p1-start-protean-1 = Proteische 1
tea-p1-start-tank-tethers = Tank-Tethers
tea-p1-start-throttle = Erstickung
tea-p1-start-protean-2 = Proteische 2

## Menü-Mechaniken (P1:142-147)
tea-p1-mech-opening-tornadoes-1 = Eröffnung + Wirbelwinde 1
tea-p1-mech-dolls-exhaust = Jagdpuppen / Abgase
tea-p1-mech-protean-1 = Proteische 1
tea-p1-mech-tank-tethers-drainage = Tank-Tethers / Entwässerung
tea-p1-mech-throttle = Erstickung
tea-p1-mech-protean-2 = Proteische 2

## Auswahl (P1:131-136)
tea-choice-p1-tornado1 = Wirbelwinde 1: relativer Norden
tea-choice-p1-hand1 = 1. Hand
tea-choice-p1-embolus1 = Wirbelwind ohne Pfropfen (rel.)
tea-choice-p1-hand2 = 2. Hand
tea-choice-p1-embolus2 = Wirbelwind ohne Pfropfen 2 (rel.)
tea-choice-p1-tornado2 = Wirbelwinde 2: relativer Norden
tea-choice-p1-throttle-a = Erstickung: verschonter Spieler 1
tea-choice-p1-throttle-b = Erstickung: verschonter Spieler 2
# P1:132
tea-opt-p1-hand-parting = Scheidend (zusammen)
tea-opt-p1-hand-prayer = Betend (getrennt)
# P1:133
tea-opt-west = Westen
tea-opt-south = Süden
tea-opt-east = Osten
# P1:129 Rollenkürzel bleiben
tea-opt-role-t1 = MT
tea-opt-role-t2 = OT
tea-opt-role-h1 = H1
tea-opt-role-h2 = H2
tea-opt-role-m1 = M1
tea-opt-role-m2 = M2
tea-opt-role-r1 = R1
tea-opt-role-r2 = R2

## NPC-Namen (Anzeigenamen; keine BNpcName-ID in der Quelle)
# P1:166
tea-npc-living-liquid = Belebt Wasser
# P1:278
tea-npc-liquid-hand = Belebt Hand
# P1:289
tea-npc-liquid-rage = Levitiert Rage
# P1:391
tea-npc-jagd-doll = Jagdpuppe
# P1:486
tea-npc-embolus = Pfropfen

## Beschriftungen über NPCs
# P1:186, P1:359
tea-p1-hand-label-parting = Belebt Hand - SCHEIDEND
tea-p1-hand-label-prayer = Belebt Hand - BETEND
# P1:374
tea-p1-hand-label = Belebt Hand
# P1:711
tea-p1-liquid-label-defeated = Belebt Wasser (besiegt)

## Zaubernamen in Fehlerzeilen (hit / check_overlaps, SEQ:867, SEQ:893)
# P1:321
tea-p1-fluid-swing = Flüssiger Schwung
# P1:336
tea-p1-fluid-strike = Flüssiger Schlag
# P1:441, P1:551
tea-p1-protean-wave-cones = Kegel der Proteischen Welle
# P1:458, P1:573
tea-p1-invisible-protean-wave-cones = unsichtbare Kegel der Proteischen Welle
# P1:470
tea-p1-exhausts = Abgase
# P1:557
tea-p1-protean-wave = Proteische Welle
# P1:583
tea-p1-invisible-protean-wave = unsichtbare Proteische Welle
# P1:611
tea-p1-2nd-invisible-protean-wave = 2. unsichtbare Proteische Welle
tea-p1-2nd-invisible-protean-wave-cones = 2. unsichtbare Kegel der Proteischen Welle
# P1:606
tea-p1-sluice-puddles = Schleusenpfützen

## Fehler und Tode (kill()-Gründe, nach "TOD: " ausgegeben)
# P1:320
tea-p1-fail-fluid-swing = { $who } wurde von Flüssiger Schwung getroffen.
# P1:335
tea-p1-fail-fluid-strike = { $who } wurde von Flüssiger Schlag getroffen.
# P1:371
tea-p1-fail-hand-parting = Scheidende Hand: Bosse { $dist } y auseinander (müssen zusammen sein).
# P1:373
tea-p1-fail-hand-prayer = Betende Hand: Bosse { $dist } y auseinander (müssen getrennt werden).
# P1:437
tea-p1-death-tornado-wave = { $who } wurde von einer Proteischen Welle getroffen, die auf { $target } zielte.
# P1:456
tea-p1-death-invisible-tornado-wave = { $who } wurde von einer unsichtbaren Proteischen Welle getroffen, die auf { $target } zielte.
# P1:653
tea-p1-death-drainage = { $who } wurde von Entwässerung getroffen (Tankbuster auf { $target }).
# P1:695
tea-p1-death-throttle = { $who }: Erstickung abgelaufen (nicht gereinigt).
# P1:729
tea-p1-fail-embolus = { $who } hat einen Pfropfen berührt (Ausbruch).
# P1:751
tea-p1-fail-void-zone = { $who } stand in einer Leerzone von Levitiert Rage.
# P1:768
tea-p1-fail-doll-fed-early = Puppe von { $who } über 25 % HP gefüttert (Reduzierbare Komplexität).
# hp.toml [[gap]] (Entscheidung des Nutzers, 2026-12-02)
tea-p1-wipe-hand-of-pain-gap = WIPE: Qualhand mit { $gap } % HP-Abstand zwischen Belebt Wasser ({ $a } %) und Belebt Hand ({ $b } %), über { $max } %.

## P2 Brutalus + Chaser-Mecha (P2 = scenes/tea/p2/tea_p2_seq.gd)
# P2:6
tea-p2-name = [P2] Brutalus + Chaser-Mecha

## Startpunkte (P2:208-210)
tea-p2-start-limit-cut = Zwischenphase (Grenzwertüberschreitung)
tea-p2-start-bosses = Bosse (Nisi)
tea-p2-start-chakrams = Chakrams
tea-p2-start-wl-1 = 1. Wasser/Blitz
tea-p2-start-missiles = Raketen / Enumeration
tea-p2-start-verdict = Prozesseröffnung
tea-p2-start-wl-3 = 3. Wasser/Blitz
tea-p2-start-gavel = Prozessende
tea-p2-start-after-gavel = Nach dem Prozessende
tea-p2-start-before-pass-3 = Vor dem 3. Durchgang

## Menü-Mechaniken (P2:197-203)
tea-p2-mech-limit-cut = Zwischenphase (Grenzwertüberschreitung)
tea-p2-mech-nisi-chakrams-wl-1 = Nisi + Chakrams + Wasser/Blitz 1
tea-p2-mech-missiles-enumeration = Raketen / Enumeration
tea-p2-mech-verdict-wl-2 = Prozesseröffnung + Wasser/Blitz 2
tea-p2-mech-pass-3-wl-3-gavel = 3. Durchgang + Wasser/Blitz 3 + Prozessende
tea-p2-mech-after-gavel = Nach dem Prozessende (BPOG)

## Auswahl (P2:177-191)
tea-choice-p2-lc-low = Grenzwertüberschreitung: die vier Rollen mit 1 bis 4
tea-choice-p2-lc-low-order = Grenzwertüberschreitung: Nummern 1 bis 4 dieser vier Rollen (in Rollenreihenfolge)
tea-choice-p2-lc-high-order = Grenzwertüberschreitung: Nummern 5 bis 8 der vier anderen Rollen (in Rollenreihenfolge)
tea-choice-p2-lc-numbers = Grenzwertüberschreitung: Nummer jeder Rolle
tea-choice-p2-blaster-axis = Jagdfalke: 1. Achse
tea-choice-p2-nisi-initial = Anfängliches Nisi auf
tea-choice-p2-lightning-dps = 1. Blitz (DPS)
tea-choice-p2-water-healer = 1. Wasser (Heiler)
tea-choice-p2-chakram-axis = Chakram-Achse
tea-choice-p2-chakram-t1 = Chakram 1 zielt auf
tea-choice-p2-chakram-t2 = Chakram 2 zielt auf (anderer Spieler)
tea-choice-p2-ot-cleave = OT gegen Rotorbrecher (Cleave)
tea-choice-p2-ot-shield = OT-Ausrichtung des Plasmaschilds
tea-choice-p2-ice-tank = Ice Missile (Tank)
tea-choice-p2-enum = Enumerationen (2 DPS)
tea-choice-p2-water2 = 2. Wasser (kein Tank)
tea-choice-p2-water3 = 3. Wasser (kein Tank)
tea-choice-p2-water4 = 4. Wasser (kein Tank)
# Achsen P2:93
tea-opt-axis-nw-se = NW-SO
tea-opt-axis-n-s = N-S
tea-opt-axis-ne-sw = NO-SW
tea-opt-axis-e-w = O-W
# P2:179
tea-opt-p2-nisi-dps = 4 DPS
tea-opt-p2-nisi-supports = 4 Unterstützer
# P2:185
tea-opt-p2-ot-cleave-dodge = Weicht aus
tea-opt-p2-ot-cleave-fail = Fehler (bleibt vorne)
# P2:186
tea-opt-p2-ot-shield-middle = In der Mitte
tea-opt-p2-ot-shield-10 = 10° daneben (OK)
tea-opt-p2-ot-shield-35 = 50° daneben (Fehler)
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

## NPC-Namen (Anzeigenamen; keine BNpcName-ID in der Quelle)
# P2:358
tea-npc-brute-justice = Brutalus
# P2:359
tea-npc-cruise-chaser = Chaser-Mecha
# P2:1019
tea-npc-steam-chakram = Dampf-Chakram
# P2:1006
tea-npc-gelid-gaol = Froren Fängnis
# P2:1415
tea-npc-plasma-shield = Plasmaschild

## Boss-Zeilen (yell, text_en der Quelle)
# P2:1336
tea-p2-yell-final-judgment = Prozess wird eröffnet ...

## Nisi-Buchstaben (LETTERS P2:61)
tea-p2-letter-0 = α
tea-p2-letter-1 = β
tea-p2-letter-2 = γ
tea-p2-letter-3 = δ
# P2:1610
tea-p2-no-nisi = kein Nisi
# P2:980
tea-p2-kind-water = Wasser
tea-p2-kind-lightning = Blitz

## Zaubernamen in Fehlerzeilen (hit / check_overlaps, SEQ:867, SEQ:893)
# P2:663
tea-p2-alpha-sword = Alpha-Schwert
# P2:676
tea-p2-super-blassty-charge = Super-Blassty-Ladung
# P2:1090
tea-p2-hawk-blasters = Jagdfalken
# P2:969
tea-p2-crashing-wave = Brechende Welle
tea-p2-crashing-thunder = Brechende Wolke

## Fehler und Tode
# P2:569
tea-p2-death-hawk-blaster = { $who } wurde von Jagdfalke getroffen.
# P2:701
tea-p2-death-lc-aimed = { $who } wurde von { $spell } getroffen, das auf { $target } zielte.
# P2:759-760
tea-p2-wipe-2nd-nisi = WIPE: { $who } hat ein 2. Finales Nisi erhalten ({ $given } zusätzlich zu { $held }).
# P2:827-828
tea-p2-death-nisi-touch = { $a } ({ $la }) und { $b } ({ $lb }) haben sich mit verschiedenen Nisi berührt.
# P2:975
tea-p2-fail-water-count = { $spell }: { $count } Spieler im Sammeln (3 bis 6 benötigt).
# P2:977
tea-p2-fail-lightning-count = { $spell }: { $count } Spieler im Sammeln (genau 2 benötigt).
# P2:980
tea-p2-death-stack-vuln = { $who } wurde von { $spell } mit { $kind }-Verwundbarkeit getroffen.
# P2:1063
tea-p2-death-chakram = { $who } wurde von Auge des Chakrams getroffen.
# P2:1147
tea-p2-death-spin-crusher = { $who } wurde von Rotorbrecher getroffen.
# P2:1248
tea-p2-death-earth-missile = { $who } wurde von Erd-Geschoss getroffen.
# P2:1294
tea-p2-death-enumeration = Enumeration auf { $holder } hatte { $count } Spieler (genau 3 benötigt).
# P2:1303
tea-p2-death-ice-missile = { $who } wurde von der Ice Missile getroffen.
# P2:1307
tea-p2-fail-tornado-not-frozen = Der 1. Wirbelwind wurde nicht von der Ice Missile eingefroren (kein Froren Fängnis für Luftschraube).
# P2:1324
tea-p2-fail-mine-not-soaked = Minenfalle { $n } nicht aufgenommen (Schrapnellfalle).
# P2:1394
tea-p2-death-flarethrower = { $who } wurde von Großflammenwerfer getroffen.
# P2:1400
tea-p2-fail-flare-missed = Großflammenwerfer hat den 2. Wirbelwind verfehlt (er bleibt und führt später zum Wipe).
# P2:1414
tea-p2-fail-plasma-shield = Plasmaschild nicht zur Mitte der Arena gerichtet ({ $off }° daneben, max. { $max }°): die Gruppe kann ihn nur von vorne treffen.
# Entscheidung des Nutzers, 2026-12-02
tea-p2-wipe-plasma-shield = WIPE: Plasmaschild nicht zur Gruppe gedreht ({ $off }° daneben, max. { $max }°): er kann nicht beschädigt werden, der Enrage des Chaser-Mecha wipet die Gruppe.
# P2:1599
tea-p2-death-propeller = { $who } wurde von Luftschraube getroffen (nicht hinter dem Froren Fängnis).
# P2:1609-1610
tea-p2-fail-gavel = Prozessende: { $who } hält { $holds }, Urteil { $judgment }.
# P2:1671
tea-p2-death-drp = { $who } wurde von Doppelraketenschlag getroffen.
# P2:1673
tea-p2-fail-drp-not-shared = Doppelraketenschlag nicht von beiden Tanks geteilt.
# P2:1700
tea-p2-death-super-jump = { $who } wurde von Supersprung auf { $target } getroffen.
# P2:1724
tea-p2-fail-apoc-ray = { $who } wurde von Apokalyptischer Strahl getroffen.
# P2:1763
tea-p2-fail-rage-touch = WIPE: { $who } ist in den Wirbelwind von Levitiert Rage gelaufen.

## P3 Prim-Alexander (P3 = scenes/tea/p3/tea_p3_seq.gd, SZ = scenes/tea/p3/tea_p3_slow_zones.gd)
# P3:6
tea-p3-name = [P3] Prim-Alexander

## Startpunkte (P3:331-333)
tea-p3-start-temporal-stasis = Zeitstillstand
tea-p3-start-chastening-heat-1 = Brennende Verdammung 1
tea-p3-start-inception = Raumzeit-Eingriff
tea-p3-start-inception-flarethrowers = Raumzeit-Eingriff: Flammenwerfer
tea-p3-start-inception-debuffs = Raumzeit-Eingriff: Debuffs
tea-p3-start-chastening-heat-2 = Brennende Verdammung 2
tea-p3-start-wormhole = Dimensionsspaltung
tea-p3-start-ih-enumeration = Sengende Hitze / Enumeration
tea-p3-start-mega-holy-j-storm = Super-Sanctus / Gerechter Sturm

## Menü-Mechaniken (P3:319-326)
tea-p3-mech-temporal-stasis = Zeitstillstand
tea-p3-mech-chastening-heat-divine-spear = Brennende Verdammung / Heiliger Speer
tea-p3-mech-inception = Raumzeit-Eingriff
tea-p3-mech-chastening-heat-2 = Brennende Verdammung 2
tea-p3-mech-wormhole = Dimensionsspaltungsformation
tea-p3-mech-ih-enumeration = Sengende Hitze / Enumeration
tea-p3-mech-mega-holy-j-storm = Super-Sanctus / Gerechter Sturm

## Auswahl (P3:296-313)
tea-choice-p3-stasis-cc = Zeitstillstand: Chaser-Mecha
tea-choice-p3-stasis-sup = Zeitstillstand: Unterstützer
tea-choice-p3-stasis-dps = Zeitstillstand: DPS
tea-choice-p3-inc-alex = Raumzeit-Eingriff: Alexander
tea-choice-p3-inc-bj = Raumzeit-Eingriff: Brutalus
tea-choice-p3-inc-tethers = Raumzeit-Eingriff: Sphären-Tethers
tea-choice-p3-inc-spheres = Raumzeit-Eingriff: Sphären der Verbundenen (Rollenreihenfolge; N = Alexander-Seite)
tea-choice-p3-inc-descend = Raumzeit-Eingriff: Sphärenköder nach unten (jede Seite)
tea-choice-p3-heart-dir = Raumzeit-Eingriff: Ausgang des Herzens
tea-choice-p3-inc-tank = Raumzeit-Eingriff: Tank für Näherungsverbot
tea-choice-p3-inc-dps = Raumzeit-Eingriff: DPS-Debuffs (andere: Erschwerte Strafe)
tea-choice-p3-wh-bj = Dimensionsspaltung: Brutalus
tea-choice-p3-chakram-t1 = Dimensionsspaltung: Chakram 1 zielt auf
tea-choice-p3-chakram-t2 = Dimensionsspaltung: Chakram 2 zielt auf (anderer Spieler)
tea-choice-p3-wh-layout = Dimensionsspaltung: Löcher
tea-choice-p3-wh-low = Dimensionsspaltung: die vier Rollen mit 1 bis 4
tea-choice-p3-wh-low-order = Dimensionsspaltung: Nummern 1 bis 4 dieser vier Rollen (in Rollenreihenfolge)
tea-choice-p3-wh-high-order = Dimensionsspaltung: Nummern 5 bis 8 der vier anderen Rollen (in Rollenreihenfolge)
tea-choice-p3-wh-numbers = Dimensionsspaltung: Nummer jeder Rolle
tea-choice-p3-ih-target = Sengende Hitze: Ziel
tea-choice-p3-enum = Enumerationen (2 DPS)
# P3:299
tea-opt-north = Norden
# P3:307
tea-opt-north-west = Nordwesten
tea-opt-north-east = Nordosten
# P3:271 $a .. $d = kurze Rollenbezeichnungen in der Reihenfolge STASIS_KINDS
tea-opt-p3-stasis = Blau (getrennt) { $a } · Grün (nah) { $b } · AA { $c } · Keiner { $d }
# P3:293 $a = Tether-DPS, $b = Geteilt-DPS (kurze Rollenbezeichnungen)
tea-opt-p3-inc-dps = Tether { $a } · Kollektiv { $b }
# P3:303
tea-opt-p3-descend-1st = 1. in Rollenreihenfolge
tea-opt-p3-descend-2nd = 2. in Rollenreihenfolge
# HEART_DIRS P3:132
tea-opt-nne = NNO
tea-opt-ene = ONO
tea-opt-ese = OSO
tea-opt-sse = SSO
tea-opt-ssw = SSW
tea-opt-wsw = WSW
tea-opt-wnw = WNW
tea-opt-nnw = NNW
# P3:310
tea-opt-p3-wh-layout-0 = WNW + OSO (9:45 / 3:45)
tea-opt-p3-wh-layout-1 = WSW + ONO (8:15 / 2:15)

## NPC-Namen (Anzeigenamen; keine BNpcName-ID in der Quelle)
# P3:536
tea-npc-alexander-prime = Prim-Alexander
# P3:966
tea-npc-plasmasphere = Plasmasphäre
# P3:1065
tea-npc-shanoa = Schwarz Katze
# P3:1114
tea-npc-true-heart = Rein Herz
# P3:1100
tea-npc-judgment-crystal = Urteilskristall
# P3:1522
tea-npc-wormhole = Dimensionsspaltung
# SZ:36
tea-npc-plasmasphere-zone = Zone der Plasmasphäre

## Boss-Zeilen (yell, text_en der Quelle)
# P3:700
tea-p3-yell-creator = Ich bin Alexander ... der Schöpfer. Nehmt mein letztes Urteil an, auf dass ihr ins Paradies geführt werdet ...

## Zaubernamen in Fehlerzeilen (hit, SEQ:867)
# P3:835, P3:1378, P3:1635
tea-p3-alpha-sword = Alpha-Schwert
# P3:841, P3:1189
tea-p3-flarethrower = Großflammenwerfer
# P3:825, P3:1309
tea-p3-plaint-of-severity = Erschwertes Urteil
# P3:1306
tea-p3-plaint-of-solidarity = Kollektivurteil
# P3:1648
tea-p3-super-blassty-charge = Super-Blassty-Ladung

## Fehler und Tode
# P3:813
tea-p3-death-house-arrest = { $who }: Verbindung der Freiheitsstrafe zu lang ({ $dist } y > 5).
# P3:820, P3:1291
tea-p3-death-restraining-order = { $who }: Verbindung des Näherungsverbots zu kurz ({ $dist } y < 30).
# P3:854, P3:1377, P3:1660
tea-p3-death-aimed = { $who } wurde von { $spell } getroffen, das auf { $target } zielte.
# P3:856
tea-p3-death-aa-baited = { $who } (Erschwerte Strafe) hat { $spell } angelockt.
# P3:902
tea-p3-death-chastening = { $who } wurde von Brennende Verdammung auf { $target } getroffen.
# P3:918
tea-p3-death-divine-spear = { $who } wurde von Heiliger Speer getroffen.
# P3:1023
tea-p3-death-aetheroplasm = { $who } wurde von Ätheroplasma von { $bait } getroffen.
# P3:1031
tea-p3-fail-em-burst = WIPE: Elektromagnetische Explosion (Ätheroplasma auf { $who } überlappt mit einem anderen, { $dist } y).
# P3:1076
tea-p3-fail-crystals-touch = WIPE: Zonen der Urteilskristalle berühren sich ({ $a } / { $b }: { $dist } y < { $min }).
# P3:1083
tea-p3-fail-crystal-off-path = WIPE: Urteilskristall von { $who } liegt nicht auf dem Weg des Herzens ({ $dist } y von seiner Linie > { $max }).
# P3:1098
tea-p3-death-judgment-crystal = { $who } wurde vom Urteilskristall von { $bearer } getroffen.
# P3:1302
tea-p3-death-shared-sentence = Kollektivstrafe auf { $holder } hatte { $count } Spieler (3 benötigt).
# P3:1305
tea-p3-death-aa-in-shared = { $who } (Erschwerte Strafe) stand in der Kollektivstrafe.
# P3:1322, P3:1706
tea-p3-death-sacrament = { $who } wurde von Sakrament getroffen.
# P3:1405
tea-p3-death-super-jump = { $who } wurde von Supersprung auf { $target } getroffen.
# P3:1558
tea-p3-death-chakram = { $who } wurde von Auge des Chakrams getroffen.
# P3:1662
tea-p3-fail-lc-missed = { $spell } hat { $target } verfehlt (falsche Position).
# P3:1764
tea-p3-death-apocalyptic-ray = { $who } wurde von Apokalyptischer Strahl getroffen.
# P3:1777
tea-p3-fail-confession-west = WIPE: Bekenntnis (Dimensionsspalt West bei Reue { $n } nicht aufgenommen).
tea-p3-fail-confession-east = WIPE: Bekenntnis (Dimensionsspalt Ost bei Reue { $n } nicht aufgenommen).
# P3:1781
tea-p3-death-wormhole-soak = { $who } (#{ $number }) stand bei Reue { $n } in der Dimensionsspaltung.
# P3:1921
tea-p3-fail-incinerating-heat = Sengende Hitze auf { $who }: { $count }/8 Spieler im Sammeln.
# P3:1923
tea-p3-death-incinerating-heat = { $who }: Sengende Hitze nur von { $count } Spielern geteilt.
# P3:1953
tea-p3-death-enumeration = Enumeration auf { $holder } hatte { $count } Spieler (genau 3 benötigt).
# P3:688 nur Konsolenzeile
tea-p3-console-left-arena = { $who } hat die Arena verlassen.

## P4 Perfekter Alexander (P4 = scenes/tea/p4/tea_p4_seq.gd)
# P4:6
tea-p4-name = [P4] Perfekter Alexander

## Startpunkte (P4:347-350)
tea-p4-start-final-word = Strafzumessung
tea-p4-start-optical-sight = Visier
tea-p4-start-fate-alpha = Zukunftswahl α
tea-p4-start-ocp-1 = Gnadenlose Ahndung 1
tea-p4-start-fate-beta = Zukunftswahl β
tea-p4-start-ocp-2 = Gnadenlose Ahndung 2
tea-p4-start-aj-1 = Göttliches Letzturteil 1
tea-p4-start-aj-2 = Göttliches Letzturteil 2
tea-p4-start-temporal-interference = Raumzeit-Manipulation

## Menü-Mechaniken (P4:332-342)
tea-p4-mech-final-word = Strafzumessung
tea-p4-mech-optical-sight = Visier
tea-p4-mech-fate-alpha = Zukunftswahl α
tea-p4-mech-ocp-1 = Gnadenlose Ahndung 1
tea-p4-mech-fate-beta = Zukunftswahl β
tea-p4-mech-ocp-2 = Gnadenlose Ahndung 2
tea-p4-mech-aj-1 = Göttliches Letzturteil 1
tea-p4-mech-aj-2 = Göttliches Letzturteil 2
tea-p4-mech-temporal-interference-prison = Raumzeit-Manipulation / Zeitzelle

## Auswahl (P4:298-326)
tea-choice-p4-fw-light = Strafzumessung: Lichtleuchtfeuer
tea-choice-p4-fw-dark = Strafzumessung: Dunkelleuchtfeuer
tea-choice-p4-fw-light-followers = Strafzumessung: die drei Lichtfolger (Ränge unter den sechs Nicht-Leuchtfeuern, in Rollenreihenfolge)
tea-choice-p4-fw-ordained = Strafzumessung: angeordnete Reihenfolge
tea-choice-p4-opt-order = Visier-Reihenfolge
tea-choice-p4-opt-t1 = Visier: Sammelziel 1
tea-choice-p4-opt-t2 = Visier: Sammelziel 2 (andere Farbe)
tea-choice-p4-alpha-ss = Zukunftswahl α: Kollektivstrafe
tea-choice-p4-alpha-def = Zukunftswahl α: Verleumdung
tea-choice-p4-alpha-assault = Zukunftswahl α: die drei mit Erschwerter Strafe (Ränge unter den sechs anderen, in Rollenreihenfolge)
tea-choice-p4-alpha-soak = Zukunftswahl α: Klone nehmen die Kollektivstrafe auf (Film)
tea-choice-p4-alpha-safe = Zukunftswahl α: sicherer Klon
tea-choice-p4-alpha-ord1 = Zukunftswahl α: 1. Angeordneter
tea-choice-p4-alpha-ord2 = Zukunftswahl α: 2. Angeordneter
tea-choice-p4-beta-lb = Zukunftswahl β: Lichtleuchtfeuer
tea-choice-p4-beta-db = Zukunftswahl β: Dunkelleuchtfeuer
tea-choice-p4-beta-light-ranks = Zukunftswahl β: die drei Lichtfolger (Ränge unter den sechs Nicht-Leuchtfeuern, in Rollenreihenfolge)
tea-choice-p4-beta-light-kinds = Zukunftswahl β: Verbindungen der Lichtfolger (Ränge unter den drei Lichtern)
tea-choice-p4-beta-dark-kinds = Zukunftswahl β: Verbindungen der Dunkelfolger (Ränge unter den drei Dunkeln)
tea-choice-p4-beta-mech = Zukunftswahl β: nach den Sprüngen
tea-choice-p4-beta-jumper = Zukunftswahl β: nördlicher Klon, der springt
tea-choice-p4-beta-donut = Zukunftswahl β: Donut-Klon
tea-choice-p4-beta-light-arrow = Zukunftswahl β: Pfeile der Klone (Lichtleuchtfeuer / dunkles Paar / dunkel nichts)
tea-choice-p4-beta-short = Zukunftswahl β: kurzes Verbindungspaar der Klone nach dem Marsch
tea-choice-p4-beta-long = Zukunftswahl β: langes Verbindungspaar der Klone nach dem Marsch
tea-choice-p4-beta-tap = Zukunftswahl β: Antippen des letzten angezogenen Lichts durch das Lichtleuchtfeuer
tea-choice-p4-aj1-order = Göttliches Letzturteil 1: Reihenfolge der Dreiecke
tea-choice-p4-aj2-order = Göttliches Letzturteil 2: Reihenfolge der Dreiecke
# P4:301
tea-opt-p4-still-motion = Stillstand > Bewegung
tea-opt-p4-motion-still = Bewegung > Stillstand
# P4:302
tea-opt-p4-stack-spread = Sammeln > Verteilen
tea-opt-p4-spread-stack = Verteilen > Sammeln
# P4:308-309
tea-opt-p4-soak-0 = Niemand (geteilter Klon allein)
tea-opt-p4-soak-1 = 1 Klon
tea-opt-p4-soak-2 = 2 Klone
tea-opt-p4-soak-3 = 3 Klone
# P4:311-312
tea-opt-p4-motion = Bewegung
tea-opt-p4-stillness = Stillstand
# P4:538-539: $a, $b, $c = Rang (unter den Lichtern / Dunkeln, in Rollenreihenfolge) der Rolle mit der Projektion 3, 5, 7 / 2, 4, 6
tea-opt-p4-beta-light-kinds = Licht, keine Verbindung (Kollektivstrafe) { $a } · Licht, kurze Verbindung { $b } · Licht, lange Verbindung { $c }
tea-opt-p4-beta-dark-kinds = Dunkel, keine Verbindung { $a } · Dunkel, kurze Verbindung { $b } · Dunkel, lange Verbindung { $c }
# P4:317
tea-opt-p4-spread = Verteilen
tea-opt-p4-stack = Sammeln
# P4:318
tea-opt-p4-jumper-nne = NNO (NNW: Visier)
tea-opt-p4-jumper-nnw = NNW (NNO: Visier)
# P4:320-321
tea-opt-p4-arrow-west = Licht auf 1 (Westwand), Dunkel auf 3, dunkel nichts endet auf 2
tea-opt-p4-arrow-east = Licht auf 2 (Ostwand), Dunkel auf 4, dunkel nichts endet auf 1
# P4:322-323
tea-opt-p4-tether-breaks = Reißt (beide Klone sterben)
tea-opt-p4-tether-holds = Hält (beide leben)
# P4:324
tea-opt-p4-tap-kills = Tötet ihn
tea-opt-p4-tap-misses = Verfehlt (außer Reichweite)
# P4:296 AJ_ORDERS
tea-opt-p4-aj-0 = 1 > 4 > S
tea-opt-p4-aj-1 = 1 > S > 4
tea-opt-p4-aj-2 = 4 > 1 > S
tea-opt-p4-aj-3 = 4 > S > 1
tea-opt-p4-aj-4 = S > 1 > 4
tea-opt-p4-aj-5 = S > 4 > 1

## NPC-Namen (Anzeigenamen; keine BNpcName-ID in der Quelle)
# P4:502, P4:1053
tea-npc-perfect-alexander = Perfekter Alexander
# P4:1040
tea-npc-fate-projection = Fate Projection

## Beschriftungen über NPCs
# P4:1346 (nur mit der Zuschauer-Einstellung show_clone_text sichtbar)
tea-p4-clone-label-0 = { $who }
tea-p4-clone-label-1 = { $who }: { $w1 }
tea-p4-clone-label-2 = { $who }: { $w1 } > { $w2 }
tea-p4-clone-label-3 = { $who }: { $w1 } > { $w2 } > { $w3 }
# P4:1372 u. a.
tea-p4-word-move = Bewegung
tea-p4-word-stop = Halt
tea-p4-word-defamation = Verleumdung
tea-p4-word-nothing = Nichts
tea-p4-word-shared = Geteilt
tea-p4-word-aggravated = Erschwert
tea-p4-word-light = Licht
tea-p4-word-dark = Dunkel
tea-p4-word-short-tether = kurze Verbindung
tea-p4-word-long-tether = lange Verbindung
tea-p4-word-beacon = Leuchtfeuer
tea-p4-word-no-tether = keine Verbindung
# P4:1930
tea-p4-label-pa-stack = Perfekter Alexander: SAMMELN
tea-p4-label-pa-spread = Perfekter Alexander: VERTEILEN
# P4:1974 ($dir = Ost / West / Süd, vom Code geliefert)
tea-p4-label-pa-donut = Perfekter Alexander: DONUT ({ $dir })

## Zaubernamen in Fehlerzeilen
# P4:954, P4:2122
tea-p4-collective-reprobation = Kollektivstrafe
# P4:956, P4:2124
tea-p4-individual-reprobation = Einzelstrafe

## Fehler und Tode
# P4:755
tea-p4-death-ordained = { $who } { $verb } während { $what } ({ $order }).
tea-p4-word-stood-still = stand still
tea-p4-word-moved = bewegte sich
tea-p4-what-final-word = Strafzumessung
tea-p4-what-fate-alpha = Zukunftswahl α
tea-p4-ordained-motion = Bewegungsbefehl
tea-p4-ordained-stillness = Stillstandsbefehl
# P4:793
tea-p4-death-marched-out = { $who } wurde aus der Arena hinausgeführt.
# P4:813
tea-p4-death-march-light = { $who } begann den Zwangsmarsch { $dist } y vom Lichtleuchtfeuer entfernt (mindestens { $min } benötigt).
# P4:819
tea-p4-death-march-dark = { $who } begann den Zwangsmarsch { $dist } y vom Dunkelleuchtfeuer entfernt (höchstens { $max } benötigt).
# P4:967
tea-p4-death-spread = { $who } wurde von { $spell } von { $src } getroffen.
# P4:980
tea-p4-death-stack = { $spell } auf { $src } hatte { $count } Spieler ({ $needed } benötigt).
# P4:1618
tea-p4-death-obloquy = { $who } wurde von der Verleumdung von { $holder } getroffen (Ehrenurteil).
# P4:1633
tea-p4-death-shared = Kollektivstrafe auf { $holder } hatte { $count } Spieler ({ $needed } benötigt).
# P4:1636
tea-p4-death-aa-shared = { $who } (Erschwerte Strafe) hat die Kollektivstrafe übernommen.
# P4:1649
tea-p4-death-sacrament = { $who } wurde von Sakrament getroffen (Klon { $clone }).
# P4:1692
tea-p4-death-ocp = { $who } wurde von Gnadenlose Ahndung auf { $target } getroffen.
# P4:1694
tea-p4-fail-ocp-mt = Gnadenlose Ahndung { $n } (Treffer { $k }) nicht vom MT geteilt.
# P4:1710
tea-p4-death-op = { $who } wurde von Ahndung auf { $target } getroffen.
# P4:2054
tea-p4-death-house-arrest = { $who }: Verbindung der Freiheitsstrafe auf { $dist } y gedehnt (höchstens { $max }).
# P4:2058
tea-p4-death-restraining = { $who }: Verbindung des Näherungsverbots nur { $dist } y (mindestens { $min }).
# P4:2080
tea-p4-death-jjump = { $who } wurde von Gewissenssprung auf { $target } getroffen.
# P4:2149
tea-p4-death-radiant = { $who } wurde von Brennendes Sakrament getroffen ({ $dist } y vom Klon, innerer Radius { $inner }).
# P4:2260
tea-p4-death-aj = { $who } wurde von Göttliches Letzturteil getroffen (Welle { $wave }).
# P4:2275
tea-p4-fail-ig = { $who } hat das Sammelurteil { $n } verfehlt.

## Pack-Optionen (Entscheidung des Nutzers 2026-12-02 R9; Godot control_menu.gd:170-171)
tea-option-lc-numbers-aid = Dauerhafte Grenzwertüberschreitungs-Nummern (Trainingshilfe)
tea-option-lc-numbers-aid-desc = Hält die eigenen Grenzwertüberschreitungs-Nummern des Simulators während der ganzen Mechanik über den Köpfen (P2 Grenzwertüberschreitung, P3 Dimensionsspaltung), auch wenn die Zahleneffekte des Spiels angezeigt werden.
tea-option-show-clone-text = Text über P4-Klonen (Trainingshilfe)
tea-option-show-clone-text-desc = Zeigt über jeder Zukunftsprojektion von P4, was ihr Klon verlangt (die Worte, sobald sie enthüllt werden).

tea-choice-p4-ig1-target = Sammelurteil 1: Ziel
tea-choice-p4-ig2-target = Sammelurteil 2: Ziel
tea-p4-fail-ig-no-target = Sammelurteil { $n } hatte kein lebendes Ziel.
