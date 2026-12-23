# Illustrated guide

A tour of XIVSim. Select an image to open it in full size. Captures come from v0.1.29 on Windows, with a local game installation for the visuals.

[Home](#home) · [Practice](#practice) · [Themes](#themes) · [Character creator](#character-creator) · [Multiplayer](#play-together) · [Website](#website)

## Home

[![Home screen](images/home.webp)](images/home.webp)

Pick a fight, then a phase or a single mechanic, a strategy and your seat. Bots take the seats you leave empty. Interface, graphics and audio settings are on the same screen, and `ESC` opens them during a fight.

## Practice

[![A late phase of Dragonsong's Reprise](images/fight-dsr-late.webp)](images/fight-dsr-late.webp)

The arena, models, animations and visual effects come from your own game files, on the same timeline as the mechanics.

- The timeline at the bottom pauses, rewinds, slows down or speeds up a solo run.
- The boxes under the timeline set the random parts of a mechanic, so you can repeat the assignment you struggle with.
- `J` takes or gives back a seat. Give it back to watch the bots solve the mechanic.
- `HOME` starts the attempt again.

## Themes

| `ffxiv` | `strike` |
| --- | --- |
| [![Interface with the ffxiv theme](images/theme-ffxiv.webp)](images/theme-ffxiv.webp) | [![Interface with the strike theme](images/theme-strike.webp)](images/theme-strike.webp) |

Same moment, same pull. `ffxiv` uses the interface textures of your game installation. `strike` is XIVSim's own style and needs no game files.

## Character creator

[![Character creator in the forest scene](images/creator-hero.webp)](images/creator-hero.webp)

Open **Character creator** from the home screen and give it your game folder. To unlock the 8.0 options, also give it the folder of the official 8.0 benchmark. Your game stays required, because the benchmark only holds part of the files.

**What 8.0 adds**

- RGB colours for skin, hair, highlights and each eye. Select a colour chip to open the sliders or type a hex code.
- Pupil size and eye highlights.
- Eyelash and eyebrow colours.
- Lip opacity, gloss and contour.
- Three face paint layers, each with its own pattern, colour and opacity.

**What XIVSim adds to the benchmark**

- Every gear slot, two dyes per piece, glasses, main hand and off hand.
- Import from the game's saved appearances, a `.chara` file or a Glamourer design.
- Use the character in solo practice and in sessions.

The sign † marks a setting whose exact behaviour was deduced and still has to be confirmed against the released game.

[![Close-up with vivid hair, eyes, lips and face paint](images/creator-face-80.webp)](images/creator-face-80.webp)

The black mage of the DSR party, with settings that 7.x does not have: cyan and pink hair in free RGB colours, one amber and one violet eye, cyan lashes, magenta brows and three face paint layers. **Hide panels** clears the view. The round buttons change the scene, the clock switches between day and night.

## Play together

[![Players of a session, with their seats and ping](images/multi-lobby.webp)](images/multi-lobby.webp)

1. On the home screen, pick the fight, then select **Host** under **Play together** and share the code or the invitation link.
2. Friends join from the desktop app or the browser, and each takes a seat.
3. Bots fill the rest. The public server is already configured.

Everyone needs the same version of XIVSim.

## Website

[![Strategy page with a diagram and the job of each role](images/site-strats.webp)](images/site-strats.webp)

[Strategies](https://xivsim.raidslop.workers.dev/strats.html) shows where each role goes, step by step, with a link to practise the mechanic. For TEA and DSR with the LPDU strategy, the **Mitsheet** tab lists the mitigation of your seat and job.

[![Analyzer showing who was outside the stacks](images/site-analyzer.webp)](images/site-analyzer.webp)

The [Analyzer](https://xivsim.raidslop.workers.dev/analyze.html) reads a supported FF Logs pull and names the first mistake, who made it and where everyone stood. This is the anonymized sample available on the page.

## Go further

[Improve a strategy](contributing/strategies.md) · [Write a scenario](contributing/scenarios.md) · [Git guide](contributing/git.md) · [Report a problem](https://github.com/ayoubleg/xivsim/issues)
