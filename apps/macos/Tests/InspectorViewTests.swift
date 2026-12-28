#if DEBUG
import AppKit
import SwiftUI
import XCTest

@testable import SpecKit

/// The inspector in a real window. Its fields fill themselves from the
/// state, and that must not count as an edit.
@MainActor
final class InspectorViewTests: XCTestCase {
    func testShowingTheInspectorDoesNotEditAnOpenedSession() throws {
        let scratch = try NpyFixture.scratchDirectory()
        let session = scratch.appendingPathComponent("inspector.speckitsession")
        var options = CreateOptions(storage: "embedded")
        options.sampleRateHz = 20
        options.unit = "V"
        options.uncertainty = ["kind": "empirical", "sigma": 2]
        _ = try SessionFlow().create(source: NpyFixture.smallRecord(), output: session, options: options)

        let model = SessionModel(ui: ScriptedSessionUI())
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 700),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: InspectorView(model: model))
        window.orderFront(nil)
        defer { window.close() }

        try model.openSession(data: Data(contentsOf: session), name: session.lastPathComponent)
        let deadline = Date().addingTimeInterval(30)
        while Date() < deadline, model.replay?["status"] as? String != "verified" {
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        RunLoop.current.run(until: Date().addingTimeInterval(1.5))
        XCTAssertEqual(model.replay?["status"] as? String, "verified")
        let revision = model.state["revision"] as? Int

        // Leaving a field without typing sends the values it already shows.
        model.applyInspector(kind: "empirical", sigma: 2)
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        XCTAssertEqual(model.state["revision"] as? Int, revision)
        XCTAssertEqual(model.replay?["status"] as? String, "verified")
        XCTAssertFalse(model.dirty)

        // Typed text stays until it is applied, also when the state updates.
        model.noteInspectorText("Kdes", "12")
        model.refresh()
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        XCTAssertEqual(model.pendingInspectorText("Kdes"), "12")
        XCTAssertEqual(model.state["revision"] as? Int, revision)
        model.applyInspector(force: true)
        let changed = Date().addingTimeInterval(20)
        while Date() < changed, model.computing || model.result?["current"] as? Bool != true
            || model.state["revision"] as? Int == revision
        {
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        let settings = (model.state["analysis"] as? [String: Any])?["settings"] as? [String: Any]
        XCTAssertEqual(settings?["Kdes"] as? Int, 12)
    }

    func testClosingTheFirstLaunchWindowDoesNotCrash() {
        for _ in 0..<3 {
            autoreleasepool {
                AppDelegate.shared.warmUp.visible = true
                RunLoop.current.run(until: Date().addingTimeInterval(0.3))
                AppDelegate.shared.warmUp.visible = false
                AppDelegate.shared.warmUp.finished = true
                RunLoop.current.run(until: Date().addingTimeInterval(0.5))
            }
        }
    }

    func testASessionIsNeverSavedOverARecord() throws {
        let source = try NpyFixture.smallRecord(count: 64)
        let before = try Data(contentsOf: source)
        let document = SessionDocument()
        document.model.pendingStorage = "embedded"
        document.model.state = ["storage": "embedded"]
        var refused: Error?
        document.save(to: source, ofType: "org.speckit.session", for: .saveOperation) { refused = $0 }
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        XCTAssertNotNil(refused)
        XCTAssertEqual(try Data(contentsOf: source), before)
    }
}
#endif
