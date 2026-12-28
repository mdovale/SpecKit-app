using System.Text.Json.Nodes;
using SpecKit.Core.Engine;
using SpecKit.Core.Host;

namespace SpecKit.Core.Session;

/// <summary>
/// Same order of host and engine calls as python/speckit_session.py.
/// The document lock is released while the engine computes.
/// </summary>
public sealed class SessionFlow : IDisposable
{
    private static readonly HashSet<string> SilentReasons = new(StringComparer.Ordinal)
    {
        "stale",
        "superseded",
        "cancelled",
        "unknown",
    };

    private readonly HostDocument _document;
    private readonly EngineProcess _engine;
    private readonly SampleStore _samples;
    private readonly object _docGate = new();
    private readonly object _stateGate = new();
    private JsonObject _latest = new();
    private JsonObject? _engineRecord;
    private bool _numpyAccepted;
    private bool _disposed;

    public SessionFlow(string runtime, AppPaths paths, ulong maxDecodedValues = 0)
    {
        Paths = paths;
        Runtime = runtime;
        _document = new HostDocument(maxDecodedValues);
        _engine = new EngineProcess(runtime, paths);
        _samples = new SampleStore(paths);
    }

    public AppPaths Paths { get; }
    public string Runtime { get; }

    /// <summary>
    /// A copy of the last state the host returned. It has its own lock, so a
    /// window can read it while a long host call or a calculation runs.
    /// </summary>
    public JsonObject State
    {
        get
        {
            lock (_stateGate)
            {
                return _latest.DeepClone().AsObject();
            }
        }
    }
    public EngineProcess Engine => _engine;
    public HostDocument Document => _document;

    public JsonObject StartEngine()
    {
        _engine.Start();
        // A person's choice of the fallback holds for this app run, also after
        // the engine had to be started again.
        JsonObject engine = _numpyAccepted ? _engine.UseNumpy() : _engine.Describe();
        SetEngine(engine);
        return engine;
    }

    public void Cancel()
    {
        lock (_docGate)
        {
            try
            {
                JsonObject reply = _document.CallOk(new JsonObject { ["op"] = "cancel" });
                Remember(reply);
            }
            catch (HostException)
            {
            }
        }
    }

    public JsonObject StateNow()
    {
        lock (_docGate)
        {
            return StateNowLocked();
        }
    }

    public JsonObject ImportFile(string path, string? sessionId = null)
    {
        lock (_docGate)
        {
            return ImportFileLocked(path, sessionId);
        }
    }

    public JsonObject ConfigureImport(JsonObject fields)
    {
        lock (_docGate)
        {
            JsonObject command = fields.DeepClone() as JsonObject ?? new JsonObject();
            command["op"] = "configure_import";
            JsonObject reply = _document.CallOk(command);
            Remember(reply);
            return Snapshot();
        }
    }

    public JsonObject ConfirmImport()
    {
        lock (_docGate)
        {
            JsonObject reply = _document.CallOk(new JsonObject { ["op"] = "confirm_import" });
            Remember(reply);
            return Snapshot();
        }
    }

    public JsonObject DiscardImport()
    {
        lock (_docGate)
        {
            JsonObject reply = _document.CallOk(new JsonObject { ["op"] = "discard_import" });
            Remember(reply);
            return Snapshot();
        }
    }

    public JsonObject SetAnalysis(JsonObject fields)
    {
        lock (_docGate)
        {
            JsonObject command = fields.DeepClone() as JsonObject ?? new JsonObject();
            command["op"] = "set_analysis";
            JsonObject reply = _document.CallOk(command);
            Remember(reply);
            return Snapshot();
        }
    }

