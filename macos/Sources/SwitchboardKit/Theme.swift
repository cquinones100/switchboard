import CoreGraphics

/// The app's own colors, for what the server leaves to a terminal: the text
/// and background of cells that name none, and the 16 a program names
/// without saying what they are. The dark ones are the design's. The server
/// tells the panes' programs the same ones (`native::colors`,
/// src/mux/native/mod.rs), which a test there holds to these.
public struct Theme: Equatable {
    public let isLight: Bool
    public let text: RGB
    public let background: RGB
    private let named: [RGB]

    public static let dark = Theme(
        isLight: false, text: RGB(0xC9CDD9), background: RGB(0x15161E),
        named: [
            0x2A2E3D, 0xFF8A94, 0x7FD18B, 0xF2C56B, 0x82AAFF, 0xC49BFF, 0x5FD7FF, 0xC9CDD9,
            0x8D93A8, 0xFFA8B0, 0xA6DA95, 0xFFD98A, 0xA6C1FF, 0xD9BDFF, 0x91E4FF, 0xFFFFFF,
        ].map(RGB.init))
    public static let light = Theme(
        isLight: true, text: RGB(0x303030), background: RGB(0xFFFFFF),
        named: [
            0x24262E, 0xC4314B, 0x2B7A3D, 0x8A6100, 0x2F5FD0, 0x8445C4, 0x0B7A94, 0x8A8D96,
            0x5E616B, 0xD9485F, 0x35914A, 0xA37300, 0x4774E0, 0x9A5CD8, 0x1690AD, 0x4A4D57,
        ].map(RGB.init))

    public func rgb(_ color: CellColor, standard: RGB) -> RGB {
        switch color {
        case .standard: return standard
        case .rgb(let red, let green, let blue): return RGB(red: red, green: green, blue: blue)
        case .index(let number) where number < 16: return named[Int(number)]
        case .index(let number) where number < 232:
            let cube = Int(number) - 16
            let level = { (n: Int) in UInt8(n == 0 ? 0 : 55 + n * 40) }
            return RGB(red: level(cube / 36), green: level(cube / 6 % 6), blue: level(cube % 6))
        case .index(let number):
            let grey = UInt8(8 + (Int(number) - 232) * 10)
            return RGB(red: grey, green: grey, blue: grey)
        }
    }

    /// A cell's text and background as drawn, its attributes in them.
    func colors(of cell: Cell) -> (text: RGB, background: RGB) {
        var text = rgb(cell.fg, standard: text), background = rgb(cell.bg, standard: background)
        if cell.attributes.contains(.reversed) { swap(&text, &background) }
        if cell.attributes.contains(.dim) { text = text.mixed(with: background) }
        return (text, background)
    }
}

public struct RGB: Hashable {
    public let red: UInt8
    public let green: UInt8
    public let blue: UInt8

    public init(red: UInt8, green: UInt8, blue: UInt8) {
        (self.red, self.green, self.blue) = (red, green, blue)
    }

    init(_ hex: Int) {
        self.init(red: UInt8(hex >> 16 & 0xFF), green: UInt8(hex >> 8 & 0xFF), blue: UInt8(hex & 0xFF))
    }

    /// Halfway to another.
    func mixed(with other: RGB) -> RGB {
        let half = { (a: UInt8, b: UInt8) in UInt8((Int(a) + Int(b)) / 2) }
        return RGB(red: half(red, other.red), green: half(green, other.green), blue: half(blue, other.blue))
    }

    var cell: CellColor { .rgb(red, green, blue) }

    public var cgColor: CGColor {
        CGColor(
            srgbRed: CGFloat(red) / 255, green: CGFloat(green) / 255, blue: CGFloat(blue) / 255,
            alpha: 1)
    }
}
