import AppKit
import SwiftUI
import UniformTypeIdentifiers

@main
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate, NSMenuItemValidation {
    static let shared = AppDelegate()
    let warmUp = WarmUpModel()
    private var warmUpWindow: NSWindow?
    private var warmUpObservation: Any?

    static func main() {
        let app = NSApplication.shared
        app.delegate = shared
        app.setActivationPolicy(.regular)
        app.run()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.mainMenu = makeMenu()
        warmUp.applyEngine = { record in
            for document in NSDocumentController.shared.documents {
                (document as? SessionDocument)?.model.setEngine(record)
            }
        }
        observeWarmUp()
        warmUp.start()
        if NSDocumentController.shared.documents.isEmpty {
            NSDocumentController.shared.newDocument(nil)
        }
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldOpenUntitledFile(_ sender: NSApplication) -> Bool { true }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationShouldHandleReopen(
        _ sender: NSApplication,
        hasVisibleWindows flag: Bool
    ) -> Bool {
        if !flag {
            NSDocumentController.shared.newDocument(nil)
        }
        return true
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls {
            open(url: url)
        }
    }

    func open(url: URL) {
        let ext = url.pathExtension.lowercased()
        NSDocumentController.shared.noteNewRecentDocumentURL(url)
        if ext == "speckitsession" {
            let empty = (NSDocumentController.shared.currentDocument as? SessionDocument)
                .flatMap { $0.model.isEmptyUntitled ? $0 : nil }
            NSDocumentController.shared.openDocument(withContentsOf: url, display: true) { _, _, error in
                if let error {
                    NSAlert(error: error).runModal()
                } else {
                    empty?.close()
                }
            }
            return
        }
        let document = documentForIncomingRecord()
        DispatchQueue.global(qos: .userInitiated).async {
            let accessed = url.startAccessingSecurityScopedResource()
            defer {
                if accessed { url.stopAccessingSecurityScopedResource() }
            }
            do {
                let data = try Data(contentsOf: url)
                DispatchQueue.main.async {
                    document.model.importRecordAsync(
                        data: data,
                        name: url.lastPathComponent,
                        path: url.path
                    )
                    document.fileURL = nil
                    document.clearRecordFileURL()
                }
            } catch {
                DispatchQueue.main.async {
                    document.model.errorText = error.localizedDescription
                }
            }
        }
    }

    func documentForIncomingRecord() -> SessionDocument {
        if let current = NSDocumentController.shared.currentDocument as? SessionDocument,
           current.model.isEmptyUntitled
        {
            return current
        }
        NSDocumentController.shared.newDocument(nil)
        return NSDocumentController.shared.documents.last as! SessionDocument
    }

    /// AppKit fills Open Recent only for menus loaded from a nib.
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        for url in NSDocumentController.shared.recentDocumentURLs {
            let item = NSMenuItem(
                title: url.lastPathComponent,
                action: #selector(openRecent(_:)),
                keyEquivalent: ""
            )
            item.target = self
            item.representedObject = url
            menu.addItem(item)
        }
        menu.addItem(NSMenuItem.separator())
        menu.addItem(
            withTitle: "Clear Menu",
            action: #selector(NSDocumentController.clearRecentDocuments(_:)),
            keyEquivalent: ""
        )
    }

    @objc func openRecent(_ sender: NSMenuItem) {
        guard let url = sender.representedObject as? URL else { return }
        open(url: url)
    }

    @objc func openRecord() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.allowedContentTypes = ["npy", "npz", "csv", "tsv", "wav", "speckitsession"].compactMap {
            UTType(filenameExtension: $0)
        }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        open(url: url)
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        let model = (NSDocumentController.shared.currentDocument as? SessionDocument)?.model
        switch menuItem.action {
        case #selector(exportPNG):
            return model?.can["export"] as? Bool ?? false
        case #selector(exportSVG):
            return model?.can["export"] as? Bool ?? false
        case #selector(exportPDF):
            return model?.can["export"] as? Bool ?? false
        case #selector(exportScript):
            return model?.can["export_script"] as? Bool ?? false
        case #selector(copyPython):
            return !(model?.python.isEmpty ?? true)
        case #selector(NSDocument.save(_:)), #selector(NSDocument.saveAs(_:)):
            return model?.can["save"] as? Bool ?? false
        default:
            return true
        }
    }

    private func observeWarmUp() {
        warmUpObservation = warmUp.objectWillChange.sink { [weak self] _ in
            DispatchQueue.main.async { self?.syncWarmUpWindow() }
        }
    }

    private func syncWarmUpWindow() {
        if warmUp.visible {
            showWarmUpWindow()
        } else if warmUp.finished || (!warmUp.visible && warmUp.failure == nil) {
            if warmUp.finished {
                warmUpWindow?.close()
                warmUpWindow = nil
            }
        }
    }

    private func showWarmUpWindow() {
        if warmUpWindow == nil {
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 480, height: 320),
                styleMask: [.titled],
                backing: .buffered,
                defer: false
            )
            window.title = "SpecKit"
            // AppKit would release the window on close, and so would this
            // property. The second release crashes the app.
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: WarmUpView(model: warmUp))
            window.center()
            window.makeKeyAndOrderFront(nil)
            warmUpWindow = window
        }
    }

    private func makeMenu() -> NSMenu {
        let menu = NSMenu()

        let appItem = NSMenuItem()
        menu.addItem(appItem)
        let appMenu = NSMenu()
        appMenu.addItem(
            withTitle: "About SpecKit",
            action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
            keyEquivalent: ""
        )
        appMenu.addItem(NSMenuItem.separator())
        appMenu.addItem(
            withTitle: "Hide SpecKit",
            action: #selector(NSApplication.hide(_:)),
            keyEquivalent: "h"
        )
        let hideOthers = NSMenuItem(
            title: "Hide Others",
            action: #selector(NSApplication.hideOtherApplications(_:)),
            keyEquivalent: "h"
        )
        hideOthers.keyEquivalentModifierMask = [.command, .option]
        appMenu.addItem(hideOthers)
        appMenu.addItem(
            withTitle: "Show All",
            action: #selector(NSApplication.unhideAllApplications(_:)),
            keyEquivalent: ""
        )
        appMenu.addItem(NSMenuItem.separator())
        appMenu.addItem(
            withTitle: "Quit SpecKit",
            action: #selector(NSApplication.terminate(_:)),
            keyEquivalent: "q"
        )
        appItem.submenu = appMenu

        let fileItem = NSMenuItem()
        menu.addItem(fileItem)
        let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(
            withTitle: "New",
            action: #selector(NSDocumentController.newDocument(_:)),
            keyEquivalent: "n"
        )
        let openItem = NSMenuItem(title: "Open…", action: #selector(openRecord), keyEquivalent: "o")
        openItem.target = self
        fileMenu.addItem(openItem)
        let recentItem = NSMenuItem(title: "Open Recent", action: nil, keyEquivalent: "")
        let recentMenu = NSMenu(title: "Open Recent")
        recentMenu.delegate = self
        recentItem.submenu = recentMenu
        fileMenu.addItem(recentItem)
        fileMenu.addItem(NSMenuItem.separator())
        fileMenu.addItem(
            withTitle: "Close",
            action: #selector(NSWindow.performClose(_:)),
            keyEquivalent: "w"
        )
        fileMenu.addItem(
            withTitle: "Save",
            action: #selector(NSDocument.save(_:)),
            keyEquivalent: "s"
        )
        let saveAs = NSMenuItem(
            title: "Save As…",
            action: #selector(NSDocument.saveAs(_:)),
            keyEquivalent: "s"
        )
        saveAs.keyEquivalentModifierMask = [.command, .shift]
        fileMenu.addItem(saveAs)
        fileMenu.addItem(NSMenuItem.separator())
        let png = NSMenuItem(title: "Export PNG…", action: #selector(exportPNG), keyEquivalent: "e")
        png.target = self
        fileMenu.addItem(png)
        let svg = NSMenuItem(title: "Export SVG…", action: #selector(exportSVG), keyEquivalent: "")
        svg.target = self
        fileMenu.addItem(svg)
        let pdf = NSMenuItem(title: "Export PDF…", action: #selector(exportPDF), keyEquivalent: "")
        pdf.target = self
        fileMenu.addItem(pdf)
        let script = NSMenuItem(
            title: "Export Script…",
            action: #selector(exportScript),
            keyEquivalent: ""
        )
        script.target = self
        fileMenu.addItem(script)
        fileItem.submenu = fileMenu

        let editItem = NSMenuItem()
        menu.addItem(editItem)
        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(NSMenuItem.separator())
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(
            withTitle: "Select All",
            action: #selector(NSText.selectAll(_:)),
            keyEquivalent: "a"
        )
        editMenu.addItem(NSMenuItem.separator())
        let copyPython = NSMenuItem(
            title: "Copy Python",
            action: #selector(copyPython),
            keyEquivalent: "c"
        )
        copyPython.keyEquivalentModifierMask = [.command, .option]
        copyPython.target = self
        editMenu.addItem(copyPython)
        editItem.submenu = editMenu

        let viewItem = NSMenuItem()
        menu.addItem(viewItem)
        let viewMenu = NSMenu(title: "View")
        viewMenu.addItem(
            withTitle: "Enter Full Screen",
            action: #selector(NSWindow.toggleFullScreen(_:)),
            keyEquivalent: "f"
        )
        viewItem.submenu = viewMenu

        let windowItem = NSMenuItem()
        menu.addItem(windowItem)
        let windowMenu = NSMenu(title: "Window")
        windowMenu.addItem(
            withTitle: "Minimize",
            action: #selector(NSWindow.miniaturize(_:)),
            keyEquivalent: "m"
        )
        windowMenu.addItem(
            withTitle: "Zoom",
            action: #selector(NSWindow.zoom(_:)),
            keyEquivalent: ""
        )
        windowMenu.addItem(NSMenuItem.separator())
        windowMenu.addItem(
            withTitle: "Bring All to Front",
            action: #selector(NSApplication.arrangeInFront(_:)),
            keyEquivalent: ""
        )
        windowItem.submenu = windowMenu
        NSApp.windowsMenu = windowMenu

        let helpItem = NSMenuItem()
        menu.addItem(helpItem)
        let helpMenu = NSMenu(title: "Help")
        let help = NSMenuItem(title: "SpecKit Help", action: #selector(showHelp), keyEquivalent: "?")
        help.target = self
        helpMenu.addItem(help)
        helpItem.submenu = helpMenu
        NSApp.helpMenu = helpMenu

        return menu
    }

    @objc func exportPNG() {
        (NSDocumentController.shared.currentDocument as? SessionDocument)?
            .model.exportFigure(format: "png")
    }

    @objc func exportSVG() {
        (NSDocumentController.shared.currentDocument as? SessionDocument)?
            .model.exportFigure(format: "svg")
    }

    @objc func exportPDF() {
        (NSDocumentController.shared.currentDocument as? SessionDocument)?
            .model.exportFigure(format: "pdf")
    }

    @objc func exportScript() {
        (NSDocumentController.shared.currentDocument as? SessionDocument)?.model.exportScript()
    }

    @objc func copyPython() {
        (NSDocumentController.shared.currentDocument as? SessionDocument)?.model.copyPython()
    }

    @objc func showHelp() {
        let alert = NSAlert()
        alert.messageText = "SpecKit"
        alert.informativeText =
            "Open a record, confirm the sample rate and unit, then read the amplitude spectral density. Save writes a .speckitsession file. Export writes the figure or the Python script."
        alert.runModal()
    }
}
