import CoreGraphics

/// Characters drawn to the cell's edges rather than taken from the font,
/// whose own rarely meet the ones beside them: lines and their corners
/// (U+2500), blocks (U+2580), braille dots, and the half circles and points
/// at the ends of a chip or a prompt's part (U+E0B0).
enum LineArt {
    static func draws(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x2500...0x259F, 0x2800...0x28FF, 0xE0B0...0xE0B4, 0xE0B6: return true
        default: return false
        }
    }

    /// Draws in `cell`, y down, in the context's fill and stroke color; the
    /// display has `scale` pixels in a point.
    static func draw(_ scalar: Unicode.Scalar, in cell: CGRect, scale: CGFloat, _ context: CGContext) {
        let value = Int(scalar.value)
        let art = Art(cell: cell, scale: scale, context: context)
        switch value {
        case 0x2504...0x250B: art.dashes(value - 0x2504, count: value < 0x2508 ? 3 : 4)
        case 0x254C...0x254F: art.dashes(value - 0x254C, count: 2)
        case 0x256D...0x2570: art.arc(value - 0x256D)
        case 0x2571...0x2573: art.diagonals(value - 0x2570)
        case 0x2500...0x257F: art.lines(arms[value - 0x2500])
        case 0x2580...0x259F: art.block(value)
        case 0x2800...0x28FF: art.braille(value - 0x2800)
        default: art.end(value)
        }
    }

    /// The four arms of each line character from U+2500: up, right, down and
    /// left, each 0 for none, 1 light, 2 heavy, 3 double. Those drawn another
    /// way are 0.
    private static let arms: [[Int]] = """
        0101 0202 1010 2020 0000 0000 0000 0000 0000 0000 0000 0000 0110 0210 0120 0220
        0011 0012 0021 0022 1100 1200 2100 2200 1001 1002 2001 2002 1110 1210 2110 1120
        2120 2210 1220 2220 1011 1012 2011 1021 2021 2012 1022 2022 0111 0112 0211 0212
        0121 0122 0221 0222 1101 1102 1201 1202 2101 2102 2201 2202 1111 1112 1211 1212
        2111 1121 2121 2112 2211 1122 1221 2212 1222 2122 2221 2222 0000 0000 0000 0000
        0303 3030 0310 0130 0330 0013 0031 0033 1300 3100 3300 1003 3001 3003 1310 3130
        3330 1013 3031 3033 0313 0131 0333 1303 3101 3303 1313 3131 3333 0000 0000 0000
        0000 0000 0000 0000 0001 1000 0100 0010 0002 2000 0200 0020 0201 1020 0102 2010
        """.split(whereSeparator: \.isWhitespace).map { $0.compactMap(\.wholeNumberValue) }
}

private struct Art {
    let cell: CGRect
    let scale: CGFloat
    let context: CGContext

    private func snapped(_ points: CGFloat) -> CGFloat { (points * scale).rounded() / scale }
    private var light: CGFloat { max(1 / scale, snapped(cell.width / 8)) }
    private var middle: CGPoint {
        CGPoint(
            x: snapped(cell.midX - light / 2) + light / 2,
            y: snapped(cell.midY - light / 2) + light / 2)
    }

    private func fill(_ x: ClosedRange<CGFloat>, _ y: ClosedRange<CGFloat>) {
        context.fill(
            CGRect(
                x: x.lowerBound, y: y.lowerBound, width: x.upperBound - x.lowerBound,
                height: y.upperBound - y.lowerBound))
    }

    /// A line along one axis, between two places on it, `at` on the other.
    private func line(_ isAcross: Bool, _ a: CGFloat, _ b: CGFloat, at: CGFloat, width: CGFloat) {
        let along = min(a, b)...max(a, b), over = (at - width / 2)...(at + width / 2)
        if isAcross { fill(along, over) } else { fill(over, along) }
    }

    func lines(_ arms: [Int]) {
        let gap = light * 1.5
        for (side, weight) in arms.enumerated() where weight > 0 {
            let isAcross = side % 2 == 1
            // Out from the middle: right and down are the way numbers grow.
            let out: CGFloat = side == 1 || side == 2 ? 1 : -1
            let edge = [cell.minY, cell.maxX, cell.maxY, cell.minX][side]
            let center = isAcross ? middle.x : middle.y
            let across = isAcross ? middle.y : middle.x
            // The arms it crosses: before its line (up or left), and after.
            let before = isAcross ? arms[0] : arms[3], after = isAcross ? arms[2] : arms[1]
            if weight == 3 {
                for (offset, near, far) in [(-gap, before, after), (gap, after, before)] {
                    let start = near == 3 ? out * gap : far == 3 ? -out * gap : 0
                    // To the far side of the line it meets there.
                    line(isAcross, center + start - out * light / 2, edge, at: across + offset, width: light)
                }
                continue
            }
            let hasOpposite = arms[(side + 2) % 4] > 0
            let doubles = [before, after].filter { $0 == 3 }.count
            let start = hasOpposite || doubles == 0 ? 0 : doubles == 2 ? out * gap : -out * gap
            let thickest = CGFloat(min(2, max(before, after, 1))) * light
            line(
                isAcross, center + start - out * thickest / 2, edge, at: across,
                width: light * CGFloat(weight))
        }
    }

