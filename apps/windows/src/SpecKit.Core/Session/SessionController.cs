using System.Diagnostics;
using System.Text.Json.Nodes;
using SpecKit.Core.Engine;
using SpecKit.Core.Host;
using SpecKit.Core.ViewModels;

namespace SpecKit.Core.Session;

/// <summary>
/// Owns open, import, replay, compute, save, export, start-up, engine loss
/// and close. The screen only asks and draws.
/// </summary>
/// <remarks>
/// Every method is called on the interface thread. Host and engine calls run
/// on the thread pool, and each await returns to the interface thread, so the
/// view and the fields here are only touched from one thread.
/// </remarks>
public sealed class SessionController : IDisposable
{
    public const double PageWidthPt = 246.0;
    public const double PageHeightPt = 180.0;

    private readonly IAppScreen _screen;
    private readonly AppPaths _paths;
    private readonly string? _runtimeHint;
    private SessionFlow? _flow;
    private bool _started;
    private bool _opening;
    private string? _sessionPath;
    private string? _importedPath;
    private string? _pendingOpen;
    private bool _computeWanted;
    private bool _writeFailed;
    private bool _pageWanted;
    private Task _pageLoop = Task.CompletedTask;
    private bool _disposed;

    public SessionController(IAppScreen screen, AppPaths paths, string? runtimeHint = null, string? pendingOpen = null)
    {
        _screen = screen;
        _paths = paths;
        _runtimeHint = runtimeHint;
        _pendingOpen = pendingOpen;
    }

    public SessionFlow? Flow => _flow;
    public SessionViewModel View => _screen.View;
    public string? SessionPath => _sessionPath;
    public string? ImportedPath => _importedPath;
    public bool Unsaved => View.Dirty || _writeFailed;
    public int EngineRestartCount { get; private set; }
    public bool ComputeRunning { get; private set; }

    public async Task StartAsync()
    {
        await GuardAsync(async () =>
        {
            string runtime = AppPaths.FindRuntime(_runtimeHint);
            View.WarmUp.Start(["Start the engine"]);
            using var stop = new CancellationTokenSource();
            Task clock = TickAsync(stop.Token);
            try
            {
                _flow = await Task.Run(() => new SessionFlow(runtime, _paths));
                await Task.Run(() => _flow.StartEngine());
                await WarmUpAsync();
            }
            finally
            {
                stop.Cancel();
                await clock;
                View.WarmUp.Visible = false;
                _screen.Refresh();
            }
        });
        _started = _flow is not null;
        ApplySnapshot();
        if (_pendingOpen is string path)
        {
            _pendingOpen = null;
            await OpenPathAsync(path);
        }
    }

    public async Task OpenFromPickerAsync()
    {
        if (await _screen.PickOpenAsync() is string path)
        {
            await OpenPathAsync(path);
        }
    }

    public async Task OpenPathAsync(string path)
    {
        if (!_started)
        {
            // The engine is still starting. The file opens when it is ready.
            _pendingOpen = path;
            return;
        }
        if (_opening)
        {
            return;
        }
        _opening = true;
        bool compute = false;
        try
        {
            if (Unsaved && !await _screen.AskYesNoAsync(
                "Unsaved changes",
                "This session has unsaved changes. Open another file anyway?",
                "Open",
                "Cancel"))
            {
                return;
            }
            _screen.ClearError();
            await GuardAsync(async () =>
            {
                if (path.EndsWith(".speckitsession", StringComparison.OrdinalIgnoreCase))
                {
                    compute = await OpenSessionAsync(path);
                }
                else
                {
                    compute = await ImportAsync(path);
                }
            });
            ApplySnapshot();
        }
        finally
        {
            _opening = false;
        }
        if (compute)
        {
            await RequestComputeAsync();
        }
    }

    /// <summary>
    /// Send the texts that differ from the session, then compute. Returns the
    /// refusal of a text that is not a number, or null.
    /// </summary>
    public async Task<string?> ApplyInspectorAsync(IReadOnlyDictionary<string, string> texts)
    {
        if (_flow is null || !View.HasSignal)
        {
            return null;
        }
        JsonObject? command = View.Inspector.Command(texts, out string? error);
        if (error is not null)
        {
            _screen.ShowError(error);
            return error;
        }
        if (command is null)
        {
            // Nothing changed, so a verified replay stays verified.
            if (View.WantsCompute)
            {
                await RequestComputeAsync();
            }
            return null;
        }
        await ApplyAnalysisAsync(command);
        return null;
    }

