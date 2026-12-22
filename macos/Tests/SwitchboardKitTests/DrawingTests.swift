import CoreText
import XCTest

@testable import SwitchboardKit

/// What a row looks like, read back from the pixels it was drawn in.
final class DrawingTests: XCTestCase {
    private static let fonts = URL(filePath: #filePath)
        .deletingLastPathComponent().appending(path: "../../Fonts").standardizedFileURL

    /// The font the app carries, from its file.
    private func carriedFont() throws -> CTFont {
        let file = Self.fonts.appending(path: "JetBrainsMono-Regular.ttf")
        let found = CTFontManagerCreateFontDescriptorsFromURL(file as CFURL) as? [CTFontDescriptor]
        return CTFontCreateWithFontDescriptor(try XCTUnwrap(found?.first), 13, nil)
    }

    private func cells(_ text: String) -> [Cell] { text.map { Cell(text: String($0)) } }

    func testAFacePickedBoldIsDrawnBold() throws {
        let menlo = { (name: String) in CTFontCreateWithName(name as CFString, 13, nil) }
        let plain = try drawn(cells("m"), font: menlo("Menlo-Regular")).pixels
        XCTAssertNotEqual(plain, try drawn(cells("m"), font: menlo("Menlo-Bold")).pixels)
    }

    /// Whether each pixel of a row has anything drawn in it, by column.
    private func drawn(_ row: [Cell], font: CTFont) throws -> (pixels: [[Bool]], cell: (Int, Int)) {
        let painter = CellPainter(font: font, scale: 2, theme: .dark)
        let (width, height) = (Int(painter.metrics.width * 2), Int(painter.metrics.height * 2))
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: width * row.count, height: height, bitsPerComponent: 8,
                bytesPerRow: width * row.count * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.translateBy(x: 0, y: CGFloat(height))
        context.scaleBy(x: 2, y: -2)
        painter.draw(row, at: .zero, in: context)
        let bytes = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
        let pixels = (0..<width * row.count).map { x in
            (0..<height).map { y in bytes[(y * width * row.count + x) * 4] > 0x60 }
        }
        return (pixels, (width, height))
    }

    func testLigaturesJoin() throws {
        let font = try carriedFont()
        let joined = try drawn(cells("->"), font: font).pixels
        // Apart, since what looks unlike isn't laid out together.
        var apart = cells("->")
        apart[1].bg = .rgb(0x16, 0x16, 0x1E)
        XCTAssertNotEqual(joined, try drawn(apart, font: font).pixels)
    }

    func testEachCharacterStaysInItsCell() throws {
        let font = try carriedFont()
        let long = String(repeating: "i", count: 60)
        let (pixels, (width, _)) = try drawn(cells(long), font: font)
        XCTAssertEqual(Array(pixels.prefix(width)), Array(pixels.suffix(width)))
    }

    func testAFontOfManyWidthsStaysInItsCells() throws {
        let font = CTFontCreateWithName("Helvetica" as CFString, 13, nil)
        let (pixels, (width, _)) = try drawn(cells("iiiiiiiil"), font: font)
        let letter = { (n: Int) in Array(pixels[n * width..<(n + 1) * width]) }
        XCTAssertTrue(letter(0).joined().contains(true))
        XCTAssertEqual(letter(0), letter(7))
        XCTAssertTrue(letter(8).joined().contains(true))
    }

    func testLinesAndBlocksReachTheCellsEdges() throws {
        let font = try carriedFont()
        let (line, (width, height)) = try drawn(cells("──"), font: font)
        XCTAssertTrue(line.allSatisfy { $0.contains(true) })
        XCTAssertTrue(try drawn(cells("█"), font: font).pixels.allSatisfy { !$0.contains(false) })
        let half = try drawn(cells("▌"), font: font).pixels
        XCTAssertEqual(half.map { $0[0] }, (0..<width).map { $0 < width / 2 })
        let bar = try drawn(cells("│"), font: font).pixels
        XCTAssertEqual(bar.filter { $0.allSatisfy { $0 } }.count, 2)
        // A corner meets the line beside it and the one under it.
        let corner = try drawn(cells("╭─"), font: font).pixels
        XCTAssertEqual(corner[width - 1], corner[width])
        XCTAssertEqual(corner.map { $0[height - 1] }.filter { $0 }.count, 2)
        // A chip's end is flat on the chip's side.
        let end = try drawn(cells("\u{E0B6}"), font: font).pixels
        XCTAssertFalse(end[0][0])
        XCTAssertGreaterThan(end[width - 1].filter { $0 }.count, height * 9 / 10)
    }

    func testAPicturesPlaceIsLeftBlank() throws {
        let row = [Cell(text: "\u{10EEEE}\u{305}")]
        XCTAssertFalse(try drawn(row, font: carriedFont()).pixels.joined().contains(true))
    }

    func testEveryLineCharacterHasItsArms() throws {
        let font = try carriedFont()
        for value in 0x2500...0x259F {
            let character = String(Character(Unicode.Scalar(value)!))
            let pixels = try drawn(cells(character), font: font).pixels
            // The lightest shade is fainter than what counts as drawn.
            XCTAssertTrue(value == 0x2591 || pixels.joined().contains(true), character)
        }
    }
}
