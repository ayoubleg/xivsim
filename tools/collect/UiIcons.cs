// Action icons of the interface (docs/tech/ui-game-assets.md "Icônes"), gathered by `collect ui`:
//  - the Action sheet's `Icon` column gives the icon of every action the packs know: the player actions declared by
//    `[[action]]` in packs/*/pack.toml, and the boss actions (ids of packs/*/ids.toml `[action]`, `[action."<id>"]`
//    tables of packs/*/game/index.toml; those files are only read);
//  - the icon file (high resolution when it exists, else the plain one) is copied raw to packs/common/game/ui/icon/...;
//  - the table `[action_icon]` of packs/common/game/index.toml (`"<action id>" = "<game path>"`) is the only thing written:
//    it is replaced as a whole on each run, nothing else of that file changes. (Not `[action."id"] icon`: the effects
//    index of a fight layer owns `[action."id"]`, and a stub from the base layer would shadow it.)
// The game gives every boss action without an artwork the generic icon 405 (red face on red): that is what the sheet says.
using System.Text.RegularExpressions;
using Lumina;
using Sheets = Lumina.Excel.Sheets;

static class UiIcons
{
    static string IconPath(uint icon, bool hr) => $"ui/icon/{icon / 1000 * 1000:D6}/{icon:D6}{(hr ? "_hr1" : "")}.tex";

    public static int Run(GameData data, string packRoot, Func<string, bool> copy)
    {
        var sheet = data.GetExcelSheet<Sheets.Action>()!;
        var ids = new SortedSet<uint>();
        foreach (var dir in Directory.GetDirectories(packRoot).OrderBy(x => x, StringComparer.Ordinal))
        {
            if (Path.GetFileName(dir).StartsWith('_')) continue;
            var toml = Path.Combine(dir, "pack.toml");
            if (File.Exists(toml))
            {
                var inAction = false;
                foreach (var raw in File.ReadAllLines(toml))
                {
                    var l = raw.Trim();
                    if (l.StartsWith("[")) { inAction = l == "[[action]]"; continue; }
                    var m = Regex.Match(l, @"^id\s*=\s*(\d+)");
                    if (inAction && m.Success) ids.Add(uint.Parse(m.Groups[1].Value));
                }
            }
            var idsToml = Path.Combine(dir, "ids.toml");
            if (File.Exists(idsToml))
            {
                var inTable = false;
                foreach (var raw in File.ReadAllLines(idsToml))
                {
                    var l = raw.Trim();
                    if (l.StartsWith("[")) { inTable = l == "[action]"; continue; }
                    var m = Regex.Match(l, @"^[A-Za-z0-9_]+\s*=\s*(\d+)");
                    if (inTable && m.Success) ids.Add(uint.Parse(m.Groups[1].Value));
                }
            }
            var index = Path.Combine(dir, "game", "index.toml");
            if (File.Exists(index))
                foreach (var raw in File.ReadAllLines(index))
                {
                    var m = Regex.Match(raw, @"^\[action\.""(\d+)""\]");
                    if (m.Success) ids.Add(uint.Parse(m.Groups[1].Value));
                }
        }

        var table = new List<string>();
        var none = 0;
        foreach (var aid in ids)
        {
            var row = sheet.GetRowOrDefault(aid);
            if (row == null || row.Value.Icon == 0) { none++; continue; }
            var icon = (uint)row.Value.Icon;
            string? p = null;
            if (copy(IconPath(icon, true))) p = IconPath(icon, true);
            else if (copy(IconPath(icon, false))) p = IconPath(icon, false);
            if (p == null) { none++; continue; }
            table.Add($"\"{aid}\" = \"{p}\"");
        }

        var common = Path.Combine(packRoot, "common", "game", "index.toml");
        var gen = "# Icon of each action id the packs know (Action sheet `Icon`), written by `collect ui`; read by the interface.\n[action_icon]\n"
            + string.Join("\n", table) + (table.Count > 0 ? "\n" : "");
        var merged = IndexMerge.Merge(File.Exists(common) ? File.ReadAllText(common, System.Text.Encoding.UTF8) : null, gen,
            r => r == "action_icon", generatedFirst: false, ownsPreamble: false);
        File.WriteAllBytes(common, new System.Text.UTF8Encoding(false).GetBytes(merged));
        Console.WriteLine($"action icons: {table.Count} written, {none} actions without an icon");
        return 0;
    }
}
