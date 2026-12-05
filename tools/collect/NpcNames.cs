// collect bnpc-name "<English name>"...: finds the BNpcName rows whose English Singular equals each given name, and prints
// the row id with the four names (en, fr, de, ja).
//
// Why by name: BNpcBase (the OID that BossMod and the logs show) has no BNpcName column, and the client layout files
// that Lumina parses carry no battle-NPC instance (only ENPC), so the game data holds no OID -> NameID link for raid
// bosses; the server picks the NameID when it spawns the actor. The only checkable data is the name itself: the row whose
// English name is the pack's English display name, with the French / German / Japanese names printed so the match
// can be read in four languages. A name that has several rows is printed with all of them and exit code 3 (not guessed).
using Lumina;
using Lumina.Data;
using Sheets = Lumina.Excel.Sheets;

static class NpcNames
{
    public static int Run(GameData data, List<string> names)
    {
        var en = data.GetExcelSheet<Sheets.BNpcName>(Language.English)!;
        var fr = data.GetExcelSheet<Sheets.BNpcName>(Language.French)!;
        var de = data.GetExcelSheet<Sheets.BNpcName>(Language.German)!;
        var ja = data.GetExcelSheet<Sheets.BNpcName>(Language.Japanese)!;
        var code = 0;
        foreach (var name in names)
        {
            var hits = en.Where(r => string.Equals(r.Singular.ToString().Trim(), name, StringComparison.OrdinalIgnoreCase)).Select(r => r.RowId).ToList();
            Console.WriteLine($"# {name}: {hits.Count} row(s)");
            if (hits.Count == 0) code = Math.Max(code, 2);
            if (hits.Count > 1) code = 3;
            foreach (var id in hits)
                Console.WriteLine($"{id}\ten={en.GetRow(id).Singular}\tfr={fr.GetRow(id).Singular}\tde={de.GetRow(id).Singular}\tja={ja.GetRow(id).Singular}");
        }
        return code;
    }
}
