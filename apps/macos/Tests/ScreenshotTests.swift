#if DEBUG
import AppKit
import SwiftUI
import XCTest

@testable import SpecKit

@MainActor
final class ScreenshotTests: XCTestCase {
    func testRenderAssignmentViews() throws {
        let shots = FileManager.default.temporaryDirectory
            .appendingPathComponent("speckit-macos-shots", isDirectory: true)
        try FileManager.default.createDirectory(at: shots, withIntermediateDirectories: true)
        print("screenshot directory \(shots.path)")

        let empty = SessionModel(ui: ScriptedSessionUI())
        try writeWindow(
            SessionRootView(model: empty),
            size: CGSize(width: 1100, height: 720),
            to: shots.appendingPathComponent("empty-window.png")
        )

        let importing = SessionModel(ui: ScriptedSessionUI())
        importing.state = [
            "draft": [
                "name": "fixture.npy",
                "needs": ["rate"],
                "can_confirm": true,
                "findings": [],
                "channels": [],
                "gain": 1.0,
                "offset": 0.0,
                "format": "npy",
                "sample_rate_hz": 20.0,
            ] as [String: Any],
        ]
        importing.showImport = true
        try writeWindow(
            ImportSheet(model: importing),
            size: CGSize(width: 460, height: 560),
            to: shots.appendingPathComponent("import-sheet.png")
        )

        let finished = SessionModel(ui: ScriptedSessionUI())
        let flow = SessionFlow()
        var options = CreateOptions(storage: "embedded")
        options.sampleRateHz = 20
        options.unit = "V"
        options.settings = [
            "Jdes": 40, "Kdes": 10, "win": "kaiser", "psll": 200,
            "order": 0, "olap": 0.5, "scheduler": "vectorized_ltf",
        ]
        let scratch = try NpyFixture.scratchDirectory()
        let source = try NpyFixture.smallRecord()
        let session = scratch.appendingPathComponent("shot.speckitsession")
        let state = try flow.create(source: source, output: session, options: options)
        finished.state = state
        let (table, _) = try flow.host.call(["op": "table"])
        finished.table = table
        let display = CGSize(width: 800, height: 420)
        let scale = (NSScreen.main?.backingScaleFactor ?? 2)
        let pageScale = max(
            Double(display.width * scale) / 246.0,
            Double(display.height * scale) / 180.0
        )
        let (_, png) = try flow.host.call(["op": "page", "format": "png", "scale": pageScale])
        finished.pagePNG = png
        try writeWindow(
            SessionRootView(model: finished),
            size: CGSize(width: 1100, height: 720),
            to: shots.appendingPathComponent("finished-spectrum.png")
        )

        let replayed = SessionModel(ui: ScriptedSessionUI())
        let opened = SessionFlow()
        let report = try opened.replay(session: session, source: nil)
        XCTAssertEqual(report.status, "verified")
        replayed.state = try opened.host.state()
        replayed.table = table
        replayed.pagePNG = png
        try writeWindow(
            SessionRootView(model: replayed),
            size: CGSize(width: 1100, height: 720),
            to: shots.appendingPathComponent("replay-verified.png")
        )

        let warm = WarmUpModel()
        warm.visible = true
        warm.elapsed = 5.4
        warm.runningIndex = 1
        warm.steps = [
            ["id": "kaiser_plan", "title": "Compile the Kaiser plan kernel for detrend orders -1, 0, 1 and 2"],
            ["id": "per_bin_order_m1", "title": "Compile the per-bin kernel for detrend order -1"],
            ["id": "per_bin_order_0", "title": "Compile the per-bin kernel for detrend order 0"],
            ["id": "per_bin_poly", "title": "Compile the per-bin kernel for detrend orders 1 and 2"],
        ]
        try writeWindow(
            WarmUpView(model: warm),
            size: CGSize(width: 520, height: 320),
            to: shots.appendingPathComponent("first-launch.png")
        )
    }

    private func writeWindow(_ view: some View, size: CGSize, to url: URL) throws {
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.appearance = NSAppearance(named: .aqua)
        window.title = "SpecKit"
        let hosting = NSHostingView(rootView: view.preferredColorScheme(.light))
        window.contentView = hosting
        window.setFrame(NSRect(origin: .zero, size: size), display: true)
        hosting.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        guard let frameView = window.contentView?.superview else {
            XCTFail("missing frame view for \(url.lastPathComponent)")
            return
        }
        guard let rep = frameView.bitmapImageRepForCachingDisplay(in: frameView.bounds) else {
            XCTFail("could not allocate a bitmap for \(url.lastPathComponent)")
            return
        }
        frameView.cacheDisplay(in: frameView.bounds, to: rep)
        guard let data = rep.representation(using: .png, properties: [:]) else {
            XCTFail("could not encode \(url.lastPathComponent)")
            return
        }
        try data.write(to: url)
        XCTAssertGreaterThan(data.count, 1000)
    }
}
#endif
