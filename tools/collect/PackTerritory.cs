using System.Text;
using System.Text.RegularExpressions;
using Lumina.Data.Files;
using Lumina.Data.Parsing.Layer;
using Sheets = Lumina.Excel.Sheets;

/// <summary>What a set of layout instances references (collected by walking LGB layers / SGB layer groups).</summary>
sealed class Collected
{
    public readonly SortedSet<string> Bg = new(StringComparer.Ordinal), Sg = new(StringComparer.Ordinal);
    public readonly SortedSet<string> Amb = new(StringComparer.Ordinal), EnvMap = new(StringComparer.Ordinal), Env = new(StringComparer.Ordinal);
    public readonly SortedSet<string> Refs = new(StringComparer.Ordinal);            // raw path strings of SGB files (timelines, paps ...)
    public readonly SortedSet<string> PlaneLightTex = new(StringComparer.Ordinal);   // mask textures of the plane lights (type 4; planelighting PS 181 `g_SamplerLight`)
    public readonly List<(string path, double scale)> VfxScale = new();
    public readonly SortedDictionary<string, int> Kinds = new(StringComparer.Ordinal);   // instance type -> count (incl. nested)

    public void Count(string kind, int n = 1) => Kinds[kind] = Kinds.GetValueOrDefault(kind) + n;

    public void Merge(Collected o)
    {
        Bg.UnionWith(o.Bg); Sg.UnionWith(o.Sg); Amb.UnionWith(o.Amb); EnvMap.UnionWith(o.EnvMap); Env.UnionWith(o.Env); Refs.UnionWith(o.Refs); PlaneLightTex.UnionWith(o.PlaneLightTex);
        foreach (var v in o.VfxScale) if (!VfxScale.Contains(v)) VfxScale.Add(v);
        foreach (var (k, n) in o.Kinds) Count(k, n);
    }
}

sealed partial class PackJob
{
    sealed class LayerRec
    {
        public string Lgb = "", Name = "", Phase = "";
        public uint Id;
        public Collected C = new();
    }

    readonly List<LayerRec> layers = new();
    readonly SortedDictionary<string, Collected> sgbCache = new(StringComparer.Ordinal);
    readonly SortedSet<string> sgbMissing = new(StringComparer.Ordinal);
    string terrBg = "", terrTera = "", terrAttenuation = "", terrWaterFresnel = "";

    public const string SkyDir = "bgcommon/nature/sky/texture/";
    string terrWeatherSchedule = "", terrWeatherTransition = "", terrWeatherIds = "";
    readonly SortedDictionary<long, string> terrSky = new();   // weather id -> sky texture path

