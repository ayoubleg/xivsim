// collect audio, lanes 5 to 7 (docs/tech/audio.md section 7): zone music, scenery ambience, cutscene / voice.
// Everything here is read from game tables or game files; a link that no file proves is not written (it is reported).
//
//   music     TerritoryType.BGM (1001 = BGMSituation row, whose BGM ids are the null track) -> ContentFinderCondition ->
//             InstanceContent.BGM / WinBGM -> table BGM (File). MapRange instances of the LGB carry a BGM field too.
//   ambience  Sound instances (asset type 7) of the LGB layers and of the shared groups they place (SGB), with the world position
//             of the object, the SEParam block; the ESSB of the territory (weather id -> sound slots).
//   cutscene  InstanceContent.Cutscene -> Cutscene.Path -> cut/<path>.cutb -> the .scd files it cites.
using System.Globalization;
using System.Numerics;
using System.Text;
using System.Text.RegularExpressions;
using Lumina;
using Lumina.Data.Files;
using Lumina.Data.Parsing.Layer;
using LTransform = Lumina.Data.Parsing.Common.Transformation;
using LVec = Lumina.Data.Parsing.Common.Vector3;
using Lumina.Excel.Sheets;

static class AudioScene
{
    public sealed record Track(uint Bgm, string Role, string Path, long Size, string Encoding, uint Channels, uint Freq, uint LoopStart, uint LoopEnd, uint StreamBytes);
    public sealed record PhaseBgm(string Phase, uint Bgm, string Proof, string Source);
    /// A change of music inside a phase, `After` seconds from the phase's timeline entry (`call`) `At`; Silence = the null track.
    public sealed record MusicEvt(string Phase, string At, double After, uint Bgm, bool Silence, string Proof, string Source);
    public sealed record MapRangeBgm(string Layer, string Chain, uint InstanceId, uint Bgm, bool Enabled, bool ZoneInOnly, int Shape, int Priority, Vector3 Pos, Vector3 Scale);
    public sealed record SoundObj(string Layer, string[] Phases, string[] Chain, uint InstanceId, string Name, string Scd, Vector3 World, Vector3 LocalPos, Vector3 LocalRot, Vector3 LocalScale,
        int EffectType, int SoundEffectParamOffset, byte AutoPlay, byte NoFarClip, uint PointSelection, string ParamHex);
    public sealed record EssbEntry(uint Weather, string[][] Slots, uint PairA, uint PairB, uint Count, float Day, float Zero, float One);
    public sealed record CutInfo(uint Row, string Path, string Cutb, string[] Scds);

    public sealed class Scene
    {
        public uint Territory, Cfc, Content, TerritoryBgmRaw, Situation0, Situation1, Situation2;
        public uint InstanceBgm, WinBgm;
        public string Bg = "";
        public List<Track> Tracks = new();
        public List<PhaseBgm> PhaseBgms = new();
        public List<MusicEvt> Events = new();
        public List<MapRangeBgm> MapRanges = new();
        public List<SoundObj> Sounds = new();
        public string Essb = "";
        public List<EssbEntry> EssbEntries = new();
        public CutInfo? Cut;
        public List<string> Notes = new();
        public Dictionary<string, HashSet<string>> Files = new(StringComparer.Ordinal);   // game path -> lanes
        public void Need(string path, string lane) { if (!Files.TryGetValue(path, out var s)) Files[path] = s = new(); s.Add(lane); }
    }

    static string N(string p) => Collect.NormPath(p);
    // a TOML float always has a '.' (or an exponent): "100" would be an integer
    static string F(float v)
    {
        var s = v.ToString("R", CultureInfo.InvariantCulture);
        return s.Contains('.') || s.Contains('E') || s.Contains('N') || s.Contains('I') ? s : s + ".0";
    }
    static string V(Vector3 v) => $"[{F(v.X)}, {F(v.Y)}, {F(v.Z)}]";

    // ---- the combat pack's own index (read only): territory lgb list, phase -> layers, LVB references ----
    sealed record PackView(List<string> Lgb, Dictionary<string, List<string>> LayerPhases, string Essb, List<string> PhaseIds, string Lvb, List<(string Id, string Sgb)> Eobj);

