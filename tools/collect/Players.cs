// collect players [--src <exports_meddle dir>] --pack-root <packs> [--check]    (also: collect players-check ...)
//
// 1. Copies the 8 Meddle exports `<src>/<role>_*` AS THEY ARE (every file, no conversion) into <packs>/common/players/<role>/.
// 2. For each export, reads `<Name>_blob.json` -> Skeleton.PartialSkeletons[].HandlePath (the exact game paths of the body, face, hair
//    and weapon skeletons Meddle used) and collects those .sklb from the game into <packs>/common/game, with, per race, the attach
//    table (eid) and the resident animation paps the Godot sim uses for players: idle, move_a, move_b
//    (Waju-Sims tools/players/build_player.py CLIPS: `chara/human/<race>/animation/a0001/bt_common/resident/<pap>.pap`; the sim falls back on
//    c0101's pap when the race's folder has none, so the c0101 ones are collected too) and the face resident pap (XivExport Anim/ProgramPlayers.cs face-pose).
// 3. Writes <packs>/common/game/index.toml (races, players). Deterministic.
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Lumina;

static class Players
{
    public static readonly string[] Roles = { "mt", "ot", "h1", "h2", "m1", "m2", "r1", "r2" };
    // `--src`, else <XIVSIM_REF_DIR>/exports_meddle (see .env.example).
    static string DefaultSrc => Path.Combine(Environment.GetEnvironmentVariable("XIVSIM_REF_DIR") ?? "", "exports_meddle");
    // build_player.py CLIPS: idle, move_a, move_b (cbnm_* clips live in these resident paps); death: the player collapse clip
    // `cbbm_pc_ded` of bt_common/pc_contentsaction/ded.pap (Waju-Sims tea_player_model.gd:132, the Godot sim's DEAD_CLIP source).
    // Index key = "pap_" + name, path under chara/human/<race>/animation/a0001/bt_common/.
    static readonly (string Name, string Rel)[] Residents = { ("idle", "resident/idle"), ("move_a", "resident/move_a"), ("move_b", "resident/move_b"), ("death", "pc_contentsaction/ded") };

    sealed class Race
    {
        public string Id = "";
        public SortedSet<string> Skeletons = new(StringComparer.Ordinal);
        public string Eid = "";
        public SortedDictionary<string, string> Paps = new(StringComparer.Ordinal);   // resident name -> path (race's own)
        public SortedSet<string> FacePaps = new(StringComparer.Ordinal);
        public string Atch = "";
    }

    // Weapon-drawn animation (docs/tech/animation.md §2): the game links a weapon to its animation folder `bt_<main>_<off>` through
    // chara/xls/weapontype/motion.wtd (weapon model set id -> type code; the stored letters reversed are the folder code) and to its
    // placement through attach.wtd + chara/xls/attachoffset/c<race>.atch. The folder holds the drawn-weapon (cbbm_*) locomotion clips.
    const string AttachWtd = "chara/xls/weapontype/attach.wtd", MotionWtd = "chara/xls/weapontype/motion.wtd";
    static readonly string[] WeaponResidents = { "idle", "move_a", "move_b" };

    // ActionTimeline rows the game plays for locomotion and death, by state (reverse-33 Q3, ref/apricot_port/reverse33_glare_lights_loco.md:
    // battle rows 0x22 idle, 0x29..0x2c walk f/l/r/b, 0x32..0x34 run f/l/r, 0x3a sprint, and the rows of the same sheet for death).
    // The sheet gives each row's Key, the key names the timeline `chara/action/<key>.tmb`, whose C010 entry names the clip.
    static readonly (string State, int Row)[] BattleRows =
    {
        ("idle", 34), ("walk", 41), ("walk_l", 42), ("walk_r", 43), ("walk_b", 44), ("run", 50), ("run_l", 51), ("run_r", 52), ("sprint", 58),
        ("dead", 72), ("dead_pose", 73),
    };
    static readonly (string State, int Row)[] NormalRows =
    {
        ("idle", 3), ("walk", 13), ("walk_l", 14), ("walk_r", 15), ("walk_b", 16), ("run", 22), ("run_l", 23), ("run_r", 24), ("sprint", 30),
        ("dead", 66), ("dead_pose", 67),
    };

