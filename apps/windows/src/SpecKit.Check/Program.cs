using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using SpecKit.Core.Engine;
using SpecKit.Core.Host;
using SpecKit.Core.Session;

namespace SpecKit.Check;

internal static class Program
{
    private static int Main(string[] args)
    {
        try
        {
            return Run(args);
        }
        catch (HostException error)
        {
            Console.Error.WriteLine(error.Message);
            return 1;
        }
        catch (Exception error)
        {
            Console.Error.WriteLine(error.Message);
            return 1;
        }
    }

    private static int Run(string[] args)
    {
        if (args.Length == 0 || args[0] is "-h" or "--help")
        {
            Console.Error.WriteLine(
                "SpecKit.Check create|replay|export|warmup|describe|kill-engine");
            return 2;
        }
        string command = args[0];
        var parsed = Parse(args.Skip(1).ToArray());
        string runtime = AppPaths.FindRuntime(parsed.Get("--runtime"));
        var paths = new AppPaths(parsed.Get("--data"));
        using var flow = new SessionFlow(runtime, paths);
        return command switch
        {
            "create" => Create(flow, parsed),
            "replay" => Replay(flow, parsed),
            "export" => Export(flow, parsed),
            "warmup" => Warmup(flow),
            "describe" => Describe(flow),
            "kill-engine" => KillEngine(flow, parsed),
            "hold-compute" => HoldCompute(flow, parsed),
            _ => Unknown(command),
        };
    }

    private static int Create(SessionFlow flow, Args parsed)
    {
        string source = parsed.Positional(0) ?? throw new ArgumentException("create needs a source file");
        string output = parsed.Require("--out");
        string storage = parsed.Require("--storage");
        flow.StartEngine();
        flow.Create(source, output, storage, Options(parsed));
        return 0;
    }

    private static int Replay(SessionFlow flow, Args parsed)
    {
        string session = parsed.Positional(0) ?? throw new ArgumentException("replay needs a session");
        JsonObject result = flow.Replay(session, parsed.Get("--source"));
        Console.WriteLine(result.ToJsonString());
        string? status = result["status"]?.GetValue<string>();
        return status == "verified" ? 0 : 1;
    }

    private static int Export(SessionFlow flow, Args parsed)
    {
        string session = parsed.Positional(0) ?? throw new ArgumentException("export needs a session");
        string format = parsed.Require("--format");
        string output = parsed.Require("--out");
        flow.OpenSession(session);
        JsonObject replay = flow.State["replay"] as JsonObject ?? new JsonObject();
        if (replay["status"]?.GetValue<string>() == "needs_source")
        {
            string? source = parsed.Get("--source");
            if (source is null)
            {
                throw new InvalidOperationException("this linked session needs --source");
            }
            flow.ProvideSource(source);
        }
        if ((flow.State["replay"] as JsonObject)?["status"]?.GetValue<string>() == "ready")
        {
            flow.Compute();
        }
        double scale = 4.0;
        if (parsed.Get("--scale") is string scaleText)
        {
            scale = double.Parse(scaleText, CultureInfo.InvariantCulture);
        }
        File.WriteAllBytes(output, flow.Export(format, scale));
        return 0;
    }

    private static int Warmup(SessionFlow flow)
    {
        flow.StartEngine();
        var clock = System.Diagnostics.Stopwatch.StartNew();
        IReadOnlyList<(string Id, string Title, double Seconds)> steps = flow.WarmUpAll();
        var report = new JsonObject
        {
            ["total_s"] = clock.Elapsed.TotalSeconds,
            ["steps"] = new JsonArray(steps.Select(step => new JsonObject
            {
                ["id"] = step.Id,
                ["title"] = step.Title,
                ["seconds"] = step.Seconds,
            }).ToArray()),
        };
        Console.WriteLine(report.ToJsonString());
        return 0;
    }

    private static int Describe(SessionFlow flow)
    {
        JsonObject engine = flow.StartEngine();
        Console.WriteLine(engine.ToJsonString());
        return 0;
    }

    private static int KillEngine(SessionFlow flow, Args parsed)
    {
        string source = parsed.Positional(0) ?? throw new ArgumentException("kill-engine needs a source");
        flow.StartEngine();
        flow.Create(source, parsed.Require("--out"), "embedded", Options(parsed));
        JsonObject before = flow.Table();
        int? pid = flow.Engine.Pid;
        flow.Engine.Kill();
        flow.RestartEngine("the engine process was stopped");
        flow.Compute();
        JsonObject after = flow.Table();
        var report = new JsonObject
        {
            ["killed_pid"] = pid,
            ["engine_running"] = flow.Engine.IsRunning,
            ["sample_files"] = new JsonArray(flow.Paths.Samples is string folder
                ? Directory.GetFiles(folder, "*.f64").Select(path => (JsonNode)path).ToArray()
                : []),
            ["before"] = before.DeepClone(),
            ["after"] = after.DeepClone(),
            ["identical"] = TablesEqual(before, after),
        };
        Console.WriteLine(report.ToJsonString());
        return report["identical"]!.GetValue<bool>() ? 0 : 1;
    }

