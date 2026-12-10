using System.Text;
using System.Text.RegularExpressions;
using Lumina;
using Lumina.Data.Files;
using Lumina.Data.Parsing.Layer;
using Sheets = Lumina.Excel.Sheets;

/// <summary>One run of `collect pack`: resolves, records and writes. All collections are sorted (ordinal) so the output is stable.</summary>
sealed partial class PackJob
{
    readonly GameData data;
    readonly string packDir, packId, repoRoot, packsRoot;
    readonly string? extraFile;
    readonly HashSet<string> skip;
    TomlTable ids = new(), extra = new(), packToml = new();

    // path -> first reason it was needed
    readonly SortedDictionary<string, string> files = new(StringComparer.Ordinal);
    // path -> who referenced it
    readonly SortedDictionary<string, SortedSet<string>> missing = new(StringComparer.Ordinal);
    readonly List<string> problems = new();   // unresolved ids and other facts the report must show
    readonly List<string> notes = new();

    public PackJob(GameData data, string packDir, string? extraFile, HashSet<string> skip)
    {
        this.data = data; this.packDir = packDir; this.extraFile = extraFile; this.skip = skip;
        packId = Path.GetFileName(packDir.TrimEnd('/', '\\'));
        packsRoot = Path.GetDirectoryName(packDir.TrimEnd('/', '\\'))!;
        repoRoot = Path.GetDirectoryName(packsRoot)!;
    }

    // ------------------------------------------------------------------ files

    static string N(string p) => p.Replace('\\', '/').Trim().TrimStart('/').ToLowerInvariant();

    /// <summary>Registers a game file to copy. False (and a "missing" entry) when the game has no such file.</summary>
    /// <summary>`--index-out`: where the generated index goes instead of the pack's game/index.toml.</summary>
    public static string? IndexOut;

    bool Need(string path, string from)
    {
        path = N(path);
        if (path.Length == 0) return false;
        if (files.ContainsKey(path)) return true;
        if (data.FileExists(path)) { files[path] = from; return true; }
        if (!missing.TryGetValue(path, out var set)) missing[path] = set = new SortedSet<string>(StringComparer.Ordinal);
        set.Add(from);
        return false;
    }

    /// <summary>Same as Need but a missing file is not a problem (optional files: resident paps, hr icons ...).</summary>
    bool Maybe(string path, string from)
    {
        path = N(path);
        if (files.ContainsKey(path)) return true;
        if (!data.FileExists(path)) return false;
        files[path] = from;
        return true;
    }

    // Generic game roots (shared by every fight) go to packs/common/game; the fight's own files go to its pack.
    // Fight-specific: monsters, demihumans, monster action timelines, VFX of monsters, and the territory's own bg directory.
    string bgDir = "";
    string LayerOf(string path) =>
        path.StartsWith("vfx/monster/") || path.StartsWith("chara/monster/") || path.StartsWith("chara/demihuman/")
        || path.StartsWith("chara/human/") || path.StartsWith("chara/equipment/") || path.StartsWith("chara/accessory/") || path.StartsWith("chara/weapon/")   // dressed human NPCs (NpcHuman.cs)
        || path.StartsWith("chara/action/mon_sp/") || path.StartsWith("bg/") || path.StartsWith(SkyDir) || path.StartsWith(CloudDir)
            ? packId : "common";   // bg/ (not bgcommon/) is the dungeon's own tree (bg/ex1/02_dra_d2/...), vfx/omen|lockon|channeling|common, ui/icon, shader/ are shared

    string Target(string path) => Path.Combine(packsRoot, LayerOf(path), "game", path.Replace('/', Path.DirectorySeparatorChar));

    byte[] Bytes(string path) => data.GetFile(path)!.Data;

    // ------------------------------------------------------------------ avfx

    sealed class AvfxRec
    {
        public SortedSet<string> Roles = new(StringComparer.Ordinal);
        public List<string> Textures = new();
    }
    readonly SortedDictionary<string, AvfxRec> avfx = new(StringComparer.Ordinal);

    /// <summary>An AVFX and its textures (Tex chunks in index order, as XivExport AvfxModel.cs:203). Models are embedded (Modl chunks).</summary>
    bool Avfx(string path, string role, string from)
    {
        path = N(path);
        if (path.Length == 0) return false;
        if (!avfx.TryGetValue(path, out var rec))
        {
            if (!Need(path, from)) return false;
            avfx[path] = rec = new AvfxRec();
            try
            {
                var root = AvfxChunk.ParseFile(Bytes(path));
                foreach (var c in root.All("Tex"))
                {
                    var t = N(Encoding.ASCII.GetString(c.Raw).TrimEnd('\0'));
                    rec.Textures.Add(t);
                    Need(t, path);
                }
            }
            catch (Exception e) { problems.Add($"avfx {path}: cannot read ({e.Message})"); }
        }
        rec.Roles.Add(role);
        return true;
    }

