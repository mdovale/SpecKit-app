using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

public static class FindingText
{
    public static string Describe(JsonObject finding)
    {
        string kind = finding["kind"]?.GetValue<string>() ?? "finding";
        int count = JsonRead.Int32(finding["count"]);
        int first = JsonRead.Int32(finding["first_index"]);
        return kind switch
        {
            "nan" => $"{count} NaN value{(count == 1 ? "" : "s")}, first at sample {first}",
            "infinity" => $"{count} infinite value{(count == 1 ? "" : "s")}, first at sample {first}",
            "gaps" => $"{count} gap{(count == 1 ? "" : "s")} in the time column, first at sample {first}",
            "non_uniform_timestamps" =>
                $"{count} non-uniform time step{(count == 1 ? "" : "s")}, first at sample {first}",
            "clipping" => $"{count} clipped sample{(count == 1 ? "" : "s")}, first at sample {first}",
            _ => $"{kind}: {count}, first at sample {first}",
        };
    }

    public static IReadOnlyList<string> All(JsonArray? findings)
    {
        if (findings is null)
        {
            return [];
        }
        var lines = new List<string>();
        foreach (JsonNode? node in findings)
        {
            if (node is JsonObject finding)
            {
                lines.Add(Describe(finding));
            }
        }
        return lines;
    }
}
