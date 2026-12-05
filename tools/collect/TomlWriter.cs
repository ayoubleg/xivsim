// Deterministic TOML emitter for game/index.toml: caller order is kept (callers sort), no timestamps, LF line ends.
using System.Globalization;
using System.Text;

sealed class TomlWriter
{
    readonly StringBuilder sb = new();

    public static string Q(string s) => "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";

    public static string F(double v)
    {
        var s = v.ToString("R", CultureInfo.InvariantCulture);
        return s.Contains('.') || s.Contains('E') || s.Contains("N") || s.Contains("I") ? s : s + ".0";
    }

    public TomlWriter Comment(string text) { sb.Append("# ").Append(text).Append('\n'); return this; }
    /// <summary>Verbatim lines (hand-added parts of an existing index, read back by the tool).</summary>
    public TomlWriter Lines(string text) { if (text != "") sb.Append(text).Append('\n'); return this; }
    public TomlWriter Blank() { sb.Append('\n'); return this; }
    public TomlWriter Header(string h) { sb.Append('[').Append(h).Append("]\n"); return this; }
    public TomlWriter ArrayHeader(string h) { sb.Append("[[").Append(h).Append("]]\n"); return this; }
    public TomlWriter Raw(string key, string rawValue, string? comment = null)
    {
        sb.Append(key).Append(" = ").Append(rawValue);
        if (comment != null) sb.Append("  # ").Append(comment);
        sb.Append('\n');
        return this;
    }
    public TomlWriter Str(string key, string value, string? comment = null) => Raw(key, Q(value), comment);
    public TomlWriter Int(string key, long value, string? comment = null) => Raw(key, value.ToString(CultureInfo.InvariantCulture), comment);
    public TomlWriter Flt(string key, double value, string? comment = null) => Raw(key, F(value), comment);
    public TomlWriter Bool(string key, bool value) => Raw(key, value ? "true" : "false");

    public TomlWriter Strs(string key, IEnumerable<string> values)
    {
        var l = values.ToList();
        if (l.Count == 0) return this;
        if (l.Count <= 2 && l.All(v => v.Length < 60)) return Raw(key, "[" + string.Join(", ", l.Select(Q)) + "]");
        sb.Append(key).Append(" = [\n");
        foreach (var v in l) sb.Append("  ").Append(Q(v)).Append(",\n");
        sb.Append("]\n");
        return this;
    }

    public override string ToString() => sb.ToString();
}
