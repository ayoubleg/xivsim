# Combat jouable dans l'application (`xivsim --phase N`)

Module `crates/app/src/game`. Premier jalon « ça se joue » : la logique du pack tourne dans une session solo (un hôte
et un client local sur le transport en mémoire, le même chemin que le multijoueur), et l'application dessine un monde
provisoire **à partir de la vue du client uniquement**. Aucun système de rendu ne lit la sim ; les entrées ne
deviennent que des `PlayerCommand` (et des `HostCtl` pour le temps). Écarts au design : `09-implementation-notes.md`,
section « app-game ».

## 1. Lancer

PowerShell, toujours d'abord :

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:CARGO_TARGET_DIR = "target-app"     # dossier de build séparé (ignoré par git)
cargo build --release -p xivsim-app -p xivsim-cli           # les deux ensemble (voir §6)
$app = "target-app\release\xivsim.exe"
```

```powershell
& $app --phase 1 --mech protean_1 --seat r1                  # P1 Protean 1, assis en R1
& $app --phase p2 --start wl_1 --seat mt --choice p2_nisi_initial=0
& $app --phase 4 --mech-index 2                              # spectateur (tous les sièges en bots)
& $app --full-pull --seat h1 --strat lpdu
```

Sans `--phase` ni `--full-pull`, le binaire ouvre l'accueil (`--vfx` : visionneuse VFX, `docs/tech/render-vfx.md`).

**Une fenêtre, plusieurs écrans** (`crates/app/src/shell.rs`) : l'accueil et le combat sont dans la même application.
`Screen` dit lequel est affiché ; `Goto` demande un changement (Lancer, menu Échap > accueil, session relay perdue),
appliqué entre deux images par `shell::transition` : l'écran sorti est démonté (entités qui ne sont pas dans
`Persistent`, session, ressources du combat remises à zéro, schedules `FightUpdate` / `FightPost` détruits), le suivant
construit. Les systèmes du combat se déclarent avec `app.fight_update(|| ...)` / `app.fight_post(|| ...)` : ils sont
reconstruits à chaque combat, donc aucun `Local` ne survit d'un combat au suivant. Les options de la ligne de commande
démarrent directement en combat (chemin des captures automatiques). `--input-script a,b,c` : le fichier suivant prend le
relais à chaque changement d'écran. Log : `XIVSIM_SCREEN` (entités supprimées / restantes à chaque sortie).

### Options (mêmes noms que `xivsim-cli run`, `docs/tech/cli.md`)

| Option | Effet |
|---|---|
| `--pack <dossier>` | pack (défaut `packs/tea` ; web : `../packs/tea`), sa base est cherchée à côté |
| `--phase <p1 \| 1>` | phase (id ou numéro du jeu) ; obligatoire sauf `--full-pull` |
| `--mech <clé>` / `--mech-index <n>` | une mécanique (clé, ou numéro du menu 1-based) |
| `--start <clé>` | la phase depuis ce point de départ (défaut : son premier départ) |
| `--full-pull` | le combat entier : P1 → P4 dans la même session, la fin d'une phase enchaîne la suivante (`sim-core`), la frise montre tout le combat |
| `--at <n>:<clé>` | (avec `--full-pull`) le run va jusqu'à ce point de départ de la phase n (un seek, bots sur tous les sièges) puis continue de là |
| `--strat <clé>` | strat (défaut : `default_strat` du pack) |
| `--choice clé=n` | force un choix ou un tirage caché (`_clé`), répétable |
| `--seed <n>` | graine (défaut 0, comme la cli) |
| `--seat mt\|ot\|h1\|h2\|m1\|m2\|r1\|r2` | ton siège ; absent = spectateur |
| `--speed n[/d]` | vitesse de départ de l'hôte (1/4 à 4) |
| `--lang <code>` | langue des textes (défaut `en`) |
| `--size WxH` | taille de la fenêtre (défaut 1280x720) |
| `--cam-bearing <°>` `--cam-pitch <°>` `--cam-dist <y>` `--fov <°>` | caméra de départ (cap boussole regardé, degrés sous l'horizon, distance, FOV vertical 45°) |
| `--cam-center` | la caméra tourne autour du centre de l'arène même assis (captures d'ensemble) |
| `--interp-delay <s>` | délai d'interpolation du client (défaut 1/60 s) |
| `--debug-nav` | dessine les destinations des bots et les zones d'évitement |
| `--shot <t>:<fichier.png>` | capture quand le temps de phase atteint t (répétable) ; `p<n>@<t>:<fichier>` attend la phase n d'un `--full-pull` |
| `--shot-end <fichier.png>` | capture une demi-seconde après le verdict |
| `--exit-on-end <s>` | quitte s secondes après la fin du run (après la capture de fin) |
| `--exit-after <s>` | quitte après s secondes réelles |
| `--journal <fichier>` | (natif) écrit le journal de l'hôte à la fin du run, pour `xivsim-cli journal diff` |

Lignes de journal utiles (`RUST_LOG=info`) : `XIVSIM_GAME` (pack, hash logique, requête), `XIVSIM_FRAME` (temps
d'image par seconde, coût CPU de la session et de la synchro de scène), `XIVSIM_VERDICT` et `XIVSIM_FAIL` (à la fin),
`XIVSIM_SHOT`, `XIVSIM_SUMMARY` (moyennes du run, 2 premières secondes exclues).

## 2. Commandes au clavier et à la souris

| Entrée | Effet |
|---|---|
| W A S D | déplacement relatif à la caméra (`CommandKind::Move` en coordonnées du monde) |
| les deux boutons de souris | courir en avant |
| Espace | saut (`Jump`, la sim le gère) |
| glisser avec un bouton de souris | tourner la caméra (0,002 rad/px) |
| molette | zoom de 10 % par cran, avec un pas minimal de 0,217 y, entre 0,043 et 60 y en orbite. En vol libre, règle la vitesse. |
| V | vue du dessus, nord en haut. Un second appui restaure le cadrage précédent. |
| Page précédente / suivante | changer le joueur suivi, y compris après un démarrage avec `--follow` ou `--cam-on` |
| P | pause / reprise (`HostCtl::Pause` / `Resume`) |
| `[` `]` | vitesse 1/4, 1/2, 1, 2, 4 (`SetSpeed`) |
| flèche gauche / droite | retour arrière / avance de 5 s (`SeekTo`) |
| Origine (Home) | recommencer (`Retry`) |
| Échap | quitter |

Stick gauche / droit et bouton sud d'une manette : seulement avec `--features gamepad` (non testé, voir 09).

Le personnage se tourne vers sa direction de déplacement, sauf en déplacement purement latéral où il garde
le cap de la caméra. Après relâchement, il finit de se tourner vers la dernière direction demandée.
Le client applique un lissage angulaire de 15 % par 1/60 s et envoie `CommandKind::Face` après plus de 0,5° de
variation. À la perte de focus, il envoie `Move 0` si le joueur avançait (04 §4.1).

La vue du dessus se centre sur l'arène de la phase, sauf suivi explicite d'un joueur ou cible de capture.
La distance initiale tient compte du rayon, du champ de vision et du format d'écran. Elle s'ajuste au
redimensionnement tant que le joueur ne zoome pas. Le stick droit tourne à 1,62 rad/s à pleine course,
hors vue du dessus. Ces valeurs sont des réglages du simulateur.

## 3. Ce qui est dessiné (provisoire)

Tout vient de `Client::view_at` (vue interpolée) et de la copie locale du pack (textes, thème, arène, hauteurs des
PNJ). Chaque objet suit un élément d'une liste de la vue et disparaît l'image où l'élément quitte la liste : la sim
retire déjà ce qu'une mécanique ou une phase possédait (`01` §10.4, §15.3).

- Sol de l'arène au vrai rayon, mur de la mort (anneau rouge), 8 traits de boussole (nord plus long), repères de
  `waymarks/<strat>.json` (cercles A-D, carrés 1-4, couleurs du jeu).
- Joueurs : capsules aux couleurs de rôle (gris si mort), triangle de cap au sol, étiquette (rôle, « (you) », marqueurs,
  statuts avec temps restant).
- PNJ : capsule translucide de rayon = hitbox, anneau de hitbox, pointe de cap, nom (`BNpcName` ou clé du pack),
  sort en cours et barre d'incantation.
- Télégraphes (cercle, cône, rectangle, donut) à la forme exacte, couleur du thème ; aperçus d'appât placés chaque image
  sur le joueur choisi par la sim, orientés depuis leur origine (SEQ:766-783).
- Attaches : segments ; fantôme de strat du siège local : anneau « strat ».
- Superposition de debug **temporaire** (pas l'interface finale) : phase, mécanique, temps, vitesse / pause, siège,
  graine, choix du run avec leurs libellés, liste des fails, liste du groupe avec statuts, touches ; verdict en haut à
  droite. Tous les textes passent par des clés (`crates/app/locales/en.ftl`, textes du pack).

Repère : coordonnées du jeu centrées sur (100, 100) ; Bevy = jeu − centre, sans miroir : +X = est, −Z = nord, +Y haut
(`shapes.rs`, testé). Vérifié sur les captures avec les repères LPDU (A nord, B nord-est, C sud, D ouest).

## 4. Navigateur (WebGPU)

```powershell
cargo build -p xivsim-app --profile wasm-release --target wasm32-unknown-unknown
wasm-bindgen --out-dir web\pkg --out-name xivsim --target web --no-typescript --remove-name-section --remove-producers-section target-app\wasm32-unknown-unknown\wasm-release\xivsim.wasm
& $cli pack manifest packs\tea ; & $cli pack manifest packs\common    # listes de fichiers logiques (ignorées par git)
python -m http.server 8765 --bind 127.0.0.1 --directory .              # racine = le dépôt
```

Puis `http://127.0.0.1:8765/web/?phase=1&mech=protean_1&seat=r1`. Les paramètres d'URL sont les options sans les
tirets (`choice=p1_tornado1=5`, répétable ; `shot=69.1:a.png` ; `exit-on-end=1`). Le pack est téléchargé par
`xivsim_pack::remote` : `packs/tea/manifest.json` puis chaque fichier logique (taille et SHA-256 vérifiés), puis la
base `packs/common` ; aucun fichier du jeu n'est demandé.

