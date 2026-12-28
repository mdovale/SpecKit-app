import SwiftUI

struct InspectorView: View {
    @ObservedObject var model: SessionModel
    @State private var start = ""
    @State private var stop = ""
    @State private var jdes = ""
    @State private var kdes = ""
    @State private var win = "kaiser"
    @State private var psll = ""
    @State private var olap = ""
    @State private var order = ""
    @State private var scheduler = "vectorized_ltf"
    @State private var kind = "analytic"
    @State private var sigma = 1
    @FocusState private var focused: String?

    var body: some View {
        Form {
            Section("Range") {
                inspectorField("Start sample", field: "start", text: $start)
                inspectorField("Stop sample", field: "stop", text: $stop)
            }
            Section("Uncertainty") {
                Picker("Uncertainty kind", selection: $kind) {
                    Text("analytic").tag("analytic")
                    Text("empirical").tag("empirical")
                }
                .onChange(of: kind) { _, value in model.applyInspector(kind: value, sigma: sigma) }
                Picker("Band width", selection: $sigma) {
                    Text("±1 sigma").tag(1)
                    Text("±2 sigma").tag(2)
                    Text("±3 sigma").tag(3)
                }
                .onChange(of: sigma) { _, value in model.applyInspector(kind: kind, sigma: value) }
            }
            Section("SpectrumAnalyzer") {
                inspectorField("Jdes", field: "Jdes", text: $jdes)
                inspectorField("Kdes", field: "Kdes", text: $kdes)
                inspectorField("win", field: "win", text: $win)
                inspectorField("psll", field: "psll", text: $psll)
                inspectorField("olap", field: "olap", text: $olap)
                inspectorField("order", field: "order", text: $order)
                inspectorField("scheduler", field: "scheduler", text: $scheduler)
            }
            Button("Apply") { model.applyInspector(kind: kind, sigma: sigma, force: true) }
                .keyboardShortcut(.return, modifiers: .command)
        }
        .formStyle(.grouped)
        .padding(8)
        .onAppear(perform: load)
        .onChange(of: model.state["revision"] as? Int) { _, _ in load() }
        .onChange(of: focused) { old, _ in
            if old != nil { model.applyInspector(kind: kind, sigma: sigma) }
        }
        .accessibilityLabel("Inspector")
    }

    private func inspectorField(_ title: String, field: String, text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            TextField(title, text: text)
                .accessibilityLabel(title)
                .focused($focused, equals: field)
                .onChange(of: text.wrappedValue) { _, value in
                    model.noteInspectorText(field, value)
                }
                .onSubmit { model.applyInspector(kind: kind, sigma: sigma, force: true) }
            if let error = model.inspectorFieldErrors[field] {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
    }

    private func load() {
        func shown(_ field: String, _ value: String) -> String {
            model.pendingInspectorText(field) ?? value
        }
        let analysis = model.state["analysis"] as? [String: Any] ?? [:]
        start = shown("start", "\(analysis["start"] as? Int ?? 0)")
        stop = shown("stop", "\(analysis["stop"] as? Int ?? 0)")
        let settings = analysis["settings"] as? [String: Any] ?? [:]
        jdes = shown("Jdes", "\(settings["Jdes"] ?? "")")
        kdes = shown("Kdes", "\(settings["Kdes"] ?? "")")
        win = shown("win", "\(settings["win"] ?? "kaiser")")
        psll = shown("psll", "\(settings["psll"] ?? "")")
        olap = shown("olap", "\(settings["olap"] ?? "")")
        order = shown("order", "\(settings["order"] ?? "")")
        scheduler = shown("scheduler", "\(settings["scheduler"] ?? "vectorized_ltf")")
        let uncertainty = analysis["uncertainty"] as? [String: Any] ?? [:]
        kind = uncertainty["kind"] as? String ?? "analytic"
        sigma = uncertainty["sigma"] as? Int ?? 1
    }
}
