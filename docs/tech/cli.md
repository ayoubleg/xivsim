# `xivsim-cli` : mode d'emploi

Crate `crates/cli`, binaire `xivsim-cli`. Contrat : `docs/design/05-cli.md`. Pas de Bevy, pas de GPU. En PowerShell :

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build -p xivsim-cli
$x = "target\debug\xivsim-cli.exe"
```

Un pack est un dossier (`packs\tea`) ; sa base (`pack.toml` : `base = "common"`) est cherchée à côté (`packs\common`).
`--base <dossier>` la remplace (utile pour les packs de test copiés ailleurs).

## Codes de sortie

| Code | Sens |
|---|---|
| 0 | run sans fail, commande réussie, journaux identiques (ou dans la tolérance) |
| 1 | run avec fails, écarts de journal, tests ou essais à blanc en échec, erreurs de `check` |
| 2 | usage, pack qui ne se monte pas, fichier illisible, désaccord pack / journal (« config mismatch ») |
| 3 | erreur de script |
| 4 | délai dépassé (`--max-s`, 1500 s de jeu par défaut) |

## Lancer un run

```powershell
& $x run packs\tea --phase p1 --mech protean_1 --choice p1_tornado1=5 --journal out\p1.jsonl
& $x run packs\tea --phase 1 --mech-index 3          # numéro du menu, 1-based (Godot --mech=3)
& $x run packs\tea --phase p1 --start protean_1       # la phase depuis ce point de départ
& $x run packs\tea --phase p1                          # la phase entière depuis son premier départ
& $x run packs\tea --full-pull
```

- Tous les sièges sont des bots. `--choice clé=n` force un choix ou un tirage caché (`_p1_throttle_b2=3`, préfixe `_`).
  Une clé inconnue ou une valeur hors plage est une erreur d'usage (code 2) : rien ne tourne.
- Sortie : `[SIM] resolution: …` (graine et choix, avec « forced / drawn / default »), les lignes
  `[SIM t] FAIL …` / `END …`, puis `[SIM] result: …`.
- Chemin par défaut : une session locale (`xivsim_session::solo`), comme l'application. `--direct` court-circuite la
  session ; `--debug <tag>` et `--profile-scripts` l'imposent (la session ne transporte ni les étiquettes de debug
  ni les compteurs d'opérations Rhai). Les deux chemins donnent le même journal (testé).
- `--journal` écrit le journal au format oracle schéma 2 ; l'en-tête est rempli comme celui de Godot (mécanique,
  départ, choix avec libellés anglais, `args`). `git_commit` contient le hash logique du pack.

## Valider un pack

```powershell
& $x check packs\tea                       # statique + scripts + essais à blanc R001 + tests R002
& $x check packs\tea --quick               # R001 : run par défaut seulement
& $x check packs\tea --no-run              # sans R001 / R002
& $x check packs\tea --show-sources        # chaque fichier logique et sa couche (common: / tea:)
& $x check packs\tea --show-timeline p1    # timeline après expansion et tri
& $x check packs\tea --json -j 8
```

R001 lance chaque mécanique de chaque phase pour chaque strat (bots, graine 0), puis chaque option de chaque choix
déclaré de la mécanique, un facteur à la fois, en parallèle (`-j`). Une erreur de script, un run qui ne finit pas, ou
une clé de texte absente à l'exécution est une erreur R001. R002 = les fichiers `tests/*.toml` qui échouent.
Un pack qui ne se monte pas : les diagnostics sont imprimés, code 2. Sinon, erreurs : code 1.

## Tests de pack

```powershell
& $x test packs\tea [filtre] [--oracle-root <racine du dépôt>]
```

Format : `docs/design/03-pack-format.md` §3.12. `expect.oracle` (chemin relatif à la racine du dépôt, trouvée en
remontant jusqu'au dossier `oracle`) enchaîne la comparaison de journal quand le fichier existe.

## Comparer des journaux

```powershell
& $x journal diff a.jsonl b.jsonl [--json] [--no-height] [--pos-tol 0.002] [--face-tol 0.5] [--y-tol 0.05]
                                  [--ignore tether_removed@1] [--divergences f.toml] [--max-report 50]
& $x journal oracle oracle\p1\m3_protean_1__p1_tornado1-5.jsonl --pack packs\tea
& $x journal parity oracle\p1 --pack packs\tea -j 8 --csv out\p1.csv
& $x parity packs\tea --oracle-dir oracle\p1            # même chose, pack en premier
& $x journal show a.jsonl --frame 233 --entity t1
```

`journal oracle` relit l'en-tête du journal Godot, reconstruit le run (phase, mécanique, départ, **toutes** les valeurs
tirées forcées, hasard caché compris quand l'en-tête est de schéma 2), le joue sur notre sim et compare. Le libellé
anglais de la mécanique doit être égal à celui du journal (sinon « config mismatch », code 2). Le journal oracle de
schéma 1 n'enregistre pas les tirages cachés : si notre run en tire un, la ligne de `parity` dit `needs_hidden_rolls`
au lieu de `DIFF`.

### Ce que le diff compare

Les deux fichiers sont lus en flux, groupés par image `f`. Un événement est comparé dans l'ordre d'émission ; les
écarts sont rangés par catégorie : `header`, `event`, `timing` (même contenu à une autre image : le décalage est
donné ; `reordered` = même image, autre ordre), `draw` (`rng_draw` / `config_read`, comparés par contenu : `i`, `via`,
`site`, `options`, `source` ignorés, les lectures `logic:false` aussi), `entity` (apparition / disparition),
`position`, `height`, `facing`, `status`, `flags`, `verdict`. Tolérances : position 0,002 y, cap 0,5° (distance
angulaire), hauteur 0,05 y, temps 1e-4 s, `speed` 1e-3, `tick_left` 1/60 + 1e-4. Les événements qui n'existent pas
côté Godot sont toujours ignorés (`status_expired`, `script_error`, `silent_fail`, …) ; `name` et `name_id` de
`npc_spawned` aussi (sauf `--compare-names`).

Résultat : `identical`, `within_tol` (des écarts non nuls mais dans les tolérances : à lire comme « conforme »),
`DIFF`, `config_mismatch`. Le rapport donne, par catégorie, le nombre total d'écarts et les premiers (ligne des deux
fichiers, champ, valeurs, écart), le contexte de la première divergence, et par entité l'écart de position maximal et
l'image où il a lieu.

**Distance au seuil.** Le journal ne contient pas la forme qui décide d'un hit. Pour un `action_effect` dont les
`targets` diffèrent, le rapport donne la distance au sol, depuis la position de l'effet, des joueurs touchés d'un
seul côté (échantillon précédent et courant) et la plus grande distance d'un joueur touché des deux côtés : le bord
réel de la forme est entre les deux. Pour un `fail` d'un seul côté, il donne le dernier `action_effect` et les quatre
joueurs les plus proches. (Le design prévoyait `--debug geom` dans notre sim ; `sim-core` n'a pas ce journal, voir
les notes d'implémentation.)

### Exceptions déclarées

`packs\<id>\tests\oracle_divergences.toml` (lu par `journal oracle` et `parity`, ou `--divergences`) :

```toml
[[ignore]]
event = "tether_removed"
game_phase = 1
reason = "…"
approved_by = ""     # vide tant que l'utilisateur n'a pas validé
```
Une exception sans `approved_by` est appliquée mais signalée (« unapproved divergence »).

### Tolérances à retenir

`y` : le siège `player_role` de l'en-tête oracle (r1) est repris comme siège « toi » du rejeu (`RunSpec::focus`) et
tombe avec la gravité du nœud `Player` de Godot ; depuis la vague de parité P1 (notes d'implémentation « tea-p1 »)
plus aucune image ne sort de la tolérance de hauteur sur P1. `--no-height` reste disponible. Un test de pack peut
fixer ce siège : `[run] focus = "r1"`.

## Autres commandes

```powershell
& $x choices packs\tea --json > choices.json   # format de Godot --list-choices (comparable avec oracle\generate.ps1)
& $x list packs\tea                             # phases, départs, mécaniques, choix
& $x pack manifest packs\tea                    # écrit packs\tea\manifest.json (chemins logiques + SHA-256)
& $x host packs\tea --nickname Hote --memory-clients 7 --phase p1 --mech protean_1
```

`host` : hôte + `n` clients simulés sur `MemoryTransport::hub(n)`. Les clients regardent (sièges en bots) ; le journal
est identique à celui d'un `run`, sauf `args` dans l'en-tête (testé avec 7 clients). `--listen` répond
« transport not available yet » (code 2) jusqu'à la phase 7.

## Tests du crate

```powershell
cargo test -p xivsim-cli
```
- `tests/diff.rs` : le diff sur un journal synthétique (chaque mutation détectée à la bonne ligne, dans la bonne
  catégorie) et sur un vrai journal `oracle/p1` (copie identique = zéro écart ; positions modifiées et événements
  supprimés retrouvés à la ligne exacte). Le test sur le vrai journal est sauté si `oracle/` est absent.
- `tests/run.rs`, `tests/cli.rs`, `tests/oracle_header.rs` : le binaire de bout en bout sur la fixture
  `tests/fixtures/tea` (copie du « Protean 1 » de `02` §10, pas le vrai pack TEA).
