// `collect ui`: copies the interface files of the game (fonts, ULD layouts and the textures they cite) into packs/common/game, exact bytes,
// and writes packs/common/game/ui_index.toml (element -> uld -> textures).
//
//   collect ui-probe [--game <install>]                  lists the ui/uld files found (names come from strings of the game executable)
//   collect ui --pack-root <packsDir> [--game <install>]   copies and writes the index
//
// The SqPack index has only hashes, no names. Names are recovered by hashing candidates: every identifier-like string of
// ffxiv_dx11.exe (the client builds paths as "ui/uld/%s.uld" from bare names) plus the names the ULDs themselves cite.
using System.Text;
using System.Text.RegularExpressions;
using Lumina;

static class UiAssets
{
    /// <summary>All (folderHash &lt;&lt; 32 | fileHash) entries of the "ui" category index (060000), plus of the "common" index (000000).</summary>
    static HashSet<ulong> ReadIndex(string game, string cat)
    {
        var path = Path.Combine(game, "sqpack", "ffxiv", cat + ".win32.index");
        var b = File.ReadAllBytes(path);
        var hdr = BitConverter.ToUInt32(b, 0x0C);                   // SqPack header size
        var segOff = BitConverter.ToUInt32(b, (int)hdr + 8);        // index header: [0] size, [1] type, [2] file segment offset, [3] size
        var segLen = BitConverter.ToUInt32(b, (int)hdr + 12);
        var set = new HashSet<ulong>();
        for (var o = segOff; o + 16 <= segOff + segLen; o += 16)
        {
            var file = BitConverter.ToUInt32(b, (int)o);
            var folder = BitConverter.ToUInt32(b, (int)o + 4);
            set.Add(((ulong)folder << 32) | file);
        }
        return set;
    }

    static ulong Hash(GameData data, string path)
    {
        path = path.ToLowerInvariant();
        var i = path.LastIndexOf('/');
        return GameData.GetFileHash(path.Substring(0, i), path.Substring(i + 1));
    }

    static HashSet<string> Words(string game)
    {
        var bytes = File.ReadAllBytes(Path.Combine(game, "ffxiv_dx11.exe"));
        var s = Encoding.Latin1.GetString(bytes);
        var set = new HashSet<string>(StringComparer.Ordinal);
        foreach (Match m in Regex.Matches(s, @"[A-Za-z0-9_\-]{3,48}")) set.Add(m.Value);
        return set;
    }

    static readonly string[] Folders = { "ui/uld", "ui/uld/img01", "common/font" };

    public sealed class Found
    {
        public SortedSet<string> Uld = new(StringComparer.Ordinal), Tex = new(StringComparer.Ordinal);
        public int FolderEntries;
    }

    /// <summary>Finds files of ui/uld by name-guessing; Tex names are completed later from the ULD asset tables.</summary>
    public static Found Probe(GameData data, string game, out HashSet<ulong> idx)
    {
        idx = ReadIndex(game, "060000");
        var f = new Found();
        var folderHash = Hash(data, "ui/uld/x.uld") >> 32;
        f.FolderEntries = idx.Count(h => (h >> 32) == folderHash);
        foreach (var w in Words(game))
        {
            foreach (var cand in new[] { w, w.TrimStart('_') })
            {
                if (idx.Contains(Hash(data, $"ui/uld/{cand}.uld"))) f.Uld.Add($"ui/uld/{cand}.uld");
                if (idx.Contains(Hash(data, $"ui/uld/{cand}.tex"))) f.Tex.Add($"ui/uld/{cand}.tex");
                if (idx.Contains(Hash(data, $"ui/uld/{cand}_hr1.tex"))) f.Tex.Add($"ui/uld/{cand}_hr1.tex");
            }
        }
        return f;
    }

