// collect audio: the sound files a combat pack cites, copied BYTE FOR BYTE into its separate audio pack.
//
//   collect audio --pack-root <packsDir> --fight <name> [--game <install>] [--check]
//
// Reads the TMB (C063 entries) and AVFX (emitter chunks SdNm / SdNo / LpSt / LpEd) of packs/<name>/game and of its base
// layer (pack.toml `base`), then copies each cited .scd from the game to packs/<name>-audio/game/<gamepath> (no conversion)
// and writes packs/<name>-audio/game/index.toml. pack.toml of the audio pack is written when it is missing.
// --check: writes nothing, compares the index and the files on disk with what the game gives (exit 3 on a difference).
//
// Lanes (docs/tech/audio.md sections 1 and 7, "prouve" there): C063 of the TMB, SdNm of the AVFX emitters, and (AudioScene.cs) the zone
// music (tables), the scenery ambience (Sound objects of the LGB / SGB, ESSB), the opening cutscene's sound files.
// Not included: voices (no route proven), UI sounds. Per-phase music is only written with its level of proof.
// Game files are never committed (.gitignore: /packs/*/game/** except game/index.toml).
using System.Text;
using System.Text.RegularExpressions;
using Lumina;

static class AudioCollect
{
    sealed record C063(int Delay, string Scd, uint Tail);
    sealed record Emit(int Index, string Scd, int SoundNo, int LpSt, int LpEd);