    // ------------------------------------------------------------------ models and materials

    readonly SortedDictionary<string, List<string>> modelMaterials = new(StringComparer.Ordinal);   // mdl -> mtrl
    readonly SortedDictionary<string, (string shpk, List<string> textures)> materials = new(StringComparer.Ordinal);
    static readonly Regex MtrlName = new(@"/?(?:[a-z0-9_.\-]+/)*[a-z0-9_.\-]+\.mtrl", RegexOptions.Compiled);

    static IEnumerable<string> MdlMaterialNames(byte[] mdl) =>
        MtrlName.Matches(Encoding.Latin1.GetString(mdl)).Select(m => m.Value).Distinct();

    static readonly Regex SkinMtrl = new(@"^mt_c\d{4}b0001_([a-z0-9]+)\.mtrl$", RegexOptions.Compiled);
    List<int>? humanLineage;   // race lineage of the human NPC being collected (NpcHuman.cs), null otherwise

    /// <summary>Material file of a model's material name. Relative names ("/mt_x.mtrl") live in material/vNNNN next to the model
    /// folder (XivExport Program.cs ResolveMaterial: from the variant down to 1); the imc material id, when known, is tried first.</summary>
    string? ResolveMaterial(string mdlPath, string name, int variant, int imcMaterialId, out string? godotRule)
    {
        godotRule = null;
        if (!name.StartsWith('/')) return name;
        var i = mdlPath.LastIndexOf("/model/", StringComparison.Ordinal);
        if (i < 0) return null;
        var modelDir = mdlPath[..i];
        var file = name.TrimStart('/');
        if (humanLineage != null && SkinMtrl.Match(file) is { Success: true } sm)
        {
            // body skin slot of a human (named after the race the model was made for): the skin of the first race of the lineage that ships one
            foreach (var cd in humanLineage)
            {
                var p = $"chara/human/c{cd:D4}/obj/body/b0001/material/v0001/mt_c{cd:D4}b0001_{sm.Groups[1].Value}.mtrl";
                if (data.FileExists(p)) return p;
            }
        }
        if (modelDir.StartsWith("chara/human/") && modelDir.Contains("/obj/face/") && data.FileExists($"{modelDir}/material/{file}"))
            return $"{modelDir}/material/{file}";   // face materials sit directly under material/ (no variant folder)
        for (var v = variant; v >= 1; v--)
        {
            var p = $"{modelDir}/material/v{v:D4}/{file}";
            if (data.FileExists(p)) { godotRule = p; break; }
        }
        if (imcMaterialId > 0)
        {
            var p = $"{modelDir}/material/v{imcMaterialId:D4}/{file}";
            if (data.FileExists(p)) return p;
        }
        return godotRule;
    }

    void AddMaterial(string mtrl, string from)
    {
        mtrl = N(mtrl);
        if (materials.ContainsKey(mtrl)) return;
        if (!Need(mtrl, from)) return;
        var textures = new List<string>();
        var shpk = "";
        try
        {
            var mt = data.GetFile<MtrlFile>(mtrl)!;
            // same reading as XivExport Program.cs MaterialTextures
            foreach (var t in mt.TextureOffsets)
            {
                int o = t.Offset;
                var end = Array.IndexOf(mt.Strings, (byte)0, o);
                var s = Encoding.UTF8.GetString(mt.Strings, o, (end < 0 ? mt.Strings.Length : end) - o);
                if (s.Length > 0) textures.Add(N(s));
            }
            var so = mt.FileHeader.ShaderPackageNameOffset;
            var se = Array.IndexOf(mt.Strings, (byte)0, so);
            shpk = Encoding.UTF8.GetString(mt.Strings, so, se - so);
        }
        catch (Exception e) { problems.Add($"material {mtrl}: cannot read ({e.Message})"); }
        foreach (var t in textures) Need(t, mtrl);
        if (shpk.Length > 0) { shpk = "shader/sm5/shpk/" + shpk; Need(shpk, mtrl); }
        materials[mtrl] = (shpk, textures);
    }

    /// <summary>A model, its materials (resolved for the variant), their textures and shader packages.</summary>
    void AddModel(string mdl, string from, int variant = 1, int imcMaterialId = -1)
    {
        mdl = N(mdl);
        if (modelMaterials.ContainsKey(mdl)) return;
        if (!Need(mdl, from)) return;
        var list = new List<string>();
        modelMaterials[mdl] = list;
        foreach (var name in MdlMaterialNames(Bytes(mdl)))
        {
            var p = ResolveMaterial(mdl, name, variant, imcMaterialId, out var godot);
            if (p == null) { problems.Add($"model {mdl}: material {name} not found in the game"); continue; }
            if (godot != null && godot != p) notes.Add($"material of {mdl}: imc material id {imcMaterialId} gives {p}, the Waju-Sims exporter rule (variant {variant}) gives {godot}");
            if (!data.FileExists(p)) { problems.Add($"model {mdl}: material {p} not found"); continue; }
            AddMaterial(p, mdl);
            list.Add(N(p));
        }
    }