    /// <summary>The weather schedule of the territory is hand-added to index.toml (`[territory."N".weather]`, not derived from the game),
    /// so it is read back from the existing index and re-emitted unchanged. For every weather
    /// id of the schedule, the volume texture `bgcommon/nature/sky/texture/sky_%03d.tex` is copied raw and listed under
    /// `[territory."N".weather.sky]`. The weather -> sky_NNN link is INFERRED from the file name (docs/tech/decor-re/skybox.md section 1);
    /// no game table gives it.</summary>
    void CollectWeather(uint id, string from)
    {
        var indexPath = Path.Combine(packDir, "game", "index.toml");   // the pack's own index, even with --index-out
        if (!File.Exists(indexPath)) return;
        // MiniToml cannot read the multi-line arrays of index.toml: cut the weather table out (up to the next header) and parse that
        var text = File.ReadAllText(indexPath, Encoding.UTF8).Replace("\r\n", "\n");
        KeepHandAdded(text, id);
        var head = $"[territory.\"{id}\".weather]";
        var at = text.IndexOf(head, StringComparison.Ordinal);
        if (at < 0) return;
        var rest = text[(at + head.Length)..];
        var nx = Regex.Match(rest, @"^\[", RegexOptions.Multiline);
        var w = MiniToml.Parse(nx.Success ? rest[..nx.Index] : rest, indexPath);
        // `ids = [...]`: the weathers the pack's scripts play (`weather(id, transition_s)`), when the index holds no pull-time schedule
        var wids = w.Array("ids")?.Select(Convert.ToInt64).ToList() ?? new List<long>();
        var sched = w.Array("schedule") ?? new List<object>();
        if (sched.Count == 0 && wids.Count == 0) return;
        terrWeatherIds = wids.Count > 0 ? "[" + string.Join(", ", wids) + "]" : "";
        foreach (var wid in wids)
        {
            var p = $"{SkyDir}sky_{wid:D3}.tex";
            if (Need(p, from + " weather")) terrSky[wid] = p;
        }
        // ids of the ENVB entries (genv_d2az.envb: 2, 71, 72, 105, 108, 132) that the schedule does not use yet, and the engine default
        // (sky_001, docs/tech/decor-re/skybox.md section 7), plus star / moon / sky ambient files: tools/collect/extra/<pack>.toml [territory]
        var tt = extra.Table("territory");
        foreach (var e in tt?.Array("sky_ids") ?? new List<object>())
        {
            var wid = Convert.ToInt64(e);
            var p = $"{SkyDir}sky_{wid:D3}.tex";
            if (Need(p, from + " sky_ids")) terrSky[wid] = p;
        }
        foreach (var e in tt?.Array("sky_files") ?? new List<object>())
            if (Need(e.ToString()!, from + " sky_files")) terrSkyFiles.Add(N(e.ToString()!));
        if (sched.Count > 0) terrWeatherSchedule = "[" + string.Join(", ", sched.OfType<List<object>>().Select(e =>
            "[" + TomlWriter.F(Convert.ToDouble(e[0])) + ", " + Convert.ToInt64(e[1]) + "]")) + "]";
        if (w.TryGetValue("transition_s", out var tr)) terrWeatherTransition = TomlWriter.F(Convert.ToDouble(tr));
        foreach (var e in sched.OfType<List<object>>())
        {
            var wid = Convert.ToInt64(e[1]);
            var p = $"{SkyDir}sky_{wid:D3}.tex";
            if (Need(p, from + " weather")) terrSky[wid] = p;
        }
    }

    // Hand-added parts of the existing index that a regeneration must not drop (read back, re-emitted verbatim by BuildIndex):
    // the `managed_sg` line of the territory table with its comment lines, and the comment lines above `[territory."N".weather]`.
    string terrManagedSg = "", terrWeatherComment = "";
    string terrLvb = "";
    readonly List<string> terrLvbRefs = new(), terrSkyFiles = new();

    static string CommentsAbove(List<string> lines, int at)
    {
        var from = at;
        while (from > 0 && lines[from - 1].StartsWith('#')) from--;
        return string.Join("\n", lines.Skip(from).Take(at - from));
    }

    void KeepHandAdded(string text, uint id)
    {
        var lines = text.Split('\n').ToList();
        var th = lines.IndexOf($"[territory.\"{id}\"]");
        if (th >= 0)
        {
            for (var i = th + 1; i < lines.Count && !lines[i].StartsWith('['); i++)
                if (lines[i].StartsWith("managed_sg ="))
                {
                    var c = CommentsAbove(lines, i);
                    terrManagedSg = (c == "" ? "" : c + "\n") + lines[i];
                    break;
                }
        }
        var wh = lines.IndexOf($"[territory.\"{id}\".weather]");
        if (wh >= 0) terrWeatherComment = CommentsAbove(lines, wh);
    }

