# Placeholders sans fichiers du jeu

Le pack public n'a pas de dossier `game/` : ni textures, ni icônes, ni effets, ni modèles. Le simulateur doit rester lisible et jouable. Les placeholders sont des primitives du moteur (cylindres, disques, anneaux, pastilles, texte de la police embarquée) et des DONNÉES publiques du pack (ids, rayons, couleurs `#rrggbb`). Aucun fichier du jeu, aucune forme tracée d'après une texture.

## Ce qui est dessiné
- Monstres : cylindre de l'emprise du hitbox (`ids.toml` `hitbox`) et de la hauteur du pack, anneau d'emprise, coin d'orientation (`game/scene.rs`). Cachés dès que le modèle du jeu s'affiche.
- Liens (tethers) : la ligne reprend la couleur de son id (`placeholders.colors.toml` `[tether]`).
- Pastilles au-dessus des porteurs (`game/placeholders.rs`) : pour chaque `[[indicator]]` de `placeholders.toml` (statut par nom logique, éventuellement avec `param` ; marqueur de tête par id ; marqueur visuel par préfixe, p. ex. `limit_cut_` ; `label_tag` = le libellé d'un PNJ portant cette étiquette). Texte = glyphe du pack (lettre grecque d'un Nisi, numéro de Limit Cut), nom officiel du statut par id (`game.<langue>.toml`) ou libellé court `short` (clé de message du pack, 4 langues) quand le nom est trop long. Les textes suivent la langue courante de l'interface (`Tr`), à chaud. Couleur = celle du statut / marqueur (ou `color`, clé `[npc]` du thème). Elles suivent le statut : rien ne reste après sa fin ; un marqueur de tête du jeu n'a pas d'évènement de retrait, `life_s` (durée du pack : cast, durée de statut) borne donc son affichage. Une même pastille (texte + couleur) n'est dessinée qu'une fois.
- Placement : la pile de pastilles est AU-DESSUS de la plaque de nom de l'interface (point de tête de `screen_points`), la première pastille en haut ; sans plaque (PNJ non ciblable, corps d'un joueur), la pile est juste au-dessus du point et le nom du PNJ (nom officiel par id) est la pastille du bas.
- Zone au sol autour du porteur d'un marqueur (`[[zone]]` : `icon` ou `marker`, `radius` = rayon de la mécanique dans ses params, `life_s`, couleur du lock-on de `color_icon`) : disque centré sur le porteur, qui le suit et disparaît avec le marqueur. Inception : marqueur visuel `target` (retiré à la chute du cristal), Optical Sight : icônes 62 / 139 (5,1 s = du cast à la résolution).
- `[[zone]]` : `inner_radius` fait un donut (de `inner_radius` à `radius`, anneau vif sur le bord intérieur), `color` = clé `[telegraph]` du thème. Enumeration : icône 65, rayon 5,0 (ENUM_R), 5,1 s. Donut de projection de Fate Calibration β : marqueur visuel `film_donut` posé par `beta_film_donut` sur l'Alexander qui a sauté et retiré par `fate_cast_end` (fin du film), rayons 8 (DONUT_IN) à 60 (« donut 8-60 », P4:2141).
- Options : le tableau d'accueil envoie TOUJOURS `--option id=on|off` ; sa valeur par défaut tient donc compte de `[options]` (`game::load::placeholder_options`), sinon l'option restait coupée et aucune pastille de clone ne s'affichait.
- Zone au sol d'un objet d'évènement porté par un PNJ (`[[companion]]` + `fx.toml [companions]`) : disque du rayon déclaré, vie = celle du PNJ.
- Repères au sol (A B C D 1 2 3 4) : disque / carré au sol, colonne fine translucide à la couleur du repère et lettre blanche sur pastille sombre cerclée de cette couleur au-dessus de la colonne (le placement des étiquettes écran tient compte de `UiScale`). Colonne et pastille disparaissent avec le disque quand l'effet du jeu s'affiche.
- Liens : ligne opaque non éclairée de 0,22 y, couleur de l'id du lien ; sans couleur connue, gris clair neutre.
- `[options]` de `placeholders.toml` : options du pack (`pack.toml`) activées par défaut tant que les fichiers du jeu manquent (`show_clone_text` : les mots révélés par chaque clone de Fate Calibration, en pastille). Une option posée par l'appelant n'est pas touchée.

## Quand
Seulement si le pack n'a pas `game/index.toml` (`PhData::active`). Avec les fichiers du jeu, rien de tout cela ne s'affiche en plus : les effets du jeu sont l'affichage. Les formes de snapshot des attaques (zones, cônes, lignes) s'affichent déjà sans fichiers : pas de doublon.

## Couleurs
`tools/placeholder-colors` (à lancer à la main, il lit `packs/<id>/game` et la base) écrit `packs/<id>/placeholders.colors.toml` : statut = teinte moyenne pondérée par la saturation de l'icône hors bordure ; lien, marqueur de tête, objet d'évènement = clés de couleur `Col/RGB` des particules de l'`.avfx`, normalisées au canal le plus clair, puis la clé la PLUS SATURÉE (saturation HSV, la première à égalité), pas une moyenne : une moyenne délave vers le gris / jaune et deux liens deviennent indiscernables. Aucune valeur réglée à l'œil ; une entrée sans teinte est écrite `NO HUE` et signalée, pas corrigée.

`cargo run --manifest-path tools/placeholder-colors/Cargo.toml -- packs/tea`

Schéma : `PlaceholdersToml` (`crates/pack/src/schema.rs`), vérifié par `cli check` (couleurs `#rrggbb`, un seul des trois sélecteurs par indicateur, statut présent dans `ids.toml`).
