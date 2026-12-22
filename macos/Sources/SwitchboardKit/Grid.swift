import CoreText
import Foundation

/// A cell's size, as the font you picked gives it, in whole pixels of the
/// display so every row and column is drawn alike.
public struct CellMetrics: Equatable {
    /// The display's pixels in a point.
    public let scale: CGFloat
    /// In points.
    public let width: CGFloat
    public let height: CGFloat
    /// From the cell's top.
    public let baseline: CGFloat

    public init(font: CTFont, scale: CGFloat) {
        self.scale = scale
        var character = UniChar(UInt8(ascii: "0"))
        var glyph = CGGlyph()
        CTFontGetGlyphsForCharacters(font, &character, &glyph, 1)
        var advance = CGSize.zero
        CTFontGetAdvancesForGlyphs(font, .horizontal, &glyph, &advance, 1)
        let pixels = { (points: CGFloat) in max(1, (points * scale).rounded()) }
        let ascent = CTFontGetAscent(font), descent = CTFontGetDescent(font)
        let leading = max(0, CTFontGetLeading(font))
        width = pixels(advance.width) / scale
        height = max(1, ((ascent + descent + leading) * scale).rounded(.up)) / scale
        baseline = pixels(ascent + leading / 2) / scale
    }

    /// The grid that fits in `size` points, never without a cell.
    public func grid(in size: CGSize) -> GridSize {
        let most = CGFloat(UInt16.max)
        let fit = { (room: CGFloat, cell: CGFloat) in
            Int(min(most / (cell * scale), max(1, (room / cell).rounded(.down))))
        }
        let cols = fit(size.width, width), rows = fit(size.height, height)
        return GridSize(
            cols: cols, rows: rows,
            xpixel: Int((CGFloat(cols) * width * scale).rounded()),
            ypixel: Int((CGFloat(rows) * height * scale).rounded()))
    }

    /// `points` moved to the nearest whole pixel.
    public func snapped(_ points: CGFloat) -> CGFloat { (points * scale).rounded() / scale }
}
