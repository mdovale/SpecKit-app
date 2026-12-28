namespace SpecKit.Core.Host;

/// <summary>The host refused a command. The message is the host sentence.</summary>
public sealed class HostException : Exception
{
    public HostException(string code, string message)
        : base(message)
    {
        Code = code;
    }

    public string Code { get; }
}
