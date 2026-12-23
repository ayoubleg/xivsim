# `xivsim-extract chara-overlay`: a local pack of the 8.0 character files

The sim draws player characters from the game archives of the user's own installation. A newer client than the installed game
(for example the official character creation benchmark) may hold character files that the installed game does not have yet, or
has in an older form. `chara-overlay` compares the two installations and writes the files that are **new or different** as a
folder of raw files under their game path. The sim lays that folder over the installed game, file by file: its files win, the
installed game answers for the rest. Without the folder nothing changes.

The result is a local pack. It holds files of the game's publisher: it stays on your machine and is never committed or
published (the public repositories contain no game file).

## Usage

```sh
xivsim-extract chara-overlay --bench <benchmark folder> --game <game folder> --out <pack folder> [--trace <journal>]... [--force]
```

| Option | Meaning |
|---|---|
| `--bench <folder>` | The second installation: a folder that holds `sqpack/ffxiv`, or its `game` folder. Read only. |
| `--game <folder>` | The installed game (same rule). Optional: without it, `XIVSIM_GAME_DIR`, then the usual install locations. Read only. |
| `--out <folder>` | The pack folder to write. Must be absent or empty. |
| `--trace <journal>` | Adds the paths of a journal written with `XIVSIM_OVERLAY_TRACE` (any number of times). See below. |
| `--force` | Replaces a folder this tool wrote earlier (it must hold `manifest.toml`). `pack.toml` is kept. |
| `--add <game path>` | Adds this file (any number of times) to a pack folder made earlier and writes nothing else: no file is removed or replaced, the manifest gets one entry per file and its counters follow. A file already in the pack, or identical in the installed game, is left alone. Use it when the list of paths of the tool grew (for example `chara/common/texture/sphere_d_array.tex`, the sphere map of the eye catchlights) and the trace of the first run is gone: `--force` would drop the files that only the trace found. |

Nothing is written to the benchmark or to the game folder.

## What is written

- `<pack folder>/game/<game path>`: one raw file per kept path.
- `<pack folder>/manifest.toml`: counts, one section per family of files (shaders, colour palette, creation sheets, face decals,
  human face / hair / body / tail / ear sets, skeletons...), and one `[[file]]` entry per kept file (path, size, SHA-256, `new` or
  `modified`, where the path came from). No file content.
- `<pack folder>/pack.toml`: only when missing (`id = "chara_8.0"`, `kind = "chara"`).

The archives only store hashes of paths, so the files cannot be listed: they are found by candidate paths, added together from
three sources:

1. the known families of paths (character shaders, the colour palette file, the creation sheets, face decals, the human face /
   hair / body / tail / ear sets of every race code, their skeletons);
2. the references of the files already found (a model names its materials, a material its textures and its shader);
3. a trace: with `XIVSIM_OVERLAY_TRACE=<journal>` set, the sim (model viewer, character creator) appends every game path the
   overlay serves to the journal; pass that journal with `--trace` to also keep the files a real run used. Sheets that the
   character creation does not need are not taken from a trace.

A candidate is kept when the benchmark has it and the installed game does not, or has it with other bytes. The command prints
a summary by family (files, bytes, new, modified, trace only).

## Using the pack

Put the pack folder next to the other packs (in `packs`, or beside the program): the sim finds `chara_8.0/game` and lays it over
the installed game. Other ways to name an overlay:

| Variable | Effect |
|---|---|
| `XIVSIM_GAME_OVERLAY` | One or more overlay folders (separated like a `PATH`: `;` on Windows, `:` elsewhere). The first folder that has a file wins. A folder that holds `sqpack/ffxiv` is read as archives, any other folder as raw files `<folder>/<game path in lower case>`. |
| `XIVSIM_NO_CHARA_PACK` | Any non-empty value turns the automatic use of the `chara_8.0` pack off. |
| `XIVSIM_OVERLAY_TRACE` | Journal file for the trace described above. Off when unset. |
