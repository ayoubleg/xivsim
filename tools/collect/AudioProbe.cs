// collect audio-probe: what the game tables say about the music and voices of a content (docs/tech/audio.md section 7).
//   collect audio-probe <TerritoryType id> <InstanceContent id>
using Lumina;
using Lumina.Excel.Sheets;

static class AudioProbe
{
    public static int Run(GameData data, List<string> a)
    {
        var terr = uint.Parse(a[0]); var ic = uint.Parse(a[1]);
        var t = data.GetExcelSheet<TerritoryType>()!.GetRow(terr);
        Console.WriteLine($"TerritoryType {terr}: BGM raw {t.BGM.RowId}");
        var c = data.GetExcelSheet<InstanceContent>()!.GetRow(ic);
        Console.WriteLine($"InstanceContent {ic}: BGM {c.BGM.RowId} WinBGM {c.WinBGM.RowId} Cutscene {c.Cutscene.RowId} LGBEventRange {c.LGBEventRange}");
        Console.WriteLine($"  text ids: bossStart {c.InstanceContentTextDataBossStart.RowId} bossEnd {c.InstanceContentTextDataBossEnd.RowId} objStart {c.InstanceContentTextDataObjectiveStart.RowId} objEnd {c.InstanceContentTextDataObjectiveEnd.RowId}");
        if (c.Cutscene.RowId != 0 && data.GetExcelSheet<Cutscene>()!.TryGetRow(c.Cutscene.RowId, out var cs))
            Console.WriteLine($"  Cutscene path {cs.Path}");
        var cft = data.GetExcelSheet<ContentFinderCondition>()!.First(r => r.TerritoryType.RowId == terr);
        Console.WriteLine($"ContentFinderCondition {cft.RowId} {cft.Name} content type {cft.ContentLinkType} content {cft.Content.RowId}");
        // MapRange / BGM of the territory's LGB
        var sheet = data.GetExcelSheet<NpcYell>()!;
        var langs = new[] { "en", "ja", "de", "fr" };
        var patterns = new[] { "sound/voice/vo_line/{0}_{1}.scd", "sound/voice/vo_line/{0:D8}_{1}.scd", "sound/vo/{0}_{1}.scd" };
        int found = 0, tried = 0;
        foreach (var r in sheet)
            foreach (var p in patterns)
                foreach (var l in langs)
                {
                    tried++;
                    var path = string.Format(p, r.RowId, l);
                    if (data.FileExists(path)) { found++; if (found <= 5) Console.WriteLine("  exists: " + path); }
                }
        Console.WriteLine($"NpcYell voice path scan: {tried} tried, {found} exist");
        return 0;
    }
}
