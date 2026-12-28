import Foundation

public struct EngineReply {
    public var header: [String: Any]
    public var arrays: Data
}

/// Talks to the bundled XPC engine. One calculation at a time, across every
/// window, because Numba's workqueue layer aborts on concurrent use.
public final class EngineClient: @unchecked Sendable {
    public static let shared = EngineClient()

    public init() {}

    private let queue = DispatchQueue(label: "org.speckit.macos.engine.client")
    private var engine: OpaquePointer?
    private var wheel = WheelPin.sha256
    private var restartCountStorage = 0
    var restartCount: Int { queue.sync { restartCountStorage } }

    func setWheel(_ sha256: String) {
        queue.sync { wheel = sha256 }
    }

    func restart() {
        queue.sync {
            closeLocked()
            restartCountStorage += 1
        }
    }

    public func call(_ request: [String: Any], samples: Data = Data()) throws -> EngineReply {
        try queue.sync {
            try callLocked(request, samples: samples)
        }
    }

    private func connectLocked() throws {
        if engine == nil {
            engine = speckit_engine_connect()
        }
        if engine == nil {
            throw EngineError(message: "the engine service could not start", died: true)
        }
    }

    private func closeLocked() {
        if let engine {
            speckit_engine_close(engine)
        }
        engine = nil
    }

    private func callLocked(_ request: [String: Any], samples: Data) throws -> EngineReply {
        try connectLocked()
        let json = try JSONValue.string(request)
        var reply = SpeckitEngineReply(header_json: nil, arrays: nil, arrays_len: 0, error: nil)
        let nsamples = UInt64(samples.count / MemoryLayout<Double>.size)
        let status: Int32 = json.withCString { requestPtr in
            wheel.withCString { wheelPtr in
                samples.withUnsafeBytes { sampleBytes in
                    speckit_engine_call(
                        engine,
                        requestPtr,
                        samples.isEmpty ? nil : sampleBytes.bindMemory(to: UInt8.self).baseAddress,
                        nsamples,
                        wheelPtr,
                        &reply
                    )
                }
            }
        }
        defer { speckit_engine_reply_free(reply) }
        if status != 0 {
            closeLocked()
            let message = reply.error.map { String(cString: $0) } ?? "the engine process stopped"
            throw EngineError(message: message, died: true)
        }
        guard let headerPtr = reply.header_json else {
            throw EngineError(message: "the engine reply has no header")
        }
        let header = try JSONValue.object(String(cString: headerPtr))
        var arrays = Data()
        if let bytes = reply.arrays, reply.arrays_len > 0 {
            arrays = Data(bytes: bytes, count: reply.arrays_len)
        }
        return EngineReply(header: header, arrays: arrays)
    }
}
