using SpecKit.Core.ViewModels;

namespace SpecKit.Core.Session;

public enum CloseChoice
{
    Save,
    Discard,
    Cancel,
}

public enum MismatchChoice
{
    KeepSaved,
    StartNew,
}

public enum WarmUpFailureChoice
{
    UseNumpy,
    TryAgain,
    Cancel,
}

/// <summary>
/// Screen actions the controller needs. The window implements this.
/// Tests use a scripted fake. The controller holds every decision and calls
/// these members on the thread that called the controller.
/// </summary>
public interface IAppScreen
{
    SessionViewModel View { get; }

    Task<string?> PickOpenAsync();
    Task<string?> PickSaveAsync(string suggestedName, string extension);
    Task<string?> PickSourceAsync();

    /// <summary>
    /// Show the import form. A changed field calls <paramref name="commit"/>
    /// with its name and text, which returns the refusal or null.
    /// <paramref name="refusal"/> is the reason the last confirm was refused.
    /// Return true to confirm, false to cancel.
    /// </summary>
    Task<bool> ShowImportAsync(Func<string, string, Task<string?>> commit, string? refusal);

    Task<string?> AskStorageAsync();
    Task<MismatchChoice> ShowMismatchAsync(IReadOnlyList<string> reasons, bool canRecompute);
    Task<bool> AskYesNoAsync(string title, string message, string yes, string no);
    Task<CloseChoice> AskCloseAsync();
    Task<WarmUpFailureChoice> AskWarmUpFailureAsync(string reason);

    void Refresh();
    void ShowError(string message);
    void ClearError();
    void SetComputing(bool computing);

    /// <summary>Display width of the page image, in device pixels.</summary>
    int PagePixelWidth { get; }

    Task ShowPageAsync(byte[] png);
    void ClearPage();
}
