// Ported from Waju-Sims/tools/XivExport/Vfx/XivFormats/Tmb.cs, itself a port of the VFXEditor plugin
// (MIT, 0ceal0t; see NOTICE.md): VFXEditor/Formats/TmbFormat/TmbFile.cs, Utils/TmbReader.cs, TmbItem.cs, Entries/C009.cs, Entries/C012.cs.
// Offsets are relative to item start + 8. Only what collect needs is read: the C012 (VFX) paths and the C009 (animation) names.
// The file itself is copied byte for byte; this reader only follows its dependencies.
internal sealed class TmbEntry
{
    public string Magic = "";
    public int Offset;
    public int Size;
    public short Id;
    public short Time;
    public int Duration;
    public string Path = "";
    public uint Tail;
}

internal sealed class TmbFile
{
    public int Length;
    public List<TmbEntry> Items = new();
    public IEnumerable<TmbEntry> OfMagic(string magic) => Items.Where(i => i.Magic == magic);

    public static TmbFile Parse(byte[] d)
    {
        if (d.Length < 12 || System.Text.Encoding.ASCII.GetString(d, 0, 4) != "TMLB") throw new InvalidDataException("not a TMLB file");
        var count = BitConverter.ToInt32(d, 8);
        var tmb = new TmbFile();
        var pos = 12;
        for (var i = 0; i < count; i++)
        {
            if (pos + 8 > d.Length) throw new InvalidDataException($"truncated TMB at item {i}");
            var magic = System.Text.Encoding.ASCII.GetString(d, pos, 4);
            var size = BitConverter.ToInt32(d, pos + 4);
            if (size < 8 || pos + size > d.Length) throw new InvalidDataException($"bad item {magic} size {size} at {pos}");
            if (magic == "TMDH" && size >= 14) tmb.Length = BitConverter.ToUInt16(d, pos + 12);
            if (magic is "TMDH" or "TMAL" or "TMPP") { pos += size; continue; }
            var e = new TmbEntry { Magic = magic, Offset = pos, Size = size, Id = BitConverter.ToInt16(d, pos + 8), Time = BitConverter.ToInt16(d, pos + 10) };
            if (magic is "C009" or "C012" or "C063")
            {
                e.Duration = BitConverter.ToInt32(d, pos + 12);
                e.Path = OffsetString(d, pos, pos + 20);
                // C063 (sound effect, docs/tech/audio.md section 1): the u32 at +28 is not interpreted, kept raw.
                if (magic == "C063" && size >= 32) e.Tail = BitConverter.ToUInt32(d, pos + 28);
            }
            tmb.Items.Add(e);
            pos += size;
        }
        return tmb;
    }

    static string OffsetString(byte[] d, int itemStart, int fieldPos)
    {
        var off = BitConverter.ToInt32(d, fieldPos);
        if (off == 0) return "";
        var start = itemStart + 8 + off;
        var end = start;
        while (end < d.Length && d[end] != 0) end++;
        return System.Text.Encoding.ASCII.GetString(d, start, end - start);
    }
}
