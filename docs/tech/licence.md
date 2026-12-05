# Licence de xivsim : ce que ça veut dire

Décidé le 02/12 (l'utilisateur a laissé le choix à l'orchestrateur). Fichiers : `LICENSE` (texte complet de la GPLv3),
`NOTICE.md` (ce qui dérive de quoi, avec la licence de chaque origine), `license = "GPL-3.0-only"` dans le
`Cargo.toml` racine, hérité par tous les crates (`license.workspace = true`).

## 1. Le choix : GPL-3.0-only, pas « or later »

Les packs et le runtime VFX dérivent du code de Waju-Sims. J'ai lu le `LICENSE` de Waju-Sims (texte GPLv3 standard)
et l'en-tête de ses fichiers GDScript : « This file is released under "GNU General Public License 3.0" ». Il n'y a **pas**
de « ou toute version ultérieure ». On ne peut pas accorder plus que ce que l'origine accorde : xivsim est donc
`GPL-3.0-only`. (La consigne de départ disait « or later » avec une réserve : c'est la réserve qui s'applique. Si tu es
l'auteur de Waju-Sims, tu peux relicencier ton propre code en « or later » ; sinon, laisser « only ».)

Le code « GPL-3.0-or-later » en amont (physis de Joshua Goins) peut entrer dans une œuvre GPL-3.0-only : pas de conflit.

## 2. Incompatibilités cherchées

- **Dépendances Rust** (`cargo metadata`, ~640 crates) : aucune incompatible. Une seule MPL-2.0 (`smartstring`),
  compatible avec la GPLv3. Sept crates Apache-2.0 seul (winit, cpal, ktx2...) : compatibles avec la GPLv3.
- **Polices** (OFL 1.1) : livrées telles quelles avec leur licence, séparées du code : pas de conflit.
- **Origines MIT / Apache-2.0 / WTFPL / BSD-3** (VFXEditor et FFXIVClientStructs : MIT ; Penumbra et cactbot :
  Apache-2.0 ; Lumina : WTFPL v2, vérifié le 05/12/2026 ; BossMod : BSD-3-Clause) : une œuvre GPL peut les inclure,
  l'inverse non. Aucun code ne repart sous MIT depuis ce dépôt. Les textes sont dans `licenses/`.
- **Contenu Square Enix** (fichiers du jeu, exports Meddle, noms du jeu) : hors GPL, voir §4.
- **Meddle et AsuMech sont sous AGPL-3.0** (vérifié le 05/12/2026) : on ne lit que le format d'export de Meddle et on
  ne reprend que des faits de combat d'AsuMech, aucun code ; à la charge du mainteneur de confirmer cette lecture. Et
  `docs/tech/xivformats.md` §13.1 dit encore « dépôt MIT OR Apache-2.0 » : phrase périmée, `NOTICE.md` fait foi.
- Aucun code n'est à supprimer.

## 3. Version publique et version privée

| | Privée (aujourd'hui) | Publique |
|---|---|---|
| Obligation GPL | Aucune tant que rien n'est distribué à des tiers | Dès qu'un binaire (ou la version web WASM, qui est une distribution) est donné à quelqu'un : fournir le code source correspondant sous GPLv3, avec `LICENSE` et `NOTICE.md` |
| Packs | Libres | Les scripts Rhai / données traduits du GDScript sont une œuvre dérivée : GPLv3 aussi |
| Fichiers du jeu | Sur ta machine | **Jamais** dans le dépôt ni dans le site : le moteur les lit bruts à l'exécution (le web les demande en HTTP à l'hôte du pack : à ne pas héberger publiquement) |
| Noms du jeu (`game.*.toml`) | Commités | Commités : publics dans l'API XIVAPI et le CSV, texte (c) Square Enix, hors GPL. Risque jugé faible, pas nul |
| Polices | Embarquées | Embarquées : OFL autorise la redistribution, licence jointe |

Un serveur qui fait tourner le moteur pour des joueurs (multijoueur) n'oblige pas à publier (la GPL n'est pas l'AGPL),
mais le client web distribué, lui, est une distribution.

## 4. Ce que tu dois encore décider

1. **Licence du contenu des packs.** Il vient de GDScript GPLv3 : GPLv3 est le seul choix sûr tant que ce lien existe.
   Une licence plus ouverte (CC0, MIT) exigerait de réécrire sans dérivation, ou l'accord de l'auteur de Waju-Sims. À
   décider aussi : séparer ou non le dépôt des packs de celui du moteur (la GPL du moteur ne s'étend pas aux données
   d'un pack qu'il charge, mais les scripts Rhai dérivés restent GPL).
2. **Hébergement du web** : les fichiers du jeu ne peuvent pas être servis publiquement. Voir `docs/tech/app-game.md`.
3. **« only » ou « or later »** si tu es titulaire des droits de Waju-Sims (§1).
4. **Meddle** : licence AGPL-3.0 vérifiée ; voir §2.
5. **Marque** : le README doit dire que le projet n'est pas affilié à Square Enix (formulé dans `NOTICE.md`).

Ce document n'est pas un avis juridique.
