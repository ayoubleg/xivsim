using System.Text;

// Effects carried by the timeline of an animation clip. A `.pap` ends with one TMLB timeline per animation (same order as the
// animation list); a C012 item in it starts an `.avfx` when the clip plays (docs/tech/pap-clip-vfx.md). Found for Alexander Prime
// (m0354): `resident/monster.pap` clips cbbm_sp_a_2lp / sp_b_2lp / sp_c_2lp name `m0354sp_abc_2lp_0c.avfx`, cbbm_sp_d_2lp names
// `m0354sp_d_2lp_0c.avfx`, cbbm_ded names `m0354ded_0c.avfx`.
// Opt-in per NPC (`clip_vfx = true` in its ids.toml entry): other models' resident paps name effects too (m0300, m0361, m0598), and
// collecting them would change those bosses, which has not been checked against the game.
sealed partial class PackJob
{
    readonly HashSet<long> clipVfxOids = new();
    /// <summary>`pap_overlay = [game paths]` of an ids.toml npc entry: paps whose clip the engine plays over the model's own pose, on
    /// the bones it drives (docs/tech/parts-overlay.md). Paths are given, not derived: the game picks them from state the data does not name.</summary>
    readonly Dictionary<long, List<string>> overlayPaps = new();
    // model id -> clip name -> avfx paths (in timeline order)
    readonly SortedDictionary<string, SortedDictionary<string, List<string>>> modelClipVfx = new(StringComparer.Ordinal);

    /// <summary>(animation name, TMLB timeline) of each animation of a pap, in file order. Layout: Pap.cs of XivExport, same as
    /// crates/xivformats/src/pap.rs: i16 count at 8, i32 info offset at 14 (40-byte entries, name first), i32 timeline offset at 22.</summary>
    static List<(string name, TmbFile tmb)> PapTimelines(byte[] d)
    {
        var res = new List<(string, TmbFile)>();
        if (d.Length < 26 || Encoding.ASCII.GetString(d, 0, 4) != "pap ") return res;
        var count = BitConverter.ToInt16(d, 8);
        var info = BitConverter.ToInt32(d, 14);
        var tl = BitConverter.ToInt32(d, 22);
        var starts = new List<int>();
        for (var p = tl; p + 4 <= d.Length; p++)
            if (d[p] == (byte)'T' && d[p + 1] == (byte)'M' && d[p + 2] == (byte)'L' && d[p + 3] == (byte)'B') starts.Add(p);
        for (var i = 0; i < count && i < starts.Count; i++)
        {
            var nameAt = info + 40 * i;
            var end = nameAt;
            while (end < nameAt + 32 && d[end] != 0) end++;
            var name = Encoding.ASCII.GetString(d, nameAt, end - nameAt);
            var to = i + 1 < starts.Count ? starts[i + 1] : d.Length;
            try { res.Add((name, TmbFile.Parse(d[starts[i]..to]))); } catch (InvalidDataException) { }
        }
        return res;
    }

    void CollectClipVfx()
    {
        foreach (var rec in npcs.Values.Where(n => clipVfxOids.Contains(n.Oid) && n.ModelId != ""))
        {
            if (modelClipVfx.ContainsKey(rec.ModelId)) continue;
            var table = modelClipVfx[rec.ModelId] = new SortedDictionary<string, List<string>>(StringComparer.Ordinal);
            var from = $"npc {string.Join("/", rec.Keys)} ({rec.Oid}) clip_vfx";
            foreach (var pap in rec.Pap)
            {
                foreach (var (clip, tmb) in PapTimelines(Bytes(pap)))
                    foreach (var e in tmb.OfMagic("C012").Where(e => e.Path.Length > 0))
                        if (Avfx(e.Path, "clip", pap))
                        {
                            if (!table.TryGetValue(clip, out var list)) table[clip] = list = new List<string>();
                            AddOnce(list, N(e.Path));
                        }
            }
            if (table.Count == 0) notes.Add($"{from}: no resident clip carries an effect");
        }
    }
}
