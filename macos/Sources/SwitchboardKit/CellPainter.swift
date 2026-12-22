import CoreText
import Foundation

/// Draws rows of cells in the font you picked, with Core Text: neighbors
/// that look alike as one line of text, so its ligatures join, each glyph
/// put on its cell, and what the font hasn't, in the system's font for it,
/// in the middle of its cells.
public final class CellPainter {
    public let font: CTFont
    public let metrics: CellMetrics
    public var theme: Theme

    private let faces: [CTFont]
    /// Text laid out, by its face, and which characters each face has, since
    /// most of what is drawn was drawn before.
    private var laidOut: [Words: [Glyphs]] = [:]
    private var isInFace: [Letter: Bool] = [:]
    private static let mostLaidOut = 8192

    private struct Words: Hashable {
        let text: String
        let face: Int
        let isAlone: Bool
    }
    private struct Letter: Hashable {
        let scalar: Unicode.Scalar
        let face: Int
    }
    private struct Glyphs {
        let font: CTFont
        let glyphs: [CGGlyph]
        /// Where each goes from its text's start, in points.
        let places: [CGPoint]
        let width: CGFloat
    }

    public init(font: CTFont, scale: CGFloat, theme: Theme) {
        self.font = font
        self.theme = theme
        metrics = CellMetrics(font: font, scale: scale)
        // Added to the font's own, so one picked bold is drawn bold.
        let traits: [CTFontSymbolicTraits] = [.traitBold, .traitItalic, [.traitBold, .traitItalic]]
        faces = [font] + traits.map {
            CTFontCreateCopyWithSymbolicTraits(font, 0, nil, $0, $0) ?? font
        }
    }

    /// Draws a row with its top left at `origin`, in a context whose y grows
    /// down.
    public func draw(_ row: some Collection<Cell>, at origin: CGPoint, in context: CGContext) {
        let cells = Array(row)
        let bounds = CGRect(
            x: origin.x, y: origin.y, width: CGFloat(cells.count) * metrics.width,
            height: metrics.height)
        context.saveGState()
        defer { context.restoreGState() }
        context.clip(to: bounds)
        // Smoothed, light text on dark grows bold.
        context.setShouldSmoothFonts(false)
        let colors = cells.map(theme.colors)
        let left = { [metrics] (col: Int) in origin.x + CGFloat(col) * metrics.width }
        let box = { [metrics] (cols: Range<Int>) in
            CGRect(
                x: left(cols.lowerBound), y: origin.y, width: CGFloat(cols.count) * metrics.width,
                height: metrics.height)
        }

        for cols in runs(of: cells.indices, alike: { colors[$0].background == colors[$1].background }) {
            context.setFillColor(colors[cols.lowerBound].background.cgColor)
            context.fill(box(cols))
        }

        var col = 0
        while col < cells.count {
            let cell = cells[col]
            var end = col + 1
            while end < cells.count, cells[end].text.isEmpty { end += 1 }
            defer { col = end }
            if isBlank(cell) { continue }
            let color = colors[col].text.cgColor
            context.setFillColor(color)
            context.setStrokeColor(color)
            if let art = cell.text.unicodeScalars.first, LineArt.draws(art) {
                LineArt.draw(art, in: box(col..<end), scale: metrics.scale, context)
                continue
            }
            let face = face(of: cell)
            guard end == col + 1, isPlain(cell, face) else {
                drawAlone(cell.text, face, in: box(col..<end), context)
                continue
            }
            var text = cell.text
            while end < cells.count, !isBlank(cells[end]), colors[end].text == colors[col].text,
                colors[end].background == colors[col].background, self.face(of: cells[end]) == face,
                isPlain(cells[end], face), end + 1 == cells.count || !cells[end + 1].text.isEmpty
            {
                text += cells[end].text
                end += 1
            }
            drawJoined(text, face, at: CGPoint(x: left(col), y: origin.y + metrics.baseline), context)
        }
        drawLines(cells, colors.map(\.text), box, context)
    }

    private func runs(of cols: Range<Int>, alike: (Int, Int) -> Bool) -> [Range<Int>] {
        var runs: [Range<Int>] = []
        for col in cols {
            if let last = runs.last, alike(last.lowerBound, col) {
                runs[runs.count - 1] = last.lowerBound..<col + 1
            } else {
                runs.append(col..<col + 1)
            }
        }
        return runs
    }

    private func isBlank(_ cell: Cell) -> Bool {
        // U+10EEEE holds a picture's place, which the app draws itself.
        cell.text.isEmpty || cell.text == " " || cell.attributes.contains(.hidden)
            || cell.text.unicodeScalars.first?.value == 0x10EEEE
    }

    private func face(of cell: Cell) -> Int {
        (cell.attributes.contains(.bold) ? 1 : 0) + (cell.attributes.contains(.italic) ? 2 : 0)
    }

