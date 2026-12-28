import Foundation

/// One host document. Calls run on a serial queue so two threads never
/// enter `speckit_document_call` for the same document.
public final class HostDocument: @unchecked Sendable {
    private var pointer: OpaquePointer?
    private let queue = DispatchQueue(label: "org.speckit.macos.host")

    public init(maxDecodedValues: UInt64 = 0) {
        pointer = speckit_document_new(maxDecodedValues)
    }

    deinit {
        if let pointer {
            speckit_document_free(pointer)
        }
    }

    public func call(_ command: [String: Any], payload: Data = Data()) throws -> (reply: [String: Any], payload: Data) {
        try queue.sync {
            try callLocked(command, payload: payload)
        }
    }

    public func state() throws -> [String: Any] {
        let (reply, _) = try call(["op": "state"])
        guard let state = reply["state"] as? [String: Any] else {
            throw HostError(code: "bad_reply", message: "the host state is missing")
        }
        return state
    }

    private func callLocked(_ command: [String: Any], payload: Data) throws -> (reply: [String: Any], payload: Data) {
        guard let pointer else {
            throw HostError(code: "closed", message: "the host document is closed")
        }
        let commandData = try JSONValue.data(command)
        var replyJSON = SpeckitBuffer(data: nil, len: 0)
        var replyPayload = SpeckitBuffer(data: nil, len: 0)
        let status: Int32 = commandData.withUnsafeBytes { commandBytes in
            payload.withUnsafeBytes { payloadBytes in
                speckit_document_call(
                    pointer,
                    commandBytes.bindMemory(to: UInt8.self).baseAddress,
                    commandData.count,
                    payload.isEmpty ? nil : payloadBytes.bindMemory(to: UInt8.self).baseAddress,
                    payload.count,
                    &replyJSON,
                    &replyPayload
                )
            }
        }
        defer {
            speckit_buffer_free(replyJSON)
            speckit_buffer_free(replyPayload)
        }
        if status == 2 {
            throw HostError(code: "bad_call", message: "the host rejected the command bytes")
        }
        let jsonData: Data
        if let data = replyJSON.data, replyJSON.len > 0 {
            jsonData = Data(bytes: data, count: replyJSON.len)
        } else {
            jsonData = Data("{}".utf8)
        }
        let reply = try JSONValue.object(jsonData)
        var out = Data()
        if let data = replyPayload.data, replyPayload.len > 0 {
            out = Data(bytes: data, count: replyPayload.len)
        }
        if status != 0 || !(reply["ok"] as? Bool ?? false) {
            let error = reply["error"] as? [String: Any]
            let code = error?["code"] as? String ?? "host_error"
            let message = error?["message"] as? String ?? "the host refused the command"
            throw HostError(code: code, message: message)
        }
        return (reply, out)
    }
}