    static PackView ReadPack(string packRoot, string fight, uint terr)
    {
        var text = File.ReadAllText(Path.Combine(packRoot, fight, "game", "index.toml"));
        var head = $"[territory.\"{terr}\"]";
        var i = text.IndexOf(head, StringComparison.Ordinal);
        if (i < 0) throw new InvalidDataException($"no {head} in the index of {fight}");
        var end = text.IndexOf("\n[", i + head.Length, StringComparison.Ordinal);
        var block = text[i..(end < 0 ? text.Length : end)];
        string[] List(string key, string s)
        {
            var m = Regex.Match(s, "(?m)^" + key + @" = \[(.*?)\]", RegexOptions.Singleline);
            return m.Success ? Regex.Matches(m.Groups[1].Value, "\"([^\"]+)\"").Select(x => x.Groups[1].Value).ToArray() : Array.Empty<string>();
        }
        var lgb = List("lgb", block).ToList();
        var refs = List("lvb_refs", block);
        var essb = refs.FirstOrDefault(r => r.EndsWith(".essb")) ?? "";
        var lp = new Dictionary<string, List<string>>(StringComparer.Ordinal);
        var ids = new List<string>();
        foreach (Match m in Regex.Matches(text, "(?m)^\\[territory\\.\"" + terr + "\"\\.phase\\.([a-z0-9_]+)\\]\\s*\\n(?:#[^\\n]*\\n)*layers = \\[(.*?)\\]", RegexOptions.Singleline))
        {
            var ph = m.Groups[1].Value; ids.Add(ph);
            foreach (Match l in Regex.Matches(m.Groups[2].Value, "\"([^\"]+)\""))
            {
                if (!lp.TryGetValue(l.Groups[1].Value, out var list)) lp[l.Groups[1].Value] = list = new List<string>();
                list.Add(ph);
            }
        }
        var lvbM = Regex.Match(block, "(?m)^lvb = \"([^\"]+)\"");
        // event objects: [npc."<base id>"] with kind = "eobj" and sgb = "<shared group>" (the EObj table's SgbPath, resolved by `collect pack`)
        var eobj = new List<(string Id, string Sgb)>();
        string? cur = null, kind = null, sgb = null;
        void Flush() { if (cur != null && kind == "eobj" && sgb != null) eobj.Add((cur, sgb)); cur = kind = sgb = null; }
        foreach (var line in text.Split('\n'))
        {
            var l = line.TrimEnd('\r');
            if (l.StartsWith('[')) { Flush(); var nm = Regex.Match(l, "^\\[npc\\.\"(\\d+)\"\\]$"); if (nm.Success) cur = nm.Groups[1].Value; }
            else if (cur != null)
            {
                var m = Regex.Match(l, "^(kind|sgb) = \"([^\"]*)\"$");
                if (m.Success) { if (m.Groups[1].Value == "kind") kind = m.Groups[2].Value; else sgb = m.Groups[2].Value; }
            }
        }
        Flush();
        return new PackView(lgb, lp, essb, ids, lvbM.Success ? lvbM.Groups[1].Value : "", eobj);
    }

    // ---- the .scd header of a music file (loop in bytes, encoding), same fields as crates/xivformats/src/scd.rs ----
    static Track ScdTrack(GameData data, uint bgm, string role, string path)
    {
        var f = data.GetFile(path) ?? throw new FileNotFoundException(path);
        var d = f.Data;
        int U16(int o) => BitConverter.ToUInt16(d, o);
        uint U32(int o) => BitConverter.ToUInt32(d, o);
        var hs = U16(0x0E);
        var n = U16(hs + 4);
        var table = (int)U32(hs + 0x0C);
        if (n < 1) throw new InvalidDataException(path + ": no audio entry");
        var e = (int)U32(table);
        var stream = U32(e); var ch = U32(e + 4); var freq = U32(e + 8); var codec = U32(e + 12); var ls = U32(e + 16); var le = U32(e + 20);
        var aux = U16(e + 28);
        var p = e + 0x20;
        for (var k = 0; k < aux; k++) p += (int)U32(p + 4);
        var enc = codec == 6 ? "0x" + U16(p).ToString("x4") : "codec" + codec;
        return new Track(bgm, role, path, d.Length, enc, ch, freq, ls, le, stream);
    }

