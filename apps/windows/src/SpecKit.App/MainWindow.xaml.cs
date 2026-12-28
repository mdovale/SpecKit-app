using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json.Nodes;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.Windows.Storage.Pickers;
using SpecKit.Core.Engine;
using SpecKit.Core.Session;
using SpecKit.Core.ViewModels;
using Windows.ApplicationModel.DataTransfer;
using Windows.Graphics;
using Windows.Storage.Streams;
using Windows.System;

namespace SpecKit.App;

/// <summary>
/// Draws the session and passes input to the controller. Decisions live in
/// <see cref="SessionController"/>, which tests run without a window.
/// </summary>
public sealed partial class MainWindow : Window, IAppScreen
{
    private const double CellWidth = 176;

    private readonly SessionViewModel _view = new();
    private readonly SessionController _controller;
    private readonly SemaphoreSlim _dialogs = new(1, 1);
    private readonly DispatcherTimer _pageDebounce = new() { Interval = TimeSpan.FromMilliseconds(150) };
    private readonly List<InspectorField> _inspector = [];
    private string? _shownSession;
    private IReadOnlyList<TableRow>? _shownRows;
    private bool _computing;
    private bool _askingToClose;
    private bool _allowClose;
    private bool _closed;

    private sealed record InspectorField(
        string Name, EditedText Edit, Func<string> Read, Action<string> Write);

