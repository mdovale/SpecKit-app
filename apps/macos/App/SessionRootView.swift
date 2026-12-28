import SwiftUI
import AppKit
import UniformTypeIdentifiers

struct SessionRootView: View {
    @ObservedObject var model: SessionModel
    @State private var inspectorVisible = true

    var body: some View {
        NavigationSplitView {
            SidebarView(model: model)
                .navigationSplitViewColumnWidth(min: 180, ideal: 220, max: 280)
        } detail: {
            VStack(spacing: 0) {
                if let replay = model.replay {
                    ReplayBanner(model: model, replay: replay)
                }
                if let died = model.engineDiedText {
                    ErrorBanner(text: died, copy: model.copyError, retry: { model.retryCompute() })
                } else if let error = model.errorText, !model.showImport {
                    ErrorBanner(text: error, copy: model.copyError, retry: nil)
                }
                PlotPane(model: model)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                CodeBar(model: model)
            }
        }
        .inspector(isPresented: $inspectorVisible) {
            InspectorView(model: model)
                .inspectorColumnWidth(min: 240, ideal: 280, max: 360)
        }
        .toolbar {
            ToolbarItemGroup {
                Button("Open…") { AppDelegate.shared.openRecord() }
                    .keyboardShortcut("o", modifiers: .command)
                    .accessibilityLabel("Open a record or session")
                Button("Export PNG") { model.exportFigure(format: "png") }
                    .disabled(!(model.can["export"] as? Bool ?? false))
                    .keyboardShortcut("e", modifiers: .command)
                    .accessibilityLabel("Export the figure as PNG")
                Button("Export SVG") { model.exportFigure(format: "svg") }
                    .disabled(!(model.can["export"] as? Bool ?? false))
                Button("Export PDF") { model.exportFigure(format: "pdf") }
                    .disabled(!(model.can["export"] as? Bool ?? false))
                Button("Export Script") { model.exportScript() }
                    .disabled(!(model.can["export_script"] as? Bool ?? false))
                    .accessibilityLabel("Export the Python script")
            }
        }
        .sheet(isPresented: $model.showImport) {
            ImportSheet(model: model)
        }
        .onDrop(of: [.fileURL], isTargeted: nil) { providers in
            guard let provider = providers.first else { return false }
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                let url: URL?
                if let data = item as? Data {
                    url = URL(dataRepresentation: data, relativeTo: nil)
                } else {
                    url = item as? URL
                }
                if let url {
                    DispatchQueue.main.async { AppDelegate.shared.open(url: url) }
                }
            }
            return true
        }
        .frame(minWidth: 900, minHeight: 600)
        .onAppear { model.startEngineIfNeeded() }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didChangeScreenNotification)) { _ in
            if let window = NSApp.keyWindow {
                model.notePageDisplay(
                    size: model.displayedSizeForReload,
                    backingScale: window.backingScaleFactor
                )
            }
        }
    }
}

struct SidebarView: View {
    @ObservedObject var model: SessionModel

    var body: some View {
        List {
            if let signal = model.signal {
                Section("Signal") {
                    labeled("File", signal["source_name"] as? String ?? "")
                    labeled("Samples", "\(signal["n_samples"] as? Int ?? 0)")
                    labeled("Sample rate", rateText(signal))
                    labeled("Unit", unitText(signal["unit"] as? String))
                    if let channel = signal["channel"] as? String {
                        labeled("Channel", channel)
                    }
                }
            } else {
                Text("Open a record to begin.")
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("No record is open")
            }
        }
        .accessibilityLabel("Signal")
    }

    private func labeled(_ name: String, _ value: String) -> some View {
        VStack(alignment: .leading) {
            Text(name).font(.caption).foregroundStyle(.secondary)
            Text(value)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(name), \(value)")
    }

    private func rateText(_ signal: [String: Any]) -> String {
        if let rate = signal["sample_rate_hz"] as? Double {
            return "\(rate) Hz"
        }
        return "rate not given"
    }

    private func unitText(_ unit: String?) -> String {
        if let unit, !unit.isEmpty { return unit }
        return "unit not given"
    }
}

struct PlotPane: View {
    @ObservedObject var model: SessionModel

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                if let result = model.result {
                    Text(result["engine_label"] as? String ?? "")
                        .font(.headline)
                        .accessibilityLabel("Engine, \(result["engine_label"] as? String ?? "")")
                    if result["historical"] as? Bool == true {
                        Text("Saved result, not recomputed")
                            .foregroundStyle(.secondary)
                    }
                    if let notes = result["notes"] as? [String], !notes.isEmpty {
                        Text(notes.joined(separator: "; "))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
            }
            .padding([.horizontal, .top])
            GeometryReader { geo in
                ZStack {
                    Color.white
                    if let data = model.pagePNG, let image = NSImage(data: data) {
                        Image(nsImage: image)
                            .resizable()
                            .scaledToFit()
                            .opacity(model.computing || (model.result?["current"] as? Bool == false && model.result?["historical"] as? Bool == false) ? 0.45 : 1)
                            .accessibilityLabel(pageDescription)
                    } else {
                        Text("The spectrum appears here after a record is confirmed.")
                            .foregroundStyle(.secondary)
                    }
                }
                .background(Color.white)
                .onAppear { report(geo.size) }
                .onChange(of: geo.size) { _, size in report(size) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            SpectrumTable(model: model)
        }
        .padding(.bottom, 4)
    }

    private func report(_ size: CGSize) {
        let scale = NSApp.keyWindow?.backingScaleFactor
            ?? NSScreen.main?.backingScaleFactor
            ?? 2
        model.notePageDisplay(size: size, backingScale: scale)
    }

    private var pageDescription: String {
        let result = model.result ?? [:]
        let summary = result["summary"] as? String ?? "Spectrum"
        let unit = result["asd_unit"] as? String ?? ""
        let band = result["band_label"] as? String ?? ""
        let notes = (result["notes"] as? [String] ?? []).joined(separator: "; ")
        return [summary, unit, band, notes].filter { !$0.isEmpty }.joined(separator: ". ")
    }
}

struct SpectrumTable: View {
    @ObservedObject var model: SessionModel
    @State private var expanded = false

