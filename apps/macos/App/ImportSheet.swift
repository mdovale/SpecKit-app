import SwiftUI

struct ImportSheet: View {
    @ObservedObject var model: SessionModel
    @State private var rateText = ""
    @State private var intervalText = ""
    @State private var unit = ""
    @State private var gain = "1"
    @State private var offset = "0"
    @State private var channel = ""
    @State private var timeColumn = ""
    @State private var startTime = ""
    @State private var csvHeader = "detect"
    @State private var repairNaN = false
    @State private var useInterval = false
    @State private var useTimeColumn = false
    @FocusState private var focused: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Confirm the import")
                .font(.title2)
            if let error = model.importErrorText {
                Text(error)
                    .foregroundStyle(.red)
                    .accessibilityLabel("Import error, \(error)")
            }
            if let draft = model.draft {
                Text(draft["name"] as? String ?? "")
                findings(draft)
                needs(draft)
                channelPicker(draft)
                rateFields(draft)
                csvFields(draft)
                startTimeField
                labeledField("Unit", field: "unit", text: $unit)
                labeledField("Gain", field: "gain", text: $gain)
                Text("The engine uses gain × sample + offset.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                labeledField("Offset", field: "offset", text: $offset)
                Toggle("Repair NaN and infinity by interpolation", isOn: $repairNaN)
                    .onChange(of: repairNaN) { _, on in
                        model.configureDraft(["repairs": on ? [["kind": "interpolate_nonfinite"]] : []])
                    }
            }
            HStack {
                Button("Cancel") { model.discardImport() }
                    .keyboardShortcut(.cancelAction)
                Spacer()
                Button("Confirm") {
                    model.commitAllImportFields()
                    model.confirmImport()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!canConfirm)
            }
        }
        .padding(20)
        .frame(minWidth: 420)
        .onAppear(perform: load)
        .onChange(of: focused) { old, _ in
            if let old { model.commitImportField(old) }
        }
        .accessibilityLabel("Import confirmation")
    }

    private var canConfirm: Bool {
        (model.draft?["can_confirm"] as? Bool ?? false) && model.importFieldErrors.isEmpty
    }

    private func load() {
        guard let draft = model.draft else { return }
        if let rate = draft["sample_rate_hz"] as? Double { rateText = String(rate) }
        if let interval = draft["sample_interval_s"] as? Double {
            intervalText = String(interval)
            useInterval = true
        }
        unit = draft["unit"] as? String ?? ""
        if let value = draft["gain"] as? Double { gain = String(value) }
        if let value = draft["offset"] as? Double { offset = String(value) }
        channel = draft["channel"] as? String ?? ""
        csvHeader = draft["csv_header"] as? String ?? "detect"
        timeColumn = draft["time_column"] as? String ?? ""
        useTimeColumn = !timeColumn.isEmpty
        if let start = draft["start_time"] as? [String: Any] {
            if start["kind"] as? String == "seconds", let value = start["value"] as? Double {
                startTime = String(value)
            } else if let value = start["value"] as? String {
                startTime = value
            }
        }
        repairNaN = !((draft["repairs"] as? [Any]) ?? []).isEmpty
    }

    private var startTimeField: some View {
        labeledField("Start time (seconds or RFC 3339)", field: "start_time", text: $startTime)
            .disabled(useTimeColumn)
    }

    private func labeledField(_ title: String, field: String, text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            TextField(title, text: text)
                .accessibilityLabel(title)
                .focused($focused, equals: field)
                .onChange(of: text.wrappedValue) { _, value in
                    model.noteImportText(field, value)
                }
                .onSubmit { model.commitImportField(field) }
            if let error = model.importFieldErrors[field] {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .accessibilityLabel(error)
            }
        }
    }

    @ViewBuilder
    private func findings(_ draft: [String: Any]) -> some View {
        let items = draft["findings"] as? [[String: Any]] ?? []
        if items.isEmpty {
            Text("No findings.")
        } else {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                Text(findingText(item))
            }
        }
    }

    private func findingText(_ item: [String: Any]) -> String {
        let kind = item["kind"] as? String ?? "finding"
        let count = item["count"] as? Int ?? 0
        let first = item["first_index"] as? Int ?? 0
        switch kind {
        case "nan":
            return "\(count) NaN value\(count == 1 ? "" : "s"), first at index \(first)."
        case "infinity":
            return "\(count) infinite value\(count == 1 ? "" : "s"), first at index \(first)."
        case "gaps":
            return "\(count) gap\(count == 1 ? "" : "s") in the time column, first at index \(first)."
        case "non_uniform_timestamps":
            return "\(count) non-uniform timestamp\(count == 1 ? "" : "s"), first at index \(first)."
        case "clipping":
            return "Clipping warning: \(count) run\(count == 1 ? "" : "s"), first at index \(first)."
        default:
            return "\(kind): count \(count), first index \(first)."
        }
    }

    @ViewBuilder
    private func needs(_ draft: [String: Any]) -> some View {
        let needs = draft["needs"] as? [String] ?? []
        if needs.contains("channel") {
            Text("Which channel should be analyzed?")
                .foregroundStyle(.primary)
        }
        if needs.contains("rate") {
            Text("What is the sample rate, sample interval, or time column?")
                .foregroundStyle(.primary)
        }
    }

    @ViewBuilder
    private func channelPicker(_ draft: [String: Any]) -> some View {
        let channels = draft["channels"] as? [[String: Any]] ?? []
        let names = channels.compactMap { $0["name"] as? String }
        if names.count > 1 || (draft["needs"] as? [String] ?? []).contains("channel") {
            Picker("Channel", selection: $channel) {
                Text("Choose a channel").tag("")
                ForEach(names, id: \.self) { name in
                    Text(name).tag(name)
                }
            }
            .onChange(of: channel) { _, value in
                if !value.isEmpty { model.configureDraft(["channel": value]) }
            }
            .accessibilityLabel("Channel")
        }
    }

    @ViewBuilder
    private func rateFields(_ draft: [String: Any]) -> some View {
        let origin = draft["rate_origin"] as? String
        if origin == "file" {
            Text("Sample rate from the file: \(draft["sample_rate_hz"] as? Double ?? 0) Hz")
        } else {
            Toggle("Use a sample interval", isOn: $useInterval)
                .onChange(of: useInterval) { _, on in
                    model.setImportSwitch("use_interval", on: on)
                    if on {
                        rateText = ""
                    } else {
                        intervalText = ""
                    }
                }
            if useInterval {
                labeledField("Sample interval (s)", field: "sample_interval_s", text: $intervalText)
            } else {
                labeledField("Sample rate (Hz)", field: "sample_rate_hz", text: $rateText)
            }
        }
    }

    @ViewBuilder
    private func csvFields(_ draft: [String: Any]) -> some View {
        let format = draft["format"] as? String
        if format == "csv" || format == "tsv" {
            Picker("Header", selection: $csvHeader) {
                Text("Detect").tag("detect")
                Text("Present").tag("present")
                Text("Absent").tag("absent")
            }
            .onChange(of: csvHeader) { _, value in model.configureDraft(["csv_header": value]) }
            Toggle("Use a time column", isOn: $useTimeColumn)
                .onChange(of: useTimeColumn) { _, on in
                    model.setImportSwitch("use_time_column", on: on)
                    if !on { timeColumn = "" }
                    if on { startTime = "" }
                }
            if useTimeColumn {
                let names = (draft["channels"] as? [[String: Any]] ?? []).compactMap { $0["name"] as? String }
                Picker("Time column", selection: $timeColumn) {
                    Text("Choose a column").tag("")
                    ForEach(names, id: \.self) { Text($0).tag($0) }
                }
                .onChange(of: timeColumn) { _, value in
                    if !value.isEmpty { model.configureDraft(["time_column": value]) }
                }
            }
        }
    }
}
