# `xivformats` : lecteurs des formats du jeu

Statut : nuit du 02/12. Lot 1 : AVFX + TEX/ATEX (§2-3). Lot 3 : modèles statiques — MDL v5/v6, MTRL, EID, IMC, lecteur
glTF, chargeur des exports Meddle (§4-9). Lot 4 : animations — SKLB, PAP (tagfile Havok, clips spline-compressés),
échantillonnage des poses, TMB (§13). Reste de `PLAN.md` à faire : SGB/LGB, `.amb`, SHPK.
Crate `crates/xivformats`, paquet `xivsim-xivformats`.

Ce qui suit distingue **vérifié en exécutant** (commande + résultat) et **écrit/lu seulement**.

---

## 1. Principe

- Les lecteurs ne prennent que des octets. Les octets viennent d'une `GameSource` (`src/source.rs`) : chemin du jeu
  (`vfx/monster/m0361/eff/m0361sp_16c0t.avfx`) -> octets. Deux sources fournies : `DirSource` (dossier `packs/<id>/game/`,
  natif seulement, compilée hors wasm32) et `MemSource` (tests, navigateur : on télécharge puis on monte en mémoire).
- Aucune dépendance à `pack` : le contrat `07-crate-map.md` dit « lit via `pack::Pack::resolve_game_path` » ; `pack`
  n'existe pas encore et ne doit pas être requis pour lire un fichier. Celui qui a un `Pack` écrit un adaptateur
  `GameSource` de trois lignes (`resolve_game_path` puis `PackSource::read`). Voir `09-implementation-notes.md`.
- Dépendances : `thiserror` et `serde_json` (MIT OR Apache-2.0 ; lot 3, pour le blob Meddle et le JSON glTF ; elle était
  déjà dépendance de test, donc `Cargo.lock` ne change pas) ; tests : `png 0.18`. Pas de Bevy, pas de wgpu, pas de
  `std::fs` hors `DirSource` et `meddle::load_dir`. Pas de crate glTF externe : lecteur maison de ~300 lignes (§8).
- **Vérifié** : `cargo build -p xivsim-xivformats --target wasm32-unknown-unknown` passe.
- Aucun texte affiché par l'interface : les noms d'énumérations (`avfx::enums`) servent aux outils et au débogage.

## 2. AVFX (`src/avfx/`)

Deux couches.

1. **Arbre de chunks générique** (`chunk.rs`, port de `XivExport/Vfx/Avfx/AvfxChunk.cs`, lui-même issu de VFXEditor,
   MIT) : tag de 4 octets stocké à l'envers, taille int32 du contenu, contenu, bourrage à 4. Un chunk est un conteneur
   si son contenu se découpe exactement en chunks à tags alphanumériques de 1 à 4 caractères, sauf les tags feuilles
   `Keys VDrw VIdx VEmt VNum Path Name SdNm` (même heuristique que le C#, donc même arbre). Rien n'est jeté : octets du
   tag, contenu (partagé avec le tampon du fichier), octets de bourrage, octets après la racine. `AvfxTree::to_bytes()`
   réécrit le fichier.
2. **Vue typée** (`mod.rs`, `curve.rs`, `mesh.rs`, `enums.rs`, port de `AvfxModel.cs`, `AvfxCurve.cs`, `AvfxMesh.cs`,
   `AvfxEnums.cs`) : `AvfxFile { header, textures, models, schedulers, timelines, emitters, particles, effectors,
   binders }`, mêmes valeurs par défaut que le C# pour les tags absents (citées champ par champ). Chaque nœud typé garde
   son chunk dans `raw` : un tag non typé se lit par `noeud.raw.int("Tag")` / `.float()` / `.flag()` / `.text()`, et
   typer un nouveau tag = une ligne dans la fonction `read_*` du nœud. `avfx::raw_leaf_int` lit un tag exactement comme
   le vidage `raw` du JSON (1 octet, int16, int32) et donc comme le sim Godot.
   - Différences voulues avec le C# : les modèles gardent tout (w de la position, tangente, uv3, uv4, normales brutes ;
     `ModelVertex::normal()` redonne la normale normalisée du C#), les indices sont en `u16` (le C# les lit en int16).
   - Ajout : `Particle::apply_tone_map` (`bATM`, lu comme `int(raw.bATM) != 0`, `xiv_vfx_mesh_particle.gd:697`).
   - `Header` : `Ver`, `DwLy`, `DwOT`, `ZBMs`, `ZBMd` (sens : `REF/apricot_engine.md:183`).

### Tags présents dans les 4 fichiers du spike (vérifié, `tests/spike_tag_census.rs`)

33 226 chunks au total. Tags enfants directs lus seulement par l'arbre brut (pas de champ typé ; sens dans
`REF/apricot_fields.md`) :

| nœud | tags « brut seulement » |
|---|---|
| racine `AVFX` | `AFXe AFXi AFXo AFYe AFYi AFYo AFZe AFZi AFZo BdCn CBPx CBPy CBPz CBSx CBSy CBSz DLST EfCn EmCn GFIM MdCn PL1S PL2S PrCn RvB RvG RvPx RvPy RvPz RvR RvRx RvRy RvRz RvSx RvSy RvSz SKO SPFR ScCn TlCn TxCn bASH bCBC bCmS bCul bDFP bFEL bFG bGFE bLTS bOSt bTS` |
| `Ptcl` | `Coll DOTy DirT DlAR EnvT EvAR FaBP FaEd FaSt LBAR NeEd NeSt UVPT UvSN bAFg bFar bNea bS11` |
| `Emit` | `EmCn PrCn SdNm SdNo bAD` |
| `Bind` | `bBET` |
| `Efct` | `bAGm bAOV` |
| `Schd` | `ItCn TrCn` |
| `TmLn` | `CpCn TICn` |
| `Modl` | aucun |

Les sous-arbres (`Data`, `Smpl`, `PrpS`, `TC1`…, `UvSt`) sont typés comme dans le C# ; leurs autres tags restent dans
`raw`. Pour `SKO` et `SPFR`, le type (float ou entier) n'est pas prouvé (`apricot_fields.md` dit « uint » pour la copie,
les valeurs vues ressemblent à des floats) : laissés bruts exprès.

## 3. TEX / ATEX (`src/tex.rs`)

En-tête de 80 octets (Lumina `TexFile.TexHeader`, physis `tex.rs`) : attributs u32, format u32, largeur/hauteur/
profondeur u16, nombre de mips u8, taille de tableau u8, 3 offsets de LoD, 13 offsets de mips. `TexFile` garde
l'en-tête, chaque niveau tel que stocké (`MipLevel { width, height, depth, offset, data, complete }`) et le fichier
entier.

### Formats des 51 textures du spike (vérifié, `tests/spike_tex.rs`)

| format | code | nombre |
|---|---|---|
| BC1 | `0x3420` | 36 |
| BC3 | `0x3431` | 7 |
| A8 | `0x1131` | 8 |

Toutes : attribut `0x00800000` (2D), profondeur 1, tableau 0, chaîne de mips complète jusqu'à 1x1 qui finit
exactement à la fin du fichier, offsets de l'en-tête égaux aux offsets calculés.

### Chemin GPU (le chemin normal)

`TexFile::gpu_format()` + `TexFile::mip(n)` : les octets stockés sont envoyés tels quels. Noms alignés sur
`wgpu::TextureFormat` (la crate ne dépend pas de wgpu) : BC1 -> `Bc1RgbaUnorm`, BC3 -> `Bc3RgbaUnorm`, A8 -> `R8Unorm`
(**le shader doit lire A8 comme (0, 0, 0, r)** : c'est ce que le jeu échantillonne, H44 `a8_zero`, brief §5 ; le PNG
Godot met le RVB à blanc puis le shader corrige : contournement à ne pas porter). Les formats BC exigent la
fonctionnalité `TEXTURE_COMPRESSION_BC` (natif) / `texture-compression-bc` (WebGPU) ; sinon repli CPU.

### Repli CPU

`TexFile::decode_rgba8(n)` décode en RGBA8 : A8 -> (0, 0, 0, a), L8, BGRA 4444/5551/8888/8880, BC1, BC2, BC3, BC4, BC5.
BC6H, BC7 et les flottants : pas de décodeur CPU (`Unsupported`), passage GPU seulement. Absents du spike.

**Arrondi mesuré** : couleurs BC1/BC3 interpolées avec division tronquée `(2a+b)/3` (comme libsquish), canaux à
8 valeurs (alpha BC3, BC4, BC5) avec division **arrondie** `((7-i)a + i b + 3)/7`. Avec la troncature de libsquish,
6 des 7 BC3 différaient de 1 sur l'alpha ; avec l'arrondi, les 51 textures sont identiques au bit près aux PNG Lumina.
Le décodeur matériel (chemin GPU, comme le jeu) peut différer de ±1/255 du repli CPU ; non mesuré.

## 4. MDL (`src/mdl.rs`) — lot 3

