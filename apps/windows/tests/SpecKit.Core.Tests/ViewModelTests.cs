using System.Text.Json.Nodes;
using SpecKit.Core.ViewModels;
using Xunit;

namespace SpecKit.Core.Tests;

public class ViewModelTests
{
    [Fact]
    public void Missing_rate_is_a_question_not_a_guess()
    {
        var draft = new JsonObject
        {
            ["name"] = "record.csv",
            ["can_confirm"] = false,
            ["needs"] = new JsonArray { "rate" },
            ["sample_rate_hz"] = null,
            ["unit"] = "",
            ["gain"] = 1.0,
            ["offset"] = 0.0,
            ["csv_header"] = "detect",
            ["findings"] = new JsonArray(),
            ["channels"] = new JsonArray(),
        };
        var view = new ImportDraftViewModel();
        view.Apply(draft);
        Assert.False(view.CanConfirm);
        Assert.Contains("not known", view.RateQuestion);
        Assert.Null(view.SampleRateHz);
        Assert.Equal("unit not given", view.UnitText);
    }

    [Fact]
    public void Findings_use_count_and_first_index()
    {
        var finding = new JsonObject
        {
            ["kind"] = "nan",
            ["count"] = 2,
            ["first_index"] = 17,
        };
        Assert.Equal("2 NaN values, first at sample 17", FindingText.Describe(finding));
    }

    [Fact]
    public void Table_null_is_not_available()
    {
        Assert.Equal("not available", TableViewModel.Format(null));
    }

    [Fact]
    public void Band_label_is_sigma_width()
    {
        var inspector = new InspectorViewModel();
        inspector.Apply(new JsonObject
        {
            ["start"] = 0,
            ["stop"] = 8000,
            ["settings"] = new JsonObject { ["Jdes"] = 40, ["win"] = "kaiser" },
            ["uncertainty"] = new JsonObject { ["kind"] = "analytic", ["sigma"] = 2 },
        });
        Assert.Equal("±2 sigma analytic width", inspector.BandLabel);
        Assert.DoesNotContain("confidence", inspector.BandLabel, StringComparison.OrdinalIgnoreCase);
    }

    [Fact]
    public void Historical_result_is_saved_not_recomputed()
    {
        var view = new SessionViewModel();
        view.ApplyState(new JsonObject
        {
            ["title"] = "record.speckitsession",
            ["dirty"] = false,
            ["python"] = "compute_spectrum(...)",
            ["analysis"] = new JsonObject
            {
                ["start"] = 0,
                ["stop"] = 8,
                ["settings"] = new JsonObject(),
                ["uncertainty"] = new JsonObject { ["kind"] = "analytic", ["sigma"] = 1 },
            },
            ["result"] = new JsonObject
            {
                ["current"] = false,
                ["historical"] = true,
                ["engine_label"] = "Numba",
                ["plan_digest"] = "abc",
                ["bins"] = 33,
                ["asd_unit"] = "V/√Hz",
                ["band_label"] = "±1 sigma analytic width",
                ["notes"] = new JsonArray(),
                ["summary"] = "33 bins",
            },
            ["replay"] = new JsonObject
            {
                ["status"] = "ready",
                ["reasons"] = new JsonArray(),
            },
            ["can"] = new JsonObject
            {
                ["compute"] = true,
                ["export"] = false,
                ["save"] = true,
                ["export_script"] = true,
                ["recompute_as_new"] = false,
            },
        });
        Assert.True(view.SavedNotRecomputed);
        Assert.Contains("Saved result, not recomputed", view.StatusBanner);
        Assert.DoesNotContain("abc", view.StatusBanner);
        Assert.Equal("Numba", view.EngineLabel);
        Assert.Contains("33 bins", view.PageDescription);
    }

    [Fact]
    public void Confirm_stays_disabled_until_draft_allows_it()
    {
        var view = new ImportDraftViewModel();
        view.Apply(new JsonObject
        {
            ["name"] = "a.npy",
            ["can_confirm"] = false,
            ["needs"] = new JsonArray { "channel" },
            ["unit"] = "V",
            ["gain"] = 1.0,
            ["offset"] = 0.0,
            ["findings"] = new JsonArray(),
            ["channels"] = new JsonArray { new JsonObject { ["name"] = "x" } },
        });
        Assert.False(view.CanConfirm);
        Assert.Contains("Choose the channel", view.ChannelQuestion);
    }

