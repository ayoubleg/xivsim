# NOTICE

xivsim is licensed under the GNU General Public License, version 3 only (`GPL-3.0-only`, see `LICENSE`).
This file lists what the project derives from, with the licence of each origin. Plain-language summary for the
maintainer (in French): `docs/tech/licence.md`.

Why "only" and not "or later": the sim this project continues, Waju-Sims, ships the GPLv3 text as its `LICENSE` and its
GDScript files carry the header `This file is released under "GNU General Public License 3.0"`, without an "or later"
clause. We do not grant more than the origin grants. Code that is "GPL-3.0-or-later" upstream (physis, below) can be
included in a GPL-3.0-only work.

## Derived from (code, data layouts, scripts)

| Origin | Licence | What xivsim took | Where |
|---|---|---|---|
| [Lemegeton](https://github.com/paissaheavyindustries/Lemegeton) by Paissa Heavy Industries | MIT, Copyright (c) 2019 Paissa Heavy Industries | DSR and TEA marker definitions, presets, priority rules and visual interface adapted to the simulator | `crates/app/src/lemegeton/` including the full licence in `LICENSE` and the About tab |
| Waju-Sims (GDScript sim, `scenes/tea/**`, `tools/XivExport`) | GPL-3.0 (headers: "GNU General Public License 3.0") | The mechanics of the packs (Rhai scripts, timelines, tables and strat data are translated from the GDScript), the VFX simulation (`crates/xvfx` is a port of `xiv_vfx_*.gd`), the C# readers that the Rust format readers follow (`AvfxChunk.cs` is copied to `tools/collect`) | `packs/tea`, `packs/common`, `crates/xvfx`, `crates/xivformats`, `tools/collect/AvfxChunk.cs` |
| VFXEditor (0ceal0t) | MIT | AVFX chunk tags, field layouts and enum values; TMB layout (through the Waju C# ports, origin headers kept) | `crates/xivformats/src/avfx/**`, `src/tmb.rs`, `tools/collect/AvfxChunk.cs` |
| Lumina 7.7.2 (NotAdam and contributors) | WTFPL v2 (`LICENSE` of the repository and of the NuGet package; checked 2026-12-05) | Layouts of TEX, MDL, LGB / SGB (layer and scene chunks), IMC; field names. Also used as a NuGet package by `tools/collect` (not redistributed in source) | `crates/xivformats/src/{tex,mdl,imc,lgb,sgb,layer}.rs`, `tools/collect` |
| Penumbra / Penumbra.GameData (Ottermandias and contributors) | Apache-2.0 | Layouts and numbering of MTRL (colour table rows, samplers, shader flags), MDL vertex element types and usages. Layouts re-written in Rust, no source copied | `crates/xivformats/src/{mtrl,mdl}.rs`, `crates/render/src/model/**` |
| physis (Joshua Goins), via the Waju C# ports | `havok/*`: MIT (Inseok Lee). `pap.rs`, `skeleton.rs`: GPL-3.0-or-later (Joshua Goins) | The Havok tagfile reader and spline-compressed animation codec follow the MIT part (through `Waju-Sims/tools/XivExport/Anim/Havok`); the header layout of `.pap` and `.sklb` follows the GPL-3.0-or-later part (through `Pap.cs`, `Sklb.cs`). No physis source file was opened or copied | `crates/xivformats/src/{havok,pap,sklb,anim}` |
| FFXIVClientStructs (aers and contributors) | MIT | Texture format codes (named in comments) | `crates/xivformats/src/tex.rs` |
| Meddle (PassiveModding, https://github.com/PassiveModding/Meddle) | AGPL-3.0 (`LICENSE.txt`; checked 2026-12-05) | Only the export format of the player models is read (`FullPath` / `GamePath` pairs, glTF extras); no Meddle code, no Meddle file is in this repository | `crates/xivformats/src/meddle.rs` |
| Anamnesis (imchillin and contributors, https://github.com/imchillin/Anamnesis) | MIT | Only the layout of its `.chara` appearance file is read (the JSON fields, the enumerations written as names, the 26 customize bytes); no Anamnesis code, no Anamnesis file is in this repository | `crates/xivformats/src/chara.rs` |
| Glamourer (Ottermandias and contributors, https://github.com/Ottermandias/Glamourer) | Apache-2.0 | Only the layout of a shared design (base64 of a version byte and a gzip JSON stream; the equipment, customize and bonus fields; the special item ids) is read and written; no Glamourer code, no Glamourer file is in this repository. The customize-byte mapping and item id structures follow Penumbra.GameData (row above) | `crates/xivformats/src/glamourer.rs`, `look_design.rs` |
| BossMod (awgil, https://github.com/awgil/ffxiv_bossmod) | BSD-3-Clause (checked 2026-12-05; text in `licenses/BSD-3-Clause-BossMod.txt`) | No code. Values of the fights (action ids, enumeration names, cast times) read from its sources and recorded as data in the packs, tagged `[BM]` / `BM1` / `BM2` in comments (`packs/*/ids.toml`, `packs/*/phases/*/params.toml`) | `packs/tea`, `packs/dsr` |
| AsuMech (Asunnya, https://github.com/Asunnya/AsuMech) | AGPL-3.0 (`LICENSE.md`; checked 2026-12-05) | No code and no code structure. Facts of the DSR fights (ids, instants, positions, radii, durations, the rolls of the fight state), re-expressed in Rhai / TOML, each cited `[AS ...]` in comments | `packs/dsr` |
| Splatoon (PunishXIV and the community authors of its scripts and presets, https://github.com/PunishXIV/Splatoon) | AGPL-3.0 (`LICENSE`; checked 2026-12-06). Its README also forbids commercial use of the plugin, its presets and its scripts | No code and no code structure, no script and no preset file. Its community scripts and layout presets for the DSR fight were read and analysed to understand the mechanics and where players stand; the facts taken from them (positions, radii, orders, which marker means what) are re-expressed in Rhai / TOML, each cited `[LAY ...]` in comments | `packs/dsr` |
| cactbot (OverlayPlugin contributors, https://github.com/OverlayPlugin/cactbot) | Apache-2.0 (text in `licenses/Apache-2.0.txt`) | The `packs/*/phases/*/hud_timeline.toml` files are generated by `tools/hud_timeline/gen_hud_timeline.py` from the cactbot timelines (`.txt`): which abilities appear (ability ids) and the section headings. The generator transforms them: instants and cast times come from the sim journal, not from cactbot, and the rows are rewritten in TOML. Each generated file carries a provenance header (file name, hash, upstream address). The ids in `packs/dsr/ids.toml` are checked against cactbot's | `packs/*/phases/*/hud_timeline.toml`, `tools/hud_timeline/` |
| FidelityFX Super Resolution 1 (Advanced Micro Devices, Inc.; repository GPUOpen-Effects/FidelityFX-FSR, `ffx-fsr/ffx_fsr1.h` v1.20210629, helper approximations of `ffx_a.h`) | MIT, Copyright (c) 2021 Advanced Micro Devices, Inc. (text in `licenses/MIT-FidelityFX-FSR.txt`, also kept in the header of the shader) | The EASU and RCAS passes of the render scale, ported from the scalar float paths of the header to WGSL; formulas and constants as in the original, the licence header stays in the file | `crates/render/src/fsr.wgsl` |
| LPDU community strategies | Free community content, no repository | The strat placements of `packs/*/strats/lpdu/` follow the strategies of the LPDU community (waymarks, positions, order of moves) | `packs/*/strats/lpdu/` |

## Licence texts

`licenses/` holds the texts of the licences cited above: `Apache-2.0.txt` (cactbot, Penumbra; official text from
apache.org), `MIT-VFXEditor.txt`, `MIT-FFXIVClientStructs.txt`, `WTFPL-Lumina.txt`, `BSD-3-Clause-BossMod.txt`, `MIT-FidelityFX-FSR.txt` (each
copied from the `LICENSE` file of the origin repository, with its copyright line). The MIT text of the Havok part of
physis (Inseok Lee) is not copied here: that code was not opened, only the Waju-Sims C# port that follows it.

## Rendering and the game's shaders

The rendering reproduces the behaviour of the game's shaders through a re-implementation written for this project,
from the observation and analysis of the game client. This repository contains no code and no file from the game.
FINAL FANTASY XIV is (c) SQUARE ENIX. This project is not affiliated with SQUARE ENIX.

## Bundled third-party files

| File | Licence | Where |
|---|---|---|
| Chakra Petch, Barlow, Barlow Condensed, JetBrains Mono, Noto Sans JP, Noto Sans Symbols 2 (fonts) | SIL Open Font License 1.1 (each licence text is next to the fonts) | `crates/app/assets/fonts/` |
| Windows, Apple and Linux logos (Font Awesome Free 7.3.1 brand icons, Fonticons, Inc., https://fontawesome.com) | CC BY 4.0 (icons); paths inlined, unchanged | `site/public/download.html` |
| Game names by id (`packs/*/locales/game.<lang>.toml`) | Text (c) SQUARE ENIX. Read from the public XIVAPI v2 API / the public raw CSV by `tools/names`; committed by decision of the maintainer. Not covered by the GPL | `packs/*/locales/` |

## Not part of the repository

The game files (`packs/*/game/**` except `index.toml`) and the player exports (`packs/*/players/`) are (c) SQUARE ENIX,
are never committed and never published (`.gitignore`). The GPL does not apply to them and gives no right over them.
FINAL FANTASY is a registered trademark of Square Enix Holdings Co., Ltd. xivsim is not affiliated with or endorsed by
Square Enix.

## Rust dependencies

Resolved through Cargo (`Cargo.lock`). Licences found with `cargo metadata` on 2026-12-02 (about 640 crates): MIT,
Apache-2.0, Zlib, Unicode-3.0, ISC, BSD-2/3-Clause, CC0-1.0, Unlicense, MIT-0, 0BSD, and the single MPL-2.0 crate
`smartstring` (the MPL-2.0 "secondary licence" clause allows combination with GPL-3.0). All are GPL-3.0 compatible. The
crates licensed Apache-2.0 only (`winit`, `accesskit_winit`, `cpal`, `ktx2`, `approx`, `spirv`, `codespan-reporting`) are
compatible with GPLv3 (not with GPLv2, which is not used here). `self_cell` and `r-efi` offer an MIT or Apache choice.

## Open points

1. Meddle, AsuMech, Splatoon (all AGPL-3.0): nothing of their code is in this repository, only a file format (Meddle)
   and facts about fights (AsuMech, Splatoon scripts and presets), so the AGPL does not apply to xivsim as such. The maintainer decides whether that
   reading is enough. Penumbra and physis: their licences were not detected by GitHub on 2026-12-05 (no `LICENSE`
   file recognised); the entries above are those recorded earlier and were not re-checked.
2. The pack content (scripts translated from GDScript) follows the GPL because of its origin; whether to also publish it
   under another licence is the maintainer's decision (`docs/tech/licence.md`).
3. `docs/tech/xivformats.md` section 13.1 still says the repository is `MIT OR Apache-2.0`: that sentence predates this
   decision and is superseded by this file.
