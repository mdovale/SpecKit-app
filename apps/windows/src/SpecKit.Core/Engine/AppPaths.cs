namespace SpecKit.Core.Engine;

/// <summary>
/// Folders the app may write. The program folder stays read-only at run time.
/// </summary>
public sealed class AppPaths
{
    public AppPaths(string? root = null)
    {
        Root = root ?? Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "SpecKit");
        Cache = Path.Combine(Root, "cache");
        Matplotlib = Path.Combine(Cache, "matplotlib");
        Numba = Path.Combine(Cache, "numba");
        Samples = Path.Combine(Root, "samples");
        Directory.CreateDirectory(Matplotlib);
        Directory.CreateDirectory(Numba);
        Directory.CreateDirectory(Samples);
    }

    public string Root { get; }
    public string Cache { get; }
    public string Matplotlib { get; }
    public string Numba { get; }
    public string Samples { get; }

    public static string FindRuntime(string? hint = null)
    {
        foreach (string candidate in Candidates(hint))
        {
            string python = Path.Combine(candidate, "python.exe");
            string engine = Path.Combine(candidate, "engine", "speckit_engine.py");
            if (File.Exists(python) && File.Exists(engine))
            {
                return Path.GetFullPath(candidate);
            }
        }
        throw new DirectoryNotFoundException(
            "the bundled Python engine was not found next to the program");
    }

    public static string WheelSha256 { get; } =
        "c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a";

    private static IEnumerable<string> Candidates(string? hint)
    {
        if (!string.IsNullOrWhiteSpace(hint))
        {
            yield return hint;
        }
        string? env = Environment.GetEnvironmentVariable("SPECKIT_RUNTIME");
        if (!string.IsNullOrWhiteSpace(env))
        {
            yield return env;
        }
        string baseDir = AppContext.BaseDirectory;
        yield return Path.Combine(baseDir, "runtime");
        yield return Path.Combine(baseDir, "engine");
        yield return baseDir;
    }
}
