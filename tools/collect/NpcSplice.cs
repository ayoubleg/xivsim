using System.Text;

// collect pack <dir> --only-npc <oid,oid,...>: collects the files of those NPCs only and replaces only their
// [npc."<oid>"...] tables in the existing game/index.toml (plus the model.* / material.* tables it does not hold yet).
// Everything else in the index, and every other file of the pack, is left as it is. Used to add a kind to an index that was
// generated earlier without regenerating (and so without moving) the rest.
sealed partial class PackJob
{
    public static HashSet<long>? OnlyNpc;

    static List<(string header, string text)> Sections(string text)
    {
        var res = new List<(string, string)>();
        var cur = new StringBuilder(); var head = "";
        foreach (var line in text.Replace("\r\n", "\n").Split('\n'))
        {
            if (line.StartsWith('['))
            {
                if (head != "" || cur.Length > 0) res.Add((head, cur.ToString()));
                head = line.TrimStart('[').TrimEnd(']'); cur.Clear();
            }
            cur.Append(line).Append('\n');
        }
        res.Add((head, cur.ToString()));
        return res;
    }

    static string Root(string header, out string oid)
    {
        oid = "";
        if (!header.StartsWith("npc.\"")) return "";
        var e = header.IndexOf('"', 5);
        oid = header[5..e];
        return "npc";
    }

    int RunOnlyNpc(bool check)
    {
        ids = MiniToml.ParseFile(Path.Combine(packDir, "ids.toml"));
        LoadIds();
        npcDefs.RemoveAll(d => !OnlyNpc!.Contains(d.oid));
        CollectNpcs();
        var gen = Sections(BuildIndex());
        var indexPath = IndexOut != null ? Path.GetFullPath(IndexOut) : Path.Combine(packDir, "game", "index.toml");
        var old = File.ReadAllText(indexPath, Encoding.UTF8);
        var crlf = old.Contains("\r\n");
        var oldSec = Sections(old);
        var have = oldSec.Select(s => s.header).ToHashSet();
        var mine = new List<string>();
        var rest = new List<(string header, string text)>();
        var insertAt = -1;
        foreach (var s in oldSec)
        {
            if (Root(s.header, out var oid) == "npc" && OnlyNpc!.Contains(long.Parse(oid)))
            {
                if (insertAt < 0) insertAt = rest.Count;
                continue;
            }
            rest.Add(s);
        }
        var newNpc = gen.Where(s => Root(s.header, out var o) == "npc").ToList();
        var newModels = gen.Where(s => (s.header.StartsWith("model.") || s.header.StartsWith("material.")) && !have.Contains(s.header)).ToList();
        _ = insertAt;
        // keep npc entries ordered by oid, as the generator does: each oid goes before the first remaining npc table with a larger oid
        foreach (var grp in newNpc.GroupBy(s => { Root(s.header, out var o); return long.Parse(o); }).OrderBy(g => g.Key))
        {
            var at = rest.FindIndex(s => Root(s.header, out var o) == "npc" && long.Parse(o) > grp.Key);
            if (at < 0) at = rest.FindLastIndex(s => Root(s.header, out _) == "npc") + 1;
            if (at <= 0) at = rest.Count;
            rest.InsertRange(at, grp);
        }
        rest.AddRange(newModels);
        var sb = new StringBuilder();
        foreach (var s in rest) sb.Append(s.text);
        var outText = sb.ToString().TrimEnd('\n') + "\n";
        if (crlf) outText = outText.Replace("\n", "\r\n");
        var bytes = new UTF8Encoding(false).GetBytes(outText);

        int same = 0, written = 0, differ = 0, absent = 0; long total = 0;
        foreach (var (path, _) in files)
        {
            var b = Bytes(path); total += b.Length;
            var target = Target(path);
            var exists = File.Exists(target);
            var eq = exists && File.ReadAllBytes(target).AsSpan().SequenceEqual(b);
            if (check) { if (!exists) absent++; else if (eq) same++; else differ++; continue; }
            if (eq) { same++; continue; }
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            File.WriteAllBytes(target, b); written++;
        }
        var idxSame = File.ReadAllBytes(indexPath).AsSpan().SequenceEqual(bytes);
        if (!check && !idxSame) File.WriteAllBytes(indexPath, bytes);
        Console.WriteLine($"# collect pack {packId} --only-npc {string.Join(",", OnlyNpc!)} ({(check ? "check" : "write")})");
        Console.WriteLine($"files: {files.Count} ({total} bytes); " + (check ? $"identical {same}, different {differ}, absent {absent}" : $"written {written}, unchanged {same}"));
        Console.WriteLine($"index: {bytes.Length} bytes, npc tables replaced {newNpc.Count}, model/material tables added {newModels.Count}, {(idxSame ? "identical" : check ? "DIFFERS" : "written")}");
        foreach (var kv in files.GroupBy(f => LayerOf(f.Key) + " " + Category(f.Key)).OrderBy(g => g.Key, StringComparer.Ordinal))
            Console.WriteLine($"  {kv.Key,-34} {kv.Count(),5} {kv.Sum(f => (long)Bytes(f.Key).Length),12}");
        Console.WriteLine($"missing game files: {missing.Count}");
        foreach (var (p, from) in missing) Console.WriteLine($"  MISSING {p}   <- {string.Join(", ", from.Take(3))}");
        Console.WriteLine($"problems: {problems.Count}");
        foreach (var p in problems.Distinct().OrderBy(x => x, StringComparer.Ordinal)) Console.WriteLine("  " + p);
        return check ? (differ + absent == 0 && idxSame ? 0 : 3) : (missing.Count == 0 ? 0 : 2);
    }
}