Port de `Waju-Sims/tools/XivExport/MdlV6.cs` (disposition Lumina `MdlFile.LoadFile` / `MdlStructs`, tables d'os v6
selon Penumbra) et de `MdlReader.cs` / `Anim/SkinnedMdlReader.cs` (décodage des éléments de sommet, poids, os).

- Versions 5 (`0x01000005`) et 6 (`0x01000006`, Dawntrail : tables d'os à longueur variable, `MdlV6.cs:57-73`).
- Tout l'en-tête est lu et gardé, champ par champ, bourrages compris : en-tête de fichier (0x44), déclarations de
  sommets (136 octets bruts chacune + éléments jusqu'au 0xFF), table de chaînes, `ModelHeader` (56 octets), points
  d'attache (`ElementId`), 3 LOD (60 octets), 3 `ExtraLod` (40 octets, si `flags2 & 0x10`), maillages, noms
  d'attributs, maillages et sous-maillages d'ombre de terrain, sous-maillages, noms de matériaux et d'os, tables d'os
  (v5 : 64 cases + compte + bourrage ; v6 : en-têtes + tableaux bruts), **formes (morphs)** (`Shape`, `ShapeMesh`,
  `ShapeValue`, parsées ; leur application reste à l'appelant), carte des os de sous-maillage, bloc de bourrage,
  4 boîtes + boîtes d'os, et le fichier entier (`raw`, d'où sont lus sommets et indices).
- `runtime_tail` : octets entre la fin des boîtes d'os et `0x44 + stack + runtime`. Ni Lumina ni `MdlV6.cs` ne les
  lisent. **Constat (pas une source)** : sur les 262 modèles TEA, toujours exactement `32 × culling_grid_count`
  (`Unknown4` de Lumina) octets, non nuls sur 106 modèles de décor. Gardés bruts, non interprétés ; le test le vérifie
  pour qu'un changement se voie.
- Géométrie : `mesh_attributes(lod, mesh)` décode chaque élément comme `MdlReader.ReadElement` ; `mesh_geometry`
  reproduit `SkinnedMdlReader.Read` (dernier élément d'un usage gagnant, poids `UShort` / 65535, normalisation de la
  somme, indices locaux → os du modèle par la table d'os, sommet sans poids → os 0) ; `mesh_indices_filtered` reproduit
  le filtre de sous-maillages (`MdlReader.cs:66-79`). Tous les LOD sont décodables, pas seulement LOD0.

Formats de sommet présents dans les 262 `.mdl` TEA (tous LOD, vérifié, `every_mdl_parses_and_decodes`) :

| usage | type | éléments |
|---|---|---|
| Position | Half4 | 1332 |
| Position | Single3 | 5 |
| Normal | Half4 | 1337 |
| UV | Half2 / Half4 | 1205 / 132 |
| Tangent1 | NByte4 | 1251 |
| Tangent2 | NByte4 | 44 |
| Color | NByte4 | 194 |
| BlendWeights | UByte4 / NByte4 | 85 / 3 |
| BlendIndices | UByte4 | 88 |

Les 14 types de `MdlReader.ReadElement` sont décodés ; un type inconnu est une erreur `Unsupported` (le C# rend des
zéros) — aucun dans TEA. Recensement : 1 v5 + 261 v6 ; LOD 1/2/3 : 156/13/93 fichiers ; LOD0 : 854 maillages
(32 skinnés), 730 980 sommets, 1 862 742 indices ; **0 fichier avec formes** (lecture des formes testée seulement sur
un modèle synthétique, `mdl::tests::synthetic_models_v5_and_v6`) ; 4 avec `ExtraLod` ; 0 point d'attache ; 0 maillage
d'ombre de terrain ; 1 maillage eau/ombre/brouillard.

## 5. MTRL (`src/mtrl.rs`) — lot 3

Disposition de Penumbra `MtrlFile` (`ref/_penumbra/MtrlFile.cs:153-214`) : en-tête 16 octets, tables d'offsets
(textures + drapeaux, jeux d'UV, jeux de couleur), chaînes, données additionnelles (drapeaux de table), jeu de données
(table de couleurs puis table de teinture), en-tête shader (taille des valeurs, nombres de clés / constantes /
échantillonneurs, drapeaux shader), clés, constantes, échantillonneurs, valeurs.

- Drapeaux de table : bit 2 table, bit 3 teinture, bits 4-11 log des dimensions ; `0x42`/0 legacy 16 × 16 demis,
  `0x53` Dawntrail 32 × 32 demis ; autre taille : `ColorTable::Opaque` (octets gardés). Teinture : DT 32 × u32,
  legacy 16 × u16 (`ProgramPlayers.cs:264-296`) ; champs DT (modèle, canal, drapeaux) selon `build_player.py:156-158`.
- Ligne DT nommée selon `ref/_penumbra/ColorTableRow.cs` ; accès générique `get(row, i)` et `diffuse(row)`.
- Échantillonneur `{u32 id, u32 flags, u8 index de texture, 3 octets}` (Penumbra) ; `MtrlRaw.cs` lit les 4 derniers
  octets en un `u32` : identique quand le bourrage est nul — **vérifié nul sur les 181 fichiers TEA**.
- Rien n'est jeté : offsets, drapeaux de texture, chaînes, données additionnelles, jeu de données brut, bourrages,
  octets après les valeurs (`tail`, vide sur les 181).
- `MtrlRaw.cs` cherche l'en-tête shader en essayant des tailles de teinture (0..2048) après le jeu de données ; Penumbra
  le lit juste après : sur les 181 fichiers TEA les deux coïncident (vérifié, §10).

181 `.mtrl` TEA : `bg.shpk` 149, `characterlegacy.shpk` 28, `lightshaft.shpk` 2, `bguvscroll.shpk` 1, `water.shpk` 1 ;
28 tables de couleur, toutes Dawntrail ; 0 table de teinture.

## 6. EID (`src/eid.rs`) — lot 3

Port de `Vfx/VfxEid.cs` : versions 0001, 0101, 1101 (degrés) et 2101 (radians) ; `rotation_radians()` convertit comme
le moteur (`* (float)(π/180)` en f32). Gardés : magie, mot d'en-tête 0x0C, octets de chaque enregistrement, reste.
`VfxEidRest.cs` (pose de repos des os absents du glb) dépend du lecteur Havok (`.sklb`) : **non porté** (SKLB hors
périmètre de ce lot). Les 23 `.eid` TEA (17 boss/objets + 6 races) sont tous en version 2101 : les branches 0001 /
0101 / 1101 ne sont testées que sur données synthétiques.

## 7. IMC (`src/imc.rs`) — lot 3 (ajout, nécessaire au filtre de sous-maillages)

Pas de lecteur C# de confiance dans la liste : disposition telle que Lumina `ImcFile` la lit, utilisée par
`Program.cs:500-523` (`SubmeshFilter`) et `MatFacts.cs:39-46`. Garde-fou : la longueur du fichier doit valoir
`4 + (variantes + 1) × parties × 6` (sinon `Invalid`) — vrai pour les 17 `.imc` TEA. `submesh_filter` reproduit
`SubmeshFilter` (attributs `atr_a..atr_j` selon le masque de la variante, liste `--hide`).

## 8. glTF (`src/gltf.rs`) — lot 3

Lecteur minimal glTF 2.0 (spec Khronos) : conteneur GLB, `.gltf` + tampons externes (URI décodées `%XX` : le Meddle
de `Rôdeurvipère` écrit `R%C3%B4deurvip%C3%A8re.bin`), accesseurs tous types de composantes, normalisés, `byteStride`,
**accesseurs creux** (présents dans les exports Meddle), indices exacts en `u32`. Tout le JSON est gardé (`json`).
Choix : pas de crate `gltf` (évite une dépendance et une modification de `Cargo.lock` partagé).

## 9. Exports Meddle (`src/meddle.rs`) — lot 3

`MeddleExport::load(name, read)` (wasm : `read` fourni par l'appelant) / `meddle::load_dir(dossier)` (natif) :
`<Nom>_blob.json` + `<Nom>.glb` (repli `<Nom>.gltf` + `.bin`). Le blob est gardé entier (`json` à chaque niveau) et
typé : personnage (race, `CustomizeParameter` en nombres, `CustomizeData`, équipement), modèles (chemins, activé,
teintures, `ShapeAttributeGroup`, déformeur), matériaux (shpk, textures + `Resource`, table de couleur « vivante »
champ par champ, table de teinture, teintures, `RenderMaterialOutput`), squelette (transformation, squelettes
partiels, noms / parents d'os, poses), attaches (récursif). Les vecteurs ont trois écritures dans le blob (objets
`{X,Y,Z}` / `{UU,UV,VU,VV}`, tableaux, texte « x y z ») : `floats()` les lit toutes. **Les clés et constantes de
shader ne sont pas dans le blob** : Meddle les écrit dans les `extras` des matériaux glTF ; `material_params()` les lit
(148 clés distinctes sur les 8 exports). Textures : `cache/<chemin du jeu>.png` (`build_player.py:48`).

Les 8 exports (`packs/common/players/*`, vérifié, `meddle_exports_load`) :

| rôle | nom | race | modèles (attaches) | matériaux (avec table) | textures (dans cache/) | glTF : maillages / sommets / triangles |
|---|---|---|---|---|---|---|
| h1 | Astromancienne | 1401 | 14 (2) | 27 (12) | 53 (53) | 38 / 12 336 / 14 446 |
| h2 | Sage | 301 | 13 (1) | 21 (9) | 40 (40) | 34 / 16 391 / 18 364 |
| m1 | Chevalierdragon | 201 | 9 (2) | 19 (9) | 44 (44) | 37 / 20 983 / 23 128 |
| m2 | Rôdeurvipère | 101 | 11 (2) | 21 (12) | 40 (40) | 31 / 12 651 / 14 192 |
| mt | Guerrière | 1601 | 15 (1) | 25 (11) | 45 (45) | 38 / 10 841 / 13 140 |
| ot | Pistosabreuse | 1401 | 11 (1) | 18 (6) | 35 (35) | 28 / 17 540 / 20 105 |
| r1 | r1 | 801 | 15 (2) | 27 (13) | 52 (**50**) | 42 / 10 500 / 11 901 |
| r2 | Pictomancienne | 1401 | 11 (2) | 20 (8) | 41 (41) | 32 / 13 064 / 15 104 |

Les 2 textures absentes de r1 sont des chemins de mod (`F:/XIV Mods/Hide_the_Aetherpack.ttmp/chara/weapon/w2099/…_n.tex`
dans `FullPath`) : Meddle ne les a pas mises en cache ; le chargeur les liste, le rendu devra s'en passer.
Toutes les primitives sont skinnées ; 5 squelettes partiels par export. Le `.gltf` + `.bin` donne les mêmes accesseurs
que le `.glb` (un accesseur sur 7 comparé à l'identique). Constat : dans un squelette partiel, une pose peut avoir un
os de moins que le squelette (ex. 80 os, poses 80/80/79/80) — gardé tel quel, non interprété.

## 10. Vérification (exécutée le 02/12)

Toutes les commandes avec `$env:CARGO_TARGET_DIR = "target-vfx"`.

| test | commande | résultat |
|---|---|---|
| unitaires | `cargo test -p xivsim-xivformats --lib` | 14 ok |
| AVFX octet pour octet | `cargo test -p xivsim-xivformats --test spike_avfx` (`spike_avfx_round_trip_bytes`) | les 4 fichiers (248 108, 102 052, 73 956, 106 288 octets) reconstruits à l'identique ; aucun bourrage non nul |
| AVFX contre le JSON C# | même test, `spike_avfx_matches_csharp_export` | **0 différence** sur 46 756 + 17 623 + 16 802 + 24 216 feuilles JSON (d2ac2, m0354, m0361, g03) |
| AVFX tiers | `third_party_avfx_round_trip` | un `.avfx` tiers (`fxdonut.avfx`) reconstruit à l'identique |
| textures | `cargo test -p xivsim-xivformats --test spike_tex` | 51 analysées, tous les niveaux décodés ; 51/51 identiques (taille + FNV-1a 64 des pixels) aux PNG de `assets/tea/xvfx/tex` |
| recensement | `--test spike_tag_census -- --nocapture` | tableau du §2 |
| wasm | `cargo build -p xivsim-xivformats --target wasm32-unknown-unknown` | compile (revérifié lot 3) |

### Lot 3 (modèles statiques), `$env:CARGO_TARGET_DIR = "target-fmt"`

Références : `powershell -File crates/xivformats/tools/xivexport_ref.ps1` lance le `XivExport.dll` construit
(`bin/Release/net10.0`, lecture Lumina du jeu installé) sur chaque `.mdl` / `.mtrl` / `.eid` de `packs/*/game` :
`mdl-submeshes`, `mdl-bbox`, `mtrl-json`, `eid-export` → `target-fmt/xivexport-ref/` (ignoré par git ; ~40 min).
Commande des tests : `cargo test -p xivsim-xivformats --release --test models -- --nocapture --test-threads 1`.

| test | ce qui est comparé | résultat |
|---|---|---|
| unitaires (`--lib`) | MDL v5/v6 synthétique (tables d'os, formes, ExtraLod, bourrage, géométrie skinnée), MTRL DT synthétique, EID 0101, IMC, glTF (pas, normalisé, creux, URI) | 25 ok |
| `every_mdl_parses_and_decodes` | 262 `.mdl` : analyse, tous les LOD décodés, indices < sommets, `runtime_tail` = 32 × `culling_grid_count` | 262 ok |
| `mdl_matches_xivexport` | LOD0 : nombre de maillages, sommets, indices, matériau, sous-maillages (début, nombre, masque), noms d'attributs ; `BoundingBoxes` et `ModelBoundingBoxes` à 3 décimales | **262/262 égaux, 524 boîtes égales** |
| `geometry_matches_exported_glb` | les 15 glb de `waju-sim/assets/tea/anim` (liste et variantes de `export_tea_anims.ps1`, filtre IMC + `--hide`) : chaque triangle du glb retrouvé dans notre LOD0 ; position, normale, UV0, UV1, poids par nom d'os | **15/15** : tous les triangles retrouvés ; écart max 0 (positions, normales, UV), 6e-8 (poids) ; 0 jeu d'os différent. true_heart : 1912 triangles chez nous, 1900 dans le glb (SharpGLTF jette les triangles dégénérés) |
| `mtrl_matches_xivexport` | shpk, drapeaux, clés, échantillonneur → texture, constantes (bit à bit), présence / type de table, octets de teinture, lignes de teinture, diffus de chaque ligne | **181/181 égaux** (0 illisible par MtrlRaw) |
| `eid_matches_xivexport` | id, os, position, rotation en radians (bit à bit en f32) | **23/23 égaux** (599 points) |
| `every_imc_parses` | 17 `.imc`, longueur = disposition | 17 ok |
| `meddle_exports_load` | 8 exports : blob typé, tous les accesseurs glTF lus, `.gltf`+`.bin` = `.glb`, textures en cache | 8 ok (tableau §9) |
| `coverage_report` | tableau par fichier → `target-fmt/xivformats-coverage.md` (annexe A) | 262 + 181 + 23 lignes, aucune différence |

Écart connu de la référence MTRL : `mtrl-json` (`AddDye`) annonce une table legacy de 512 octets pour **chaque**
matériau qui a un jeu de couleur, même quand le jeu de données est vide (`dyeBytes` = -512, cas des 149 `bg.shpk` et
autres décors) : sa « table » est alors l'en-tête shader qui suit. Le fichier n'a pas de table ; le test vérifie que
nous rendons « pas de table, jeu de données vide » dans ce cas, et compare tout le reste. L'en-tête shader lu à la
position Penumbra (juste après le jeu de données) coïncide avec celui que `MtrlRaw` trouve par essais sur les 181.

Ce qui n'est **pas** vérifié : application des formes (aucune dans TEA) ; versions EID 0001/0101/1101 et MDL v5 hors
1 fichier (v5 : 1 modèle réel + synthétique) ; LOD 1-2 comparés seulement en analyse/décodage (pas de référence C#) ;
valeurs des tables de couleur au-delà du diffus (comparées via les demis bruts seulement pour le diffus) ; contenu des
`extras` Meddle (lus, non comparés à une autre source) ; rendu de quoi que ce soit.

Comment la comparaison JSON est faite : `tests/common/xvfx_json.rs` porte `AvfxJson.cs` (`Build`, `RawFill`,
`CurvesUnder`, `ClipsOf`, `VelRot`) **dans les tests seulement**, construit le même arbre JSON depuis notre lecture, et
le compare récursivement au fichier `.xvfx.json` (entiers exacts, flottants arrondis en f32 des deux côtés ; un test
vérifie que le comparateur détecte bien valeurs, clés et longueurs). Trois écarts connus de la référence, traités
ainsi :
- les fichiers de référence ont été écrits par une version plus ancienne d'`AvfxJson.cs`, sans les clés EXPORT2
  `emitters[].vel_rot`, `binders[].curves`, `particles[].smpl_present` (123 occurrences) ; ces clés répètent des
  données déjà présentes dans le vidage `raw` du même fichier : le test les reconstruit depuis ce `raw` (mêmes règles
  que le C#) et les compare comme le reste ;
- `textures` : le JSON contient des noms de PNG (`tex/<nom>.png` ou `tex/<dossier>_<nom>.png`), nous des chemins du
  jeu ; le test accepte ces deux formes pour le même nom ;
- les PNG A8 ont le RVB mis à 255 par l'exporteur (`VfxExport.cs:16-31`, règle « moyenne R+V+B < 2 ») : le test
  applique la même règle à notre décodage avant le hachage.

Tous les tests se sautent (message « SKIPPED ») si `packs/tea/game` ou l'export Waju-Sims manquent
(`XIVSIM_XVFX_DIR` remplace le chemin de l'export).

## 11. physis 0.7.2 (évalué, non retenu)

- **Vérifié** : un projet jetable dépendant de `physis = "0.7.2"` compile pour `wasm32-unknown-unknown`
  (dépendances binrw 0.15, half, bitflags, strum, zlib-rs).
- **Bloquant : licence GPL-3.0** (`Cargo.toml` de physis, en-têtes `SPDX-License-Identifier: GPL-3.0-or-later`). Le
  dépôt est `MIT OR Apache-2.0` ; lier physis rendrait le binaire diffusé GPL. Non utilisé, aucun code copié.
- Ce qu'il couvre (lu, pas exécuté) : `tex.rs` = en-tête, attributs, table complète des codes de format, décodage
  RGBA de B4G4R4A4, B5G5R5A1, B8G8R8A8, BC1, BC3, BC5, BC7 ; pas de BC2, BC4, BC6H (traitement de A8/L8 : branche générique non lue).
  `avfx.rs` (463 lignes) = en-tête et modèles (`VDrw`, `VIdx`, `VEmt`, `VNum`) seulement, les blocs absents sont sautés
  en silence ; pas de particules, émetteurs, courbes ni timelines. Autres modules : sqpack, Excel, MDL, MTRL, SKLB/PAP
  (havok), TMB, EID, SGB/LGB, tera, SHPK, AMB… : à réévaluer format par format pour la suite **seulement si la licence
  change** ; sinon ils servent au mieux de référence de lecture (sans copie de code).

## 12. Pour la suite

- Formats restants de `PLAN.md` (SGB/LGB/tera, `.amb`, SHPK), avec la même méthode : port des lecteurs
  `XivExport`, test contre leurs dumps. SKLB (lot 4, §13) débloque `VfxEidRest` (pose de repos des points d'attache) :
  pas encore porté.
- MDL : application des formes (aucun modèle TEA n'en a ; les vêtements des joueurs viennent de Meddle, déjà
  appliqués) ; sens de `runtime_tail` (32 × `culling_grid_count` octets) à prouver avant de l'interpréter.
- MTRL : lecture des `.shpk` (défauts de `g_MaterialParameter`, comme `ReadShpkMatParams`) pour reconstituer cb0.
- Typage des tags « brut seulement » utiles au rendu (`bNea`/`bFar`/`NeSt`/`NeEd`/`FaSt`/`FaEd`, `DOTy`, `SPFR`, `SKO`)
  quand leur type et leur sens sont prouvés (`REF/apricot_fields.md`, `apricot_fields_status.md`).
- Le test de parité AVFX n'a que 4 fichiers + 1 tiers : à élargir dès que `tools/collect` copie plus d'effets (il
  suffit d'ajouter des chemins à `SPIKE_AVFX` ou de parcourir `game/vfx`).

## 13. Animations : SKLB, PAP, TMB (lot 4)

Modules : `src/havok/tagfile.rs` (tagfile binaire Havok v3), `src/havok/spline.rs` (codec
`hkaSplineCompressedAnimation`), `src/havok/mod.rs` (squelette, liaisons, conteneur), `src/sklb.rs`, `src/pap.rs`,
`src/anim.rs` (échantillonnage), `src/tmb.rs`. Pas de nouvelle dépendance, `Cargo.lock` inchangé ; **vérifié** : le
crate compile toujours pour `wasm32-unknown-unknown`.

### 13.1 Licence (à lire)

- Le crate physis 0.7.2 est GPL-3.0 (§11) ; ce dépôt est `MIT OR Apache-2.0`. **Aucun fichier source de physis n'a été
  ouvert ni copié** pour ce lot.
- Source du portage : le port C# de confiance `Waju-Sims/tools/XivExport/Anim/Havok/*.cs`, `Anim/XivFormats/Sklb.cs`,
  `Pap.cs`, `Vfx/XivFormats/Tmb.cs`, et `Anim/ANIM.md` (validation). Les en-têtes de ces fichiers C# indiquent :
  `havok/*` de physis = **MIT (Inseok Lee)** ; `pap.rs` et `skeleton.rs` de physis = **GPL-3.0-or-later (Joshua
  Goins)** ; `Tmb.cs` = port de VFXEditor (**MIT**, 0ceal0t).
- Conséquence : le code Rust du tagfile et du codec suit un port C# d'un code MIT (sans problème de licence). Pour
  `.pap` et `.sklb`, le Rust ne reprend que la disposition des octets (offsets et tailles des champs d'en-tête), qui est
  une information factuelle, réécrite sans reprendre la structure du code ; mais `Pap.cs` et `Sklb.cs` sont eux-mêmes
  des ports d'un code GPL. **Point à faire valider par l'utilisateur** si une stricte provenance est exigée (alternative :
  recouper la disposition avec une source MIT, par ex. VFXEditor `PapFile`, non disponible hors ligne cette nuit).

### 13.2 Ce qui est lu

- **Tagfile Havok** : signatures `CAB00D1E D011FACE`, version 3, tags 1/2/4/7 (les tags 3/5/6 sont refusés, comme le
  C#), entiers compactés, chaînes mémorisées, types avec héritage, objets avec champ de bits de présence, valeurs
  octet/entier/réel/vecteurs 4-16/objet/struct/chaîne, tableaux (struct en « structure de tableaux »). Tout l'arbre est
  gardé (`Tagfile` : classes, objets, valeurs), pas seulement les champs utilisés. Les membres tuple donnent une erreur
  typée `Unsupported` (le C# lève aussi ; absents des fichiers TEA).
- **Squelette** (`hkaSkeleton`) : noms des os, parents, pose de référence (VEC12). On vérifie `parent < index`.
- **Liaison** (`hkaAnimationBinding`) : table piste → os (vide = identité), `blendHint` (additif), animation ; une classe
  d'animation autre que `hkaSplineCompressedAnimation` est gardée par son nom (`Animation::Other`).
- **Codec spline** : identique au C# (mêmes opérations f32 dans le même ordre) : blocs, masques, courbes NURBS de degré
  ≤ 3, fenêtre de nœuds standard (écart documenté du C# avec physis, ANIM.md n° 1), POLAR32 avec la correction
  « PLAYERS-ANIM » (a = floor(sqrt(low))), THREECOMP40, THREECOMP48, UNCOMPRESSED. **THREECOMP24 et STRAIGHT16** :
  les en-têtes C# ne citent aucune description publique de ces codecs, donc pas d'implémentation devinée : erreur
  `FormatError::Unsupported` nommant le codec (l'appelant ajoute le fichier). Aucun fichier TEA ne les utilise
  (vérifié, ci-dessous).
- **SKLB** : magic `0x736B6C62`, versions `1200` (offset Havok u16 à 10) et `1300`/`1301` (u32 à 12) ; l'en-tête du jeu
  avant le Havok est gardé brut (`header`).
- **PAP** : en-tête (version, id et type de modèle, variante, offsets), entrées de 40 octets (nom, type, index de
  liaison, drapeau visage ; octets bruts gardés), section Havok, section des timelines gardée brute (`timelines`).
  Écart au C# : les `.pap` « vides » du jeu (0 animation, 6 octets au lieu d'un tagfile ; TEA : m0156 `mon_sp001..006`,
  d1007 `resident/action.pap`) sont acceptés sans conteneur ; le C# lève une exception dessus.
- **Échantillonnage** (`anim::Clip`) : pose locale au temps t (s) = pose de référence, os pilotés remplacés par
  l'échantillon de leur piste (rotation normalisée), t borné à `[0, durée]` (`sample_local_unclamped` sans borne) ;
  `RootMotion::RemoveHorizontal` reproduit l'exporteur C# (X et Z de l'os 0 = pose de repos), `Keep` garde tout ;
  `anim::model_space` donne les matrices espace-modèle `M[parent] * T * R * S`.
- **TMB** : en-tête `TMLB`, tous les éléments dans l'ordre du fichier (y compris `TMDH`/`TMAL`/`TMPP`, que le C# saute),
  chacun avec ses octets bruts ; typés comme le C# : `TMDH` (longueur en images), `TMAC` (pistes), `TMTR` (entrées),
  `C009` (animation), `C012` (VFX : chemin, points d'attache, échelle/rotation/position/RGBA, visibilité). Le fichier
  entier est gardé (`raw`), car les offsets pointent hors des éléments.
  **Écart avec la consigne** : la consigne cite C011/C059 parmi les entrées typées par le C# ; `Tmb.cs` ne les type pas
  (C011 est listé par `tmb-dump` avec `ids=[]`, C059 n'apparaît dans aucun fichier TEA). Ils restent bruts, faute de
  source pour leurs champs.

### 13.3 Vérification (exécutée le 02/12)

`$env:CARGO_TARGET_DIR = "target-fmt"`, puis
`cargo test -p xivsim-xivformats --release --test anim -- --nocapture --test-threads 1` (5 tests, tous passent) :

- **Robustesse** : 7 087 copies tronquées (1/8 à 7/8) ou corrompues (bits inversés, entiers géants) des 373 fichiers
  SKLB/PAP/TMB : erreur ou valeur, **aucune panique** (en build de test, débordements vérifiés).

- **SKLB** : 38/38 fichiers de `packs/*/game` analysés ; toutes les rotations de la pose de référence sont unitaires (1e-3).
- **PAP** : 232/232 analysés (dont 7 vides, voir 13.2), 486 animations, toutes `hkaSplineCompressedAnimation` ;
  chacune échantillonnée à 0, ¼, ½, ¾ et 1 × durée (2 430 poses, valeurs finies). Codecs de rotation présents
  (nombre d'animations qui les utilisent) : POLAR32 106, THREECOMP40 385, THREECOMP48 15 ; **aucun THREECOMP24 ni
  STRAIGHT16**, donc aucune erreur « codec non pris en charge ». Avant normalisation, 410 échantillons de piste sur
  174 630 ont ||q| − 1| > 0,01 (pire 0,277 : m0354 `monster.pap` `cbbm_ded` t = 1,25 s, piste 81, spline THREECOMP40) ;
  le C# a le même résultat (le glb, normalisé, est identique), voir 13.4.
- **Clips contre les glb exportés** (`Waju-Sims/waju-sim/assets/tea/anim/*.glb` + `.anim.json`, 15 modèles) :
  **295/295 clips égaux**, à chaque clé (30 i/s) de chaque canal : translation **exacte** (écart 0), rotation à 1,2e-7
  près par composante (au signe près), échelle à 6e-7, positions espace-modèle à 7,5e-6 relatif ; ordre des joints,
  noms et hiérarchie du squelette identiques au glb. Aucun clip en échec. Rapport par clip :
  `target-fmt/xivformats-anim-report.md` (`XIVSIM_ANIM_REPORT` le remplace).
- **TMB** : 103/103 analysés et **égaux texte pour texte** à la sortie `tmb-dump` de XivExport (Release), générée par
  `powershell -File crates/xivformats/tools/xivexport_tmb_ref.ps1` (≈ 5 min, sortie `target-fmt/xivexport-ref/tmb`,
  lu dans le jeu installé). Éléments présents : TMTR 424, C012 169, TMAC 113, TMDH 103, TMAL 103, C011 91, C063 70,
  C010 63, C094 15, C124 12, C006 8, C093 7, C117 3, TMFC 3, C107 1 ; **aucun C009** dans les TMB TEA.
- Tests unitaires ajoutés (synthétiques) : entiers compactés, tagfile complet (héritage, struct en tableau, défauts,
  variante), magie et version, POLAR32/THREECOMP40/THREECOMP48, B-spline (partition de l'unité), recherche de span,
  bloc spline complet (statique, dynamique degré 1, échelle), codecs non pris en charge typés, en-têtes SKLB/PAP,
  `.pap` vide, TMB synthétique et format « 0.### » de .NET, chaîne d'os espace-modèle.

### 13.4 Limites et points ouverts

- La comparaison aux glb prouve l'égalité avec **le décodeur C#**, pas avec le jeu. La vérité terrain du C# se limite
  à un idle (ANIM.md : `cbnm_id0` contre l'enregistrement de Waju, médiane ≤ 0,0013). Les quaternions non unitaires avant
  normalisation (0,2 % des échantillons, splines THREECOMP40 rapides) peuvent être normaux (interpolation de points de
  contrôle éloignés) ou signaler une erreur de décodage commune au C# : non tranché, à revoir sur vidéo du jeu.
- Temps hors `[0, durée]` : `sample_local` borne ; le décodeur brut extrapole comme le C#.
- Additif (`blendHint` 1), animations de visage, os hors squelette : lus, pas appliqués (comme l'exporteur).
- `VfxEidRest`, lecture des timelines internes des `.pap`, typage de C010/C011/C063… : non faits.

## Annexe A. Couverture par fichier TEA (générée par `coverage_report`, exécutée le 02/12)

Résumé : MDL 262 fichiers analysés et décodés, 262 égaux à XivExport (LOD0), dont 15 modèles de boss aussi égaux au glb exporté ; MTRL 181 analysés, 181 égaux ; EID 23 analysés, 23 égaux. « os » = le modèle a des tables d'os. Fichiers des couches `packs/tea/game` et `packs/common/game`.

| format | game path | lecture | XivExport | glb exporté |
|---|---|---|---|---|
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_air01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 437 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_flam1.mdl` | v6 · 3 LOD · LOD0 1 maillages / 379 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_flam2.mdl` | v6 · 3 LOD · LOD0 2 maillages / 772 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_lig01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 3730 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_lig02.mdl` | v6 · 3 LOD · LOD0 1 maillages / 3606 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_lig06.mdl` | v6 · 1 LOD · LOD0 1 maillages / 156 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_pip02.mdl` | v6 · 3 LOD · LOD0 2 maillages / 838 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_pip03.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1607 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_pip07.mdl` | v6 · 3 LOD · LOD0 1 maillages / 344 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_pip08.mdl` | v6 · 3 LOD · LOD0 1 maillages / 584 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_pip10.mdl` | v6 · 3 LOD · LOD0 3 maillages / 1333 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_pip11.mdl` | v6 · 3 LOD · LOD0 1 maillages / 486 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_roll1.mdl` | v6 · 3 LOD · LOD0 1 maillages / 556 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_shaf3.mdl` | v6 · 1 LOD · LOD0 0 maillages / 0 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_ste01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 893 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_ste02.mdl` | v6 · 3 LOD · LOD0 1 maillages / 759 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_ste03.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1069 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_ste04.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1313 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_ste10.mdl` | v6 · 3 LOD · LOD0 1 maillages / 303 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 376 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes02.mdl` | v6 · 3 LOD · LOD0 1 maillages / 158 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes03.mdl` | v6 · 3 LOD · LOD0 1 maillages / 544 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes04.mdl` | v6 · 3 LOD · LOD0 1 maillages / 866 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes05.mdl` | v6 · 3 LOD · LOD0 1 maillages / 538 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes06.mdl` | v6 · 3 LOD · LOD0 1 maillages / 686 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes13.mdl` | v6 · 3 LOD · LOD0 1 maillages / 728 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes14.mdl` | v6 · 3 LOD · LOD0 1 maillages / 728 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes15.mdl` | v6 · 3 LOD · LOD0 1 maillages / 348 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tes16.mdl` | v6 · 3 LOD · LOD0 1 maillages / 190 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tur03.mdl` | v6 · 3 LOD · LOD0 1 maillages / 176 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a1_tur05.mdl` | v6 · 3 LOD · LOD0 1 maillages / 250 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_env02.mdl` | v6 · 3 LOD · LOD0 1 maillages / 300 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_lig03.mdl` | v6 · 2 LOD · LOD0 2 maillages / 276 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_pil11.mdl` | v6 · 2 LOD · LOD0 3 maillages / 308 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_pil12.mdl` | v6 · 2 LOD · LOD0 3 maillages / 1484 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_pil13.mdl` | v6 · 2 LOD · LOD0 5 maillages / 1594 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_pil14.mdl` | v6 · 2 LOD · LOD0 2 maillages / 2684 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_pil15.mdl` | v6 · 2 LOD · LOD0 6 maillages / 1602 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_shaf1.mdl` | v6 · 1 LOD · LOD0 0 maillages / 0 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_sli01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 646 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_tow06.mdl` | v6 · 3 LOD · LOD0 1 maillages / 145 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_tub02.mdl` | v6 · 3 LOD · LOD0 1 maillages / 732 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_tur08.mdl` | v6 · 2 LOD · LOD0 1 maillages / 52 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_twl05.mdl` | v6 · 3 LOD · LOD0 4 maillages / 3243 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_twl06.mdl` | v6 · 2 LOD · LOD0 1 maillages / 74 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_twl07.mdl` | v6 · 2 LOD · LOD0 1 maillages / 20 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_wat02.mdl` | v6 · 2 LOD · LOD0 0 maillages / 0 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_coa01.mdl` | v6 · 3 LOD · LOD0 4 maillages / 3176 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_coa02.mdl` | v6 · 3 LOD · LOD0 3 maillages / 541 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_fla01.mdl` | v6 · 1 LOD · LOD0 2 maillages / 820 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_fla02.mdl` | v6 · 1 LOD · LOD0 1 maillages / 375 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_gate1.mdl` | v6 · 1 LOD · LOD0 3 maillages / 1806 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_gea01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1230 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_ligt1.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1489 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_par02.mdl` | v6 · 1 LOD · LOD0 2 maillages / 396 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_par03.mdl` | v6 · 1 LOD · LOD0 3 maillages / 654 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_pip01.mdl` | v6 · 1 LOD · LOD0 2 maillages / 2096 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_pip02.mdl` | v6 · 1 LOD · LOD0 2 maillages / 452 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_pip03.mdl` | v6 · 1 LOD · LOD0 1 maillages / 756 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_pip04.mdl` | v6 · 1 LOD · LOD0 1 maillages / 96 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_pip05.mdl` | v6 · 1 LOD · LOD0 1 maillages / 96 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_pip08.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1112 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_shaf2.mdl` | v6 · 1 LOD · LOD0 0 maillages / 0 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_wall1.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1393 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_wall2.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1717 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_wall3.mdl` | v6 · 1 LOD · LOD0 7 maillages / 1106 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_wall4.mdl` | v6 · 1 LOD · LOD0 4 maillages / 696 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a4_yuka3.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1351 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a5_yuka2.mdl` | v6 · 1 LOD · LOD0 2 maillages / 192 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a6_bpi01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 612 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a6_lig02.mdl` | v6 · 3 LOD · LOD0 3 maillages / 734 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a6_shaf1.mdl` | v6 · 1 LOD · LOD0 0 maillages / 0 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a7_gia01.mdl` | v6 · 3 LOD · LOD0 1 maillages / 4508 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a8_anit1.mdl` | v6 · 2 LOD · LOD0 3 maillages / 1686 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a8_anit2.mdl` | v6 · 2 LOD · LOD0 1 maillages / 2157 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a8_roll1.mdl` | v6 · 1 LOD · LOD0 1 maillages / 88 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a8_roll2.mdl` | v6 · 2 LOD · LOD0 1 maillages / 640 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a8_roll3.mdl` | v6 · 1 LOD · LOD0 1 maillages / 54 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a8_roll4.mdl` | v6 · 1 LOD · LOD0 1 maillages / 88 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_cyl01.mdl` | v6 · 1 LOD · LOD0 1 maillages / 2093 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_cyl02.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1961 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_dst2a.mdl` | v6 · 1 LOD · LOD0 3 maillages / 3389 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_dst2b.mdl` | v6 · 1 LOD · LOD0 3 maillages / 2642 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_dst2c.mdl` | v6 · 1 LOD · LOD0 2 maillages / 280 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_dst2d.mdl` | v6 · 1 LOD · LOD0 3 maillages / 5012 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_gea01.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1130 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_gea02.mdl` | v6 · 1 LOD · LOD0 3 maillages / 4068 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_gea03.mdl` | v6 · 1 LOD · LOD0 5 maillages / 2996 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_pat04.mdl` | v6 · 1 LOD · LOD0 4 maillages / 810 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_ac_sky01.mdl` | v6 · 1 LOD · LOD0 1 maillages / 628 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_bdy01.mdl` | v6 · 3 LOD · LOD0 10 maillages / 4079 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_bdy02.mdl` | v6 · 3 LOD · LOD0 4 maillages / 2194 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_bdy03.mdl` | v6 · 3 LOD · LOD0 8 maillages / 1384 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_ent01.mdl` | v6 · 1 LOD · LOD0 4 maillages / 2495 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_ent02.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1822 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_ent03.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1248 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_ent04.mdl` | v6 · 1 LOD · LOD0 2 maillages / 649 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_ent05.mdl` | v6 · 1 LOD · LOD0 2 maillages / 649 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_eye01.mdl` | v6 · 3 LOD · LOD0 5 maillages / 143 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_eye02.mdl` | v6 · 3 LOD · LOD0 5 maillages / 322 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot01.mdl` | v6 · 3 LOD · LOD0 5 maillages / 5369 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot02.mdl` | v6 · 3 LOD · LOD0 5 maillages / 1627 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot03.mdl` | v6 · 3 LOD · LOD0 4 maillages / 416 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot05.mdl` | v6 · 3 LOD · LOD0 4 maillages / 1604 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot06.mdl` | v6 · 3 LOD · LOD0 9 maillages / 1076 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot10.mdl` | v6 · 3 LOD · LOD0 5 maillages / 464 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot11.mdl` | v6 · 3 LOD · LOD0 6 maillages / 1968 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot6a.mdl` | v6 · 1 LOD · LOD0 8 maillages / 2214 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot7a.mdl` | v6 · 1 LOD · LOD0 10 maillages / 4866 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fot8a.mdl` | v6 · 1 LOD · LOD0 5 maillages / 1960 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp01.mdl` | v6 · 3 LOD · LOD0 3 maillages / 56 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp01a.mdl` | v6 · 1 LOD · LOD0 4 maillages / 271 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp02.mdl` | v6 · 3 LOD · LOD0 3 maillages / 72 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp02a.mdl` | v6 · 1 LOD · LOD0 4 maillages / 372 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp03.mdl` | v6 · 3 LOD · LOD0 4 maillages / 323 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp04.mdl` | v6 · 3 LOD · LOD0 2 maillages / 223 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp05.mdl` | v6 · 3 LOD · LOD0 8 maillages / 632 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_fp06.mdl` | v6 · 3 LOD · LOD0 6 maillages / 748 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_gear1.mdl` | v6 · 1 LOD · LOD0 1 maillages / 18 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_gear2.mdl` | v6 · 1 LOD · LOD0 1 maillages / 18 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_gear3.mdl` | v6 · 1 LOD · LOD0 1 maillages / 68 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_gear4.mdl` | v6 · 1 LOD · LOD0 1 maillages / 64 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_hed02.mdl` | v6 · 3 LOD · LOD0 4 maillages / 272 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_hed03.mdl` | v6 · 3 LOD · LOD0 7 maillages / 502 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_hed04.mdl` | v6 · 3 LOD · LOD0 3 maillages / 264 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_hed05.mdl` | v6 · 3 LOD · LOD0 6 maillages / 363 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_hed1a.mdl` | v6 · 1 LOD · LOD0 18 maillages / 16528 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_saku1.mdl` | v6 · 1 LOD · LOD0 1 maillages / 486 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl01.mdl` | v6 · 3 LOD · LOD0 11 maillages / 3846 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl02.mdl` | v6 · 3 LOD · LOD0 5 maillages / 1391 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl03.mdl` | v6 · 3 LOD · LOD0 4 maillages / 1169 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl05.mdl` | v6 · 3 LOD · LOD0 5 maillages / 556 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl06.mdl` | v6 · 3 LOD · LOD0 4 maillages / 456 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl08.mdl` | v6 · 3 LOD · LOD0 3 maillages / 397 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl09.mdl` | v6 · 3 LOD · LOD0 3 maillages / 366 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl10.mdl` | v6 · 3 LOD · LOD0 4 maillages / 233 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_shl11.mdl` | v6 · 3 LOD · LOD0 3 maillages / 844 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_stm01.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1377 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_stm02.mdl` | v6 · 1 LOD · LOD0 1 maillages / 512 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_win03.mdl` | v6 · 3 LOD · LOD0 4 maillages / 600 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_win05.mdl` | v6 · 3 LOD · LOD0 2 maillages / 331 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_win06.mdl` | v6 · 3 LOD · LOD0 5 maillages / 1209 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_al_win08.mdl` | v6 · 3 LOD · LOD0 4 maillages / 150 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_ax_bdy04.mdl` | v6 · 1 LOD · LOD0 5 maillages / 439 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_ax_bdy05.mdl` | v6 · 1 LOD · LOD0 1 maillages / 26 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_ax_shl04.mdl` | v6 · 3 LOD · LOD0 5 maillages / 928 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2a9/bgparts/d2a9_ax_win04.mdl` | v6 · 1 LOD · LOD0 5 maillages / 576 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_a0_env00.mdl` | v6 · 1 LOD · LOD0 1 maillages / 24 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_bdy01.mdl` | v6 · 1 LOD · LOD0 12 maillages / 4411 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_bdy02.mdl` | v6 · 1 LOD · LOD0 4 maillages / 2194 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_bdy03.mdl` | v6 · 1 LOD · LOD0 8 maillages / 1384 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_bdy04.mdl` | v6 · 1 LOD · LOD0 5 maillages / 439 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_bdy05.mdl` | v6 · 1 LOD · LOD0 1 maillages / 26 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_ent01.mdl` | v6 · 1 LOD · LOD0 3 maillages / 2495 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_ent02.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1822 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_ent03.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1248 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_ent04.mdl` | v6 · 1 LOD · LOD0 2 maillages / 649 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_ent05.mdl` | v6 · 1 LOD · LOD0 2 maillages / 649 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_eye01.mdl` | v6 · 1 LOD · LOD0 5 maillages / 143 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_eye02.mdl` | v6 · 1 LOD · LOD0 4 maillages / 322 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot01.mdl` | v6 · 1 LOD · LOD0 4 maillages / 5295 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot02.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1596 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot03.mdl` | v6 · 1 LOD · LOD0 3 maillages / 416 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot05.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1604 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot06.mdl` | v6 · 1 LOD · LOD0 9 maillages / 1076 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot10.mdl` | v6 · 1 LOD · LOD0 4 maillages / 464 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot11.mdl` | v6 · 1 LOD · LOD0 5 maillages / 1968 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot6a.mdl` | v6 · 1 LOD · LOD0 8 maillages / 2214 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot7a.mdl` | v6 · 1 LOD · LOD0 10 maillages / 5107 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fot8a.mdl` | v6 · 1 LOD · LOD0 5 maillages / 1960 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp01.mdl` | v6 · 1 LOD · LOD0 3 maillages / 56 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp01a.mdl` | v6 · 1 LOD · LOD0 4 maillages / 271 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp02.mdl` | v6 · 1 LOD · LOD0 2 maillages / 72 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp02a.mdl` | v6 · 1 LOD · LOD0 4 maillages / 372 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp03.mdl` | v6 · 1 LOD · LOD0 4 maillages / 323 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp04.mdl` | v6 · 1 LOD · LOD0 2 maillages / 223 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp05.mdl` | v6 · 1 LOD · LOD0 7 maillages / 632 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_fp06.mdl` | v6 · 1 LOD · LOD0 6 maillages / 748 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_gear1.mdl` | v6 · 1 LOD · LOD0 1 maillages / 18 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_gear2.mdl` | v6 · 1 LOD · LOD0 1 maillages / 18 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_gear3.mdl` | v6 · 1 LOD · LOD0 1 maillages / 68 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_gear4.mdl` | v6 · 1 LOD · LOD0 1 maillages / 64 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_hed02.mdl` | v6 · 1 LOD · LOD0 4 maillages / 272 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_hed03.mdl` | v6 · 1 LOD · LOD0 5 maillages / 505 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_hed04.mdl` | v6 · 1 LOD · LOD0 3 maillages / 264 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_hed05.mdl` | v6 · 1 LOD · LOD0 5 maillages / 363 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_hed1a.mdl` | v6 · 1 LOD · LOD0 17 maillages / 30042 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_saku1.mdl` | v6 · 1 LOD · LOD0 1 maillages / 486 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl01.mdl` | v6 · 1 LOD · LOD0 11 maillages / 7714 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl02.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1391 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl03.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1169 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl04.mdl` | v6 · 1 LOD · LOD0 4 maillages / 928 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl05.mdl` | v6 · 1 LOD · LOD0 5 maillages / 556 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl06.mdl` | v6 · 1 LOD · LOD0 4 maillages / 456 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl08.mdl` | v6 · 1 LOD · LOD0 3 maillages / 397 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl09.mdl` | v6 · 1 LOD · LOD0 3 maillages / 366 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl10.mdl` | v6 · 1 LOD · LOD0 3 maillages / 233 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl11.mdl` | v6 · 1 LOD · LOD0 3 maillages / 844 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl12.mdl` | v6 · 1 LOD · LOD0 7 maillages / 3076 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_shl13.mdl` | v6 · 1 LOD · LOD0 7 maillages / 3076 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_stm01.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1377 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_stm02.mdl` | v6 · 1 LOD · LOD0 1 maillages / 500 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_win03.mdl` | v6 · 1 LOD · LOD0 4 maillages / 600 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_win04.mdl` | v6 · 1 LOD · LOD0 4 maillages / 576 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_win05.mdl` | v6 · 1 LOD · LOD0 2 maillages / 331 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_win06.mdl` | v6 · 1 LOD · LOD0 4 maillages / 1207 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_al_win08.mdl` | v6 · 1 LOD · LOD0 3 maillages / 150 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p0_batl1.mdl` | v6 · 1 LOD · LOD0 1 maillages / 3 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p0_batl2.mdl` | v6 · 1 LOD · LOD0 1 maillages / 3 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p1_boss1.mdl` | v6 · 1 LOD · LOD0 13 maillages / 10627 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p1_tub01.mdl` | v6 · 1 LOD · LOD0 1 maillages / 717 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p1_tub03.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1108 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p1_tub04.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1108 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p1_twl02.mdl` | v6 · 1 LOD · LOD0 4 maillages / 3080 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p1_twl04.mdl` | v6 · 1 LOD · LOD0 4 maillages / 9699 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p2_bos05.mdl` | v6 · 1 LOD · LOD0 5 maillages / 1792 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p2_boss2.mdl` | v6 · 1 LOD · LOD0 6 maillages / 3489 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p2_yuka1.mdl` | v6 · 1 LOD · LOD0 6 maillages / 2658 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p2_yuka2.mdl` | v6 · 1 LOD · LOD0 4 maillages / 6133 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p3_flo02.mdl` | v6 · 1 LOD · LOD0 9 maillages / 21527 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p3_gea01.mdl` | v6 · 1 LOD · LOD0 2 maillages / 2176 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p3_gea02.mdl` | v6 · 1 LOD · LOD0 5 maillages / 8418 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p3_gea04.mdl` | v6 · 1 LOD · LOD0 3 maillages / 1966 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p3_jik01.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1243 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_bgea1.mdl` | v6 · 1 LOD · LOD0 2 maillages / 2372 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_bgea2.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1022 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_bgea3.mdl` | v6 · 1 LOD · LOD0 3 maillages / 1110 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_bgea4.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1614 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_cgea1.mdl` | v6 · 1 LOD · LOD0 2 maillages / 637 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_cgea2.mdl` | v6 · 1 LOD · LOD0 1 maillages / 1937 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_ck1.mdl` | v6 · 1 LOD · LOD0 8 maillages / 4238 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_ck2.mdl` | v6 · 1 LOD · LOD0 9 maillages / 5745 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_gear0.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1096 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_hand1.mdl` | v6 · 1 LOD · LOD0 2 maillages / 170 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_hand2.mdl` | v6 · 1 LOD · LOD0 2 maillages / 178 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_have1.mdl` | v6 · 1 LOD · LOD0 3 maillages / 6826 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_have2.mdl` | v6 · 1 LOD · LOD0 6 maillages / 22076 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_have3.mdl` | v6 · 1 LOD · LOD0 6 maillages / 8680 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_have4.mdl` | v6 · 1 LOD · LOD0 2 maillages / 3287 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_have5.mdl` | v6 · 1 LOD · LOD0 2 maillages / 3904 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_have6.mdl` | v6 · 1 LOD · LOD0 2 maillages / 6824 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_shaf1.mdl` | v6 · 1 LOD · LOD0 3 maillages / 1328 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_shaf2.mdl` | v6 · 1 LOD · LOD0 2 maillages / 1110 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_yuka1.mdl` | v6 · 1 LOD · LOD0 15 maillages / 53716 sommets | égal (+2 boîtes) | — |
| mdl | `bg/ex1/02_dra_d2/alx/d2az/bgparts/d2az_p4_yuka2.mdl` | v6 · 1 LOD · LOD0 5 maillages / 10816 sommets | égal (+2 boîtes) | — |
| mdl | `chara/demihuman/d1007/obj/equipment/e0006/model/d1007e0006_top.mdl` | v6 · 3 LOD · LOD0 1 maillages / 7743 sommets · os | égal (+2 boîtes) | equal (`jagd_doll.glb`) |
| mdl | `chara/monster/m0072/obj/body/b0001/model/m0072b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1655 sommets · os | égal (+2 boîtes) | equal (`gelid_gaol.glb`) |
| mdl | `chara/monster/m0156/obj/body/b0001/model/m0156b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 24 sommets · os | égal (+2 boîtes) | equal (`plasmasphere.glb`) |
| mdl | `chara/monster/m0260/obj/body/b0001/model/m0260b0001.mdl` | v6 · 3 LOD · LOD0 2 maillages / 6241 sommets · os | égal (+2 boîtes) | equal (`living_liquid.glb`) |
| mdl | `chara/monster/m0261/obj/body/b0002/model/m0261b0002.mdl` | v6 · 3 LOD · LOD0 1 maillages / 3148 sommets · os | égal (+2 boîtes) | equal (`liquid_hand.glb`) |
| mdl | `chara/monster/m0271/obj/body/b0001/model/m0271b0001.mdl` | v5 · 3 LOD · LOD0 1 maillages / 24 sommets · os | égal (+2 boîtes) | equal (`embolus.glb`) |
| mdl | `chara/monster/m0287/obj/body/b0001/model/m0287b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 54 sommets · os | égal (+2 boîtes) | equal (`liquid_rage.glb`) |
| mdl | `chara/monster/m0300/obj/body/b0001/model/m0300b0001.mdl` | v6 · 3 LOD · LOD0 4 maillages / 47890 sommets · os | égal (+2 boîtes) | equal (`brute_justice.glb`) |
| mdl | `chara/monster/m0315/obj/body/b0001/model/m0315b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1750 sommets · os | égal (+2 boîtes) | equal (`steam_chakram.glb`) |
| mdl | `chara/monster/m0321/obj/body/b0001/model/m0321b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 1176 sommets · os | égal (+2 boîtes) | equal (`true_heart.glb`) |
| mdl | `chara/monster/m0331/obj/body/b0001/model/m0331b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 790 sommets · os | égal (+2 boîtes) | equal (`shanoa.glb`) |
| mdl | `chara/monster/m0354/obj/body/b0001/model/m0354b0001.mdl` | v6 · 3 LOD · LOD0 2 maillages / 34328 sommets · os | égal (+2 boîtes) | equal (`alexander_prime.glb`) |
| mdl | `chara/monster/m0360/obj/body/b0001/model/m0360b0001.mdl` | v6 · 3 LOD · LOD0 2 maillages / 17867 sommets · os | égal (+2 boîtes) | — |
| mdl | `chara/monster/m0361/obj/body/b0001/model/m0361b0001.mdl` | v6 · 3 LOD · LOD0 2 maillages / 17863 sommets · os | égal (+2 boîtes) | equal (`cruise_chaser.glb`) |
| mdl | `chara/monster/m0368/obj/body/b0001/model/m0368b0001.mdl` | v6 · 3 LOD · LOD0 1 maillages / 214 sommets · os | égal (+2 boîtes) | equal (`judgment_crystal.glb`) |
| mdl | `chara/monster/m0597/obj/body/b0001/model/m0597b0001.mdl` | v6 · 3 LOD · LOD0 4 maillages / 52211 sommets · os | égal (+2 boîtes) | — |
| mdl | `chara/monster/m0598/obj/body/b0001/model/m0598b0001.mdl` | v6 · 3 LOD · LOD0 6 maillages / 58045 sommets · os | égal (+2 boîtes) | equal (`perfect_alexander.glb`) |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a0_uvsc1a.mtrl` | `bguvscroll.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_blak1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_emi01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_flor1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_flor2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_g0003a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_g0005a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_lig01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_lig02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_lig03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_pipe1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_pipe2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_pipe3a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_pipe4a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_pipe5a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_ring1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_shaf1a.mtrl` | `lightshaft.shpk` · 2 tex · 0 clés · 7 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_shaf3a.mtrl` | `lightshaft.shpk` · 1 tex · 0 clés · 7 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_ste01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_ste02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_ste03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_ste04a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_tes01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_wall1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a1_wall2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a2_flor2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a2_pill1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a2_wall1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a2_wall2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_ami01a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_env01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_flor2b.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_met01x.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_meta1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_net01a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_pil11a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_pil12a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_pil13a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_pil14a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_sil01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_tub01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_wall2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_yuka1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a3_yuka2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_coa01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_coa02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_coa03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_gate1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_par03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_par04a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_par05a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_pip01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_wall1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_wall2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_wall3a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a4_wall4a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a9_heda1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a9_heda2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a9_heda3a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_a9_heda4a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_cyl01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_flo03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_flo04a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_gea01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_gea02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_met02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_met03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_met04a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_met06a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_ac_sky01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/common/material/d2a0_w1_watr1a.mtrl` | `water.shpk` · 2 tex · 1 clés · 31 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_a0_blk01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_a0_ger01a.mtrl` | `bg.shpk` · 4 tex · 1 clés · 13 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_a0_meta0a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_ent01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_ent02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_lig01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_lig01b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met01b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met04a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met04b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 27 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met05a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met06a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met07a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met08a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met09a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met09b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 27 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_met10a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_metl0b.mtrl` | `bg.shpk` · 6 tex · 1 clés · 27 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2a9/material/d2a9_al_stm01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_ent01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_ent02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_gear1a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_heda1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_heda2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_heda3a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_heda4a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_lig01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_lig01b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met04a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met04b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 27 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met05a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met06a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met07a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met08a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met09a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met09b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 27 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met10a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met11a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met12a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met13a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_met19a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_meta0a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_al_stm01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p2_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_clok0a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_clok1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_clok2a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met00a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met01b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met02a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met04a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met05a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met11a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met12a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met13a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met20a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met21a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met30a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met31a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_met40a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/alx/d2az/material/d2az_p4_net01a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2d2_al_metl0a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met01a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met01b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met03a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met04b.mtrl` | `bg.shpk` · 3 tex · 1 clés · 27 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met05a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met06a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met07a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met08a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `bg/ex1/02_dra_d2/fld/d2f2/material/d2f2_al_met10a.mtrl` | `bg.shpk` · 3 tex · 1 clés · 19 constantes | égal | — |
| mtrl | `bgcommon/world/itm/001/material/lod_dummy1a.mtrl` | `bg.shpk` · 3 tex · 0 clés · 18 constantes | égal | — |
| mtrl | `chara/demihuman/d1007/obj/equipment/e0006/material/v0001/mt_d1007e0006_top_a.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0072/obj/body/b0001/material/v0002/mt_m0072b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 3 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0156/obj/body/b0001/material/v0001/mt_m0156b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0260/obj/body/b0001/material/v0001/mt_m0260b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0260/obj/body/b0001/material/v0001/mt_m0260b0001_b.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0261/obj/body/b0002/material/v0001/mt_m0261b0002_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0271/obj/body/b0001/material/v0001/mt_m0271b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0287/obj/body/b0001/material/v0001/mt_m0287b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0300/obj/body/b0001/material/v0001/mt_m0300b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0300/obj/body/b0001/material/v0001/mt_m0300b0001_b.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0300/obj/body/b0001/material/v0001/mt_m0300b0001_c.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0300/obj/body/b0001/material/v0001/mt_m0300b0001_d.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0315/obj/body/b0001/material/v0001/mt_m0315b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0321/obj/body/b0001/material/v0001/mt_m0321b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0331/obj/body/b0001/material/v0001/mt_m0331b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0354/obj/body/b0001/material/v0001/mt_m0354b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0360/obj/body/b0001/material/v0001/mt_m0360b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0360/obj/body/b0001/material/v0001/mt_m0360b0001_b.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0361/obj/body/b0001/material/v0001/mt_m0361b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0361/obj/body/b0001/material/v0001/mt_m0361b0001_b.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0368/obj/body/b0001/material/v0001/mt_m0368b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0597/obj/body/b0001/material/v0001/mt_m0597b0001_a.mtrl` | `characterlegacy.shpk` · 4 tex · 2 clés · 6 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0597/obj/body/b0001/material/v0001/mt_m0597b0001_b.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0597/obj/body/b0001/material/v0001/mt_m0597b0001_c.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0598/obj/body/b0001/material/v0001/mt_m0598b0001_a.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0598/obj/body/b0001/material/v0001/mt_m0598b0001_b.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0598/obj/body/b0001/material/v0001/mt_m0598b0001_c.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| mtrl | `chara/monster/m0598/obj/body/b0001/material/v0001/mt_m0598b0001_d.mtrl` | `characterlegacy.shpk` · 3 tex · 1 clés · 5 constantes · table DT | égal | — |
| eid | `chara/demihuman/d1007/skeleton/base/b0001/eid_d1007b0001.eid` | version 2101 · 35 points | égal | — |
| eid | `chara/human/c0101/skeleton/base/b0001/eid_c0101b0001.eid` | version 2101 · 50 points | égal | — |
| eid | `chara/human/c0201/skeleton/base/b0001/eid_c0201b0001.eid` | version 2101 · 50 points | égal | — |
| eid | `chara/human/c0301/skeleton/base/b0001/eid_c0301b0001.eid` | version 2101 · 50 points | égal | — |
| eid | `chara/human/c0801/skeleton/base/b0001/eid_c0801b0001.eid` | version 2101 · 51 points | égal | — |
| eid | `chara/human/c1401/skeleton/base/b0001/eid_c1401b0001.eid` | version 2101 · 49 points | égal | — |
| eid | `chara/human/c1601/skeleton/base/b0001/eid_c1601b0001.eid` | version 2101 · 49 points | égal | — |
| eid | `chara/monster/m0072/skeleton/base/b0001/eid_m0072b0001.eid` | version 2101 · 16 points | égal | — |
| eid | `chara/monster/m0156/skeleton/base/b0001/eid_m0156b0001.eid` | version 2101 · 21 points | égal | — |
| eid | `chara/monster/m0260/skeleton/base/b0001/eid_m0260b0001.eid` | version 2101 · 20 points | égal | — |
| eid | `chara/monster/m0261/skeleton/base/b0001/eid_m0261b0001.eid` | version 2101 · 22 points | égal | — |
| eid | `chara/monster/m0271/skeleton/base/b0001/eid_m0271b0001.eid` | version 2101 · 20 points | égal | — |
| eid | `chara/monster/m0287/skeleton/base/b0001/eid_m0287b0001.eid` | version 2101 · 5 points | égal | — |
| eid | `chara/monster/m0300/skeleton/base/b0001/eid_m0300b0001.eid` | version 2101 · 23 points | égal | — |
| eid | `chara/monster/m0315/skeleton/base/b0001/eid_m0315b0001.eid` | version 2101 · 10 points | égal | — |
| eid | `chara/monster/m0321/skeleton/base/b0001/eid_m0321b0001.eid` | version 2101 · 10 points | égal | — |
| eid | `chara/monster/m0331/skeleton/base/b0001/eid_m0331b0001.eid` | version 2101 · 12 points | égal | — |
| eid | `chara/monster/m0354/skeleton/base/b0001/eid_m0354b0001.eid` | version 2101 · 13 points | égal | — |
| eid | `chara/monster/m0360/skeleton/base/b0001/eid_m0360b0001.eid` | version 2101 · 20 points | égal | — |
| eid | `chara/monster/m0361/skeleton/base/b0001/eid_m0361b0001.eid` | version 2101 · 25 points | égal | — |
| eid | `chara/monster/m0368/skeleton/base/b0001/eid_m0368b0001.eid` | version 2101 · 3 points | égal | — |
| eid | `chara/monster/m0597/skeleton/base/b0001/eid_m0597b0001.eid` | version 2101 · 23 points | égal | — |
| eid | `chara/monster/m0598/skeleton/base/b0001/eid_m0598b0001.eid` | version 2101 · 22 points | égal | — |

