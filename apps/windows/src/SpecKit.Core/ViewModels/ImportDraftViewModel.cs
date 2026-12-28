using System.Globalization;
using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

/// <summary>Import confirmation driven by state.draft. Missing values stay questions.</summary>
public sealed class ImportDraftViewModel
{
    public void Apply(JsonObject? draft)
    {
        Draft = draft;
        if (draft is null)
        {
            Name = "";
            CanConfirm = false;
            Needs = [];
            Findings = [];
            RateQuestion = "";
            ChannelQuestion = "";
            UnitText = "unit not given";
            StartTime = null;
            Channel = null;
            Channels = [];
            SampleRateHz = null;
            SampleIntervalS = null;
            TimeColumn = null;
            Unit = "";
            Gain = 1.0;
            Offset = 0.0;
            CsvHeader = "detect";
            RepairInterpolate = false;
            return;
        }
        IsTable = draft["format"]?.GetValue<string>() is "csv" or "tsv";
        Name = draft["name"]?.GetValue<string>() ?? "";
        CanConfirm = draft["can_confirm"]?.GetValue<bool>() ?? false;
        Needs = ReadStrings(draft["needs"] as JsonArray);
        Findings = FindingText.All(draft["findings"] as JsonArray);
        Channel = draft["channel"]?.GetValue<string>();
        SampleRateHz = JsonRead.Double(draft["sample_rate_hz"]);
        SampleIntervalS = JsonRead.Double(draft["sample_interval_s"]);
        TimeColumn = draft["time_column"]?.GetValue<string>();
        StartTime = draft["start_time"] as JsonObject;
        Unit = draft["unit"]?.GetValue<string>() ?? "";
        Gain = JsonRead.Double(draft["gain"]) ?? 1.0;
        Offset = JsonRead.Double(draft["offset"]) ?? 0.0;
        CsvHeader = draft["csv_header"]?.GetValue<string>() ?? "detect";
        Channels = ReadChannelNames(draft["channels"] as JsonArray);
        RateQuestion = Needs.Contains("rate")
            ? "The sample rate is not known. Enter a sample rate, a sample interval, or a time column."
            : RateKnownText();
        ChannelQuestion = Needs.Contains("channel")
            ? "This file has more than one channel. Choose the channel to analyse."
            : "";
        UnitText = string.IsNullOrWhiteSpace(Unit) ? "unit not given" : Unit;
        RepairInterpolate = HasInterpolate(draft["repairs"] as JsonArray);
    }

    public JsonObject? Draft { get; private set; }

    /// <summary>CSV or TSV: only these have a header and a time column.</summary>
    public bool IsTable { get; private set; }
    public string Name { get; private set; } = "";
    public bool CanConfirm { get; private set; }
    public IReadOnlyList<string> Needs { get; private set; } = [];
    public IReadOnlyList<string> Findings { get; private set; } = [];
    public IReadOnlyList<string> Channels { get; private set; } = [];
    public string? Channel { get; private set; }
    public double? SampleRateHz { get; private set; }
    public double? SampleIntervalS { get; private set; }
    public string? TimeColumn { get; private set; }
    public JsonObject? StartTime { get; private set; }
    public string Unit { get; private set; } = "";
    public string UnitText { get; private set; } = "unit not given";
    public double Gain { get; private set; } = 1.0;
    public double Offset { get; private set; }
    public string CsvHeader { get; private set; } = "detect";
    public string RateQuestion { get; private set; } = "";
    public string ChannelQuestion { get; private set; } = "";
    public bool RepairInterpolate { get; private set; }

    private string RateKnownText()
    {
        if (SampleRateHz is double rate)
        {
            return string.Create(CultureInfo.InvariantCulture, $"Sample rate {rate} Hz");
        }
        if (SampleIntervalS is double interval)
        {
            return string.Create(CultureInfo.InvariantCulture, $"Sample interval {interval} s");
        }
        if (!string.IsNullOrEmpty(TimeColumn))
        {
            return $"Time column {TimeColumn}";
        }
        return "";
    }

    private static bool HasInterpolate(JsonArray? repairs)
    {
        if (repairs is null)
        {
            return false;
        }
        foreach (JsonNode? node in repairs)
        {
            if (node?["kind"]?.GetValue<string>() == "interpolate_nonfinite")
            {
                return true;
            }
        }
        return false;
    }

    private static IReadOnlyList<string> ReadStrings(JsonArray? array)
    {
        if (array is null)
        {
            return [];
        }
        return array.Select(item => item?.GetValue<string>() ?? "").Where(text => text.Length > 0).ToList();
    }

    private static IReadOnlyList<string> ReadChannelNames(JsonArray? array)
    {
        if (array is null)
        {
            return [];
        }
        var names = new List<string>();
        foreach (JsonNode? node in array)
        {
            string? name = node?["name"]?.GetValue<string>();
            if (!string.IsNullOrEmpty(name))
            {
                names.Add(name);
            }
        }
        return names;
    }
}
