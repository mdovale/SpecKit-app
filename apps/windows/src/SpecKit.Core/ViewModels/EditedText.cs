namespace SpecKit.Core.ViewModels;

/// <summary>
/// One text field that shows a stored value and can hold typed text.
/// A new stored value replaces the text unless a person has changed it.
/// </summary>
public sealed class EditedText
{
    private string _applied = "";

    public string Text { get; set; } = "";

    /// <summary>The text already means the stored value, for example "20.0" for 20.</summary>
    public void Accept(string text)
    {
        Text = text;
        _applied = text;
    }

    public void Apply(string value, bool reset = false)
    {
        if (reset || Text == _applied)
        {
            Text = value;
        }
        _applied = value;
    }
}