Test automatique : `web/game_check.mjs` (Playwright hors dépôt, `PLAYWRIGHT_DIR`) ouvre la page dans Chromium,
recopie la console, prend une capture de la page à chaque ligne `XIVSIM_SHOT` du jeu et s'arrête sur `XIVSIM_SUMMARY`.

## 5. Preuves (mesuré le 02/12/2026, Ryzen 9 5950X + RTX 3090, Vulkan natif, Chromium 159 WebGPU)

Siège R1 assis et immobile (aucune entrée), graine 0, choix tirés. Mêmes entrées passées à
`xivsim-cli run packs\tea --phase N --mech X --seat r1 --seed 0` (option `--seat` ajoutée à la cli pour ça : même
chemin de session, le client local s'assoit et n'envoie rien). Binaires construits ensemble.

| Mécanique | Verdict cli (`END`) | Verdict à l'écran (natif) | Journal app vs cli | Verdict web |
|---|---|---|---|---|
| P1 Protean 1 | Mechanic over: 8 error(s). | idem, 8 fails listés identiques | `identical` | idem |
| P2 Limit Cut | Mechanic over: 3 error(s). | idem (4 lignes listées, dont le mur) | `identical` | idem |
| P3 Wormhole | Mechanic over: 8 error(s). | idem (10 lignes listées) | `identical` | idem |
| P4 Optical Sight | Mechanic over: 5 error(s). | idem | `identical` | idem |

