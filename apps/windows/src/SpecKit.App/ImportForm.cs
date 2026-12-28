using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using SpecKit.Core.ViewModels;

namespace SpecKit.App;

/// <summary>
/// The import dialog. A field is sent shortly after typing stops, when it
/// loses focus, and again before the import is confirmed.
/// </summary>
internal sealed class ImportForm
{
    private readonly SessionViewModel _view;
    private readonly Func<string, string, Task<string?>> _commit;
    private readonly Dictionary<string, Field> _fields = new(StringComparer.Ordinal);
    private readonly Dictionary<string, string> _errors = new(StringComparer.Ordinal);
    private readonly SemaphoreSlim _sending = new(1, 1);
    private readonly DispatcherTimer _typing = new() { Interval = TimeSpan.FromMilliseconds(350) };
    private readonly StackPanel _panel = new() { Spacing = 8 };
    private readonly TextBlock _name = Line("File");
    private readonly TextBlock _question = Line("What the import still needs");
    private readonly TextBlock _findings = Line("Findings");
    private readonly TextBlock _error = Line("Import error");
    private bool _binding;
    private bool _closed;

    private sealed record Field(EditedText Edit, Control Control, Func<string> Read, Action<string> Write);

    public ImportForm(SessionViewModel view, Func<string, string, Task<string?>> commit, string? refusal)
    {
        _view = view;
        _commit = commit;
        _panel.Children.Add(_name);
        _panel.Children.Add(_question);
        _panel.Children.Add(_error);
        AddCombo(ImportFields.Channel, "Channel");
        AddBox(ImportFields.Rate, "Sample rate (Hz)");
        AddBox(ImportFields.Interval, "Sample interval (s)");
        AddCombo(ImportFields.TimeColumn, "Time column");
        AddBox(ImportFields.StartTime, "Start time (s, or RFC 3339)");
        AddCombo(ImportFields.Header, "CSV header", "detect", "present", "absent");
        AddBox(ImportFields.Unit, "Unit").PlaceholderText = "unit not given";
        AddBox(ImportFields.Gain, "Gain");
        AddBox(ImportFields.Offset, "Offset");
        AddRepair();
        _panel.Children.Add(_findings);
        Dialog = new ContentDialog
        {
            Title = "Confirm import",
            Content = new ScrollViewer { Content = _panel, MaxHeight = 480, Padding = new Thickness(0, 0, 16, 0) },
            PrimaryButtonText = "Confirm",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        Dialog.PrimaryButtonClick += OnConfirm;
        Dialog.Closed += (_, _) =>
        {
            _closed = true;
            _typing.Stop();
        };
        _typing.Tick += async (_, _) =>
        {
            _typing.Stop();
            await SendAllAsync();
        };
        Bind();
        _error.Text = refusal ?? "";
    }

    public ContentDialog Dialog { get; }

    private async void OnConfirm(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        ContentDialogButtonClickDeferral deferral = args.GetDeferral();
        try
        {
            _typing.Stop();
            await SendAllAsync();
            args.Cancel = _errors.Count > 0 || !_view.Draft.CanConfirm;
        }
        finally
        {
            deferral.Complete();
        }
    }

    /// <summary>Send each field in turn. A field equal to the draft sends nothing.</summary>
    private async Task SendAllAsync()
    {
        foreach (string name in _fields.Keys.ToList())
        {
            await SendAsync(name);
        }
    }

    private async Task SendAsync(string name)
    {
        await _sending.WaitAsync();
        try
        {
            if (_closed)
            {
                return;
            }
            string? error = await _commit(name, _fields[name].Read());
            if (error is null)
            {
                _errors.Remove(name);
            }
            else
            {
                _errors[name] = error;
            }
            Bind();
        }
        finally
        {
            _sending.Release();
        }
    }

    private void Bind()
    {
        ImportDraftViewModel draft = _view.Draft;
        if (draft.Draft is null)
        {
            return;
        }
        _binding = true;
        try
        {
            foreach ((string name, Field field) in _fields)
            {
                string shown = field.Read();
                if (ImportFields.Command(draft, name, shown, out string? error) is null && error is null)
                {
                    field.Edit.Accept(shown);
                }
                else
                {
                    field.Edit.Text = shown;
                    field.Edit.Apply(ImportFields.Text(draft, name));
                }
                // Another header choice renames the columns.
                bool rebuilt = name switch
                {
                    ImportFields.Channel => SetItems(field.Control, draft.Channels),
                    ImportFields.TimeColumn => SetItems(field.Control, draft.Channels.Prepend("")),
                    _ => false,
                };
                if (rebuilt || field.Edit.Text != shown)
                {
                    field.Write(field.Edit.Text);
                }
                if (name is ImportFields.TimeColumn or ImportFields.Header)
                {
                    field.Control.Visibility = draft.IsTable ? Visibility.Visible : Visibility.Collapsed;
                }
            }
        }
        finally
        {
            _binding = false;
        }
        _name.Text = draft.Name;
        _question.Text = string.Join(
            " ", new[] { draft.ChannelQuestion, draft.RateQuestion }.Where(text => text.Length > 0));
        _findings.Text = string.Join("\n", draft.Findings);
        _error.Text = string.Join(" ", _errors.Values.Distinct());
        Dialog?.IsPrimaryButtonEnabled = draft.CanConfirm && _errors.Count == 0;
    }

    private static bool SetItems(Control control, IEnumerable<string> names)
    {
        ItemCollection items = ((ComboBox)control).Items;
        List<string> wanted = names.ToList();
        if (wanted.SequenceEqual(items.Select(item => item as string)))
        {
            return false;
        }
        items.Clear();
        wanted.ForEach(items.Add);
        return true;
    }

    private TextBox AddBox(string name, string header)
    {
        var box = new TextBox { Header = header };
        AutomationProperties.SetName(box, header);
        box.TextChanged += (_, _) =>
        {
            if (!_binding)
            {
                _typing.Stop();
                _typing.Start();
            }
        };
        box.LostFocus += async (_, _) => await SendAsync(name);
        _fields[name] = new Field(new EditedText(), box, () => box.Text, text => box.Text = text);
        _panel.Children.Add(box);
        return box;
    }

    private void AddCombo(string name, string header, params string[] items)
    {
        var box = new ComboBox { Header = header, MinWidth = 240 };
        AutomationProperties.SetName(box, header);
        foreach (string item in items)
        {
            box.Items.Add(item);
        }
        box.SelectionChanged += async (_, _) =>
        {
            if (!_binding)
            {
                await SendAsync(name);
            }
        };
        _fields[name] = new Field(
            new EditedText(),
            box,
            () => box.SelectedItem as string ?? "",
            text => box.SelectedItem = box.Items.FirstOrDefault(item => item as string == text));
        _panel.Children.Add(box);
    }

    private void AddRepair()
    {
        var box = new CheckBox { Content = "Repair NaN and infinity by interpolation" };
        box.Click += async (_, _) => await SendAsync(ImportFields.Repairs);
        _fields[ImportFields.Repairs] = new Field(
            new EditedText(),
            box,
            () => box.IsChecked == true ? ImportFields.Interpolate : "",
            text => box.IsChecked = text.Length > 0);
        _panel.Children.Add(box);
    }

    private static TextBlock Line(string name)
    {
        var line = new TextBlock { TextWrapping = TextWrapping.Wrap };
        AutomationProperties.SetName(line, name);
        return line;
    }
}
