using SpecKit.Core.Session;
using SpecKit.Core.ViewModels;

namespace SpecKit.Core.Tests;

internal sealed class ScriptedScreen : IAppScreen
{
    private int _openDialogs;

    public SessionViewModel View { get; } = new();
    public int PagePixelWidth { get; set; } = 492;
    public int MaxConcurrentDialogs { get; private set; }
    public int DialogCount { get; private set; }
    public string? LastError { get; private set; }
    public bool ErrorOpen { get; private set; }
    public byte[]? LastPage { get; private set; }
    public List<string> Events { get; } = [];
    public List<string> Banners { get; } = [];
    public Queue<string?> OpenPaths { get; } = new();
    public Queue<string?> SavePaths { get; } = new();
    public Queue<string?> SourcePaths { get; } = new();
    public Queue<string?> StorageChoices { get; } = new();
    public Queue<bool> YesNo { get; } = new();
    public Queue<CloseChoice> CloseChoices { get; } = new();
    public Queue<MismatchChoice> MismatchChoices { get; } = new();
    public Queue<WarmUpFailureChoice> WarmUpChoices { get; } = new();
    public Func<ScriptedScreen, Func<string, string, Task<string?>>, Task<bool>>? ImportScript { get; set; }
    public bool WarmUpBecameVisible { get; private set; }
    public List<string> WarmUpLines { get; } = [];
    public string? ImportError { get; private set; }
    public bool CanConfirmAfterCommit { get; private set; }
    public List<string?> Refusals { get; } = [];
    public List<int> Threads { get; } = [];

    public Task<string?> PickOpenAsync() => Task.FromResult(Dequeue(OpenPaths));
    public Task<string?> PickSaveAsync(string suggestedName, string extension) => Task.FromResult(Dequeue(SavePaths));
    public Task<string?> PickSourceAsync() => Task.FromResult(Dequeue(SourcePaths));

    public async Task<bool> ShowImportAsync(Func<string, string, Task<string?>> commit, string? refusal)
    {
        EnterDialog();
        Refusals.Add(refusal);
        try
        {
            if (ImportScript is not null)
            {
                return await ImportScript(this, commit);
            }
            await CommitAndRemember(commit, ImportFields.Rate, "20");
            await CommitAndRemember(commit, ImportFields.Unit, "V");
            return View.Draft.CanConfirm;
        }
        finally
        {
            LeaveDialog();
        }
    }

    public Task<string?> AskStorageAsync()
    {
        EnterDialog();
        try
        {
            return Task.FromResult(Dequeue(StorageChoices));
        }
        finally
        {
            LeaveDialog();
        }
    }

    public Task<MismatchChoice> ShowMismatchAsync(IReadOnlyList<string> reasons, bool canRecompute)
    {
        EnterDialog();
        try
        {
            return Task.FromResult(MismatchChoices.Count > 0 ? MismatchChoices.Dequeue() : MismatchChoice.KeepSaved);
        }
        finally
        {
            LeaveDialog();
        }
    }

    public Task<bool> AskYesNoAsync(string title, string message, string yes, string no)
    {
        EnterDialog();
        try
        {
            return Task.FromResult(YesNo.Count > 0 && YesNo.Dequeue());
        }
        finally
        {
            LeaveDialog();
        }
    }

    public Task<CloseChoice> AskCloseAsync()
    {
        EnterDialog();
        try
        {
            return Task.FromResult(CloseChoices.Count > 0 ? CloseChoices.Dequeue() : CloseChoice.Cancel);
        }
        finally
        {
            LeaveDialog();
        }
    }

    public Task<WarmUpFailureChoice> AskWarmUpFailureAsync(string reason)
    {
        EnterDialog();
        try
        {
            return Task.FromResult(WarmUpChoices.Count > 0 ? WarmUpChoices.Dequeue() : WarmUpFailureChoice.Cancel);
        }
        finally
        {
            LeaveDialog();
        }
    }

    public void Refresh()
    {
        Threads.Add(Environment.CurrentManagedThreadId);
        if (View.WarmUp.Visible)
        {
            WarmUpBecameVisible = true;
            WarmUpLines.Clear();
            for (int i = 0; i < View.WarmUp.StepTitles.Count; i++)
            {
                WarmUpLines.Add(View.WarmUp.StepLine(i));
            }
        }
        Events.Add("refresh");
        if (!string.IsNullOrEmpty(View.StatusBanner))
        {
            Banners.Add(View.StatusBanner);
        }
    }

    public void ShowError(string message)
    {
        LastError = message;
        ErrorOpen = true;
        Events.Add("error:" + message);
    }

    public void ClearError()
    {
        LastError = null;
        ErrorOpen = false;
        Events.Add("clear-error");
    }

    public void SetComputing(bool computing)
    {
        Events.Add(computing ? "computing" : "idle");
    }

    public Task ShowPageAsync(byte[] png)
    {
        LastPage = png;
        Events.Add("page");
        return Task.CompletedTask;
    }

    public void ClearPage()
    {
        LastPage = null;
        Events.Add("no-page");
    }

    public async Task<string?> CommitAndRemember(
        Func<string, string, Task<string?>> commit,
        string field,
        string text)
    {
        string? error = await commit(field, text);
        ImportError = error;
        CanConfirmAfterCommit = View.Draft.CanConfirm;
        return error;
    }

    private void EnterDialog()
    {
        _openDialogs++;
        DialogCount++;
        if (_openDialogs > MaxConcurrentDialogs)
        {
            MaxConcurrentDialogs = _openDialogs;
        }
    }

    private void LeaveDialog()
    {
        _openDialogs--;
    }

    private static string? Dequeue(Queue<string?> queue)
    {
        return queue.Count > 0 ? queue.Dequeue() : null;
    }
}
