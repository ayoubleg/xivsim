# Interface (crates/app/src/ui)

Première version réelle de l'interface dans le moteur (Bevy UI 0.20.1), la même dans l'exe et dans le navigateur.
Elle lit **seulement** la vue du client de session (`game::Shown`) et les données statiques du pack (`game::Static`),
et n'envoie **que** des `PlayerCommand` / contrôles d'hôte par le client (`game::Outbox`), exactement comme le fera le
multijoueur.

## 1. Direction : Strike × FFXIV

Base : la direction **Strike** de la maquette (`docs/ui-mockup/build/styles/20-strike.css`), préférée à Signal le
02/12 à 15 h 15 — plaques inclinées, ombres portées franches, titres condensés italiques épais, focus en cadre épais
avec un pointeur. Puis, à votre demande (« ça fait pas du tout Final Fantasy »), rapprochée du langage du HUD de FFXIV,
**dessiné par nous** (aucune texture ni police de l'interface du jeu) :

| Convention du HUD de FFXIV | Ce que le kit en fait |
|---|---|
| fenêtres en ardoise sombre translucide, léger dégradé vertical | `panel_top #2c2f36 → panel_bottom #131418`, alpha 0,94 (0,82 pour les widgets du combat, qui laissent voir la scène) |
| fin cadre clair, plus lumineux en haut | bord de 1 px `#fff0d0` à 62 % en haut qui descend vers du blanc à 14 % (shader de plaque, `shape.y`) |
| reflet doux sous le bord haut | « sheen » : bande claire exponentielle sous le bord (shader, `shape.z`) |
| titres et accents or / crème | en-têtes `#f0dca4`, interaction et sélection or `#f0c45a` (le jaune vif de Strike devient l'or du jeu) |
| texte blanc chaud lisible sur la scène | encre `#f6f2e9` + ombre de texte noire 1 px (`TextShadow`) sur **tout** le texte du kit |
| barres fines avec un reflet | piste noire à 70 % + cadre clair 1 px, remplissage en dégradé, reflet blanc sur la moitié haute |
| barre d'incantation dorée | `cast_from #d98f22 → cast_to #ffe08a` |
| couleurs de rôle | tank `#4a7be0`, soigneur `#52ad42`, DPS `#d0473e` (plaques de rôle inclinées, avec reflet) |
| icône de job partout où il y a un personnage | badge de job dans un cadre à la couleur du rôle : liste de groupe, barre de cible, cible focalisée, plaques de nom |
| listes compactes et denses | lignes de 30 px, deux lignes de texte (rôle · pilote / job), statuts en icônes avec le temps restant dessous |

Ce qui reste de Strike : plaques **inclinées** (boutons, onglets, puces, jetons), coins coupés en diagonale des
panneaux (haut-droite ; bas-gauche pour les widgets du combat), **ombre portée franche** (3 px, 5 px pour les grands
panneaux ; un bouton pressé glisse dans son ombre), titres **Barlow Condensed gras italique** (l'italique est
synthétisé par le moteur de texte : aucun fichier italique n'est embarqué), touches en capsules blanches, **focus** en
cadre or de 3 px avec ombre et un pointeur ▶ qui oscille.

Jetons complets : `crates/app/src/ui/kit/theme.rs` (`Theme::strike_xiv_dark`). Thème clair : pas fait. Un second
thème, **FFXIV** (§1b), existe à côté : Strike reste le thème par défaut.

### 1b. Thèmes (données choisies à l'exécution)

Le style est une **donnée** : la ressource `Theme` (`kit/theme.rs`) porte tous les jetons, et `Theme::by_id(id)` en
construit un parmi `THEMES = ["strike", "ffxiv"]` (le premier est le défaut).

| Jeton | Rôle | Strike | FFXIV |
|---|---|---|---|
| champs `Color` de `Theme` (~90) | fonds, encres, cadres, rôles, barres, cast, bandes, plaques de rôle… | ardoise + or vif | ardoise translucide + or sourd, boutons sombres |
| `geo.round` | plaques arrondies (shader, forme 3) au lieu d'inclinées / à coins coupés | non | oui |
| `geo.corner_scale`, `round_min` | rayon = classe de taille du kit (`widgets::cut::*`) × échelle, mini | — | 0,4 ; 2 px |
| `geo.shadow_scale` | ombre portée franche (et la place qu'elle réserve dans le nœud) | 1 (3 / 5 px) | 0 |
| `geo.edge_px`, `geo.focus_px` | épaisseur du liseré / du cadre de focus | 1 / 3 | 1 / 2 |
| `geo.sheen_scale` | reflet sous le bord haut des plaques | 1 | 0,55 |
| `typo.*` (neuf `Spec` : face, taille, graisse, italique, interlettrage) | typographie des styles `Style::H1…Tiny` | Barlow Condensed gras italique, mono pour les chiffres | Barlow (déjà embarquée, OFL) droite, Condensed pour étiquettes |
| `typo.caps` | titres, boutons, étiquettes en capitales | oui | non (casse mixte) |
| `typo.shadow`, `text_edge` | ombre / contour du texte | 1 px noir 85 % | idem |
| `bg_glow`, `head_band`, `head_rule`, `bar_sheen_*`, `on_sel` | lueur de fond, bandeau et filet d'en-tête, reflet de barre, encre d'un bouton « actif » | — | — |

**Changement à chaud** (`kit/skin.rs`) : réglages > Vidéo > Thème (accueil et menu pause) écrit `UiSettings.theme`
(`ui.json` / `localStorage`, clé `theme`) ; `skin::pick` remplace la ressource `Theme`, puis `skin::retheme` corrige ce
qui est déjà à l'écran : matériaux de plaque réécrits sur place, chaque couleur d'un nœud (texte, fond, bordure, points
de dégradé, ombres, `InkSet`) qui vaut un jeton de l'ancien thème prend le même jeton du nouveau (l'alpha suit le
rapport), textes re-typographiés (`StyleTag`), plaques recalculées (rayon, liseré, place d'ombre : `PlateGeo`),
libellés re-rendus (capitales ou non). Une couleur qui n'est pas un jeton (mélange calculé à la construction) garde sa
valeur jusqu'à ce que son système la réécrive depuis le thème vivant, ce que fait le HUD à chaque changement d'état.
Le test `skin::tests` vérifie que les deux thèmes ont les mêmes jetons.

**Ajouter un thème** : (1) un constructeur `Theme::<nom>()` dans `theme.rs` (partir de `..Theme::strike_xiv_dark()` et
ne changer que ce qui diffère ; une `Geometry` et un `Typo` dédiés si besoin) ; (2) son identifiant dans `THEMES` et
dans `Theme::by_id` ; (3) les clés `ui-theme-<id>` dans `locales/{en,fr}.ftl`. Rien d'autre : le sélecteur, la
sauvegarde, le changement à chaud et les captures (`--ui-theme <id>`) le prennent. **Règle** : aucun écran ne porte de
couleur, de rayon, d'ombre ou de police en dur — toute valeur de style vient de `Theme` (les constantes
`widgets::cut::*` ne sont que des classes de taille que le thème transforme en rayon ou en inclinaison).

**Ce qui reste différent du jeu (thème FFXIV)** : police Barlow, pas Axis / Jupiter (les polices du jeu ne sont pas
libres) ; fenêtres sans l'ornement d'angle ni le double liseré des vraies fenêtres ; pas de dégradé de barre de PV à
trois tons ni de texte de PV en chiffres blancs sur la barre ; liste d'équipe avec cadre (le jeu n'en a pas) ; barres
de statuts du pack (icônes du pack, inchangées) ; la lueur dorée de la barre de cast est un dégradé, pas la texture du
jeu. **Échelle** (`settings::effective_scale`) : échelle automatique (100 %) = min(hauteur / 1080, largeur / 1920) (0,667 en 720p, 1,0 en 1080p,
1,333 en 1440p, 2,0 en 4K), le réglage est un facteur 50 / 75 / 100 / 125 / 150 / 175 / 200 % de cette échelle (R36, sans plafond ;
`ui.json` : `scale` + `scale_v`, un fichier sans `scale_v` est migré une fois : ancien 1,0 -> 150 %, ancien 0,75 -> 125 % ; option
`--ui-scale <pourcent>` pour les captures, sans sauvegarde) : le HUD garde la même taille relative à toute résolution. Fenêtres
compactes (téléphone) : règle inchangée. Les textes FDT sont des images en haute résolution étirées au-delà de 2x (un peu doux en 4K) [ouvert].

### 1c. Mode « disposition du HUD » (`fight/hudlayout.rs`)

**F9**, le bouton « UI Edit » du menu Échap (clé `ui-pause-layout`, ferme le menu) ou le bouton « Terminer » entrent / sortent du mode.
Textes dans `locales/{en,fr}.ftl` (`ui-hudlayout-*`). Thème ffxiv : le cadre d'un élément épouse ce qu'il dessine (union de ses images et
textes, `hudlayout::tighten`), pas la boîte de la ULD (celle de la liste d'équipe fait 380 × 408 pour une colonne plus étroite).
Aide de capture : `--ui-layout-do "<s>:<verbe>[:<id>[:<x>:<y>]],..."` (`edit`, `hide`, `show`, `move`, `reset`, au temps de phase `s`). Chaque élément du HUD (`Elem` sur sa racine : thème strike = panneaux
`info, party, enmity, target, focus, actions, timeline` ; thème ffxiv = `g-party, g-enemy, g-target, g-cast, g-bar`, plus `info`,
`timeline`) montre un cadre, se glisse à la souris (borné à l'écran) et a un bouton Cacher / Afficher ; la frise (`frise`) et la barre
d'aide (`help`) se cachent seulement (pleine largeur). « Réinitialiser » oublie les positions du thème courant. Position = coin d'écran le
plus proche + fraction de la largeur / hauteur de l'écran (`HudSlot`, `ui.json` / `localStorage`, clé `hud`, par thème : `"<thème>/<id>"`),
donc stable de 720p à 4K à toute échelle ; natif et web (même fichier de réglages). Défaut : le thème strike garde la position de ses
panneaux ; le thème ffxiv empile ses éléments (`default_of` : liste d'équipe 408 px, inimitié dessous, cible en haut au centre, hotbar
puis cast du joueur au-dessus de la frise) pour ne rien chevaucher. Les statuts et le cast du boss sont dans la barre de cible / la liste d'équipe
(ils suivent leur élément). Pas de mini-carte dans ce HUD. Ouvert : éléments déplaçables du thème strike dont la racine est pleine largeur.

**Règle de mise en page responsive (tous les écrans).** Aucun panneau ne sort de l'écran, quelles que soient la taille
de fenêtre (redimensionnement à chaud compris) et l'échelle d'interface : largeur flexible (`flex_grow`, `flex_basis`,
`min_width`, `max_width`) au lieu d'un `px` fixe ; les colonnes passent l'une sous l'autre (`flex_wrap`) quand la largeur
ne suffit pas ; si la hauteur ne suffit pas le contenu défile (molette, doigt, et le focus clavier / manette fait défiler
jusqu'à l'élément). Les dimensions sont des jetons de `Geometry` (`panel_basis`, `panel_min`, `panel_max`, `kit/theme.rs`),
pas des valeurs en dur. Modèle : l'accueil (`home.rs`, `scroll_page`). Écrans qui ont encore le défaut (largeur `px` fixe,
non refaits) : le débrief (`fight/debrief.rs`, `width: px(560)`), la fenêtre des joueurs (`fight/pause.rs`).

Accueil : une grille de colonnes égales (même base, mêmes bords, même marge intérieure de 14, mêmes sélecteurs de 240),
sans défilement à 1920 x 1080 (donc à 1280 x 720, l'échelle automatique donnant la même surface logique ; le défilement
reste un recours quand la fenêtre est plus petite). Colonne 1 : « Je veux » (`ui-home-mode`) puis le panneau du combat
(sélecteur « Combat », phase, départ, strat, siège, **options de ce combat** déclarées par le pack, Commencer). Colonne 2
(seulement en mode « créer / rejoindre ») : la carte de la session. Colonne 3 : **Réglages** (langue, échelle, thème,
étiquette des joueurs, télégraphes, **disposition du clavier** + bouton « Changer les touches » qui ouvre la fenêtre des
touches, laquelle garde aussi le choix de disposition, entraînement) puis **Audio** juste dessous. Colonne 4 : Réglages
graphiques. Plus de pavé de texte des touches. L'**étiquette des joueurs** est un réglage du sim (`UiSettings.plate_role`,
`ui.json`, commun à tous les combats et à tous les thèmes) : aucun pack ne la déclare (`[[option]]` est réservé aux
options du combat) ; un pack ancien qui déclarerait une option du même nom serait montré comme une option de pack
ordinaire, sans effet sur le sim. Combat par défaut : le dernier lancé (`last_pack` de `ui.json` / `localStorage`),
sinon `tea`, sinon le premier. Infobulle du thème `ffxiv` : le cadre du jeu est mince, son fond sombre (`tip_fill`) reste
sous l'image (`plate::material`).

Aides : `--ui-theme <id>` impose le thème d'un lancement (l'application et la galerie) ; **F8** dans la galerie passe
au thème suivant (changement à chaud). Aucune texture, icône de fenêtre ni police de l'interface du jeu : tout est
dessiné par le shader de plaque et les polices libres déjà embarquées (aucune licence nouvelle dans `NOTICE.md`).

Captures (natives, 1600×900, `captures/ui/`, non versionnées) :
- `gallery-1.png` — galerie des composants (`xivsim --ui-gallery`) ;
- `fight-p2-target.png` — P2, Cruise Chaser ciblé : barre de cible avec Whirlwind et son temps, liste d'inimitié,
  timeline façon cactbot apprise, groupe avec statuts ;
- `fight-p2-strip.png` — P2 à 50 s : bande de timeline (blocs de mécaniques, points de départ, incantations apprises,
  marques de fail), cible focalisée (MT).

## 2. Lancer chaque écran

| Écran | Commande |
|---|---|
| Galerie des composants | `cargo run --release -p xivsim-app -- --ui-gallery` (`--lang fr`, `--gallery-modal`, `--screenshot f.png --shot-at 2.5 --exit-after 3.5`) |
| Combat (HUD par défaut) | `cargo run --release -p xivsim-app -- --pack packs/tea --phase 2 --seat m1` (sans `--seat` : spectateur) |
| Combat sans interface | ajouter `--no-ui` (comparaison de coût) |
| Captures sans toucher vos réglages | `--no-ui-save` (ni lecture ni écriture du fichier de réglages) ; aides : `--ui-target <n>` (cible le n-ième ennemi), `--ui-focus <t1..r2>` (cible focalisée), `--hide-overlay` (ancien calque de debug masqué) |
| Navigateur | même page que le jeu (`docs/tech/app-game.md`), options dans l'URL : `?pack=../packs/tea&phase=2&seat=m1&lang=fr` |

L'ancien calque de debug (`game/overlay.rs`) est indépendant : l'interface marche qu'il soit affiché ou non (F1).

## 3. Touches et manette (combat)

| Action | Clavier / souris | Manette |
|---|---|---|
| Se déplacer, sauter, caméra | ZQSD/WASD, Espace, glisser souris, molette (inchangé, `game/control.rs`) | stick gauche, A, stick droit |
| Sprint | **1** (ou clic sur l'emplacement) | **X** |
| Anti-poussée (Arm's Length / Surecast selon le job) | **2** | **Y** |
| Cibler | clic sur un personnage / un ennemi, ou sur une ligne de la liste d'inimitié / du groupe ; **Tab / Maj+Tab** fait défiler les ennemis | **RB / LB** |
| Cible focalisée | **F** (la cible devient la focalisée), **Maj+F** l'efface | — |
| Effacer la cible | **Échap** (puis Échap quitte, comme avant, tant que l'écran d'accueil n'existe pas) | B |
| Pause / vitesse / ±5 s / recommencer | P, [ ], ← →, Début (inchangé) ; boutons de la bande | — |
| Timeline façon cactbot | **T** affiche / masque, **Maj+T** change d'habillage (thème / classique) | — |
| Entrer dans l'interface (focus clavier) | **F7** (F6 masque / affiche tout le HUD), puis Tab / flèches, Entrée, Échap pour revenir au combat | croix directionnelle, A, B |
| Déplacer un panneau | glisser son en-tête (position enregistrée) | — |
| Réordonner la liste de groupe | **Réglages → Liste de groupe**, ou glisser la poignée d’une ligne dans le HUD Strike | **Réglages → Liste de groupe**, boutons **Monter** et **Descendre** |

Tab cible comme dans le jeu ; c'est pourquoi l'entrée dans l'interface au clavier est F7 (Tab ne déplace le focus
qu'une fois dedans). Les actions partent en `CommandKind::UseAction { action }` (id de l'action du pack), le même
chemin que les bots.

## 4. Ce qui existe

### Kit (`ui/kit`)
- `theme.rs` : jetons ; `plate.rs` + `plate.wesl` : **le seul matériau UI maison** (ENGINE-CONSTRAINTS §3) — une
  fonction de distance signée dessine coins coupés, parallélogrammes, hexagones, cadre, reflet et ombre portée ; un
  matériau par « look », partagé (peu d'assets, peu de lots de dessin). La place de l'ombre est réservée dans le
  rembourrage du nœud, identique pour tous les états d'un contrôle (un changement d'état ne bouge jamais la mise en page).
- `text.rs` : styles, `Tr` (clés `ui-*` de `crates/app/locales/{en,fr}.ftl`, embarquées), libellés `I18n` re-rendus
  quand la langue change.
- `input.rs` : test de pointeur sur les nœuds `Hit` (ordre `UiStack`), clic / glisser, focus clavier/manette avec
  navigation spatiale, couches (fenêtres modales), cadre de focus animé ; un appui sur l'interface n'atteint pas la
  caméra du combat.
- `widgets.rs` : panneau, bouton (principal), bouton icône, onglet, ligne de liste, barre, jeton, emplacement
  d'action, puce, glyphe de touche, sélecteur ◀ ▶, fenêtre modale, info-bulle, toast, barre d'aide (glyphes clavier ou
  manette selon le dernier périphérique).
- `dropdown.rs` : **sélecteur** et liste déroulante. Flèche gauche = choix précédent, flèche droite = suivant (un
  `StepMsg`, comme ← → au clavier ; la cible tactile des flèches fait `touch_min`), clic sur la valeur ou Entrée sur le
  sélecteur focalisé = liste de tous les choix : calque au-dessus de tout (`GlobalZIndex` 6000, couche de focus 250),
  voile qui ferme au clic dehors, ↑ ↓ Entrée choisissent, Échap / B ferme (la touche ne remonte pas à l'écran dessous :
  l'accueil ne quitte pas), molette pour une liste longue, panneau gardé dans la fenêtre (sous le sélecteur, au-dessus
  s'il n'y a pas la place). Un écran donne les choix au sélecteur par le composant `Choices { items, current }` et lit
  `StepMsg` (±1) et `PickMsg { entity, index }` ; un sélecteur `Disabled` (invité en multi) est grisé (plaque et textes)
  et ne réagit à rien. Utilisé par l'accueil, la page réglages du menu pause et la galerie ; la fenêtre des choix de la
  bande de timeline est un autre composant (boutons de valeurs, grille, sélecteur).

### Combat (`ui/fight`)
- **Groupe** : 8 sièges, badge de job (icône du jeu si le pack l'a, sinon l'étiquette de rôle dans le cadre coloré),
  rôle · « vous » / « bot », nom du job (ClassJob du jeu dans la langue choisie), KO, statuts avec icônes et temps
  restant (secondes entières, comme le jeu). Cliquer sur une ligne cible le membre. La caméra se met à le suivre.
  Le siège joué reste celui contrôlé localement. Dans le HUD Strike, glisser la poignée d’une ligne modifie le
  même ordre que le panneau **Liste de groupe**. Une ligne épinglée est fixe et sa poignée est masquée.
- **Inimitié** : chaque ennemi en combat (visible et ciblable, ou en incantation avec barre), avec qui a son aggro
  (puce de rôle), sa barre d'incantation (nom de l'action du jeu + temps restant) et, quand la vue en donne une, la
  barre de **PV attendus** (R8). **Pas de PV inventés** : ce sim ne modélise pas les dégâts ; la seule barre de vie
  affichée est la courbe « PV attendus » du pack (`hp.toml`, `NpcView::hp`), étiquetée comme telle sur la barre de cible.
- **Cible** (haut centre) : nom, grande barre d'incantation avec le nom de l'action et le temps restant, PV attendus,
  statuts, porteur de l'aggro. **Cible focalisée** (gauche) : la même en petit. Le ciblage est un état du client
  (`ui::fight::Targeting`, ressource publique d'`EntityRef`) : une future action « Provocation sur ma cible » n'aura qu'à
  la lire et l'envoyer avec `UseAction`.
- **Combat** (haut droite) : phase, mécanique / point de départ, temps de phase, pause / vitesse, siège joué.
- **Barre d'actions** : les actions du siège (`pack.toml [actions]`), icône si présente sinon nom, touche, temps de
  recharge (vue : `PlayerView::recasts`).
- **Plaques de nom** dessinées par l'interface, ancrées au-dessus de la tête (vue du client + caméra) ; les étiquettes
  de debug de `game/scene.rs` restent à part (F3).
- **Timeline façon cactbot** (droite, activable) : les entrées des 30 prochaines secondes de la phase avec compte à
  rebours et barre qui se remplit, les imminentes (< 5 s) en or, les passées disparaissent ; suit pause, vitesse et
  retour arrière (temps de la vue). **Zéro = snapshot** du sort (fin de l'incantation s'il y en a une, instant de
  l'effet sinon) : la barre se remplit linéairement sur la fenêtre de 30 s et est pleine à 0 ; une seconde couche
  (`tl_cast`) se remplit pendant l'incantation et est pleine au snapshot (`fractions()` dans `timeline.rs`, testée) ;
  plus de mot « incante », le temps reste celui du snapshot. Disposition reprise du thème « lippe » de cactbot
  (`ui/raidboss/skins/lippe/lippe.css`), thème **ffxiv seulement** : ligne de 18 u (`.timer-bar`), barre FINE de
  5 u + bordure 1 u en haut de la ligne (`timerbar-bg` / `-fg`), libellé (gauche) et temps (droite) posés par-dessus
  depuis le même haut (ils chevauchent la barre et descendent dessous), blancs, avec la lueur ambre `text-shadow
  0 0 3px, 0 1px 3px, 0 -1px 3px #aa6e03` (vrai flou gaussien, `GameText.glow` / `GameGfx::text_glow_fit` dans
  `kit/gfx.rs`, rayon et décalages × échelle finale) ; fond `#312008`, bordure `#aa6e03` avec lueur `box-shadow`
  8 u, remplissage blanc ; pas de couleur par état. Valeurs et sélecteurs cités dans `kit/theme.rs` (`tl_*`).
  ffxiv : texte en gras (faux gras `Glow::bold`, `tl_bold` = 0,45 u, valeur maison : les FDT n'ont pas de graisse
  grasse) et panneau sans cadre (`tl_bare` : `strip_frame` de `timeline.rs` ôte plaque, art, titre et marges du panneau
  de `hud.rs` ; reste un élément du HUD : déplaçable / masquable en mode disposition F9, touche T pour le masquer).
  Thème **strike** : son identité propre (`tl_lippe: false`), une ligne de texte au-dessus d'une barre fine
  encadrée, barre et texte dorés à moins de 5 s. Données et règle de remplissage communes. Non repris du lippe :
  lueur 2 u du remplissage, animation de retrait, Arial gras (police AXIS du jeu).
  Les lignes sont remplies (texte, fractions) dès leur création. Entrées : (1) les points de départ du pack, connus d'avance ; (2) les incantations
  à barre, **apprises** : la timeline du pack nomme des appels de script, pas des actions du jeu, donc une incantation
  n'est connue qu'une fois vue ; l'interface les enregistre (pack / phase / strat) dans les réglages locaux, et dès la
  deuxième tentative elles s'affichent à l'avance, comme une timeline cactbot tirée de logs. Deux bascules
  indépendantes : affichée / masquée (T) et habillage **thème** ou **classique** (barres plates façon cactbot, Maj+T).
- **Bande de timeline** (bas, repliable) : la phase entière (blocs de mécaniques, ◆ points de départ, traits
  d'incantations apprises, marques de fail rouges), curseur au temps du sim ; clic sur un bloc / une marque de fail,
  ou glisser sur la bande = `SeekTo` de l'hôte ; ← → sur la bande focalisée = ±5 s ; pause et vitesse ×1/4 à ×4.
  L’hôte et les joueurs auxquels il a accordé les droits d’administration déplacent le temps (`Shown::moves_time`).
  Les autres clients voient la frise défiler avec les contrôles désactivés. Les graduations et les boutons restent en place à chaque nouvelle incantation apprise. Les traits de l’historique s’actualisent dans une couche indépendante, et les marques d’échec repartent du nouvel état après une recherche ou un nouvel essai. La phase, les permissions, la langue, le thème et le résumé des choix déterminent quand reconstruire les boutons.
- **Fenêtre des choix** (`ui/fight/choices.rs`) : sous chaque bloc de mécanique, une seule tuile résumé « n fixés / m »
  (choix de `choices.toml`, cachés exclus). Un clic dessus ouvre la fenêtre modale « Choix : <mécanique> » : une ligne
  par choix (libellé, valeur courante, tirée de cet essai si au hasard), toutes ses valeurs en boutons (liste
  déroulante au-delà de 12 valeurs, et pour les combinaisons), un dé (au hasard) et un cadenas ↺ (verrouillé : garde la
  valeur de l'essai). Les choix « affectations » (permutations, paires ordonnées : qui reçoit quel debuff) sont une
  grille rôles × emplacements où un clic assigne (le porteur de la valeur échange sa place). Pied : tout au hasard,
  tout par défaut, fermer ; Échap ferme, Tab / flèches naviguent, la molette défile. ✋ marque les options
  `never_rolled`. Chaque changement = `HostCtl::SetChoice` (hôte seul ; un invité lit, contrôles désactivés) et
  **s'applique à la tentative suivante**. « Réessayer » repart du point de départ choisi au lancement (un run chaîné
  refait son `--at`, `strip::start_at`), garde les choix fixés / verrouillés et change de graine tant qu'un choix est
  au hasard (`choices::retry`). Le bloc de la bande garde « clic = aller au début » ; la tuile ouvre la fenêtre.
  L'accueil n'expose pas ces choix (seulement phase / mécanique / stratégie / siège / options). Aide de capture :
  `--ui-choices <clé de mécanique>`, et `--ui-choice-next <choix>=<option>` (verrouille ce choix pour la prochaine
  tentative, `--choice` fixant celui de la tentative en cours).
  **Tentative en cours ≠ prochaine.** Un réglage ne touche que la tentative suivante ; le jeton dit donc toujours
  les deux dès qu'ils divergent : « En cours : Stack — prochaine tentative : Spread (verrouillé) » (`differs`,
  `running_setting` = la `RunConfig` de la tentative, que chaque client a ; la valeur en cours = le tirage, sinon la
  valeur fixée, sinon « pas encore tiré »). Un bouton « Réessayer avec ce choix » (hôte seul, `Ctl::Retry` =
  `choices::retry`) n'apparaît que dans ce cas. Le verrou ne s'applique PAS à la tentative en cours, même si la
  mécanique n'a pas encore tiré : les réglages entrent dans le monde à sa création (`init_choice_settings`, `RunConfig`),
  le tirage est paresseux (`draw_key`, au moment de la mécanique) mais rejoué à l'identique par un retour arrière, un
  rattrapage ou un invité qui arrive en cours de route ; changer le réglage du monde en route donnerait un tirage
  différent selon que l'on a déjà passé la mécanique ou non (déterminisme, multi), et toucherait sim-core / session.
- **Débrief** : à la fin du run, carte centrale : propre / N fails, puis chaque fail (temps, puce de qui, texte du
  fail = quoi et pourquoi), boutons « Réessayer » (`Retry`) et « Reprendre 5 s avant » (`SeekTo` 5 s avant le premier fail).
- **Panneaux déplaçables** (en-tête), disposition enregistrée.

### Réglages locaux (`ui/settings.rs`)
Natif : `%APPDATA%\xivsim\ui.json` (ou `$XDG_CONFIG_HOME` / `~/.config/xivsim/ui.json`) ; web : `localStorage`
(`xivsim.ui`). Contient langue, thème (`theme`, §1b), échelle, disposition, bascules de la timeline, bande repliée, incantations apprises,
préréglage de couleurs de télégraphes (emplacement réservé, pas appliqué). Rien n'est partagé avec la session.

**Liste de groupe.** **Accueil → Réglages → Liste de groupe** et **Pause → Réglages → Liste de groupe**
ouvrent le même panneau. **Monter** et **Descendre** déplacent chacun des huit rôles dans l’ordre enregistré
(`party_order`). **Rétablir l’ordre par défaut** remet T1, T2, H1, H2, M1, M2, R1, R2.

**Toujours m’afficher en haut** (`party_self_first`) est activé par défaut, y compris pour un profil existant
où la clé est absente. En combat, l’option place le siège local en première ligne sans réécrire l’ordre
enregistré. En spectateur, la liste suit l’ordre enregistré, même si la caméra suit un membre du groupe.
Ces préférences d’affichage sont locales, communes aux thèmes Strike et FFXIV et disponibles sur le natif
comme sur le web.

**Fichiers du jeu (natif seulement ; `ui/gamefiles.rs`, 10/12/2026)** : accueil, carte Réglages, sous Audio ; combat : menu Échap >
« Fichiers du jeu » (`--ui-menu-files-at <t>` pour la capture). Absent du web (pas d'installation à lire). Trois contrôles, les mêmes
pour tous les thèmes (kit : champ de texte, case) et textes en / fr / de / ja (`ui-gf-*`) : le **dossier du jeu** (`UiSettings.game_dir`),
le **dossier du benchmark 8.0** (`game_overlay`, la couche 8.0 des personnages ; facultatif) et la case **« lire dans le jeu ce
qui manque au pack »** (`game_fallback`, vrai par défaut, vrai aussi pour un ancien `ui.json` qui ne l'a pas). Les deux dossiers sont
CEUX que le créateur de personnage mémorise : une seule source de vérité. Validation à la saisie : le fichier `ffxivgame.ver` du dossier est
lu (`gamedir_source::check_game` ; le dossier d'installation, son dossier `game` ou `sqpack` sont acceptés) ; la ligne d'état dit
« Version du jeu lue : … », « Introuvable », « Détecté automatiquement : version … » (champ vide, installation trouvée seule), « Dossier
de fichiers du jeu trouvé » (benchmark en fichiers bruts), et si une option de ligne de commande ou une variable d'environnement donne un
dossier, qu'elle passe avant le réglage. Un chemin qui ne se lit pas n'est pas gardé dans les réglages ; vide = effacé. Rien n'est écrit
dans ces dossiers. Priorité (`gamedir_source::choose`, mêmes règles pour la case : `enabled`) : option de ligne de commande
(`--game-dir`, `--game-overlay`, `--game-fallback` / `--no-game-fallback`), variable d'environnement (`XIVSIM_GAME_DIR`,
`XIVSIM_GAME_OVERLAY`, `XIVSIM_GAME_FALLBACK`), réglage, puis détection des emplacements usuels (dossier du jeu seulement). Un changement
vaut pour le prochain combat (la source est rouverte au lancement d'un combat, ou retirée si la case est décochée). Dernière ligne rouge,
« le jeu installé diffère de la version de référence du pack », et un message à l'écran, quand une lecture dans l'installation ne
ressemble pas au manifeste du pack (`docs/tech/game-dir-source.md` section 4). Limite connue : le créateur de personnage (et l'assembleur
des joueurs, `actors/local_look.rs`) lit encore « option, réglage, environnement » dans cet ordre ; la source des fichiers manquants suit
« option, environnement, réglage ».

### Réglages graphiques du 15 décembre

Les quatre onglets sont disponibles à l’accueil et en combat, dans Échap → Réglages → Réglages graphiques. Le thème Strike et le thème FFXIV partagent les mêmes choix. Le simulateur enregistre les réglages natifs dans `ui.json`. Le simulateur web lit et écrit la clé locale `xivsim.ui` sur l’origine du site.

| Onglet | Commandes |
| --- | --- |
| Image | Qualité Basse, Moyenne, Élevée ou Personnalisée. Reflets des personnages, détail des matières, ombres, éblouissement, densité des effets d’impact, anticrénelage et netteté. |
| Décor | Salle complète ou Arène seule, vue de départ, brouillard, ciel, nuages, rayons, eau, lumières, animations et effets du décor. |
| Écran | Échelle de rendu 100, 77, 67, 59 ou 50 %, mise à l’échelle bilinéaire ou FSR 1. En natif, mode de fenêtre, résolution du moniteur (4K comprise si disponible), synchronisation verticale, images en file et limite à 30, 60, 120, 144, 240 FPS ou illimitée. |
| FPS | Affichage du compteur, huit ancrages sur les bords, couleur du thème ou sept couleurs explicites, taille du thème ou 12, 14, 16, 18, 20, 24, 28, 32 px. La position tient compte des panneaux du haut et de la frise. |

Le réglage **Arène seule** (`decor_arena`) retire le décor extérieur et garde le sol jouable. **Vue de départ → Arène entière** (`arena_overview`) initialise la caméra en vue de dessus, nord en haut, y compris pour les salles carrées. Ces deux choix peuvent se combiner. Le raccourci de vue de dessus est V par défaut.

Le compteur (`show_fps`, `fps_position`, `fps_size`, `fps_color`) conserve les choix explicites quand on change de thème. La mise à l’échelle de la 3D préserve la résolution du HUD. Le navigateur détermine lui-même la taille de sa fenêtre et le rythme de présentation. Les préférences du compteur et de la caméra sont indépendantes du préréglage graphique.

**Réglages graphiques fins (09/12)** : la qualité est un **préréglage** qui positionne les réglages ci-dessous ; en changer un
à la main donne « personnalisée » (sauf s'il retombe sur un préréglage : `video::detect_preset`). Champs `gfx_*` de
`UiSettings` (valeur par défaut = le rendu d'avant, un ancien `ui.json` se charge : sans `gfx_v` le préréglage `quality` du
fichier tient lieu des réglages, `UiSettings::migrated`). Communs à tous les thèmes (aucun code de thème). Libellés
`ui-vid-*` et aides `ui-vid-*-help` (infobulle du sélecteur) dans les 4 langues. Chaque réglage est lu par ce qu'il nomme :

| réglage (`Vid`) | valeurs | ce qui est réellement coupé |
|---|---|---|
| Ombres des lumières du niveau, expérimental (`gfx_level_shadows`, `Vid::LevelShadows`) | case à cocher, éteinte par défaut, hors préréglages (un ancien fichier la lit éteinte) ; en / fr / de / ja, commun à tous les thèmes | allumée : les crans 8 / 14 / 20 de `gfx_shadows` s'appliquent aux lumières du niveau (`apply_light_shadow_cap`) ; éteinte : aucune carte de lumière, le décor lit la cascade du soleil comme avant. Raison et conditions pour rallumer par défaut : `render-models.md` 12 sexies. |
| Reflets des personnages (`gfx_reflections`) | oui / non | Réflexion de l’environnement sur les personnages, les yeux et les équipements. Activée en qualité moyenne et élevée. |
| Détail des matières (`gfx_detail`) | oui / non | Détail supplémentaire des étoffes, des armures et de la peau. Activé en qualité moyenne et élevée. |
| Ombres (`gfx_shadows`) | désactivées / basses (carte 1024) / moyennes (carte 1024) / hautes (carte 2048) pour la cascade du soleil ; avec le réglage expérimental des lumières du niveau allumé : 8 / 14 / 20 lumières à ombre, les trois crans `ShadowLightValidType` du jeu | carte d'ombres du soleil `Sun` (`video::apply_quality`) et, réglage expérimental allumé seulement, plafond des lumières du niveau à carte (`bg::shadow_lights::ceiling_of`). Valeurs stockées : 0, 1, 2 gardent leur sens d'avant (anciens fichiers lus tels quels), 3 = moyennes, placé entre 1 et 2 dans la liste (`video::SHADOW_STEPS`) ; la carte du soleil prend la basse pour 3. Libellés `ui-vid-shadows-{0..3}` (en / fr / de / ja), commun à tous les thèmes. |
| Brouillard (`gfx_fog`) | complet / simple / désactivé | simple : ni copie de profondeur (`DepthFogQuality`), ni passe de brouillard d'écran, ni maillages de brouillard vertical ; désactivé : en plus le brouillard de distance du shader du décor (`fog::update_fog` : plus de clé de brouillard) |
| Ciel (`gfx_sky`) | oui / non | volume de ciel ENVB (`encode_sky` de `post.wgsl`, via `build_packet`) |
| Nuages (`gfx_clouds`) | oui / non | `CloudScene` vide : la passe `bg/cloud.rs` ne dessine rien |
| Rayons de lumière (`gfx_shafts`) | oui / non | maillages `ShaftMaterial` masqués (`decor::apply`) |
| Eau (`gfx_water`, version 2 des réglages fins : un fichier v1 garde ses réglages, eau = préréglage non bas) | oui / non | maillages `WaterMaterial` masqués, copies de couleur et de profondeur coupées ; aussi coupée en `--decor arena` |
| Lumières de la salle (`gfx_lights_reduced`) | toutes / la moitié des plus larges | `LevelLighting::refresh_lights` : la moitié des lumières de plus grande portée (ordre conservé), grille refaite ; **change l'éclairage** |
| Animations de la salle (`gfx_anim`) | oui / non | `arena::anim::tick` n'écrit plus de transform (la salle reste figée, comme sous `ArenaOnly`) ; les ordres / masquages continuent |
| Effets de la salle (`gfx_level_fx`) | oui / non | effets de couches de la salle et ciel emprunté (`fx::sync`, `Key::Level` / `Key::Sky`) ; **le bord de l'arène (`[[level_start]]`) reste** |
| Éblouissement (`gfx_glare`, version 5) | oui / non, défaut oui | passe lumineuse du client : reprend l'option `Glare_DX11` du jeu (valeurs 1 et 2 actives, 0 coupe la chaîne) ; seule l'activation est portée, pas l'étoile ; `DecorGfx::glare` ; préréglage bas = coupé, moyen et haut = actif ; un ancien fichier de préréglage bas le lit coupé (`migrated`) |
| Effets d'impact conservés (`gfx_density`) | 100 / 75 / 50 / 25 % | voir « Densité » ci-dessous |
| Anticrénelage (`gfx_aa`, version 3) | aucun / FXAA / SMAA | composant `Fxaa` / `Smaa` de Bevy sur la caméra `GamePostCamera` : voir « Filtres d'image » |
| Netteté (`gfx_sharpen`, version 3) | désactivée / 30 / 60 / 100 % | `ContrastAdaptiveSharpening` (CAS) de Bevy, force = le pourcentage / 100 |
| Échelle de rendu (`gfx_scale`, version 4) | 100 / 77 / 67 / 59 / 50 % | taille de l'image de la scène 3D (rapports 1/1,3, 1/1,5, 1/1,7, 1/2 de FSR 1, `video::SCALES`) ; voir « Échelle de rendu » ci-dessous |
| Mise à l'échelle (`gfx_upscale`, version 4) | bilinéaire / FSR 1 | filtre qui ramène l'image à la taille de la fenêtre ; sans effet à 100 % |
| Images en file (`gfx_latency`, version 3, natif seulement) | 2 (fluide) / 1 (faible latence) | `Window::desired_maximum_frame_latency` (1 ou Bevy par défaut = 2), lu **au lancement** |

*Densité.* Critère : seuls les effets **d'impact** (`kind "hit"`, enregistrements C012 d'une action, `fx::play_hit`) qui se
terminent d'eux-mêmes sont réduits ; la sélection est un comptage régulier (Bresenham : 75 % retire un sur quatre, sans
hasard, donc le même combat retire les mêmes). Sûr parce qu'un effet d'impact est joué après la résolution de ses dégâts
(il ne dit rien d'une mécanique à venir), ne nourrit pas le sim, et que les télégraphes / omens (`Key::Omen`), marqueurs de
tête, liens, effets d'état, lock-on, repères, effets de lancement et du décor ne passent jamais par ce filtre ; un effet
d'impact sans fin propre (tenu par une frise) n'est jamais retiré. Limite : l'effet est lancé puis marqué à retirer dans la
même image (le coût de lancement reste, celui du pas et du dessin disparaît).

*Filtres d'image (anticrénelage, netteté).* Ils font partie de la chaîne de post du jeu sans la réécrire : `DefaultPlugins` porte
déjà `AntiAliasPlugin` dès que la feature `bevy_anti_alias` est là (`smaa_luts` pour les tables de SMAA, `crates/app/Cargo.toml`),
et les nœuds FXAA / SMAA / CAS de Bevy sont planifiés `.after(tonemapping)` dans `Core3dSystems::PostProcess`, donc **après**
notre passe de tone map (`GamePostSystems`, `.before(tonemapping)`, qui laisse `post_process_write` à jour) et **avant** `ui_pass` :
l'interface n'est jamais filtrée. Le système `video::apply_filters` ajoute / retire les composants sur la caméra `GamePostCamera`
selon `gfx_aa` / `gfx_sharpen` (SMAA preset par défaut « high », CAS sans débruitage) ; réglages « aucun / désactivée » =
aucun composant = image de la chaîne, identique bit à bit (contrôles de hash et de parité des tests inchangés, ces réglages
étant à zéro par défaut et dans les trois préréglages). Les filtres lisent l'image **après** le tone map, qui est écrite en
linéaire pour la chaîne sRGB du swapchain (pas en gamma) : FXAA / SMAA y détectent un peu moins les arêtes des zones sombres que sur
une image perceptuelle ; vérifié sur captures (`captures/gfx-aa/`, non suivies). Les images en file (`gfx_latency`) : Bevy ne lit
`desired_maximum_frame_latency` qu'à la création de la surface (`ExtractedWindow` garde la première valeur), le réglage ne
s'applique donc qu'**au prochain lancement** (dit dans l'infobulle) ; sur le web le contexte du canevas WebGPU n'a pas ce paramètre :
le sélecteur n'est pas proposé (`Vid::all`) et `frame_latency` rend toujours le défaut. Les trois réglages sont aux valeurs
« aucun / désactivée / 2 » dans bas, moyen et élevé ; un ancien fichier (`gfx_v` < 3) se charge avec ces valeurs
(`UiSettings::migrated`, valeurs hors bornes ramenées dedans) et garde son préréglage. Mesure : `perf-decor.md`.

*Échelle de rendu (FSR 1).* Sous 100 %, la caméra de jeu (`GamePostCamera`) ne rend plus dans la fenêtre mais dans une `Image`
(`Rgba8UnormSrgb`, taille = fenêtre physique x rapport) : toute la chaîne (scène, effets, tone map, FXAA / SMAA) tourne donc à
la taille réduite. Le `scale_factor` de la cible image est réglé à `largeur image / largeur logique de la fenêtre` : la taille
logique de la caméra reste celle de la fenêtre, si bien que les projections (`world_to_viewport`, étiquettes, curseur) restent en
coordonnées de fenêtre. Une caméra 2D (`UpscaleCamera`, ordre 1, `IsDefaultUiCamera`) créée par `video::apply_scale` porte
l'interface à la taille native et dessine l'image avant elle (`xivsim_render::upscale`, `fsr.wgsl`) : **l'interface n'est jamais
rendue petite ni filtrée**. À 100 % rien de cela n'existe (pas de caméra, pas d'image, pas de passe) : le chemin est celui d'avant, à
l'identique. Filtre bilinéaire = échantillonnage matériel de l'image sRGB (lumière linéaire) ; FSR 1 = EASU (12 taps, `textureGather`,
espace sRGB) puis RCAS. **Interactions** : FXAA / SMAA tournent *avant* la remontée (sur la petite image, comme le recommande AMD) ;
sous FSR 1, la netteté CAS est **retirée** (`apply_filters` : elle affûterait la petite image) et le réglage de netteté pilote
RCAS : désactivée = pas de RCAS, 30 / 60 / 100 % = 1,4 / 0,8 / 0 stop de réduction (`2 (1 - p/100)` : l'échelle 0..2 d'AMD, 0 = le
plus net ; correspondance **choisie par nous**, AMD ne donne que l'échelle) ; le débruitage RCAS reste coupé (comme le CAS). Avec le
filtre bilinéaire, le CAS garde sa place (sur la petite image, avant la remontée). FSR 1 à 100 % ne fait rien (rien à remonter).
**Garanties par appareil** : le shader n'utilise que le socle de WebGPU (`textureGather` et `Rgba8UnormSrgb` filtrable sont dans la
norme, aucune fonction optionnelle) ; le build web est WebGPU seul (pas de repli WebGL2, `web.md`). Si la création des pipelines FSR
est refusée, la passe retombe sur le bilinéaire et le journal le dit (`XIVSIM_UPSCALE`) ; pendant la compilation des pipelines, le
bilinéaire s'affiche. La taille de l'image vient de la taille **physique** de la fenêtre (canevas : taille CSS x `devicePixelRatio`),
donc un écran de téléphone à forte densité rend à `densité x rapport` : le gain de l'échelle y est réel mais la plus petite taille
n'y descend pas sous le natif x rapport. **Non testé ici** : aucun mobile réel (voir `perf-decor.md` pour ce qui a été essayé en
viewport émulé).

Interrupteurs de mesure : `XIVSIM_GFX=scale=2,upscale=1,shadows=0,fog=2,sky=0,clouds=0,shafts=0,lights=1,anim=0,levelfx=0,density=3,aa=2,sharpen=3,latency=1,arena=1`
(règle les champs au lancement, sans effet hors variable ; `video::env_override` ; le même texte passe par `--gfx` / `?gfx=` pour le web, qui n'a pas d'environnement), `XIVSIM_PERF_NOUI=1` (racines de
l'interface masquées), la ligne `XIVSIM_PERF` donne désormais `p50_ms` / `p95_ms`. Chiffres : `perf-decor.md`.

Les **ombres** ne concernent que l'éclairage de substitution (le soleil `Sun`) ; le MSAA reste coupé (la chaîne post du jeu
l'impose, `Msaa::Off` dans `game/fx`). `ui::video::GraphicsQuality { level, shadows, vfx_density, level_anim, level_fx }` est
écrite à chaque changement ; `xivsim_render::bg::gfx::DecorGfx` porte les réglages lus par le crate de rendu.
Dernier sélecteur **Décor** (arène seule / salle complète, `UiSettings.decor_arena`) : `video::apply_decor` écrit la ressource `arena::Decor` au démarrage et à chaque changement ; un `--decor` en ligne de commande l'emporte au lancement. `ArenaOnly` continue de tout couper hors plateforme.

Caméra du combat : la molette (et le pincement) zoome par pas de 10 % de la distance, de 0,04 jusqu'à 60 yalms (toute
l'arène et de la marge autour ; l'ancienne limite, 13 yalms, ne montrait pas l'arène entière).

### Icônes (`ui/icons.rs`)
Lues à l'exécution dans les dossiers `game/` du pack, comme les modèles et effets : statuts (`[status."<id>"] icon` de
`game/index.toml`), marqueurs (`[marker] ui_icon`), jobs (`ui/icon/062000/0621<id>_hr1.tex`), actions
(`[action."<id>"] icon` si le collecteur l'écrit). `.tex` décodé (mip 0, RGBA8) sur un fil natif / par fetch sur le web.
Absent = étiquette texte, jamais une image inventée.

### Parcourir (`ui/picker.rs`, natif, 12/12/2026)
Un bouton « Parcourir... » (`Kit::browse_button`, composant `Browse { field, kind, title_key }`) à côté de chaque champ qui
demande un chemin ; la saisie à la main reste possible. Clic -> `Picker::start` : la boîte de dialogue du SYSTÈME s'ouvre sur un
fil à part (`std::thread`, jamais sur le fil de rendu), le résultat est repris par un système `Update` (`answer`) qui remplit le
champ (`fill` : refus si le chemin dépasse la longueur du champ, contient un caractère refusé ou n'a pas l'extension du filtre).
Annulation = rien ne change. Un seul dialogue à la fois (`Picker::busy` ; un second clic est ignoré). Le fournisseur est un trait
(`Provider`) : `SystemDialog` en jeu (crate `rfd` 0.18.0, licence MIT, dernière version à la date), un faux dans les tests.
Dossier de départ = le dossier tapé, ou le dossier du fichier tapé, ou le plus proche parent existant (`start_dir`).
Titres et noms de filtre : clés `ui-pick-*` (en / fr / de / ja). Clavier / manette : le bouton est un `Focusable` comme les autres
(même couche que son champ). Backends : Windows = boîtes Win32 ; macOS = Cocoa (`NSOpenPanel`) ; Linux = portail XDG
(`xdg-portal`, Rust pur, sans GTK ni zbus ; le build croisé reste sans bibliothèque système de plus). Sans portail sur le poste
Linux, `pick_*` rend `None` : le bouton ne fait rien, le champ se tape. Pas de fenêtre parente (le dialogue n'est pas lié à celle
du sim). Web : aucun champ de chemin n'y existe (créateur et « Fichiers du jeu » sont natifs seulement), donc rien à brancher ; le
module n'est pas compilé en wasm.

| Écran | Champ | Quoi | Filtre |
|---|---|---|---|
| Accueil > Réglages > Fichiers du jeu ; menu Échap > Fichiers du jeu | dossier du jeu | dossier | |
| idem | dossier du benchmark 8.0 | dossier | |
| Créateur, étape du dossier | dossier du jeu, dossier du benchmark | dossier | |
| Créateur > Importer | fichier `.chara` | fichier | `chara` |
| Créateur > Importer | design Glamourer (fichier) | fichier | `json`, `txt` |
| Créateur > Importer un skin converti | dossier de sortie de la conversion | dossier | |

Les autres champs texte ne sont pas des chemins (pseudo, code et serveur de session, nom d'apparence, recherche, hexadécimal).
Il n'existe pas de champ de chemin pour un pack `.xpk`, un pack audio, un replay ni un export : les packs sont découverts dans
`packs/` et à côté de l'exécutable (accueil), le reste se passe en ligne de commande.

### Créateur de personnage (`ui/creator/`, natif)
Écran `Screen::Creator`, ouvert par un bouton de l'accueil (masqué sur le web : pas d'accès au dossier du jeu). Trois colonnes
(liste, aperçu 3D en viewport, onglets) bâties avec le kit ; recherche paginée, jamais un nœud par objet. Détails, mesures et
manques : `chara-import.md` section 11. Aides : `--creator`, `--creator-do "<s>:<verbe>,..."`, avec `--input-script` pour les captures.
Mise en page : la page réserve la hauteur de la barre des raccourcis (`theme.hint_height` + 14 px en bas) ; `main` et les corps de colonne ont `flex_basis: 0` (la hauteur est ce que la page laisse, quel que soit le contenu : sans cela, Taffy laissait les colonnes déborder sous la barre) ; chaque colonne défile seule (molette, ou le focus clavier qui ramène le contrôle dans la zone). Les cases à cocher d'une ligne sont centrées sous la colonne des sélecteurs (`check_cell`) : le focus clavier va au contrôle le plus proche dans la direction pressée, une case au bord de la ligne serait sautée. Le journal écrit `XIVSIM_CREATOR focus <contrôle>` à chaque changement de focus (preuve de l'ordre au clavier).
Largeur : les colonnes latérales ont `flex_shrink: 1` et un `min_width` (190 / 300 px, centre 120) : la page tient jusqu'à `MIN_SIZE` (1280 x 720) aux échelles 100 % et 150 %. Aperçu : un changement de couleur, de taille ou de poitrine ne reconstruit rien (matériaux et os réécrits, ~17 ms), les autres réutilisent textures et images déjà décodées ; teinture grisée sur une pièce sans table (`chara-import.md` 11.7).
Libellés : en-tête de groupe quand des menus partagent `Control::group` (feuilles 8.0), `†` sur les `unproven` avec une note en bas, listes sans nom ni icône = numéro. Réglages d'affichage : chapeau, arme, visière, oreilles de Viera (race 8 seulement), lunettes (liste de la feuille `Glasses`). Yeux : « les deux identiques » (coché par défaut sauf si l'apparence a deux couleurs), sinon œil droit (octet 9) et gauche (octet 15) séparés.
Étape du dossier : second champ « dossier du benchmark » (facultatif, vide par défaut, enregistré dans `UiSettings.game_overlay`, `--game-overlay` / `XIVSIM_GAME_OVERLAY` pour préremplir) ; `GameDir::open_layered` le pose par `Game::open_with_overlay` ; un dossier absent ou vide est refusé avec un message.
Skin converti : section « Importer un skin converti » de la fenêtre d'import (champ de chemin, comme l'étape du dossier du jeu) -> `skinshare::folder::import` puis relecture de la bibliothèque et sélection ; la suppression passe par `skinshare::folder::delete` (retire aussi les fichiers du skin). Verbe `skin:<dossier>`. Appel synchrone (copie de 7 à 9 Mo) ; réussite non essayée à l'écran faute de dossier de skin sous la main (erreur de validation vérifiée).
Sélecteur RVB (source 8.0) : `colour_cell` / `Modal::Swatches` en mode libre (`Ctl::Chan`, `Fld::Hex`, `Act::Rgb`) ; détail `chara-import.md` 11.3 bis. Verbe `rgb:<champ>:<RRGGBB>`.
Verbes de `--creator-do` ajoutés : `overlay`, `hat`, `weapon`, `visor`, `ears` (`:0|1`), `glasses:<ligne>`, `eyes:same|apart`, `clip` (import du presse-papiers), champs `features`, `lefteye`, `paintrev`.

Créateur et infobulles, correctifs du 13/12/2026 (captures `captures/ui/ffxiv_tooltip_*.png`, `ffxiv_creator_*.png`) :
- **Infobulle ffxiv sans fond** : le texte du jeu est une image posée sur son nœud, et un nœud de texte qui porte cette image n'est plus une feuille de mise en page : dans l'infobulle (boîte qui épouse son contenu, `max_width` 320) il mesurait 0 x 0, donc la boîte n'était que son remplissage (petit carré sombre) et le texte une longue ligne sur les contrôles. `widgets::tooltip_width` donne au texte sa largeur (`GameGfx::measure`, plafonnée à ce que laisse la boîte) ; strike n'était pas touché. Test : le fond de l'infobulle est opaque dans les deux thèmes (`plate::tests`).
- **Flèches des sélecteurs** (ffxiv) : U+25C0 / U+25B6 ne sont dans aucune police du jeu, elles ne s'affichaient pas dans le créateur ; dessinées comme le pictogramme de repli (`gfx::pictogram_covers`).
- **Onglet Équipement / Armes** : le bouton de la pièce portée avait perdu son rembourrage et son rayon (un `Node` complet l'écrasait), invisible en ffxiv, une fine barre en strike. C'est maintenant un sélecteur (flèches = pièce précédente / suivante dans l'ordre de la recherche, « rien » d'abord, `Cr::step_item` ; la valeur ou Entrée ouvre la fenêtre de recherche), aussi haut que le bouton « Rien ». Le fond du bloc d'emplacement : cadre de liste du jeu (`Look::List`, tranche 9 de `configsystem`) en ffxiv au lieu de la face de bouton étirée.
- Non corrigé : les pastilles de teinture (`chip`) restent un cadre fin (aucun élément d'atlas déjà utilisé n'en fournit un).
- Capture : verbe `hover <x> <y>` de `--input-script` ; `XIVSIM_BENCH_UNCAPPED=1` avec `--background` pour que l'image tourne à plein régime hors écran.

Caméra de l'aperçu (`creator/camera.rs`, logique pure testée sans GPU, identique en natif et sur le web ; seul écran à l'utiliser) : orbite autour d'un point sur l'axe du personnage. Gauche glissé = tourner ; droit ou milieu glissé, `PageUp` / `PageDown` (les flèches restent à la navigation du kit), glisser à deux doigts = monter / descendre le point visé, borné du sol (0) au sommet du modèle chargé (hauteur réelle `bounds × scale`, donc Lalafell comme Roegadyn cadrent visage et pieds ; un changement de race garde les fractions) ; molette ou pincement = zoom vers ce point, distance mini 0,25 × la hauteur (le visage remplit la vue), plan proche 0,02 m ; double clic gauche ou `Home` = cadrage d'origine (corps entier). Le tangage garde la caméra au-dessus du sol. Verbe de capture : `aim:<0..1>` (hauteur du point visé), avec `zoom:<facteur>`.

Créateur, correctifs du 11/12/2026 (captures `captures/creator/a-after-*.png`) :
- **Message du dossier du benchmark** : le repli sur les listes du jeu installé (`items_from_game`, la feuille d'objets du benchmark est incomplète : `chara-import.md` 11.5 et 11.6) est une information, plus une alerte. Le notice est une rangée sous la barre du haut, en encre neutre (`ink_2`), largeur max 92 % de la fenêtre (`vw(92)`, le texte retourne à la ligne même quand les colonnes débordent) ; seules les clés `…-err-…` (`…-err-missing`, `…-err-nogame`, `ui-creator-err-lib`) gardent `fail`. Le temps de mise à jour et l'aide de l'aperçu sont empilés en bas de la colonne centrale (ils se chevauchaient). Verbe de capture `notice:<clé>` (affiche ce message).
- **Réglages non dessinés** : `Field::drawn(race)` (xivformats) ; un contrôle de ce champ est grisé (`kit::input::Disabled`) avec la mention `ui-creator-not-drawn`. Liste et preuve : `chara-import.md` 11.6.
- **Taille de pupille** : voir `chara-import.md` 11.6 (`Catalog::shown` / `apply_field`).
- **Coût d'un changement** : `chara-import.md` 11.6 (cache de fichiers, tables du créateur partagées, regroupement des changements).

## 5. Coût

Mesuré (natif, P2, 1600×900) : les systèmes de l'interface (HUD + kit, chacun ouvre une portée `kit::Cost`,
journal `XIVSIM_UI_COST`) coûtent **0,07 à 0,09 ms par image** en moyenne, 0,3 ms au pire. Les textes passent par un
cache (`fight::Memo`) : le formatage Fluent coûtait ~1 ms par image avant. Mise en page et rendu de Bevy UI : la
comparaison `--no-ui` donne 16,67 ms dans les deux cas (image plafonnée à 60 i/s par la synchronisation au moment de
la mesure) — pas de différence mesurable à ce plafond ; à refaire sans plafond.

## 6. Différences avec la maquette, et pourquoi

- Direction Strike adoucie vers FFXIV (§1) : plus de jaune vif plein, plus de rayures diagonales ; ardoise, or, cadre clair.
- Pas de grille de fond / rayures : il faudrait une texture répétée ; non nécessaire en combat.
- Titres en italique **synthétisé** (pas de fichier Barlow Condensed ExtraBold Italic embarqué : son ajout demande un
  téléchargement, à valider).
- L'ombre portée est dessinée **dans** le nœud (place réservée), pas en dehors comme en CSS.
- Pas d'icônes de job ni de noms pour Sprint / Arm's Length / Surecast et leurs statuts : **ces fichiers ne sont pas
  dans le pack** (voir §7) → étiquettes texte (« MT », « Action#3 », « Status#50 »).
- Tab cible (convention du jeu, demandée) au lieu d'entrer dans l'interface ; F7 entre dans l'interface (F6 masque tout le HUD).

## 7. Pas fait (points d'extension)

- **Icônes de job / d'action et noms de Sprint, Arm's Length, Surecast** : le code les charge déjà (chemins ClassJob,
  `[action] icon`), mais `tools/collect` ne les rassemble pas encore (et `game.<lang>.toml` n'a pas les actions 3 / 7548
  / 7559 ni les statuts 50 / 1209 / 160). À ajouter au collecteur : icônes ClassJob des jobs de `party.toml`, icônes
  Action / Status des ids de `pack.toml [[action]]`, et leurs noms. Un autre agent modifiait `tools/collect` pendant ce
  travail : pas touché.
- **Écran d'accueil** (étape 5) : pas fait. La ressource `ui::Home` est prévue (Échap y reviendra au lieu de
  quitter). À prévoir : une carte par pack sous `packs/`, phase / mécanique / départ / strat / siège, réglages
  (langue en direct — déjà possible : `Tr` est une ressource, tous les libellés `I18n` suivent —, échelle, préréglages
  de télégraphes, liste des touches).
- **Multijoueur (plus tard)** : une session aura un **code** et un **lien partageable** qui ouvre la version web
  directement dans la session ; la page web devra donc accepter un paramètre `?join=<code>` dans son URL (le moteur lit
  déjà ses options dans l'URL, `main.rs`). L'accueil réserve une carte « Rejoindre / héberger » pour le lobby.
- Fantôme de strat, mini-carte tactique, palette de commandes, lobby, calque d'auteur de pack, thème clair, clavier à
  l'écran.
- Vérification dans le navigateur (WebGPU / Chromium sans tête) : pas encore refaite pour ces écrans.