« Journal app vs cli » : `--journal` de l'application contre `--journal` de la cli, `xivsim-cli journal diff`
(chaque image, chaque événement, positions à 0 près). Captures : `captures\app\<cas>_<t>.png`, `_end.png` (natif) et
`captures\app\web\web_<cas>_<t>.png` (navigateur) ; journaux : `captures\app\<cas>.log`, `captures\app\web\<cas>.log`.

Chemin des entrées vérifié avec `--auto-run 64:66` (P1, caméra au nord) : l'hôte journalise `Move (0, -1)` et
`Face 0` au tick 61 puis `Move 0` au tick 183, R1 court au nord jusqu'au mur (capture `captures\app\autorun_066.png`).

Repère vérifié sur les captures : repères LPDU A en haut (nord), B en haut à droite, C en bas, D à gauche, 1 et 2 à
l'est du centre, trait de boussole nord plus long ; caméra regardant le nord, l'est est à droite (pas de miroir).

### Temps d'image (8 joueurs, PNJ, télégraphes de la mécanique en cours)

| Où | Taille | Moyenne sur le run | Session (hôte + client) | Synchro de scène |
|---|---|---|---|---|
| natif, P1 Protean 1 | 1600x900 | 1,9 à 2,8 ms | 0,05 à 0,08 ms | 0,02 à 0,03 ms |
| natif, P2 Limit Cut (vitesse 2) | 1600x900 | 3,1 à 3,2 ms | 0,12 ms | 0,04 ms |
| natif, P3 Wormhole (vitesse 2) | 1600x900 | 3,3 à 6,4 ms | 0,16 à 0,32 ms | 0,04 à 0,05 ms |
| natif, P4 Optical Sight | 1600x900 | 2,2 à 2,9 ms | 0,10 à 0,14 ms | 0,02 à 0,03 ms |
| natif, P1 / P3 / P4 (vitesse 2, une compilation tournait en parallèle) | 1920x1080 | 5,3 / 3,6 / 3,4 ms | 0,17 à 0,28 ms | 0,03 à 0,05 ms |
| Chromium headless, les 4 cas | 1600x900 | médiane des secondes 17,0 à 18,1 ms (min 14,1) | 0,3 à 0,4 ms | ≤ 0,1 ms |

