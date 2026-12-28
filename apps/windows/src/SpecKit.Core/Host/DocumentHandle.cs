using System.Runtime.InteropServices;

namespace SpecKit.Core.Host;

internal sealed class DocumentHandle : SafeHandle
{
    public DocumentHandle(ulong maxDecodedValues)
        : base(IntPtr.Zero, ownsHandle: true)
    {
        SetHandle(Native.speckit_document_new(maxDecodedValues));
        if (handle == IntPtr.Zero)
        {
            throw new InvalidOperationException("the host could not create a document");
        }
    }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.speckit_document_free(handle);
        return true;
    }
}
