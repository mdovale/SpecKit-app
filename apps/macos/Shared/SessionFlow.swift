import Foundation

public struct ReplayReport {
    public var status: String?
    public var reasons: [[String: Any]]
    public var backendChange: [String: Any]?
    public var engineLabel: String?
    public var planDigest: String?
    public var comparison: Any?
    public var bins: Int?

    public func jsonObject() -> [String: Any] {
        [
            "status": status as Any,
            "reasons": reasons,
            "backend_change": backendChange as Any,
            "engine_label": engineLabel as Any,
            "plan_digest": planDigest as Any,
            "comparison": comparison as Any,
            "bins": bins as Any,
        ]
    }
}

public struct CreateOptions {
    public var storage: String
    public var channel: String?
    public var sampleRateHz: Double?
    public var sampleIntervalS: Double?
    public var timeColumn: String?
    public var csvHeader: String?
    public var unit: String?
    public var gain: Double?
    public var offset: Double?
    public var repairs: [[String: String]]?
    public var start: Int?
    public var stop: Int?
    public var settings: [String: Any]?
    public var uncertainty: [String: Any]?

    public init(storage: String) {
        self.storage = storage
    }
}

/// Create, replay and export through the same host and engine calls as the
/// interface. The check tool and the document window both use this type.
public final class SessionFlow: @unchecked Sendable {
    public let host: HostDocument
    public let engine: EngineClient
    public var lastSourcePath: String?

    public init(host: HostDocument = HostDocument(), engine: EngineClient = .shared) {
        self.host = host
        self.engine = engine
    }

    func describeAndSetEngine() throws -> [String: Any] {
        let record = try describeEngine()
        _ = try host.call(["op": "set_engine", "engine": record])
        return record
    }

    func describeEngine() throws -> [String: Any] {
        try engineRecord(op: "describe")
    }

    func useNumpy() throws -> [String: Any] {
        try engineRecord(op: "use_numpy")
    }

    func useNumpyAndSetEngine() throws -> [String: Any] {
        let record = try useNumpy()
        _ = try host.call(["op": "set_engine", "engine": record])
        return record
    }

    private func engineRecord(op: String) throws -> [String: Any] {
        let reply = try engine.call([
            "schema": WheelPin.requestSchema,
            "id": 0,
            "op": op,
        ])
        guard JSONValue.bool(reply.header, "ok"),
              let record = reply.header["engine"] as? [String: Any]
        else {
            let message = reply.header["error"] as? String ?? "\(op) failed"
            throw EngineError(message: message)
        }
        return record
    }

    func warmUpSteps() throws -> [[String: Any]] {
        let reply = try engine.call([
            "schema": WheelPin.requestSchema,
            "id": 0,
            "op": "warm_up_steps",
        ])
        guard JSONValue.bool(reply.header, "ok") else {
            throw EngineError(message: reply.header["error"] as? String ?? "warm_up_steps failed")
        }
        return reply.header["steps"] as? [[String: Any]] ?? []
    }

    func warmUp(step: String) throws {
        let reply = try engine.call([
            "schema": WheelPin.requestSchema,
            "id": 0,
            "op": "warm_up",
            "step": step,
        ])
        guard JSONValue.bool(reply.header, "ok") else {
            throw EngineError(message: reply.header["error"] as? String ?? "warm_up failed")
        }
    }

    func runCompute() throws -> [String: Any] {
        let (requested, samples) = try host.call(["op": "compute_request"])
        guard let request = requested["request"] as? [String: Any] else {
            throw HostError(code: "bad_reply", message: "compute_request returned no request")
        }
        let engineReply = try engine.call(request, samples: samples)
        let (accepted, _) = try host.call(
            ["op": "accept_reply", "reply": engineReply.header],
            payload: engineReply.arrays
        )
        if !(accepted["accepted"] as? Bool ?? false) {
            let reason = accepted["reason"] as? String ?? "unknown"
            if reason != "digest_mismatch" {
                throw HostError(code: "refused_reply", message: "the host refused the reply: \(reason)")
            }
        }
        return try host.state()
    }

    func importFile(url: URL, sessionID: String = UUID().uuidString) throws -> [String: Any] {
        let data = try Data(contentsOf: url)
        lastSourcePath = url.path
        _ = try host.call(
            [
                "op": "import",
                "session_id": sessionID,
                "name": url.lastPathComponent,
                "path": url.path,
            ],
            payload: data
        )
        return try host.state()
    }

    func configureImport(_ fields: [String: Any]) throws -> [String: Any] {
        var command = fields
        command["op"] = "configure_import"
        _ = try host.call(command)
        return try host.state()
    }