    public JsonObject Compute()
    {
        HostReply requestReply;
        JsonObject request;
        byte[] samples;
        lock (_docGate)
        {
            requestReply = _document.Call(new JsonObject { ["op"] = "compute_request" });
            if (!requestReply.Ok)
            {
                throw HostDocument.Failure(requestReply.Json);
            }
            Remember(requestReply.Json);
            request = requestReply.Json["request"] as JsonObject
                ?? throw new InvalidOperationException("compute_request did not return a request");
            samples = requestReply.Payload;
        }

        string? samplePath = null;
        EngineReply engineReply;
        try
        {
            samplePath = _samples.Write(samples);
            JsonObject engineRequest = request.DeepClone() as JsonObject ?? new JsonObject();
            engineRequest["samples_path"] = samplePath;
            engineRequest["samples_offset"] = 0;
            engineRequest["samples_count"] = samples.Length / 8;
            engineReply = _engine.Exchange(engineRequest);
        }
        finally
        {
            _samples.Delete(samplePath);
        }

        lock (_docGate)
        {
            HostReply accepted = _document.Call(
                new JsonObject
                {
                    ["op"] = "accept_reply",
                    ["reply"] = engineReply.Header.DeepClone(),
                },
                engineReply.Arrays);
            if (!accepted.Ok)
            {
                throw HostDocument.Failure(accepted.Json);
            }
            bool ok = accepted.Json["accepted"]?.GetValue<bool>() ?? false;
            string? reason = accepted.Json["reason"]?.GetValue<string>();
            Remember(accepted.Json);
            if (!ok && reason == "digest_mismatch")
            {
                return Snapshot();
            }
            if (!ok && reason is not null && SilentReasons.Contains(reason))
            {
                return Snapshot();
            }
            if (!ok)
            {
                throw new HostException("refused_reply", "the host refused the reply: " + reason);
            }
            return Snapshot();
        }
    }

    public byte[] Save(string storage, string? linkedPath)
    {
        lock (_docGate)
        {
            return SaveLocked(storage, linkedPath);
        }
    }

    public JsonObject OpenSession(string path)
    {
        lock (_docGate)
        {
            OpenSessionLocked(path);
        }
        EnsureEngine();
        return StateNow();
    }

    public JsonObject ProvideSource(string path)
    {
        lock (_docGate)
        {
            return ProvideSourceLocked(path);
        }
    }

    public JsonObject RecomputeAsNew()
    {
        lock (_docGate)
        {
            JsonObject reply = _document.CallOk(new JsonObject { ["op"] = "recompute_as_new" });
            Remember(reply);
            return Snapshot();
        }
    }

    public JsonObject Replay(string sessionPath, string? sourcePath)
    {
        OpenSession(sessionPath);
        JsonObject replay = State["replay"] as JsonObject ?? new JsonObject();
        string? status = replay["status"]?.GetValue<string>();
        if (status == "needs_source")
        {
            if (sourcePath is null)
            {
                return ReplayResult();
            }
            ProvideSource(sourcePath);
            status = (State["replay"] as JsonObject)?["status"]?.GetValue<string>();
        }
        if (status == "needs_engine")
        {
            EnsureEngine();
            StateNow();
            status = (State["replay"] as JsonObject)?["status"]?.GetValue<string>();
        }
        if (status == "ready")
        {
            Compute();
        }
        return ReplayResult();
    }

    public byte[] Page(string format, double scale)
    {
        lock (_docGate)
        {
            var command = new JsonObject
            {
                ["op"] = "page",
                ["format"] = format,
            };
            if (format == "png")
            {
                command["scale"] = scale;
            }
            HostReply reply = _document.Call(command);
            if (!reply.Ok)
            {
                throw HostDocument.Failure(reply.Json);
            }
            return reply.Payload;
        }
    }

    public byte[] Export(string format, double scale = 4.0)
    {
        lock (_docGate)
        {
            if (format == "script")
            {
                HostReply script = _document.Call(new JsonObject { ["op"] = "export_script" });
                if (!script.Ok)
                {
                    throw HostDocument.Failure(script.Json);
                }
                return script.Payload;
            }
            var command = new JsonObject
            {
                ["op"] = "export",
                ["format"] = format,
            };
            if (format == "png")
            {
                command["scale"] = scale;
            }
            HostReply reply = _document.Call(command);
            if (!reply.Ok)
            {
                throw HostDocument.Failure(reply.Json);
            }
            return reply.Payload;
        }
    }

