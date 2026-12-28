using System.Text.Json.Nodes;

namespace SpecKit.Core.Engine;

public readonly record struct EngineReply(JsonObject Header, byte[] Arrays);