    /// <summary>The scene file of the territory (`bg/&lt;bg&gt;/level/&lt;name&gt;.lvb`, format string `bg/%s.lvb` in the exe) and the
    /// files whose paths it holds (ENVB, ESSB, SVB, LCB; the server navimesh paths are not client files). The LGB list it also holds
    /// is already collected by `Territory.LgbPaths`.</summary>
    void CollectLvb(string from)
    {
        var lvb = $"bg/{terrBg}/level/{terrBg[(terrBg.LastIndexOf('/') + 1)..]}.lvb";
        if (!Need(lvb, from)) return;
        terrLvb = lvb;
        var raw = Encoding.Latin1.GetString(data.GetFile(lvb)!.Data);
        foreach (Match m in Regex.Matches(raw, @"(?:bgcommon|bg)/[\x21-\x7e]+?\.(?:envb|essb|svb|lcb)"))
        {
            var p = N(m.Value);
            if (Need(p, from + " (lvb)") && !terrLvbRefs.Contains(p)) terrLvbRefs.Add(p);
        }
        foreach (var p in terrLvbRefs.Where(p => p.EndsWith(".envb")).ToList()) CollectClouds(p, from);
    }

    public const string CloudDir = "bgcommon/nature/cloud/texture/";

    /// <summary>The cloud textures of every ENVB entry: kind 2 key = `t, alt, main, f3, f4, o_c1, o_c2, colours` (docs/tech/decor-re/clouds.md),
    /// `alt` / `main` = N of `bgcommon/nature/cloud/texture/cloud_NNN.tex` and `cloudside_NNN.tex` (0 = none). Both files of each non-zero
    /// number are copied when the game has them (the XIViewer lead names both; which one the shader samples is not proven).</summary>
    void CollectClouds(string envb, string from)
    {
        var d = Bytes(envb);
        uint U(int o) => BitConverter.ToUInt32(d, o);
        const int data0 = 0x14;
        if (d.Length < data0 + 12) return;
        var n = (int)U(data0 + 8);
        var tab = data0 + (int)U(data0 + 4);
        var numbers = new SortedSet<uint>();
        for (var i = 0; i < n; i++)
        {
            var row = tab + i * 16;
            int dir = (int)U(row), count = (int)U(row + 4);
            for (var k = 0; k < count; k++)
            {
                var ent = row + dir + k * 12;
                if (U(ent + 8) != 2) continue;
                var block = ent + (int)U(ent);
                var key = block + (int)U(block);
                numbers.Add(U(key + 4));
                numbers.Add(U(key + 8));
            }
        }
        foreach (var num in numbers.Where(x => x != 0))
            foreach (var prefix in new[] { "cloud_", "cloudside_" })
                Maybe($"{CloudDir}{prefix}{num:D3}.tex", from + " (envb clouds)");
    }

    /// <summary>The engine's light attenuation LUT (`g_SamplerAttenuation`, L8 256 x 1), read by the point / spot light passes
    /// (ref/model_port/14_level_lights_to_engine.md section 4). Collected when a territory has LayLight instances.</summary>
    const string AttenuationLut ="common/graphics/texture/-attenuation.tex";

    /// <summary>The global textures of the water shader (`water.shpk` PS 8: `g_SamplerFresnel` A8 64 x 64, `g_SamplerCaustics` 3D
    /// L8 256 x 256 x 32, `g_SamplerDistortion` BC1 256 x 256, `g_SamplerNoise` 128 x 128). The exe's string table lists them as
    /// fixed engine paths, each next to its sampler name (docs/tech/decor-re/water.md S2.6). Collected when a material of the
    /// territory uses `water.shpk`; the index names the Fresnel one (the only one the engine reads for now).</summary>
    static readonly string[] WaterTextures =
    {
        "common/graphics/texture/-fresnel.tex", "common/graphics/texture/-caustics.tex",
        "common/graphics/texture/-distortion.tex", "common/graphics/texture/-noise.tex",
    };
    const string WaterFresnel = "common/graphics/texture/-fresnel.tex";
    long terrId;
    readonly List<string> terrLgb = new(), terrPlates = new();
    readonly SortedDictionary<string, List<string>> phaseLayers = new(StringComparer.Ordinal);   // phase id -> "lgb:layer" ids

    static readonly Regex RawRef = new(@"(?:bg|bgcommon|vfx|chara)/[\x21-\x7e]+?\.(?:avfx|mdl|tmb|pap|sklb|eid|mtrl|atex|tex)", RegexOptions.Compiled);

