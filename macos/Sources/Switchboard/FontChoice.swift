import AppKit

/// The font the workspace is drawn in: the one you picked, kept in the app's
/// own preferences, else JetBrains Mono, which the app carries
/// (macos/Fonts), whose ligatures join.
enum FontChoice {
    static let usualSize = 13.0
    private static let sizes = 6.0...72.0
    private static let name = "fontName"
    private static let size = "fontSize"

    static var current: NSFont {
        let kept = UserDefaults.standard
        let size = kept.double(forKey: size)
        let points = size > 0 ? size : usualSize
        return kept.string(forKey: name).flatMap { NSFont(name: $0, size: points) }
            ?? NSFont(name: "JetBrainsMono-Regular", size: points)
            ?? .monospacedSystemFont(ofSize: points, weight: .regular)
    }

    static func keep(_ font: NSFont) {
        UserDefaults.standard.set(font.fontName, forKey: name)
        keep(size: font.pointSize)
    }

    static func keep(size points: Double) {
        UserDefaults.standard.set(min(max(points, sizes.lowerBound), sizes.upperBound), forKey: size)
    }
}
