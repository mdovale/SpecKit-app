using System.Globalization;
using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

public sealed class TableViewModel
{
    public void Apply(JsonObject? table)
    {
        // New lists each time: the list control ignores the same object.
        var lines = new List<TableRow>();
        var names = new List<string>();
        Rows = lines;
        Columns = names;
        if (table is null)
        {
            Summary = "";
            EngineLabel = "";
            return;
        }
        Summary = table["summary"]?.GetValue<string>() ?? "";
        EngineLabel = table["engine_label"]?.GetValue<string>() ?? "";
        JsonArray columns = table["columns"] as JsonArray ?? [];
        foreach (JsonNode? column in columns)
        {
            string name = column?["name"]?.GetValue<string>() ?? "";
            string unit = column?["unit"]?.GetValue<string>() ?? "";
            names.Add(string.IsNullOrEmpty(unit) ? name : $"{name} ({unit})");
        }
        int rows = 0;
        if (columns.Count > 0)
        {
            rows = (columns[0]?["values"] as JsonArray)?.Count ?? 0;
        }
        for (int i = 0; i < rows; i++)
        {
            var cells = new List<string>();
            foreach (JsonNode? column in columns)
            {
                JsonArray values = column?["values"] as JsonArray ?? [];
                cells.Add(Format(values[i]));
            }
            lines.Add(new TableRow(names, cells));
        }
    }

    public IReadOnlyList<string> Columns { get; private set; } = [];
    public IReadOnlyList<TableRow> Rows { get; private set; } = [];
    public string Summary { get; private set; } = "";
    public string EngineLabel { get; private set; } = "";

    public static string Format(JsonNode? value)
    {
        if (value is null || value.GetValueKind() == System.Text.Json.JsonValueKind.Null)
        {
            return "not available";
        }
        if (value.GetValueKind() == System.Text.Json.JsonValueKind.Number)
        {
            return value.GetValue<double>().ToString("G17", CultureInfo.InvariantCulture);
        }
        return value.ToString();
    }
}
