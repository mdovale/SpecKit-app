import SwiftUI

struct WarmUpView: View {
    @ObservedObject var model: WarmUpModel

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Preparing the engine")
                .font(.title2)
            Text(clock(model.elapsed))
                .font(.system(.title, design: .monospaced))
                .accessibilityLabel("Elapsed time \(clock(model.elapsed))")
            ForEach(Array(model.steps.enumerated()), id: \.offset) { offset, step in
                HStack {
                    Text(step["title"] as? String ?? step["id"] as? String ?? "")
                    Spacer()
                    if offset < model.runningIndex {
                        Text("done")
                    } else if offset == model.runningIndex && model.failure == nil {
                        Text("running")
                    }
                }
            }
            if let failure = model.failure {
                Text(failure)
                HStack {
                    Button("Try again") { model.tryAgain() }
                    Button("Continue with the NumPy fallback") { model.continueWithNumPy() }
                }
            }
        }
        .padding(24)
        .frame(minWidth: 420)
        .accessibilityLabel("First launch warm-up")
    }

    private func clock(_ value: TimeInterval) -> String {
        let total = Int(value)
        return String(format: "%d:%02d", total / 60, total % 60)
    }
}