    public JsonObject Table()
    {
        lock (_docGate)
        {
            return _document.CallOk(new JsonObject { ["op"] = "table" });
        }
    }

    public JsonObject Create(
        string sourcePath,
        string outputPath,
        string storage,
        ImportOptions options)
    {
        if (!_engine.IsRunning)
        {
            StartEngine();
        }
        ImportFile(sourcePath);
        JsonObject draft = DraftCommand(options);
        if (draft.Count > 0)
        {
            ConfigureImport(draft);
        }
        ConfirmImport();
        JsonObject analysis = AnalysisCommand(options);
        if (analysis.Count > 0)
        {
            SetAnalysis(analysis);
        }
        Compute();
        byte[] archive = Save(storage, sourcePath);
        AtomicWrite.WriteReplace(outputPath, archive);
        return StateNow();
    }

    public JsonArray WarmUpSteps()
    {
        if (!_engine.IsRunning)
        {
            StartEngine();
        }
        return _engine.WarmUpSteps();
    }

    public void WarmUp(string step)
    {
        _engine.WarmUp(step);
    }

    /// <summary>Call only after a person accepts the NumPy fallback.</summary>
    public JsonObject UseNumpy()
    {
        _numpyAccepted = true;
        if (!_engine.IsRunning)
        {
            return StartEngine();
        }
        JsonObject engine = _engine.UseNumpy();
        SetEngine(engine);
        return engine;
    }

    public IReadOnlyList<(string Id, string Title, double Seconds)> WarmUpAll(
        Action<string, string, double>? progress = null)
    {
        JsonArray steps = WarmUpSteps();
        var times = new List<(string, string, double)>();
        var clock = System.Diagnostics.Stopwatch.StartNew();
        foreach (JsonNode? node in steps)
        {
            string id = node?["id"]?.GetValue<string>() ?? "";
            string title = node?["title"]?.GetValue<string>() ?? id;
            progress?.Invoke(id, title, clock.Elapsed.TotalSeconds);
            var stepClock = System.Diagnostics.Stopwatch.StartNew();
            WarmUp(id);
            times.Add((id, title, stepClock.Elapsed.TotalSeconds));
        }
        return times;
    }

    public void RestartEngine(string? message)
    {
        foreach (string leftover in _samples.OwnFiles())
        {
            _samples.Delete(leftover);
        }
        lock (_docGate)
        {
            try
            {
                _document.CallOk(new JsonObject
                {
                    ["op"] = "engine_restarted",
                    ["message"] = message,
                });
            }
            catch (HostException)
            {
            }
        }
        _engine.Kill();
        StartEngine();
        StateNow();
    }

