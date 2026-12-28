using System.Text.Json.Nodes;

namespace SpecKit.Core.Session;

public sealed class ImportOptions
{
    public string? Channel { get; set; }
    public double? SampleRateHz { get; set; }
    public double? SampleIntervalS { get; set; }
    public string? TimeColumn { get; set; }
    public JsonObject? StartTime { get; set; }
    public string? CsvHeader { get; set; }
    public string? Unit { get; set; }
    public double? Gain { get; set; }
    public double? Offset { get; set; }
    public JsonArray? Repairs { get; set; }
    public long? Start { get; set; }
    public long? Stop { get; set; }
    public JsonObject? Settings { get; set; }
    public JsonObject? Uncertainty { get; set; }
}
