// collect: copies the EXACT bytes of game files (as Lumina decodes the sqpack container) into a folder, with no
// conversion. Output stays under packs/*/game/, which is gitignored: game files are never committed.
//
//   collect raw   --out <dir> [--game <install>] [--deps] <gamepath>...
//   collect raw   --out <dir> [--game <install>] [--deps] --list <file.txt>
//   collect raw   --pack-root <packsDir> --fight <name> [--deps] ...     (vfx/common/* -> common, rest -> <fight>)
//   collect check (--out <dir> | --pack-root <packsDir> --fight <name>) [--deps] ...   (re-reads the game, compares to disk)
//   collect audio --pack-root <packsDir> --fight <name> [--check]    (the .scd a combat pack cites -> packs/<name>-audio, see AudioCollect.cs)
//   collect deps  [--toml] [--game <install>] <path.avfx>      (textures/models an AVFX references)
//
// File written = <dir>/<gamepath>. A list file has one game path per line; blank lines and lines starting with # are ignored.
using System.Security.Cryptography;
using Lumina;

static class Collect
{
    // The installed game folder (the one holding sqpack/): `--game`, else the XIVSIM_GAME_DIR environment variable (see .env.example).
    static string DefaultGame => Environment.GetEnvironmentVariable("XIVSIM_GAME_DIR") ?? "";

    static int Main(string[] argv)
    {
        var a = argv.ToList();
        if (a.Count == 0) return Usage();
        var cmd = a[0]; a.RemoveAt(0);
        if (cmd == "merge-selftest") return IndexMerge.SelfTest();
        var game = Take(a, "--game") ?? DefaultGame;
        var outDir = Take(a, "--out");
        var packRoot = Take(a, "--pack-root");
        var fight = Take(a, "--fight") ?? "tea";
        var listFile = Take(a, "--list");
        var deps = TakeFlag(a, "--deps");
        var toml = TakeFlag(a, "--toml");

        // GameData is opened the same way as XivExport/Program.cs:52 (sqpack folder, no sheet checksum panic).
        var data = new GameData(Path.Combine(game, "sqpack"), new LuminaOptions { PanicOnSheetChecksumMismatch = false });

        // Commands whose positional arguments are not game paths (they must not be lower-cased or slash-normalised).
        switch (cmd)
        {
            case "pack": return PackCollect.Run(data, game, a, checkOnly: false);
            case "pack-check": return PackCollect.Run(data, game, a, checkOnly: true);
            case "players": return Players.Run(data, a, packRoot, checkOnly: false);
            case "players-check": return Players.Run(data, a, packRoot, checkOnly: true);
            case "audio": return AudioCollect.Run(data, packRoot ?? throw new ArgumentException("--pack-root"), fight, a);
            case "audio-probe": return AudioProbe.Run(data, a);
            case "extra": return ExtraGen.Run(a);
            case "ui-probe": return UiAssets.RunProbe(data, game);
            case "ui": return UiAssets.Run(data, game, packRoot ?? throw new ArgumentException("--pack-root"));
            case "layers": return Probe.Layers(data, a[0]);
            case "tmb": return Probe.Tmb(data, Norm(a[0]));
            case "types": return Probe.Types();
            case "sheet": return Probe.Sheet(data, a[0], uint.Parse(a[1]));
            case "sheet-dump": return SheetDump.Run(data, a);
            case "bnpc-name": return NpcNames.Run(data, a);
            case "anim-action": return PlayerAnim.ActionProbe(data, a);
            case "anim-timelines": return PlayerAnim.Timelines(data, a);
            case "anim-exists": return PlayerAnim.Exists(data, a);
        }

        var paths = new List<string>(a.Select(Norm));
        if (listFile != null)
            paths.AddRange(File.ReadLines(listFile).Select(l => l.Trim()).Where(l => l.Length > 0 && !l.StartsWith('#')).Select(Norm));

        switch (cmd)
        {
            case "deps":
                if (paths.Count != 1) return Usage();
                return PrintDeps(data, paths[0], toml);
            case "raw":
            case "check":
                if (paths.Count == 0 || (outDir == null && packRoot == null)) return Usage();
                if (deps) paths = Expand(data, paths);
                return cmd == "raw" ? Raw(data, paths, outDir, packRoot, fight) : Check(data, paths, outDir, packRoot, fight);
            default:
                return Usage();
        }
    }

