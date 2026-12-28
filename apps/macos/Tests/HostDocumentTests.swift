import XCTest
import SpecKit

final class HostDocumentTests: XCTestCase {
    func testEmptyStateHasNoSignal() throws {
        let host = HostDocument()
        let state = try host.state()
        XCTAssertNil(state["signal"] as? [String: Any])
        XCTAssertEqual(state["dirty"] as? Bool, false)
        XCTAssertNil(state["engine"], "JSON null must be absent, not NSNull")
        XCTAssertFalse(state["engine"] is NSNull)
    }

    func testImportNpyCreatesDraftNeedingRate() throws {
        let host = HostDocument()
        let url = try NpyFixture.smallRecord()
        let data = try Data(contentsOf: url)
        _ = try host.call(
            [
                "op": "import",
                "session_id": "11111111-1111-1111-1111-111111111111",
                "name": "fixture.npy",
                "path": url.path,
            ],
            payload: data
        )
        let state = try host.state()
        let draft = try XCTUnwrap(state["draft"] as? [String: Any])
        let needs = try XCTUnwrap(draft["needs"] as? [String])
        XCTAssertTrue(needs.contains("rate"))
        XCTAssertEqual(draft["can_confirm"] as? Bool, false)
    }

    func testConfirmWithoutRateIsRefused() throws {
        let host = HostDocument()
        let url = try NpyFixture.smallRecord()
        _ = try host.call(
            [
                "op": "import",
                "session_id": "11111111-1111-1111-1111-111111111111",
                "name": "fixture.npy",
                "path": url.path,
            ],
            payload: Data(contentsOf: url)
        )
        XCTAssertThrowsError(try host.call(["op": "confirm_import"])) { error in
            let hostError = error as? HostError
            XCTAssertEqual(hostError?.code, "incomplete_import")
        }
    }

    func testUnsupportedSpikeSchemaIsRefused() throws {
        let host = HostDocument()
        let payload = Data("{\"schema\":\"speckit-session-spike/1\"}".utf8)
        XCTAssertThrowsError(
            try host.call(["op": "open", "name": "old.speckitsession"], payload: payload)
        ) { error in
            XCTAssertNotNil(error as? HostError)
        }
    }
}
