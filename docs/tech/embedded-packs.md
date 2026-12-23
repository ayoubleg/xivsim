# Packs embedded in the program (native)

The native program carries the public packs of the fights (`tea`, `dsr`: `<id>-public.xpk`, logic only, each with its base layer
`common` inside, about 0.7 and 0.9 MiB). With no pack on disk the home board lists them and the fights play; the game files come
from the installed game (docs/tech/game-dir-source.md).

## Rule: the disk wins

* A pack found on disk (a folder `packs/<id>`, an archive `<id>.xpk` or `<id>-public.xpk` in `packs/`, next to the program or
  given by `--pack`) always wins over the embedded pack of the same id, whatever its version. The embedded one is used only
  for an id for which nothing was found (`game::load::discover_native`, `game::load::load_native` through
  `game::embedded::stand_in`). Simple and safe: whoever puts a pack next to the program decides what runs; removing it gives
  back the built-in one.
* The audio pack (`<id>-audio.xpk`) is looked for beside the program as before and wins over the sound index the embedded
  packs carry (read from the installed game, section "Sound with a public pack only").
* The web keeps its loading over HTTP; nothing is embedded there.

## How

* `crates/app/build.rs` copies `<id>-public.xpk` from `XIVSIM_EMBED_DIR`, else from `dist/`, into `OUT_DIR`. A missing file is
  embedded as an empty file (= none: the program behaves as it did before for that fight). `dist/` is not committed: build the
  public archives first (`xivsim-cli pack build packs\tea -o dist\tea-public.xpk --public`, same for `dsr`), then the program.
* `xivsim_pack::xpk::register_bytes` registers the archive in memory under the pseudo-location `embedded/<id>-public.xpk`;
  every reader (mount, virtual paths `<loc>#xpk/fight/...`, game-file fallback) then works as for a file.
* Compatibility exe and pack is unchanged: the embedded archive is an ordinary public archive of the same format, gated by the
  same version checks. An old program with a newer pack on disk, or the reverse, behaves as before.

## Home board

With public packs only and no usable game folder, the "Game files" block is highlighted (a band in the theme's fail look) and
says to give the `game` folder of the installation, the one that contains `sqpack` (`ui/gamefiles.rs`, `GfNeed`).

## Sound with a public pack only

Read from the installed game, like the textures.

* `pack build --public packs\<id>` adds the sound index of the fight when `packs/<id>-audio` exists: two logic files at the
  archive root, `audio/pack.toml` and `audio/game/index.toml` (lists only: timelines to sounds, music per phase; never a `.scd`
  nor any file of the game; `files.json` stays out). `tea` +12.5 KiB, `dsr` +14 KiB compressed. A build of the audio pack itself
  with `--public` is still refused. The folder sits outside `fight/` and `common/`, so the combat layers do not see it.
* `fallback::SERVED` includes `sound`, `music` and `cut`. At mount (`xpk::mount_xpk`) with a game source installed,
  `audio::from_public_archive` loads that index; `present` = the files the installation serves (not those of an archive) and
  `root` = the last layer root of the pack, so every read of `<root>/game/<path>` (bank, music, ambience) falls back to the
  game. Journal: `XIVSIM_AUDIO pack <id>-audio read from embedded/<id>-public.xpk#xpk/common: ... N of M files present`, then
  `XIVSIM_AUDIO sound ... decoded` (first six) and `XIVSIM_AUDIO music ... decoded`, with the count of files the game served.
* Priority: an audio pack found on disk (`<id>-audio` folder or `.xpk`, beside the pack or the program) is looked for first and
  wins; the index of the public archive is used only when there is none.
* Compatibility: an older program ignores the `audio/` folder of a newer public archive (it only reads `fight/` and `common/`);
  a newer program with an older public archive finds no index: no sound, no message.
* Not covered: a public pack as a folder (`pack public`) does not carry the index; the web has no installed game, it keeps the
  audio archive over HTTP. The audio pack is only useful without the installed game.
