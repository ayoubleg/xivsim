// collect sheet-dump <Sheet> <row>: raw columns (index, offset, type, value) of every row/subrow with that row id.
using Lumina;
using Lumina.Excel;

static class SheetDump
{
    public static int Run(GameData data, List<string> a)
    {
        var name = a[0];
        var raw = data.Excel.GetRawSheet(name);
        int n = raw.Columns.Count;
        if (a[1] == "all")
        {
            // every row (and subrow) on one line each: `collect sheet-dump <Sheet> all`
            try
            {
                var subSheet = data.Excel.GetSubrowSheet<RawSubrow>(null, name);
                foreach (var rowId in subSheet.Select(g => g[0].RowId).OrderBy(x => x))
                    foreach (var sub in subSheet.GetRow(rowId))
                        Console.WriteLine($"{rowId}.{sub.SubrowId}: " + string.Join(" | ", Enumerable.Range(0, n).Select(c => $"{c}={sub.ReadColumn(c)}")));
            }
            catch (Exception)
            {
                var sheet = data.Excel.GetSheet<RawRow>(null, name);
                foreach (var r in sheet.OrderBy(r => r.RowId))
                    Console.WriteLine($"{r.RowId}: " + string.Join(" | ", Enumerable.Range(0, n).Select(c => $"{c}={r.ReadColumn(c)}")));
            }
            return 0;
        }
        var row = uint.Parse(a[1]);
        Console.WriteLine($"{name}: {n} columns");
        for (int i = 0; i < n; i++)
            Console.WriteLine($"  col {i} offset {raw.Columns[i].Offset} type {raw.Columns[i].Type}");
        try
        {
            var sheet = data.Excel.GetSubrowSheet<RawSubrow>(null, name);
            if (!sheet.TryGetRow(row, out var subs)) { Console.WriteLine("no row"); return 2; }
            foreach (var sub in subs)
                Console.WriteLine($"{row}.{sub.SubrowId}: " + string.Join(" | ", Enumerable.Range(0, n).Select(c => $"{c}={sub.ReadColumn(c)}")));
        }
        catch (Exception)
        {
            var sheet = data.Excel.GetSheet<RawRow>(null, name);
            if (!sheet.TryGetRow(row, out var r)) { Console.WriteLine("no row"); return 2; }
            Console.WriteLine($"{row}: " + string.Join(" | ", Enumerable.Range(0, n).Select(c => $"{c}={r.ReadColumn(c)}")));
        }
        return 0;
    }
}
