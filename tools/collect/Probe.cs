// Read-only debugging commands: collect layers <bgDir> | tmb <gamepath> | types.
using Lumina;
using Lumina.Data.Files;
using Lumina.Data.Parsing.Layer;

static class Probe
{
    public static int Layers(GameData data, string bgDir)
    {
        foreach (var path in Territory.LgbPaths(data, bgDir))
        {
            var lgb = data.GetFile<LgbFile>(path)!;
            Console.WriteLine($"{path} ({data.GetFile(path)!.Data.Length} bytes)");
            foreach (var layer in lgb.Layers)
            {
                var counts = layer.InstanceObjects.GroupBy(o => o.AssetType).Select(g => $"{g.Key}x{g.Count()}");
                Console.WriteLine($"  [{layer.LayerId}] {layer.Name}  festival={layer.FestivalID}/{layer.FestivalPhaseID} initiallyVisible?  {string.Join(" ", counts)}");
            }
        }
        return 0;
    }

    public static int Tmb(GameData data, string path)
    {
        var f = data.GetFile(path);
        if (f == null) { Console.Error.WriteLine("missing " + path); return 2; }
        var t = TmbFile.Parse(f.Data);
        Console.WriteLine($"{path}: length {t.Length} frames");
        foreach (var e in t.Items.Where(i => i.Magic is "C009" or "C012"))
            Console.WriteLine($"  {e.Magic} t={e.Time} dur={e.Duration} '{e.Path}'");
        return 0;
    }

    /// <summary>collect sheet FieldMarker 1 : every column of a row (reflection), RowRef columns with their row id.</summary>
    public static int Sheet(GameData data, string name, uint row)
    {
        var t = typeof(Lumina.Excel.Sheets.Action).Assembly.GetType("Lumina.Excel.Sheets." + name) ?? throw new ArgumentException(name);
        var m = typeof(GameData).GetMethod("GetExcelSheet", new[] { typeof(Lumina.Data.Language?), typeof(string) })!.MakeGenericMethod(t);
        var sheet = m.Invoke(data, new object?[] { null, null })!;
        var get = sheet.GetType().GetMethod("GetRowOrDefault", new[] { typeof(uint) })!;
        var r = get.Invoke(sheet, new object[] { row });
        if (r == null) { Console.WriteLine("no row"); return 2; }
        foreach (var p in t.GetProperties())
        {
            if (p.GetIndexParameters().Length > 0 || p.Name is "ExcelPage" or "RowOffset" or "SubrowId") continue;
            Console.WriteLine($"{p.Name} = {p.GetValue(r)}");
        }
        return 0;
    }

    public static int Types()
    {
        foreach (var t in typeof(LayerCommon).GetNestedTypes())
        {
            Console.WriteLine(t.Name);
            foreach (var p in t.GetProperties()) Console.WriteLine($"   prop {p.PropertyType.Name} {p.Name}");
            foreach (var p in t.GetFields()) Console.WriteLine($"   field {p.FieldType.Name} {p.Name}");
        }
        return 0;
    }
}
