# Allgemeine Texte der Simulation, Deutsch (06-i18n.md §3.1). Gleiche Schlüssel und Variablen wie en.ftl.
# Vokabular: Raid-Deutsch (Tankbuster, Sammeln, Verteilen, Wipe); Rollenkürzel MT/OT/H1/H2/M1/M2/R1/R2 bleiben.

## Rollennamen
role-t1 = Tank 1
role-t2 = Tank 2
role-h1 = Heiler 1
role-h2 = Heiler 2
role-m1 = Nahkampf 1
role-m2 = Nahkampf 2
role-r1 = Fernkampf 1
role-r2 = Fernkampf 2

## Kurze Rollenbezeichnungen (Auswahlbezeichnungen)
role-short-t1 = MT
role-short-t2 = OT
role-short-h1 = H1
role-short-h2 = H2
role-short-m1 = M1
role-short-m2 = M2
role-short-r1 = R1
role-short-r2 = R2

## Fehlerliste
fail-death = TOD: { $reason }
fail-hit-with-vuln = { $who } (getroffen von { $spell } mit { $vuln })
fail-hit-by-n = { $who } wurde { $count }× von { $spell } getroffen
fail-deathwall = { $who } hat die Todeswand berührt.
fail-hit-foreign = { $who } (getroffen von { $spell }, das auf einen anderen Spieler zielte)
fail-stack-too-small = { $who } ({ $spell } geteilt mit { $count }, { $min } benötigt)

## Knotennamen der Todeswand
node-name-bot = { $role } (Bot)
node-name-human = Spieler

## Ende einer Mechanik
end-clean = Mechanik sauber.
end-over = Mechanik beendet: { $count } Fehler.

## Himmelsrichtungen
compass-n = N
compass-ne = NO
compass-e = O
compass-se = SO
compass-s = S
compass-sw = SW
compass-w = W
compass-nw = NW

## Auswahl
choice-random = Zufällig

## Vom Motor vergebene NPC-Namen
game-name = { $name }
npc-helper = Helfer
