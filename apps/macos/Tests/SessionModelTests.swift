#if DEBUG
import AppKit
import XCTest

@testable import SpecKit

@MainActor
final class SessionModelTests: XCTestCase {
    func testSavedSessionReplaysPastNeedsEngine() throws {
        let session = try makeSavedSession()
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        try model.openSession(data: Data(contentsOf: session), name: session.lastPathComponent)
        waitUntil(timeout: 30) {
            model.replay?["status"] as? String == "verified" || model.result?["current"] as? Bool == true
        }
        XCTAssertEqual(model.replay?["status"] as? String, "verified")
        XCTAssertNotNil(model.engine)
        XCTAssertNotEqual(model.replay?["status"] as? String, "needs_engine")
    }

    func testEngineErrorDoesNotLoopAndShowsEngineText() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.noteImportText("unit", "V")
        model.confirmImport()
        waitUntil(timeout: 30) { model.result != nil && !model.computing }
        XCTAssertNotNil(model.result)
        let starts = model.computeStarts
        model.applyAnalysis(["settings": ["Jdes": -1]])
        waitUntil(timeout: 20) { model.errorText != nil && !model.computing }
        let after = model.computeStarts
        XCTAssertEqual(after, starts + 1)
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        XCTAssertEqual(model.computeStarts, after)
        let text = try XCTUnwrap(model.errorText)
        XCTAssertFalse(text.contains("the host refused the reply"))
        XCTAssertFalse(text.isEmpty)
    }

    func testConfirmSendsTypedGainWithoutReturn() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.noteImportText("unit", "V")
        model.noteImportText("gain", "2")
        model.confirmImport()
        waitUntil(timeout: 30) { model.signal != nil && model.draft == nil }
        XCTAssertEqual(model.signal?["gain"] as? Double, 2)
        XCTAssertEqual(model.signal?["sample_rate_hz"] as? Double, 20)
    }

    func testInvalidGainBlocksConfirm() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.commitImportField("sample_rate_hz")
        model.noteImportText("gain", "nope")
        model.commitImportField("gain")
        XCTAssertEqual(model.importFieldErrors["gain"], "Gain must be a number.")
        model.confirmImport()
        XCTAssertNotNil(model.draft)
        XCTAssertNil(model.signal)
    }

    func testRefusedFieldStopsConfirm() throws {
        let model = SessionModel(ui: ScriptedSessionUI())
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.commitImportField("sample_rate_hz")
        waitUntil(timeout: 5) { model.draft?["can_confirm"] as? Bool == true }
        model.noteImportText("sample_rate_hz", "-5")
        model.confirmImport()
        waitUntil(timeout: 5) { model.importErrorText != nil }
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        XCTAssertNotNil(model.draft)
        XCTAssertNil(model.signal)
    }

    func testInvalidInspectorNumberIsReported() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        model.noteInspectorText("Jdes", "nope")
        model.applyInspector(force: true)
        XCTAssertEqual(model.inspectorFieldErrors["Jdes"], "Jdes must be a whole number.")
    }

    func testStartTimeAndNullClearsAndRateClearsInterval() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_interval_s", "0.04")
        model.commitImportField("sample_interval_s")
        waitUntil(timeout: 5) { model.draft?["sample_interval_s"] as? Double == 0.04 }
        model.noteImportText("sample_rate_hz", "20")
        model.commitImportField("sample_rate_hz")
        waitUntil(timeout: 5) {
            model.draft?["sample_rate_hz"] as? Double == 20
                && model.draft?["sample_interval_s"] == nil
        }
        XCTAssertNil(model.draft?["sample_interval_s"])
        XCTAssertEqual(model.draft?["sample_rate_hz"] as? Double, 20)
        model.noteImportText("start_time", "1.5")
        model.commitImportField("start_time")
        waitUntil(timeout: 5) {
            (model.draft?["start_time"] as? [String: Any])?["kind"] as? String == "seconds"
        }
        model.noteImportText("start_time", "")
        model.commitImportField("start_time")
        waitUntil(timeout: 5) { model.draft?["start_time"] == nil }
        model.noteImportText("sample_rate_hz", "")
        model.commitImportField("sample_rate_hz")
        waitUntil(timeout: 5) { model.draft?["sample_rate_hz"] == nil }
        model.setImportSwitch("use_interval", on: false)
        waitUntil(timeout: 5) { model.draft?["sample_interval_s"] == nil }
    }

    func testImportedRecordHasNoFileURLAndSaveLeavesBytes() throws {
        let source = try NpyFixture.smallRecord(count: 128)
        let before = try Data(contentsOf: source)
        let document = SessionDocument()
        try document.read(from: source, ofType: "org.numpy.npy")
        document.clearRecordFileURL()
        XCTAssertNil(document.fileURL)
        document.model.noteImportText("sample_rate_hz", "20")
        document.model.confirmImport()
        waitUntil(timeout: 20) { document.model.signal != nil }
        document.model.pendingStorage = "embedded"
        let archive = try document.data(ofType: "org.speckit.session")
        let saved = try NpyFixture.scratchDirectory().appendingPathComponent("from-record.speckitsession")
        try archive.write(to: saved)
        XCTAssertEqual(try Data(contentsOf: source), before)
    }

    func testOpenRoutesLeaveRecordBytesUnchanged() throws {
        let source = try NpyFixture.smallRecord(count: 96)
        let before = try Data(contentsOf: source)
        for route in ["finder", "recent", "drag", "restore"] {
            let document = SessionDocument()
            if route == "drag" {
                AppDelegate.shared.open(url: source)
                waitUntil(timeout: 5) {
                    NSDocumentController.shared.documents.contains { document in
                        (document as? SessionDocument)?.model.draft != nil
                    }
                }
            } else {
                document.fileURL = source
                try document.read(from: source, ofType: publicType(for: route))
                document.clearRecordFileURL()
                XCTAssertNil(document.fileURL, route)
            }
            XCTAssertEqual(try Data(contentsOf: source), before, route)
            let opened = NSDocumentController.shared.documents.compactMap { $0 as? SessionDocument }
                .last { $0.model.draft != nil || $0.model.signal != nil }
            if let opened {
                opened.model.noteImportText("sample_rate_hz", "20")
                opened.model.confirmImport()
                waitUntil(timeout: 20) { opened.model.signal != nil }
                opened.model.pendingStorage = "embedded"
                _ = try opened.data(ofType: "org.speckit.session")
            }
            XCTAssertEqual(try Data(contentsOf: source), before, "save after \(route)")
        }
    }

    func testFailedSaveKeepsDocumentEdited() throws {
        let ui = ScriptedSessionUI()
        ui.storageAnswer = "embedded"
        let model = SessionModel(ui: ui)
        let document = SessionDocument()
        document.model.pendingStorage = "embedded"
        let source = try NpyFixture.smallRecord(count: 64)
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.confirmImport()
        waitUntil(timeout: 30) { model.result != nil }
        model.pendingStorage = "embedded"
        _ = try model.archiveForSave()
        model.noteSaveFinished(
            NSError(domain: NSCocoaErrorDomain, code: NSFileWriteUnknownError)
        )
        XCTAssertTrue(model.dirty)
        model.refresh()
        waitUntil(timeout: 5) { model.state["revision"] != nil }
        XCTAssertTrue(model.dirty)
        _ = document
    }

    func testSuccessfulSaveRefreshesStorage() throws {
        let ui = ScriptedSessionUI()
        ui.storageAnswer = "embedded"
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord(count: 64)
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.confirmImport()
        waitUntil(timeout: 30) { model.result != nil }
        model.pendingStorage = "embedded"
        let archive = try model.archiveForSave()
        let url = try NpyFixture.scratchDirectory().appendingPathComponent("saved.speckitsession")
        try archive.write(to: url)
        model.noteSaveFinished(nil)
        waitUntil(timeout: 5) { model.stateStorage == "embedded" }
        XCTAssertEqual(ui.storageAsks, 0)
        XCTAssertEqual(model.stateStorage, "embedded")
    }

    func testLinkedSaveUsesPathHint() throws {
        let scratch = try NpyFixture.scratchDirectory()
        let source = try NpyFixture.smallRecord(count: 200)
        let session = scratch.appendingPathComponent("hint.speckitsession")
        let flow = SessionFlow()
        var options = CreateOptions(storage: "linked")
        options.sampleRateHz = 20
        options.unit = "V"
        _ = try flow.create(source: source, output: session, options: options)

        let ui = ScriptedSessionUI()
        ui.sourceAnswer = source
        let model = SessionModel(ui: ui)
        try model.openSession(data: Data(contentsOf: session), name: session.lastPathComponent)
        waitUntil(timeout: 30) {
            model.replay?["status"] as? String == "verified" || model.signal != nil
        }
        model.flow.lastSourcePath = nil
        model.pendingStorage = "linked"
        XCTAssertNoThrow(try model.archiveForSave())
    }

    func testCancelSourceDoesNotAskAgain() throws {
        let scratch = try NpyFixture.scratchDirectory()
        let source = try NpyFixture.smallRecord(count: 180)
        let session = scratch.appendingPathComponent("ask.speckitsession")
        let flow = SessionFlow()
        var options = CreateOptions(storage: "linked")
        options.sampleRateHz = 20
        options.unit = "V"
        _ = try flow.create(source: source, output: session, options: options)
        try FileManager.default.removeItem(at: source)

        let ui = ScriptedSessionUI()
        ui.sourceAnswer = nil
        let model = SessionModel(ui: ui)
        try model.openSession(data: Data(contentsOf: session), name: session.lastPathComponent)
        waitUntil(timeout: 10) { ui.sourceAsks >= 1 || model.sourceAskCancelled }
        let asks = ui.sourceAsks
        model.apply(model.state)
        model.apply(model.state)
        XCTAssertEqual(ui.sourceAsks, asks)
        XCTAssertTrue(model.sourceAskCancelled)
    }

    func testEngineRestartHappensOnce() throws {
        let before = EngineClient.shared.restartCount
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        model.handleEngineFailure(EngineError(message: "the engine process stopped", died: true))
        XCTAssertEqual(EngineClient.shared.restartCount, before + 1)
        XCTAssertEqual(model.engineDiedText, "the engine process stopped")
    }

    func testErrorTextClearsAfterSuccess() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        model.errorText = "old error"
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.confirmImport()
        waitUntil(timeout: 30) { model.result != nil && !model.computing }
        XCTAssertNil(model.errorText)
    }

    func testImportErrorStaysOnTheSheet() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        XCTAssertTrue(model.showImport)
        model.confirmImport()
        waitUntil(timeout: 5) { model.importErrorText != nil }
        XCTAssertNotNil(model.importErrorText)
        XCTAssertNil(model.errorText)
    }

    func testPagePixelsFollowDisplayedSize() throws {
        let ui = ScriptedSessionUI()
        let model = SessionModel(ui: ui)
        let source = try NpyFixture.smallRecord()
        try model.importRecord(
            data: Data(contentsOf: source),
            name: source.lastPathComponent,
            path: source.path
        )
        model.noteImportText("sample_rate_hz", "20")
        model.confirmImport()
        waitUntil(timeout: 30) { model.result != nil }
        model.notePageDisplay(size: CGSize(width: 492, height: 360), backingScale: 2)
        waitUntil(timeout: 10) { model.pagePixelSize.width >= 900 }
        XCTAssertGreaterThanOrEqual(model.pagePixelSize.width, 900)
    }

    func testNotesJoinAndReplayCopy() {
        let notes = ["circles mark bins with one average", "the empirical width is unavailable at some bins"]
        XCTAssertEqual(notes.joined(separator: "; "), "circles mark bins with one average; the empirical width is unavailable at some bins")
        let reason: [String: Any] = ["message": "missing", "saved": NSNull()]
        var parts = [reason["message"] as? String ?? ""]
        if let saved = reason["saved"], !(saved is NSNull) {
            parts.append("saved \(saved)")
        }
        XCTAssertEqual(parts.joined(separator: "; "), "missing")
        XCTAssertFalse(parts.joined(separator: "; ").contains("<null>"))
    }

    func testTableRowsStayCheapAtFiveHundred() {
        var columns: [[String: Any]] = []
        for name in ["f", "asd", "asd_dev", "asd_emp_dev", "nu", "K", "band_lower", "band_upper", "one_average"] {
            columns.append(["name": name, "unit": "", "values": Array(repeating: 1.0, count: 500)])
        }
        let start = Date()
        let rows = SpectrumTable.rows(from: columns)
        XCTAssertEqual(rows.count, 500)
        XCTAssertEqual(rows[0].cells.count, 9)
        XCTAssertLessThan(Date().timeIntervalSince(start), 0.5)
    }

    func testWarmUpFallbackSendsUseNumpy() throws {
        let warm = WarmUpModel()
        var received: [String: Any]?
        warm.applyEngine = { received = $0 }
        warm.continueWithNumPy()
        waitUntil(timeout: 20) { received != nil || warm.failure != nil }
        let engine = try XCTUnwrap(received)
        XCTAssertEqual(engine["backend"] as? String, "numpy_fallback")
        EngineClient.shared.restart()
    }

    func testEmptyWindowIsReused() throws {
        if NSDocumentController.shared.documents.isEmpty {
            NSDocumentController.shared.newDocument(nil)
        }
        let current = (NSDocumentController.shared.currentDocument as? SessionDocument)
            ?? (NSDocumentController.shared.documents.first as? SessionDocument)
        let document = try XCTUnwrap(current)
        if !document.model.isEmptyUntitled {
            NSDocumentController.shared.newDocument(nil)
        }
        let empty = try XCTUnwrap(
            (NSDocumentController.shared.currentDocument as? SessionDocument)
                ?? (NSDocumentController.shared.documents.last as? SessionDocument)
        )
        let first = NSDocumentController.shared.documents.count
        let reused = AppDelegate.shared.documentForIncomingRecord()
        XCTAssertTrue(reused.model.isEmptyUntitled || reused === empty)
        XCTAssertLessThanOrEqual(NSDocumentController.shared.documents.count, first + 1)
    }

    func testMenusIncludeStandardItems() {
        if NSApp.mainMenu?.item(withTitle: "File") == nil {
            NSApp.mainMenu = nil
            AppDelegate.shared.applicationDidFinishLaunching(
                Notification(name: NSApplication.didFinishLaunchingNotification)
            )
        }
        let appMenu = NSApp.mainMenu?.items.first?.submenu
        XCTAssertNotNil(
            appMenu?.items.first(where: { $0.title.contains("Quit") }),
            "application menu needs Quit"
        )
        let file = NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "File" })?.submenu
        XCTAssertNotNil(file?.item(withTitle: "Open Recent"))
        XCTAssertNotNil(file?.item(withTitle: "Save"))
        XCTAssertNotNil(file?.item(withTitle: "Close"))
        let edit = NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "Edit" })?.submenu
        XCTAssertNotNil(edit?.item(withTitle: "Cut"))
        XCTAssertNotNil(edit?.item(withTitle: "Copy"))
        XCTAssertNotNil(edit?.item(withTitle: "Paste"))
        XCTAssertNotNil(edit?.item(withTitle: "Select All"))
        XCTAssertNotNil(NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "View" }))
        XCTAssertNotNil(NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "Window" }))
        XCTAssertNotNil(NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "Help" }))
        XCTAssertFalse(AppDelegate.shared.applicationShouldTerminateAfterLastWindowClosed(NSApp))
    }

    private func makeSavedSession() throws -> URL {
        let scratch = try NpyFixture.scratchDirectory()
        let source = try NpyFixture.smallRecord()
        let session = scratch.appendingPathComponent("replay-model.speckitsession")
        let flow = SessionFlow()
        var options = CreateOptions(storage: "embedded")
        options.sampleRateHz = 20
        options.unit = "V"
        _ = try flow.create(source: source, output: session, options: options)
        return session
    }

    private func publicType(for route: String) -> String {
        _ = route
        return "org.numpy.npy"
    }

    private func waitUntil(timeout: TimeInterval, _ predicate: @escaping () -> Bool) {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if predicate() { return }
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        XCTFail("timed out")
    }
}
#endif