    sealed class WeaponInfo
    {
        public List<int> Sets = new();                       // weapon model set ids of the export, in attach order (w0401 -> 401)
        public string Folder = "";                           // bt_2ax_emp, "" when none exists
        public List<string> Tried = new();
        public List<string> Paps = new(), PapsFallback = new();
        /// <summary>Weapon sets whose export names a weapon skeleton: set id, game path of the .sklb (Meddle `Attaches[].Skeleton`),
        /// game path of the weapon's own clips (`wp_common/resident/weapon.pap`, "" when the game has none).</summary>
        public List<(int Set, string Skeleton, string Pap)> Rigs = new();
    }

    sealed class Wtd
    {
        readonly List<(uint Key, string Code)> e = new();
        public Wtd(byte[] d)
        {
            var n = BitConverter.ToUInt16(d, 2);
            for (var i = 0; i < n; i++) e.Add((BitConverter.ToUInt32(d, 4 + 8 * i), Encoding.ASCII.GetString(d, 8 + 8 * i, 3)));
        }
        /// <summary>The code as stored for a set id: the record with the greatest key not above it, else "pme".</summary>
        public string Stored(int id)
        {
            var r = "pme";
            foreach (var (k, c) in e) { if (k <= id) r = c; else break; }
            return r;
        }
        public string Folder(int id) => new string(Stored(id).Reverse().ToArray());
    }

    /// <summary>Mirror bit of a weapon type in a race's .atch (left-hand types: off-hand pieces), or null when the type has no entry.</summary>
    static bool? AtchMirror(byte[] d, string stored)
    {
        int n = BitConverter.ToUInt16(d, 0);
        for (var i = 0; i < n; i++)
            if (Encoding.ASCII.GetString(d, 4 + 4 * i, 3) == stored) return ((d[4 + 4 * n + (i >> 3)] >> (i & 7)) & 1) == 1;
        return null;
    }

