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

    public struct Refusal: Error, Equatable { public let why: String }

    /// Where what is typed for an address goes, as the server takes it for a
    /// tab's page (`go`, src/browser/address.rs): one, or a search for the
    /// words at `search`, which has `%s` for them.
    public static func typed(_ text: String, search: String) throws(Refusal) -> String {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { throw Refusal(why: "Type an address or words to search for") }
        if text.contains("://") { return try opened(text) }
        let host = text.prefix { !"/?#".contains($0) }
        let parts = text.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        let port = host.split(separator: ":", omittingEmptySubsequences: false).dropFirst().last ?? ""
        let hasPort = !port.isEmpty && port.allSatisfy { $0.isASCII && $0.isNumber }
        if parts.count == 2, !hasPort, parts[1].first?.isWhitespace == false,
            parts[0].range(of: #"^[A-Za-z][A-Za-z0-9+.-]*$"#, options: .regularExpression) != nil
        {
            throw refused(text)
        }
        let isLocal = ["localhost", "127.0.0.1"].contains(host.prefix { $0 != ":" })
        if !text.contains(where: \.isWhitespace), isLocal || hasPort || host.contains(".") {
            // The browser view takes no other name without a dot.
            if !isLocal, !text.contains(".") { throw refused(text) }
            return try opened((isLocal ? "http://" : "https://") + text)
        }
        guard let place = search.range(of: "%s") else {
            throw Refusal(why: "Settings' browser_search (\(search)) needs %s where the words go")
        }
        let words = text.addingPercentEncoding(withAllowedCharacters: unreserved) ?? ""
        return try opened(search.replacingCharacters(in: place, with: words))
    }

    private static let unreserved = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

    private static func opened(_ address: String) throws(Refusal) -> String {
        if isAllowed(URL(string: address)) { return address }
        throw refused(address)
    }

    private static func refused(_ address: String) -> Refusal {
        Refusal(why: "\(address) isn't opened: the browser view opens only https:// addresses and http://localhost")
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
