import Foundation

/// Each site's zoom, in the file the terminal's browser view keeps them in
/// (src/browser/zoom.rs), so a site is as large in both: a percentage in
/// Chrome's steps by the site's host, where no entry is 100%.
public struct SiteZooms {
    /// What one of the zoom's keys asks.
    public enum Step: Equatable {
        case larger, smaller, usual

        public init?(_ key: Key) {
            guard key.mods.ctrl, !key.mods.alt, case .char(let scalar) = key.code else { return nil }
            switch scalar {
            case "=", "+": self = .larger
            case "-": self = .smaller
            case "0": self = .usual
            default: return nil
            }
        }
    }

    private static let steps = [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500]

    /// Where a zoom goes from here; the last step stays.
    public static func zoom(_ zoom: Int, _ step: Step) -> Int {
        switch step {
        case .larger: steps.first { $0 > zoom } ?? steps[steps.count - 1]
        case .smaller: steps.last { $0 < zoom } ?? steps[0]
        case .usual: 100
        }
    }

    public let file: URL

    /// In the server's state folder.
    public init(in folder: URL) { file = folder.appending(path: "browser-zoom.json") }

    public func zoom(of page: URL?) -> Int {
        let kept = Self.site(page).flatMap { (try? read())?[$0] } ?? 100
        return (Self.steps[0]...Self.steps[Self.steps.count - 1]).contains(kept) ? kept : 100
    }

    /// Keeps a site's zoom, one view at a time, the terminals' too, so two
    /// that zoom at once both stay.
    public func keep(_ zoom: Int, of page: URL?) throws {
        guard let site = Self.site(page) else { return }
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        let lock = Darwin.open(
            file.deletingPathExtension().appendingPathExtension("lock").path(percentEncoded: false),
            O_RDWR | O_CREAT | O_CLOEXEC, 0o644)
        guard lock >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { close(lock) }
        guard flock(lock, LOCK_EX) == 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        // One that can't be read is left as it is, not written over.
        var zooms = try read()
        zooms[site] = zoom == 100 ? nil : zoom
        let coder = JSONEncoder()
        coder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try coder.encode(zooms).write(to: file, options: .atomic)
    }

    private func read() throws -> [String: Int] {
        let data: Data
        do { data = try Data(contentsOf: file) } catch CocoaError.fileReadNoSuchFile { return [:] }
        let isBlank = data.allSatisfy { [0x20, 0x09, 0x0A, 0x0D].contains($0) }
        return isBlank ? [:] : try JSONDecoder().decode([String: Int].self, from: data)
    }

    /// Its host as the terminal's view writes one, whatever its scheme and
    /// port.
    static func site(_ page: URL?) -> String? {
        guard let host = page?.host(percentEncoded: true)?.lowercased(), !host.isEmpty else { return nil }
        return host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
    }
}
