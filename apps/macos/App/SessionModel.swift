import AppKit
import Combine
import Foundation

@MainActor
final class SessionModel: ObservableObject, @unchecked Sendable {
    weak var document: SessionDocument?
    let flow: SessionFlow
    let ui: SessionUI

    @Published var state: [String: Any] = [:]
    @Published var pagePNG: Data?
    @Published var table: [String: Any]?
    @Published var computing = false
    @Published var errorText: String?
    @Published var importErrorText: String?
    @Published var engineDiedText: String?
    @Published var showImport = false
    @Published var pendingStorage: String?
    @Published var askSource = false
    @Published var sourceAskCancelled = false
    @Published var importFieldErrors: [String: String] = [:]
    @Published var inspectorFieldErrors: [String: String] = [:]
    @Published var pagePixelSize: CGSize = .zero
    var displayedSizeForReload: CGSize { displayedPageSize }

    private let work = DispatchQueue(label: "org.speckit.macos.session")
    private var autoCompute = false
    private var keepEditedAfterFailedSave = false
    private var resolvingSource = false
    private var pageRequestInFlight = false
    private var pageRequestQueued = false
    private var pageDebounce: DispatchWorkItem?
    private var displayedPageSize = CGSize(width: 246, height: 180)
    private var displayedBackingScale: CGFloat = 2
    private var pendingImport: [String: Any] = [:]
    private var pendingImportText: [String: String] = [:]
    private var importDebounce: DispatchWorkItem?
    private var pendingInspector: [String: String] = [:]
    private var accessedSource: URL?
    private(set) var computeStarts = 0
    private(set) var lastComputeError: String?

    init(flow: SessionFlow = SessionFlow(), ui: SessionUI? = nil) {
        self.flow = flow
        self.ui = ui ?? LiveSessionUI()
    }

    var stateStorage: String? { JSONValue.string(state, "storage") }
    var dirty: Bool { keepEditedAfterFailedSave || (state["dirty"] as? Bool ?? false) }
    var draft: [String: Any]? { JSONValue.dict(state, "draft") }
    var result: [String: Any]? { JSONValue.dict(state, "result") }
    var replay: [String: Any]? { JSONValue.dict(state, "replay") }
    var signal: [String: Any]? { JSONValue.dict(state, "signal") }
    var can: [String: Any] { JSONValue.dict(state, "can") ?? [:] }
    var python: String { JSONValue.string(state, "python") ?? "" }
    var engine: [String: Any]? { JSONValue.dict(state, "engine") }
    var isEmptyUntitled: Bool {
        signal == nil && draft == nil && document?.fileURL == nil
    }

