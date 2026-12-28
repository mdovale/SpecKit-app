using System.Diagnostics;

namespace SpecKit.Core.Engine;

/// <summary>
/// Sample files live under LocalAppData. Names start with the process id so a
/// later start can delete leftovers without touching another running instance.
/// </summary>
public sealed class SampleStore
{
    private readonly AppPaths _paths;
    private readonly int _pid = Environment.ProcessId;

    public SampleStore(AppPaths paths)
    {
        _paths = paths;
        RemoveLeftovers();
    }

    public string Write(ReadOnlySpan<byte> payload)
    {
        string path = Path.Combine(_paths.Samples, $"{_pid}-{Guid.NewGuid():N}.f64");
        using FileStream stream = new(
            path,
            FileMode.CreateNew,
            FileAccess.Write,
            FileShare.None,
            bufferSize: 1 << 16,
            FileOptions.SequentialScan);
        stream.Write(payload);
        return path;
    }

    public void Delete(string? path)
    {
        if (string.IsNullOrEmpty(path))
        {
            return;
        }
        for (int attempt = 0; attempt < 20; attempt++)
        {
            try
            {
                if (File.Exists(path))
                {
                    File.Delete(path);
                }
                return;
            }
            catch (IOException)
            {
                Thread.Sleep(50);
            }
        }
    }

    public IReadOnlyList<string> OwnFiles()
    {
        if (!Directory.Exists(_paths.Samples))
        {
            return [];
        }
        return Directory.GetFiles(_paths.Samples, $"{_pid}-*.f64");
    }

    private void RemoveLeftovers()
    {
        if (!Directory.Exists(_paths.Samples))
        {
            return;
        }
        foreach (string path in Directory.GetFiles(_paths.Samples, "*.f64"))
        {
            string name = Path.GetFileName(path);
            int dash = name.IndexOf('-');
            if (dash <= 0 || !int.TryParse(name.AsSpan(0, dash), out int pid))
            {
                continue;
            }
            if (pid == _pid || !IsRunning(pid))
            {
                Delete(path);
            }
        }
    }

    private static bool IsRunning(int pid)
    {
        try
        {
            using Process process = Process.GetProcessById(pid);
            return !process.HasExited;
        }
        catch (ArgumentException)
        {
            return false;
        }
        catch (InvalidOperationException)
        {
            return false;
        }
    }
}
