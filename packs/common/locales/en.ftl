# Generic texts of the simulation (06-i18n.md §3.1). English base; sentences copied exactly from the Godot sim
# (journal parity, 06 §4). Each message cites its source.

## Role names: Global.ROLE_NAMES (G:16-34, SPEC §6.1)
role-t1 = Tank 1
role-t2 = Tank 2
role-h1 = Healer 1
role-h2 = Healer 2
role-m1 = Melee 1
role-m2 = Melee 2
role-r1 = Ranged 1
role-r2 = Ranged 2

## Short role labels: ROLE_SHORT (P3:128), used by generated choice labels (03 §3.4)
role-short-t1 = MT
role-short-t2 = OT
role-short-h1 = H1
role-short-h2 = H2
role-short-m1 = M1
role-short-m2 = M2
role-short-r1 = R1
role-short-r2 = R2

## Fail list (tea_seq.gd)
# SEQ:882 "DEATH: " + reason
fail-death = DEATH: { $reason }
# SEQ:867 "%s (hit by %s with %s)"
fail-hit-with-vuln = { $who } (hit by { $spell } with { $vuln })
# SEQ:893 "%s hit by %d %s"
fail-hit-by-n = { $who } hit by { $count } { $spell }
# tea_arena.gd:176 "%s hit deathwall." ($who = node name, see node-name-*)
fail-deathwall = { $who } hit deathwall.
# FailRule::foreign_kills (01 §11.1): FailRules.cs has no sentence; new text (09-implementation-notes, pack)
fail-hit-foreign = { $who } (hit by { $spell } aimed at another player)
# FailRule::min_stack (01 §11.1): FailRules.cs has no sentence; new text (09-implementation-notes, pack)
fail-stack-too-small = { $who } ({ $spell } shared by { $count }, { $min } needed)

## Node names printed by the death wall (06 §9.3)
# bot.gd:14 self.name = ROLE_NAMES[role] + " (Bot)"
node-name-bot = { $role } (Bot)
# player.tscn:12 root node "Player"
node-name-human = Player

## End of a mechanic: SEQ:158, RUN:138
end-clean = Mechanic clean.
end-over = Mechanic over: { $count } error(s).

## Compass (COMPASS, P1:62)
compass-n = N
compass-ne = NE
compass-e = E
compass-se = SE
compass-s = S
compass-sw = SW
compass-w = W
compass-nw = NW

## Choice token
choice-random = Random

## NPC names given by the engine
# NPC known by a game id only: the game name itself (06 §6.3)
game-name = { $name }
# built-in helper when a pack declares no [npc.helper]: TeaNpc.create("Helper", ...) (SEQ:390)
npc-helper = Helper
