using System.Text.Json.Nodes;

namespace SpecKit.Core.Host;

public readonly record struct HostReply(JsonObject Json, byte[] Payload)
{
    public bool Ok => Json["ok"]?.GetValue<bool>() ?? false;

    public JsonObject? State => Json["state"] as JsonObject;
}
