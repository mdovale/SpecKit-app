import Combine
import Foundation

@MainActor
final class WarmUpModel: ObservableObject {
    @Published var visible = false
    @Published var steps: [[String: Any]] = []
    @Published var runningIndex = 0
    @Published var elapsed: TimeInterval = 0
    @Published var failure: String?
    @Published var finished = false

    private let flow: SessionFlow
    private var started = Date()
    private var showTimer: Timer?
    private var clockTimer: Timer?
    private var running = false
    var applyEngine: (([String: Any]) -> Void)?

    init(flow: SessionFlow = SessionFlow()) {
        self.flow = flow
    }

    func start() {
        guard !running else { return }
        running = true
        finished = false
        failure = nil
        visible = false
        runningIndex = 0
        started = Date()
        elapsed = 0
        showTimer?.invalidate()
        clockTimer?.invalidate()
        showTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: false) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.finished else { return }
                self.visible = true
            }
        }
        clockTimer = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.finished else { return }
                self.elapsed = Date().timeIntervalSince(self.started)
            }
        }
        let flow = self.flow
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            WarmUpModel.runSteps(flow: flow) { payload, index, failure, done in
                DispatchQueue.main.async {
                    guard let self else { return }
                    if let payload,
                       let steps = try? JSONSerialization.jsonObject(with: payload) as? [[String: Any]]
                    {
                        self.steps = steps
                    }
                    if let index { self.runningIndex = index }
                    if let failure {
                        self.failure = failure
                        self.visible = true
                    }
                    if done { self.finish() }
                }
            }
        }
    }

    func tryAgain() {
        EngineClient.shared.restart()
        running = false
        start()
    }

    func continueWithNumPy() {
        let flow = self.flow
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let record = try flow.useNumpy()
                let payload = try JSONValue.data(record)
                DispatchQueue.main.async {
                    if let decoded = try? JSONValue.object(payload) {
                        self.applyEngine?(decoded)
                    }
                    self.finish()
                }
            } catch {
                let message = error.localizedDescription
                DispatchQueue.main.async {
                    self.failure = message
                    self.visible = true
                }
            }
        }
    }

    nonisolated private static func runSteps(
        flow: SessionFlow,
        update: @escaping (Data?, Int?, String?, Bool) -> Void
    ) {
        do {
            let raw = try flow.warmUpSteps()
            let mapped = raw.map { step -> [String: String] in
                [
                    "id": step["id"] as? String ?? "",
                    "title": step["title"] as? String ?? "",
                ]
            }
            let payload = try JSONSerialization.data(withJSONObject: mapped)
            update(payload, 0, nil, false)
            for (index, step) in mapped.enumerated() {
                let id = step["id"] ?? ""
                update(nil, index, nil, false)
                try flow.warmUp(step: id)
            }
            update(nil, nil, nil, true)
        } catch {
            update(nil, nil, error.localizedDescription, false)
        }
    }

    private func finish() {
        finished = true
        running = false
        visible = false
        failure = nil
        showTimer?.invalidate()
        clockTimer?.invalidate()
        showTimer = nil
        clockTimer = nil
    }
}
