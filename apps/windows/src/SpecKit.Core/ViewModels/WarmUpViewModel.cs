namespace SpecKit.Core.ViewModels;

public sealed class WarmUpViewModel
{
    public bool Visible { get; set; }
    public string CurrentTitle { get; set; } = "";
    public string ElapsedText { get; set; } = "0.0 s";
    public string? Failure { get; set; }
    public int RunningIndex { get; set; } = -1;
    public List<string> StepTitles { get; } = [];

    public void Start(IEnumerable<string> titles)
    {
        StepTitles.Clear();
        StepTitles.AddRange(titles);
        Visible = false;
        Failure = null;
        RunningIndex = titles.Any() ? 0 : -1;
        CurrentTitle = titles.FirstOrDefault() ?? "";
        ElapsedText = "0.0 s";
    }

    public void Tick(string title, double elapsedSeconds, bool show)
    {
        CurrentTitle = title;
        ElapsedText = $"{elapsedSeconds:0.0} s";
        if (show)
        {
            Visible = true;
        }
    }

    public string StepLine(int index)
    {
        if (index < 0 || index >= StepTitles.Count)
        {
            return "";
        }
        string mark = index == RunningIndex ? "running" : index < RunningIndex ? "done" : "waiting";
        return $"{StepTitles[index]} ({mark})";
    }
}
