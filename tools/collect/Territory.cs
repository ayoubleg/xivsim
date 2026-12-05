using Lumina;

static class Territory
{
    public static string NormBg(string bgDir)
    {
        bgDir = bgDir.Replace('\\', '/').Trim('/');
        if (bgDir.StartsWith("bg/")) bgDir = bgDir[3..];
        var i = bgDir.IndexOf("/level", StringComparison.Ordinal);
        return i >= 0 ? bgDir[..i] : bgDir;
    }

    // Same list as XivExport/Program.cs LgbPaths.
    public static readonly string[] LgbNames = { "bg", "planmap", "planevent", "planlive", "planner", "sound", "vfx" };

    public static IEnumerable<string> LgbPaths(GameData data, string bgDir) =>
        LgbNames.Select(n => $"bg/{NormBg(bgDir)}/level/{n}.lgb").Where(data.FileExists);
}
