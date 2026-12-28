using System.Runtime.InteropServices;

namespace SpecKit.Core.Host;

/// <summary>
/// C interface declared in crates/capi/include/speckit_host.h.
/// One document is used from one thread at a time.
/// </summary>
internal static partial class Native
{
    internal const string Library = "speckit_host_c";

    [LibraryImport(Library)]
    internal static partial IntPtr speckit_document_new(ulong max_decoded_values);

    [LibraryImport(Library)]
    internal static partial void speckit_document_free(IntPtr document);

    [LibraryImport(Library)]
    internal static unsafe partial int speckit_document_call(
        IntPtr document,
        byte* command,
        nuint command_len,
        byte* payload,
        nuint payload_len,
        out SpeckitBuffer reply_json,
        out SpeckitBuffer reply_payload);

    [LibraryImport(Library)]
    internal static partial void speckit_buffer_free(SpeckitBuffer buffer);
}

[StructLayout(LayoutKind.Sequential)]
internal struct SpeckitBuffer
{
    public IntPtr data;
    public nuint len;
}
