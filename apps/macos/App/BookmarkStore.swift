import CryptoKit
import Foundation

/// Security-scoped bookmarks for records the person chose. The session
/// file is shared with other platforms, so the bookmark stays in the
/// app's own preferences, keyed by the record SHA-256.
final class BookmarkStore: @unchecked Sendable {
    static let shared = BookmarkStore()

    private let defaults: UserDefaults
    private let prefix = "org.speckit.macos.bookmark."

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    func remember(url: URL, sha256: String) {
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed { url.stopAccessingSecurityScopedResource() }
        }
        do {
            let data = try url.bookmarkData(
                options: [.withSecurityScope],
                includingResourceValuesForKeys: nil,
                relativeTo: nil
            )
            defaults.set(data, forKey: prefix + sha256)
        } catch {
            // A path the sandbox cannot bookmark is still usable in this launch.
        }
    }

    func resolve(sha256: String) -> URL? {
        guard let data = defaults.data(forKey: prefix + sha256) else { return nil }
        var stale = false
        do {
            let url = try URL(
                resolvingBookmarkData: data,
                options: [.withSecurityScope],
                relativeTo: nil,
                bookmarkDataIsStale: &stale
            )
            if stale {
                remember(url: url, sha256: sha256)
            }
            return url
        } catch {
            return nil
        }
    }

    static func sha256(of data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
