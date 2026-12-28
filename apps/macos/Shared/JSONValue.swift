import Foundation

enum JSONValue {
    static func object(_ data: Data) throws -> [String: Any] {
        dictionary(try rawObject(data))
    }

    /// Command objects keep JSON `null` so a cleared field still reaches the host.
    static func commandObject(_ data: Data) throws -> [String: Any] {
        try rawObject(data)
    }

    static func rawObject(_ data: Data) throws -> [String: Any] {
        let raw = try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
        guard let object = raw as? [String: Any] else {
            throw HostError(code: "bad_json", message: "the host reply is not a JSON object")
        }
        return object
    }

    static func object(_ text: String) throws -> [String: Any] {
        try object(Data(text.utf8))
    }

    static func data(_ object: [String: Any]) throws -> Data {
        try JSONSerialization.data(withJSONObject: object, options: [])
    }

    static func string(_ object: [String: Any]) throws -> String {
        String(decoding: try data(object), as: UTF8.self)
    }

    /// JSON `null` becomes an absent key. Array slots keep `NSNull` so a
    /// missing table cell stays distinguishable from a missing column.
    static func dictionary(_ object: [String: Any]) -> [String: Any] {
        var out: [String: Any] = [:]
        for (key, value) in object {
            if value is NSNull { continue }
            out[key] = normalize(value)
        }
        return out
    }

    static func normalize(_ value: Any) -> Any {
        if let dict = value as? [String: Any] {
            return dictionary(dict)
        }
        if let array = value as? [Any] {
            return array.map { item -> Any in
                if item is NSNull { return NSNull() }
                return normalize(item)
            }
        }
        return value
    }

    static func isAbsent(_ value: Any?) -> Bool {
        value == nil || value is NSNull
    }

    static func bool(_ object: [String: Any], _ key: String) -> Bool {
        object[key] as? Bool ?? false
    }

    static func dict(_ object: [String: Any], _ key: String) -> [String: Any]? {
        object[key] as? [String: Any]
    }

    static func string(_ object: [String: Any], _ key: String) -> String? {
        object[key] as? String
    }

    static func array(_ object: [String: Any], _ key: String) -> [Any]? {
        object[key] as? [Any]
    }
}
