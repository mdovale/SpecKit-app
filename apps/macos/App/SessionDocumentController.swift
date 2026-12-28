import AppKit

/// Opens files from the menu and from Finder.
///
/// AppKit uses the first document controller that the process creates, so
/// `AppDelegate.main` creates this one before the app runs.
final class SessionDocumentController: NSDocumentController {
    /// Open `url` and close an empty untitled window that it replaces.
    override func openDocument(
        withContentsOf url: URL,
        display displayDocument: Bool,
        completionHandler: @escaping (NSDocument?, Bool, Error?) -> Void
    ) {
        super.openDocument(withContentsOf: url, display: displayDocument) {
            [weak self] opened, wasOpen, error in
            if let opened {
                self?.emptyUntitled(except: opened)?.close()
            }
            completionHandler(opened, wasOpen, error)
        }
    }

    func emptyUntitled(except opened: NSDocument? = nil) -> SessionDocument? {
        documents.lazy
            .compactMap { $0 as? SessionDocument }
            .first { $0 !== opened && $0.model.isEmptyUntitled }
    }
}