    // ---- layout walk ----
    static Vector3 Sv(LVec v) => new(v.X, v.Y, v.Z);

    static Matrix4x4 M(LTransform t) =>
        Matrix4x4.CreateScale(Sv(t.Scale)) * Matrix4x4.CreateRotationX(t.Rotation.X) * Matrix4x4.CreateRotationY(t.Rotation.Y) * Matrix4x4.CreateRotationZ(t.Rotation.Z) * Matrix4x4.CreateTranslation(Sv(t.Translation));

    sealed class Walker
    {
        public GameData Data = null!; public Scene S = null!;
        public readonly Dictionary<string, SgbFile?> Sgb = new(StringComparer.Ordinal);
        public readonly HashSet<string> Missing = new(StringComparer.Ordinal);

        public void Walk(IEnumerable<LayerCommon.InstanceObject> objs, string layer, string[] phases, List<string> chain, Matrix4x4 parent, int depth)
        {
            foreach (var o in objs)
            {
                var local = M(o.Transform);
                var world = local * parent;
                switch (o.Object)
                {
                    case LayerCommon.SoundInstanceObject s:
                    {
                        var scd = N(s.AssetPath ?? "");
                        var hex = Convert.ToHexString(s.SEParam.Binaries ?? Array.Empty<byte>()).ToLowerInvariant();
                        S.Sounds.Add(new SoundObj(layer, phases, chain.ToArray(), o.InstanceId, o.Name ?? "", scd, world.Translation, Sv(o.Transform.Translation), Sv(o.Transform.Rotation), Sv(o.Transform.Scale),
                            (int)s.SEParam.SoundEffectType, s.SoundEffectParam, s.SEParam.AutoPlay, s.SEParam.IsNoFarClip, s.SEParam.PointSelection, hex));
                        if (scd.EndsWith(".scd")) S.Need(scd, "ambience");
                        break;
                    }
                    case LayerCommon.MapRangeInstanceObject m:
                        S.MapRanges.Add(new MapRangeBgm(layer, string.Join(">", chain), o.InstanceId, m.BGM, m.BGMEnabled != 0, m.BGMPlayZoneInOnly != 0, (int)m.ParentData.TriggerBoxShape, m.ParentData.Priority, world.Translation, Sv(o.Transform.Scale)));
                        break;
                    case LayerCommon.SharedGroupInstanceObject sg when !string.IsNullOrEmpty(sg.AssetPath) && depth < 8:
                    {
                        var p = N(sg.AssetPath);
                        if (!Sgb.TryGetValue(p, out var file)) Sgb[p] = file = Data.FileExists(p) ? Data.GetFile<SgbFile>(p) : null;
                        if (file == null) { Missing.Add(p); break; }
                        var c2 = new List<string>(chain) { p + "#" + o.InstanceId };
                        foreach (var g in file.LayerGroups) foreach (var l in g.Layers) Walk(l.InstanceObjects, layer, phases, c2, world, depth + 1);
                        break;
                    }
                }
            }
        }
    }

