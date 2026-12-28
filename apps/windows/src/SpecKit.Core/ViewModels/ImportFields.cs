using System.Globalization;
using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

/// <summary>
/// Text of the import form, and the command that a changed text means.
/// Text equal to the draft is not a change, so a control that reports its
/// own loaded value sends nothing.
/// </summary>
public static class ImportFields
{
    public const string Channel = "channel";
    public const string Rate = "sample_rate_hz";
    public const string Interval = "sample_interval_s";
    public const string TimeColumn = "time_column";
    public const string StartTime = "start_time";
    public const string Header = "csv_header";
    public const string Unit = "unit";
    public const string Gain = "gain";
    public const string Offset = "offset";
    public const string Repairs = "repairs";
    public const string Interpolate = "interpolate_nonfinite";

    public static string Text(ImportDraftViewModel draft, string field)
    {
        return field switch
        {
            Channel => draft.Channel ?? "",
            Rate => Number(draft.SampleRateHz),
            Interval => Number(draft.SampleIntervalS),
            TimeColumn => draft.TimeColumn ?? "",
            StartTime => Start(draft.StartTime),
            Header => draft.CsvHeader,
            Unit => draft.Unit,
            Gain => Number(draft.Gain),
            Offset => Number(draft.Offset),
            Repairs => draft.RepairInterpolate ? Interpolate : "",
            _ => throw new ArgumentException("unknown import field " + field),
        };
    }

    /// <summary>
    /// The fields to send, or null when nothing changed or the text is refused.
    /// </summary>
    public static JsonObject? Command(ImportDraftViewModel draft, string field, string text, out string? error)
    {
        error = null;
        string value = text.Trim();
        string shown = Text(draft, field);
        if (value == shown)
        {
            return null;
        }
        switch (field)
        {
            case Rate:
            case Interval:
            {
                string other = field == Rate ? Interval : Rate;
                if (value.Length == 0)
                {
                    return new JsonObject { [field] = null, [other] = null };
                }
                if (!TryNumber(value, out double number))
                {
                    error = (field == Rate ? "Sample rate" : "Sample interval") + " must be a number.";
                    return null;
                }
                if (Number(number) == shown)
                {
                    return null;
                }
                return new JsonObject { [field] = number, [other] = null, [TimeColumn] = null };
            }
            case Gain:
            case Offset:
            {
                if (!TryNumber(value, out double number))
                {
                    error = (field == Gain ? "Gain" : "Offset") + " must be a number.";
                    return null;
                }
                return Number(number) == shown ? null : new JsonObject { [field] = number };
            }
            case StartTime:
                return StartCommand(value, shown, out error);
            case TimeColumn:
                return new JsonObject
                {
                    [TimeColumn] = value.Length == 0 ? null : value,
                    [Rate] = null,
                    [Interval] = null,
                    [StartTime] = null,
                };
            case Channel:
                return new JsonObject { [Channel] = value.Length == 0 ? null : value };
            case Repairs:
                return new JsonObject
                {
                    [Repairs] = value.Length == 0
                        ? new JsonArray()
                        : new JsonArray(new JsonObject { ["kind"] = value }),
                };
            default:
                return new JsonObject { [field] = value };
        }
    }

    private static JsonObject? StartCommand(string value, string shown, out string? error)
    {
        error = null;
        if (value.Length == 0)
        {
            return new JsonObject { [StartTime] = null };
        }
        if (TryNumber(value, out double seconds))
        {
            return Number(seconds) == shown
                ? null
                : new JsonObject { [StartTime] = new JsonObject { ["kind"] = "seconds", ["value"] = seconds } };
        }
        if (value.Contains('T') || value.Contains(':'))
        {
            return new JsonObject { [StartTime] = new JsonObject { ["kind"] = "timestamp", ["value"] = value } };
        }
        error = "Start time must be seconds or an RFC 3339 time.";
        return null;
    }

    private static string Start(JsonObject? start)
    {
        if (start is null)
        {
            return "";
        }
        return start["kind"]?.GetValue<string>() == "timestamp"
            ? start["value"]?.GetValue<string>() ?? ""
            : Number(JsonRead.Double(start["value"]));
    }

    private static string Number(double? value)
    {
        return value?.ToString("R", CultureInfo.InvariantCulture) ?? "";
    }

    private static bool TryNumber(string text, out double value)
    {
        return double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture, out value)
            && double.IsFinite(value);
    }
}