Le natif est limité par le reste du moteur (Bevy, UI), pas par la session ni la synchro (< 0,4 ms à elles deux). Le
navigateur tourne autour de 60 images/s comme la scène vide de la phase 0 (11,9 à 12,6 ms) plus ≈ 5 ms. Le
téléchargement du pack (112 fichiers logiques, deux couches) et le montage prennent ≈ 2 s au démarrage (image
maximale 570 à 620 ms pendant ce temps).

## 6. Pièges

- Construire `xivsim-cli` et `xivsim` **ensemble** avant de comparer : un binaire construit avant un commit d'un autre
  agent donne un autre run (vu : 4 fails contre 3 sur P2 Limit Cut).
- L'hôte de l'application n'écrit pas les champs d'en-tête que remplit la cli (mécanique, libellés) : pour
  `journal diff`, recopier la première ligne du journal de la cli.
- Une distance de capture `--cam-dist` supérieure à 60 y reste accessible avec la molette. La distance doit
  être positive et le champ vertical `--fov` strictement compris entre 0° et 180°.
- La police par défaut de Bevy n'a pas certains caractères des libellés du pack (flèches) : ils s'affichent en carré
  (vu sur les libellés de choix P3). Sujet de l'interface finale (polices embarquées, `06` §7).
- Régénérer `packs/*/manifest.json` (`xivsim-cli pack manifest`) après toute modification du pack, sinon le
  navigateur refuse le fichier modifié (SHA-256).
- Une grande hitbox (Perfect Alexander, 10,8 y) donne une capsule translucide qui couvre la moitié de l'arène : c'est la
  règle « capsule à l'échelle de la hitbox » de ce jalon, pas un bug.

## 7. Ce qui manque

Icônes de statuts et de marqueurs (texte à la place), modèles et décor du jeu, VFX, sélection de cible, Sprint /
Arm's Length / Dash au clavier, manette non testée sur matériel, interface finale.