    /// Whether a cell is one character its face has, to be laid out with its
    /// neighbors.
    private func isPlain(_ cell: Cell, _ face: Int) -> Bool {
        let scalars = cell.text.unicodeScalars
        guard let scalar = scalars.first, scalars.count == 1, scalar.value < 0x10000,
            !LineArt.draws(scalar)
        else { return false }
        let letter = Letter(scalar: scalar, face: face)
        if let known = isInFace[letter] { return known }
        var character = UniChar(scalar.value)
        var glyph = CGGlyph()
        let isThere = CTFontGetGlyphsForCharacters(faces[face], &character, &glyph, 1)
        isInFace[letter] = isThere
        return isThere
    }

    private func layOut(_ words: Words) -> [Glyphs] {
        if let known = laidOut[words] { return known }
        let text = NSAttributedString(
            string: words.text,
            attributes: [NSAttributedString.Key(kCTFontAttributeName as String): faces[words.face]])
        let line = CTLineCreateWithAttributedString(text)
        let glyphs = (CTLineGetGlyphRuns(line) as! [CTRun]).map { run in
            let all = CFRange(location: 0, length: 0), count = CTRunGetGlyphCount(run)
            var glyphs = [CGGlyph](repeating: 0, count: count)
            var places = [CGPoint](repeating: .zero, count: count)
            var indices = [CFIndex](repeating: 0, count: count)
            CTRunGetGlyphs(run, all, &glyphs)
            CTRunGetPositions(run, all, &places)
            CTRunGetStringIndices(run, all, &indices)
            // Each glyph starts at its character's cell, whatever the font's
            // widths; one on the character before it (an accent) keeps its
            // place from it.
            if !words.isAlone {
                var first = 0
                let natural = places.map(\.x)
                for n in 0..<count {
                    if indices[n] != indices[first] { first = n }
                    places[n].x =
                        CGFloat(indices[n]) * metrics.width + natural[n] - natural[first]
                }
            }
            let attributes = CTRunGetAttributes(run) as NSDictionary
            let font = attributes[kCTFontAttributeName] as! CTFont
            let width = CTRunGetTypographicBounds(run, all, nil, nil, nil)
            return Glyphs(font: font, glyphs: glyphs, places: places, width: width)
        }
        if laidOut.count >= Self.mostLaidOut { laidOut.removeAll() }
        laidOut[words] = glyphs
        return glyphs
    }

    private func drawJoined(_ text: String, _ face: Int, at baseline: CGPoint, _ context: CGContext) {
        show(layOut(Words(text: text, face: face, isAlone: false)), at: baseline, 1, context)
    }

    /// A character of another font, no larger than its cells.
    private func drawAlone(_ text: String, _ face: Int, in box: CGRect, _ context: CGContext) {
        let glyphs = layOut(Words(text: text, face: face, isAlone: true))
        let width = glyphs.reduce(0) { $0 + $1.width }
        guard width > 0 else { return }
        let size = min(1, box.width / width)
        let baseline = CGPoint(
            x: box.minX + (box.width - width * size) / 2, y: box.minY + metrics.baseline)
        show(glyphs, at: baseline, size, context)
    }

    private func show(_ runs: [Glyphs], at baseline: CGPoint, _ size: CGFloat, _ context: CGContext) {
        context.saveGState()
        context.translateBy(x: baseline.x, y: baseline.y)
        context.scaleBy(x: size, y: -size)
        context.textMatrix = .identity
        for run in runs {
            CTFontDrawGlyphs(run.font, run.glyphs, run.places, run.glyphs.count, context)
        }
        context.restoreGState()
    }

    private func drawLines(
        _ cells: [Cell], _ colors: [RGB], _ box: (Range<Int>) -> CGRect, _ context: CGContext
    ) {
        let isLined = { (cell: Cell) in
            !cell.attributes.isDisjoint(with: [.underlined, .crossedOut])
                && !cell.attributes.contains(.hidden)
        }
        guard cells.contains(where: isLined) else { return }
        let thickness = max(1 / metrics.scale, metrics.snapped(CTFontGetUnderlineThickness(font)))
        for (col, cell) in cells.enumerated() where isLined(cell) {
            let box = box(col..<col + 1)
            context.setFillColor(colors[col].cgColor)
            let line = { (below: CGFloat) in
                let y = min(self.metrics.snapped(box.minY + below), box.maxY - thickness)
                context.fill(CGRect(x: box.minX, y: y, width: box.width, height: thickness))
            }
            if cell.attributes.contains(.underlined) {
                line(metrics.baseline - CTFontGetUnderlinePosition(font))
            }
            if cell.attributes.contains(.crossedOut) {
                line(metrics.baseline - CTFontGetXHeight(font) / 2)
            }
        }
    }
}