    public MainWindow(string? openPath)
    {
        InitializeComponent();
        _controller = new SessionController(this, new AppPaths(), pendingOpen: openPath);
        AddBox(InspectorViewModel.Start, StartBox);
        AddBox(InspectorViewModel.Stop, StopBox);
        AddCombo(InspectorViewModel.Kind, UncertaintyKind);
        AddCombo(InspectorViewModel.SigmaField, SigmaBox);
        AddBox("Jdes", JdesBox);
        AddBox("Kdes", KdesBox);
        AddBox("win", WinBox);
        AddBox("psll", PsllBox);
        AddBox("order", OrderBox);
        AddBox("olap", OlapBox);
        AddBox("scheduler", SchedulerBox);
        Closed += OnClosed;
        Activated += OnFirstActivated;
        AppWindow.Closing += OnClosing;
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.PreferredMinimumWidth = 960;
            presenter.PreferredMinimumHeight = 640;
        }
        AppWindow.Resize(new SizeInt32(1280, 960));
        AppWindow.TitleBar.PreferredTheme = TitleBarTheme.UseDefaultAppMode;
        _pageDebounce.Tick += OnPageDebounce;
        BindView();
    }

    public SessionViewModel View => _view;

    /// <summary>Pixels of the largest page that fits the page area.</summary>
    public int PagePixelWidth
    {
        get
        {
            double width = Math.Min(
                PageBorder.ActualWidth,
                PageBorder.ActualHeight * SessionController.PageWidthPt / SessionController.PageHeightPt);
            double scale = Content.XamlRoot?.RasterizationScale ?? 1.0;
            return (int)Math.Round(Math.Max(width, SessionController.PageWidthPt) * scale);
        }
    }

    private async void OnFirstActivated(object sender, WindowActivatedEventArgs args)
    {
        Activated -= OnFirstActivated;
        if (Content.XamlRoot is XamlRoot root)
        {
            root.Changed += (_, _) => RestartPageDebounce();
        }
        await _controller.StartAsync();
    }

    private async void OnOpen(object sender, RoutedEventArgs e) => await _controller.OpenFromPickerAsync();

    private async void OnApply(object sender, RoutedEventArgs e) => await ApplyInspectorAsync();

    private async void OnInspectorKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter)
        {
            e.Handled = true;
            await ApplyInspectorAsync();
        }
    }

    private async Task ApplyInspectorAsync()
    {
        await _controller.ApplyInspectorAsync(_inspector.ToDictionary(field => field.Name, field => field.Read()));
    }

    private async void OnSave(object sender, RoutedEventArgs e) => await _controller.SaveAsync(false);

    private async void OnSaveAs(object sender, RoutedEventArgs e) => await _controller.SaveAsync(true);

    private async void OnExportPng(object sender, RoutedEventArgs e) => await _controller.ExportAsync("png");

    private async void OnExportSvg(object sender, RoutedEventArgs e) => await _controller.ExportAsync("svg");

    private async void OnExportPdf(object sender, RoutedEventArgs e) => await _controller.ExportAsync("pdf");

    private async void OnExportScript(object sender, RoutedEventArgs e) => await _controller.ExportAsync("script");

    private async void OnStartNew(object sender, RoutedEventArgs e) => await _controller.StartNewAnalysisAsync();

    private async void OnChooseSource(object sender, RoutedEventArgs e) => await _controller.ChooseSourceAsync();

    private void OnCopyPython(object sender, RoutedEventArgs e) => Copy(PythonBox.Text);

    private void OnCopyError(object sender, RoutedEventArgs e) => Copy(ErrorBar.Message ?? "");

    private static void Copy(string text)
    {
        var data = new DataPackage();
        data.SetText(text);
        Clipboard.SetContent(data);
    }

    private void OnDragOver(object sender, DragEventArgs e)
    {
        if (e.DataView.Contains(StandardDataFormats.StorageItems))
        {
            e.AcceptedOperation = DataPackageOperation.Copy;
        }
    }

    private async void OnDrop(object sender, DragEventArgs e)
    {
        if (!e.DataView.Contains(StandardDataFormats.StorageItems))
        {
            return;
        }
        string? path = null;
        try
        {
            IReadOnlyList<Windows.Storage.IStorageItem> items = await e.DataView.GetStorageItemsAsync();
            path = items.Count > 0 ? items[0].Path : null;
        }
        catch (Exception error)
        {
            ShowError(error.Message);
        }
        if (!string.IsNullOrEmpty(path))
        {
            await _controller.OpenPathAsync(path);
        }
    }

    private void OnPageSizeChanged(object sender, SizeChangedEventArgs e) => RestartPageDebounce();

    private void RestartPageDebounce()
    {
        _pageDebounce.Stop();
        _pageDebounce.Start();
    }

    private void OnPageDebounce(object? sender, object e)
    {
        _pageDebounce.Stop();
        if (!_closed && _view.HasResult)
        {
            _controller.RequestPage();
        }
    }

    public async Task<string?> PickOpenAsync()
    {
        return await PickAsync(".npy", ".npz", ".csv", ".tsv", ".wav", ".speckitsession");
    }

    public async Task<string?> PickSourceAsync()
    {
        return await PickAsync(".npy", ".npz", ".csv", ".tsv", ".wav");
    }

    public async Task<string?> PickSaveAsync(string suggestedName, string extension)
    {
        var picker = new FileSavePicker(AppWindow.Id);
        picker.FileTypeChoices.Add(extension.TrimStart('.'), new List<string> { extension });
        picker.SuggestedFileName = suggestedName;
        PickFileResult? result = await picker.PickSaveFileAsync();
        return result?.Path;
    }

    private async Task<string?> PickAsync(params string[] extensions)
    {
        var picker = new FileOpenPicker(AppWindow.Id);
        foreach (string extension in extensions)
        {
            picker.FileTypeFilter.Add(extension);
        }
        PickFileResult? result = await picker.PickSingleFileAsync();
        return result?.Path;
    }

    public async Task<bool> ShowImportAsync(Func<string, string, Task<string?>> commit, string? refusal)
    {
        var form = new ImportForm(_view, commit, refusal);
        return await ShowAsync(form.Dialog) == ContentDialogResult.Primary;
    }

    public async Task<string?> AskStorageAsync()
    {
        var embedded = new RadioButton { Content = "Embedded", GroupName = "storage" };
        var linked = new RadioButton { Content = "Linked", GroupName = "storage" };
        var panel = new StackPanel { Spacing = 8 };
        panel.Children.Add(embedded);
        panel.Children.Add(Wrapped(_view.StorageEmbeddedHelp));
        panel.Children.Add(linked);
        panel.Children.Add(Wrapped(_view.StorageLinkedHelp));
        var dialog = new ContentDialog
        {
            Title = "Save session",
            Content = panel,
            PrimaryButtonText = "Save",
            CloseButtonText = "Cancel",
            // No choice is made for the person.
            IsPrimaryButtonEnabled = false,
        };
        embedded.Checked += (_, _) => dialog.IsPrimaryButtonEnabled = true;
        linked.Checked += (_, _) => dialog.IsPrimaryButtonEnabled = true;
        if (await ShowAsync(dialog) != ContentDialogResult.Primary)
        {
            return null;
        }
        return embedded.IsChecked == true ? "embedded" : "linked";
    }

    public async Task<MismatchChoice> ShowMismatchAsync(IReadOnlyList<string> reasons, bool canRecompute)
    {
        ContentDialogResult answer = await ShowAsync(new ContentDialog
        {
            Title = "The saved session does not match",
            Content = Wrapped(string.Join("\n", reasons)),
            PrimaryButtonText = canRecompute ? "Start a new analysis" : "",
            CloseButtonText = "Keep saved result",
        });
        return answer == ContentDialogResult.Primary ? MismatchChoice.StartNew : MismatchChoice.KeepSaved;
    }

    public async Task<bool> AskYesNoAsync(string title, string message, string yes, string no)
    {
        return await ShowAsync(new ContentDialog
        {
            Title = title,
            Content = Wrapped(message),
            PrimaryButtonText = yes,
            CloseButtonText = no,
        }) == ContentDialogResult.Primary;
    }

    public async Task<CloseChoice> AskCloseAsync()
    {
        return await ShowAsync(new ContentDialog
        {
            Title = "Unsaved changes",
            Content = Wrapped("Save this session before closing?"),
            PrimaryButtonText = "Save",
            SecondaryButtonText = "Discard",
            CloseButtonText = "Cancel",
        }) switch
        {
            ContentDialogResult.Primary => CloseChoice.Save,
            ContentDialogResult.Secondary => CloseChoice.Discard,
            _ => CloseChoice.Cancel,
        };
    }

    public async Task<WarmUpFailureChoice> AskWarmUpFailureAsync(string reason)
    {
        return await ShowAsync(new ContentDialog
        {
            Title = "Numba could not compile",
            Content = Wrapped(reason),
            PrimaryButtonText = "Continue with NumPy fallback",
            SecondaryButtonText = "Try again",
            CloseButtonText = "Cancel",
        }) switch
        {
            ContentDialogResult.Primary => WarmUpFailureChoice.UseNumpy,
            ContentDialogResult.Secondary => WarmUpFailureChoice.TryAgain,
            _ => WarmUpFailureChoice.Cancel,
        };
    }

    /// <summary>WinUI allows one dialog at a time, so the next one waits.</summary>
    private async Task<ContentDialogResult> ShowAsync(ContentDialog dialog)
    {
        await _dialogs.WaitAsync();
        try
        {
            ObjectDisposedException.ThrowIf(_closed, this);
            dialog.XamlRoot = Content.XamlRoot;
            return await dialog.ShowAsync();
        }
        finally
        {
            _dialogs.Release();
        }
    }

    private static ScrollViewer Wrapped(string text)
    {
        return new ScrollViewer
        {
            MaxHeight = 320,
            Content = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true },
        };
    }

    public void Refresh()
    {
        if (!_closed)
        {
            BindView();
        }
    }

    public void ShowError(string message)
    {
        if (!_closed)
        {
            ErrorBar.Message = message;
            ErrorBar.IsOpen = true;
        }
    }

    public void ClearError()
    {
        if (!_closed)
        {
            ErrorBar.IsOpen = false;
            ErrorBar.Message = "";
        }
    }

    public void SetComputing(bool computing)
    {
        _computing = computing;
        Refresh();
    }

    public async Task ShowPageAsync(byte[] png)
    {
        if (_closed)
        {
            return;
        }
        var image = new BitmapImage();
        using var stream = new InMemoryRandomAccessStream();
        await stream.WriteAsync(png.AsBuffer());
        stream.Seek(0);
        await image.SetSourceAsync(stream);
        PageImage.Source = image;
    }

    public void ClearPage()
    {
        if (!_closed)
        {
            PageImage.Source = null;
        }
    }

    private void BindView()
    {
        Title = _view.Dirty ? _view.Title + " (unsaved)" : _view.Title;
        EngineLabel.Text = _view.EngineLabel;
        ComputingRing.IsActive = _computing;
        ComputingText.Visibility = Shown(_computing);
        BannerText.Text = _view.StatusBanner;
        PythonBox.Text = _view.Python;
        NotesText.Text = string.Join(" ", _view.Notes);
        PageImage.Opacity = _computing || _view.PageDimmed ? 0.5 : 1.0;
        AutomationProperties.SetName(PageImage, _view.PageDescription);
        SignalText.Text = SignalSummary();
        BindInspector();
        ExportPngButton.IsEnabled = _view.CanExport;
        ExportSvgButton.IsEnabled = _view.CanExport;
        ExportPdfButton.IsEnabled = _view.CanExport;
        ExportScriptButton.IsEnabled = _view.CanExportScript;
        SaveButton.IsEnabled = _view.CanSave;
        SaveAsButton.IsEnabled = _view.CanSave;
        StartNewButton.Visibility = Shown(_view.CanRecomputeAsNew && _view.ReplayStatus == "mismatch");
        ChooseSourceButton.Visibility = Shown(_view.ReplayStatus == "needs_source");
        BindWarmUp();
        BindTable();
    }

    private void BindInspector()
    {
        bool reset = _shownSession != _view.SessionId;
        _shownSession = _view.SessionId;
        ApplyButton.IsEnabled = _view.HasSignal;
        foreach (InspectorField field in _inspector)
        {
            string shown = field.Read();
            field.Edit.Text = shown;
            field.Edit.Apply(_view.Inspector.Value(field.Name), reset);
            if (field.Edit.Text != shown)
            {
                field.Write(field.Edit.Text);
            }
        }
    }

    private void AddBox(string name, TextBox box)
    {
        _inspector.Add(new InspectorField(name, new EditedText(), () => box.Text, text => box.Text = text));
        box.KeyDown += OnInspectorKeyDown;
    }

    private void AddCombo(string name, ComboBox box)
    {
        _inspector.Add(new InspectorField(
            name,
            new EditedText(),
            () => box.SelectedItem as string ?? "",
            text => box.SelectedItem = box.Items.FirstOrDefault(item => item as string == text)));
    }

    private void BindWarmUp()
    {
        WarmUpViewModel warmUp = _view.WarmUp;
        WarmUpPane.Visibility = Shown(warmUp.Visible);
        if (!warmUp.Visible)
        {
            return;
        }
        WarmUpClock.Text = warmUp.ElapsedText;
        WarmUpFailure.Text = warmUp.Failure ?? "";
        for (int i = 0; i < warmUp.StepTitles.Count; i++)
        {
            string line = warmUp.StepLine(i);
            if (i >= WarmUpSteps.Items.Count)
            {
                WarmUpSteps.Items.Add(line);
            }
            else if (WarmUpSteps.Items[i] as string != line)
            {
                WarmUpSteps.Items[i] = line;
            }
        }
    }

    private void BindTable()
    {
        if (ReferenceEquals(_shownRows, _view.Table.Rows))
        {
            return;
        }
        _shownRows = _view.Table.Rows;
        TableSummary.Text = _view.Table.Summary;
        TableHeader.Children.Clear();
        foreach (string column in _view.Table.Columns)
        {
            TextBlock header = Cell(column);
            header.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            TableHeader.Children.Add(header);
        }
        TableList.ItemsSource = _shownRows;
    }

    /// <summary>Fill a row that scrolls into view, under the same column widths as the header.</summary>
    private void OnTableRow(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        if (args.InRecycleQueue
            || args.Item is not TableRow row
            || args.ItemContainer.ContentTemplateRoot is not StackPanel panel)
        {
            return;
        }
        for (int i = 0; i < row.Cells.Count; i++)
        {
            if (i >= panel.Children.Count)
            {
                panel.Children.Add(Cell(""));
            }
            ((TextBlock)panel.Children[i]).Text = row.Cells[i];
        }
        AutomationProperties.SetName(args.ItemContainer, row.Name);
        args.Handled = true;
    }

    private static TextBlock Cell(string text)
    {
        return new TextBlock
        {
            Text = text,
            Width = CellWidth,
            Padding = new Thickness(4, 2, 4, 2),
            TextTrimming = TextTrimming.CharacterEllipsis,
        };
    }

    private string SignalSummary()
    {
        if (_view.State?["signal"] is not JsonObject signal)
        {
            return "Open or drop a record or a session.";
        }
        string unit = signal["unit"]?.GetValue<string>() ?? "";
        return $"{signal["source_name"]}, {signal["n_samples"]} samples, "
            + $"{signal["sample_rate_hz"]} Hz, {(string.IsNullOrWhiteSpace(unit) ? "unit not given" : unit)}";
    }

    private static Visibility Shown(bool visible) => visible ? Visibility.Visible : Visibility.Collapsed;

    private async void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (_allowClose)
        {
            return;
        }
        args.Cancel = true;
        if (_askingToClose)
        {
            return;
        }
        _askingToClose = true;
        try
        {
            if (await _controller.RequestCloseAsync() == CloseChoice.Cancel)
            {
                return;
            }
        }
        finally
        {
            _askingToClose = false;
        }
        _allowClose = true;
        Close();
    }

    private void OnClosed(object sender, WindowEventArgs args)
    {
        _closed = true;
        _pageDebounce.Stop();
        _controller.Dispose();
    }
}
