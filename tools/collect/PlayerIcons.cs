// Interface icons shared by every fight (docs/tech/ui.md "Icônes"), gathered by `collect players` into packs/common/game:
//  - [job."<ClassJob id>"] icon: the framed job icon 062100 + id (every ClassJob row whose icon exists in the game);
//  - [action."<id>"] icon: the Action row's icon, for the player actions declared by `[[action]]` in packs/*/pack.toml;
//  - [status."<id>"] icon: the Status row's icon, for the `status` of those declarations.
// Same path scheme and high-resolution preference as the status icons of `collect pack` (PackActions.cs IconPath / PickIcon).
using System.Text.RegularExpressions;
using Lumina;
using Sheets = Lumina.Excel.Sheets;

static class PlayerIcons
{
    static string IconPath(uint icon, bool hr) => $"ui/icon/{icon / 1000 * 1000:D6}/{icon:D6}{(hr ? "_hr1" : "")}.tex";

    static string? Pick(GameData data, uint icon)
    {
        if (icon == 0) return null;
        if (data.FileExists(IconPath(icon, true))) return IconPath(icon, true);
        if (data.FileExists(IconPath(icon, false))) return IconPath(icon, false);
        return null;
    }

    public sealed class Result
    {
        public SortedDictionary<long, string> Jobs = new(), Actions = new(), Statuses = new();
        public List<string> Notes = new();
        public IEnumerable<string> Files => Jobs.Values.Concat(Actions.Values).Concat(Statuses.Values);
    }

    /// <summary>`[[action]]` blocks of every pack.toml under packRoot: (action id, status id or 0).</summary>
    static IEnumerable<(long action, long status)> Declared(string packRoot)
    {
        foreach (var f in Directory.GetFiles(packRoot, "pack.toml", SearchOption.AllDirectories).OrderBy(x => x, StringComparer.Ordinal))
        {
            long id = 0, st = 0; var inAction = false;
            foreach (var raw in File.ReadAllLines(f).Append("[end]"))
            {
                var l = raw.Trim();
                if (l.StartsWith("["))
                {
                    if (inAction && id != 0) yield return (id, st);
                    inAction = l == "[[action]]"; id = 0; st = 0;
                    continue;
                }
                if (!inAction) continue;
                var m = Regex.Match(l, @"^(id|status)\s*=\s*(\d+)");
                if (!m.Success) continue;
                if (m.Groups[1].Value == "id") id = long.Parse(m.Groups[2].Value); else st = long.Parse(m.Groups[2].Value);
            }
        }
    }

    public static Result Collect(GameData data, string packRoot)
    {
        var r = new Result();
        var jobs = data.GetExcelSheet<Sheets.ClassJob>()!;
        foreach (var row in jobs)
        {
            if (row.RowId == 0 || row.Abbreviation.ToString() == "") continue;
            var p = Pick(data, 62100 + row.RowId);
            if (p != null) r.Jobs[row.RowId] = p;
        }
        var actions = data.GetExcelSheet<Sheets.Action>()!;
        var statuses = data.GetExcelSheet<Sheets.Status>()!;
        foreach (var (a, s) in Declared(packRoot))
        {
            var ar = actions.GetRowOrDefault((uint)a);
            var ap = ar == null ? null : Pick(data, ar.Value.Icon);
            if (ap != null) r.Actions[a] = ap; else r.Notes.Add($"action {a}: no icon in the game");
            if (s == 0) continue;
            var sr = statuses.GetRowOrDefault((uint)s);
            var sp = sr == null ? null : Pick(data, sr.Value.Icon);
            if (sp != null) r.Statuses[s] = sp; else r.Notes.Add($"status {s}: no icon in the game");
        }
        return r;
    }

    public static void Write(TomlWriter w, Result r)
    {
        w.Comment("Interface icons (docs/tech/ui.md): job icons of every ClassJob row (062100 + id), icons of the player actions declared by the packs and of their statuses.").Blank();
        foreach (var (id, p) in r.Jobs) w.Header($"job.\"{id}\"").Str("icon", p).Blank();
        foreach (var (id, p) in r.Actions) w.Header($"action.\"{id}\"").Str("icon", p).Blank();
        foreach (var (id, p) in r.Statuses) w.Header($"status.\"{id}\"").Str("icon", p).Blank();
    }
}