    var body: some View {
        DisclosureGroup("Values", isExpanded: $expanded) {
            if let columns = model.table?["columns"] as? [[String: Any]] {
                let rows = SpectrumTable.rows(from: columns)
                Table(rows) {
                    TableColumnForEach(Array(columns.enumerated()), id: \.offset) { index, column in
                        TableColumn(header(column)) { row in
                            Text(row.cells[index])
                                .font(.caption.monospacedDigit())
                        }
                    }
                }
                .frame(maxHeight: 160)
                .accessibilityLabel("Spectrum table")
            } else {
                Text("No table yet.")
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal)
    }

    private func header(_ column: [String: Any]) -> String {
        let name = column["name"] as? String ?? ""
        let unit = column["unit"] as? String ?? ""
        return unit.isEmpty ? name : "\(name) (\(unit))"
    }

    static func rows(from columns: [[String: Any]]) -> [SpectrumRow] {
        let count = (columns.first?["values"] as? [Any])?.count ?? 0
        return (0..<count).map { row in
            SpectrumRow(
                id: row,
                cells: columns.map { cell($0, row) }
            )
        }
    }

    private static func cell(_ column: [String: Any], _ row: Int) -> String {
        guard let values = column["values"] as? [Any], row < values.count else { return "" }
        if values[row] is NSNull { return "not available" }
        if let number = values[row] as? Double { return String(number) }
        return "\(values[row])"
    }
}

struct SpectrumRow: Identifiable {
    let id: Int
    let cells: [String]
}

struct CodeBar: View {
    @ObservedObject var model: SessionModel

    var body: some View {
        HStack {
            Text(model.python.isEmpty ? "Python appears after a spectrum is computed." : model.python)
                .font(.system(.caption, design: .monospaced))
                .textSelection(.enabled)
                .lineLimit(2)
                .accessibilityLabel("Python, \(model.python)")
            Spacer()
            Button("Copy") { model.copyPython() }
                .keyboardShortcut("c", modifiers: [.command, .option])
                .disabled(model.python.isEmpty)
                .accessibilityLabel("Copy Python")
        }
        .padding(8)
        .background(.bar)
    }
}

struct ReplayBanner: View {
    @ObservedObject var model: SessionModel
    let replay: [String: Any]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.headline)
            if let reasons = replay["reasons"] as? [[String: Any]] {
                ForEach(Array(reasons.enumerated()), id: \.offset) { _, reason in
                    Text(reasonLine(reason))
                        .font(.caption)
                }
            }
            if let change = replay["backend_change"] as? [String: Any] {
                Text("The backend changed from \(String(describing: change["saved"] ?? "")) to \(String(describing: change["current"] ?? "")).")
                    .font(.caption)
            }
            if replay["status"] as? String == "verified",
               let comparison = model.result?["comparison"] as? [[String: Any]]
            {
                Text(comparisonText(comparison))
                    .font(.caption)
            }
            if replay["status"] as? String == "needs_source" {
                Button("Choose the original file") { model.chooseSourceFromBanner() }
            }
            if replay["status"] as? String == "mismatch",
               model.can["recompute_as_new"] as? Bool == true
            {
                Button("Start a new analysis") { model.recomputeAsNew() }
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.thinMaterial)
        .accessibilityElement(children: .combine)
    }

    private var title: String {
        switch replay["status"] as? String {
        case "verified": return "The plan digest matched."
        case "mismatch": return "Replay found a mismatch."
        case "needs_source": return "This linked session needs the original file."
        case "ready": return "Recomputing the saved spectrum."
        case "needs_engine": return "Waiting for the engine."
        default: return "Replay"
        }
    }

    private func reasonLine(_ reason: [String: Any]) -> String {
        var parts = [reason["message"] as? String ?? ""]
        if let saved = reason["saved"], !(saved is NSNull) {
            parts.append("saved \(saved)")
        }
        if let current = reason["current"], !(current is NSNull) {
            parts.append("current \(current)")
        }
        return parts.filter { !$0.isEmpty }.joined(separator: "; ")
    }

    private func comparisonText(_ rows: [[String: Any]]) -> String {
        var largest = 0.0
        var name = ""
        var bin = 0
        for row in rows {
            let error = row["absolute_error"] as? Double ?? 0
            if error >= largest {
                largest = error
                name = row["array"] as? String ?? ""
                bin = row["bin"] as? Int ?? 0
            }
        }
        return "Largest difference \(largest) in \(name) at bin \(bin)."
    }
}

struct ErrorBanner: View {
    let text: String
    let copy: () -> Void
    let retry: (() -> Void)?

    var body: some View {
        HStack {
            Text(text)
            Spacer()
            Button("Copy", action: copy)
            if let retry {
                Button("Compute again", action: retry)
            }
        }
        .padding(8)
        .background(Color.red.opacity(0.12))
        .accessibilityLabel(text)
    }
}
