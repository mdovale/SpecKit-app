using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

/// <summary>View state drawn from the host. Tests run this without a window.</summary>
public sealed class SessionViewModel
{
    public ImportDraftViewModel Draft { get; } = new();
    public InspectorViewModel Inspector { get; } = new();
    public TableViewModel Table { get; } = new();
    public WarmUpViewModel WarmUp { get; } = new();

    public void ApplyState(JsonObject state)
    {
        State = state;
        Title = state["title"]?.GetValue<string>() ?? "SpecKit";
        Dirty = state["dirty"]?.GetValue<bool>() ?? false;
        Storage = state["storage"]?.GetValue<string>();
        Python = state["python"]?.GetValue<string>() ?? "";
        Draft.Apply(state["draft"] as JsonObject);
        Inspector.Apply(state["analysis"] as JsonObject);
        JsonObject? result = state["result"] as JsonObject;
        HasResult = result is not null;
        ResultCurrent = result?["current"]?.GetValue<bool>() ?? false;
        Historical = result?["historical"]?.GetValue<bool>() ?? false;
        EngineLabel = result?["engine_label"]?.GetValue<string>() ?? "";
        Notes = ReadNotes(result?["notes"] as JsonArray);
        Summary = result?["summary"]?.GetValue<string>() ?? "";
        BandLabel = result?["band_label"]?.GetValue<string>() ?? Inspector.BandLabel;
        AsdUnit = result?["asd_unit"]?.GetValue<string>() ?? "";
        PlanDigest = result?["plan_digest"]?.GetValue<string>() ?? "";
        Bins = JsonRead.Int32(result?["bins"]);
        PageDimmed = HasResult && !ResultCurrent;
        JsonObject? replay = state["replay"] as JsonObject;
        ReplayStatus = replay?["status"]?.GetValue<string>();
        SavedNotRecomputed = Historical && ReplayStatus is not "verified";
        ReplayReasons = ReadReasons(replay?["reasons"] as JsonArray);
        BackendChange = FormatBackend(replay?["backend_change"] as JsonObject);
        ComparisonText = FormatComparison(result?["comparison"] as JsonArray);
        JsonObject can = state["can"] as JsonObject ?? new JsonObject();
        CanCompute = can["compute"]?.GetValue<bool>() ?? false;
        CanExport = can["export"]?.GetValue<bool>() ?? false;
        CanSave = can["save"]?.GetValue<bool>() ?? false;
        CanExportScript = can["export_script"]?.GetValue<bool>() ?? false;
        CanRecomputeAsNew = can["recompute_as_new"]?.GetValue<bool>() ?? false;
        HasSignal = state["signal"] is JsonObject;
        SessionId = state["session_id"]?.GetValue<string>();
        PathHint = (state["signal"] as JsonObject)?["path_hint"]?.GetValue<string>();
        PageDescription = BuildDescription();
        StatusBanner = BuildBanner();
    }

    public JsonObject? State { get; private set; }
    public string Title { get; private set; } = "SpecKit";
    public bool Dirty { get; set; }
    public string? Storage { get; private set; }
    public string Python { get; private set; } = "";
    public bool HasResult { get; private set; }
    public bool ResultCurrent { get; private set; }
    public bool Historical { get; private set; }
    public bool PageDimmed { get; private set; }
    public bool SavedNotRecomputed { get; private set; }
    public string EngineLabel { get; private set; } = "";
    public IReadOnlyList<string> Notes { get; private set; } = [];
    public string Summary { get; private set; } = "";
    public string BandLabel { get; private set; } = "";
    public string AsdUnit { get; private set; } = "";
    public string PlanDigest { get; private set; } = "";
    public int Bins { get; private set; }
    public string? ReplayStatus { get; private set; }
    public IReadOnlyList<string> ReplayReasons { get; private set; } = [];
    public string BackendChange { get; private set; } = "";
    public string ComparisonText { get; private set; } = "";
    public bool CanCompute { get; private set; }
    public bool CanExport { get; private set; }
    public bool CanSave { get; private set; }
    public bool CanExportScript { get; private set; }
    public bool CanRecomputeAsNew { get; private set; }
    public string? PathHint { get; private set; }
    public string PageDescription { get; private set; } = "";
    public string StatusBanner { get; private set; } = "";
    public bool HasSignal { get; private set; }
    public string? SessionId { get; private set; }

