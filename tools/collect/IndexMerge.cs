// Merge of a generated game/index.toml part into the existing file: each sub-command of `collect` replaces only the tables it
// owns (by root name: `race."x".y` has the root `race`) and keeps every other table of the file as it is, comments included.
// Deterministic: the result depends only on the existing text and the generated text (LF line ends, one blank line between blocks).
//
// A block = a header line (`[a.b]` or `[[a.b]]` at column 0) with the comment lines right above it, up to the next block.
// The preamble = what comes before the first block (top-level keys such as `format = 1`, file comments).
using System.Text;

static class IndexMerge
{
    sealed record Block(string Root, List<string> Lines);

    static string Root(string headerLine)
    {
        var s = headerLine.TrimStart('[').TrimEnd(' ', ']');
        var i = s.IndexOf('.');
        return (i < 0 ? s : s[..i]).Trim();
    }

    static bool IsHeader(string l) => l.Length > 0 && l[0] == '[';

    static (List<string> preamble, List<Block> blocks) Split(string text)
    {
        var lines = text.Replace("\r\n", "\n").Split('\n').ToList();
        var starts = new List<int>();
        for (var i = 0; i < lines.Count; i++)
        {
            if (!IsHeader(lines[i])) continue;
            var s = i;
            while (s > 0 && lines[s - 1].StartsWith('#') && !starts.Contains(s - 1) && !IsHeader(lines[s - 1])) s--;
            starts.Add(s);
        }
        var pre = lines.Take(starts.Count > 0 ? starts[0] : lines.Count).ToList();
        var blocks = new List<Block>();
        for (var k = 0; k < starts.Count; k++)
        {
            var end = k + 1 < starts.Count ? starts[k + 1] : lines.Count;
            var body = lines.Skip(starts[k]).Take(end - starts[k]).ToList();
            var h = body.First(IsHeader);
            blocks.Add(new Block(Root(h), Trim(body)));
        }
        return (Trim(pre), blocks);
    }

    static List<string> Trim(List<string> l)
    {
        var a = 0; var b = l.Count;
        while (a < b && l[a].Trim().Length == 0) a++;
        while (b > a && l[b - 1].Trim().Length == 0) b--;
        return l.Skip(a).Take(b - a).ToList();
    }

    /// <summary>The generated blocks whose root is owned replace the existing ones; existing blocks of other roots are kept.
    /// <paramref name="generatedFirst"/>: the generated part comes first, the kept blocks after it (a generator that writes
    /// the whole body of the file); otherwise the kept blocks keep their place and the generated ones go at the end
    /// (a generator that owns one trailing table). <paramref name="ownsPreamble"/>: the preamble of the generated text replaces
    /// the existing one.</summary>
    public static string Merge(string? existing, string generated, Func<string, bool> owned, bool generatedFirst, bool ownsPreamble)
    {
        var (gPre, gBlocks) = Split(generated);
        if (string.IsNullOrWhiteSpace(existing)) return Join(gPre, gBlocks);
        var (ePre, eBlocks) = Split(existing);
        var kept = eBlocks.Where(b => !owned(b.Root)).ToList();
        var pre = ownsPreamble ? gPre : ePre;
        var gen = gBlocks.Where(b => owned(b.Root)).ToList();
        return Join(pre, generatedFirst ? gen.Concat(kept).ToList() : kept.Concat(gen).ToList());
    }

    static string Join(List<string> pre, List<Block> blocks)
    {
        var sb = new StringBuilder();
        if (pre.Count > 0) { foreach (var l in pre) sb.Append(l).Append('\n'); }
        foreach (var b in blocks)
        {
            if (sb.Length > 0) sb.Append('\n');
            foreach (var l in b.Lines) sb.Append(l).Append('\n');
        }
        return sb.ToString();
    }

    /// <summary>Roots written by `collect players` (races, players, weapon tables, motion tables, icons of the jobs / actions /
    /// statuses of the party). Not `action_icon`: that is `collect ui`'s.</summary>
    public static readonly HashSet<string> PlayersRoots = new(StringComparer.Ordinal) { "weapons", "motion", "race", "player", "job", "action", "status" };

    /// <summary>Roots written by `collect pack` into the index of a fight.</summary>
    public static readonly HashSet<string> PackRoots = new(StringComparer.Ordinal)
        { "effect", "action", "npc", "status", "tether", "lockon", "marker", "territory", "sgb", "model", "material" };

    /// <summary>`collect merge-selftest`: checks the contract on synthetic text (no game needed).</summary>
    public static int SelfTest()
    {
        var fails = 0;
        void Check(bool ok, string what) { if (!ok) { fails++; Console.WriteLine("FAIL " + what); } }
        var ui = "# icons\n[action_icon]\n\"3\" = \"a.tex\"\n";
        var pl1 = "# head\nformat = 1\n\n# w\n[weapons]\nx = \"1\"\n\n[player.\"a\"]\nfolder = \"f\"\n\n[[player.\"a\".weapon_rig]]\nset = 1\n";
        var pl2 = pl1.Replace("\"f\"", "\"g\"");
        var a = Merge(null, pl1, PlayersRoots.Contains, true, true);
        var b = Merge(a, ui, new HashSet<string> { "action_icon" }.Contains, false, false);
        var c = Merge(b, pl2, PlayersRoots.Contains, true, true);
        var d = Merge(c, ui.Replace("a.tex", "b.tex"), new HashSet<string> { "action_icon" }.Contains, false, false);
        Check(b.Contains("[action_icon]") && b.Contains("[weapons]"), "ui then players keeps both");
        Check(c.Contains("folder = \"g\"") && c.Contains("[action_icon]") && c.Contains("# icons\n"), "players keeps action_icon and its comment");
        Check(d.Contains("b.tex") && !d.Contains("a.tex") && d.Contains("weapon_rig"), "ui replaces only action_icon");
        Check(Merge(c, pl2, PlayersRoots.Contains, true, true) == c, "players twice is identical");
        Check(Merge(d, ui.Replace("a.tex", "b.tex"), new HashSet<string> { "action_icon" }.Contains, false, false) == d, "ui twice is identical");
        Console.WriteLine(fails == 0 ? "merge-selftest: ok" : $"merge-selftest: {fails} failure(s)");
        return fails == 0 ? 0 : 1;
    }
}
