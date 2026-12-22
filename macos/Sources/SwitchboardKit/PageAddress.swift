import Foundation

/// The pages the browser view may hold, as the server's own check has them
/// (`check_address`, src/browser/mod.rs): `https://`, and `http://` on this computer.
public enum PageAddress {
    public static func isAllowed(_ url: URL?) -> Bool {
        guard let url, let host = url.host(percentEncoded: false), !host.isEmpty else { return false }
        switch url.scheme?.lowercased() {
        case "https": return true
        case "http": return ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host.lowercased())
        default: return false
        }
    }

    /// What a page's own frames may load besides: what it makes itself.
    public static func isAllowedInFrame(_ url: URL?) -> Bool {
        isAllowed(url) || ["about", "blob", "data"].contains(url?.scheme?.lowercased())
    }

    /// Whether `to` is another part of the page shown, which moves there
    /// without loading anything.
    public static func isPart(_ to: URL, of shown: URL?) -> Bool {
        guard let shown, to != shown, to.fragment != nil else { return false }
        return whole(to) == whole(shown)
    }

    private static func whole(_ url: URL) -> Substring? {
        url.absoluteString.split(separator: "#", maxSplits: 1).first
    }
}
