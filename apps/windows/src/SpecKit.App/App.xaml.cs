using Microsoft.UI.Xaml;
using SpecKit.Core.Engine;

namespace SpecKit.App;

public partial class App : Application
{
    private Window? _window;

    public App()
    {
        InitializeComponent();
        UnhandledException += OnUnhandledException;
    }

    /// <summary>Leave the reason in a file before Windows ends the app.</summary>
    private static void OnUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs args)
    {
        try
        {
            File.WriteAllText(
                Path.Combine(new AppPaths().Root, "last-error.txt"),
                args.Message + Environment.NewLine + args.Exception);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // The app is ending. Windows still records the crash.
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        string? openPath = null;
        string[] command = Environment.GetCommandLineArgs();
        if (command.Length > 1 && File.Exists(command[1]))
        {
            openPath = command[1];
        }
        _window = new MainWindow(openPath);
        _window.Activate();
    }
}
