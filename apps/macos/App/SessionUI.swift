import AppKit
import Foundation
import UniformTypeIdentifiers

/// Panels, alerts and the storage question. Tests replace this with a script.
@MainActor
protocol SessionUI: AnyObject {
    func askStorage() -> String?
    func askSource(message: String) -> URL?
    func chooseExportURL(format: String, suggestedName: String) -> URL?
    func showAlert(title: String, message: String)
    func copyText(_ text: String)
}

@MainActor
final class LiveSessionUI: SessionUI {
    func askStorage() -> String? {
        let alert = NSAlert()
        alert.messageText = "How should this session keep the record?"
        alert.informativeText =
            "Embedded keeps a copy of the record inside the session, so the file is larger and opens anywhere. Linked stores only the path and checksum, so the original file is needed to replay."
        alert.addButton(withTitle: "Embedded")
        alert.addButton(withTitle: "Linked")
        alert.addButton(withTitle: "Cancel")
        switch alert.runModal() {
        case .alertFirstButtonReturn: return "embedded"
        case .alertSecondButtonReturn: return "linked"
        default: return nil
        }
    }

    func askSource(message: String) -> URL? {
        let alert = NSAlert()
        alert.messageText = "This linked session needs the original file."
        alert.informativeText = message
        alert.addButton(withTitle: "Choose File…")
        alert.addButton(withTitle: "Cancel")
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.allowedContentTypes = ["npy", "npz", "csv", "tsv", "wav"].compactMap {
            UTType(filenameExtension: $0)
        }
        guard panel.runModal() == .OK else { return nil }
        return panel.url
    }

    func chooseExportURL(format: String, suggestedName: String) -> URL? {
        let panel = NSSavePanel()
        if let type = UTType(filenameExtension: format) {
            panel.allowedContentTypes = [type]
        }
        panel.nameFieldStringValue = suggestedName
        guard panel.runModal() == .OK else { return nil }
        return panel.url
    }

    func showAlert(title: String, message: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = message
        alert.runModal()
    }

    func copyText(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