    // element -> ULD names (without folder / extension). Only those that exist in the game are copied; the others are listed as missing.
    static readonly (string element, string[] ulds)[] Elements =
    {
        ("party_list", new[] { "PartyList", "PartyMemberList", "Alliance", "Alliance48" }),
        ("target_info", new[] { "TargetInfo", "TargetInfoMainTarget", "TargetInfoCastBar", "TargetInfoBuffDebuff" }),
        ("focus_target", new[] { "FocusTargetInfo" }),
        ("target_cursor", new[] { "TargetCursor", "TargetCursorGrand" }),
        ("cast_bar", new[] { "CastBar", "CastBarEnemy" }),
        ("action_bar", new[] { "ActionBar", "ActionBarCustom", "ActionBarHorizontal", "ActionBarVertical", "ActionContents", "ActionCross", "ActionDoubleCrossLeft", "ActionDoubleCrossRight", "MainCross", "MainCommand" }),
        ("status", new[] { "Status", "StatusCustom", "StatusCustomProc", "StatusInfo", "Parameter" }),
        ("enemy_list", new[] { "EnemyList" }),
        ("limit_break", new[] { "LimitBreak" }),
        ("todo_list", new[] { "ToDoList", "ToDoContents", "ToDoQuest" }),
        ("screen_frame", new[] { "ScreenFrame" }),
        ("cursor", new[] { "Cursor", "CursorRect", "CursorLocation" }),
        ("nameplate", new[] { "NamePlate", "FlyText", "BattleTalk" }),
        ("chat", new[] { "ChatLog", "ChatLogPanel" }),
        ("exp_gauge", new[] { "Exp", "Concentration", "ContentGauge" }),
        ("generic_windows", new[] { "SelectString", "SelectYesNoDialogue", "SelectOk", "ContextMenu", "ContextMenuTitle", "ToolTipS", "Tooltip", "Description", "ItemDetail", "ActionDetail", "Dialogue", "InputString", "Talk", "ConfigSystem", "ConfigCharacter", "HudLayout", "HudLayoutRect", "Macro", "Notification", "Image", "Loading", "ListIcon", "ListGrid", "ListColorChooser", "ContentsFinder", "Inventory", "Character", "HowTo", "HelpWindow", "ReadyCheck", "CountDown", "ScreenInfo", "Title" }),
    };

    static readonly string[] FontNames =
    {
        "AXIS_12", "AXIS_14", "AXIS_18", "AXIS_36", "AXIS_96", "AXIS_10", "AXIS_16", "AXIS_20", "AXIS_24", "AXIS_28", "AXIS_30", "AXIS_32", "AXIS_48",
        "Jupiter_16", "Jupiter_20", "Jupiter_23", "Jupiter_45", "Jupiter_46", "Jupiter_90", "Jupiter_30", "Jupiter_40",
        "Meidinger_16", "Meidinger_20", "Meidinger_40", "MiedingerMid_10", "MiedingerMid_12", "MiedingerMid_14", "MiedingerMid_18", "MiedingerMid_36",
        "TrumpGothic_184", "TrumpGothic_23", "TrumpGothic_34", "TrumpGothic_68", "TrumpGothic_46", "TrumpGothic_92",
    };

    static string Ascii(byte[] b, int off, int max)
    {
        var e = off; while (e < off + max && b[e] != 0) e++;
        return Encoding.ASCII.GetString(b, off, e - off);
    }

    /// <summary>Asset table of a ULD (id, path): atkh at +0x10, its +8 field is the offset (from atkh) of the "ashd" list.</summary>
    public static List<(uint id, string path)> UldAssets(byte[] b)
    {
        var res = new List<(uint, string)>();
        var atkh = (int)BitConverter.ToUInt32(b, 8);
        var rel = (int)BitConverter.ToUInt32(b, atkh + 8);
        if (rel == 0) return res;
        var off = atkh + rel;
        if (Encoding.ASCII.GetString(b, off, 4) != "ashd") throw new InvalidDataException("no ashd");
        var ver = Encoding.ASCII.GetString(b, off + 4, 4);
        var count = (int)BitConverter.ToUInt32(b, off + 8);
        var size = ver == "0100" ? 52 : 56;
        for (var i = 0; i < count; i++)
        {
            var o = off + 16 + i * size;
            res.Add((BitConverter.ToUInt32(b, o), Ascii(b, o + 4, 44)));
        }
        return res;
    }

