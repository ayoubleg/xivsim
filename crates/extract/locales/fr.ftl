# Textes de l'extracteur (ligne de commande et fenêtre). Mêmes clés que en.ftl.
lang-name = Français

window-title = xivsim - extraction
intro = Copie depuis votre jeu les fichiers dont un pack public a besoin, à côté du pack (dossier extracted/). Ni votre jeu ni le pack ne sont modifiés.
step-game = 1. Dossier du jeu
step-packs = 2. Packs à compléter
browse = Parcourir…
game-hint = Collez ici le dossier de FINAL FANTASY XIV
game-found = Jeu trouvé : { $path } (version { $version })
game-not-found = Le jeu n'a pas été trouvé tout seul. Indiquez son dossier (celui qui contient game/sqpack).
game-wrong = Ce dossier ne contient pas le jeu. Choisissez celui qui contient game/sqpack/ffxiv.
no-pack = Aucun pack public à côté du programme. Ajoutez un fichier .xpk (ou glissez-le sur la fenêtre).
add-pack = Ajouter un pack…
extract = Extraire
layer-done = { $id } : { $files } fichiers, { $mib } Mio -> { $dir }
changed = { $count } fichier(s) différent(s) de ceux du pack (autre version du jeu) : ils sont utilisés tels quels.
missing = { $count } fichier(s) absent(s) de votre jeu : certains visuels manqueront (le pack doit être mis à jour).
details = Détail ({ $id })
all-done = Terminé : vous pouvez lancer le simulateur.
stopped = L'extraction s'est arrêtée de façon inattendue.

usage-line = usage : xivsim-extract [--game <dossier du jeu>] [--out <dossier>] [--threads N] [--lang en|fr|de|ja] [<pack.xpk | dossier de pack>...]
usage-about = Lit dans votre installation de FINAL FANTASY XIV les fichiers dont un pack public a besoin et les écrit à côté du pack, dans extracted/<id du pack>/. Le pack n'est pas modifié.
usage-defaults = Sans pack, chaque .xpk à côté du programme (et dans ./packs) est complété. Sans --game, le dossier utilisé la dernière fois puis les emplacements usuels sont essayés. Détails : docs/tech/extract.md
error = erreur : { $detail }
needs-value = { $option } attend une valeur
needs-number = --threads attend un nombre supérieur à 0
unknown-option = option inconnue { $option }
unknown-lang = langue inconnue { $value } (en, fr, de, ja)
no-pack-given = aucun pack donné et aucun .xpk trouvé à côté du programme ou dans ./packs
ask-folder = Dossier du jeu (ligne vide pour quitter) :
game-line = jeu : { $path } (version { $version })
pack-done = { $pack } : terminé en { $seconds } s
layer-line = { $id } : { $files } fichiers, { $mib } Mio -> { $dir } ({ $written } écrits, { $kept } déjà présents)
warn-changed = attention : { $count } fichier(s) différent(s) de ceux avec lesquels le pack a été construit (pack : jeu { $reference }, le vôtre : { $version }). Ils ont été extraits et seront utilisés ; prévenez l'auteur du pack si quelque chose paraît faux.
warn-missing = attention : { $count } fichier(s) du pack ne sont pas dans votre jeu (pack : jeu { $reference }, le vôtre : { $version }) ; les visuels qui les utilisent seront absents. Le pack doit être mis à jour.
item-changed = différent { $path }
item-missing = absent { $path }
more-files = ... et { $count } autres (liste complète dans { $file })
unknown-version = inconnue

err-no-game-there = { $path } : pas de jeu à cet endroit. Donnez le dossier de votre installation de FINAL FANTASY XIV, celui qui contient game/sqpack/ffxiv (par exemple « { $example } »).
err-no-game = Le jeu n'a pas été trouvé aux emplacements usuels. Donnez son dossier avec --game <dossier> (celui qui contient game/sqpack/ffxiv) ; docs/tech/extract.md liste les emplacements par système.
err-not-a-pack = { $file } : { $detail } (un fichier .xpk ou un dossier de pack était attendu)
err-old-public = { $pack } : ce pack public a été construit par une ancienne version de xivsim et ne liste pas les fichiers du jeu dont il a besoin. Récupérez une version plus récente du pack.
err-no-list = { $pack } : ce pack ne liste aucun fichier du jeu à extraire. Seul un pack public a besoin d'une extraction ; un pack privé a déjà ses fichiers.
err-files-failed = { $count } fichier(s) n'ont pas pu être extraits, le premier : { $path } : { $detail }