    func confirmImport() throws -> [String: Any] {
        _ = try host.call(["op": "confirm_import"])
        return try host.state()
    }

    public func create(source: URL, output: URL, options: CreateOptions) throws -> [String: Any] {
        _ = try describeAndSetEngine()
        _ = try importFile(url: source)
        var draft: [String: Any] = [:]
        if let channel = options.channel { draft["channel"] = channel }
        if let rate = options.sampleRateHz { draft["sample_rate_hz"] = rate }
        if let interval = options.sampleIntervalS { draft["sample_interval_s"] = interval }
        if let column = options.timeColumn { draft["time_column"] = column }
        if let header = options.csvHeader { draft["csv_header"] = header }
        if let unit = options.unit { draft["unit"] = unit }
        if let gain = options.gain { draft["gain"] = gain }
        if let offset = options.offset { draft["offset"] = offset }
        if let repairs = options.repairs { draft["repairs"] = repairs }
        if !draft.isEmpty {
            _ = try configureImport(draft)
        }
        _ = try confirmImport()
        var analysis: [String: Any] = [:]
        if let start = options.start { analysis["start"] = start }
        if let stop = options.stop { analysis["stop"] = stop }
        if let settings = options.settings { analysis["settings"] = settings }
        if let uncertainty = options.uncertainty { analysis["uncertainty"] = uncertainty }
        if !analysis.isEmpty {
            analysis["op"] = "set_analysis"
            _ = try host.call(analysis)
        }
        _ = try runCompute()
        var save: [String: Any] = ["op": "save", "storage": options.storage]
        if options.storage == "linked" {
            save["path"] = source.path
        }
        let (_, archive) = try host.call(save)
        try archive.write(to: output)
        return try host.state()
    }

    func openSession(url: URL) throws -> [String: Any] {
        let data = try Data(contentsOf: url)
        _ = try host.call(["op": "open", "name": url.lastPathComponent], payload: data)
        return try host.state()
    }

    func provideSource(url: URL) throws -> [String: Any] {
        let data = try Data(contentsOf: url)
        lastSourcePath = url.path
        _ = try host.call(
            ["op": "provide_source", "name": url.lastPathComponent, "path": url.path],
            payload: data
        )
        return try host.state()
    }

    public func replay(session: URL, source: URL?) throws -> ReplayReport {
        _ = try openSession(url: session)
        _ = try describeAndSetEngine()
        var state = try host.state()
        var replay = state["replay"] as? [String: Any] ?? [:]
        if replay["status"] as? String == "needs_source" {
            guard let source else {
                return report(from: state)
            }
            state = try provideSource(url: source)
            replay = state["replay"] as? [String: Any] ?? [:]
        }
        if replay["status"] as? String == "needs_engine" {
            _ = try describeAndSetEngine()
            state = try host.state()
            replay = state["replay"] as? [String: Any] ?? [:]
        }
        if replay["status"] as? String == "ready" {
            state = try runCompute()
        }
        return report(from: state)
    }

    func export(session: URL, source: URL?, format: String, output: URL, scale: Double = 4) throws {
        _ = try openSession(url: session)
        _ = try describeAndSetEngine()
        var state = try host.state()
        var replay = state["replay"] as? [String: Any] ?? [:]
        if replay["status"] as? String == "needs_source" {
            guard let source else {
                throw HostError(code: "needs_source", message: "this linked session needs a source file")
            }
            state = try provideSource(url: source)
            replay = state["replay"] as? [String: Any] ?? [:]
        }
        if replay["status"] as? String == "ready" {
            state = try runCompute()
        }
        try writeExport(format: format, output: output, scale: scale)
    }

    public func writeExport(format: String, output: URL, scale: Double = 4) throws {
        if ["png", "svg", "pdf"].contains(format) {
            var command: [String: Any] = ["op": "export", "format": format]
            if format == "png" {
                command["scale"] = scale
            }
            let (_, payload) = try host.call(command)
            try payload.write(to: output)
            return
        }
        if format == "script" {
            let (_, payload) = try host.call(["op": "export_script"])
            try payload.write(to: output)
            return
        }
        throw HostError(code: "bad_format", message: "unknown export format '\(format)'")
    }

    func report(from state: [String: Any]) -> ReplayReport {
        let replay = state["replay"] as? [String: Any] ?? [:]
        let result = state["result"] as? [String: Any]
        return ReplayReport(
            status: replay["status"] as? String,
            reasons: replay["reasons"] as? [[String: Any]] ?? [],
            backendChange: replay["backend_change"] as? [String: Any],
            engineLabel: result?["engine_label"] as? String,
            planDigest: result?["plan_digest"] as? String,
            comparison: result?["comparison"],
            bins: result?["bins"] as? Int
        )
    }
}