    public void EnsureEngine()
    {
        if (!_engine.IsRunning)
        {
            StartEngine();
            return;
        }
        // The stored record avoids a question to an engine that is computing.
        SetEngine(_engineRecord ?? _engine.Describe());
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }
        _disposed = true;
        foreach (string leftover in _samples.OwnFiles())
        {
            _samples.Delete(leftover);
        }
        _engine.Dispose();
        _document.Dispose();
    }

    private void SetEngine(JsonObject engine)
    {
        lock (_docGate)
        {
            _engineRecord = engine;
            Remember(_document.CallOk(new JsonObject
            {
                ["op"] = "set_engine",
                ["engine"] = engine.DeepClone(),
            }));
        }
    }

    private JsonObject OpenSessionLocked(string path)
    {
        byte[] bytes = File.ReadAllBytes(path);
        JsonObject reply = _document.CallOk(
            new JsonObject
            {
                ["op"] = "open",
                ["name"] = Path.GetFileName(path),
            },
            bytes);
        Remember(reply);
        return Snapshot();
    }

    private JsonObject ProvideSourceLocked(string path)
    {
        byte[] bytes = File.ReadAllBytes(path);
        JsonObject reply = _document.CallOk(
            new JsonObject
            {
                ["op"] = "provide_source",
                ["name"] = Path.GetFileName(path),
                ["path"] = path,
            },
            bytes);
        Remember(reply);
        return Snapshot();
    }

    private JsonObject ImportFileLocked(string path, string? sessionId)
    {
        byte[] bytes = File.ReadAllBytes(path);
        JsonObject reply = _document.CallOk(
            new JsonObject
            {
                ["op"] = "import",
                ["session_id"] = sessionId ?? Guid.NewGuid().ToString(),
                ["name"] = Path.GetFileName(path),
                ["path"] = path,
            },
            bytes);
        Remember(reply);
        return Snapshot();
    }

    private byte[] SaveLocked(string storage, string? linkedPath)
    {
        var command = new JsonObject
        {
            ["op"] = "save",
            ["storage"] = storage,
        };
        if (storage == "linked")
        {
            command["path"] = linkedPath;
        }
        HostReply reply = _document.Call(command);
        if (!reply.Ok)
        {
            throw HostDocument.Failure(reply.Json);
        }
        Remember(reply.Json);
        return reply.Payload;
    }

    private JsonObject StateNowLocked()
    {
        JsonObject reply = _document.CallOk(new JsonObject { ["op"] = "state" });
        Remember(reply);
        return Snapshot();
    }

    private void Remember(JsonObject reply)
    {
        if (reply["state"] is JsonObject state)
        {
            lock (_stateGate)
            {
                _latest = state.DeepClone().AsObject();
            }
        }
    }

    private JsonObject Snapshot() => State;

    private JsonObject ReplayResult()
    {
        JsonObject state = State;
        JsonObject replay = state["replay"] as JsonObject ?? new JsonObject();
        JsonObject? result = state["result"] as JsonObject;
        JsonObject? engine = result?["engine"] as JsonObject;
        return new JsonObject
        {
            ["status"] = replay["status"]?.DeepClone(),
            ["reasons"] = replay["reasons"]?.DeepClone() ?? new JsonArray(),
            ["backend_change"] = replay["backend_change"]?.DeepClone(),
            ["engine_label"] = result?["engine_label"]?.DeepClone(),
            ["plan_digest"] = result?["plan_digest"]?.DeepClone(),
            ["comparison"] = result?["comparison"]?.DeepClone(),
            ["bins"] = result?["bins"]?.DeepClone(),
            ["engine"] = engine?.DeepClone(),
        };
    }

    private static JsonObject DraftCommand(ImportOptions options)
    {
        var draft = new JsonObject();
        if (options.Channel is not null)
        {
            draft["channel"] = options.Channel;
        }
        if (options.SampleRateHz is not null)
        {
            draft["sample_rate_hz"] = options.SampleRateHz;
        }
        if (options.SampleIntervalS is not null)
        {
            draft["sample_interval_s"] = options.SampleIntervalS;
        }
        if (options.TimeColumn is not null)
        {
            draft["time_column"] = options.TimeColumn;
        }
        if (options.StartTime is not null)
        {
            draft["start_time"] = options.StartTime.DeepClone();
        }
        if (options.CsvHeader is not null)
        {
            draft["csv_header"] = options.CsvHeader;
        }
        if (options.Unit is not null)
        {
            draft["unit"] = options.Unit;
        }
        if (options.Gain is not null)
        {
            draft["gain"] = options.Gain;
        }
        if (options.Offset is not null)
        {
            draft["offset"] = options.Offset;
        }
        if (options.Repairs is not null)
        {
            draft["repairs"] = options.Repairs.DeepClone();
        }
        return draft;
    }

    private static JsonObject AnalysisCommand(ImportOptions options)
    {
        var analysis = new JsonObject();
        if (options.Start is not null)
        {
            analysis["start"] = options.Start;
        }
        if (options.Stop is not null)
        {
            analysis["stop"] = options.Stop;
        }
        if (options.Settings is not null)
        {
            analysis["settings"] = options.Settings.DeepClone();
        }
        if (options.Uncertainty is not null)
        {
            analysis["uncertainty"] = options.Uncertainty.DeepClone();
        }
        return analysis;
    }
}