    // ---- ESSB (environment sound set of the territory): offsets proven by landing on the strings, meaning of the slots not proven ----
    static List<EssbEntry> ReadEssb(byte[] d, List<string> notes)
    {
        var res = new List<EssbEntry>();
        uint U32(int o) => BitConverter.ToUInt32(d, o);
        string Str(int o) { var e = Array.IndexOf(d, (byte)0, o); return Encoding.ASCII.GetString(d, o, e - o); }
        if (Encoding.ASCII.GetString(d, 0, 4) != "ESSB" || Encoding.ASCII.GetString(d, 12, 4) != "ENVS") { notes.Add("ESSB: unknown magic"); return res; }
        // header: "ENVS" chunk, entry size (u32 at 0x18 = 16), entry count (u32 at 0x1C), then the entries: 4 words
        // (offset A from the entry, offset B from entry + 4, count, weather id). Entry B points at its record(s); in a record a sound array
        // is the word pair (12, 5) followed by 5 string offsets, each relative to the position of the FIRST of the five (so all empty
        // slots land on the same NUL). The versions differ between territories (TEA: one array per weather; DSR: records of a longer
        // layout), so the arrays are found by their (12, 5) marker inside the entry's record span, not by a fixed record layout.
        var count = (int)U32(0x1C);
        var starts = Enumerable.Range(0, count).Select(j => 0x20 + 16 * j + 4 + (int)U32(0x20 + 16 * j + 4)).ToList();
        var stringArea = int.MaxValue;
        for (var j = 0; j < count; j++)
        {
            var e = 0x20 + 16 * j;
            uint a = U32(e), b = U32(e + 4), c = U32(e + 8), id = U32(e + 12);
            var from = starts[j];
            var to = starts.Where(x => x > from).DefaultIfEmpty(d.Length).Min();
            var arrays = new List<string[]>();
            float f0 = 0, f1 = 0, f2 = 0;
            for (var q = from; q + 8 + 20 <= d.Length && q < to; q += 4)
            {
                if (U32(q) != 12 || U32(q + 4) != 5) continue;
                var slots = new string[5];
                var ok = true;
                for (var k = 0; k < 5 && ok; k++)
                {
                    var at = q + 8 + (int)U32(q + 8 + 4 * k);
                    if (at < 0 || at >= d.Length || Array.IndexOf(d, (byte)0, at) < 0) { ok = false; break; }
                    slots[k] = Str(at).Replace('\\', '/').ToLowerInvariant();
                    if (slots[k] != "" && !slots[k].EndsWith(".scd")) ok = false;
                    stringArea = Math.Min(stringArea, at);
                }
                if (!ok) continue;
                arrays.Add(slots);
                // the 86400.0 float of the array tail, then 0 and 1.0
                for (var t = q + 28; t + 12 <= Math.Min(to, d.Length) && t < q + 28 + 24; t += 4)
                    if (BitConverter.ToSingle(d, t) == 86400f) { f0 = 86400f; f1 = BitConverter.ToSingle(d, t + 4); f2 = BitConverter.ToSingle(d, t + 8); break; }
                q += 27;
            }
            res.Add(new EssbEntry(id, arrays.ToArray(), a, b, c, f0, f1, f2));
        }
        return res;
    }

