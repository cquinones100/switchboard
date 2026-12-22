import Foundation

/// The pages the browser view may hold, as the server's own check has them
/// (src/browser/address.rs): `https://`, and `http://` on this computer.
public enum PageAddress {
    public static func isAllowed(_ url: URL?) -> Bool {
        guard let url, let host = url.host(percentEncoded: false), !host.isEmpty else { return false }
        switch url.scheme?.lowercased() {
        case "https": return true
        case "http": return ["localhost", "127.0.0.1"].contains(host.lowercased())
        default: return false
        }
    }

    /// What a page's own frames may load besides: what it makes itself.
    public static func isAllowedInFrame(_ url: URL?) -> Bool {
        isAllowed(url) || ["about", "blob", "data"].contains(url?.scheme?.lowercased())
    }

    /// What is typed in the address bar as an address, `nil` for one the view
    /// may not open.
    public static func typed(_ text: String) -> URL? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        let host = text.prefix { !"/:?#".contains($0) }.lowercased()
        let scheme = ["localhost", "127.0.0.1"].contains(host) ? "http://" : "https://"
        let url = URL(string: text.contains("://") ? text : scheme + text)
        return isAllowed(url) ? url : nil
    }
}
