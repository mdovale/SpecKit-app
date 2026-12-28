using System.Text.Json.Nodes;
using SpecKit.Core.Engine;
using SpecKit.Core.Session;
using SpecKit.Core.ViewModels;
using Xunit;

namespace SpecKit.Core.Tests;

public class ControllerTests : IAsyncLifetime
{
    private string _root = "";
    private string _runtime = "";
    private AppPaths _paths = null!;

    public Task InitializeAsync()
    {
        _runtime = Environment.GetEnvironmentVariable("SPECKIT_RUNTIME") ?? "";
        string dll = Environment.GetEnvironmentVariable("SPECKIT_HOST_DLL") ?? "";
        if (string.IsNullOrEmpty(_runtime) || !Directory.Exists(_runtime) || string.IsNullOrEmpty(dll) || !File.Exists(dll))
        {
            throw new InvalidOperationException(
                "controller tests need SPECKIT_RUNTIME and SPECKIT_HOST_DLL for the real host and engine");
        }
        _root = Path.Combine(Path.GetTempPath(), "speckit-ctrl-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(_root);
        // One compiled cache for all tests. An empty one costs 20 s a test.
        _paths = new AppPaths(Path.Combine(Path.GetTempPath(), "speckit-controller-tests"));
        return Task.CompletedTask;
    }

    public Task DisposeAsync()
    {
        try
        {
            Directory.Delete(_root, recursive: true);
        }
        catch (IOException)
        {
        }
        return Task.CompletedTask;
    }

    [Fact]
    public Task Import_sends_rate_on_commit_so_npy_can_confirm() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("plain.npy");
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        Assert.True(screen.CanConfirmAfterCommit);
        Assert.True(screen.View.HasResult);
        Assert.Null(screen.ImportError);
    });

    [Fact]
    public Task Clearing_rate_sends_null_and_rate_clears_interval() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("rate.npy");
        var screen = new ScriptedScreen();
        screen.ImportScript = async (fake, commit) =>
        {
            await fake.CommitAndRemember(commit, ImportFields.Interval, "0.05");
            Assert.Equal(0.05, fake.View.Draft.SampleIntervalS);
            await fake.CommitAndRemember(commit, ImportFields.Rate, "25");
            Assert.Equal(25, fake.View.Draft.SampleRateHz);
            Assert.Null(fake.View.Draft.SampleIntervalS);
            await fake.CommitAndRemember(commit, ImportFields.Rate, "");
            Assert.Null(fake.View.Draft.SampleRateHz);
            Assert.False(fake.View.Draft.CanConfirm);
            Assert.Equal("Sample rate must be a number.",
                await fake.CommitAndRemember(commit, ImportFields.Rate, "fast"));
            Assert.Equal("Gain must be a number.",
                await fake.CommitAndRemember(commit, ImportFields.Gain, ""));
            await fake.CommitAndRemember(commit, ImportFields.Rate, "20");
            await fake.CommitAndRemember(commit, ImportFields.Unit, "V");
            await fake.CommitAndRemember(commit, ImportFields.StartTime, "1.5");
            Assert.Equal("seconds", fake.View.Draft.StartTime?["kind"]?.GetValue<string>());
            Assert.True(fake.View.Draft.CanConfirm, fake.ImportError ?? "draft cannot confirm");
            return fake.View.Draft.CanConfirm;
        };
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        Assert.True(screen.View.HasResult, screen.LastError ?? "no result after import");
    });

    [Fact]
    public Task Apply_during_compute_runs_until_the_result_is_current() => UiThread.Run(async () =>
    {
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        Task open = controller.OpenPathAsync(WriteRecord("apply.npy", 1_000_000));
        await WaitUntil(() => controller.ComputeRunning, 15000);
        await controller.ApplyInspectorAsync(new Dictionary<string, string> { ["Jdes"] = "40", ["Kdes"] = "10" });
        Assert.True(controller.ComputeRunning, "the first calculation ended too early for this test");
        await open;
        Assert.True(screen.View.ResultCurrent, screen.LastError ?? "result did not become current");
        Assert.Equal("40", screen.View.Inspector.Value("Jdes"));
    });

    [Fact]
    public Task State_snapshot_does_not_wait_for_the_engine() => UiThread.Run(async () =>
    {
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        Task open = controller.OpenPathAsync(WriteRecord("lock.npy", 4_000_000));
        await WaitUntil(() => Directory.GetFiles(_paths.Samples, "*.f64").Length > 0, 30000);
        var clock = System.Diagnostics.Stopwatch.StartNew();
        controller.Flow!.EnsureEngine();
        Assert.NotNull(controller.Flow.State["signal"]);
        Assert.True(clock.ElapsedMilliseconds < 500, "state waited " + clock.ElapsedMilliseconds + " ms");
        Assert.True(controller.ComputeRunning, "the calculation ended too early for this test");
        await open;
    });

    [Fact]
    public Task Opening_a_session_keeps_empirical_two_sigma() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("sigma.npy");
        string session = Path.Combine(_root, "sigma.speckitsession");
        var screen = new ScriptedScreen();
        using (var create = await Start(screen))
        {
            await create.OpenPathAsync(npy);
            await create.ApplyAnalysisAsync(new JsonObject
            {
                ["uncertainty"] = new JsonObject { ["kind"] = "empirical", ["sigma"] = 2 },
            });
            screen.StorageChoices.Enqueue("embedded");
            screen.SavePaths.Enqueue(session);
            await create.SaveAsync(true);
        }
        var openScreen = new ScriptedScreen();
        using var controller = await Start(openScreen);
        await controller.OpenPathAsync(session);
        Assert.Equal("empirical", openScreen.View.Inspector.UncertaintyKind);
        Assert.Equal("2", openScreen.View.Inspector.Sigma);
        Assert.Equal("verified", openScreen.View.ReplayStatus);
        // Apply without a change is not an edit.
        Assert.Null(await controller.ApplyInspectorAsync(Texts(openScreen.View)));
        Assert.Equal("verified", openScreen.View.ReplayStatus);
        Assert.False(controller.Unsaved);
    });

    [Fact]
    public Task Warm_up_lists_steps_and_can_show_by_timer() => UiThread.Run(async () =>
    {
        var view = new WarmUpViewModel();
        view.Start(["Import libraries", "Compile kernels"]);
        Assert.False(view.Visible);
        view.Tick("Import libraries", 0.6, show: true);
        Assert.True(view.Visible);
        Assert.Contains("running", view.StepLine(0));
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        Assert.True(controller.Flow!.Engine.IsRunning);
    });

    [Fact]
    public Task Close_asks_when_the_session_is_unsaved() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("close.npy");
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        Assert.True(controller.Unsaved);
        screen.CloseChoices.Enqueue(CloseChoice.Cancel);
        CloseChoice choice = await controller.RequestCloseAsync();
        Assert.Equal(CloseChoice.Cancel, choice);
        Assert.True(controller.Unsaved);
    });

    [Fact]
    public Task Opening_a_session_shows_the_saved_page_then_replays() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("saved.npy");
        string session = Path.Combine(_root, "saved.speckitsession");
        var createScreen = new ScriptedScreen();
        using (var create = await Start(createScreen))
        {
            await create.OpenPathAsync(npy);
            createScreen.StorageChoices.Enqueue("embedded");
            createScreen.SavePaths.Enqueue(session);
            await create.SaveAsync(true);
        }
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(session);
        Assert.Contains("page", screen.Events);
        Assert.Contains(screen.Banners, banner => banner.Contains("Saved result, not recomputed"));
        Assert.True(screen.View.HasResult);
        Assert.Equal("verified", screen.View.ReplayStatus);
    });

    [Fact]
    public Task Linked_open_uses_path_hint_when_the_file_is_present() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("linked.npy");
        string session = Path.Combine(_root, "linked.speckitsession");
        var createScreen = new ScriptedScreen();
        createScreen.StorageChoices.Enqueue("linked");
        using (var create = await Start(createScreen))
        {
            await create.OpenPathAsync(npy);
            createScreen.SavePaths.Enqueue(session);
            await create.SaveAsync(true);
        }
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(session);
        Assert.Equal(npy, screen.View.PathHint);
        Assert.Empty(screen.SourcePaths);
        Assert.True(screen.View.HasResult);
    });

    [Fact]
    public Task Opening_a_session_does_not_keep_the_previous_source_path() => UiThread.Run(async () =>
    {
        string first = WriteRecord("first.npy");
        string second = WriteRecord("second.npy");
        string session = Path.Combine(_root, "second.speckitsession");
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(first);
        screen.YesNo.Enqueue(true);
        var other = new ScriptedScreen();
        using (var create = await Start(other))
        {
            await create.OpenPathAsync(second);
            other.StorageChoices.Enqueue("embedded");
            other.SavePaths.Enqueue(session);
            await create.SaveAsync(true);
        }
        await controller.OpenPathAsync(session);
        Assert.Null(controller.ImportedPath);
        Assert.NotEqual(first, controller.View.PathHint);
    });

    [Fact]
    public Task Failed_save_keeps_the_old_file_and_the_unsaved_mark() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("fail.npy");
        string session = Path.Combine(_root, "keep.speckitsession");
        File.WriteAllText(session, "original-bytes");
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        string blocked = Path.Combine(_root, "blocked");
        Directory.CreateDirectory(blocked);
        screen.StorageChoices.Enqueue("embedded");
        screen.SavePaths.Enqueue(blocked);
        await controller.SaveAsync(true);
        Assert.Equal("original-bytes", File.ReadAllText(session));
        Assert.True(controller.Unsaved);
        Assert.True(screen.ErrorOpen);
    });

    [Fact]
    public Task Save_as_does_nothing_when_save_is_not_allowed() => UiThread.Run(async () =>
    {
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        Assert.False(screen.View.CanSave);
        screen.StorageChoices.Enqueue("embedded");
        screen.SavePaths.Enqueue(Path.Combine(_root, "nope.speckitsession"));
        await controller.SaveAsync(true);
        Assert.False(File.Exists(Path.Combine(_root, "nope.speckitsession")));
    });

    [Fact]
    public Task Page_scale_matches_display_pixels() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("page.npy");
        var screen = new ScriptedScreen { PagePixelWidth = 492 };
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        await WaitUntil(() => screen.LastPage is not null, 15000);
        Assert.NotNull(screen.LastPage);
        int width = ReadPngWidth(screen.LastPage!);
        Assert.InRange(width, 490, 494);
    });

    [Fact]
    public Task Engine_crash_restarts_once() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("crash.npy");
        var screen = new ScriptedScreen();
        screen.YesNo.Enqueue(true);
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        controller.Flow!.Engine.Kill();
        await controller.ApplyAnalysisAsync(new JsonObject
        {
            ["settings"] = new JsonObject { ["Jdes"] = 30 },
        });
        await WaitUntil(() => screen.View.ResultCurrent, 30000);
        Assert.Equal(1, controller.EngineRestartCount);
        Assert.Equal(1, screen.MaxConcurrentDialogs);
    });

    [Fact]
    public Task Later_success_closes_the_old_error() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("error.npy");
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        screen.ShowError("old error");
        Assert.True(screen.ErrorOpen);
        await controller.OpenPathAsync(npy);
        Assert.False(screen.ErrorOpen);
    });

    [Fact]
    public Task A_record_opened_during_a_calculation_is_computed() => UiThread.Run(async () =>
    {
        string large = WriteRecord("large.npy", 1_000_000);
        string small = WriteRecord("small.npy");
        var screen = new ScriptedScreen();
        screen.YesNo.Enqueue(true);
        using var controller = await Start(screen);
        Task first = controller.OpenPathAsync(large);
        await WaitUntil(() => controller.ComputeRunning, 15000);
        await controller.OpenPathAsync(small);
        Assert.True(controller.ComputeRunning, "the first calculation ended too early for this test");
        await first;
        Assert.Equal("small.npy", screen.View.State?["signal"]?["source_name"]?.GetValue<string>());
        Assert.True(screen.View.ResultCurrent, screen.LastError ?? "the second record was not computed");
        Assert.Equal(small, controller.ImportedPath);
    });

    [Fact]
    public Task Closing_during_a_calculation_does_not_wait_for_it() => UiThread.Run(async () =>
    {
        string large = WriteRecord("long.npy", 4_000_000);
        var screen = new ScriptedScreen();
        SessionController controller = await Start(screen);
        Task open = controller.OpenPathAsync(large);
        await WaitUntil(() => Directory.GetFiles(_paths.Samples, "*.f64").Length > 0, 30000);
        int? engine = controller.Flow!.Engine.Pid;
        var clock = System.Diagnostics.Stopwatch.StartNew();
        controller.Dispose();
        Assert.True(clock.ElapsedMilliseconds < 2000, "close took " + clock.ElapsedMilliseconds + " ms");
        await open;
        Assert.Equal(0, controller.EngineRestartCount);
        Assert.Null(screen.LastError);
        Assert.Throws<ArgumentException>(() => System.Diagnostics.Process.GetProcessById(engine!.Value));
        Assert.Empty(Directory.GetFiles(_paths.Samples, "*.f64"));
    });

    [Fact]
    public Task A_cancelled_import_leaves_the_open_session_alone() => UiThread.Run(async () =>
    {
        string first = WriteRecord("kept.npy");
        string session = Path.Combine(_root, "kept.speckitsession");
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(first);
        screen.StorageChoices.Enqueue("embedded");
        screen.SavePaths.Enqueue(session);
        await controller.SaveAsync(false);
        Assert.False(controller.Unsaved);
        screen.ImportScript = (_, _) => Task.FromResult(false);
        await controller.OpenPathAsync(WriteRecord("other.npy"));
        Assert.Equal(session, controller.SessionPath);
        Assert.Equal(first, controller.ImportedPath);
        Assert.True(screen.View.ResultCurrent);
        Assert.False(controller.Unsaved);
    });

    [Fact]
    public Task A_refused_confirm_shows_its_reason_in_the_form() => UiThread.Run(async () =>
    {
        string csv = Path.Combine(_root, "gap.csv");
        File.WriteAllText(csv, "t,x\n" + string.Concat(
            Enumerable.Range(0, 64).Select(i => FormattableString.Invariant($"{(i < 32 ? i : i + 5)},{i % 7}\n"))));
        var screen = new ScriptedScreen();
        int shown = 0;
        screen.ImportScript = async (fake, commit) =>
        {
            shown++;
            await fake.CommitAndRemember(commit, ImportFields.Channel, "x");
            await fake.CommitAndRemember(commit, ImportFields.TimeColumn, "t");
            return shown == 1;
        };
        using var controller = await Start(screen);
        await controller.OpenPathAsync(csv);
        Assert.Equal(2, screen.Refusals.Count);
        Assert.Null(screen.Refusals[0]);
        Assert.Contains("still needs rate", screen.Refusals[1]);
        Assert.False(screen.View.HasSignal);
    });

    [Fact]
    public Task A_session_is_not_saved_over_its_record() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("precious.npy");
        byte[] before = File.ReadAllBytes(npy);
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(npy);
        screen.StorageChoices.Enqueue("linked");
        screen.SavePaths.Enqueue(npy);
        await controller.SaveAsync(true);
        Assert.Equal(before, File.ReadAllBytes(npy));
        Assert.True(screen.ErrorOpen);
        Assert.True(controller.Unsaved);
    });

    [Fact]
    public Task An_accepted_NumPy_fallback_holds_after_an_engine_restart() => UiThread.Run(async () =>
    {
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await Task.Run(() => controller.Flow!.UseNumpy());
        screen.YesNo.Enqueue(true);
        controller.Flow!.Engine.Kill();
        await controller.OpenPathAsync(WriteRecord("numpy.npy"));
        Assert.Equal(1, controller.EngineRestartCount);
        Assert.True(screen.View.ResultCurrent, screen.LastError ?? "no result");
        Assert.Equal("NumPy fallback", screen.View.EngineLabel);
    });

    [Fact]
    public Task A_lost_linked_record_can_be_chosen_later() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("moved.npy");
        string session = Path.Combine(_root, "moved.speckitsession");
        var create = new ScriptedScreen();
        using (var controller = await Start(create))
        {
            await controller.OpenPathAsync(npy);
            create.StorageChoices.Enqueue("linked");
            create.SavePaths.Enqueue(session);
            await controller.SaveAsync(true);
        }
        string moved = Path.Combine(_root, "elsewhere.npy");
        File.Move(npy, moved);
        var screen = new ScriptedScreen();
        using var opened = await Start(screen);
        await opened.OpenPathAsync(session);
        Assert.Equal("needs_source", screen.View.ReplayStatus);
        Assert.Contains("original record", screen.View.StatusBanner);
        screen.SourcePaths.Enqueue(WriteRecord("wrong.npy", 600));
        await opened.ChooseSourceAsync();
        Assert.Equal("needs_source", screen.View.ReplayStatus);
        Assert.Null(opened.ImportedPath);
        screen.SourcePaths.Enqueue(moved);
        await opened.ChooseSourceAsync();
        Assert.Equal("verified", screen.View.ReplayStatus);
        Assert.Equal(moved, opened.ImportedPath);
    });

    [Fact]
    public Task An_embedded_session_asks_for_the_record_before_it_is_linked() => UiThread.Run(async () =>
    {
        string npy = WriteRecord("copy.npy");
        string embedded = Path.Combine(_root, "copy.speckitsession");
        string linked = Path.Combine(_root, "copy-linked.speckitsession");
        var create = new ScriptedScreen();
        using (var controller = await Start(create))
        {
            await controller.OpenPathAsync(npy);
            create.StorageChoices.Enqueue("embedded");
            create.SavePaths.Enqueue(embedded);
            await controller.SaveAsync(true);
        }
        var screen = new ScriptedScreen();
        using var opened = await Start(screen);
        await opened.OpenPathAsync(embedded);
        screen.StorageChoices.Enqueue("linked");
        screen.SavePaths.Enqueue(linked);
        await opened.SaveAsync(true);
        Assert.False(File.Exists(linked));
        screen.StorageChoices.Enqueue("linked");
        screen.SavePaths.Enqueue(linked);
        screen.YesNo.Enqueue(true);
        screen.SourcePaths.Enqueue(npy);
        await opened.SaveAsync(true);
        Assert.True(File.Exists(linked), screen.LastError ?? "not saved");
        await opened.OpenPathAsync(linked);
        Assert.Equal("verified", screen.View.ReplayStatus);
        Assert.Equal(npy, screen.View.PathHint);
    });

    [Fact]
    public Task Starting_the_engine_is_the_first_named_step() => UiThread.Run(async () =>
    {
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        Assert.Equal("Start the engine (done)", screen.View.WarmUp.StepLine(0));
        Assert.Equal(5, screen.View.WarmUp.StepTitles.Count);
        Assert.False(screen.View.WarmUp.Visible);
    });

    [Fact]
    public Task A_path_that_does_not_exist_shows_an_error() => UiThread.Run(async () =>
    {
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(Path.Combine(_root, "nowhere.speckitsession"));
        Assert.True(screen.ErrorOpen);
    });

    [Fact]
    public Task The_view_is_only_touched_on_the_interface_thread() => UiThread.Run(async () =>
    {
        int thread = Environment.CurrentManagedThreadId;
        var screen = new ScriptedScreen();
        using var controller = await Start(screen);
        await controller.OpenPathAsync(WriteRecord("thread.npy"));
        Assert.All(screen.Threads, id => Assert.Equal(thread, id));
    });

    [Fact]
    public void Verified_banner_names_the_array_and_hides_the_digest()
    {
        var view = new SessionViewModel();
        string digest = new string('a', 64);
        view.ApplyState(new JsonObject
        {
            ["title"] = "record.speckitsession",
            ["dirty"] = false,
            ["python"] = "",
            ["analysis"] = new JsonObject
            {
                ["start"] = 0,
                ["stop"] = 8,
                ["settings"] = new JsonObject(),
                ["uncertainty"] = new JsonObject { ["kind"] = "analytic", ["sigma"] = 1 },
            },
            ["result"] = new JsonObject
            {
                ["current"] = true,
                ["historical"] = false,
                ["engine_label"] = "NumPy fallback",
                ["plan_digest"] = digest,
                ["bins"] = 33,
                ["comparison"] = new JsonArray
                {
                    new JsonObject
                    {
                        ["array"] = "asd",
                        ["bin"] = 4,
                        ["absolute_error"] = 1.2e-12,
                    },
                },
                ["notes"] = new JsonArray(),
            },
            ["replay"] = new JsonObject
            {
                ["status"] = "verified",
                ["reasons"] = new JsonArray(),
                ["backend_change"] = new JsonObject
                {
                    ["saved"] = "Numba",
                    ["current"] = "NumPy fallback",
                },
            },
            ["can"] = new JsonObject(),
        });
        Assert.Contains("The plan digest matched.", view.StatusBanner);
        Assert.Contains("asd", view.StatusBanner);
        Assert.Contains("bin 4", view.StatusBanner);
        Assert.Contains("NumPy fallback", view.StatusBanner);
        Assert.DoesNotContain(digest, view.StatusBanner);
        Assert.Equal(1, Count(view.StatusBanner, "The plan digest matched."));
    }

    [Fact]
    public void Atomic_write_replaces_the_target()
    {
        string path = Path.Combine(_root, "atomic.bin");
        File.WriteAllBytes(path, [1, 2, 3]);
        AtomicWrite.WriteReplace(path, [9, 8]);
        Assert.Equal(new byte[] { 9, 8 }, File.ReadAllBytes(path));
    }

    private async Task<SessionController> Start(ScriptedScreen screen)
    {
        var controller = new SessionController(screen, _paths, _runtime);
        await controller.StartAsync();
        return controller;
    }

    private static Dictionary<string, string> Texts(SessionViewModel view)
    {
        string[] fields =
        [
            InspectorViewModel.Start, InspectorViewModel.Stop, InspectorViewModel.Kind,
            InspectorViewModel.SigmaField, .. InspectorViewModel.Settings,
        ];
        return fields.ToDictionary(name => name, view.Inspector.Value);
    }

    private string WriteRecord(string name, int count = 512)
    {
        string path = Path.Combine(_root, name);
        NpyFile.Write(path, NpyFile.Ramp(count));
        return path;
    }

    private static async Task WaitUntil(Func<bool> ready, int timeoutMs)
    {
        var clock = System.Diagnostics.Stopwatch.StartNew();
        while (!ready())
        {
            if (clock.ElapsedMilliseconds > timeoutMs)
            {
                throw new TimeoutException("condition was not reached");
            }
            await Task.Delay(20);
        }
    }

    private static int ReadPngWidth(byte[] png)
    {
        return (png[16] << 24) | (png[17] << 16) | (png[18] << 8) | png[19];
    }

    private static int Count(string text, string part)
    {
        int count = 0;
        int index = 0;
        while ((index = text.IndexOf(part, index, StringComparison.Ordinal)) >= 0)
        {
            count++;
            index += part.Length;
        }
        return count;
    }
}