    public async Task ApplyAnalysisAsync(JsonObject analysis)
    {
        if (_flow is null)
        {
            return;
        }
        await GuardAsync(async () =>
        {
            _screen.ClearError();
            await Task.Run(() => _flow.SetAnalysis(analysis));
            ApplySnapshot();
            if (View.WantsCompute)
            {
                await RequestComputeAsync();
            }
        });
    }

    public async Task SaveAsync(bool saveAs)
    {
        if (_flow is null || !View.CanSave)
        {
            return;
        }
        string? storage = (saveAs ? null : View.Storage) ?? await _screen.AskStorageAsync();
        if (storage is null)
        {
            return;
        }
        string? path = saveAs || _sessionPath is null
            ? await _screen.PickSaveAsync(SuggestedName(), ".speckitsession")
            : _sessionPath;
        if (path is null)
        {
            return;
        }
        if (SamePath(path, _importedPath) || SamePath(path, View.PathHint))
        {
            _screen.ShowError("Choose another name. This file is the original record.");
            return;
        }
        await GuardAsync(async () =>
        {
            string? linked = null;
            if (storage == "linked")
            {
                linked = await ResolveLinkedPathAsync();
                if (linked is null)
                {
                    return;
                }
            }
            byte[] archive = await Task.Run(() => _flow.Save(storage, linked));
            try
            {
                await Task.Run(() => AtomicWrite.WriteReplace(path, archive));
                _writeFailed = false;
                _sessionPath = path;
                _screen.ClearError();
            }
            catch (Exception writeError)
            {
                _writeFailed = true;
                _screen.ShowError(
                    "The session file was not written. " + writeError.Message
                    + " The session is still unsaved.");
            }
            ApplySnapshot();
        });
    }

    public async Task ExportAsync(string format)
    {
        bool allowed = format == "script" ? View.CanExportScript : View.CanExport;
        if (_flow is null || !allowed)
        {
            return;
        }
        string extension = format == "script" ? ".py" : "." + format;
        string? path = await _screen.PickSaveAsync(SuggestedName(), extension);
        if (path is null)
        {
            return;
        }
        await GuardAsync(async () =>
        {
            await Task.Run(() => AtomicWrite.WriteReplace(path, _flow.Export(format, 4.0)));
            _screen.ClearError();
        });
    }

    public async Task StartNewAnalysisAsync()
    {
        if (_flow is null || !View.CanRecomputeAsNew)
        {
            return;
        }
        await GuardAsync(async () =>
        {
            await Task.Run(() => _flow.RecomputeAsNew());
            ApplySnapshot();
            await RequestComputeAsync();
        });
    }

    /// <summary>Ask for the record of a linked session again.</summary>
    public async Task ChooseSourceAsync()
    {
        if (_flow is null || View.ReplayStatus != "needs_source")
        {
            return;
        }
        await GuardAsync(async () =>
        {
            if (await PickAndProvideSourceAsync() is not null)
            {
                _screen.ClearError();
                if (await PrepareReplayAsync())
                {
                    await RequestComputeAsync();
                }
            }
        });
    }

    public async Task<CloseChoice> RequestCloseAsync()
    {
        if (!Unsaved)
        {
            return CloseChoice.Discard;
        }
        CloseChoice choice = await _screen.AskCloseAsync();
        if (choice == CloseChoice.Save)
        {
            await SaveAsync(false);
            if (Unsaved)
            {
                return CloseChoice.Cancel;
            }
        }
        return choice;
    }

