// Minimal TOML reader for the files tools/collect reads (ids.toml, pack.toml, extra/*.toml): tables ([a.b."c"]), arrays of
// tables ([[x]]), and `key = value` where value is a string, integer (decimal or 0x hex), float, bool, a single-line array of
// those, or an inline table (kept as its raw text). It is not a general TOML parser: no multi-line values, no dates.
using System.Globalization;
using System.Text;

sealed class TomlTable : SortedDictionary<string, object>
{
    public TomlTable() : base(StringComparer.Ordinal) { }

    public TomlTable? Table(string key) => TryGetValue(key, out var v) ? v as TomlTable : null;
    public IEnumerable<KeyValuePair<string, TomlTable>> Tables() =>
        this.Where(kv => kv.Value is TomlTable).Select(kv => new KeyValuePair<string, TomlTable>(kv.Key, (TomlTable)kv.Value));
    public long? Int(string key) => TryGetValue(key, out var v) && v is long l ? l : null;
    public string? Str(string key) => TryGetValue(key, out var v) ? v as string : null;
    public List<object>? Array(string key) => TryGetValue(key, out var v) ? v as List<object> : null;
    public IEnumerable<long> Ints(string key) => Array(key)?.OfType<long>() ?? Enumerable.Empty<long>();
    public IEnumerable<string> Strs(string key) => Array(key)?.OfType<string>() ?? Enumerable.Empty<string>();
}

static class MiniToml
{
    public static TomlTable ParseFile(string path) => Parse(File.ReadAllText(path, Encoding.UTF8), path);

    public static TomlTable Parse(string text, string origin = "<toml>")
    {
        var root = new TomlTable();
        var cur = root;
        var n = 0;
        foreach (var raw in text.Split('\n'))
        {
            n++;
            var line = StripComment(raw).Trim();
            if (line.Length == 0) continue;
            if (line.StartsWith("[["))
            {
                var name = line.Trim('[', ']').Trim();
                var parent = Descend(root, SplitKey(name).SkipLast(1).ToList());
                var last = SplitKey(name).Last();
                if (!parent.TryGetValue(last, out var arr) || arr is not List<object> list) parent[last] = list = new List<object>();
                var t = new TomlTable();
                list.Add(t);
                cur = t;
            }
            else if (line.StartsWith('['))
            {
                cur = Descend(root, SplitKey(line.Trim('[', ']').Trim()));
            }
            else
            {
                var eq = IndexOfUnquoted(line, '=');
                if (eq < 0) throw new FormatException($"{origin}:{n}: expected key = value: {line}");
                var key = SplitKey(line[..eq].Trim());
                var value = ParseValue(line[(eq + 1)..].Trim(), origin, n);
                var tbl = Descend(cur, key.SkipLast(1).ToList());
                tbl[key.Last()] = value;
            }
        }
        return root;
    }

    static TomlTable Descend(TomlTable from, List<string> keys)
    {
        var t = from;
        foreach (var k in keys)
        {
            if (!t.TryGetValue(k, out var next) || next is not TomlTable nt) t[k] = nt = new TomlTable();
            t = nt;
        }
        return t;
    }

    static List<string> SplitKey(string s)
    {
        var res = new List<string>();
        var sb = new StringBuilder();
        var q = false;
        foreach (var c in s)
        {
            if (c == '"') { q = !q; continue; }
            if (c == '.' && !q) { res.Add(sb.ToString().Trim()); sb.Clear(); continue; }
            sb.Append(c);
        }
        res.Add(sb.ToString().Trim());
        return res;
    }

    static int IndexOfUnquoted(string s, char c)
    {
        var q = false;
        for (var i = 0; i < s.Length; i++)
        {
            if (s[i] == '"' && (i == 0 || s[i - 1] != '\\')) q = !q;
            else if (!q && s[i] == c) return i;
        }
        return -1;
    }

    static string StripComment(string s)
    {
        var i = IndexOfUnquoted(s, '#');
        return i < 0 ? s.TrimEnd('\r') : s[..i].TrimEnd('\r');
    }

    static object ParseValue(string v, string origin, int line)
    {
        if (v.StartsWith('"')) return ParseString(v, out _);
        if (v.StartsWith('['))
        {
            var items = new List<object>();
            var inner = v[1..v.LastIndexOf(']')].Trim();
            foreach (var part in SplitTop(inner)) if (part.Length > 0) items.Add(ParseValue(part, origin, line));
            return items;
        }
        if (v.StartsWith('{')) return v;
        if (v == "true") return true;
        if (v == "false") return false;
        var clean = v.Replace("_", "");
        if (clean.StartsWith("0x", StringComparison.OrdinalIgnoreCase)) return Convert.ToInt64(clean[2..], 16);
        if (long.TryParse(clean, NumberStyles.Integer, CultureInfo.InvariantCulture, out var l)) return l;
        if (double.TryParse(clean, NumberStyles.Float, CultureInfo.InvariantCulture, out var d)) return d;
        throw new FormatException($"{origin}:{line}: cannot parse value {v}");
    }

    static string ParseString(string v, out int len)
    {
        var sb = new StringBuilder();
        var i = 1;
        for (; i < v.Length && v[i] != '"'; i++)
        {
            if (v[i] == '\\' && i + 1 < v.Length) { i++; sb.Append(v[i] switch { 'n' => '\n', 't' => '\t', var c => c }); }
            else sb.Append(v[i]);
        }
        len = i + 1;
        return sb.ToString();
    }

    static IEnumerable<string> SplitTop(string s)
    {
        var depth = 0; var q = false; var start = 0;
        for (var i = 0; i < s.Length; i++)
        {
            var c = s[i];
            if (c == '"' && (i == 0 || s[i - 1] != '\\')) q = !q;
            else if (!q && (c == '[' || c == '{')) depth++;
            else if (!q && (c == ']' || c == '}')) depth--;
            else if (!q && depth == 0 && c == ',') { yield return s[start..i].Trim(); start = i + 1; }
        }
        if (start < s.Length) yield return s[start..].Trim();
    }
}
