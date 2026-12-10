# skinfit : modèles non-FFXIV dans le sim (format cible et ajout moteur)

Outil : `tools/skinfit/` (voir son `README.md`). Il produit un dossier de joueur au format Meddle réduit ; ce document dit
ce que le chargeur de joueurs accepte, la spécification du matériau générique, et ce qui a été vérifié (section 4).
**État (09/12/2026)** : matériau générique fait (natif ; WGSL commun au web, `cargo check` wasm fait) ; `skinfit demo` écrit le bonhomme d'essai
en GLB / VRM / PMX ; chaîne vérifiée de bout en bout sur ce bonhomme. Reste : un vrai modèle tiers (aucun sur la machine, rien téléchargé),
voir section 5.

## 1. Ce que le chargeur de joueurs accepte aujourd'hui (`crates/render/src/model/meddle.rs`, lecture du code)

Entrée : `players/<dossier>/` + entrée d'index `[player."<id>"]` (`folder`, `race`, `gender_race`, `source`, champs
d'arme / d'animation facultatifs).

* `<Nom>_blob.json` : **obligatoire** (le chargeur échoue sans lui), mais tolérant : toute clé absente prend sa valeur par
  défaut (`BlobCharacter::from_json`). Lu : `Skeleton.Transform.Scale[0]` (échelle du modèle, 1 par défaut), couleurs de
  personnalisation, tables de couleur des matériaux. `{}` suffit ; l'outil écrit `GenderRace`, `Skeleton.Transform`,
  `Models: []`, `Attaches: []`.
* `<Nom>.glb` : glTF 2.0 binaire, joints d'une ou plusieurs peaux. Chaque nœud de joint devient une articulation du modèle,
  **repos = matrice monde du nœud**, matrice de liaison = `inverseBindMatrices` de la peau. Les articulations sont liées
  **par nom** aux os des `.sklb` de la race pour l'animation (`docs/tech/animation.md`) : les os que les `.pap` ne pilotent
  pas gardent le repos du modèle. Repère = espace modèle du jeu (Y en haut, avant +Z, yalms, gauche = +X), aucun axe changé.
* Maillages : tout nœud avec `mesh`, primitives triangles ; attributs lus : `POSITION`, `NORMAL`, `TANGENT`, `COLOR_0`,
  `TEXCOORD_0/1`, `JOINTS_0`, `WEIGHTS_0` (absents : normale haut, tangente nulle, couleur 1, `uv1 = uv0`).
