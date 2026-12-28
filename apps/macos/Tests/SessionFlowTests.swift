import XCTest
import SpecKit

final class SessionFlowTests: XCTestCase {
    func testDescribeUsesBundledEngine() throws {
        let reply = try EngineClient.shared.call([
            "schema": WheelPin.requestSchema,
            "id": 0,
            "op": "describe",
        ])
        XCTAssertEqual(reply.header["ok"] as? Bool, true)
        let engine = try XCTUnwrap(reply.header["engine"] as? [String: Any])
        XCTAssertEqual(engine["speckit_wheel_sha256"] as? String, WheelPin.sha256)
        let backend = engine["backend"] as? String
        XCTAssertTrue(backend == "numba" || backend == "numpy_fallback")
    }

    func testCreateReplayExportSmallRecord() throws {
        let scratch = try NpyFixture.scratchDirectory()
        let source = try NpyFixture.smallRecord()
        let session = scratch.appendingPathComponent("small.speckitsession")
        let flow = SessionFlow()
        var options = CreateOptions(storage: "embedded")
        options.sampleRateHz = 20
        options.unit = "V"
        options.settings = [
            "Jdes": 40,
            "Kdes": 10,
            "win": "kaiser",
            "psll": 200,
            "order": 0,
            "olap": 0.5,
            "scheduler": "vectorized_ltf",
        ]
        let state = try flow.create(source: source, output: session, options: options)
        let result = try XCTUnwrap(state["result"] as? [String: Any])
        XCTAssertNotNil(result["plan_digest"] as? String)
        XCTAssertGreaterThan(result["bins"] as? Int ?? 0, 0)

        let opened = SessionFlow()
        let report = try opened.replay(session: session, source: nil)
        XCTAssertEqual(report.status, "verified")

        let png = scratch.appendingPathComponent("figure.png")
        try opened.writeExport(format: "png", output: png, scale: 4)
        XCTAssertTrue(FileManager.default.fileExists(atPath: png.path))
        let script = scratch.appendingPathComponent("figure.py")
        try opened.writeExport(format: "script", output: script)
        XCTAssertTrue(FileManager.default.fileExists(atPath: script.path))
    }

    func testLinkedSaveStoresPathHint() throws {
        let scratch = try NpyFixture.scratchDirectory()
        let source = try NpyFixture.smallRecord(count: 256)
        let session = scratch.appendingPathComponent("linked.speckitsession")
        let flow = SessionFlow()
        var options = CreateOptions(storage: "linked")
        options.sampleRateHz = 20
        options.unit = "V"
        _ = try flow.create(source: source, output: session, options: options)

        let host = HostDocument()
        _ = try host.call(
            ["op": "open", "name": "linked.speckitsession"],
            payload: Data(contentsOf: session)
        )
        let state = try host.state()
        let signal = try XCTUnwrap(state["signal"] as? [String: Any])
        XCTAssertEqual(signal["path_hint"] as? String, source.path)
        XCTAssertNotNil(state["replay"] as? [String: Any])
        XCTAssertNil(state["engine"])
        XCTAssertFalse(state["engine"] is NSNull)
    }
}
