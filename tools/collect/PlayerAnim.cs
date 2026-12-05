// collect anim-action <actionId>...   (read-only probe)
// Prints, for each Action row, the ActionTimeline keys the game plays (start / end / hit), the animation names of their TMBs
// (C009 / C010 entries are listed by `collect tmb`) and whether the TMB exists. Used to find how player actions link to the
// weapon animation folders (bt_<main>_<off>).
using Lumina;
using Sheets = Lumina.Excel.Sheets;

static class PlayerAnim
{
    public static int ActionProbe(GameData data, List<string> a)
    {
        var sheet = data.GetExcelSheet<Sheets.Action>()!;
        foreach (var s in a)
        {
            var id = uint.Parse(s);
            if (sheet.GetRowOrDefault(id) is not { } row) { Console.WriteLine($"action {id}: no row"); continue; }
            Console.WriteLine($"action {id} '{row.Name}' cast_type {row.CastType} class_job {row.ClassJob.RowId}");
            void Line(string what, string key, string loadInfo)
            {
                if (key == "") { Console.WriteLine($"  {what}: -"); return; }
                var tmb = $"chara/action/{key}.tmb";
                Console.WriteLine($"  {what}: key '{key}' {loadInfo} tmb {(data.FileExists(tmb) ? "exists" : "absent")}");
            }
            if (row.AnimationStart.RowId != 0 && row.AnimationStart.IsValid)
            {
                var c = row.AnimationStart.Value;
                var key = c.Name.RowId != 0 && c.Name.IsValid ? c.Name.Value.Key.ToString() : "";
                Line("start", key, $"(ActionCastTimeline {c.RowId})");
            }
            else Console.WriteLine("  start: -");
            foreach (var (what, r) in new[] { ("end", row.AnimationEnd), ("hit", row.ActionTimelineHit) })
            {
                if (r.RowId == 0 || !r.IsValid) { Console.WriteLine($"  {what}: -"); continue; }
                var t = r.Value;
                Line(what, t.Key.ToString(), $"(ActionTimeline {t.RowId} LoadType {t.LoadType} Slot {t.Slot} Type {t.Type} ResidentPap {t.ResidentPap})");
            }
        }
        return 0;
    }

    /// <summary>collect anim-exists &lt;game path&gt;... : whether each path is in the game (read-only probe).</summary>
    public static int Exists(GameData data, List<string> a)
    {
        foreach (var p in a) Console.WriteLine($"{(data.FileExists(p.ToLowerInvariant().Replace('\\', '/')) ? "yes" : "no ")} {p}");
        return 0;
    }

    /// <summary>collect anim-timelines [from] [to] : ActionTimeline rows with Key, LoadType, Slot, ResidentPap, Stance, IsLoop.</summary>
    public static int Timelines(GameData data, List<string> a)
    {
        var sheet = data.GetExcelSheet<Sheets.ActionTimeline>()!;
        uint from = a.Count > 0 ? uint.Parse(a[0]) : 0, to = a.Count > 1 ? uint.Parse(a[1]) : uint.MaxValue;
        foreach (var t in sheet)
        {
            if (t.RowId < from || t.RowId > to) continue;
            Console.WriteLine($"{t.RowId}\t{t.Key}\tLoadType {t.LoadType}\tSlot {t.Slot}\tType {t.Type}\tStance {t.Stance}\tResidentPap {t.ResidentPap}\tStartAttach {t.StartAttach}\tIsLoop {t.IsLoop}\tWeaponTimeline {t.WeaponTimeline.RowId}");
        }
        return 0;
    }
}
