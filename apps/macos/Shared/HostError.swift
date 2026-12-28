import Foundation

public struct HostError: Error, LocalizedError, Equatable {
    public let code: String
    public let message: String

    public init(code: String, message: String) {
        self.code = code
        self.message = message
    }

    public var errorDescription: String? { message }
}

public struct EngineError: Error, LocalizedError, Equatable {
    public let message: String
    public var died: Bool = false

    public init(message: String, died: Bool = false) {
        self.message = message
        self.died = died
    }

    public var errorDescription: String? { message }
}
