// Copied unchanged from Waju-Sims/tools\XivExport\Vfx\Avfx\AvfxChunk.cs (our own earlier tool).
// Ported from the VFXEditor plugin (MIT, 0ceal0t; see NOTICE.md): VFXEditor/Formats/AvfxFormat/Base/AvfxBase.Utils.cs
// (ReadNested, ReadAvfxName, CalculatePadding). The generic tree is ours; the node layouts come from the other Avfx files.
using System.Text;

/// <summary>One AVFX chunk: a 4-char tag stored reversed, an int32 content size, the content, then padding to 4 bytes.
/// The size counts the content only. A chunk is a container when its content splits exactly into chunks.</summary>
internal sealed class AvfxChunk
{
    /// <summary>Tags whose content is raw data (records or strings), never a chunk list.</summary>
    public static readonly HashSet<string> LeafTags = new()
    {
        "Keys", // curve key records, 16 bytes each (AvfxCurveKeys)
        "VDrw", "VIdx", "VEmt", "VNum", // model vertexes, indexes and emitter vertexes
        "Path", // texture path string (AvfxTexture)
        "Name", "SdNm", // binder/emitter name strings
    };

    public string Tag = "";
    public int Offset;                        // file offset of the content
    public byte[] Raw = Array.Empty<byte>();  // content only (no header, no padding)
    public List<AvfxChunk>? Children;         // null for leaves

    public static int Padding(int size) => size % 4 == 0 ? 0 : 4 - size % 4;

    // Typed accessors: the first child with a tag. Missing children give the default.
    public AvfxChunk? Child(string tag) => Children?.FirstOrDefault(c => c.Tag == tag);
    public IEnumerable<AvfxChunk> All(string tag) => Children?.Where(c => c.Tag == tag) ?? Enumerable.Empty<AvfxChunk>();
    public int Int(string tag, int def = 0) => Child(tag) is { Raw.Length: >= 4 } c ? BitConverter.ToInt32(c.Raw, 0) : def;
    public float Float(string tag, float def = 0) => Child(tag) is { Raw.Length: >= 4 } c ? BitConverter.ToSingle(c.Raw, 0) : def;
    public bool Bool(string tag, bool def = false) => Child(tag) is { Raw.Length: >= 1 } c ? c.Raw[0] != 0 : def;
    public string Text(string tag, string def = "") => Child(tag) is { } c ? System.Text.Encoding.ASCII.GetString(c.Raw).TrimEnd('\0') : def;

    /// <summary>Reads a whole .avfx file. The file starts with the reversed AVFX tag and its size, like any chunk.</summary>
    public static AvfxChunk ParseFile(byte[] d)
    {
        var root = ReadChunk(d, 0, d.Length, out _) ?? throw new InvalidDataException("bad AVFX header");
        if (root.Tag != "AVFX") throw new InvalidDataException($"root tag is '{root.Tag}', expected AVFX");
        root.Children = TryParseChildren(root);
        return root;
    }

    /// <summary>Reads one chunk starting at <paramref name="off"/>. <paramref name="next"/> is the offset after its padding.</summary>
    static AvfxChunk? ReadChunk(byte[] d, int off, int end, out int next)
    {
        next = end;
        if (off + 8 > end) return null;
        var tag = ReadTag(d, off);
        var size = BitConverter.ToInt32(d, off + 4);
        if (size < 0 || off + 8 + size > end) return null;
        next = Math.Min(off + 8 + size + Padding(size), end);
        return new AvfxChunk { Tag = tag, Offset = off + 8, Raw = d[(off + 8)..(off + 8 + size)] };
    }

    /// <summary>Splits the content into chunks, recursively. Returns null when it doesn't split exactly (it is a leaf).</summary>
    static List<AvfxChunk>? TryParseChildren(AvfxChunk chunk)
    {
        if (LeafTags.Contains(chunk.Tag)) return null;
        var list = new List<AvfxChunk>();
        var d = chunk.Raw;
        var off = 0;
        while (off < d.Length)
        {
            var child = ReadChunk(d, off, d.Length, out var next);
            if (child == null || !IsTag(child.Tag)) return null;
            child.Offset += chunk.Offset;
            child.Children = TryParseChildren(child);
            list.Add(child);
            off = next;
        }
        return list;
    }

    /// <summary>Reads the 4 tag bytes reversed, dropping NUL bytes (as VFXEditor's ReadAvfxName does).</summary>
    static string ReadTag(byte[] d, int off)
    {
        var sb = new StringBuilder(4);
        for (var i = 3; i >= 0; i--)
            if (d[off + i] != 0) sb.Append((char)d[off + i]);
        return sb.ToString();
    }

    static bool IsTag(string tag)
    {
        if (tag.Length < 1 || tag.Length > 4) return false;
        foreach (var c in tag)
            if (!char.IsAsciiLetterOrDigit(c)) return false;
        return true;
    }
}
