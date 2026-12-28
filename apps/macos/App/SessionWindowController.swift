import AppKit
import SwiftUI

final class SessionWindowController: NSWindowController {
    convenience init(document: SessionDocument) {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.minSize = NSSize(width: 900, height: 600)
        window.title = "SpecKit"
        window.toolbarStyle = .unified
        let hosting = NSHostingView(rootView: SessionRootView(model: document.model))
        window.contentView = hosting
        self.init(window: window)
    }
}
