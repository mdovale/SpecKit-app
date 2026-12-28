namespace SpecKit.Core.Session;

/// <summary>
/// Write beside the target, then replace it. A failed write leaves the
/// previous file in place.
/// </summary>
public static class AtomicWrite
{
    public static void WriteReplace(string target, byte[] bytes)
    {
        string full = Path.GetFullPath(target);
        string? directory = Path.GetDirectoryName(full);
        if (string.IsNullOrEmpty(directory))
        {
            throw new IOException("the destination path has no folder");
        }
        Directory.CreateDirectory(directory);
        string temp = Path.Combine(
            directory,
            Path.GetFileName(full) + ".tmp-" + Guid.NewGuid().ToString("N"));
        try
        {
            File.WriteAllBytes(temp, bytes);
            if (File.Exists(full))
            {
                File.Replace(temp, full, destinationBackupFileName: null);
            }
            else
            {
                File.Move(temp, full);
            }
        }
        catch
        {
            try
            {
                if (File.Exists(temp))
                {
                    File.Delete(temp);
                }
            }
            catch (IOException)
            {
            }
            throw;
        }
    }
}
