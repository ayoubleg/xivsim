# Texts of the extractor (command line and window). English base; fr, de, ja carry the same keys.
lang-name = English

# window
window-title = xivsim - extraction
intro = Copies from your game the files a public pack needs, next to the pack (extracted/ folder). Neither your game nor the pack is modified.
step-game = 1. Game folder
step-packs = 2. Packs to complete
browse = Browse…
game-hint = Paste your FINAL FANTASY XIV folder here
game-found = Game found: { $path } (version { $version })
game-not-found = The game was not found by itself. Give its folder (the one that contains game/sqpack).
game-wrong = This folder does not hold the game. Choose the one that contains game/sqpack/ffxiv.
no-pack = No public pack next to the program. Add an .xpk file (or drop it on the window).
add-pack = Add a pack…
extract = Extract
layer-done = { $id }: { $files } files, { $mib } MiB -> { $dir }
changed = { $count } file(s) differ from the pack's (another game version): they are used as they are.
missing = { $count } file(s) are not in your game: some art will be absent (the pack needs an update).
details = Details ({ $id })
all-done = Done: you can start the simulator.
stopped = The extraction stopped unexpectedly.

# command line
usage-line = usage: xivsim-extract [--game <game folder>] [--out <folder>] [--threads N] [--lang en|fr|de|ja] [<pack.xpk | pack folder>...]
usage-about = Reads from your FINAL FANTASY XIV installation the game files a public pack needs and writes them next to the pack, in extracted/<pack id>/. The pack is not modified.
usage-defaults = Without a pack, every .xpk next to this program (and in ./packs) is completed. Without --game, the folder used last time and the usual install locations are tried. Details: docs/tech/extract.md
error = error: { $detail }
needs-value = { $option } needs a value
needs-number = --threads needs a number above 0
unknown-option = unknown option { $option }
unknown-lang = unknown language { $value } (en, fr, de, ja)
no-pack-given = no pack given and no .xpk found next to this program or in ./packs
ask-folder = Game folder (empty line to quit):
game-line = game: { $path } (version { $version })
pack-done = { $pack }: done in { $seconds } s
layer-line = { $id }: { $files } files, { $mib } MiB -> { $dir } ({ $written } written, { $kept } already there)
warn-changed = warning: { $count } file(s) differ from the ones the pack was built with (pack: game { $reference }, yours: { $version }). They were extracted and will be used; tell the pack's author if something looks wrong.
warn-missing = warning: { $count } file(s) of the pack are not in your game (pack: game { $reference }, yours: { $version }); the art that uses them will be absent. An update of the pack is needed.
item-changed = changed { $path }
item-missing = missing { $path }
more-files = ... and { $count } more (full list in { $file })
unknown-version = unknown

# errors
err-no-game-there = { $path }: no game found there. Give the folder of your FINAL FANTASY XIV installation, the one that contains game/sqpack/ffxiv (for example "{ $example }").
err-no-game = The game was not found in the usual locations. Give its folder with --game <folder> (the one that contains game/sqpack/ffxiv); docs/tech/extract.md lists where it is on each system.
err-not-a-pack = { $file }: { $detail } (expected an .xpk file or a pack folder)
err-old-public = { $pack }: this public pack was built by an older version of xivsim and does not list the game files it needs. Get a newer copy of the pack.
err-no-list = { $pack }: this pack lists no game file to extract. Only a public pack needs extraction; a private pack already has its game files.
err-files-failed = { $count } file(s) could not be extracted, first: { $path }: { $detail }