    static int Usage()
    {
        Console.Error.WriteLine("usage: collect raw|check --out <dir> | --pack-root <packs> --fight <name> [--game <install>] [--deps] (--list <file> | <gamepath>...)");
        Console.Error.WriteLine("       collect deps [--toml] [--game <install>] <path.avfx>");
        return 1;
    }

    static string Norm(string p) => p.Replace('\\', '/').TrimStart('/').ToLowerInvariant();

    static string Target(string gamePath, string? outDir, string? packRoot, string fight)
    {
        var root = outDir ?? Path.Combine(packRoot!, gamePath.StartsWith("vfx/common/") ? "common" : fight, "game");
        return Path.Combine(root, gamePath.Replace('/', Path.DirectorySeparatorChar));
    }

    /// <summary>Adds the dependencies of every .avfx in the list (keeps order, no duplicates).</summary>
    static List<string> Expand(GameData data, List<string> paths)
    {
        var seen = new HashSet<string>();
        var res = new List<string>();
        foreach (var p in paths)
        {
            if (seen.Add(p)) res.Add(p);
            if (!p.EndsWith(".avfx")) continue;
            var f = data.GetFile(p) ?? throw new FileNotFoundException(p);
            foreach (var d in AvfxDeps(f.Data)) if (seen.Add(d)) res.Add(d);
        }
        return res;
    }

    /// <summary>Texture paths of an AVFX, in index order. This is how XivExport reads them (AvfxModel.cs:203: every root "Tex"
    /// chunk holds a NUL-terminated path). Models are embedded in the AVFX (Modl chunks), so there is no external .mdl.</summary>
    static List<string> AvfxDeps(byte[] avfx)
    {
        var root = AvfxChunk.ParseFile(avfx);
        return root.All("Tex").Select(c => Norm(System.Text.Encoding.ASCII.GetString(c.Raw).TrimEnd('\0'))).ToList();
    }

    static int PrintDeps(GameData data, string path, bool toml)
    {
        var f = data.GetFile(path);
        if (f == null) { Console.Error.WriteLine($"missing {path}"); return 2; }
        var deps = AvfxDeps(f.Data);
        if (toml) Console.WriteLine("dependencies = [\n" + string.Join("\n", deps.Select(d => $"  \"{d}\",")) + "\n]");
        else foreach (var d in deps) Console.WriteLine(d);
        return 0;
    }

    static int Raw(GameData data, List<string> paths, string? outDir, string? packRoot, string fight)
    {
        var missing = 0; long total = 0;
        foreach (var p in paths)
        {
            var f = data.GetFile(p);
            if (f == null) { Console.Error.WriteLine($"MISSING {p}"); missing++; continue; }
            var target = Target(p, outDir, packRoot, fight);
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            File.WriteAllBytes(target, f.Data);
            total += f.Data.Length;
            Console.WriteLine($"{f.Data.Length,9}  {Hex(f.Data)}  {p}  -> {target}");
        }
        Console.WriteLine($"{paths.Count - missing} files, {total} bytes, {missing} missing");
        return missing == 0 ? 0 : 2;
    }

    static int Check(GameData data, List<string> paths, string? outDir, string? packRoot, string fight)
    {
        var bad = 0;
        foreach (var p in paths)
        {
            var target = Target(p, outDir, packRoot, fight);
            var f = data.GetFile(p);
            var ok = f != null && File.Exists(target) && File.ReadAllBytes(target).AsSpan().SequenceEqual(f.Data);
            Console.WriteLine($"{(ok ? "OK  " : "DIFF")} {p}");
            if (!ok) bad++;
        }
        Console.WriteLine($"{paths.Count - bad}/{paths.Count} identical");
        return bad == 0 ? 0 : 3;
    }

    static string Hex(byte[] b) => Convert.ToHexString(SHA256.HashData(b)).ToLowerInvariant();

    internal static string? Take(List<string> a, string name)
    {
        var i = a.IndexOf(name);
        if (i < 0 || i + 1 >= a.Count) return null;
        var v = a[i + 1]; a.RemoveRange(i, 2); return v;
    }

    internal static bool TakeFlag(List<string> a, string name) => a.Remove(name);
    internal static string NormPath(string p) => Norm(p);
}