    // ---- the whole scene ----
    public static Scene Collect_(GameData data, string packRoot, string fight)
    {
        var s = new Scene();
        var manifest = File.ReadAllText(Path.Combine(packRoot, fight, "pack.toml"));
        s.Territory = uint.Parse(Regex.Match(manifest, @"(?m)^territory\s*=\s*(\d+)").Groups[1].Value);
        var view = ReadPack(packRoot, fight, s.Territory);

        // music: the tables
        var terr = data.GetExcelSheet<TerritoryType>()!.GetRow(s.Territory);
        s.Bg = terr.Bg.ToString();
        s.TerritoryBgmRaw = terr.BGM.RowId;
        var sit = data.GetExcelSheet<BGMSituation>()!.GetRowOrDefault(s.TerritoryBgmRaw);
        if (sit is { } sr) { s.Situation0 = sr.DaytimeID.RowId; s.Situation1 = sr.NightID.RowId; s.Situation2 = sr.BattleID.RowId; }
        var cfc = data.GetExcelSheet<ContentFinderCondition>()!.First(r => r.TerritoryType.RowId == s.Territory);
        s.Cfc = cfc.RowId; s.Content = cfc.Content.RowId;
        if (cfc.ContentLinkType != 1) throw new InvalidDataException($"ContentFinderCondition {cfc.RowId}: link type {cfc.ContentLinkType} is not InstanceContent");
        var ic = data.GetExcelSheet<InstanceContent>()!.GetRow(s.Content);
        s.InstanceBgm = ic.BGM.RowId; s.WinBgm = ic.WinBGM.RowId;
        var bgm = data.GetExcelSheet<BGM>()!;
        Track MakeTrack(uint id, string role)
        {
            var row = bgm.GetRow(id);
            return ScdTrack(data, id, role, N(row.File.ToString()));
        }
        s.Tracks.Add(MakeTrack(s.InstanceBgm, "instance"));
        if (s.WinBgm != 0) s.Tracks.Add(MakeTrack(s.WinBgm, "win"));

        // layout: LGB layers, shared groups
        var w = new Walker { Data = data, S = s };
        foreach (var lgbPath in view.Lgb)
        {
            var lgb = data.GetFile<LgbFile>(lgbPath) ?? throw new FileNotFoundException(lgbPath);
            var name = Path.GetFileName(lgbPath);
            foreach (var layer in lgb.Layers)
            {
                var key = $"{name}:{layer.Name}";
                var phases = view.LayerPhases.TryGetValue(key, out var ph) ? ph.ToArray() : Array.Empty<string>();
                w.Walk(layer.InstanceObjects, key, phases, new List<string>(), Matrix4x4.Identity, 0);
            }
        }
        // event objects of the pack: their shared group is a root of its own (layer name "eobj:<base id>", no phase)
        foreach (var (id, sgbPath) in view.Eobj)
        {
            var p = N(sgbPath);
            if (!w.Sgb.TryGetValue(p, out var file)) w.Sgb[p] = file = data.FileExists(p) ? data.GetFile<SgbFile>(p) : null;
            if (file == null) { w.Missing.Add(p); continue; }
            foreach (var g in file.LayerGroups) foreach (var l in g.Layers)
                w.Walk(l.InstanceObjects, "eobj:" + id, Array.Empty<string>(), new List<string> { p + "#eobj" }, Matrix4x4.Identity, 1);
        }
        foreach (var m in w.Missing) s.Notes.Add($"shared group {m}: not readable");

        // MapRange BGM that is on and non-zero: a track of the layout
        foreach (var mr in s.MapRanges.Where(x => x.Enabled && x.Bgm != 0).Select(x => x.Bgm).Distinct().OrderBy(x => x))
            if (s.Tracks.All(t => t.Bgm != mr)) s.Tracks.Add(MakeTrack(mr, "maprange"));

        // ESSB
        if (view.Essb != "")
        {
            s.Essb = N(view.Essb);
            var f = data.GetFile(s.Essb);
            if (f == null) s.Notes.Add($"ESSB {s.Essb}: not in the game");
            else
            {
                s.EssbEntries = ReadEssb(f.Data, s.Notes);
                foreach (var e in s.EssbEntries) foreach (var sl in e.Slots.SelectMany(x => x).Where(x => x.EndsWith(".scd", StringComparison.OrdinalIgnoreCase))) s.Need(N(sl), "essb");
                var lvbPath = view.Lvb;
                if (lvbPath != "" && data.GetFile(lvbPath) is { } lvb)
                {
                    var u16 = new HashSet<ushort>();
                    for (var i = 0; i + 2 <= lvb.Data.Length; i += 2) u16.Add(BitConverter.ToUInt16(lvb.Data, i));
                    var hit = s.EssbEntries.Count(e => u16.Contains((ushort)e.Weather));
                    s.Notes.Add($"ESSB weather ids found as u16 in the LVB {lvbPath}: {hit} of {s.EssbEntries.Count}");
                }
            }
        }

        // cutscene of the instance
        if (ic.Cutscene.RowId != 0 && data.GetExcelSheet<Cutscene>()!.TryGetRow(ic.Cutscene.RowId, out var cs))
        {
            var p = N(cs.Path.ToString());
            var cutb = $"cut/{p}.cutb";
            var f = data.GetFile(cutb);
            if (f == null) s.Notes.Add($"cutscene file {cutb}: not in the game");
            else
            {
                var scds = Regex.Matches(System.Text.Encoding.Latin1.GetString(f.Data), @"[A-Za-z0-9_/.\-]+\.scd").Select(m => N(m.Value)).Distinct().OrderBy(x => x, StringComparer.Ordinal).ToArray();
                s.Cut = new CutInfo(ic.Cutscene.RowId, p, cutb, scds);
                foreach (var sc in scds) if (data.FileExists(sc)) s.Need(sc, "cutscene"); else s.Notes.Add($"cutscene cites {sc}: not in the game");
            }
        }
        foreach (var t in s.Tracks) s.Need(t.Path, "music");
        return s;
    }

