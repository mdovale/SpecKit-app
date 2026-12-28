import AppKit
import Foundation
import UniformTypeIdentifiers

@objc(SessionDocument)
final class SessionDocument: NSDocument {
    let model = SessionModel()
    private var openedRecord = false
    private var openedRecordName: String?

    nonisolated override class var autosavesInPlace: Bool { false }

    nonisolated override class func canConcurrentlyReadDocuments(ofType typeName: String) -> Bool {
        true
    }

    override func makeWindowControllers() {
        let controller = SessionWindowController(document: self)
        addWindowController(controller)
        MainActor.assumeIsolated {
            model.document = self
            model.refresh()
        }
        clearRecordFileURL()
    }

    nonisolated override func read(from url: URL, ofType typeName: String) throws {
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed { url.stopAccessingSecurityScopedResource() }
        }
        let data = try Data(contentsOf: url)
        if !Self.isSessionType(typeName) {
            onMain { self.openedRecordName = url.lastPathComponent }
        }
        try read(from: data, ofType: typeName)
        if !Self.isSessionType(typeName) {
            onMain { self.openedRecord = true }
            DispatchQueue.main.async { [weak self] in
                self?.clearRecordFileURL()
            }
        }
    }

    nonisolated override func read(from data: Data, ofType typeName: String) throws {
        final class NameBox: @unchecked Sendable {
            var value: String?
            var path: String?
        }
        let box = NameBox()
        onMain {
            box.value = self.openedRecordName
            box.path = self.fileURL?.path
        }
        let fallback = Self.isSessionType(typeName) ? "session.speckitsession" : "record.npy"
        let name = box.value ?? fallback
        let path = box.path
        if Self.isSessionType(typeName) {
            if Thread.isMainThread {
                try hopToModel {
                    try self.model.openSession(data: data, name: name)
                }
            } else {
                try decodeOpen(data: data, name: name)
            }
            return
        }
        onMain { self.openedRecord = true }
        if Thread.isMainThread {
            try hopToModel {
                try self.model.importRecord(data: data, name: name, path: path)
            }
        } else {
            try decodeImport(data: data, name: name, path: path)
        }
        DispatchQueue.main.async { [weak self] in
            self?.clearRecordFileURL()
        }
    }

    private nonisolated func decodeOpen(data: Data, name: String) throws {
        final class FlowBox: @unchecked Sendable {
            var flow: SessionFlow?
        }
        let box = FlowBox()
        DispatchQueue.main.sync {
            MainActor.assumeIsolated { box.flow = self.model.flow }
        }
        guard let flow = box.flow else {
            throw HostError(code: "closed", message: "the document closed")
        }
        _ = try flow.host.call(["op": "open", "name": name], payload: data)
        let state = try flow.host.state()
        DispatchQueue.main.sync {
            MainActor.assumeIsolated {
                self.model.apply(state)
                self.model.startEngineIfNeeded()
            }
        }
    }

    private nonisolated func decodeImport(data: Data, name: String, path: String?) throws {
        final class FlowBox: @unchecked Sendable {
            var flow: SessionFlow?
        }
        let box = FlowBox()
        DispatchQueue.main.sync {
            MainActor.assumeIsolated { box.flow = self.model.flow }
        }
        guard let flow = box.flow else {
            throw HostError(code: "closed", message: "the document closed")
        }
        var command: [String: Any] = [
            "op": "import",
            "session_id": UUID().uuidString,
            "name": name,
        ]
        if let path {
            command["path"] = path
            flow.lastSourcePath = path
        } else {
            command["path"] = NSNull()
        }
        _ = try flow.host.call(command, payload: data)
        let state = try flow.host.state()
        if let path {
            let sha = JSONValue.dict(state, "draft")?["sha256"] as? String
                ?? JSONValue.dict(state, "signal")?["sha256"] as? String
            if let sha {
                BookmarkStore.shared.remember(url: URL(fileURLWithPath: path), sha256: sha)
            }
        }
        DispatchQueue.main.sync {
            MainActor.assumeIsolated { self.model.apply(state) }
        }
    }

    nonisolated override func data(ofType typeName: String) throws -> Data {
        final class Box: @unchecked Sendable {
            var archive = Data()
            var caught: Error?
        }
        let box = Box()
        hopToModelSync {
            do {
                box.archive = try self.model.archiveForSave()
            } catch {
                box.caught = error
            }
        }
        if let caught = box.caught { throw caught }
        return box.archive
    }

    override func writableTypes(for saveOperation: NSDocument.SaveOperationType) -> [String] {
        ["org.speckit.session"]
    }

    override func prepareSavePanel(_ savePanel: NSSavePanel) -> Bool {
        if let sessionType = UTType(filenameExtension: "speckitsession") {
            savePanel.allowedContentTypes = [sessionType]
        }
        return true
    }

    override func save(
        to url: URL,
        ofType typeName: String,
        for saveOperation: NSDocument.SaveOperationType,
        completionHandler: @escaping (Error?) -> Void
    ) {
        let askAgain = saveOperation == .saveAsOperation || model.stateStorage == nil
        if askAgain {
            model.askStorage { [weak self] storage in
                guard let self else {
                    completionHandler(HostError(code: "closed", message: "the document closed"))
                    return
                }
                guard let storage else {
                    completionHandler(NSError(domain: NSCocoaErrorDomain, code: NSUserCancelledError))
                    return
                }
                self.model.pendingStorage = storage
                self.finishSave(to: url, operation: saveOperation, completionHandler: completionHandler)
            }
            return
        }
        finishSave(to: url, operation: saveOperation, completionHandler: completionHandler)
    }

    private func finishSave(
        to url: URL,
        operation: NSDocument.SaveOperationType,
        completionHandler: @escaping (Error?) -> Void
    ) {
        guard !Self.looksLikeRecord(url) else {
            completionHandler(HostError(
                code: "record_target",
                message: "A session cannot replace a measured record. Save it as .speckitsession."
            ))
            return
        }
        super.save(to: url, ofType: "org.speckit.session", for: operation) { [weak self] error in
            self?.model.noteSaveFinished(error)
            if error == nil {
                self?.openedRecord = false
            }
            completionHandler(error)
        }
    }

    func clearRecordFileURL() {
        guard openedRecord || Self.looksLikeRecord(fileURL) else { return }
        fileURL = nil
        updateChangeCount(.changeDone)
    }

    override var displayName: String! {
        get {
            if let title = model.state["title"] as? String, !title.isEmpty, fileURL == nil {
                return title
            }
            return super.displayName
        }
        set { super.displayName = newValue }
    }

    nonisolated static func isSessionType(_ typeName: String) -> Bool {
        typeName == "org.speckit.session" || typeName.contains("speckitsession")
    }

    static func looksLikeRecord(_ url: URL?) -> Bool {
        guard let ext = url?.pathExtension.lowercased() else { return false }
        return ["npy", "npz", "csv", "tsv", "wav"].contains(ext)
    }

    private nonisolated func hopToModel(_ body: @escaping @MainActor () throws -> Void) throws {
        if Thread.isMainThread {
            try MainActor.assumeIsolated(body)
            return
        }
        var caught: Error?
        DispatchQueue.main.sync {
            do {
                try MainActor.assumeIsolated(body)
            } catch {
                caught = error
            }
        }
        if let caught { throw caught }
    }

    private nonisolated func hopToModelSync(_ body: @escaping @MainActor () -> Void) {
        if Thread.isMainThread {
            MainActor.assumeIsolated(body)
            return
        }
        DispatchQueue.main.sync {
            MainActor.assumeIsolated(body)
        }
    }

    private nonisolated func onMain(_ body: @escaping @MainActor () -> Void) {
        hopToModelSync(body)
    }
}
