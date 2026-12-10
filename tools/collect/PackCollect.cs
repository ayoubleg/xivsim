// collect pack <pack dir> [--check] [--oracle <Waju-Sims assets/tea>] [--report <file>] [--skip territory,...]
//
// Reads the pack's ids (ids.toml) and territory (pack.toml), follows the game tables and file dependencies, copies the raw game
// files under packs/<id>/game (generic game roots go to packs/common/game) and writes packs/<id>/game/index.toml.
// Sources of the resolution rules: Waju-Sims/tools/XivExport (Program.cs, Vfx/VfxExport.cs, Vfx/VfxTethers.cs, Vfx/VfxEobj.cs,
// Anim/ProgramAnim.cs, Anim/MatFacts.cs); every rule is cited at the function that applies it.
// Deterministic: sorted tables, no timestamps; files are only rewritten when their bytes differ.
using System.Security.Cryptography;
using System.Text;
using Lumina;

static class PackCollect
{
    public static int Run(GameData data, string game, List<string> a, bool checkOnly)
    {
        var check = checkOnly || Collect.TakeFlag(a, "--check");
        var oracle = Collect.Take(a, "--oracle");
        var report = Collect.Take(a, "--report");
        var skip = (Collect.Take(a, "--skip") ?? "").Split(',', StringSplitOptions.RemoveEmptyEntries).ToHashSet();
        var extraFile = Collect.Take(a, "--extra");
        // write the generated index there instead of packs/<id>/game/index.toml (to merge it with hand-added sections, which a
        // regeneration would drop: the weather block of the territory)
        PackJob.IndexOut = Collect.Take(a, "--index-out");
        // only these NPC oids: collect their files, replace only their tables of the existing index (NpcSplice.cs)
        PackJob.OnlyNpc = Collect.Take(a, "--only-npc")?.Split(',', StringSplitOptions.RemoveEmptyEntries).Select(long.Parse).ToHashSet();
        if (a.Count != 1) { Console.Error.WriteLine("usage: collect pack <pack dir> [--check] [--oracle <dir>] [--report <file>] [--extra <toml>] [--skip territory,players]"); return 1; }
        var job = new PackJob(data, Path.GetFullPath(a[0]), extraFile, skip);
        return job.Run(check, oracle, report);
    }

    public static string Hex(byte[] b) => Convert.ToHexString(SHA256.HashData(b)).ToLowerInvariant();
}