    public static int Run(GameData data, string packRoot, string fight, List<string> a)
    {
        var check = Collect.TakeFlag(a, "--check");
        var fightDir = Path.Combine(packRoot, fight);
        var manifest = Path.Combine(fightDir, "pack.toml");
        if (!File.Exists(manifest)) { Console.Error.WriteLine($"no pack.toml in {fightDir}"); return 1; }
        var m = Regex.Match(File.ReadAllText(manifest), @"^base\s*=\s*""([^""]+)""", RegexOptions.Multiline);
        var layers = new List<string>();
        if (m.Success) layers.Add(Path.Combine(packRoot, m.Groups[1].Value, "game"));
        layers.Add(Path.Combine(fightDir, "game"));

        // 1. what the pack cites (the files are read from the pack, not from the game)
        var tmbs = new SortedDictionary<string, List<C063>>(StringComparer.Ordinal);
        var avfxs = new SortedDictionary<string, List<Emit>>(StringComparer.Ordinal);
        int nTmb = 0, nAvfx = 0, parseFail = 0, sdnmTotal = 0, sdnmUnderEmit = 0, nonScd = 0;
        foreach (var root in layers.Where(Directory.Exists))
            foreach (var file in Directory.EnumerateFiles(root, "*", SearchOption.AllDirectories).OrderBy(f => f, StringComparer.Ordinal))
            {
                var ext = Path.GetExtension(file).ToLowerInvariant();
                if (ext != ".tmb" && ext != ".avfx") continue;
                var game = Collect.NormPath(Path.GetRelativePath(root, file));
                try
                {
                    var bytes = File.ReadAllBytes(file);
                    if (ext == ".tmb")
                    {
                        nTmb++;
                        var list = TmbFile.Parse(bytes).OfMagic("C063").Select(e => new C063(e.Time, Collect.NormPath(e.Path), e.Tail)).ToList();
                        nonScd += list.Count(c => !c.Scd.EndsWith(".scd"));
                        list = list.Where(c => c.Scd.EndsWith(".scd")).ToList();
                        if (list.Count > 0) tmbs[game] = list;
                    }
                    else
                    {
                        nAvfx++;
                        var tree = AvfxChunk.ParseFile(bytes);
                        sdnmTotal += CountTag(tree, "SdNm");
                        var list = new List<Emit>();
                        foreach (var (e, i) in tree.All("Emit").Select((e, i) => (e, i)))
                        {
                            var scd = Collect.NormPath(e.Text("SdNm"));
                            if (e.Child("SdNm") != null) sdnmUnderEmit++;
                            if (scd.Length == 0) continue;
                            if (!scd.EndsWith(".scd")) { nonScd++; continue; }
                            list.Add(new Emit(i, scd, e.Int("SdNo"), e.Int("LpSt"), e.Int("LpEd")));
                        }
                        if (list.Count > 0) avfxs[game] = list;
                    }
                }
                catch (Exception ex) { parseFail++; Console.Error.WriteLine($"PARSE {game}: {ex.Message}"); }
            }

        var scds = new SortedDictionary<string, HashSet<string>>(StringComparer.Ordinal);
        void Lane(string s, string lane) { if (!scds.TryGetValue(s, out var h)) scds[s] = h = new(); h.Add(lane); }
        foreach (var s in tmbs.Values.SelectMany(l => l).Select(c => c.Scd)) Lane(s, "tmb");
        foreach (var s in avfxs.Values.SelectMany(l => l).Select(c => c.Scd)) Lane(s, "avfx");
        Console.WriteLine($"{nTmb} TMB, {nAvfx} AVFX read ({parseFail} unreadable); {tmbs.Values.Sum(l => l.Count)} C063 in {tmbs.Count} TMB, {avfxs.Values.Sum(l => l.Count)} sound emitters in {avfxs.Count} AVFX; SdNm chunks {sdnmTotal} (under Emit: {sdnmUnderEmit}); non-.scd references {nonScd}");

        // 1 bis. music, scenery ambience, cutscene (AudioScene.cs): game tables and layout files
        var scene = AudioScene.Collect_(data, packRoot, fight);
        AudioScene.AssignPhases(data, packRoot, fight, scene);
        foreach (var (path, lanes) in scene.Files) foreach (var l in lanes) Lane(path, l);
        foreach (var n in scene.Notes) Console.WriteLine("NOTE " + n);
        Console.WriteLine($"scene: {scene.Tracks.Count} music tracks, {scene.PhaseBgms.Count} phases, {scene.MapRanges.Count} MapRange, {scene.Sounds.Count} sound objects, {scene.EssbEntries.Count} ESSB weathers, cutscene {(scene.Cut == null ? "none" : scene.Cut.Scds.Length + " scd")}");

        // 2. the files, from the game
        var audioDir = Path.Combine(packRoot, fight + "-audio");
        var gameDir = Path.Combine(audioDir, "game");
        var sizes = new SortedDictionary<string, long>(StringComparer.Ordinal);
        int missing = 0, differ = 0; long total = 0;
        foreach (var s in scds.Keys)
        {
            var f = data.GetFile(s);
            if (f == null) { Console.Error.WriteLine($"MISSING {s}"); missing++; continue; }
            sizes[s] = f.Data.Length; total += f.Data.Length;
            var target = Path.Combine(gameDir, s.Replace('/', Path.DirectorySeparatorChar));
            if (check)
            {
                if (!File.Exists(target) || !File.ReadAllBytes(target).AsSpan().SequenceEqual(f.Data)) { differ++; Console.WriteLine($"DIFF {s}"); }
                continue;
            }
            if (File.Exists(target) && File.ReadAllBytes(target).AsSpan().SequenceEqual(f.Data)) continue;
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            File.WriteAllBytes(target, f.Data);
        }
        Console.WriteLine($"{scds.Count} distinct .scd cited; {sizes.Count} found, {total} bytes ({total / 1048576.0:F1} MiB), {missing} missing");
        foreach (var lane in LaneOrder)
        {
            var of = scds.Where(x => x.Value.Contains(lane) && sizes.ContainsKey(x.Key)).Select(x => sizes[x.Key]).ToList();
            Console.WriteLine($"  lane {lane}: {of.Count} files, {of.Sum()} bytes ({of.Sum() / 1048576.0:F1} MiB)");
        }

        // 3. the index and pack.toml
        var index = Index(fight, tmbs, avfxs, scds, sizes) + AudioScene.Write(scene, sizes);
        if (check)
        {
            var path = Path.Combine(gameDir, "index.toml");
            var same = File.Exists(path) && File.ReadAllText(path) == index;
            Console.WriteLine(same ? "index.toml identical" : "index.toml DIFFERS");
            if (!same) differ++;
        }
        else
        {
            Directory.CreateDirectory(gameDir);
            File.WriteAllText(Path.Combine(gameDir, "index.toml"), index, new UTF8Encoding(false));
            var pt = Path.Combine(audioDir, "pack.toml");
            if (!File.Exists(pt))
                File.WriteAllText(pt, "# Sound of the combat pack `" + fight + "`: a separate, optional, private pack laid over it (docs/tech/pack-format.md, \"Audio packs\").\n"
                    + "# The files under game/ are copies of the game's own files (never committed, never published); game/index.toml is the list.\n"
                    + "format = 1\n\n[pack]\nid = \"" + fight + "-audio\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nkind = \"audio\"\nfor = \"" + fight + "\"\n",
                    new UTF8Encoding(false));
        }
        return missing == 0 && parseFail == 0 && differ == 0 ? 0 : (differ > 0 ? 3 : 2);
    }

