extension Core.TabColor {
    /// As a terminal draws it (`tab_color`, src/tabs/color.rs), in the same
    /// integer steps.
    public var rgb: RGB {
        guard case .hue(let hue, let step, let shade) = self else { return RGB(0x8A8A8A) }
        let (chroma, floor) =
            switch (shade, step) {
            case (.soft, .light): (73, 162)
            case (.soft, .deep): (126, 95)
            case (.vivid, .light): (204, 35)
            case (.vivid, .deep): (160, 22)
            }
        let along = (hue % 60) * 255 / 60
        let middle = chroma * (255 - abs(along * 2 - 255)) / 255
        let (red, green, blue) =
            switch hue / 60 {
            case 0: (chroma, middle, 0)
            case 1: (middle, chroma, 0)
            case 2: (0, chroma, middle)
            case 3: (0, middle, chroma)
            case 4: (middle, 0, chroma)
            default: (chroma, 0, middle)
            }
        let lift = max(0, 100 - Self.luminance(red + floor, green + floor, blue + floor))
        let channel = { (part: Int) in UInt8(clamping: part + floor + lift) }
        return RGB(red: channel(red), green: channel(green), blue: channel(blue))
    }

    /// Whether words on it are dark rather than white.
    public var takesDarkWords: Bool {
        let its = rgb
        return Self.luminance(Int(its.red), Int(its.green), Int(its.blue)) > 140
    }

    public var isVivid: Bool {
        if case .hue(_, _, .vivid) = self { return true }
        return false
    }

    private static func luminance(_ red: Int, _ green: Int, _ blue: Int) -> Int {
        (299 * red + 587 * green + 114 * blue) / 1000
    }
}