    /// <summary>Walks layout instances (LGB layers, SGB layer groups). BG -> model, SharedGroup -> sgb (expanded, depth 8 as XivExport
    /// Program.cs AddInstances), VFX -> avfx (+ the instance scale, XivExport Vfx/VfxEobj.cs), EnvLocation -> .amb / env map.</summary>
    void Walk(IEnumerable<LayerCommon.InstanceObject> objs, Collected acc, int depth)
    {
        foreach (var o in objs)
        {
            acc.Count(o.AssetType.ToString());
            switch (o.Object)
            {
                case LayerCommon.BGInstanceObject bg when !string.IsNullOrEmpty(bg.AssetPath):
                    acc.Bg.Add(N(bg.AssetPath)); break;
                case LayerCommon.SharedGroupInstanceObject sg when !string.IsNullOrEmpty(sg.AssetPath):
                    var p = N(sg.AssetPath);
                    acc.Sg.Add(p);
                    if (depth < 8) acc.Merge(SgbContent(p, depth + 1));
                    break;
                case LayerCommon.VFXInstanceObject v when !string.IsNullOrEmpty(v.AssetPath):
                    acc.VfxScale.Add((N(v.AssetPath), o.Transform.Scale.X)); break;
                case LayerCommon.EnvLocationInstanceObject e:
                    if (!string.IsNullOrEmpty(e.SHAmbientLightAssetPath)) acc.Amb.Add(N(e.SHAmbientLightAssetPath));
                    if (!string.IsNullOrEmpty(e.EnvMapAssetPath)) acc.EnvMap.Add(N(e.EnvMapAssetPath));
                    break;
                case LayerCommon.EnvSetInstanceObject es when !string.IsNullOrEmpty(es.AssetPath):
                    acc.Env.Add(N(es.AssetPath)); break;
                case LayerCommon.LightInstanceObject li when (int)li.LightType == 4 && !string.IsNullOrEmpty(li.TexturePath):
                    acc.PlaneLightTex.Add(N(li.TexturePath)); break;
            }
        }
    }

    /// <summary>Content of one SGB (cached): instances of every layer of every layer group, plus the raw path strings found in the
    /// file (the same scan as XivExport Vfx/BgVfxDump.cs), which is how timelines and animations of animated groups are found.</summary>
    Collected SgbContent(string path, int depth)
    {
        if (sgbCache.TryGetValue(path, out var c)) return c;
        c = new Collected();
        sgbCache[path] = c;   // set first: a cycle then sees the (still empty) entry
        var file = data.FileExists(path) ? data.GetFile<SgbFile>(path) : null;
        if (file == null) { sgbMissing.Add(path); return c; }
        foreach (var g in file.LayerGroups) foreach (var l in g.Layers) Walk(l.InstanceObjects, c, depth);
        foreach (Match m in RawRef.Matches(Encoding.Latin1.GetString(file.Data))) c.Refs.Add(N(m.Value));
        return c;
    }

    /// <summary>Registers every game file a Collected set needs (models with materials and textures, effects, shared groups, ambient).</summary>
    void Register(Collected c, string from)
    {
        foreach (var m in c.Bg) AddModel(m, from);
        foreach (var s in c.Sg) Need(s, from);
        foreach (var (v, _) in c.VfxScale) Avfx(v, "bg", from);
        foreach (var a in c.Amb) Need(a, from);
        foreach (var a in c.EnvMap) Maybe(a, from);
        foreach (var a in c.Env) Maybe(a, from);
        foreach (var a in c.PlaneLightTex) Maybe(a, from);
        RegisterRefs(c, from);
    }

    readonly HashSet<string> refsDone = new(StringComparer.Ordinal);

    /// <summary>Raw path strings of SGB files: only those the game has, by type.</summary>
    void RegisterRefs(Collected c, string from)
    {
        foreach (var r in c.Refs)
        {
            if (!refsDone.Add(r)) continue;
            if (!data.FileExists(r)) continue;
            if (r.EndsWith(".avfx")) Avfx(r, "bg", from);
            else if (r.EndsWith(".mdl")) AddModel(r, from);
            else if (r.EndsWith(".mtrl")) AddMaterial(r, from);
            else Need(r, from);
        }
    }

