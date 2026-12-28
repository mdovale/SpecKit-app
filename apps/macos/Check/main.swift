import Foundation

enum CheckError: Error, CustomStringConvertible {
    case usage(String)
    case failed(String)
    var description: String {
        switch self {
        case .usage(let text), .failed(let text): return text
        }
    }
}

@main
struct CheckMain {
    static func main() {
        do {
            try run(Array(CommandLine.arguments.dropFirst()))
        } catch {
            fputs("\(error)\n", stderr)
            exit(1)
        }
    }

    static func run(_ args: [String]) throws {
        guard let command = args.first else {
            throw CheckError.usage(help)
        }
        let rest = Array(args.dropFirst())
        switch command {
        case "create":
            try create(rest)
        case "replay":
            try replay(rest)
        case "export":
            try exportSession(rest)
        case "describe":
            try describe()
        case "warm-up":
            try warmUp()
        case "help", "--help", "-h":
            print(help)
        default:
            throw CheckError.usage("unknown command \(command)\n\(help)")
        }
    }

    static let help = """
    speckit-check create SOURCE --out SESSION --storage embedded|linked [options]
    speckit-check replay SESSION [--source FILE]
    speckit-check export SESSION --format png|svg|pdf|script --out FILE [--source FILE]
    speckit-check describe
    speckit-check warm-up
    """

    static func create(_ args: [String]) throws {
        var source: String?
        var output: String?
        var storage: String?
        var options = CreateOptions(storage: "embedded")
        var settings: [String: Any] = [:]
        var i = 0
        while i < args.count {
            let arg = args[i]
            func take() throws -> String {
                i += 1
                guard i < args.count else { throw CheckError.usage("missing value for \(arg)") }
                return args[i]
            }
            switch arg {
            case "--out": output = try take()
            case "--storage": storage = try take()
            case "--channel": options.channel = try take()
            case "--sample-rate-hz": options.sampleRateHz = Double(try take())
            case "--sample-interval-s": options.sampleIntervalS = Double(try take())
            case "--time-column": options.timeColumn = try take()
            case "--csv-header": options.csvHeader = try take()
            case "--unit": options.unit = try take()
            case "--gain": options.gain = Double(try take())
            case "--offset": options.offset = Double(try take())
            case "--start": options.start = Int(try take())
            case "--stop": options.stop = Int(try take())
            case "--jdes": settings["Jdes"] = Int(try take())
            case "--kdes": settings["Kdes"] = Int(try take())
            case "--win": settings["win"] = try take()
            case "--psll": settings["psll"] = Double(try take())
            case "--olap":
                let value = try take()
                settings["olap"] = value == "default" ? "default" : Double(value) as Any
            case "--order": settings["order"] = Int(try take())
            case "--scheduler": settings["scheduler"] = try take()
            case "--repair":
                let kind = try take()
                var repairs = options.repairs ?? []
                repairs.append(["kind": kind])
                options.repairs = repairs
            default:
                if arg.hasPrefix("-") {
                    throw CheckError.usage("unknown option \(arg)")
                }
                source = arg
            }
            i += 1
        }
        guard let source, let output, let storage else {
            throw CheckError.usage(help)
        }
        options.storage = storage
        if !settings.isEmpty { options.settings = settings }
        let flow = SessionFlow()
        let state = try flow.create(
            source: URL(fileURLWithPath: source),
            output: URL(fileURLWithPath: output),
            options: options
        )
        let result = state["result"] as? [String: Any]
        let report: [String: Any] = [
            "plan_digest": result?["plan_digest"] as Any,
            "bins": result?["bins"] as Any,
            "engine_label": result?["engine_label"] as Any,
            "storage": state["storage"] as Any,
        ]
        print(String(decoding: try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys]), as: UTF8.self))
    }

    static func replay(_ args: [String]) throws {
        var session: String?
        var source: String?
        var i = 0
        while i < args.count {
            if args[i] == "--source" {
                i += 1
                guard i < args.count else { throw CheckError.usage("missing --source") }
                source = args[i]
            } else if args[i].hasPrefix("-") {
                throw CheckError.usage("unknown option \(args[i])")
            } else {
                session = args[i]
            }
            i += 1
        }
        guard let session else { throw CheckError.usage(help) }
        let flow = SessionFlow()
        let report = try flow.replay(
            session: URL(fileURLWithPath: session),
            source: source.map { URL(fileURLWithPath: $0) }
        )
        let data = try JSONSerialization.data(withJSONObject: report.jsonObject(), options: [.sortedKeys])
        print(String(decoding: data, as: UTF8.self))
        if report.status != "verified" {
            exit(1)
        }
    }

    static func exportSession(_ args: [String]) throws {
        var session: String?
        var source: String?
        var format: String?
        var output: String?
        var i = 0
        while i < args.count {
            func take() throws -> String {
                i += 1
                guard i < args.count else { throw CheckError.usage("missing value") }
                return args[i]
            }
            switch args[i] {
            case "--source": source = try take()
            case "--format": format = try take()
            case "--out": output = try take()
            default:
                if args[i].hasPrefix("-") { throw CheckError.usage("unknown option \(args[i])") }
                session = args[i]
            }
            i += 1
        }
        guard let session, let format, let output else { throw CheckError.usage(help) }
        let flow = SessionFlow()
        try flow.export(
            session: URL(fileURLWithPath: session),
            source: source.map { URL(fileURLWithPath: $0) },
            format: format,
            output: URL(fileURLWithPath: output)
        )
    }

    static func describe() throws {
        let reply = try EngineClient.shared.call([
            "schema": WheelPin.requestSchema,
            "id": 0,
            "op": "describe",
        ])
        print(String(decoding: try JSONSerialization.data(withJSONObject: reply.header, options: [.sortedKeys]), as: UTF8.self))
    }

    static func warmUp() throws {
        let flow = SessionFlow()
        let start = Date()
        let steps = try flow.warmUpSteps()
        var times: [[String: Any]] = []
        for step in steps {
            let id = step["id"] as? String ?? ""
            let t0 = Date()
            try flow.warmUp(step: id)
            times.append(["id": id, "seconds": Date().timeIntervalSince(t0)])
        }
        let report: [String: Any] = [
            "steps": times,
            "total_seconds": Date().timeIntervalSince(start),
        ]
        print(String(decoding: try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys]), as: UTF8.self))
    }
}
