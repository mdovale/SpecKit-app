using System.Diagnostics;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace SpecKit.Core.Engine;

/// <summary>
/// Child CPython that runs engine/speckit_engine.py serve on redirected pipes.
/// One calculation at a time. Standard error is drained so it cannot block.
/// </summary>
public sealed class EngineProcess : IDisposable
{
    private readonly string _runtime;
    private readonly AppPaths _paths;
    private readonly object _gate = new();
    private readonly JobObject _job = new();
    private Process? _process;
    private Stream? _stdin;
    private Stream? _stdout;
    private Thread? _stderrThread;
    private readonly StringBuilder _stderrTail = new();
    private bool _disposed;

    public EngineProcess(string runtime, AppPaths paths)
    {
        _runtime = runtime;
        _paths = paths;
    }

    public int? Pid => _process is { HasExited: false } ? _process.Id : null;

    public bool IsRunning
    {
        get
        {
            try
            {
                return _process is { HasExited: false };
            }
            catch (InvalidOperationException)
            {
                return false;
            }
        }
    }

    public string StderrTail
    {
        get
        {
            lock (_stderrTail)
            {
                return _stderrTail.ToString();
            }
        }
    }

    public void Start()
    {
        lock (_gate)
        {
            StartLocked();
        }
    }

    public EngineReply Exchange(JsonObject request)
    {
        lock (_gate)
        {
            if (_process is null || _process.HasExited)
            {
                throw new EngineException(DeadMessage());
            }
            try
            {
                WriteFrame(_stdin!, request);
                JsonObject header = ReadHeader(_stdout!);
                byte[] arrays = ReadArrays(_stdout!, header);
                return new EngineReply(header, arrays);
            }
            catch (Exception error) when (error is IOException or EndOfStreamException or EngineException)
            {
                throw new EngineException(DeadMessage(error.Message));
            }
        }
    }

    public JsonObject Describe()
    {
        EngineReply reply = Exchange(EngineRequest("describe"));
        if (reply.Header["ok"]?.GetValue<bool>() != true)
        {
            throw new EngineException(reply.Header["error"]?.GetValue<string>() ?? "describe failed");
        }
        return reply.Header["engine"] as JsonObject
            ?? throw new EngineException("describe did not return an engine record");
    }

    public JsonArray WarmUpSteps()
    {
        EngineReply reply = Exchange(EngineRequest("warm_up_steps"));
        if (reply.Header["ok"]?.GetValue<bool>() != true)
        {
            throw new EngineException(reply.Header["error"]?.GetValue<string>() ?? "warm_up_steps failed");
        }
        return reply.Header["steps"] as JsonArray ?? [];
    }

    public void WarmUp(string step)
    {
        JsonObject request = EngineRequest("warm_up");
        request["step"] = step;
        EngineReply reply = Exchange(request);
        if (reply.Header["ok"]?.GetValue<bool>() != true)
        {
            throw new EngineException(reply.Header["error"]?.GetValue<string>() ?? "warm_up failed");
        }
    }

    public JsonObject UseNumpy()
    {
        EngineReply reply = Exchange(EngineRequest("use_numpy"));
        if (reply.Header["ok"]?.GetValue<bool>() != true)
        {
            throw new EngineException(reply.Header["error"]?.GetValue<string>() ?? "use_numpy failed");
        }
        return reply.Header["engine"] as JsonObject
            ?? throw new EngineException("use_numpy did not return an engine record");
    }