    /// `kind`: across, across heavy, down, down heavy.
    func dashes(_ kind: Int, count: Int) {
        let isAcross = kind % 4 < 2
        let length = (isAcross ? cell.width : cell.height) / CGFloat(count)
        let from = isAcross ? cell.minX : cell.minY
        for n in 0..<count {
            let start = from + length * (CGFloat(n) + 0.2)
            line(
                isAcross, start, start + length * 0.6, at: isAcross ? middle.y : middle.x,
                width: light * (kind % 2 == 1 ? 2 : 1))
        }
    }

    /// A round corner, joining (`kind`) down and right, down and left, up
    /// and left, up and right.
    func arc(_ kind: Int) {
        let radius = min(cell.width, cell.height) / 2
        let isRight = kind == 0 || kind == 3, isDown = kind < 2
        let side = CGPoint(x: isRight ? cell.maxX : cell.minX, y: middle.y)
        let end = CGPoint(x: middle.x, y: isDown ? cell.maxY : cell.minY)
        context.setLineWidth(light)
        context.move(to: side)
        context.addArc(tangent1End: middle, tangent2End: end, radius: radius)
        context.addLine(to: end)
        context.strokePath()
    }

    /// `which`: 1 rising, 2 falling, 3 both.
    func diagonals(_ which: Int) {
        context.setLineWidth(light)
        if which & 1 != 0 {
            context.move(to: CGPoint(x: cell.minX, y: cell.maxY))
            context.addLine(to: CGPoint(x: cell.maxX, y: cell.minY))
        }
        if which & 2 != 0 {
            context.move(to: CGPoint(x: cell.minX, y: cell.minY))
            context.addLine(to: CGPoint(x: cell.maxX, y: cell.maxY))
        }
        context.strokePath()
    }

    func block(_ value: Int) {
        let eighthDown = { (n: Int) in snapped(cell.minY + cell.height * CGFloat(n) / 8) }
        let eighthAcross = { (n: Int) in snapped(cell.minX + cell.width * CGFloat(n) / 8) }
        let wide = cell.minX...cell.maxX, tall = cell.minY...cell.maxY
        switch value {
        case 0x2580: fill(wide, cell.minY...eighthDown(4))
        case 0x2581...0x2588: fill(wide, eighthDown(0x2588 - value)...cell.maxY)
        case 0x2589...0x258F: fill(cell.minX...eighthAcross(0x2590 - value), tall)
        case 0x2590: fill(eighthAcross(4)...cell.maxX, tall)
        case 0x2591...0x2593:
            context.saveGState()
            context.setAlpha(CGFloat(value - 0x2590) / 4)
            fill(wide, tall)
            context.restoreGState()
        case 0x2594: fill(wide, cell.minY...eighthDown(1))
        case 0x2595: fill(eighthAcross(7)...cell.maxX, tall)
        default:
            // Quarters: 1 upper left, 2 upper right, 4 lower left, 8 lower right.
            let quarters = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][value - 0x2596]
            let left = cell.minX...eighthAcross(4), right = eighthAcross(4)...cell.maxX
            let upper = cell.minY...eighthDown(4), lower = eighthDown(4)...cell.maxY
            for (bit, x, y) in [(1, left, upper), (2, right, upper), (4, left, lower), (8, right, lower)]
            where quarters & bit != 0 {
                fill(x, y)
            }
        }
    }

    func braille(_ dots: Int) {
        let size = max(1 / scale, snapped(cell.width / 4))
        // The dots' bits, across then down.
        for (n, bit) in [0, 3, 1, 4, 2, 5, 6, 7].enumerated() where dots & (1 << bit) != 0 {
            let x = snapped(cell.minX + cell.width * (n % 2 == 0 ? 0.28 : 0.72) - size / 2)
            let y = snapped(cell.minY + cell.height * (CGFloat(n / 2) + 0.5) / 4 - size / 2)
            context.fillEllipse(in: CGRect(x: x, y: y, width: size, height: size))
        }
    }

    /// The end of a chip or a prompt's part.
    func end(_ value: Int) {
        // Flat on its left, pointing right, or the other way round.
        let isRightward = value == 0xE0B0 || value == 0xE0B1 || value == 0xE0B4
        let flat = isRightward ? cell.minX : cell.maxX, tip = isRightward ? cell.maxX : cell.minX
        if value >= 0xE0B4 {
            context.saveGState()
            context.clip(to: cell)
            context.fillEllipse(
                in: CGRect(
                    x: flat - cell.width, y: cell.minY, width: cell.width * 2, height: cell.height))
            context.restoreGState()
            return
        }
        context.move(to: CGPoint(x: flat, y: cell.minY))
        context.addLine(to: CGPoint(x: tip, y: cell.midY))
        context.addLine(to: CGPoint(x: flat, y: cell.maxY))
        if value == 0xE0B0 || value == 0xE0B2 {
            context.fillPath()
        } else {
            context.setLineWidth(light)
            context.strokePath()
        }
    }
}