    // ------------------------------------------------------------------ driver

    public int Run(bool check, string? oracleDir, string? reportFile)
    {
        if (OnlyNpc != null) return RunOnlyNpc(check);
        var packTomlPath = Path.Combine(packDir, "pack.toml");
        packToml = MiniToml.ParseFile(packTomlPath);
        ids = MiniToml.ParseFile(Path.Combine(packDir, "ids.toml"));
        var extraPath = extraFile ?? Path.Combine(repoRoot, "tools", "collect", "extra", packId + ".toml");
        extra = File.Exists(extraPath) ? MiniToml.ParseFile(extraPath) : new TomlTable();

        var territoryId = packToml.Table("pack")?.Int("territory");
        var sb = new List<string>();

        LoadIds();
        CollectNpcs();
        CollectActions();
        CollectModelPaps();
        CollectClipVfx();
        CollectStatuses();
        CollectTethers();
        CollectLockons();
        CollectFieldMarkers();
        CollectExtraAvfx();
        if (!skip.Contains("territory") && territoryId != null) CollectTerritory((uint)territoryId.Value);

        var indexPath = IndexOut != null ? Path.GetFullPath(IndexOut) : Path.Combine(packDir, "game", "index.toml");
        // tables that `collect pack` does not write (hand-added ones) stay as they are in the existing index
        var index = IndexMerge.Merge(File.Exists(indexPath) ? File.ReadAllText(indexPath, Encoding.UTF8) : null, BuildIndex(),
            IndexMerge.PackRoots.Contains, generatedFirst: true, ownsPreamble: true);
        var indexBytes = new UTF8Encoding(false).GetBytes(index);

        // ---- write or check the files
        int same = 0, written = 0, differ = 0, absent = 0;
        long total = 0;
        var perCat = new SortedDictionary<string, (int n, long bytes)>(StringComparer.Ordinal);
        foreach (var (path, _) in files)
        {
            var bytes = Bytes(path);
            total += bytes.Length;
            var cat = Category(path);
            perCat.TryGetValue(cat, out var c);
            perCat[cat] = (c.n + 1, c.bytes + bytes.Length);
            var target = Target(path);
            var exists = File.Exists(target);
            if (check)
            {
                if (!exists) absent++;
                else if (File.ReadAllBytes(target).AsSpan().SequenceEqual(bytes)) same++;
                else differ++;
            }
            else
            {
                if (exists && File.ReadAllBytes(target).AsSpan().SequenceEqual(bytes)) { same++; continue; }
                Directory.CreateDirectory(Path.GetDirectoryName(target)!);
                File.WriteAllBytes(target, bytes);
                written++;
            }
        }
        var indexState = "written";
        // git may have converted the index to CRLF on checkout (core.autocrlf): compare ignoring line ends
        if (File.Exists(indexPath) && File.ReadAllText(indexPath, Encoding.UTF8).Replace("\r\n", "\n") == index) indexState = "identical";
        if (check) indexState = indexState == "identical" ? "identical" : "DIFFERS";
        else if (indexState == "written") { Directory.CreateDirectory(Path.GetDirectoryName(indexPath)!); File.WriteAllBytes(indexPath, indexBytes); }

        var rep = new List<string>
        {
            $"# collect pack {packId} ({(check ? "check" : "write")})",
            $"files: {files.Count} ({total} bytes); {(check ? $"identical {same}, different {differ}, absent {absent}" : $"written {written}, unchanged {same}")}",
            $"index.toml: {indexBytes.Length} bytes, {indexState}",
        };
        rep.Add("per category (files, bytes):");
        foreach (var (cat, v) in perCat) rep.Add($"  {cat,-28} {v.n,6} {v.bytes,12}");
        var perLayer = files.Keys.GroupBy(LayerOf).OrderBy(g => g.Key, StringComparer.Ordinal)
            .Select(g => $"  {g.Key,-8} {g.Count(),6} files {g.Sum(p => (long)Bytes(p).Length),12} bytes");
        rep.Add("per pack layer:"); rep.AddRange(perLayer);
        rep.Add($"missing game files: {missing.Count}");
        foreach (var (p, from) in missing) rep.Add($"  MISSING {p}   <- {string.Join(", ", from.Take(3))}{(from.Count > 3 ? ", ..." : "")}");
        rep.Add($"unresolved / problems: {problems.Count}");
        foreach (var p in problems.Distinct().OrderBy(x => x, StringComparer.Ordinal)) rep.Add("  " + p);
        rep.Add($"notes: {notes.Count}");
        foreach (var p in notes.Distinct().OrderBy(x => x, StringComparer.Ordinal)) rep.Add("  " + p);
        if (oracleDir != null) rep.AddRange(Oracle(oracleDir));

        foreach (var l in rep) Console.WriteLine(l);
        if (reportFile != null) File.WriteAllLines(reportFile, rep);
        return check ? (differ + absent == 0 && indexState == "identical" ? 0 : 3) : (missing.Count == 0 ? 0 : 2);
    }