    // ---- phase assignment of the music ----
    // The game files give the music of the instance (InstanceContent.BGM). Changes per phase come from the instance director, which
    // is not in a table or file of the client: only secondary sources (docs/tech/dsr-asumech.md, from the DSR replay) name them.
    static readonly Dictionary<string, Dictionary<string, (uint Bgm, string Source)>> Secondary = new()
    {
        ["dsr"] = new()
        {
            ["p2"] = (921, "docs/tech/dsr-asumech.md table P2 to P7 (AsuMech scenario of the phase)"),
            ["p3"] = (922, "docs/tech/dsr-asumech.md table P2 to P7 (AsuMech scenario of the phase)"),
            ["p4"] = (923, "docs/tech/dsr-asumech.md table P2 to P7 (AsuMech scenario of the phase)"),
            ["p5"] = (925, "docs/tech/dsr-asumech.md table P2 to P7 (AsuMech scenario of the phase)"),
            ["p6"] = (926, "docs/tech/dsr-asumech.md table P2 to P7 (AsuMech scenario of the phase)"),
            ["p7"] = (907, "docs/tech/dsr-asumech.md table P2 to P7 (AsuMech scenario of the phase)"),
        },
    };

    // Changes read in the packets of recorded runs (`replay`): the instance director's DirectorUpdate (ActorControl category 0x6D, command
    // 0x80000001) whose first parameter is a row of the BGM table. 20 distinct TEA replay files (docs/tech/audio.md section 7.1 bis): the ids and their
    // offsets from the combat pack's own timeline entries were the same in every pull (offset = median, observed range in the doc). The pack
    // folder is read only: `At` is a `call` of the phase's timeline.toml. BGM 713 is the null track (row `BGM_EX3_Null.scd`): silence.
    const string ReplaySrc = "DirectorUpdate (ActorControl 0x6D, command 0x80000001, p1 = BGM row) of recorded runs (20 distinct TEA replay files): ";
    static readonly Dictionary<string, MusicEvt[]> Replay = new()
    {
        ["tea"] = new[]
        {
            new MusicEvt("p2", "j_kick", 0.0, 723, false, "replay", ReplaySrc + "18 of 18 pulls, at the J Kick hit, offset 0.000 s (same millisecond)"),
            new MusicEvt("p3", "stasis_cast", 7.98, 724, false, "replay", ReplaySrc + "13 of 13 pulls, Temporal Stasis cast + 7.94 to 8.05 s (median 7.98), 1.1 s before the time stop; Temporal Stasis has its own track"),
            new MusicEvt("p3", "stasis_cast", 18.08, 725, false, "replay", ReplaySrc + "13 of 13 pulls, Temporal Stasis cast + 18.04 to 18.10 s (median 18.08), when time resumes"),
            new MusicEvt("p4", "fw_cast", -64.97, 713, true, "replay", ReplaySrc + "7 of 7 pulls, Final Word cast - 65.02 to - 64.90 s (median - 64.97; null track: silence for 3 s), before the sim's P4 starts"),
            new MusicEvt("p4", "fw_cast", -61.95, 726, false, "replay", ReplaySrc + "7 of 7 pulls, Final Word cast - 62.02 to - 61.89 s (median - 61.95), before the sim's P4 starts"),
        },
    };

    public static void AssignPhases(GameData data, string packRoot, string fight, Scene s)
    {
        var view = ReadPack(packRoot, fight, s.Territory);
        var sec = Secondary.GetValueOrDefault(fight);
        var rep = Replay.GetValueOrDefault(fight) ?? Array.Empty<MusicEvt>();
        var bgm = data.GetExcelSheet<BGM>()!;
        for (var i = 0; i < view.PhaseIds.Count; i++)
        {
            var ph = view.PhaseIds[i];
            if (i == 0) s.PhaseBgms.Add(new PhaseBgm(ph, s.InstanceBgm, "table", "InstanceContent.BGM: the music of the instance when it starts"));
            else if (sec != null && sec.TryGetValue(ph, out var x)) s.PhaseBgms.Add(new PhaseBgm(ph, x.Bgm, "secondary", x.Source));
            else if (rep.Any(e => e.Phase == ph)) { /* the phase's music is set by its replay events */ }
            else s.PhaseBgms.Add(new PhaseBgm(ph, 0, "none", "no table or file of the game carries a music change; no secondary source in the docs"));
        }
        s.Events.AddRange(rep.Where(e => view.PhaseIds.Contains(e.Phase)));
        foreach (var bg in s.PhaseBgms.Where(p => p.Bgm != 0 && p.Proof == "secondary").Select(p => p.Bgm).Concat(s.Events.Where(e => !e.Silence).Select(e => e.Bgm)).Distinct())
            if (s.Tracks.All(t => t.Bgm != bg))
            {
                var row = bgm.GetRow(bg);
                s.Tracks.Add(ScdTrack(data, bg, "phase", N(row.File.ToString())));
                s.Need(N(row.File.ToString()), "music");
            }
        foreach (var e in s.Events.Where(e => e.Silence))
            if (!N(bgm.GetRow(e.Bgm).File.ToString()).Contains("_null", StringComparison.Ordinal))
                throw new InvalidOperationException($"music event BGM {e.Bgm} is marked silence but its file is {bgm.GetRow(e.Bgm).File}");
    }

