# skinfit : mettre un modèle 3D sur le squelette d'une race du jeu

Exécutable Rust autonome en ligne de commande (pas de Bevy, pas de GPU, pas de fenêtre, rien à installer d'autre).
Il prend un personnage 3D quelconque et produit un dossier `players/<nom>/` que le simulateur sait charger et animer :
le squelette du fichier produit est **exactement** celui de la race choisie (mêmes noms d'os, même hiérarchie, même
pose de repos), donc les `.pap` de la race jouent dessus sans retouche.

Côté moteur (matériau générique, fait ; ce qui reste) : `docs/tech/skinfit.md`.

## Les trois choix d'un skin : race, classe, arme

```
skinfit --input perso.pmx --race c0201 --skeleton <export de la race>.glb --job BRD --weapon arc.pmx --out sortie/perso
```

* **Race** (`--race` + `--skeleton`) : ne sert qu'à choisir la hiérarchie d'os et le jeu d'animations (les clips jouent des
  ROTATIONS dans les axes de cet os). **Elle ne change ni la taille ni les proportions du modèle** (voir plus bas).
* **Classe** (`--job`, abréviation : `WAR GNB DRK DRG SAM VPR BRD MCH RDM PCT AST SGE`, table dans `src/jobs.rs`) : dossier
  d'animations arme sortie, type d'attache de l'arme, siège conseillé du groupe par défaut. Écrit dans `index-snippet.toml`
  (`job`, `weapon_sets`, `anim_folder`, `pap_battle_fallback`) et `report.json` (`class`). Une classe hors table :
  `--weapon-set <n>` (un numéro de modèle d'arme de la classe, son type choisit l'attache) et `--anim-folder bt_xxx_emp`.
  Les clips des 12 classes de la table sont dans le pack commun (`resident/idle`, `move_a`, `move_b` : ce que le sim joue pour ses joueurs par défaut, voir
  `docs/tech/skinfit.md` 4 bis ; la mort est celle de la race). Pour une classe hors table, ou si le pack n'a pas les clips, ils sont listés en commentaire
  du snippet : les copier du jeu avec `collect raw` (`docs/tech/collect.md`), sinon le skin joue les clips de base de la race.