    static string Category(string p)
    {
        var ext = Path.GetExtension(p);
        string root =
            p.StartsWith("vfx/") ? "vfx" :
            p.StartsWith("chara/monster/") ? "chara/monster" :
            p.StartsWith("chara/demihuman/") ? "chara/demihuman" :
            p.StartsWith("chara/human/") ? "chara/human" :
            p.StartsWith("chara/action/") ? "chara/action" :
            p.StartsWith("chara/") ? "chara/other" :
            p.StartsWith("bg/") ? "bg" :
            p.StartsWith("bgcommon/") ? "bgcommon" :
            p.StartsWith("ui/icon/") ? "ui/icon" :
            p.StartsWith("shader/") ? "shader" : p.Split('/')[0];
        return $"{root} {ext}";
    }

    // ------------------------------------------------------------------ ids

    // id -> names (ids.toml keys), per kind
    readonly SortedDictionary<long, SortedSet<string>> actionIds = new();
    readonly SortedDictionary<long, SortedSet<string>> tetherIds = new();
    readonly SortedDictionary<long, SortedSet<string>> iconIds = new();
    readonly SortedDictionary<long, SortedSet<string>> statusIds = new();
    readonly List<(string key, long oid, string source)> npcDefs = new();
    // status id -> the params ids.toml lists for it (`params = [...]`: rows of the sheet the status' ParamEffect names)
    readonly SortedDictionary<long, SortedSet<long>> statusParams = new();

    static void Add2(SortedDictionary<long, SortedSet<long>> d, long id, long v)
    {
        if (!d.TryGetValue(id, out var s)) d[id] = s = new SortedSet<long>();
        s.Add(v);
    }

    static void Add(SortedDictionary<long, SortedSet<string>> d, long id, string name)
    {
        if (!d.TryGetValue(id, out var s)) d[id] = s = new SortedSet<string>(StringComparer.Ordinal);
        s.Add(name);
    }

    void LoadIds()
    {
        foreach (var (k, v) in ids.Table("action") ?? new TomlTable()) if (v is long l) Add(actionIds, l, k);
        foreach (var (k, v) in ids.Table("tether") ?? new TomlTable()) if (v is long l) Add(tetherIds, l, k);
        foreach (var (k, v) in ids.Table("icon") ?? new TomlTable()) if (v is long l) Add(iconIds, l, k);
        foreach (var (name, t) in ids.Table("status")?.Tables() ?? Enumerable.Empty<KeyValuePair<string, TomlTable>>())
        {
            if (t.Int("id") is long one) { if (one == 0) problems.Add($"status {name}: ids.toml gives id 0 (no game id), no icon or VFX"); else Add(statusIds, one, name); }
            foreach (var l in t.Ints("ids")) Add(statusIds, l, name);
            if (t.Int("id") is long pid) foreach (var l in t.Ints("params")) Add2(statusParams, pid, l);
        }
        foreach (var (name, t) in ids.Table("npc")?.Tables() ?? Enumerable.Empty<KeyValuePair<string, TomlTable>>())
        {
            if (t.Int("oid") is long oid) npcDefs.Add((name, oid, "ids.toml"));
            if (t.Int("oid") is long coid && t.TryGetValue("clip_vfx", out var cv) && cv is true) clipVfxOids.Add(coid);
            if (t.Int("oid") is long ooid && t.Strs("pap_overlay").ToList() is { Count: > 0 } ov) overlayPaps[ooid] = ov;
        }
        // Extra ids: not used by the pack's scripts but referenced by other sources (cited in tools/collect/extra/<pack>.toml).
        foreach (var (src, t) in extra.Table("extra")?.Tables() ?? Enumerable.Empty<KeyValuePair<string, TomlTable>>())
        {
            foreach (var l in t.Ints("action")) Add(actionIds, l, "extra:" + src);
            foreach (var l in t.Ints("status")) Add(statusIds, l, "extra:" + src);
            foreach (var l in t.Ints("tether")) Add(tetherIds, l, "extra:" + src);
            foreach (var l in t.Ints("lockon")) Add(iconIds, l, "extra:" + src);
            foreach (var l in t.Ints("npc")) if (npcDefs.All(d => d.oid != l)) npcDefs.Add(("oid_" + l, l, "extra:" + src));
        }
    }
}
