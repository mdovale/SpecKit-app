namespace SpecKit.Core.ViewModels;

/// <summary>One table row. The list builds only the rows on screen.</summary>
public sealed class TableRow
{
    public TableRow(IReadOnlyList<string> columns, IReadOnlyList<string> cells)
    {
        Cells = cells;
        Name = string.Join(", ", cells.Select((cell, i) => columns[i] + " " + cell));
    }

    public IReadOnlyList<string> Cells { get; }

    /// <summary>The whole row as a screen reader reads it.</summary>
    public string Name { get; }
}
