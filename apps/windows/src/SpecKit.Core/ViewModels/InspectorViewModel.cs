using System.Globalization;
using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

/// <summary>
/// The analysis settings of the open session as text, and the command that
/// a set of edited texts means. Edits are sent on Apply.
/// </summary>
public sealed class InspectorViewModel
{
    public const string Start = "start";
    public const string Stop = "stop";
    public const string Kind = "kind";
    public const string SigmaField = "sigma";

    public static readonly IReadOnlyList<string> Settings =
        ["Jdes", "Kdes", "win", "psll", "order", "olap", "scheduler"];

    private readonly Dictionary<string, string> _applied = new(StringComparer.Ordinal);

    public string UncertaintyKind => Value(Kind);
    public string Sigma => Value(SigmaField);
    public string BandLabel => $"±{Sigma} sigma {UncertaintyKind} width";

    public void Apply(JsonObject? analysis)
    {
        _applied.Clear();
        if (analysis is null)
        {
            return;
        }
        _applied[Start] = Text(analysis["start"]);
        _applied[Stop] = Text(analysis["stop"]);
        JsonObject? settings = analysis["settings"] as JsonObject;
        foreach (string name in Settings)
        {
            _applied[name] = Text(settings?[name]);
        }
        JsonObject? uncertainty = analysis["uncertainty"] as JsonObject;
        _applied[Kind] = Text(uncertainty?["kind"]);
        _applied[SigmaField] = Text(uncertainty?["sigma"]);
    }

    public string Value(string field)
    {
        return _applied.TryGetValue(field, out string? text) ? text : "";
    }

    /// <summary>
    /// The set_analysis fields for every text that differs from the session,
    /// or null when nothing differs or a text is refused.
    /// </summary>
    public JsonObject? Command(IReadOnlyDictionary<string, string> texts, out string? error)
    {
        var command = new JsonObject();
        var settings = new JsonObject();
        var errors = new List<string>();
        foreach ((string field, string raw) in texts)
        {
            string text = raw.Trim();
            if (text == Value(field))
            {
                continue;
            }
            switch (field)
            {
                case Start:
                case Stop:
                    PutWhole(command, field, text, errors, field == Start ? "Start sample" : "Stop sample");
                    break;
                case "Jdes":
                case "Kdes":
                case "order":
                    PutWhole(settings, field, text, errors, field);
                    break;
                case "olap" when text == "default":
                    settings[field] = text;
                    break;
                case "psll":
                case "olap":
                    if (double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture, out double number)
                        && double.IsFinite(number))
                    {
                        settings[field] = number;
                    }
                    else
                    {
                        errors.Add(field + " must be a number.");
                    }
                    break;
                case "win":
                case "scheduler":
                    if (text.Length == 0)
                    {
                        errors.Add(field + " must not be empty.");
                    }
                    else
                    {
                        settings[field] = text;
                    }
                    break;
                case Kind:
                case SigmaField:
                    command["uncertainty"] = new JsonObject
                    {
                        ["kind"] = texts.GetValueOrDefault(Kind, UncertaintyKind),
                        ["sigma"] = int.Parse(
                            texts.GetValueOrDefault(SigmaField, Sigma), CultureInfo.InvariantCulture),
                    };
                    break;
                default:
                    throw new ArgumentException("unknown analysis field " + field);
            }
        }
        if (settings.Count > 0)
        {
            command["settings"] = settings;
        }
        error = errors.Count > 0 ? string.Join(" ", errors) : null;
        return error is null && command.Count > 0 ? command : null;
    }

    private static void PutWhole(JsonObject target, string field, string text, List<string> errors, string label)
    {
        if (long.TryParse(text, NumberStyles.AllowLeadingSign, CultureInfo.InvariantCulture, out long value))
        {
            target[field] = value;
        }
        else
        {
            errors.Add(label + " must be a whole number.");
        }
    }

    private static string Text(JsonNode? node)
    {
        return node?.ToString() ?? "";
    }
}
