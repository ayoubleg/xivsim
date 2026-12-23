# Héritage du sim Godot dans xivsim

## État au 15 décembre

Le simulateur, le site et le chargement des packs fonctionnent sans installation de Godot. Les anciens journaux de combat servent de données de test. Leur générateur dans `oracle/` reste un outil d’archivage indépendant. La [revue des projections de P4](#films-de-p4-et-publications-de-liens-du-15-décembre) décrit les différences documentées et les contrôles complémentaires sur les enregistrements.

| Référence | Valeur utilisée dans la version actuelle | Source ou réserve |
| --- | --- | --- |
| A1 | Gel à 10 yalms | Décision du 12 décembre dans [les paramètres P2](../../packs/tea/phases/p2/params.toml), d’après AsuMech. |
| A2 | Contact de la poupée à 2 yalms | Le journal contraint la borne inférieure. Le seuil exact reste incertain. |
| A3 | Bouclier frontal de 80°, soit 40° de chaque côté | Même décision du 12 décembre. |
| A4 | Fondu de 0,25 s et deux seuils de vitesse à 30 % et 10 % | Paramètres d’animation encore estimés. |
| A5 | Rayon de la prison de 4 yalms | Décision du 12 décembre dans [les paramètres P4](../../packs/tea/phases/p4/params.toml). Cette valeur reste une approximation. |
| A6 | Incantation de Bêta de 34,7 s | Vérifiée sur six passages. |
| A7 | Les statuts temporisés des PNJ expirent | [Implémentation](../../crates/sim-core/src/world/status.rs) et [régression des projections](../../crates/cli/tests/tea_pack.rs). |

## Inventaire historique

Les tableaux d’origine ci-dessous conservent les anciennes valeurs et les numéros de ligne de l’audit. Pour les décisions ultérieures, voir le tableau ci-dessus et les notes datées.

## Méthode et limites

- Recherches : mots-clés d'héritage (Godot, Waju, oracle, port, H\d+, stand-in, TODO, « to confirm », « NOT sourced », etc.) dans `crates/` (sim-core, app/src/game, xvfx, render, xivformats), `packs/tea/` (phases, strats, fx, ids, choices), `tools/collect/`.
- Recoupement avec les notes de replay de `ref/p4_actlog/alpha.md` et `ref/p4_actlog/beta.md` (lecture seule). Il n'y a pas de journal de replay P1, P2 ni P3 de cet inventaire dans `ref/` (seul `ref/p3_actlog/wormhole.md` existe pour P3 ; non relu ici). Les valeurs P1 et P2 ne sont donc pas vérifiables contre le jeu depuis ce dépôt.
- Le sim est calé sur les journaux de l'oracle Godot pour la parité (`crates/sim-core/src/tests.rs`, `journal.rs`). Un comportement « exact Godot » n'est donc pas forcément celui du jeu. Ce document ne tranche pas cette question au-delà des cas listés.
- Légende des vérifications : **concorde** (valeur relue contre une note de replay ou un fichier du jeu) ; **diffère** (écart démontré, valeur du jeu citée) ; **non vérifié** (pas de source disponible ici) ; **cité, non relu** (le commentaire cite une source que je n'ai pas rouverte).
- Bornes des balises : [BM] (BossMod) et [Déduit] ne sont pas des sources du jeu. Une valeur qui ne porte qu'une référence `P\d:\d+` (ligne du script Godot) est classée héritée, origine Godot.

## Comptes

- Groupe A (héritées et douteuses ou fausses vs le jeu) : **7**.
- Groupe B (héritées, non vérifiées) : **13** lignes (dont une ligne regroupant 155 constantes TEA).
- Groupe C (héritées, confirmées par une source citée ou relue) : **11** lignes.
- Déjà corrigé : H52 (voir section « Résolu »).

## Groupe A : à corriger (ordre : impact visible pour le joueur)

| # | Fichier:ligne | Valeur / règle | Origine d'après le commentaire | Ce qu'elle affecte | Vérification |
|---|---|---|---|---|---|
| A1 | `packs/tea/phases/p2/params.toml:35` (utilisée par `packs/tea/phases/p2/mechanics/missiles.rhai:91`) | `GAOL_FREEZE_Y = 11.0` | Commentaire : « log : froze from 9.6-9.9 y ; BM voidzone 10 TODO ; toolbox : the ice expands » | Mécanique : distance à laquelle le tornado devient Gelid Gaol | **diffère** : le log cité donne 9.6-9.9 y, la valeur est 11.0 ; aucun journal P2 ici, non revérifié |
| A2 | `packs/tea/phases/p1/params.toml:29` (utilisée par `packs/tea/phases/p1/mechanics/dolls.rhai:60`) | `DOLL_FEED_Y = 2.0` | Commentaire : « contact distance for Reducible Complexity [Log: 1.35 y] » | Mécanique : contact qui absorbe la poupée | **diffère** : le log cité donne 1.35 y ; non revérifié (pas de journal P1 ici) |
| A3 | `packs/tea/phases/p2/params.toml:66-68` (`SHIELD_CONE_DEG = 45.0`, `SHIELD_TOL_DEG = 22.5`) | Largeur du cône du Plasma Shield, valeur par défaut | Commentaire : « Cone width NOT sourced : user says 45 or 90 → default 45 » ; P2:1406 Godot | Mécanique : échec du Plasma Shield | **douteuse** : aucune source du jeu, l'utilisateur hésite entre 45 et 90 |
| A4 | `crates/app/src/game/actors/animate.rs:48-54` (`FADE_S = 0.25`, `MOVE_ON = 0.3`, `MOVE_OFF = 0.1`) | Fondu entre animations ; seuils marche/immobile | Commentaire : « 0.25 s is the value of the Godot sim's AnimationPlayer default blend (tea_npc.gd), not a game value » ; « Godot sim's rule (ANIM.md) » | Visuel : toutes les transitions d'animation des acteurs | **non vérifié** et déclaré non-jeu ; les champs de fondu TMB/pap existent dans les données du jeu mais ne sont pas lus (commentaire `animate.rs:48-49`) |
| A5 | `packs/tea/phases/p4/params.toml:34` (utilisée par `packs/tea/phases/p4/mechanics/prison.rhai:28-29`) | `PRISON_R = 1.5` (rayon du cercle de prison) | Commentaire : « [Déduit, no source] » ; replay 22.46.25 : les sept joueurs enfermés se tenaient jusqu'à 1.90 y de leur point | Visuel : taille du cercle de prison | **diffère** : le commentaire lui-même donne une borne inférieure de 1.90 y (rayon ≥ 1.90) |
| A6 | `packs/tea/phases/p4/params.toml:141` (utilisée par `packs/tea/phases/p4/mechanics/beta.rhai:14`) | `FC_BETA_CAST_S = 35.0` | Commentaire : « P4:1724 » (Godot) | Timing : fin du cast Fate Calibration β, donc des statuts et des effets qui suivent | **diffère** : `ref/p4_actlog/beta.md:46` donne le cast 4B14 à 34.7 s (écart 0.3 s) ; à confirmer que 4B14 est bien le cast de cette valeur |
| A7 | `crates/sim-core/src/world/status.rs:243-263` (`expire_statuses` ne visite que les joueurs) ; verrouillé par `crates/sim-core/src/tests.rs:271-274` | Règle : « un statut de PNJ n'expire jamais » | Commentaire : « oracle README §3 » (parité Godot) | Monde et journal : un statut PNJ reste jusqu'à `status_removed` ; les scripts qui lisent ce statut après sa durée le voient encore | **diffère** : statut 2195 expiré à 4.000 s (`ref/p4_actlog/beta.md:22` et `:90`). Effet visuel déjà masqué à l'affichage : `crates/sim-core/src/view.rs:212-217` filtre les statuts expirés, la règle du monde reste fausse |

Trouvailles de groupe A : 7. Il n'y en a pas d'autres avec un écart démontré ou une source contredite.

## Groupe B : héritées, non vérifiées (à vérifier)

| # | Fichier:ligne | Valeur / règle | Origine | Ce qu'elle affecte | Vérification |
|---|---|---|---|---|---|
| B1 | `packs/tea/phases/p1/params.toml:35`, `packs/tea/phases/p3/params.toml:28`, `packs/tea/phases/p4/params.toml:52`, `packs/tea/strats/lpdu/strat.toml:386` | `PLAYER_HITBOX = 0.5` / `PLAYER_HITBOX_Y = 0.5` | « SEQ:686 » (Godot), aucune source du jeu | Mécanique, partout : vide P1, sphères P3, Almighty Judgment et donut P4, placement des bots | **non vérifié** ; une seule valeur, très large portée |
| B2 | `packs/tea/phases/p1/params.toml`, `p2/params.toml`, `p3/params.toml`, `p4/params.toml` | 155 constantes sans balise, seulement `P\d:\d+` (p1 : 24, p2 : 54, p3 : 25, p4 : 52). Exemples : `WATER_VULN_S = 4.0` (p1:38, P1:59), `THROTTLE_S = 10.0` (p1:39), `ESUNA_GCD = 2.5` (p1:40), `HOUSE_ARREST_S = 7.0` (p4:55, P4:2028), `CLONE_CAST_S = 0.7` (p4:139), `OCP_CAST_S = 3.0` (p4:122), `OP_CAST_S = 5.0` (p4:123), `IG_CAST_S`, `TI_CAST_S` = 5.0 (p4:144-145) | Script Godot à la ligne citée | Durées de statuts, de casts, délais de mécanique | **non vérifié** ; « une valeur sans source est suspecte » |
| B3 | `packs/tea/phases/p1/params.toml:16` ; `packs/tea/phases/p3/params.toml:16,25,48,74` ; `packs/tea/phases/p2/params.toml:88` ; `packs/tea/phases/p2/timeline.toml:581-583` | `TORNADO_VOID_R = 7.6` « [BM] to confirm » ; `CONE_DEG = 90` « TODO: verify » ; `SLOW_ZONE_R = 6.0` « to be confirmed » ; `ENUM_R = 5.0` « TODO: verify » ; `SLOW_LIFE_S = 21.95` (SZ Godot) ; `FINAL_JUDGMENT_YELL_T = 112.0` [Déduit] ; enrage BJ/CC « +10 TODO timing », avec écart BossMod / cactbot signalé | Commentaires explicitement douteux | Mécanique P1-P3 (zones, cônes), timing d'enrage P2 | **non vérifié**, doute explicite dans le fichier |
| B4 | `crates/sim-core/src/defs.rs:273-290` (`godot_timer_frames`) ; `crates/sim-core/src/world/bots.rs:349` ; `crates/sim-core/src/sim.rs:176, 264, 275` (`timer_late`) | Minuteurs calés sur le planificateur Godot (une image de décalage, un tick de plus pour les minuteurs tardifs) | Commentaire : « measured on ORA (oracle Godot) » | Délais de mécanique et de bots, de l'ordre de 16 ms | **non vérifié** contre le jeu ; mesuré contre l'oracle Godot seulement. Impact faible |
| B5 | `crates/app/src/game/audio/mod.rs:533` ; `tools/collect/AudioCollect.cs:154` | Son C063 : « sound 0 assumed » | Commentaire du collecteur : « A C063 names no sound number : the sound played is not proven » | Son joué pour chaque C063 | **non vérifié** ; le numéro de son n'est pas prouvé |
| B6 | `packs/tea/phases/p4/params.toml:105-106` (`BETA_HP0_DELAY_S = 0.6`, `BETA_HP0_BEACON_DELAY_S = 0.36`) | Délai entre le snapshot de mort et les PV à zéro | Commentaire : replay (`ref/p4_actlog/beta.md`) | Délai de la mort visuelle des projections | **partiel** : `beta.md:46` donne 0.36 s pour les balises, mais `beta.md:51` donne 0.6 s et des valeurs par emplacement de +2.50 à +4.83 s (note interne contradictoire) |
| B7 | `packs/tea/choices.toml:497-512` (`p4_beta_short`, `p4_beta_long` : défaut 0 ; `p4_beta_tap` : défaut 0) | Options « holds » non observées | Commentaire : log `beta.md` section 5 et 8 | Choix proposés à l'utilisateur ; les défauts concordent | **concorde** pour les défauts (6/6 ruptures, 6/6 tap qui tue, `beta.md:183-184`) ; les options « holds » ne sont jamais observées dans le jeu |
| B8 | `packs/tea/phases/p4/params.toml:88-93` (règle de l'alpha : quel laser tue quelle projection) | Règle « [DEDUIT, replaceable by a replay] » et verdict utilisateur | Déduction, verdict utilisateur du 09/12 | Mécanique : morts des projections α pendant les trois Sacraments | **non vérifié** ; le replay ne prouve que la durée de vie, pas les morts |
| B9 | `crates/sim-core/src/rules.rs:117-121` (`pick_targets`, `include_dead`) | Les morts sont inclus dans les cibles par défaut | Commentaire : « the Godot sim includes the dead (SEQ:741-742) ; translations from Godot pass true » | Cibles des règles (ciblage des attaques) | **non vérifié** contre le jeu |
| B10 | `crates/app/src/game/fx/mod.rs:65, 236, 1028, 1300, 1689, 1696, 2081-2083, 2215` ; `packs/tea/phases/p1/mechanics/protean.rhai:52` ; `crates/xvfx/src/instance.rs:289, 320, 617, 872` ; `crates/xvfx/src/kinds/mod.rs:170` ; `crates/xvfx/src/kinds/polyline.rs:3` ; `crates/render/src/vfx.wgsl:334` ; `crates/xivformats/src/tex.rs:118, 321` ; `packs/tea/fx.toml:10` ; `packs/tea/ids.toml:257` | Règles numérotées H\d+ héritées du sim (H16, H18, H21/H22, H24, H26, H29, H31/H39/H48, H32, H33, H37, H44, H59, H63, H65/H66, H69, H71) | Commentaires « PLAYER:<ligne> » ou « instance.gd:<ligne> » du sim Godot | Ordre de dessin, fin des effets, échelle, rayon des lock-on | **non vérifié** pour la plupart ; quand une note de reverse est citée, elle n'a pas été relue |
| B11 | `crates/app/src/game/actors/animate.rs:55-56, 64-67` | `NPC_FULL_SPEED = 6.0` (« OPEN ») ; `SPEED_TAU = 0.12` ; `TELEPORT_Y = 4.0` | `NPC_FULL_SPEED` : « OPEN » ; les deux autres : aucune origine écrite | Animation de marche des PNJ ; détection de téléportation | **origine inconnue** pour `SPEED_TAU` et `TELEPORT_Y` ; `NPC_FULL_SPEED` déclarée ouverte |
| B12 | `crates/app/src/game/fx/mod.rs:50-68` | `LATE_DROP_S = 2.0` (origine non écrite) ; `LOCKON_DUP_S = 0.5` (PLAYER:1278) ; `CAST_END_GRACE = 0.25` (PLAYER:765) ; `SEEK_TICKS = 90`, `BACK_DRIFT_TICKS = 1` (sim/PLAYER) ; `MAX_LIVE = 400` (plafond déclaré) | Commentaires Godot ou aucune origine | Effets qui arrivent en retard, lock-on doublés, cast qui finit | **origine inconnue** pour `LATE_DROP_S` ; **non vérifié** pour les autres |
| B13 | `packs/tea/phases/p3/params.toml:54` | `HEART_RADIUS = 3.5` | Décision utilisateur R26 « Va pour 3.5 », remplace la valeur de log 1.0 | Mécanique : rayon du cœur (paire proche) | **diverge** de la valeur de log citée ; ce n'est pas un héritage Godot, je ne tranche pas |

Trouvailles de groupe B : 13 lignes (B2 regroupe 155 constantes).

## Groupe C : héritées, confirmées (à garder)

| # | Fichier:ligne | Valeur | Source | Vérification |
|---|---|---|---|---|
| C1 | `packs/tea/phases/p4/params.toml:56` | `FCB_STATUS_S = 4.0` | `ref/p4_actlog/beta.md:22` et `:90` (statut 2195, 4.000 s, 38 lignes) | **concorde**. Commentaire périmé : `packs/tea/phases/p4/mechanics/beta.rhai:95` cite encore « 30.0 » |
| C2 | `packs/tea/phases/p4/params.toml:138` | `FC_ALPHA_CAST_S = 21.7` | `ref/p4_actlog/alpha.md:50` (cast 487C 21.700 s) | **concorde** |
| C3 | `packs/tea/phases/p4/params.toml:137` | `FP_ALPHA_CAST_S = 4.7` | `ref/p4_actlog/alpha.md:44` (cast 487B 4.700 s) | **concorde** |
| C4 | `packs/tea/phases/p4/params.toml:140` | `FP_BETA_CAST_S = 5.0` | `ref/p4_actlog/beta.md` section 1, ligne 4B13 (« sim fp_beta_cast 134.4 + 5.0 = 139.4, matches ») | **concorde** |
| C5 | `packs/tea/phases/p4/params.toml:67, 100-101` | Vitesse 6.0 y/s, durée 4.0 s, marche 24 y des projections β | `ref/p4_actlog/beta.md:90`, `:205` (« CONFIRMED ») | **concorde** |
| C6 | `packs/tea/phases/p4/timeline.toml` (entrées t = 143.759, 147.6, 152.6) | Dates des mouvements libres β et du tirage | `ref/p4_actlog/beta.md:169`, `:177` | **concorde** |
| C7 | `packs/tea/phases/p4/params.toml:96-98, 102` | Murs β (`BETA_W_WALL`, `BETA_E_WALL`), `BETA_CENTER`, `BETA_ARENA_R_Y = 18.99` | `ref/p4_actlog/beta.md:178-182` | **concorde** |
| C8 | `crates/app/src/game/fx/mod.rs:63-64` | `OMEN_EARLY_END = 0.2` | Note de reverse citée (14090d530, section 11 A) | **cité, non relu** |
| C9 | `crates/app/src/game/actors/animate.rs:68-69` ; `crates/app/src/game/fx/mod.rs:59-60` | 30 images/s (TMB et AVFX) | Exporteur (`TmbFps`) | **cité, non relu** |
| C10 | `crates/app/src/game/actors/animate.rs:57-63` | Vitesses de marche 2.4 et de course 6.0, bornes de taux 0.66-2.0 | Lignes de squelette des données du jeu (reverse-31/33) | **cité, non relu** |
| C11 | `packs/tea/phases/p4/params.toml:35-53, 146-149` ; `packs/tea/phases/p2/params.toml:5-11, 89-92` ; `packs/tea/phases/p4/params.toml:14-15` | Météo, zones de prison, fin de prison 365.37, `TP_CAST_S = 42.0`, `BOSSES_TARGETABLE_DELAY = 3.0`, statuts Ordained 5 s et Final Word 10 s | Fichiers du jeu et replays cités dans les commentaires | **cité, non relu** |

Trouvailles de groupe C : 11 lignes.

## Résolu (à nettoyer, pas de valeur à corriger)

- H52 (règle de décalage de l'effet de fin vers C011) : **corrigé**. Le code suit la règle du jeu : effets et sons de fin à leurs trames, la timeline de coup commence à la trame C011 (`crates/app/src/game/fx/mod.rs:686-689`, `crates/app/src/game/audio/bank.rs:266-280`, `crates/app/src/game/audio/mod.rs:521`). Il reste la trace « H52 » dans le commentaire `fx/mod.rs:686-687`, à retirer ou garder en note historique.
- Commentaire périmé « P4:1745 status ... 30.0 » : `packs/tea/phases/p4/mechanics/beta.rhai:95`.

## Corrections faites (12/12)

- A7 corrigé : un statut de PNJ expire à sa durée dans le monde (`expire_statuses`), filtre de `view.rs` retiré (résultat identique, parité des journaux P1 à P4 inchangée). Seul statut de PNJ posé par les packs avec expiration utile : 2195 des projections β (4,0 s). `enigma_codex` du cœur (9999 s) n'expire pas en pratique, laissé tel quel (sa durée est journalisée).
- A6 corrigé : `FC_BETA_CAST_S` 35,0 → 34,7 (même cast 4B14, `beta.md:3`, `:33`, `:48`). `fate_cast_end` reste à 177,6 (non sourcé).
- A5, A1, A2, A3 : **non tranchés**, commentaires réécrits « hérité, non vérifié » avec les candidats. Les journaux ne donnent que des bornes inférieures (A5 ≥ 1,90 ; A1 ≥ 9,9 ; A2 ≥ 1,35) ; A3 : BossMod ne donne que les quadrants de parade (90° total), ce qui ne fixe pas la tolérance de visée.
- A4 : non tranché, aucun champ de fondu dans ce que `xivformats` lit ; commentaire de `animate.rs` dit quoi lire.
- B6, B (HOUSE_ARREST_S) : vérifiés contre `beta.md` (concordent). B6 n'était pas contradictoire : `beta.md:51` donne des instants relatifs à la laisse, pas des délais.

## Pistes formulées avant les corrections du 12 décembre

- A1, A2, A3 : vérifier contre un journal de replay P1 et P2 (absent de `ref/`), puis corriger la valeur ou la justifier avec une source.
- A4 : lire les champs de fondu TMB/pap, ou documenter la valeur comme approximation visible.
- A5 : porter `PRISON_R` à au moins 1.90 après contrôle sur un replay.
- A6 : vérifier que 4B14 correspond bien à `FC_BETA_CAST_S`, puis passer à 34.7.
- A7 : faire expirer les statuts PNJ dans `expire_statuses` (et corriger le test `tests.rs:271`), ou documenter la règle de parité comme écart connu.

## Films de P4 et publications de liens du 15 décembre

Les quatre comparaisons archivées de P4 sur le siège T1 signalaient encore les projections. Les deux dépouillements `ref/p4_actlog/alpha.md` et `beta.md` couvrent chacun six passages du 30 novembre. Le test `tea_p4_projection_events_match_recordings` contrôle directement la simulation sans charger les anciens journaux.

- En Alpha, les corps disparaissent en trois groupes. Un départ se situe à 90,41 s, trois à 90,87 s et quatre à 92,56 s. Le lien du joueur cesse au moment de la mort de la projection. Le dernier laser qui tue les survivants reste une déduction visuelle.
- En Bêta, l’incantation 0x4B14 dure 34,7 s. Les huit projections portent le statut 2195 pendant 4 s à partir d’environ 10 s après le début du sort. Le test vérifie l’octroi et l’expiration de chaque statut, les retraits échelonnés des acteurs et les cas où un duo reste lié. Les branches alternatives testent le comportement du simulateur, les six observations ne couvrant pas toutes les combinaisons.
- Le code de fin de film émettait une suppression de lien pour chacun des huit joueurs, y compris pour les projections déjà disparues. Cela envoyait des cibles nulles aux scripts. La fin de film détache maintenant les seuls liens restants avec leur vraie cible. Chaque lien doit avoir été créé une fois, supprimé une fois et détaché au plus tard au retrait de sa cible.
- La règle [R23](../night/user-rulings.md) donne priorité à la mesure du jeu quand un ancien enregistrement Waju diffère. Les quatre journaux restent inchangés. Leurs écarts sont déclarés dans `packs/tea/tests/oracle_divergences.toml`, par journal, acteur, événement, champ et fenêtre d’images. Le comparateur continue de signaler `approved_divergence` et rejette tout écart hors périmètre. La validation repose sur la règle générale existante, sans nouvelle validation individuelle de ces quatre journaux.

Pour reproduire la vérification, exécuter `cargo test -p xivsim-cli --test tea_pack tea_p4_projection_events_match_recordings`, puis `cargo run -p xivsim-cli -- test packs/tea` avec le dossier local `oracle`.