    /// <summary>Stop the process now, also when a calculation is running.</summary>
    public void Kill()
    {
        EndProcess();
        lock (_gate)
        {
            StopLocked(kill: true);
        }
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }
        _disposed = true;
        // A running calculation holds the gate. Ending the process frees it,
        // so closing the window does not wait for the result.
        EndProcess();
        lock (_gate)
        {
            StopLocked(kill: true);
        }
        _job.Dispose();
    }

    private void EndProcess()
    {
        try
        {
            _process?.Kill(entireProcessTree: true);
        }
        catch (Exception error) when (error is InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            // It had already ended.
        }
    }

    private void StartLocked()
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        StopLocked(kill: true);
        lock (_stderrTail)
        {
            _stderrTail.Clear();
        }
        string python = Path.Combine(_runtime, "python.exe");
        string script = Path.Combine(_runtime, "engine", "speckit_engine.py");
        var start = new ProcessStartInfo
        {
            FileName = python,
            WorkingDirectory = _runtime,
            UseShellExecute = false,
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            CreateNoWindow = true,
        };
        start.ArgumentList.Add("-I");
        start.ArgumentList.Add("-B");
        start.ArgumentList.Add(script);
        start.ArgumentList.Add(AppPaths.WheelSha256);
        foreach (string key in start.Environment.Keys.ToList())
        {
            if (key.StartsWith("PYTHON", StringComparison.OrdinalIgnoreCase))
            {
                start.Environment.Remove(key);
            }
        }
        start.Environment["MPLCONFIGDIR"] = _paths.Matplotlib;
        start.Environment["NUMBA_CACHE_DIR"] = _paths.Numba;
        start.Environment["PYTHONNOUSERSITE"] = "1";

        _process = Process.Start(start)
            ?? throw new EngineException("the engine process did not start");
        _job.Assign(_process.Handle);
        _stdin = _process.StandardInput.BaseStream;
        _stdout = _process.StandardOutput.BaseStream;
        _stderrThread = new Thread(DrainStderr)
        {
            IsBackground = true,
            Name = "speckit-engine-stderr",
        };
        _stderrThread.Start(_process.StandardError);
    }

    private void StopLocked(bool kill)
    {
        Process? process = _process;
        _process = null;
        try
        {
            _stdin?.Close();
        }
        catch (IOException)
        {
        }
        _stdin = null;
        _stdout = null;
        if (process is null)
        {
            return;
        }
        try
        {
            if (!process.HasExited)
            {
                if (kill || !process.WaitForExit(5000))
                {
                    process.Kill(entireProcessTree: true);
                    process.WaitForExit(5000);
                }
            }
        }
        catch (InvalidOperationException)
        {
        }
        process.Dispose();
    }

    private void DrainStderr(object? state)
    {
        if (state is not StreamReader reader)
        {
            return;
        }
        char[] buffer = new char[1024];
        try
        {
            int read;
            while ((read = reader.Read(buffer, 0, buffer.Length)) > 0)
            {
                lock (_stderrTail)
                {
                    _stderrTail.Append(buffer, 0, read);
                    if (_stderrTail.Length > 8192)
                    {
                        _stderrTail.Remove(0, _stderrTail.Length - 8192);
                    }
                }
            }
        }
        catch (IOException)
        {
        }
        catch (ObjectDisposedException)
        {
        }
    }

    private string DeadMessage(string? detail = null)
    {
        string tail = StderrTail.Trim();
        string text = "the engine process stopped";
        if (!string.IsNullOrEmpty(detail))
        {
            text += ": " + detail;
        }
        if (!string.IsNullOrEmpty(tail))
        {
            text += ". " + tail;
        }
        return text;
    }

    private static JsonObject EngineRequest(string op)
    {
        return new JsonObject
        {
            ["schema"] = "speckit-request/1",
            ["id"] = 0,
            ["op"] = op,
        };
    }

    private static void WriteFrame(Stream stdin, JsonObject request)
    {
        byte[] text = Encoding.UTF8.GetBytes(
            request.ToJsonString(new JsonSerializerOptions { WriteIndented = false }));
        Span<byte> prefix = stackalloc byte[4];
        BitConverter.TryWriteBytes(prefix, text.Length);
        if (!BitConverter.IsLittleEndian)
        {
            prefix.Reverse();
        }
        stdin.Write(prefix);
        stdin.Write(text);
        stdin.Flush();
    }

    private static JsonObject ReadHeader(Stream stdout)
    {
        byte[] prefix = ReadExact(stdout, 4);
        int size = BitConverter.ToInt32(prefix, 0);
        if (size < 0 || size > 64 * 1024 * 1024)
        {
            throw new EngineException("the engine reply length is not valid");
        }
        byte[] json = ReadExact(stdout, size);
        return JsonNode.Parse(json) as JsonObject
            ?? throw new EngineException("the engine reply is not a JSON object");
    }

    private static byte[] ReadArrays(Stream stdout, JsonObject header)
    {
        JsonArray? list = header["arrays"] as JsonArray;
        if (list is null || list.Count == 0)
        {
            return [];
        }
        int total = 0;
        foreach (JsonNode? item in list)
        {
            int count = item?[1]?.GetValue<int>() ?? 0;
            total = checked(total + count * 8);
        }
        return ReadExact(stdout, total);
    }

    private static byte[] ReadExact(Stream stream, int size)
    {
        byte[] buffer = new byte[size];
        int offset = 0;
        while (offset < size)
        {
            int read = stream.Read(buffer, offset, size - offset);
            if (read == 0)
            {
                throw new EndOfStreamException("the engine closed its output");
            }
            offset += read;
        }
        return buffer;
    }
}
