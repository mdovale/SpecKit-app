using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace SpecKit.Core.ViewModels;

internal static class JsonRead
{
    public static long Int64(JsonNode? node, long fallback = 0)
    {
        if (node is null || node.GetValueKind() == JsonValueKind.Null)
        {
            return fallback;
        }
        if (node is JsonValue value)
        {
            if (value.TryGetValue(out long asLong))
            {
                return asLong;
            }
            if (value.TryGetValue(out int asInt))
            {
                return asInt;
            }
            if (value.TryGetValue(out double asDouble))
            {
                return (long)asDouble;
            }
        }
        return long.TryParse(node.ToString(), NumberStyles.Integer, CultureInfo.InvariantCulture, out long parsed)
            ? parsed
            : fallback;
    }

    public static int Int32(JsonNode? node, int fallback = 0)
    {
        return (int)Int64(node, fallback);
    }

    public static double? Double(JsonNode? node)
    {
        if (node is null || node.GetValueKind() == JsonValueKind.Null)
        {
            return null;
        }
        if (node is JsonValue value)
        {
            if (value.TryGetValue(out double asDouble))
            {
                return asDouble;
            }
            if (value.TryGetValue(out long asLong))
            {
                return asLong;
            }
            if (value.TryGetValue(out int asInt))
            {
                return asInt;
            }
        }
        return double.TryParse(node.ToString(), NumberStyles.Float, CultureInfo.InvariantCulture, out double parsed)
            ? parsed
            : null;
    }
}
