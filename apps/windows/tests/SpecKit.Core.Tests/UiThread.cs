using System.Collections.Concurrent;

namespace SpecKit.Core.Tests;

/// <summary>
/// Runs a test on one thread and brings every await back to it, as the
/// window's interface thread does.
/// </summary>
internal static class UiThread
{
    public static Task Run(Func<Task> body)
    {
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() =>
        {
            using var context = new Pump();
            SynchronizationContext.SetSynchronizationContext(context);
            try
            {
                Task task = body();
                task.ContinueWith(_ => context.Complete(), TaskScheduler.Default);
                context.Loop();
                task.GetAwaiter().GetResult();
                done.SetResult();
            }
            catch (Exception error)
            {
                done.SetException(error);
            }
        })
        {
            IsBackground = true,
            Name = "test-interface-thread",
        };
        thread.Start();
        return done.Task;
    }

    private sealed class Pump : SynchronizationContext, IDisposable
    {
        private readonly BlockingCollection<(SendOrPostCallback Work, object? State)> _queue = [];

        public override void Post(SendOrPostCallback d, object? state)
        {
            try
            {
                _queue.Add((d, state));
            }
            catch (InvalidOperationException)
            {
                // The test has ended.
            }
        }

        public void Loop()
        {
            foreach ((SendOrPostCallback work, object? state) in _queue.GetConsumingEnumerable())
            {
                work(state);
            }
        }

        public void Complete() => _queue.CompleteAdding();

        public void Dispose() => _queue.Dispose();
    }
}