    // ---- TOML ----
    static string Q(string s) => "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";
    static string Arr(IEnumerable<string> a) => "[" + string.Join(", ", a.Select(Q)) + "]";

    public static string Write(Scene s, IReadOnlyDictionary<string, long> sizes)
    {
        var sb = new StringBuilder();
        sb.Append("\n# ---- zone music (docs/tech/audio.md section 7) ----\n");
        sb.Append("# Chain read from the tables: TerritoryType.BGM (raw) -> BGMSituation row (day / night / battle BGM ids) ; ContentFinderCondition (territory) -> InstanceContent (Content, link type 1)\n");
        sb.Append("# -> BGM / WinBGM -> table BGM (File). `loop_*_byte`: the loop fields of the .scd entry (Vorbis: byte offsets in the stream, proven on the 5 music files of docs/tech/audio-re/scd-0x2003.md).\n");
        sb.Append("# `proof`: table = read from a game table ; secondary = a note of ours from a replay-based source, NOT proven by the game files ; none = unknown.\n");
        sb.Append("[music]\n");
        sb.Append($"territory = {s.Territory}\nterritory_bgm_raw = {s.TerritoryBgmRaw}\nterritory_situation_bgm = [{s.Situation0}, {s.Situation1}, {s.Situation2}]\n");
        sb.Append($"content_finder_condition = {s.Cfc}\ninstance_content = {s.Content}\ninstance_bgm = {s.InstanceBgm}\nwin_bgm = {s.WinBgm}\n");
        foreach (var t in s.Tracks.OrderBy(t => t.Bgm))
        {
            sb.Append($"\n[[music.track]]\nbgm = {t.Bgm}\nrole = {Q(t.Role)}\npath = {Q(t.Path)}\nsize = {sizes.GetValueOrDefault(t.Path, t.Size)}\nencoding = {Q(t.Encoding)}\n");
            sb.Append($"channels = {t.Channels}\nfrequency = {t.Freq}\nstream_bytes = {t.StreamBytes}\nloop_start_byte = {t.LoopStart}\nloop_end_byte = {t.LoopEnd}\n");
        }
        foreach (var p in s.PhaseBgms)
            sb.Append($"\n[[music.phase]]\nphase = {Q(p.Phase)}\nbgm = {p.Bgm}\nproof = {Q(p.Proof)}\nsource = {Q(p.Source)}\n");
        if (s.Events.Count > 0)
            sb.Append("\n# `[[music.event]]`: a change of music inside a phase, `after` seconds from the entry `at` (a `call` of the phase's timeline.toml in the combat pack; negative = before it,\n# possibly before the phase starts: the state at a moment is the last assignment before it). `silence`: the game's null track. `proof`: replay = read in recorded runs.\n");
        foreach (var e in s.Events)
            sb.Append($"\n[[music.event]]\nphase = {Q(e.Phase)}\nat = {Q(e.At)}\nafter = {e.After.ToString("R", CultureInfo.InvariantCulture)}\nbgm = {e.Bgm}\nsilence = {(e.Silence ? "true" : "false")}\nproof = {Q(e.Proof)}\nsource = {Q(e.Source)}\n");
        foreach (var m in s.MapRanges.OrderBy(m => m.Layer, StringComparer.Ordinal).ThenBy(m => m.InstanceId))
            sb.Append($"\n[[music.maprange]]\nlayer = {Q(m.Layer)}\nchain = {Q(m.Chain)}\ninstance_id = {m.InstanceId}\nbgm = {m.Bgm}\nbgm_enabled = {(m.Enabled ? "true" : "false")}\nbgm_zone_in_only = {(m.ZoneInOnly ? "true" : "false")}\nshape = {m.Shape}\npriority = {m.Priority}\nposition = {V(m.Pos)}\nscale = {V(m.Scale)}\n");

        sb.Append("\n# ---- scenery ambience ----\n");
        sb.Append("# [[ambience.object]]: a Sound instance (layout asset type 7) of an LGB layer, or inside a shared group the layer places (`chain` = path#instance id of each group, outermost first).\n");
        sb.Append("# `position` = world position (local transform composed with the chain, same convention as crates/xivformats/src/layer.rs); `local_*` = the instance's own transform; `effect_type` = SEParam.SoundEffectType\n");
        sb.Append("# (3 point, 4 point + direction, 5 line, 6 poly line, 7 surface, 8 to 12 obstruction, 13 line controller, 14 polygon; Lumina names); `param_hex` = SEParam.Binaries RAW (range / volume meaning NOT proven).\n");
        sb.Append("# `phases` = phases of the pack whose layer list holds the layer (empty = always present).\n");
        sb.Append("[ambience]\n");
        sb.Append($"objects = {s.Sounds.Count}\n");
        foreach (var o in s.Sounds)
        {
            sb.Append($"\n[[ambience.object]]\nlayer = {Q(o.Layer)}\nphases = {Arr(o.Phases)}\nchain = {Arr(o.Chain)}\ninstance_id = {o.InstanceId}\nname = {Q(o.Name)}\nscd = {Q(o.Scd)}\n");
            sb.Append($"position = {V(o.World)}\nlocal_position = {V(o.LocalPos)}\nlocal_rotation = {V(o.LocalRot)}\nlocal_scale = {V(o.LocalScale)}\n");
            sb.Append($"effect_type = {o.EffectType}\nauto_play = {o.AutoPlay}\nno_far_clip = {o.NoFarClip}\npoint_selection_raw = {o.PointSelection}\nparam_hex = {Q(o.ParamHex)}\n");
        }
        if (s.EssbEntries.Count > 0)
        {
            sb.Append("\n# ESSB of the territory (named by the LVB): one entry per weather id, 5 sound slots (strings; empty = unused). The slot meaning and the 3 floats (86400.0 = seconds of a day?, 0, 1) are NOT proven;\n");
            sb.Append("# `pair_raw` = the 2 raw words of the entry's record header. Written as read.\n");
            sb.Append($"[ambience.essb]\nfile = {Q(s.Essb)}\n");
            foreach (var e in s.EssbEntries)
                sb.Append($"\n[[ambience.essb.weather]]\nid = {e.Weather}\nslots = [{string.Join(", ", e.Slots.Select(Arr))}]\nrecord_offsets_raw = [{e.PairA}, {e.PairB}, {e.Count}]\ntail_f32_raw = [{F(e.Day)}, {F(e.Zero)}, {F(e.One)}]\n");
        }

        sb.Append("\n# ---- cutscene and voice ----\n");
        sb.Append("# [voice] says what the game files prove about voices. `cutscene`: InstanceContent.Cutscene -> Cutscene.Path -> cut/<path>.cutb, which cites the .scd listed (strings of the file).\n");
        sb.Append("# Whether those tracks hold speech is NOT proven (their names are SE_NC_*, sound-effect tracks of the cutscene).\n");
        sb.Append("[voice]\nnpc_yell = \"none\"\ncontent_talk = \"none\"\ntmb = \"none\"\n");
        if (s.Cut is { } c)
        {
            sb.Append($"\n[cutscene]\nrow = {c.Row}\npath = {Q(c.Path)}\nfile = {Q(c.Cutb)}\nscd = {Arr(c.Scds)}\n");
        }
        return sb.ToString();
    }
}