    public static int Run(GameData data, List<string> a, string? packRootArg, bool checkOnly)
    {
        var check = checkOnly || Collect.TakeFlag(a, "--check");
        var src = Collect.Take(a, "--src") ?? DefaultSrc;
        var packRoot = packRootArg ?? "packs";
        var commonGame = Path.Combine(packRoot, "common", "game");
        var playersDir = Path.Combine(packRoot, "common", "players");
        var races = new SortedDictionary<string, Race>(StringComparer.Ordinal);
        var roleInfo = new SortedDictionary<string, (string folder, string race, string[] skeletons, string note)>(StringComparer.Ordinal);
        var report = new List<string>();
        var weapons = new SortedDictionary<string, WeaponInfo>(StringComparer.Ordinal);
        int copied = 0, same = 0, differ = 0, absent = 0; long bytes = 0;

        foreach (var role in Roles)
        {
            var dirs = Directory.GetDirectories(src, role + "_*");
            if (dirs.Length != 1) { Console.Error.WriteLine($"role {role}: expected one folder {role}_* under {src}, found {dirs.Length}"); return 2; }
            var from = dirs[0];
            var to = Path.Combine(playersDir, role);
            foreach (var f in Directory.EnumerateFiles(from, "*", SearchOption.AllDirectories).OrderBy(p => p, StringComparer.Ordinal))
            {
                var rel = Path.GetRelativePath(from, f);
                var dst = Path.Combine(to, rel);
                var len = new FileInfo(f).Length;
                bytes += len;
                var exists = File.Exists(dst);
                var equal = exists && new FileInfo(dst).Length == len && FilesEqual(f, dst);
                if (check) { if (!exists) absent++; else if (equal) same++; else differ++; continue; }
                if (equal) { same++; continue; }
                Directory.CreateDirectory(Path.GetDirectoryName(dst)!);
                File.Copy(f, dst, true);
                copied++;
            }
            // blob -> skeletons
            var blob = Directory.GetFiles(from, "*_blob.json").Single();
            var skeletons = new List<string>();
            var node = JsonNode.Parse(File.ReadAllText(blob, Encoding.UTF8))!;
            foreach (var p in node["Skeleton"]!["PartialSkeletons"]!.AsArray())
                if (p?["HandlePath"]?.GetValue<string>() is { Length: > 0 } hp) skeletons.Add(hp.Replace('\\', '/').ToLowerInvariant());
            var baseSkl = skeletons.FirstOrDefault(s => Regex.IsMatch(s, @"^chara/human/c\d{4}/skeleton/base/"));
            if (baseSkl == null) { Console.Error.WriteLine($"role {role}: no human base skeleton in {blob}"); return 2; }
            var race = Regex.Match(baseSkl, @"chara/human/(c\d{4})/").Groups[1].Value;
            roleInfo[role] = (Path.GetFileName(from), race, skeletons.ToArray(), node["GenderRace"]?.ToString() ?? "");
            if (!races.TryGetValue(race, out var r)) races[race] = r = new Race { Id = race };
            foreach (var s in skeletons) r.Skeletons.Add(s);
            // weapon model sets of the export (Meddle `Attaches[].Models[0]`: chara/weapon/w0401/...), in attach order
            var wi = weapons[role] = new WeaponInfo();
            foreach (var at in node["Attaches"]?.AsArray() ?? new JsonArray())
                if (at?["Models"]?.AsArray() is { Count: > 0 } ms && ms[0]?["Path"]?["GamePath"]?.GetValue<string>() is { } gp
                    && Regex.Match(gp, @"chara/weapon/w(\d{4})/") is { Success: true } wm)
                {
                    var set = int.Parse(wm.Groups[1].Value);
                    wi.Sets.Add(set);
                    foreach (var p in at["Skeleton"]?["PartialSkeletons"]?.AsArray() ?? new JsonArray())
                        if (p?["HandlePath"]?.GetValue<string>() is { Length: > 0 } hp && hp.Replace('\\', '/').ToLowerInvariant() is var skl
                            && skl.StartsWith($"chara/weapon/w{set:D4}/skeleton/"))
                        {
                            wi.Rigs.Add((set, skl, ""));
                            break;
                        }
                }
        }

        // ---- game files
        var files = new SortedSet<string>(StringComparer.Ordinal);
        var missing = new List<string>();
        void Need(string p) { if (data.FileExists(p)) files.Add(p); else missing.Add(p); }
        var c0101 = new Race();
        foreach (var r in races.Values)
        {
            foreach (var s in r.Skeletons) Need(s);   // body / face / hair / weapon partial skeletons named by the export
            r.Eid = $"chara/human/{r.Id}/skeleton/base/b0001/eid_{r.Id}b0001.eid";
            if (data.FileExists(r.Eid)) files.Add(r.Eid); else { missing.Add(r.Eid); r.Eid = ""; }
            foreach (var (n, rel) in Residents)
            {
                var p = $"chara/human/{r.Id}/animation/a0001/bt_common/{rel}.pap";
                if (data.FileExists(p)) { files.Add(p); r.Paps[n] = p; }
                else report.Add($"race {r.Id}: no {rel}.pap in the game (the sim falls back on c0101)");
            }
            foreach (var s in r.Skeletons)
            {
                var m = Regex.Match(s, @"^chara/human/(c\d{4})/skeleton/face/(f\d{4})/");
                if (!m.Success) continue;
                var fp = $"chara/human/{m.Groups[1].Value}/animation/{m.Groups[2].Value}/resident/face.pap";
                if (data.FileExists(fp)) { files.Add(fp); r.FacePaps.Add(fp); } else report.Add($"race {r.Id}: no {fp}");
            }
        }
        // c0101 fallback paps (declared fallback of build_player.py)
        foreach (var (n, rel) in Residents)
        {
            var p = $"chara/human/c0101/animation/a0001/bt_common/{rel}.pap";
            if (data.FileExists(p)) { files.Add(p); c0101.Paps[n] = p; } else missing.Add(p);
        }
        // ---- weapon tables, drawn-weapon animation folders (bt_<main>_<off>), locomotion / death timelines
        Need(AttachWtd); Need(MotionWtd);
        var attachTypes = new Wtd(data.GetFile(AttachWtd)!.Data);
        var motionTypes = new Wtd(data.GetFile(MotionWtd)!.Data);
        foreach (var r in races.Values) { r.Atch = $"chara/xls/attachoffset/{r.Id}.atch"; Need(r.Atch); }
        foreach (var (role, wi) in weapons)
        {
            if (wi.Sets.Count == 0) { report.Add($"role {role}: no weapon in the export"); continue; }
            // weapon skeletons and their own clips (a floating weapon, the sage's nouliths, is placed by them: docs/tech/animation.md §2)
            var rigs = new List<(int, string, string)>();
            foreach (var (set, skl, _) in wi.Rigs.DistinctBy(r => r.Set))
            {
                if (!data.FileExists(skl)) { report.Add($"role {role}: weapon skeleton {skl} not in the game"); continue; }
                files.Add(skl);
                var pap = $"chara/weapon/w{set:D4}/animation/a0001/wp_common/resident/weapon.pap";
                if (data.FileExists(pap)) files.Add(pap); else { pap = ""; report.Add($"role {role}: weapon w{set:D4} has no wp_common weapon.pap (rigid weapon)"); }
                rigs.Add((set, skl, pap));
            }
            wi.Rigs = rigs;
            var race = roleInfo[role].race;
            var atch = data.GetFile(races[race].Atch)!.Data;
            // main hand = the first attached weapon; off hand = the first other one whose attach type is a left-hand type
            // (mirror bit of the race's .atch). Other attached models (a card deck, a second spear model) are not weapons of a hand.
            int? off = null;
            foreach (var s in wi.Sets.Skip(1)) if (AtchMirror(atch, attachTypes.Stored(s)) == true) { off = s; break; }
            var main = motionTypes.Folder(wi.Sets[0]);
            var offCode = off is int o ? motionTypes.Folder(o) : "emp";
            var cands = new List<string> { $"bt_{main}_{offCode}", $"bt_{main}_{main}", $"bt_{main}_emp" }.Distinct().ToList();
            foreach (var f in cands)
            {
                wi.Tried.Add(f);
                if (data.FileExists($"chara/human/c0101/animation/a0001/{f}/resident/idle.pap")) { wi.Folder = f; break; }
            }
            if (wi.Folder == "") { report.Add($"role {role}: no animation folder among {string.Join(", ", cands)}: the sim keeps the sheathed-weapon clips"); continue; }
            if (wi.Tried[0] != wi.Folder) report.Add($"role {role}: folder {wi.Tried[0]} (motion.wtd main/off) has no paps, {wi.Folder} used (first existing of {string.Join(", ", cands)})");
            foreach (var n in WeaponResidents)
            {
                var own = $"chara/human/{race}/animation/a0001/{wi.Folder}/resident/{n}.pap";
                var fb = $"chara/human/c0101/animation/a0001/{wi.Folder}/resident/{n}.pap";
                if (data.FileExists(own)) { files.Add(own); wi.Paps.Add(own); }
                else if (data.FileExists(fb)) { files.Add(fb); wi.PapsFallback.Add(fb); }
                else report.Add($"role {role}: no {wi.Folder}/resident/{n}.pap");
            }
        }
        var motion = new SortedDictionary<string, SortedDictionary<string, string>>(StringComparer.Ordinal);
        var tlSheet = data.GetExcelSheet<Lumina.Excel.Sheets.ActionTimeline>()!;
        // The byte at +0xf of the ActionTimeline row (the client reads it at timeline start and sets the weapons' attach state from it:
        // 1 drawn, 2 sheathed, 3 crafting, ... docs/tech/npc-re/chara-visibility-exe.md section B). It is the sheet's column at file
        // offset 15, found by offset, not by name (Lumina's `StartAttach` is another column).
        var rawDef = data.Excel.GetRawSheet("ActionTimeline");
        var attachCol = Enumerable.Range(0, rawDef.Columns.Count).Where(i => rawDef.Columns[i].Offset == 15).DefaultIfEmpty(-1).First();
        var rawSheet = data.Excel.GetSheet<Lumina.Excel.RawRow>(null, "ActionTimeline");
        var attach = new SortedDictionary<string, SortedDictionary<string, long>>(StringComparer.Ordinal);
        foreach (var (set, rows) in new[] { ("battle", BattleRows), ("normal", NormalRows) })
        {
            motion[set] = new SortedDictionary<string, string>(StringComparer.Ordinal);
            attach[set] = new SortedDictionary<string, long>(StringComparer.Ordinal);
            foreach (var (state, row) in rows)
            {
                var key = tlSheet.GetRowOrDefault((uint)row)?.Key.ToString() ?? "";
                var tmb = $"chara/action/{key}.tmb";
                if (key != "" && data.FileExists(tmb)) { files.Add(tmb); motion[set][state] = tmb; }
                else report.Add($"motion {set}/{state}: ActionTimeline row {row} has no timeline ('{key}')");
                if (attachCol >= 0 && rawSheet.TryGetRow((uint)row, out var raw)) attach[set][state] = Convert.ToInt64(raw.ReadColumn(attachCol));
            }
        }
        // Player actions of the packs (`[[action]]` of packs/*/pack.toml: the list is the packs', not written here): the attach byte of the
        // ActionTimeline rows of each action's start / end timelines. The client sets the weapons' attach state from it when the timeline
        // starts, so an action can sheathe, draw or swap them (docs/tech/npc-re/chara-visibility-exe.md section 0 ter B).
        var actionAttach = new SortedDictionary<long, SortedDictionary<string, long>>();
        if (attachCol >= 0)
        {
            var actionSheet = data.GetExcelSheet<Lumina.Excel.Sheets.Action>()!;
            foreach (var pj in Directory.GetDirectories(packRoot).OrderBy(d => d, StringComparer.Ordinal).Select(d => Path.Combine(d, "pack.toml")).Where(File.Exists))
            {
                var inAction = false;
                foreach (var line in File.ReadLines(pj))
                {
                    var t = line.Trim();
                    if (t.StartsWith('[')) { inAction = t == "[[action]]"; continue; }
                    var m = Regex.Match(t, @"^id\s*=\s*(\d+)");
                    if (!inAction || !m.Success) continue;
                    var id = long.Parse(m.Groups[1].Value);
                    if (actionSheet.GetRowOrDefault((uint)id) is not { } arow) { report.Add($"player action {id}: no Action row"); continue; }
                    var d = new SortedDictionary<string, long>(StringComparer.Ordinal);
                    foreach (var (which, rid) in new[] { ("start", arow.AnimationStart.RowId), ("end", arow.AnimationEnd.RowId) })
                        if (rid != 0 && rawSheet.TryGetRow(rid, out var araw)) d[which] = Convert.ToInt64(araw.ReadColumn(attachCol));
                    if (d.Count > 0) actionAttach[id] = d;
                }
            }
        }
        // the paps the fallback needs by race
        var fallbackFor = new SortedDictionary<string, string[]>(StringComparer.Ordinal);
        foreach (var r in races.Values) fallbackFor[r.Id] = Residents.Select(x => x.Name).Where(n => !r.Paps.ContainsKey(n) && c0101.Paps.ContainsKey(n)).ToArray();

        var icons = PlayerIcons.Collect(data, packRoot);
        foreach (var f in icons.Files) files.Add(f);
        foreach (var n in icons.Notes) report.Add(n);

        // ---- index
        var w = new TomlWriter();
        w.Comment("Game files shared by every fight: player races (skeletons, attach table, resident animation paps), generated by `collect players`.")
         .Comment("Paths are relative to game/. Meddle exports themselves are under players/<role>/ (party.toml). The index of a fight (packs/<id>/game) names its own files.")
         .Raw("format", "1").Blank();
        w.Comment("Weapon tables (chara/xls/weapontype): weapon model set id -> type code. attach: placement type (with each race's atch); motion: animation folder code.")
         .Header("weapons").Str("attach_types", AttachWtd).Str("motion_types", MotionWtd).Blank();
        foreach (var (set, d) in motion)
        {
            w.Comment($"ActionTimeline rows of the {set} locomotion / death states (reverse-33 Q3), as game paths of their timelines; the clip is the C010 entry of each.");
            w.Header($"motion.{set}");
            foreach (var (state, tmb) in d) w.Str(state, tmb);
            w.Blank();
        }
        foreach (var (set, d) in attach)
        {
            if (d.Count == 0) continue;
            w.Comment($"Attach byte (ActionTimeline column at offset 15) of the {set} rows above: the weapons' attach state the client sets when the timeline starts (1 drawn, 2 sheathed).");
            w.Header($"motion_attach.{set}");
            foreach (var (state, b) in d) w.Raw(state, b.ToString());
            w.Blank();
        }
        foreach (var (id, d) in actionAttach)
        {
            w.Comment($"Attach bytes of the start / end timeline rows of the player action {id} (the weapons' attach state the client sets when the timeline starts; 0 = unchanged).");
            w.Header($"motion_attach.action.\"{id}\"");
            foreach (var (which, b) in d) w.Raw(which, b.ToString());
            w.Blank();
        }
        foreach (var (id, r) in races)
        {
            w.Header($"race.\"{id}\"").Strs("skeletons", r.Skeletons);
            if (r.Eid != "") w.Str("eid", r.Eid);
            if (r.Atch != "") w.Str("atch", r.Atch);
            foreach (var (n, p) in r.Paps) w.Str("pap_" + n, p);
            w.Strs("face_paps", r.FacePaps);
            var needFallback = fallbackFor[id].Length > 0 || weapons.Any(kv => roleInfo[kv.Key].race == id && kv.Value.PapsFallback.Count > 0);
            if (fallbackFor[id].Length > 0) w.Strs("pap_fallback", fallbackFor[id].Select(n => c0101.Paps[n]));
            if (needFallback) w.Str("pap_fallback_race", "c0101");
            w.Blank();
        }
        foreach (var (role, (folder, race, _, genderRace)) in roleInfo)
        {
            w.Header($"player.\"{role}\"").Str("folder", "players/" + role).Str("race", race).Str("gender_race", genderRace).Str("source", folder);
            var wi = weapons[role];
            if (wi.Sets.Count > 0) w.Raw("weapon_sets", "[" + string.Join(", ", wi.Sets) + "]", "model set ids of the export's attached weapons, main hand first");
            if (wi.Folder != "")
            {
                w.Str("anim_folder", wi.Folder, "bt_<main>_<off> of motion.wtd, first existing; drawn-weapon (cbbm_*) resident paps below");
                w.Strs("pap_battle", wi.Paps).Strs("pap_battle_fallback", wi.PapsFallback);
            }
            w.Blank();
            foreach (var (set, skl, pap) in wi.Rigs)
            {
                w.ArrayHeader($"player.\"{role}\".weapon_rig").Int("set", set).Str("skeleton", skl);
                if (pap != "") w.Str("pap", pap);
                w.Blank();
            }
        }
        PlayerIcons.Write(w, icons);
        // only the tables of `collect players` are replaced; the others (`[action_icon]` of `collect ui`, hand-added ones) stay
        var existingIdx = Path.Combine(commonGame, "index.toml");
        var merged = IndexMerge.Merge(File.Exists(existingIdx) ? File.ReadAllText(existingIdx, Encoding.UTF8) : null, w.ToString(),
            IndexMerge.PlayersRoots.Contains, generatedFirst: true, ownsPreamble: true);
        var indexBytes = new UTF8Encoding(false).GetBytes(merged);

        // ---- write / check game files
        long gameBytes = 0; int gSame = 0, gWritten = 0, gDiff = 0, gAbsent = 0;
        foreach (var p in files)
        {
            var b = data.GetFile(p)!.Data;
            gameBytes += b.Length;
            var dst = Path.Combine(commonGame, p.Replace('/', Path.DirectorySeparatorChar));
            var exists = File.Exists(dst);
            var equal = exists && File.ReadAllBytes(dst).AsSpan().SequenceEqual(b);
            if (check) { if (!exists) gAbsent++; else if (equal) gSame++; else gDiff++; continue; }
            if (equal) { gSame++; continue; }
            Directory.CreateDirectory(Path.GetDirectoryName(dst)!);
            File.WriteAllBytes(dst, b);
            gWritten++;
        }
        var idxPath = Path.Combine(commonGame, "index.toml");
        var idxSame = File.Exists(idxPath) && File.ReadAllBytes(idxPath).AsSpan().SequenceEqual(indexBytes);
        if (!check && !idxSame) { Directory.CreateDirectory(commonGame); File.WriteAllBytes(idxPath, indexBytes); }

        Console.WriteLine($"# collect players ({(check ? "check" : "write")})");
        Console.WriteLine($"exports: {Roles.Length} roles, {bytes} bytes; " + (check ? $"identical {same}, different {differ}, absent {absent}" : $"copied {copied}, unchanged {same}"));
        Console.WriteLine($"game files: {files.Count} ({gameBytes} bytes); " + (check ? $"identical {gSame}, different {gDiff}, absent {gAbsent}" : $"written {gWritten}, unchanged {gSame}"));
        Console.WriteLine($"common/game/index.toml: {indexBytes.Length} bytes, {(idxSame ? "identical" : check ? "DIFFERS" : "written")}");
        foreach (var (role, (folder, race, skl, gr)) in roleInfo) Console.WriteLine($"  {role}: {folder} race {race} ({gr}) skeletons {skl.Length}");
        foreach (var l in report.Distinct()) Console.WriteLine("  note: " + l);
        Console.WriteLine($"missing game files: {missing.Count}");
        foreach (var m in missing) Console.WriteLine("  MISSING " + m);
        if (check) return differ + absent + gDiff + gAbsent == 0 && idxSame ? 0 : 3;
        return missing.Count == 0 ? 0 : 2;
    }

    static bool FilesEqual(string a, string b)
    {
        using var fa = File.OpenRead(a); using var fb = File.OpenRead(b);
        var ba = new byte[1 << 16]; var bb = new byte[1 << 16];
        while (true)
        {
            var na = fa.Read(ba, 0, ba.Length); var nb = fb.Read(bb, 0, bb.Length);
            if (na != nb) return false;
            if (na == 0) return true;
            if (!ba.AsSpan(0, na).SequenceEqual(bb.AsSpan(0, nb))) return false;
        }
    }
}
