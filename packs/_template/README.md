# Gabarit de pack

Squelette minimal : une phase (`p1`), un boss, une mecanique (cone frontal), un choix, une strat (`default`) avec une
table de places et un bot, des locales `en` / `fr`, un test. Pas de `game/` (le moteur ne lit les fichiers du jeu que
si le dossier existe : A002 info). Guide complet : `docs/PACK_GUIDE.md`.

## Pourquoi ce dossier ne passe pas `check` sur place

Le moteur impose `[pack].id` = nom du dossier (P002), et les cles de texte doivent commencer par `<id>-` (L002) ; or un
identifiant Fluent ne peut pas commencer par `_`. Un pack dans un dossier `_template` ne peut donc pas etre valide : le
gabarit utilise l'id `tpl`, et `check` sur `packs/_template` donne `P002 ... differs from the folder name`. C'est voulu et
mesure (voir le guide, section "Ecarts doc / code").

## Creer un pack depuis le gabarit (verifie, PowerShell, depuis la racine du dépôt)

```powershell
$id = "dsr"
Copy-Item packs\_template "packs\$id" -Recurse
Remove-Item "packs\$id\README.md"
Get-ChildItem "packs\$id" -Recurse -File | ForEach-Object {
  $t = Get-Content $_.FullName -Raw -Encoding UTF8
  $t = $t -replace '\btpl\b', $id -replace '\btpl-', "$id-" -replace '\btpl_', "${id}_"
  [IO.File]::WriteAllText($_.FullName, $t, (New-Object Text.UTF8Encoding($false)))
}
target\debug\xivsim-cli.exe check "packs\$id"
```

Ensuite : remplacer les `PLACEHOLDER` (ids du jeu), renseigner `territory`, puis suivre le guide etape par etape.