    /// <summary>
    /// A calculation can start without a new question: there is a record, no
    /// current result, and no replay that waits for a file or a decision.
    /// </summary>
    public bool WantsCompute =>
        HasSignal && CanCompute && !ResultCurrent && ReplayStatus is (null or "ready");

    public string StorageEmbeddedHelp { get; } =
        "Embedded keeps a copy of the record inside the session, so the file is larger and opens anywhere.";

    public string StorageLinkedHelp { get; } =
        "Linked stores only the path and checksum, so the original file is needed to replay.";

    private string BuildBanner()
    {
        var parts = new List<string>();
        if (ReplayStatus == "verified")
        {
            parts.Add("The plan digest matched.");
            if (!string.IsNullOrEmpty(ComparisonText))
            {
                parts.Add(ComparisonText);
            }
        }
        else if (SavedNotRecomputed)
        {
            parts.Add("Saved result, not recomputed.");
        }
        if (ReplayStatus == "mismatch")
        {
            parts.Add("The saved session does not match this engine or source.");
            parts.AddRange(ReplayReasons);
        }
        else if (ReplayStatus == "needs_source")
        {
            parts.Add("This linked session needs the original record.");
        }
        if (!string.IsNullOrEmpty(BackendChange))
        {
            parts.Add(BackendChange);
        }
        return string.Join(" ", parts);
    }

    private string BuildDescription()
    {
        var parts = new List<string>();
        if (!string.IsNullOrEmpty(Summary))
        {
            parts.Add(Summary);
        }
        if (!string.IsNullOrEmpty(AsdUnit))
        {
            parts.Add("ASD unit " + AsdUnit);
        }
        if (!string.IsNullOrEmpty(BandLabel))
        {
            parts.Add(BandLabel);
        }
        parts.AddRange(Notes);
        if (!string.IsNullOrEmpty(EngineLabel))
        {
            parts.Add(EngineLabel);
        }
        return string.Join(". ", parts);
    }

    private static IReadOnlyList<string> ReadNotes(JsonArray? notes)
    {
        if (notes is null)
        {
            return [];
        }
        return notes.Select(node => node?.GetValue<string>() ?? "").Where(text => text.Length > 0).ToList();
    }

    private static IReadOnlyList<string> ReadReasons(JsonArray? reasons)
    {
        if (reasons is null)
        {
            return [];
        }
        var lines = new List<string>();
        foreach (JsonNode? node in reasons)
        {
            if (node is not JsonObject reason)
            {
                continue;
            }
            string message = reason["message"]?.GetValue<string>() ?? "";
            string saved = reason["saved"]?.ToString() ?? "";
            string current = reason["current"]?.ToString() ?? "";
            if (saved.Length > 0 || current.Length > 0)
            {
                lines.Add($"{message} Saved: {saved}. Current: {current}.");
            }
            else
            {
                lines.Add(message);
            }
        }
        return lines;
    }

    private static string FormatBackend(JsonObject? change)
    {
        if (change is null)
        {
            return "";
        }
        string saved = change["saved"]?.GetValue<string>() ?? "";
        string current = change["current"]?.GetValue<string>() ?? "";
        return $"The backend changed from {saved} to {current}.";
    }

    private static string FormatComparison(JsonArray? comparison)
    {
        if (comparison is null || comparison.Count == 0)
        {
            return "";
        }
        double largest = 0;
        string array = "";
        int bin = 0;
        foreach (JsonNode? node in comparison)
        {
            double error = node?["absolute_error"]?.GetValue<double>() ?? 0;
            if (error > largest)
            {
                largest = error;
                array = node?["array"]?.GetValue<string>() ?? "";
                bin = JsonRead.Int32(node?["bin"]);
            }
        }
        string size = largest.ToString(System.Globalization.CultureInfo.InvariantCulture);
        if (string.IsNullOrEmpty(array))
        {
            return $"Largest difference {size}.";
        }
        return $"Largest difference in {array} at bin {bin}: {size}.";
    }
}