    [Fact]
    public void An_unchanged_import_text_sends_nothing()
    {
        ImportDraftViewModel draft = Draft();
        foreach (string field in new[]
        {
            ImportFields.Channel, ImportFields.Rate, ImportFields.Interval, ImportFields.TimeColumn,
            ImportFields.StartTime, ImportFields.Header, ImportFields.Unit, ImportFields.Gain,
            ImportFields.Offset, ImportFields.Repairs,
        })
        {
            Assert.Null(ImportFields.Command(draft, field, ImportFields.Text(draft, field), out string? error));
            Assert.Null(error);
        }
        Assert.Null(ImportFields.Command(draft, ImportFields.Rate, "100.0", out _));
    }

    [Fact]
    public void A_typed_rate_and_a_time_column_replace_each_other()
    {
        ImportDraftViewModel draft = Draft();
        JsonObject rate = ImportFields.Command(draft, ImportFields.Rate, "20", out _)!;
        Assert.True(rate.ContainsKey("time_column"));
        Assert.Null(rate["time_column"]);
        JsonObject column = ImportFields.Command(draft, ImportFields.TimeColumn, "other", out _)!;
        Assert.Equal("other", column["time_column"]!.GetValue<string>());
        Assert.True(column.ContainsKey("sample_rate_hz"));
        Assert.Null(column["sample_rate_hz"]);
    }

    [Theory]
    [InlineData("start", "", "Start sample must be a whole number.")]
    [InlineData("stop", "8.5", "Stop sample must be a whole number.")]
    [InlineData("Jdes", "", "Jdes must be a whole number.")]
    [InlineData("olap", "half", "olap must be a number.")]
    [InlineData("psll", "NaN", "psll must be a number.")]
    [InlineData("win", " ", "win must not be empty.")]
    public void A_blank_or_invalid_setting_is_refused(string field, string text, string message)
    {
        InspectorViewModel inspector = Inspector();
        Assert.Null(inspector.Command(new Dictionary<string, string> { [field] = text }, out string? error));
        Assert.Equal(message, error);
    }

    [Fact]
    public void Only_changed_settings_are_sent()
    {
        InspectorViewModel inspector = Inspector();
        JsonObject command = inspector.Command(
            new Dictionary<string, string> { ["start"] = "0", ["Jdes"] = "50", ["olap"] = "default" }, out _)!;
        Assert.Equal("""{"settings":{"Jdes":50}}""", command.ToJsonString());
    }

    [Fact]
    public void Typed_text_survives_a_state_update()
    {
        var text = new EditedText();
        text.Apply("500");
        Assert.Equal("500", text.Text);
        text.Text = "40";
        text.Apply("500");
        Assert.Equal("40", text.Text);
        text.Apply("40");
        text.Apply("80");
        Assert.Equal("80", text.Text);
        text.Text = "41";
        text.Apply("500", reset: true);
        Assert.Equal("500", text.Text);
    }

    [Fact]
    public void A_new_table_is_a_new_list()
    {
        var table = new TableViewModel();
        JsonObject data = JsonNode.Parse(
            """{"summary":"1 bin","columns":[{"name":"f","unit":"Hz","values":[0.5]},{"name":"nu","unit":"","values":[null]}]}""")!
            .AsObject();
        table.Apply(data);
        IReadOnlyList<TableRow> first = table.Rows;
        table.Apply(data);
        Assert.NotSame(first, table.Rows);
        Assert.Equal("f (Hz) 0.5, nu not available", table.Rows[0].Name);
    }

    private static ImportDraftViewModel Draft()
    {
        var view = new ImportDraftViewModel();
        view.Apply(JsonNode.Parse(
            """
            {"name":"a.csv","format":"csv","can_confirm":true,"needs":[],"channel":"x",
             "channels":[{"name":"t"},{"name":"x"}],"sample_rate_hz":100.0,"sample_interval_s":null,
             "time_column":"t","start_time":null,"csv_header":"detect","unit":"","gain":1.0,"offset":0.0,
             "repairs":[],"findings":[]}
            """)!.AsObject());
        return view;
    }

    private static InspectorViewModel Inspector()
    {
        var inspector = new InspectorViewModel();
        inspector.Apply(JsonNode.Parse(
            """
            {"start":0,"stop":8000,"uncertainty":{"kind":"analytic","sigma":1},
             "settings":{"Jdes":500,"Kdes":100,"win":"kaiser","psll":200,"order":0,"olap":"default",
                         "scheduler":"vectorized_ltf"}}
            """)!.AsObject());
        return inspector;
    }
}