    func refresh() {
        work.async { [weak self] in
            guard let self else { return }
            do {
                let state = try self.flow.host.state()
                DispatchQueue.main.async { self.apply(state) }
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func apply(_ state: [String: Any]) {
        self.state = state
        document?.updateChangeCount(dirty ? .changeDone : .changeCleared)
        document?.windowControllers.forEach { $0.synchronizeWindowTitleWithDocumentName() }
        showImport = draft != nil
        if draft == nil {
            importErrorText = nil
        }
        loadPage()
        loadTable()
        if replay?["status"] as? String == "needs_source" {
            resolveLinkedSource()
        }
        if autoCompute, can["compute"] as? Bool == true, draft == nil, signal != nil {
            autoCompute = false
            compute()
        }
        objectWillChange.send()
    }

    func importRecord(data: Data, name: String, path: String?) throws {
        if Thread.isMainThread {
            try waitForWork {
                try self.importOnWork(data: data, name: name, path: path)
                return try self.flow.host.state()
            }
            return
        }
        try importOnWork(data: data, name: name, path: path)
        let state = try flow.host.state()
        DispatchQueue.main.sync { self.apply(state) }
    }

    func importRecordAsync(data: Data, name: String, path: String?) {
        work.async { [weak self] in
            guard let self else { return }
            do {
                try self.importOnWork(data: data, name: name, path: path)
                let state = try self.flow.host.state()
                DispatchQueue.main.async {
                    self.errorText = nil
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func openSession(data: Data, name: String) throws {
        if Thread.isMainThread {
            try waitForWork {
                _ = try self.flow.host.call(["op": "open", "name": name], payload: data)
                return try self.flow.host.state()
            }
            startEngineIfNeeded()
            return
        }
        _ = try flow.host.call(["op": "open", "name": name], payload: data)
        let state = try flow.host.state()
        DispatchQueue.main.sync {
            self.apply(state)
            self.startEngineIfNeeded()
        }
    }

    private final class WorkResult: @unchecked Sendable {
        var state: [String: Any]?
        var error: Error?
    }

    private func waitForWork(_ body: @escaping @Sendable () throws -> [String: Any]) throws {
        let result = WorkResult()
        let done = DispatchSemaphore(value: 0)
        work.async {
            do {
                result.state = try body()
            } catch {
                result.error = error
            }
            done.signal()
        }
        while done.wait(timeout: .now()) == .timedOut {
            RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
        if let error = result.error { throw error }
        if let state = result.state { apply(state) }
    }

    func openSessionAsync(data: Data, name: String) {
        work.async { [weak self] in
            guard let self else { return }
            do {
                _ = try self.flow.host.call(["op": "open", "name": name], payload: data)
                let state = try self.flow.host.state()
                DispatchQueue.main.async {
                    self.errorText = nil
                    self.apply(state)
                    self.startEngineIfNeeded()
                }
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func startEngineIfNeeded() {
        work.async { [weak self] in
            guard let self else { return }
            do {
                if JSONValue.dict(try self.flow.host.state(), "engine") == nil {
                    _ = try self.flow.describeAndSetEngine()
                }
                let state = try self.flow.host.state()
                let ready = JSONValue.dict(state, "replay")?["status"] as? String == "ready"
                DispatchQueue.main.async {
                    if ready {
                        self.autoCompute = true
                    }
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async { self.handleEngineFailure(error) }
            }
        }
    }

    func setEngine(_ record: [String: Any]) {
        let payload = (try? JSONValue.data(record)) ?? Data()
        work.async { [weak self] in
            guard let self else { return }
            do {
                let engine = try JSONValue.object(payload)
                _ = try self.flow.host.call(["op": "set_engine", "engine": engine])
                let state = try self.flow.host.state()
                DispatchQueue.main.async { self.apply(state) }
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func compute() {
        guard !computing else { return }
        computing = true
        computeStarts += 1
        work.async { [weak self] in
            guard let self else { return }
            do {
                if JSONValue.dict(try self.flow.host.state(), "engine") == nil {
                    _ = try self.flow.describeAndSetEngine()
                }
                let state = try self.flow.runCompute()
                DispatchQueue.main.async {
                    self.computing = false
                    self.engineDiedText = nil
                    self.errorText = nil
                    self.lastComputeError = nil
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async {
                    self.computing = false
                    self.handleEngineFailure(error)
                }
            }
        }
    }

    func retryCompute() {
        engineDiedText = nil
        autoCompute = true
        startEngineIfNeeded()
        compute()
    }

    func handleEngineFailure(_ error: Error) {
        if let engine = error as? EngineError, engine.died {
            engineDiedText = engine.message
            flow.engine.restart()
            let message = engine.message
            work.async { [weak self] in
                guard let self else { return }
                _ = try? self.flow.host.call(["op": "engine_restarted", "message": message])
                let state = try? self.flow.host.state()
                DispatchQueue.main.async {
                    if let state { self.state = state }
                }
            }
            return
        }
        lastComputeError = error.localizedDescription
        present(error)
        refresh()
    }

    func noteImportText(_ field: String, _ text: String) {
        pendingImportText[field] = text
        importDebounce?.cancel()
        let workItem = DispatchWorkItem { [weak self] in
            self?.commitImportField(field)
        }
        importDebounce = workItem
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: workItem)
    }

    func commitImportField(_ field: String) {
        importDebounce?.cancel()
        guard let text = pendingImportText[field] else { return }
        pendingImportText[field] = nil
        applyImportText(field, text)
    }

    func commitAllImportFields() {
        importDebounce?.cancel()
        let fields = Array(pendingImportText.keys)
        for field in fields {
            commitImportField(field)
        }
    }

    func setImportSwitch(_ field: String, on: Bool) {
        if field == "use_interval" {
            if !on {
                sendImport(["sample_interval_s": NSNull()])
            }
            return
        }
        if field == "use_time_column" {
            if !on {
                sendImport(["time_column": NSNull()])
            }
        }
    }

    func configureDraft(_ fields: [String: Any]) {
        sendImport(fields)
    }

    func confirmImport() {
        commitAllImportFields()
        guard importFieldErrors.isEmpty else {
            importErrorText = importFieldErrors.values.sorted().joined(separator: " ")
            return
        }
        // Send what the host has not acknowledged yet. If it refuses a field,
        // the import is not confirmed with the earlier value.
        let payload = (try? JSONValue.data(pendingImport)) ?? Data()
        work.async { [weak self] in
            guard let self else { return }
            do {
                let fields = try JSONValue.commandObject(payload)
                if !fields.isEmpty {
                    _ = try self.flow.configureImport(fields)
                }
                _ = try self.flow.confirmImport()
                if JSONValue.dict(try self.flow.host.state(), "engine") == nil {
                    _ = try self.flow.describeAndSetEngine()
                }
                let state = try self.flow.host.state()
                DispatchQueue.main.async {
                    self.pendingImport = [:]
                    self.showImport = false
                    self.importErrorText = nil
                    self.errorText = nil
                    self.autoCompute = true
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async { self.importErrorText = error.localizedDescription }
            }
        }
    }

    func discardImport() {
        work.async { [weak self] in
            guard let self else { return }
            _ = try? self.flow.host.call(["op": "discard_import"])
            let state = try? self.flow.host.state()
            DispatchQueue.main.async {
                self.showImport = false
                self.importErrorText = nil
                self.pendingImport = [:]
                self.pendingImportText = [:]
                self.importFieldErrors = [:]
                if let state { self.apply(state) }
            }
        }
    }

    func noteInspectorText(_ field: String, _ text: String) {
        // The fields also report the values they show when a session loads.
        if text == currentInspector(field) {
            pendingInspector[field] = nil
            inspectorFieldErrors[field] = nil
        } else {
            pendingInspector[field] = text
        }
    }

    /// Text typed and not yet applied. A state update must not replace it.
    func pendingInspectorText(_ field: String) -> String? {
        pendingInspector[field]
    }

    /// Apply runs on Return, on leaving a field and on the Apply button.
    /// Values equal to the state are not an edit, so a verified replay stays.
    func applyInspector(kind: String? = nil, sigma: Int? = nil, force: Bool = false) {
        let applied = JSONValue.dict(JSONValue.dict(state, "analysis") ?? [:], "uncertainty") ?? [:]
        let sameBand = (kind == nil || kind == applied["kind"] as? String)
            && (sigma == nil || sigma == applied["sigma"] as? Int)
        if pendingInspector.isEmpty && sameBand {
            if force, signal != nil, result?["current"] as? Bool != true, replay == nil {
                autoCompute = true
                refresh()
            }
            return
        }
        var errors: [String: String] = [:]
        var settings: [String: Any] = [:]
        func takeInt(_ field: String, _ key: String) {
            guard let text = pendingInspector[field] ?? currentInspector(field) else { return }
            if text.isEmpty {
                errors[field] = "\(field) must be a whole number."
                return
            }
            if let value = Int(text) {
                settings[key] = value
            } else {
                errors[field] = "\(field) must be a whole number."
            }
        }
        func takeDouble(_ field: String, _ key: String) {
            guard let text = pendingInspector[field] ?? currentInspector(field) else { return }
            if field == "olap", text == "default" {
                settings[key] = "default"
                return
            }
            if let value = Double(text) {
                settings[key] = value
            } else {
                errors[field] = "\(field) must be a number."
            }
        }
        takeInt("Jdes", "Jdes")
        takeInt("Kdes", "Kdes")
        takeDouble("psll", "psll")
        takeDouble("olap", "olap")
        takeInt("order", "order")
        if let win = pendingInspector["win"] ?? currentInspector("win") {
            if win.isEmpty {
                errors["win"] = "win must name a window."
            } else {
                settings["win"] = win
            }
        }
        if let scheduler = pendingInspector["scheduler"] ?? currentInspector("scheduler") {
            if scheduler.isEmpty {
                errors["scheduler"] = "scheduler must name a plan."
            } else {
                settings["scheduler"] = scheduler
            }
        }
        var command: [String: Any] = ["settings": settings]
        if let startText = pendingInspector["start"] ?? currentInspector("start") {
            if let value = Int(startText) {
                command["start"] = value
            } else {
                errors["start"] = "Start sample must be a whole number."
            }
        }
        if let stopText = pendingInspector["stop"] ?? currentInspector("stop") {
            if let value = Int(stopText) {
                command["stop"] = value
            } else {
                errors["stop"] = "Stop sample must be a whole number."
            }
        }
        inspectorFieldErrors = errors
        guard errors.isEmpty else { return }
        pendingInspector = [:]
        let analysis = JSONValue.dict(state, "analysis") ?? [:]
        let uncertainty = JSONValue.dict(analysis, "uncertainty") ?? [:]
        command["uncertainty"] = [
            "kind": kind ?? (uncertainty["kind"] as? String ?? "analytic"),
            "sigma": sigma ?? (uncertainty["sigma"] as? Int ?? 1),
        ]
        applyAnalysis(command)
    }

    func applyAnalysis(_ fields: [String: Any]) {
        let payload = (try? JSONValue.data(fields)) ?? Data()
        work.async { [weak self] in
            guard let self else { return }
            do {
                var command = try JSONValue.commandObject(payload)
                command["op"] = "set_analysis"
                _ = try self.flow.host.call(command)
                let state = try self.flow.host.state()
                DispatchQueue.main.async {
                    self.errorText = nil
                    self.autoCompute = true
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func recomputeAsNew() {
        work.async { [weak self] in
            guard let self else { return }
            do {
                _ = try self.flow.host.call(["op": "recompute_as_new"])
                let state = try self.flow.host.state()
                DispatchQueue.main.async {
                    self.autoCompute = true
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func archiveForSave() throws -> Data {
        let storage = pendingStorage ?? stateStorage
        guard let storage else {
            throw HostError(code: "need_storage", message: "choose embedded or linked storage")
        }
        var command: [String: Any] = ["op": "save", "storage": storage]
        if storage == "linked" {
            guard let path = linkedSavePath() else {
                throw HostError(code: "need_path", message: "linked storage needs the source path")
            }
            command["path"] = path
        }
        let (_, archive) = try flow.host.call(command)
        pendingStorage = storage
        return archive
    }

    func askStorage(_ completion: @escaping (String?) -> Void) {
        completion(ui.askStorage())
    }

    func noteSaveFinished(_ error: Error?) {
        if let error {
            let ns = error as NSError
            if ns.domain == NSCocoaErrorDomain && ns.code == NSUserCancelledError {
                return
            }
            keepEditedAfterFailedSave = true
            document?.updateChangeCount(.changeDone)
            present(error)
            return
        }
        keepEditedAfterFailedSave = false
        errorText = nil
        refresh()
    }

    func notePageDisplay(size: CGSize, backingScale: CGFloat) {
        guard size.width > 1, size.height > 1 else { return }
        displayedPageSize = size
        displayedBackingScale = max(backingScale, 1)
        pageDebounce?.cancel()
        let workItem = DispatchWorkItem { [weak self] in
            self?.loadPage()
        }
        pageDebounce = workItem
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15, execute: workItem)
    }

    func loadPage() {
        guard result != nil else {
            pagePNG = nil
            return
        }
        if pageRequestInFlight {
            pageRequestQueued = true
            return
        }
        pageRequestInFlight = true
        let scale = pageScale()
        work.async { [weak self] in
            guard let self else { return }
            do {
                let (_, payload) = try self.flow.host.call(
                    ["op": "page", "format": "png", "scale": scale]
                )
                DispatchQueue.main.async {
                    self.pagePNG = payload
                    self.pagePixelSize = Self.pngPixelSize(payload) ?? .zero
                    self.pageRequestInFlight = false
                    if self.pageRequestQueued {
                        self.pageRequestQueued = false
                        self.loadPage()
                    }
                }
            } catch {
                DispatchQueue.main.async {
                    self.pagePNG = nil
                    self.pageRequestInFlight = false
                    if self.pageRequestQueued {
                        self.pageRequestQueued = false
                        self.loadPage()
                    }
                }
            }
        }
    }

    func loadTable() {
        guard result != nil else {
            table = nil
            return
        }
        work.async { [weak self] in
            guard let self else { return }
            do {
                let (reply, _) = try self.flow.host.call(["op": "table"])
                DispatchQueue.main.async { self.table = reply }
            } catch {
                DispatchQueue.main.async { self.table = nil }
            }
        }
    }

    func resolveLinkedSource() {
        guard !resolvingSource else { return }
        if sourceAskCancelled { return }
        resolvingSource = true
        let sha = signal?["sha256"] as? String
        let hint = signal?["path_hint"] as? String
        work.async { [weak self] in
            guard let self else { return }
            defer {
                DispatchQueue.main.async { self.resolvingSource = false }
            }
            if let sha, let url = BookmarkStore.shared.resolve(sha256: sha) {
                if self.readAndProvide(url: url) { return }
            }
            if let hint, !hint.isEmpty {
                let url = URL(fileURLWithPath: hint)
                if FileManager.default.isReadableFile(atPath: url.path),
                   self.readAndProvide(url: url)
                {
                    return
                }
            }
            DispatchQueue.main.async { self.askForSource() }
        }
    }

    func askForSource() {
        let hint = signal?["path_hint"] as? String ?? "the saved path"
        let message =
            "SpecKit could not open \(hint). Choose the original record. Its checksum must match the saved one."
        guard let url = ui.askSource(message: message) else {
            sourceAskCancelled = true
            askSource = false
            return
        }
        provideSource(url: url)
    }

    func chooseSourceFromBanner() {
        sourceAskCancelled = false
        askForSource()
    }

    func provideSource(url: URL) {
        work.async { [weak self] in
            guard let self else { return }
            if self.readAndProvide(url: url) {
                DispatchQueue.main.async {
                    self.sourceAskCancelled = false
                    self.askSource = false
                }
            }
        }
    }

    func exportFigure(format: String) {
        guard can["export"] as? Bool == true else { return }
        guard let url = ui.chooseExportURL(format: format, suggestedName: "spectrum.\(format)")
        else { return }
        work.async { [weak self] in
            guard let self else { return }
            do {
                try self.flow.writeExport(format: format, output: url, scale: 4)
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func exportScript() {
        guard can["export_script"] as? Bool == true else { return }
        guard let url = ui.chooseExportURL(format: "py", suggestedName: "spectrum.py") else {
            return
        }
        work.async { [weak self] in
            guard let self else { return }
            do {
                try self.flow.writeExport(format: "script", output: url)
            } catch {
                DispatchQueue.main.async { self.present(error) }
            }
        }
    }

    func copyPython() {
        ui.copyText(python)
    }

    func copyError() {
        ui.copyText(engineDiedText ?? errorText ?? importErrorText ?? "")
    }

    // MARK: - Private

    private nonisolated func importOnWork(data: Data, name: String, path: String?) throws {
        var command: [String: Any] = [
            "op": "import",
            "session_id": UUID().uuidString,
            "name": name,
        ]
        if let path {
            command["path"] = path
            flow.lastSourcePath = path
        } else {
            command["path"] = NSNull()
        }
        _ = try flow.host.call(command, payload: data)
        if let path, let sha = try? shaAfterImport() {
            BookmarkStore.shared.remember(url: URL(fileURLWithPath: path), sha256: sha)
        }
    }

    private nonisolated func shaAfterImport() throws -> String? {
        let state = try flow.host.state()
        if let draft = JSONValue.dict(state, "draft"), let sha = draft["sha256"] as? String {
            return sha
        }
        return JSONValue.dict(state, "signal")?["sha256"] as? String
    }

    private func sendImport(_ fields: [String: Any]) {
        for (key, value) in fields {
            pendingImport[key] = value
        }
        let snapshot = pendingImport
        let payload = (try? JSONValue.data(snapshot)) ?? Data()
        let keys = Array(snapshot.keys)
        work.async { [weak self] in
            guard let self else { return }
            do {
                let object = try JSONValue.commandObject(payload)
                _ = try self.flow.configureImport(object)
                DispatchQueue.main.async {
                    for key in keys { self.pendingImport[key] = nil }
                }
                let state = try self.flow.host.state()
                DispatchQueue.main.async {
                    self.importErrorText = nil
                    self.apply(state)
                }
            } catch {
                DispatchQueue.main.async { self.importErrorText = error.localizedDescription }
            }
        }
    }

    private func applyImportText(_ field: String, _ text: String) {
        if let error = importValidationError(field, text) {
            importFieldErrors[field] = error
            return
        }
        importFieldErrors[field] = nil
        guard let fields = parsedImportValue(field, text) else { return }
        sendImport(fields)
    }

    private func importValidationError(_ field: String, _ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            // A blank rate asks the question again. A blank gain has no meaning.
            return ["gain", "offset"].contains(field) ? "\(label(field)) must be a number." : nil
        }
        switch field {
        case "sample_rate_hz", "sample_interval_s", "gain", "offset":
            if Double(trimmed)?.isFinite != true { return "\(label(field)) must be a number." }
        case "start_time":
            if Double(trimmed) == nil && !Self.isRFC3339(trimmed) {
                return "Start time must be seconds or an RFC 3339 time."
            }
        default:
            break
        }
        return nil
    }

    private func parsedImportValue(_ field: String, _ text: String) -> [String: Any]? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if importValidationError(field, text) != nil { return nil }
        switch field {
        case "sample_rate_hz":
            if trimmed.isEmpty { return ["sample_rate_hz": NSNull()] }
            return ["sample_rate_hz": Double(trimmed) as Any, "sample_interval_s": NSNull()]
        case "sample_interval_s":
            if trimmed.isEmpty { return ["sample_interval_s": NSNull()] }
            return ["sample_interval_s": Double(trimmed) as Any, "sample_rate_hz": NSNull()]
        case "gain", "offset":
            if trimmed.isEmpty { return [field: NSNull()] }
            return [field: Double(trimmed) as Any]
        case "unit", "channel", "time_column", "csv_header":
            if trimmed.isEmpty { return [field: NSNull()] }
            return [field: trimmed]
        case "start_time":
            if trimmed.isEmpty { return ["start_time": NSNull()] }
            if let seconds = Double(trimmed) {
                return ["start_time": ["kind": "seconds", "value": seconds]]
            }
            return ["start_time": ["kind": "timestamp", "value": trimmed]]
        default:
            return nil
        }
    }

    private func label(_ field: String) -> String {
        switch field {
        case "sample_rate_hz": return "Sample rate"
        case "sample_interval_s": return "Sample interval"
        case "gain": return "Gain"
        case "offset": return "Offset"
        default: return field
        }
    }

    private func currentInspector(_ field: String) -> String? {
        let analysis = JSONValue.dict(state, "analysis") ?? [:]
        let settings = JSONValue.dict(analysis, "settings") ?? [:]
        switch field {
        case "start": return "\(analysis["start"] as? Int ?? 0)"
        case "stop": return "\(analysis["stop"] as? Int ?? 0)"
        case "Jdes", "Kdes", "win", "psll", "olap", "order", "scheduler":
            if let value = settings[field] { return "\(value)" }
            return nil
        default:
            return nil
        }
    }

    private func linkedSavePath() -> String? {
        if let path = flow.lastSourcePath, !path.isEmpty { return path }
        if let hint = signal?["path_hint"] as? String, !hint.isEmpty { return hint }
        return nil
    }

    private nonisolated func readAndProvide(url: URL) -> Bool {
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed { url.stopAccessingSecurityScopedResource() }
        }
        do {
            let data = try Data(contentsOf: url)
            _ = try flow.host.call(
                ["op": "provide_source", "name": url.lastPathComponent, "path": url.path],
                payload: data
            )
            // Only a file the host accepted may be linked again.
            flow.lastSourcePath = url.path
            if let sha = JSONValue.dict(try flow.host.state(), "signal")?["sha256"] as? String {
                BookmarkStore.shared.remember(url: url, sha256: sha)
            }
            let state = try flow.host.state()
            DispatchQueue.main.async {
                self.errorText = nil
                if self.replayStatus(in: state) == "ready" {
                    self.autoCompute = true
                }
                self.apply(state)
            }
            return true
        } catch {
            DispatchQueue.main.async { self.present(error) }
            return false
        }
    }

    private func pageScale() -> Double {
        let widthPx = Double(displayedPageSize.width * displayedBackingScale)
        let heightPx = Double(displayedPageSize.height * displayedBackingScale)
        let scaleW = widthPx / 246.0
        let scaleH = heightPx / 180.0
        return max(scaleW, scaleH, 1)
    }

    private func replayStatus(in state: [String: Any]) -> String? {
        JSONValue.dict(state, "replay")?["status"] as? String
    }

    private func present(_ error: Error) {
        if showImport || draft != nil {
            importErrorText = error.localizedDescription
        } else {
            errorText = error.localizedDescription
        }
    }

    static func isRFC3339(_ text: String) -> Bool {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if formatter.date(from: text) != nil { return true }
        formatter.formatOptions = [.withInternetDateTime]
        return formatter.date(from: text) != nil
    }

    static func pngPixelSize(_ data: Data) -> CGSize? {
        guard data.count >= 24 else { return nil }
        let bytes = [UInt8](data)
        guard bytes[0] == 0x89, bytes[1] == 0x50, bytes[2] == 0x4E, bytes[3] == 0x47 else {
            return nil
        }
        let width = Int(bytes[16]) << 24 | Int(bytes[17]) << 16 | Int(bytes[18]) << 8 | Int(bytes[19])
        let height = Int(bytes[20]) << 24 | Int(bytes[21]) << 16 | Int(bytes[22]) << 8 | Int(bytes[23])
        return CGSize(width: width, height: height)
    }
}
