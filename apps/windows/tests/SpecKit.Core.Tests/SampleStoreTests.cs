using SpecKit.Core.Engine;
using Xunit;

namespace SpecKit.Core.Tests;

public class SampleStoreTests
{
    [Fact]
    public void Writes_and_deletes_own_sample_file()
    {
        string root = Path.Combine(Path.GetTempPath(), "speckit-store-" + Guid.NewGuid().ToString("N"));
        var paths = new AppPaths(root);
        var store = new SampleStore(paths);
        string path = store.Write(new byte[] { 1, 2, 3, 4, 5, 6, 7, 8 });
        Assert.True(File.Exists(path));
        Assert.StartsWith(Environment.ProcessId.ToString(), Path.GetFileName(path));
        store.Delete(path);
        Assert.False(File.Exists(path));
        Directory.Delete(root, recursive: true);
    }

    [Fact]
    public void Leaves_another_running_process_file()
    {
        string root = Path.Combine(Path.GetTempPath(), "speckit-store-" + Guid.NewGuid().ToString("N"));
        var paths = new AppPaths(root);
        int other = Environment.ProcessId == 4 ? 8 : 4;
        // PID 4 is System on Windows and stays running.
        string foreign = Path.Combine(paths.Samples, "4-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.f64");
        File.WriteAllBytes(foreign, [0, 1, 2, 3, 4, 5, 6, 7]);
        _ = new SampleStore(paths);
        Assert.True(File.Exists(foreign));
        File.Delete(foreign);
        Directory.Delete(root, recursive: true);
        _ = other;
    }
}