    static int CountTag(AvfxChunk c, string tag) =>
        (c.Tag == tag ? 1 : 0) + (c.Children?.Sum(x => CountTag(x, tag)) ?? 0);

    static string Q(string s) => "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";

    static readonly string[] LaneOrder = { "tmb", "avfx", "music", "ambience", "essb", "cutscene" };

    static string Index(string fight, SortedDictionary<string, List<C063>> tmbs, SortedDictionary<string, List<Emit>> avfxs,
        SortedDictionary<string, HashSet<string>> scds, SortedDictionary<string, long> sizes)
    {
        var sb = new StringBuilder();
        sb.Append("# Written by `collect audio` (tools/collect/AudioCollect.cs); do not edit. The sound files the combat pack `" + fight + "` cites.\n");
        sb.Append("# Paths are game paths in lower case; the .scd files are the game's own bytes, next to this file under game/.\n");
        sb.Append("# [[tmb]] c063: `delay` = frame of the entry (field +10 of the C063 item, proven); `raw_u32_28` = field +28, not interpreted, written raw.\n");
        sb.Append("# [[avfx]] emitter: `index` = rank of the Emit chunk in the file; `sound_no` (SdNo) = index in the sound table of the .scd (proven);\n");
        sb.Append("# `lp_st_raw` / `lp_ed_raw` = LpSt / LpEd, written raw, their unit and meaning are NOT proven.\n");
        sb.Append("# A C063 names no sound number: the sound played is not proven (docs/tech/audio.md section 1).\n");
        sb.Append("# Lanes after the effects (sections below): zone music, scenery ambience, the opening cutscene, voices (none proven). Not included: interface sounds.\n");
        sb.Append("# [[file]] via: tmb, avfx (effects), music, ambience (Sound objects of the layout), essb (weather sound arrays), cutscene.\n");
        sb.Append("format = 1\nfor = " + Q(fight) + "\n");
        foreach (var (s, lanes) in scds)
        {
            sb.Append("\n[[file]]\npath = " + Q(s) + "\n");
            sb.Append("size = " + sizes.GetValueOrDefault(s) + "\n");
            sb.Append("via = [" + string.Join(", ", LaneOrder.Where(lanes.Contains).Select(Q)) + "]\n");
        }
        foreach (var (p, list) in tmbs)
        {
            sb.Append("\n[[tmb]]\npath = " + Q(p) + "\n");
            foreach (var c in list) sb.Append("\n[[tmb.c063]]\ndelay = " + c.Delay + "\nscd = " + Q(c.Scd) + "\nraw_u32_28 = " + c.Tail + "\n");
        }
        foreach (var (p, list) in avfxs)
        {
            sb.Append("\n[[avfx]]\npath = " + Q(p) + "\n");
            foreach (var e in list)
                sb.Append("\n[[avfx.emitter]]\nindex = " + e.Index + "\nscd = " + Q(e.Scd) + "\nsound_no = " + e.SoundNo + "\nlp_st_raw = " + e.LpSt + "\nlp_ed_raw = " + e.LpEd + "\n");
        }
        return sb.ToString();
    }
}
