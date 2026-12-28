using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace SpecKit.Core.Host;

/// <summary>
/// One host document. Calls stay off the interface thread and never overlap.
/// Input payloads are pinned. Reply buffers are copied once, then freed.
/// </summary>
public sealed class HostDocument : IDisposable
{
    private readonly DocumentHandle _handle;
    private readonly object _gate = new();
    private bool _disposed;

    static HostDocument()
    {
        NativeLibrary.SetDllImportResolver(typeof(Native).Assembly, Resolve);
    }

    public HostDocument(ulong maxDecodedValues = 0)
    {
        _handle = new DocumentHandle(maxDecodedValues);
    }

    public HostReply Call(JsonObject command, ReadOnlySpan<byte> payload = default)
    {
        byte[] commandBytes = Encoding.UTF8.GetBytes(
            command.ToJsonString(new JsonSerializerOptions { WriteIndented = false }));
        lock (_gate)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            return CallLocked(commandBytes, payload);
        }
    }

    public JsonObject CallOk(JsonObject command, ReadOnlySpan<byte> payload = default)
    {
        HostReply reply = Call(command, payload);
        if (!reply.Ok)
        {
            throw Failure(reply.Json);
        }
        return reply.Json;
    }

    public static HostException Failure(JsonObject json)
    {
        JsonObject? error = json["error"] as JsonObject;
        string code = error?["code"]?.GetValue<string>() ?? "error";
        string message = error?["message"]?.GetValue<string>() ?? json.ToJsonString();
        return new HostException(code, message);
    }

    public void Dispose()
    {
        // The gate waits for a call that is still using the native document.
        lock (_gate)
        {
            if (_disposed)
            {
                return;
            }
            _disposed = true;
            _handle.Dispose();
        }
    }

    private unsafe HostReply CallLocked(byte[] commandBytes, ReadOnlySpan<byte> payload)
    {
        SpeckitBuffer replyJson = default;
        SpeckitBuffer replyPayload = default;
        int status;
        fixed (byte* commandPtr = commandBytes)
        {
            if (payload.IsEmpty)
            {
                status = Native.speckit_document_call(
                    _handle.DangerousGetHandle(),
                    commandPtr,
                    (nuint)commandBytes.Length,
                    null,
                    0,
                    out replyJson,
                    out replyPayload);
            }
            else
            {
                fixed (byte* payloadPtr = payload)
                {
                    status = Native.speckit_document_call(
                        _handle.DangerousGetHandle(),
                        commandPtr,
                        (nuint)commandBytes.Length,
                        payloadPtr,
                        (nuint)payload.Length,
                        out replyJson,
                        out replyPayload);
                }
            }
        }

        try
        {
            if (status == 2)
            {
                throw new InvalidOperationException(
                    "the host rejected the command pointer or the text was not UTF-8");
            }
            byte[] jsonBytes = Copy(replyJson);
            byte[] payloadBytes = Copy(replyPayload);
            JsonObject json = JsonNode.Parse(jsonBytes) as JsonObject
                ?? throw new InvalidOperationException("the host reply is not a JSON object");
            return new HostReply(json, payloadBytes);
        }
        finally
        {
            Native.speckit_buffer_free(replyJson);
            Native.speckit_buffer_free(replyPayload);
        }
    }

    private static byte[] Copy(SpeckitBuffer buffer)
    {
        if (buffer.data == IntPtr.Zero || buffer.len == 0)
        {
            return [];
        }
        int length = checked((int)buffer.len);
        byte[] copy = new byte[length];
        Marshal.Copy(buffer.data, copy, 0, length);
        return copy;
    }

    private static IntPtr Resolve(string name, System.Reflection.Assembly assembly, DllImportSearchPath? path)
    {
        if (!string.Equals(name, Native.Library, StringComparison.Ordinal))
        {
            return IntPtr.Zero;
        }
        string? explicitPath = Environment.GetEnvironmentVariable("SPECKIT_HOST_DLL");
        if (!string.IsNullOrEmpty(explicitPath) && File.Exists(explicitPath))
        {
            return NativeLibrary.Load(explicitPath);
        }
        string beside = Path.Combine(AppContext.BaseDirectory, "speckit_host_c.dll");
        if (File.Exists(beside))
        {
            return NativeLibrary.Load(beside);
        }
        return IntPtr.Zero;
    }
}