    private static int HoldCompute(SessionFlow flow, Args parsed)
    {
        string source = parsed.Positional(0) ?? throw new ArgumentException("hold-compute needs a source");
        flow.StartEngine();
        flow.ImportFile(source);
        var draft = new JsonObject();
        if (parsed.Get("--sample-rate-hz") is string rate)
        {
            draft["sample_rate_hz"] = double.Parse(rate, CultureInfo.InvariantCulture);
        }
        if (parsed.Get("--unit") is string unit)
        {
            draft["unit"] = unit;
        }
        if (draft.Count > 0)
        {
            flow.ConfigureImport(draft);
        }
        flow.ConfirmImport();
        Console.WriteLine(flow.Engine.Pid);
        Console.Out.Flush();
        flow.Compute();
        return 0;
    }

    private static bool TablesEqual(JsonObject left, JsonObject right)
    {
        return left.ToJsonString() == right.ToJsonString();
    }

    private static ImportOptions Options(Args parsed)
    {
        var options = new ImportOptions
        {
            Channel = parsed.Get("--channel"),
            TimeColumn = parsed.Get("--time-column"),
            CsvHeader = parsed.Get("--csv-header"),
            Unit = parsed.Get("--unit"),
        };
        if (parsed.Get("--sample-rate-hz") is string rate)
        {
            options.SampleRateHz = double.Parse(rate, CultureInfo.InvariantCulture);
        }
        if (parsed.Get("--sample-interval-s") is string interval)
        {
            options.SampleIntervalS = double.Parse(interval, CultureInfo.InvariantCulture);
        }
        if (parsed.Get("--gain") is string gain)
        {
            options.Gain = double.Parse(gain, CultureInfo.InvariantCulture);
        }
        if (parsed.Get("--offset") is string offset)
        {
            options.Offset = double.Parse(offset, CultureInfo.InvariantCulture);
        }
        if (parsed.Get("--start") is string start)
        {
            options.Start = long.Parse(start, CultureInfo.InvariantCulture);
        }
        if (parsed.Get("--stop") is string stop)
        {
            options.Stop = long.Parse(stop, CultureInfo.InvariantCulture);
        }
        string[] repairs = parsed.Many("--repair");
        if (repairs.Length > 0)
        {
            options.Repairs = new JsonArray(repairs.Select(kind =>
                (JsonNode)new JsonObject { ["kind"] = kind }).ToArray());
        }
        var settings = new JsonObject();
        PutInt(settings, "Jdes", parsed.Get("--jdes"));
        PutInt(settings, "Kdes", parsed.Get("--kdes"));
        if (parsed.Get("--win") is string win)
        {
            settings["win"] = win;
        }
        if (parsed.Get("--psll") is string psll)
        {
            settings["psll"] = double.Parse(psll, CultureInfo.InvariantCulture);
        }
        PutInt(settings, "order", parsed.Get("--order"));
        if (parsed.Get("--scheduler") is string scheduler)
        {
            settings["scheduler"] = scheduler;
        }
        if (parsed.Get("--olap") is string olap)
        {
            settings["olap"] = olap == "default"
                ? olap
                : double.Parse(olap, CultureInfo.InvariantCulture);
        }
        if (settings.Count > 0)
        {
            options.Settings = settings;
        }
        return options;
    }

    private static void PutInt(JsonObject settings, string key, string? text)
    {
        if (text is not null)
        {
            settings[key] = long.Parse(text, CultureInfo.InvariantCulture);
        }
    }

    private static int Unknown(string command)
    {
        Console.Error.WriteLine("unknown command " + command);
        return 2;
    }

    private static Args Parse(string[] args) => new(args);

    private sealed class Args
    {
        private readonly List<string> _positional = [];
        private readonly Dictionary<string, List<string>> _named = new(StringComparer.Ordinal);

        public Args(string[] args)
        {
            for (int i = 0; i < args.Length; i++)
            {
                string item = args[i];
                if (item.StartsWith("--", StringComparison.Ordinal))
                {
                    string key = item;
                    string value = i + 1 < args.Length && !args[i + 1].StartsWith("--", StringComparison.Ordinal)
                        ? args[++i]
                        : "true";
                    if (!_named.TryGetValue(key, out List<string>? list))
                    {
                        list = [];
                        _named[key] = list;
                    }
                    list.Add(value);
                }
                else
                {
                    _positional.Add(item);
                }
            }
        }

        public string? Get(string key) =>
            _named.TryGetValue(key, out List<string>? list) ? list[^1] : null;

        public string[] Many(string key) =>
            _named.TryGetValue(key, out List<string>? list) ? list.ToArray() : [];

        public string Require(string key) =>
            Get(key) ?? throw new ArgumentException("missing " + key);

        public string? Positional(int index) =>
            index < _positional.Count ? _positional[index] : null;
    }
}