    /// <summary>territory -> bg directory -> terrain plates, LGB files, layers (instances expanded), ambient. Phase layers: layer names
    /// "&lt;prefix&gt;&lt;N&gt;" and "&lt;prefix&gt;&lt;N&gt;_*" belong to the Nth phase of pack.toml (prefix from tools/collect/extra/&lt;pack&gt;.toml
    /// [territory] phase_layer_prefix; for TEA XivExport README: layers boss1..boss4 = P1..P4 arenas).</summary>
    void CollectTerritory(uint id)
    {
        terrId = id;
        var row = data.GetExcelSheet<Sheets.TerritoryType>()!.GetRowOrDefault(id);
        if (row is not { } t || t.Bg.ToString() == "") { problems.Add($"territory {id}: no TerritoryType row or no Bg path"); return; }
        terrBg = Territory.NormBg(t.Bg.ToString());
        bgDir = terrBg;
        var from = $"territory {id}";

        // terrain plates (XivExport Program.cs ExportBg)
        var tera = $"bg/{terrBg}/bgplate/terrain.tera";
        if (data.FileExists(tera))
        {
            terrTera = tera; Need(tera, from);
            var tf = data.GetFile<TeraFile>(tera)!;
            for (var i = 0; i < tf.PlateCount; i++)
            {
                var plate = $"bg/{terrBg}/bgplate/{i:D4}.mdl";
                if (Need(plate, from)) { AddModel(plate, from); terrPlates.Add(plate); }
            }
        }
        else notes.Add($"territory {id}: no terrain.tera under bg/{terrBg}/bgplate");

        var prefix = extra.Table("territory")?.Str("phase_layer_prefix") ?? "";
        var phaseIds = (packToml.TryGetValue("phase", out var ph) && ph is List<object> pl)
            ? pl.OfType<TomlTable>().Select(x => x.Str("id") ?? "").ToList() : new List<string>();

        foreach (var lgbPath in Territory.LgbPaths(data, terrBg))
        {
            terrLgb.Add(lgbPath);
            Need(lgbPath, from);
            var lgb = data.GetFile<LgbFile>(lgbPath)!;
            var lgbName = Path.GetFileName(lgbPath);
            foreach (var layer in lgb.Layers)
            {
                var rec = new LayerRec { Lgb = lgbPath, Name = layer.Name, Id = layer.LayerId };
                Walk(layer.InstanceObjects, rec.C, 0);
                if (prefix != "")
                {
                    var m = Regex.Match(layer.Name, "^" + Regex.Escape(prefix) + @"(\d+)(?:_.*)?$");
                    if (m.Success && int.Parse(m.Groups[1].Value) is var n && n >= 1 && n <= phaseIds.Count) rec.Phase = phaseIds[n - 1];
                }
                layers.Add(rec);
                var key = $"{lgbName}:{layer.Name}";
                if (rec.Phase != "")
                {
                    if (!phaseLayers.TryGetValue(rec.Phase, out var l)) phaseLayers[rec.Phase] = l = new List<string>();
                    l.Add(key);
                }
                Register(rec.C, $"{lgbPath} layer {layer.Name}");
            }
        }
        if (layers.Any(l => l.C.Kinds.ContainsKey("LayLight")) && Need(AttenuationLut, from)) terrAttenuation = AttenuationLut;
        if (materials.Values.Any(m => m.shpk == "shader/sm5/shpk/water.shpk"))
        {
            foreach (var w in WaterTextures) if (!Need(w, from)) problems.Add($"territory {id}: water texture {w} not in the game");
            if (files.ContainsKey(WaterFresnel)) terrWaterFresnel = WaterFresnel;
        }
        CollectLvb(from);
        CollectWeather(id, from);
        if (terrLgb.Count == 0) problems.Add($"territory {id}: no LGB under bg/{terrBg}/level");
        foreach (var s in sgbMissing) problems.Add($"shared group {s}: not readable as an SGB");
    }
}