* Matériaux : `extras.ShaderPackage` choisit la formule : `skin`, `hair`, `iris`, `charactertattoo`, `characterocclusion`,
  `charactertransparency` / `characterglass`, `characterlegacy` / `character`. **Tout autre nom -> `ShaderKind::Flat`, gris
  uni** avec une note. Textures lues dans `<dossier>/cache/<chemin>` à partir de `extras.g_SamplerDiffuse_PngCachePath`,
  `g_SamplerNormal_PngCachePath`, `g_SamplerMask_PngCachePath`, `g_SamplerIndex_PngCachePath`, `Decal_PngCachePath`
  (PNG, séparateurs `\` ou `/`) ; lecture de `g_AlphaThreshold`.

Avant l'ajout de la section 2, un export de skinfit s'affichait en gris uni (`Flat`). Désormais `xivsim_generic` est reconnu.
L'outil n'émet que `folder`, `race`, `gender_race`, `source` dans l'index : le comportement sans `weapon_sets` / `anim_folder`
est vérifié (section 4).

## 2. Matériau générique (fait : `meddle.rs` `material()`, `material.rs`, `xiv_model.wesl`)

Pas de nouveau type de matériau Bevy : un `ShaderKind::Generic` de plus dans `xiv_model.wesl`.

**Détection** (`meddle.rs`, `material()`) : `ex_text(ex, "ShaderPackage") == "xivsim_generic"` -> `ShaderKind::Generic`.

**Champs lus** (`extras` du matériau glTF, écrits par skinfit) :

| Clé | Type | Sens |
|---|---|---|
| `BaseColorFactor` | `[r, g, b, a]` linéaire | multiplie la texture de base (repli : `pbrMetallicRoughness.baseColorFactor`) |
| `g_SamplerDiffuse_PngCachePath` | chemin sous `cache/` | texture de base, **sRGB**, emplacement 0 (déjà chargé par le code existant) |
| `g_SamplerNormal_PngCachePath` | idem | normale tangente, **linéaire**, convention glTF (Y vers le haut), emplacement 1 ; absente = normale du sommet |
| `AlphaMode` | `OPAQUE` / `MASK` / `BLEND` | `Opaque` / `Test` / `Blend` (`AlphaKind`) |
| `AlphaCutoff`, `g_AlphaThreshold[0]` | f32 | seuil de `MASK` (0,5 par défaut) |
| `RenderBackfaces` | bool | double face : `cull_back = !RenderBackfaces` |
| `IsTransparent` | bool | redondant avec `AlphaMode == BLEND` |

Les emplacements 2 à 4 restent vides. Pas de table de couleur : les 32 lignes de l'uniforme ne sont pas lues.

**Uniforme** : un `Vec4` `generic_color` (= `BaseColorFactor`) dans `XivMaterialUniform`.

**Formule** (fragment) :

* albédo = `decode_srgb(base.rgb) * generic_color.rgb` (même décodage que les textures de peau) ; `a = base.a * generic_color.a` ;
  `MASK` : rejet si `a < cutoff` ; `BLEND` : alpha = `a`.
* normale : `TANGENT` est absent des exports (le chargeur le met à zéro) : repère tangent tiré des dérivées d'écran de la
  position et de l'UV (`dpdx` / `dpdy`), `N = normalize(TBN * (2 n.rgb - 1))` ; sans texture, normale du sommet.
* éclairage : `ModelLighting` existant (directionnelle + lumière caméra + ambiant SH L1) ; diffus Lambert
  `albédo * (ambiant * 1 + sum(L . N * E))`, spéculaire de Blinn faible (F0 0,04, rugosité 0,6), pas d'émissif, pas de
  table de couleur. Sortie linéaire comme les autres formules (gamma et tone map viennent après).
* sommets : `COLOR_0` absent = 1, ignoré par cette formule.

Écart à la spécification, à savoir : le seuil de `MASK` est `AlphaCutoff`, sinon `g_AlphaThreshold[0]`, sinon 0,5, rangé dans `mode.z` (lu aussi par
`AlphaMode::Mask` de Bevy) ; `IsTransparent` seul (sans `AlphaMode`) donne `Blend`. Spéculaire : Blinn d'exposant 24 x 0,02 (F0 0,04 x 0,5), valeurs
choisies, pas tirées d'un fichier du jeu. La bitangente tirée des dérivées suit le sens `v` décroissant (UV glTF vers le bas, vert de la normale vers le
haut) : **non vérifié à l'œil**, le bonhomme d'essai n'a pas de normale.

## 3. Limites connues de la sortie de skinfit (indépendantes du moteur)

Pas de morphs / visage animé, pas de physique de cheveux et de jupes, pas d'arme attachée (`Attaches: []`), peau
(`skin.shpk`) et table de teintes absentes : le personnage garde les couleurs de ses textures. Les os de la race sans
équivalent dans le modèle (visage, armures, os `n_*`) sont dans le fichier, sans poids ; les clips les pilotent sans effet.

## 4. Vérifié (09/12/2026, bonhomme en boîtes, squelette de `packs/common/players/r1`, race `c0801`)

Chaîne : `skinfit demo --out x.glb|.vrm|.pmx` (les trois se relisent et s'ajustent : test `demo_character_reads_back_in_every_format`), puis
`skinfit --input boxman.glb --race c0801 --skeleton r1.glb` (23 os appariés, 0 sommet sans poids, 0 avertissement), dossier copié dans un
pack temporaire (couche de combat `tea` copiée dans le dossier temporaire avec `players/boxman`, entrée d'index et `party.toml` `[role.r1] player = "boxman"` ; aucun fichier de `packs/` touché).
Exe de debug optimisé (`target-t4`).

* **Joueur normal inchangé** : visionneuse `--model r1 --pack packs/tea --anim-t 0 --size 800x900`, exe d'avant (fichiers de rendu des modèles remis à
  l'état du dernier commit) contre exe d'après : PNG identiques octet pour octet (`cmp`).
* **Visionneuse** : le bonhomme s'affiche avec les couleurs de sa texture (peau, bleu, gris, brun, jaune, blanc, noir) et suit les clips de la race :
  repos (`cbnm_id0`), course (`cbnm_02f_lp0`, t = 0,3 s) et mort (`cbbm_pc_ded`, t = 1,2 s) donnent trois poses distinctes. 188 os sur 188 pilotés.
* **Combat** (phase 1 de TEA, 8 bots en spectateur, `--cam-on r1`, captures à 8 s et 22 s de phase) : il remplace le siège `r1`, debout avec le groupe à 8 s ;
  à 22 s la caméra est occupée par un boss et il n'est pas lisible (rien d'autre à signaler). Aucun avertissement ni plantage au journal.
* **Sans `weapon_sets` ni `anim_folder`** : rien ne plante ; pas d'arme tenue ; le journal dit « battle rows -> idle - walk - ... » : le personnage joue les clips
  de base de la race (`resident`) et n'a pas les lignes de combat avec arme tirée. 16 clips lus contre 32 pour l'export complet.
* **Défauts vus** : les manches (boîtes épaisses) ressortent en ailes dans la pose de repos de la race, bras plus écartés que ceux d'un vrai personnage ;
  c'est la forme du bonhomme (boîtes rigides), pas le moteur. Normales par texture et alpha (`MASK` / `BLEND`) non exercés (le bonhomme n'en a pas).

## 4 bis. Vrai modèle, classe, arme, proportions (09/12/2026, MMD « Madoka » barde, « Mami » machiniste)

* **Mode par défaut = le modèle garde sa taille** : sommets inchangés (échelle d'unité uniforme : PMX 0,08 m par unité), squelette
  de la race aux longueurs d'os du modèle (même hiérarchie, mêmes rotations), pose A / T corrigée par les matrices de liaison.
  **Côté sim** (2 fichiers, `crates/anim/src/lib.rs` `Clip::keep_reference_lengths`, `crates/app/src/game/actors/animate.rs` `build`) :
  le chargeur rebasait déjà la référence du squelette sur le repos des articulations du glTF (`rebase_reference`) ; mais les clips
  de la race réécrivaient ses translations (cou long, jambes étirées). Un skin portant l'os-témoin `xivsim_keep_proportions`
  fait mettre à l'échelle les translations de chaque piste (rapport longueur d'os du modèle / longueur d'os de la race, hanches
  comprises ; composé avec le recalage des paps empruntés à c0101). Les skins sans témoin sont inchangés.
* **Classe et arme** : `--job` écrit `job`, `anim_folder`, `pap_battle_fallback`, et avec `--weapon` `weapon_sets` dans l'entrée d'index ;
  l'arme est un skin d'arme du glTF (os `n_root_1`, maillage `w<set>b0001_n`) que le sim pose comme celles du jeu, sans code nouveau
  (`drawn_weapon_drive`). Vérifié : arc (set 601, type `2bw`, main gauche, tenu vertical) et fusil (set 2001, type `2gn`, main droite,
  canon vers le bas comme le fusil du machiniste du jeu à côté, mêmes vérifications en combat, 8 bots, siège posé). Les clips de
  barde (`bt_2bw_emp`) ont été copiés du jeu dans un pack temporaire avec `collect raw` : ils ne sont pas dans `packs/common`.
* **Éclairage** : la formule générique ajoutait l'ambiante à pleine valeur (les personnages du jeu : 0,6) ; alignée (`xiv_model.wesl`,
  une ligne, non commitée car le fichier porte des changements d'un autre chantier).
* **Proportions vérifiées** : `silhouette_check` de `report.json` : Madoka (A) hauteur source 1,487 m, convertie 1,532 m, IoU 0,87
  de face / 0,81 de profil ; Mami (A) 1,615 m / 1,624 m, IoU 0,84 / 0,78. Les écarts : bras ramenés à la pose de repos de la race,
  tête 1 à 4 cm plus haute (rotation de liaison du cou), jambes à 1 ou 2 cm de leur place.
* **Pieds déchirés en course : cause trouvée et corrigée (09/12/2026, deuxième passe)**. Mesuré sur Madoka et Mami avec la visionneuse (`--anim cbnm_02f_lp0`,
  gros plans de profil) : le pied levé étirait des rubans de maillage entre la jambe et la chaussure. Deux défauts, tous deux généraux :
  1. **Le tibia était lié à `j_asi_b`** (le genou, 6 cm de long) alors que le pied pend de `j_asi_c` et que les clips plient la jambe là ;
     mesuré sur les joueurs par défaut, les sommets du tibia du jeu sont pondérés sur `j_asi_c` (645 contre 19). Le slot `lower_leg` vise maintenant
     `j_asi_c` quand la race l'a (repli `j_asi_b`).
  2. **Pivots faux** : les articulations du squelette étaient posées le long des directions de la race (jusqu'à 5 cm de l'articulation du modèle : cheville
     de Madoka 4,9 cm en z) et le maillage tournait autour de ce point ; la correction de liaison (`qmap`, swing vers les directions de la race)
     faisait en plus pencher la tête (16 degrés au cou) et décalait tout le corps. Maintenant : la matrice de liaison est posée à l'articulation
     du modèle (`inv(T(articulation source) . qmap . R_race)`), l'articulation du squelette est à l'endroit où le maillage corrigé place la sienne, et
     **seuls les bras, mains et doigts sont tournés** vers les directions de la race (A / T, c'est une pose) ; tronc, cou, tête, jambes, pieds gardent
     l'orientation du modèle (écart de posture ou de chaussure : un pied de talon haut garde son angle). Résultat : IoU de profil 0,81 -> 0,995
     (Madoka), 0,78 -> 0,997 (Mami), hauteur exacte, tête, jambes et pieds à leur place (les 1 à 4 cm d'écart signalés plus haut venaient de la même
     cause) ; de face 0,897 / 0,889 (restent les bras ramenés à la pose de repos, voulu). `report.json` a un contrôle `feet` (angle du pied source /
     converti / race, hauteur de la semelle, hauteur des chevilles, écart des chevilles) et un test unitaire le tient.
* **Animations de classe (09/12/2026)**. Ce que le sim joue pour ses 8 joueurs par défaut (`animate.rs`, lu et vérifié au journal) : repos arme
  sortie (`cbbm_id0`), marche / course avant, gauche, droite, arrière et sprint (`cbbm_01*`, `cbbm_02*`, `cbbm_sprint_lp0`), mort (`cbbm_pc_ded` de la race, puis la
  dernière image tenue). **Il ne joue rien d'autre pour un joueur** : pas d'attaque automatique, d'incantation, d'action instantanée, de dégât reçu
  (clip additif `cbna_add_dmg_f` : « not layered yet ») ni de relèvement ; aucune action de joueur n'a de `tmb_end` dans l'index. Un skin converti suit **le même
  chemin** : `--job` écrit `anim_folder` + `pap_battle_fallback` (les trois paps `resident` idle / move_a / move_b du dossier `bt_*` de la classe, sous c0101, repli
  de toutes les races) ; la race donne le squelette et la mort. Vérifié au journal (Madoka, BRD) : `battle rows -> idle cbbm_id0 walk cbbm_01f_lp0... run cbbm_02f_lp0...`,
  et en combat (8 bots) repos / course. Attaque, incantation, dégât : à faire quand le sim les jouera pour les joueurs par défaut (rien à collecter de plus
  pour l'instant ; les clips seraient `bt_<classe>/<action>.pap` de c0101).
  **Clips collectés** (`collect raw --out packs/common/game`, hors git comme le reste de `packs/*/game`) : les 4 classes qui manquaient, `bt_2sw_emp` (DRK),
  `bt_2kt_emp` (SAM), `bt_2bw_emp` (BRD), `bt_2rp_emp` (RDM), 12 fichiers, **559 876 octets (547 Kio)** ; avec les 8 déjà là, les 12 classes de `--job` sont dans le pack
  commun. Les clips sont ceux de c0101 : une seule copie sert toutes les races (le sim les retarget). Ajouter une classe hors table :
  `collect raw` des trois `chara/human/c0101/animation/a0001/<bt_xxx_yyy>/resident/{idle,move_a,move_b}.pap` (~140 Kio) et `--weapon-set` / `--anim-folder`.
  `files.json` / `manifest.json` du pack commun (liste pour le web) ne sont pas régénérés ici : à refaire à la publication.
  **Arme** : le sim dessine l'arme des joueurs par défaut dans la main en combat (état dégainé) ; les skins font pareil (arc, fusil en main en combat, rangement : le sim
  ne l'anime pas pour les joueurs, donc non plus pour les skins). **Longueurs d'arme mesurées** (boîte englobante de l'en-tête du `.mdl` de la première arme de chaque classe,
  `chara/weapon/w<set>/obj/body/b0001/model/w<set>b0001.mdl`, exemple `xivsim-xivformats` `mdl_bbox`) : WAR 1,48, GNB 1,23, DRK 2,18, DRG 2,79, SAM 1,59, VPR 1,18, BRD 1,45,
  MCH 1,15, RDM 1,53, PCT 1,35, AST 0,81 ; SGE 0,93 (pas de fichier à ce chemin : maillage `w2701b0036` de l'export du joueur par défaut).
  **Mort** : `--anim cbbm_pc_ded --anim-t 6` de la visionneuse : Madoka et Mami couchées au sol (pas enfoncées, pas flottantes ; mise à l'échelle des translations en
  vigueur), l'arme suit la main. En combat la mort n'a pas pu être déclenchée de façon déterministe (aucun bot ne meurt en phase 1 de TEA, pas d'option pour tuer un
  joueur) : même chemin de code que dans la visionneuse (`roles.death`).
* **Champ de partage** : `<Nom>_blob.json` porte `SharingAllowed` (`docs/tech/skin-share.md` 11.5) : `false` par défaut, `true` avec `--allow-sharing`. Les sorties passent
  `skinshare::skinprofile::check_skin_file` (16 fichiers, 0 refus, drapeau lu `false`).
* **Restes** : pas de morphs ni d'animation de visage (le visage reste celui du repos), jupe / cheveux / rubans rigides, classes hors table, arme rangée / rengainée
  non animée, silhouette de face à 0,89 / 0,90 (bras ramenés à la pose de repos de la race).

## 4 ter. Rejoindre une session avec un skin converti (lot 5, `docs/tech/skin-share.md` section 15)

1. Convertir avec `--allow-sharing` seulement si la licence du modèle autorise la redistribution et la modification (sinon le skin reste local : les autres joueurs voient le personnage du rôle, une ligne du panneau Encounter le dit). Classe (`--job`) et arme (`--weapon`) sont celles que les autres verront jouer.
2. Importer : `xivsim --import-skin <dossier de sortie> [--skin-name <nom>]` (vérifie avec le profil des skins reçus et les plafonds de charge, copie sous `<APPDATA>\xivsim\skins\`, entre dans la bibliothèque), puis choisir cette apparence comme active ; ou, pour un essai, `--appearance-skin <dossier>` à côté de `--join` / `--host`.
3. Seuls partent le `.glb`, `*_blob.json`, `index-snippet.toml` et `cache/**/*.png` (`review/` et `report.json` restent chez soi). Plafonds de charge (valeurs à valider) : 250 000 sommets, 400 000 triangles, 128 matériaux, 512 os, 256 Mio de textures décodées, hauteur 0,5 à 3,5 m (arme comprise). Un skin plus lourd est refusé par les autres.
4. Limites : web non pris en charge pour le choix (affichage des skins des autres oui) ; animation de combat non examinée image par image ; type / version annoncés sur le fil : section 15.5.

## 5. Reste

* Un vrai modèle (PMX / VRM / GLB) : aucun sur la machine, rien téléchargé ; l'utilisateur le fournira. Commande prête : `tools/skinfit/README.md`.
* Normale tangente et alpha du matériau générique à regarder sur un modèle qui en a ; faces à double face.
* Armes, `weapon_sets` / `anim_folder` pour des lignes de combat avec arme : hors outil pour l'instant (`Attaches: []`).
