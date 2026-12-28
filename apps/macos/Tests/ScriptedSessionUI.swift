#if DEBUG
import Foundation

@testable import SpecKit

/// Records the questions a test scripts, and never opens a panel.
@MainActor
final class ScriptedSessionUI: SessionUI {
    var storageAnswer: String?
    var sourceAnswer: URL?
    var exportAnswer: URL?
    var storageAsks = 0
    var sourceAsks = 0
    var alerts: [(String, String)] = []
    var copied: [String] = []

    func askStorage() -> String? {
        storageAsks += 1
        return storageAnswer
    }

    func askSource(message: String) -> URL? {
        sourceAsks += 1
        return sourceAnswer
    }

    func chooseExportURL(format: String, suggestedName: String) -> URL? {
        exportAnswer
    }

    func showAlert(title: String, message: String) {
        alerts.append((title, message))
    }

    func copyText(_ text: String) {
        copied.append(text)
    }
}
#endif