    public static int Run(GameData data, string game, string packRoot)
    {
        var root = Path.Combine(packRoot, "common", "game");
        var copied = new SortedDictionary<string, long>(StringComparer.Ordinal);
        var missing = new List<string>();
        bool Copy(string p)
        {
            p = p.ToLowerInvariant();
            if (copied.ContainsKey(p)) return true;
            var f = data.GetFile(p);
            if (f == null) return false;
            var t = Path.Combine(root, p.Replace('/', Path.DirectorySeparatorChar));
            Directory.CreateDirectory(Path.GetDirectoryName(t)!);
            File.WriteAllBytes(t, f.Data);
            copied[p] = f.Data.Length;
            return true;
        }

        // Fonts: every FDT of the candidate list, then the font textures font1..font9 and the lobby variants.
        var fonts = new List<string>();
        foreach (var n in FontNames)
            foreach (var suffix in new[] { "", "_lobby" })
                if (Copy($"common/font/{n}{suffix}.fdt")) fonts.Add($"common/font/{n}{suffix}.fdt");
        var fontTex = new List<string>();
        foreach (var stem in new[] { "font", "font_lobby", "font_hr", "font_lobby_hr" })
            for (var i = 0; i <= 12; i++)
                foreach (var suffix in new[] { ".tex", "_hr1.tex" })
                    if (Copy($"common/font/{stem}{i}{suffix}")) fontTex.Add($"common/font/{stem}{i}{suffix}");

        // Action icons (Action sheet `Icon`) into ui/icon, and `icon` in the packs' game/index.toml
        UiIcons.Run(data, packRoot, Copy);

        // Theme folders: textures are looked up in ui/uld first, then in a theme folder (probed below, per texture).
        var themes = new[] { "light", "third", "classic", "dark", "theme1", "theme2", "theme3", "img01", "img02", "img03", "img04", "img05", "img06" };

        var toml = new StringBuilder();
        toml.AppendLine("# Interface files of the game gathered by `collect ui` (paths relative to packs/common/game). Generated; do not edit.");
        toml.AppendLine("format = 1");
        toml.AppendLine();
        toml.AppendLine("[fonts]");
        toml.AppendLine("fdt = [" + string.Join(", ", fonts.Select(x => $"\"{x}\"")) + "]");
        toml.AppendLine("tex = [" + string.Join(", ", fontTex.Select(x => $"\"{x}\"")) + "]");
        toml.AppendLine();
        var themeSeen = new SortedSet<string>();
        foreach (var (element, ulds) in Elements)
        {
            foreach (var n in ulds)
            {
                var p = $"ui/uld/{n}.uld";
                if (!Copy(p)) { missing.Add(p); continue; }
                var bytes = File.ReadAllBytes(Path.Combine(root, p.ToLowerInvariant().Replace('/', Path.DirectorySeparatorChar)));
                var texs = new List<string>();
                foreach (var (id, tp) in UldAssets(bytes))
                {
                    if (tp.Length == 0) continue;
                    var stem = tp.EndsWith(".tex") ? tp[..^4] : tp;
                    var found = new List<string>();
                    foreach (var v in new[] { stem + ".tex", stem + "_hr1.tex" })
                        if (Copy(v)) found.Add(v.ToLowerInvariant());
                    foreach (var th in themes)
                    {
                        var rel = stem.StartsWith("ui/uld/") ? stem["ui/uld/".Length..] : stem;
                        foreach (var v in new[] { $"ui/uld/{th}/{rel}.tex", $"ui/uld/{th}/{rel}_hr1.tex" })
                            if (Copy(v)) { found.Add(v.ToLowerInvariant()); themeSeen.Add(th); }
                    }
                    if (found.Count == 0) missing.Add($"{tp} (cited by {p})");
                    texs.AddRange(found);
                }
                toml.AppendLine($"[[element]]");
                toml.AppendLine($"name = \"{element}\"");
                toml.AppendLine($"uld = \"{p.ToLowerInvariant()}\"");
                toml.AppendLine("textures = [" + string.Join(", ", texs.Select(x => $"\"{x}\"")) + "]");
                toml.AppendLine();
            }
        }
        if (missing.Count > 0)
        {
            toml.AppendLine("# not found in the game index:");
            foreach (var m in missing) toml.AppendLine($"#   {m}");
        }
        File.WriteAllText(Path.Combine(root, "ui_index.toml"), toml.ToString());
        Console.WriteLine($"{copied.Count} files, {copied.Values.Sum()} bytes; themes seen: {string.Join(",", themeSeen)}; missing {missing.Count}");
        foreach (var m in missing) Console.WriteLine($"MISSING {m}");
        return 0;
    }

    public static int RunProbe(GameData data, string game)
    {
        var f = Probe(data, game, out _);
        Console.WriteLine($"ui/uld folder entries: {f.FolderEntries}; uld found: {f.Uld.Count}; tex found: {f.Tex.Count}");
        foreach (var u in f.Uld) Console.WriteLine(u);
        foreach (var t in f.Tex) Console.WriteLine(t);
        return 0;
    }
}
