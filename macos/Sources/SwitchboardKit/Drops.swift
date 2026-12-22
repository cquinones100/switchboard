import Foundation
import ImageIO
import UniformTypeIdentifiers

/// What a drop on a pane types into it: a file's path, an image with no file
/// behind it (from a browser) being saved first, in the state directory's
/// `drops`, a folder only you can read.
public struct Drops {
    /// How long an image is kept, as one sent from the phone app is.
    static let kept: TimeInterval = 30 * 24 * 60 * 60

    let folder: URL

    /// Files' paths as Terminal.app types files dropped on it: what a shell
    /// reads as more than itself after a backslash, and a space after each.
    /// `nil` for a name holding a control character, which a pane's program
    /// would take as a key.
    public static func typed(_ files: [URL]) -> String? {
        let paths = files.map(\.path)
        let isPlain = { (path: String) in
            !path.unicodeScalars.contains { $0.properties.generalCategory == .control }
        }
        guard !paths.isEmpty, paths.allSatisfy(isPlain) else { return nil }
        return paths.map { escaped($0) + " " }.joined()
    }

    /// By scalar, as a shell reads it: a `;` with a combining mark on it is
    /// one `Character`, and still ends a command.
    private static func escaped(_ path: String) -> String {
        let special = ##" !"#$&'()*;<>?[\]^`{|}~"##.unicodeScalars
        var typed = String.UnicodeScalarView()
        for scalar in path.unicodeScalars {
            if special.contains(scalar) { typed.append("\\") }
            typed.append(scalar)
        }
        return String(typed)
    }

    /// Saves an image, as a PNG unless it is of a kind Claude reads; `nil`
    /// when it isn't one or can't be written.
    public func save(_ image: Data) -> URL? {
        guard let source = CGImageSourceCreateWithData(image as CFData, nil),
            let name = CGImageSourceGetType(source), let type = UTType(name as String)
        else { return nil }
        let isRead = [.png, .jpeg, .gif, .webP].contains(type)
        guard let bytes = isRead ? image : png(source) else { return nil }
        let ending = isRead ? type.preferredFilenameExtension ?? "png" : "png"
        let file = folder.appending(path: "\(UUID().uuidString.lowercased()).\(ending)")
        let files = FileManager.default
        do {
            try files.createDirectory(
                at: folder, withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700])
        } catch { return nil }
        let isSaved = files.createFile(
            atPath: file.path(percentEncoded: false), contents: bytes,
            attributes: [.posixPermissions: 0o600])
        return isSaved ? file : nil
    }

    private func png(_ source: CGImageSource) -> Data? {
        let bytes = NSMutableData()
        guard let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
            let made = CGImageDestinationCreateWithData(
                bytes, UTType.png.identifier as CFString, 1, nil)
        else { return nil }
        CGImageDestinationAddImage(made, image, nil)
        return CGImageDestinationFinalize(made) ? bytes as Data : nil
    }

    /// Removes the images saved longer ago than they are kept.
    public func removeOld(now: Date = .now) {
        let files = FileManager.default
        let saved = try? files.contentsOfDirectory(
            at: folder, includingPropertiesForKeys: [.contentModificationDateKey])
        for file in saved ?? [] {
            let made = try? file.resourceValues(forKeys: [.contentModificationDateKey])
                .contentModificationDate
            if let made, now.timeIntervalSince(made) > Drops.kept { try? files.removeItem(at: file) }
        }
    }
}