    public void RequestPage()
    {
        _pageWanted = true;
        if (_pageLoop.IsCompleted)
        {
            _pageLoop = LoadPagesAsync();
        }
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }
        _disposed = true;
        _flow?.Dispose();
    }

    private async Task WarmUpAsync()
    {
        JsonArray steps = await Task.Run(() => _flow!.WarmUpSteps());
        string[] ids = steps.Select(step => step?["id"]?.GetValue<string>() ?? "").ToArray();
        string[] titles = steps.Select(step => step?["title"]?.GetValue<string>() ?? "").ToArray();
        int started = View.WarmUp.StepTitles.Count;
        View.WarmUp.StepTitles.AddRange(titles);
        for (int i = 0; i < ids.Length; i++)
        {
            View.WarmUp.CurrentTitle = titles[i];
            View.WarmUp.RunningIndex = started + i;
            View.WarmUp.Failure = null;
            _screen.Refresh();
            string step = ids[i];
            try
            {
                await Task.Run(() => _flow!.WarmUp(step));
            }
            catch (Exception error) when (!_disposed)
            {
                View.WarmUp.Failure = error.Message;
                _screen.Refresh();
                WarmUpFailureChoice choice = await _screen.AskWarmUpFailureAsync(error.Message);
                if (choice == WarmUpFailureChoice.UseNumpy)
                {
                    await Task.Run(() => _flow!.UseNumpy());
                    break;
                }
                if (choice == WarmUpFailureChoice.TryAgain)
                {
                    await Task.Run(() => _flow!.EnsureEngine());
                    i--;
                    continue;
                }
                _screen.ShowError(error.Message);
                break;
            }
        }
    }

    private async Task TickAsync(CancellationToken stop)
    {
        var clock = Stopwatch.StartNew();
        while (!stop.IsCancellationRequested)
        {
            try
            {
                await Task.Delay(100, stop);
            }
            catch (OperationCanceledException)
            {
                return;
            }
            double elapsed = clock.Elapsed.TotalSeconds;
            View.WarmUp.Tick(View.WarmUp.CurrentTitle, elapsed, elapsed > 0.5);
            _screen.Refresh();
        }
    }

    /// <summary>Returns true when the new record should be computed.</summary>
    private async Task<bool> ImportAsync(string path)
    {
        await Task.Run(() => _flow!.ImportFile(path));
        string? refusal = null;
        while (true)
        {
            ApplySnapshot();
            if (!await _screen.ShowImportAsync(CommitImportFieldAsync, refusal))
            {
                await Task.Run(() => _flow!.DiscardImport());
                return false;
            }
            try
            {
                await Task.Run(() => _flow!.ConfirmImport());
            }
            catch (HostException error)
            {
                refusal = error.Message;
                continue;
            }
            // Only now does the new record replace the open session.
            _importedPath = path;
            _sessionPath = null;
            _writeFailed = false;
            return true;
        }
    }

    private async Task<string?> CommitImportFieldAsync(string field, string text)
    {
        JsonObject? command = ImportFields.Command(View.Draft, field, text, out string? error);
        if (command is null)
        {
            return error;
        }
        try
        {
            await Task.Run(() => _flow!.ConfigureImport(command));
            ApplySnapshot();
            return null;
        }
        catch (HostException refused)
        {
            return refused.Message;
        }
    }

    /// <summary>Returns true when the session should be computed.</summary>
    private async Task<bool> OpenSessionAsync(string path)
    {
        await Task.Run(() => _flow!.OpenSession(path));
        _importedPath = null;
        _sessionPath = path;
        _writeFailed = false;
        ApplySnapshot();
        if (View.HasResult)
        {
            // The saved page is drawn before the replay starts.
            RequestPage();
            await _pageLoop;
        }
        return await PrepareReplayAsync();
    }

    /// <summary>
    /// Find the source, or settle a mismatch. Returns true when a calculation
    /// should follow.
    /// </summary>
    private async Task<bool> PrepareReplayAsync()
    {
        if (View.ReplayStatus == "needs_source" && !await ProvideLinkedSourceAsync())
        {
            return false;
        }
        if (View.ReplayStatus == "mismatch")
        {
            await AskAboutMismatchAsync();
        }
        return View.WantsCompute;
    }

    private async Task AskAboutMismatchAsync()
    {
        MismatchChoice choice = await _screen.ShowMismatchAsync(View.ReplayReasons, View.CanRecomputeAsNew);
        if (choice == MismatchChoice.StartNew && View.CanRecomputeAsNew)
        {
            await Task.Run(() => _flow!.RecomputeAsNew());
            ApplySnapshot();
        }
    }

    private async Task<bool> ProvideLinkedSourceAsync()
    {
        string? hint = View.PathHint;
        if (!string.IsNullOrEmpty(hint) && File.Exists(hint))
        {
            try
            {
                await ProvideSourceAsync(hint);
                return true;
            }
            catch (Exception error) when (error is HostException or IOException or UnauthorizedAccessException)
            {
                _screen.ShowError(hint + ": " + error.Message);
            }
        }
        else if (!string.IsNullOrEmpty(hint))
        {
            _screen.ShowError("The stored path is not on this computer: " + hint);
        }
        else
        {
            _screen.ShowError("This linked session needs the original record.");
        }
        return await PickAndProvideSourceAsync() is not null;
    }

    private async Task<string?> PickAndProvideSourceAsync()
    {
        string? picked = await _screen.PickSourceAsync();
        if (picked is not null)
        {
            await ProvideSourceAsync(picked);
        }
        return picked;
    }

    private async Task ProvideSourceAsync(string path)
    {
        await Task.Run(() => _flow!.ProvideSource(path));
        // The host accepted the checksum, so this path may be linked again.
        _importedPath = path;
        ApplySnapshot();
    }

    private async Task<string?> ResolveLinkedPathAsync()
    {
        foreach (string? known in new[] { _importedPath, View.PathHint })
        {
            if (!string.IsNullOrEmpty(known) && File.Exists(known))
            {
                return known;
            }
        }
        bool choose = await _screen.AskYesNoAsync(
            "Choose the original record",
            "A linked session stores where the original record is. This session has only a copy of it.",
            "Choose file",
            "Cancel");
        return choose ? await PickAndProvideSourceAsync() : null;
    }

    /// <summary>
    /// Compute until the result matches the settings. A request made while a
    /// calculation runs is taken up when that calculation ends.
    /// </summary>
    private async Task RequestComputeAsync()
    {
        _computeWanted = true;
        if (ComputeRunning)
        {
            return;
        }
        ComputeRunning = true;
        _screen.SetComputing(true);
        try
        {
            while (_computeWanted && !_disposed)
            {
                _computeWanted = false;
                bool replaying = View.ReplayStatus == "ready";
                try
                {
                    await Task.Run(() => _flow!.Compute());
                }
                catch (EngineException error) when (!_disposed)
                {
                    bool again = await RecoverEngineAsync(error.Message);
                    _computeWanted |= again;
                    continue;
                }
                ApplySnapshot();
                if (View.ResultCurrent)
                {
                    _screen.ClearError();
                }
                if (View.HasResult)
                {
                    RequestPage();
                }
                if (replaying && !_opening && View.ReplayStatus == "mismatch")
                {
                    // The engine rebuilt a different plan than the saved one.
                    await AskAboutMismatchAsync();
                }
                _computeWanted |= View.WantsCompute;
            }
        }
        catch (Exception error) when (!_disposed)
        {
            // A refused calculation does not run again until something changes.
            _computeWanted = false;
            _screen.ShowError(error.Message);
        }
        catch (Exception) when (_disposed)
        {
        }
        finally
        {
            ComputeRunning = false;
            _screen.SetComputing(false);
            ApplySnapshot();
        }
    }

    private async Task<bool> RecoverEngineAsync(string message)
    {
        _screen.ShowError(message);
        EngineRestartCount++;
        await Task.Run(() => _flow!.RestartEngine(message));
        ApplySnapshot();
        return await _screen.AskYesNoAsync("Engine stopped", message, "Compute again", "Keep session");
    }

    private async Task LoadPagesAsync()
    {
        while (_pageWanted && !_disposed)
        {
            _pageWanted = false;
            double scale = Math.Max(_screen.PagePixelWidth, 1) / PageWidthPt;
            try
            {
                JsonObject table = await Task.Run(() => _flow!.Table());
                View.Table.Apply(table);
                byte[] png = await Task.Run(() => _flow!.Page("png", scale));
                if (!_pageWanted)
                {
                    await _screen.ShowPageAsync(png);
                }
            }
            catch (Exception) when (_disposed)
            {
                return;
            }
            catch (HostException)
            {
                // The reason is in the result notes. The table stays.
                _screen.ClearPage();
            }
            catch (Exception error)
            {
                _screen.ClearPage();
                _screen.ShowError(error.Message);
            }
            _screen.Refresh();
        }
    }

    private async Task GuardAsync(Func<Task> work)
    {
        try
        {
            await work();
        }
        catch (Exception) when (_disposed)
        {
            // The window closed while this was running.
        }
        catch (Exception error)
        {
            _screen.ShowError(error.Message);
        }
    }

    private string SuggestedName()
    {
        string name = Path.GetFileNameWithoutExtension(View.Title);
        return string.IsNullOrWhiteSpace(name) ? "session" : name;
    }

    private static bool SamePath(string path, string? other)
    {
        if (string.IsNullOrEmpty(other))
        {
            return false;
        }
        try
        {
            return string.Equals(
                Path.GetFullPath(path), Path.GetFullPath(other), StringComparison.OrdinalIgnoreCase);
        }
        catch (ArgumentException)
        {
            return false;
        }
    }

    private void ApplySnapshot()
    {
        if (_flow is null || _disposed)
        {
            return;
        }
        View.ApplyState(_flow.State);
        View.Dirty |= _writeFailed;
        if (!View.HasResult)
        {
            View.Table.Apply(null);
            _screen.ClearPage();
        }
        _screen.Refresh();
    }
}
