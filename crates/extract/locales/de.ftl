# Texte des Extraktors (Kommandozeile und Fenster). Dieselben Schlüssel wie en.ftl.
lang-name = Deutsch

window-title = xivsim - Extraktion
intro = Kopiert aus deinem Spiel die Dateien, die ein öffentliches Paket braucht, neben das Paket (Ordner extracted/). Weder das Spiel noch das Paket wird verändert.
step-game = 1. Spielordner
step-packs = 2. Zu ergänzende Pakete
browse = Durchsuchen…
game-hint = Hier den Ordner von FINAL FANTASY XIV einfügen
game-found = Spiel gefunden: { $path } (Version { $version })
game-not-found = Das Spiel wurde nicht automatisch gefunden. Gib seinen Ordner an (den mit game/sqpack).
game-wrong = Dieser Ordner enthält das Spiel nicht. Wähle den Ordner, der game/sqpack/ffxiv enthält.
no-pack = Kein öffentliches Paket neben dem Programm. Füge eine .xpk-Datei hinzu (oder zieh sie auf das Fenster).
add-pack = Paket hinzufügen…
extract = Extrahieren
layer-done = { $id }: { $files } Dateien, { $mib } MiB -> { $dir }
changed = { $count } Datei(en) weichen vom Paket ab (andere Spielversion): Sie werden unverändert verwendet.
missing = { $count } Datei(en) fehlen in deinem Spiel: Einige Grafiken werden fehlen (das Paket braucht ein Update).
details = Details ({ $id })
all-done = Fertig: Du kannst den Simulator starten.
stopped = Die Extraktion wurde unerwartet abgebrochen.

usage-line = Aufruf: xivsim-extract [--game <Spielordner>] [--out <Ordner>] [--threads N] [--lang en|fr|de|ja] [<paket.xpk | Paketordner>...]
usage-about = Liest aus deiner FINAL-FANTASY-XIV-Installation die Spieldateien, die ein öffentliches Paket braucht, und schreibt sie neben das Paket nach extracted/<Paket-ID>/. Das Paket wird nicht verändert.
usage-defaults = Ohne Paket wird jede .xpk neben dem Programm (und in ./packs) ergänzt. Ohne --game werden der zuletzt benutzte Ordner und die üblichen Installationsorte probiert. Details: docs/tech/extract.md
error = Fehler: { $detail }
needs-value = { $option } braucht einen Wert
needs-number = --threads braucht eine Zahl größer als 0
unknown-option = unbekannte Option { $option }
unknown-lang = unbekannte Sprache { $value } (en, fr, de, ja)
no-pack-given = kein Paket angegeben und keine .xpk neben dem Programm oder in ./packs gefunden
ask-folder = Spielordner (leere Zeile zum Beenden):
game-line = Spiel: { $path } (Version { $version })
pack-done = { $pack }: fertig in { $seconds } s
layer-line = { $id }: { $files } Dateien, { $mib } MiB -> { $dir } ({ $written } geschrieben, { $kept } schon vorhanden)
warn-changed = Warnung: { $count } Datei(en) weichen von denen ab, mit denen das Paket gebaut wurde (Paket: Spiel { $reference }, deins: { $version }). Sie wurden extrahiert und werden verwendet; melde dem Paketautor, wenn etwas falsch aussieht.
warn-missing = Warnung: { $count } Datei(en) des Pakets sind nicht in deinem Spiel (Paket: Spiel { $reference }, deins: { $version }); die zugehörigen Grafiken werden fehlen. Das Paket braucht ein Update.
item-changed = abweichend { $path }
item-missing = fehlt { $path }
more-files = ... und { $count } weitere (vollständige Liste in { $file })
unknown-version = unbekannt

err-no-game-there = { $path }: Dort wurde kein Spiel gefunden. Gib den Ordner deiner FINAL-FANTASY-XIV-Installation an, der game/sqpack/ffxiv enthält (zum Beispiel „{ $example }“).
err-no-game = Das Spiel wurde an den üblichen Orten nicht gefunden. Gib seinen Ordner mit --game <Ordner> an (den mit game/sqpack/ffxiv); docs/tech/extract.md nennt die Orte je System.
err-not-a-pack = { $file }: { $detail } (erwartet wurde eine .xpk-Datei oder ein Paketordner)
err-old-public = { $pack }: Dieses öffentliche Paket wurde mit einer älteren Version von xivsim gebaut und listet die benötigten Spieldateien nicht auf. Besorge eine neuere Version des Pakets.
err-no-list = { $pack }: Dieses Paket listet keine zu extrahierende Spieldatei. Nur ein öffentliches Paket muss ergänzt werden; ein privates Paket hat seine Dateien schon.
err-files-failed = { $count } Datei(en) konnten nicht extrahiert werden, zuerst: { $path }: { $detail }