* **Arme** (`--weapon <modèle>`, facultative) : un objet rigide (PMX / GLB sans squelette humanoïde) devient l'arme du skin :
  un seul os `n_root_1` sous l'os de rangement, maillage nommé `w<set>b0001_n` ; le sim le pose dans la main par la table
  d'attache du jeu (même mécanisme que les armes du jeu : rangée / sortie). Réglages : `--weapon-length` (plus long côté, en
  unités d'arme du jeu ; valeurs par classe mesurées sur les armes du jeu, `src/jobs.rs`), `--weapon-scale`, `--weapon-rot x,y,z` (degrés, après
  l'alignement automatique : plus long côté sur +Y, deuxième sur +X, le plus court sur +Z, comme les armes du jeu),
  `--weapon-offset x,y,z`, `--weapon-grip 0..1` (où la main tient l'arme sur sa longueur). Tout est dans `report.json`
  (`weapon`). Sans `--input` : l'arme seule sur le squelette de la race (sert à la regarder). Pour joindre une arme après coup
  à un skin existant : relancer la conversion du personnage avec `--weapon` (rapide, mêmes `--overrides`).

## Taille et proportions : le modèle ne change pas (défaut)

Le maillage garde sa géométrie d'origine, à une conversion d'unités uniforme près (PMX : 1 unité MMD = 8 cm ; glTF / VRM :
mètres ; `scale` des corrections s'y multiplie). Aucun sommet n'est déplacé pour coller à la race. C'est le SQUELETTE qui
s'adapte : mêmes noms, hiérarchie et rotations que la race, mais les longueurs d'os sont celles du modèle (chaque os apparié
est posé à la distance où est l'articulation du modèle de son ancêtre apparié, dans la direction de la race ; les autres os
gardent les décalages de la race mis à l'échelle de leur ancêtre). Une pose de repos différente (T / A) est absorbée par des
rotations de liaison (matrices de liaison inverses), pas par les sommets. Le sim reconnaît ces skins à l'os-témoin
`xivsim_keep_proportions` et met à l'échelle les translations des clips sur les longueurs du modèle (hanches comprises).
`--fit-to-race` (ou `"fit_to_race": true` dans les corrections) rétablit l'ancien comportement (le maillage est mis à la taille
et déformé aux proportions de la race ; `length_scale`, `thickness_scale`, `bone_offset` ne servent que dans ce mode).

Preuve : `review/overlay_front.png` et `overlay_side.png` superposent la silhouette du modèle source (rouge) et le skin converti
au repos sans animation (bleu ; gris = confondus) ; `report.json` donne `silhouette_check` (IoU, hauteur source et convertie).
Ce qui diffère légitimement : les bras d'un modèle en T ramenés à la pose de repos de la race (utiliser la version en pose A du
modèle quand elle existe), et un à deux centimètres de décalage entre l'articulation du modèle et celle du squelette adapté.

## Pour qui

L'automatique donne un résultat correct sur les modèles « normaux » (MMD standard, VRoid / VRM, Mixamo, Unreal), pas
sur tous. **Ce mode itératif est destiné à une IA (ou à un humain patient) qui boucle sur le modèle** : lancer, lire le
rapport et les images de contrôle, écrire des corrections, relancer. Rien n'est jamais « fini » sans avoir regardé
`review/*.png` et `report.json`.

## Lancer

```
cargo run -p xivsim-skinfit --release -- --input perso.pmx --race c0801 --skeleton <export joueur de la race>.glb --out sortie/perso
```

| Option | Rôle |
|---|---|
| `--input` | `.pmx` (MMD 2.0 / 2.1), `.glb` / `.gltf`, `.vrm` (0.x et 1.0). **FBX : non pris en charge**, le convertir en glTF avant (n'importe quel convertisseur ou logiciel 3D). PMD : convertir en PMX. |
| `--race` | code de race du jeu (`c0101`, `c0801`, `c1601`...), écrit dans le blob et l'extrait d'index. Le choix réel de la race est celui du squelette ci-dessous. |
| `--skeleton` | **glTF / GLB d'un joueur exporté de cette race** (export Meddle, p. ex. un des dossiers `packs/common/players/<siège>/`). L'outil lit les articulations de sa plus grande peau (noms, hiérarchie, matrices de repos) ; rien du jeu n'est copié dans le dépôt, l'utilisateur donne le chemin. Un `.sklb` n'est pas lu (le glTF de la race suffit et donne la pose de repos telle que le sim la voit). |
| `--out` | dossier de sortie (créé). |
| `--name` | nom de fichier de sortie (défaut : nom du fichier d'entrée). |
| `--overrides` | fichier de corrections JSON (plus bas). |
| `--no-render` | pas d'images de contrôle. |
| `--allow-sharing` | écrit `"SharingAllowed": true` dans `<Nom>_blob.json` (`docs/tech/skin-share.md` 11.5) : le skin peut être envoyé aux autres joueurs d'une session. **Faux par défaut** (le skin reste local). **Vérifier d'abord que la licence du modèle autorise la redistribution** (et la modification : une conversion en est une). |

Sortie : `<Nom>.glb`, `<Nom>_blob.json`, `cache/skinfit/<Nom>/tex*.png`, `index-snippet.toml`, `report.json`,
`review/{front,side,back,pose_arms_front,pose_step_side}.png`.

Le moteur gère le matériau générique (`ShaderPackage == "xivsim_generic"`, `docs/tech/skinfit.md`) : le personnage s'affiche
avec ses couleurs et suit les animations de la race.

### Personnage d'essai (sans modèle tiers)

```
skinfit demo --out essai/boxman.glb        # ou .vrm ou .pmx (le PMX écrit aussi boxman_palette.png à côté)
```

Écrit un bonhomme en boîtes (noms d'os MMD, A-pose, une texture de palette) : entrée de secours pour tout essayer de bout en bout.

### Commande à lancer avec un vrai modèle (à faire par l'utilisateur)

```
cargo run -p xivsim-skinfit --release -- --input <ton_modele.pmx|.vrm|.glb> --race c0801 --skeleton packs/common/players/r1/r1.glb --out <dossier>/mon_perso --name MonPerso
```

(`r1` est une Miqo'te `c0801` ; pour une autre race, prendre le dossier de joueur de cette race et son code : `mt` = `c1601`,
`ot` / `h1` / `r2` = `c1401`, `h2` = `c0301`, `m1` = `c0201`, `m2` = `c0101` ; les codes sont dans `packs/common/game/index.toml`.)
Puis regarder `<dossier>/mon_perso/review/*.png` et `report.json`, corriger par `--overrides` (plus bas) jusqu'à un rapport propre.

### Le voir dans le sim

1. Dans un pack (le tien ou un pack temporaire qui a `base = "common"` et un dossier frère `common`), copier le dossier de sortie en
   `players/monperso/` (le nom est celui de `--name`, en minuscules) ;
2. coller `index-snippet.toml` dans `game/index.toml` de ce pack ;
3. `party.toml` du pack : `[role.r1]` puis `player = "monperso"` (n'importe quel siège `t1 t2 h1 h2 m1 m2 r1 r2`) ;
4. visionneuse : `xivsim --model r1 --pack <pack> --anim-t 0 --cam-dist 4 --look-y 0.9` (touches souris pour tourner ; `--anim cbnm_02f_lp0 --anim-t 0.3`
   pour la course), ou combat : `xivsim --pack <pack> --phase 1 --seed 7 --cam-on r1` (le personnage remplace le siège `r1` ; les 7 autres sont des bots).

L'index n'a ni `weapon_sets` ni `anim_folder` : pas d'arme, animations de base de la race (repos, marche, course, mort), pas de lignes de combat dédiées
(vérifié sans plantage, `docs/tech/skinfit.md` section 4).

## Ce que fait l'outil

1. **Lecture** : glTF / GLB / VRM (peaux, matériaux, images), PMX (lecteur écrit d'après la description publique du
   format ; l'axe Z est inversé pour passer de la main gauche de MMD à la main droite de glTF).
2. **Appariement des os** : d'abord les noms que le fichier donne lui-même (humanoïde VRM), puis une table de noms (MMD
   japonais et anglais, VRoid, Mixamo, Unreal), puis, pour les os du corps restés sans correspondance, la position
   (confiance basse, signalée). Plusieurs os peuvent viser le même os du jeu (os « D » de MMD) ; un seul est le principal.
(Les étapes 3 à 5 décrivent le mode `--fit-to-race`. Par défaut, voir « Taille et proportions » plus haut : échelle d'unité
uniforme, aucun sommet déplacé, squelette adapté au modèle, pose corrigée par les matrices de liaison.)

3. **Normalisation** : orientation (de la paire gauche / droite : le modèle est tourné pour regarder +Z, sa gauche sur +X),
   échelle (hauteur de la tête du modèle sur celle de la race, pieds au sol), hanches placées sur celles de la race.
4. **Alignement de pose** : chaque os apparié reçoit une matrice qui pose sa tête sur celle de l'os du jeu, tourne sa
   direction vers l'articulation suivante sur celle du jeu et l'étire à la longueur du jeu. Le maillage est déformé par
   skinning avec ses propres poids : T-pose, A-pose et proportions différentes se résorbent sans trou aux articulations
   (la torsion autour de l'axe de l'os n'est pas corrigée).
5. **Report des poids** : poids sur les os du jeu ; un os sans équivalent (cheveux, jupe, accessoires) va à son plus proche
   ancêtre apparié (à défaut, à l'os apparié le plus proche). Quatre influences au plus, normalisées ; un sommet sans poids
   va à l'os apparié le plus proche (compté dans le rapport).
6. **Export** : GLB avec les os de la race (translation / rotation / échelle d'origine, matrices de liaison inverses
   exactes), textures en PNG, matériau générique (`ShaderPackage = xivsim_generic`).

Non traité : morphs (expressions), physique des cheveux / jupes (ces os suivent la tête / le bassin), visage animé,
armes, doigts autres que les deux premières phalanges, torsion des membres.

## Sur de vrais PMX (essai du 09/12/2026, MMD « Madoka » et « Mami », armes japonaises)

Marche tel quel : PMX 2.0 (UTF-16), index de taille variable, textures du dossier du modèle (noms de dossiers en mojibake
compris), noms d'os japonais (センター, 上半身, 首, 頭, 腕, ひじ, 手首, doigts, os « D »), échelle (0,08), axe Z, double face,
alpha. Corrigé : matériaux d'alpha 0 (larmes, joues, yeux en plus : montrés par des morphs seulement) non exportés ; fichier
vide ou tronqué = message clair ; PMX sans os (armes) = un os racine ; l'appariement par position se fait à la taille de la
race (sinon un os de cheveux devenait « buste » quand le modèle garde sa taille). Reste faux / non traité : morphs
(expressions : le visage est celui du repos), physique des cheveux, jupe et rubans (ils suivent l'os apparié le plus proche),
torsion des membres, sphères `.sph` et toon (ignorés : éclairage du sim), contours.

**Conditions d'usage lues dans les readme** (à respecter avant tout partage) : personnages Madoka et Mami (même auteur) :
ni portage vers un autre format, ni modification, ni redistribution (« ne pas porter vers un autre format », « ne pas éditer »,
« ne pas redistribuer »), pas d'usage R18 ; crédit obligatoire : donc rester en usage privé local, ne pas les envoyer en multi.
Armes de Mami (auteur : いとしいさかな) : usage et modification libres hors commerce, redistribution non modifiée et usage
commercial exclus, redistribution modifiée permise avec le nom de l'auteur et l'adresse d'origine dans un readme.

## La boucle d'itération

1. Lancer l'outil. Lire la ligne de résumé, puis `report.json`.
2. Regarder `review/front.png`, `side.png`, `back.png` (silhouette texturée, squelette du jeu en vert pour les os
   appariés, en bleu pour les autres), puis les deux poses de test (`pose_arms_front.png`, `pose_step_side.png`) :
   le maillage est skinné avec les os du jeu, comme le sim le fera avec un clip. Déchirures aux épaules / hanches,
   jupe qui traverse les jambes, mains au mauvais endroit se voient là.
3. Écrire ou modifier `corrections.json` d'après ce qui est faux.
4. Relancer avec `--overrides corrections.json` (même `--out`), recommencer jusqu'à ce que le rapport soit propre et que
   les rendus soient bons.

### `report.json`

| Clé | Contenu |
|---|---|
| `matched` | `source`, `game`, `slot`, `confidence` (0 à 1), `how` (`humanoid`, `name`, `alias`, `position`, `override`), `primary` |
| `unmatched_source` | os source sans équivalent : `weighted_vertices` (combien de sommets ils portent), `attached_to` (l'os du jeu qui reçoit leurs poids) |
| `missing_game_slots` | os du jeu qu'aucun os source n'a pu viser (doigts, orteils, épaules : à corriger par `map` si le modèle les a) |
| `proportions` | par segment : longueur source normalisée, longueur du jeu, `ratio`, étirement appliqué (un `ratio` loin de 1 = membre trop long / court : à ajuster) |
| `normalisation` | `facing_deg`, `scale`, `offset`, hauteur source |
| `result` | boîte et hauteur du résultat, hauteur de la tête du jeu |
| `meshes` | par maillage : sommets, triangles, `unweighted_vertices`, `vertices_over_4_influences` |
| `unweighted_vertices` | total des sommets sans poids |
| `feet` | contrôle des pieds par côté : angle cheville -> orteil de la source, du converti et de la race (`pitch_down_deg`, `heading_deg`), `angle_change_deg`, hauteur de la semelle source / convertie, hauteur de la cheville ; `ankle_gap_*` : écart des chevilles (source / squelette) |
| `warnings` | tout ce que l'outil a deviné ou ignoré (lire en entier) |

### `corrections.json` (toutes les clés sont facultatives, `_xxx` = commentaire libre)

```json
{
  "map": { "Hair_front": "j_kami_a", "Skirt_root": null },
  "facing_deg": 180,
  "scale": 1.05,
  "offset": [0, 0.02, 0],
  "length_scale": { "j_ude_a_l": 1.1 },
  "thickness_scale": { "j_asi_a_l": 0.9 },
  "bone_offset": { "j_kao": [0, 0.01, 0] },
  "exclude_meshes": ["Mesh_a_retirer"],
  "name": "NomDeSortie"
}
```

* `map` : forcer un os source (nom japonais ou anglais) sur un os du jeu, n'importe lequel du squelette de référence
  (os de jupe, d'oreille, de queue...). `null` supprime l'appariement automatique (l'os suit alors son ancêtre).
* `facing_deg` : rotation autour de Y si l'orientation automatique est fausse (modèle sans paire gauche / droite appariée).
* `scale`, `offset` : facteur multiplicatif sur l'échelle automatique, décalage (m) après placement.
* `length_scale`, `thickness_scale` : par os du jeu, étirement le long de l'os / épaisseur autour de lui (en plus de
  l'étirement automatique).
* `bone_offset` : décale la tête d'un os du jeu pour son maillage (m).
* `exclude_meshes` : noms de maillages à ne pas exporter (ombres, contours, lunettes cassées...).

## Cas typiques

* **Pas d'os apparié du tout** : `map` pour au moins la hanche, la tête, les bras et les jambes.
* **Modèle de dos ou de côté** : lire `facing_deg` dans le rapport, le forcer.
* **Jupe ou cheveux qui bougent avec les jambes** : `map` ces os sur `j_sk_*` / `j_kami_*`, ou `null` pour qu'ils
  suivent le bassin / la tête ; vérifier sur `pose_step_side.png`.
* **Modèle MMD avec os « D »** : ils sont rattachés à l'os du jeu de leur os de base (score 0,8) ; rien à faire.

## Tests

`cargo test -p xivsim-skinfit` (dossier cible `target-t4` avec `CARGO_TARGET_DIR`) : table de noms, corrections, rapport,
puis de bout en bout sur un bonhomme en boîtes (noms MMD en mémoire, en octets PMX, et en VRM) ajusté à un squelette de
jeu synthétique. Aucun modèle tiers dans le dépôt. Test facultatif sur un vrai squelette : variable
`SKINFIT_TEST_SKELETON` = chemin d'un glTF de joueur, les rendus vont sous `CARGO_TARGET_TMPDIR`.
