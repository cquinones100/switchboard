import AppKit
import SwiftUI
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

/// The header over a tab's panes, as it is drawn.
final class TabHeaderTests: XCTestCase {
    private static let (width, secondRow) = (600, 30)
    private let long = String(String(repeating: "A long name ", count: 7).prefix(80))

    private static let keys = ["⌥C", "⌥D", "⌥V", "⌥I", "⌥E", "⌥H", "⌥K"]
    private static let cmdKeys = ["⌃⌘C", "⌘D", "⌃⌘V", "⌘I", "⌘E", "⌃⌘H", "⌘K"]

    private func drawn(
        _ name: String, leading: CGFloat = 0, isLinked: Bool = true, keys: [String] = keys, lit: String = "Claude",
        width: Int = width, color: Core.TabColor? = nil, theme: Theme = .dark
    ) throws -> NSBitmapImageRep {
        _ = NSApplication.shared
        let link = TabHeader.Link(words: "PR 12345", url: URL(string: "https://github.com/acme/web/pull/12345"))
        let titles = ["Claude", "Diff", "PR", "Ticket", "Note", "History", "Artifacts"]
        let header = TabHeader(
            name: name, place: "web · fix-login", color: color, links: isLinked ? [link] : [],
            segments: zip(titles, keys).map {
                .init(title: $0, command: $0, isLit: $0 == lit, isOffered: true, key: $1)
            },
            listKey: "", paletteKey: "", leading: leading, stopped: [], run: { _ in }, openLink: { _ in },
            menu: { _ in }, toggleList: {}, openPalette: {})
        let look = Look(theme: theme)
        let view = NSHostingView(rootView: header.background(look.desk).environment(\.look, look))
        view.frame = NSRect(x: 0, y: 0, width: CGFloat(width), height: Scale.header)
        view.layoutSubtreeIfNeeded()
        // One pixel a point, whatever the screen.
        let image = try XCTUnwrap(
            NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: Int(Scale.header), bitsPerSample: 8,
                samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                bytesPerRow: 0, bitsPerPixel: 0))
        view.cacheDisplay(in: view.bounds, to: image)
        if let folder = ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_PICTURES"] {
            try image.representation(using: .png, properties: [:])?
                .write(to: URL(filePath: folder).appending(path: "header-\(name.count)-\(Int(leading))-\(isLinked)-\(width)-\(keys[0])-\(lit)-\(color == nil ? "plain" : "colored")-\(theme.isLight ? "light" : "dark").png"))
        }
        return image
    }

    private func pixels(_ image: NSBitmapImageRep, _ columns: Range<Int>, _ rows: Range<Int>) -> [NSColor?] {
        rows.flatMap { y in columns.map { image.colorAt(x: $0, y: y) } }
    }

    /// The columns of the first row with something of a link's blue.
    private func linkColumns(_ image: NSBitmapImageRep) -> [Int] {
        (0..<Self.width).filter { x in
            (0..<Self.secondRow).contains { y in
                image.colorAt(x: x, y: y).map { $0.blueComponent - $0.redComponent > 0.3 } ?? false
            }
        }
    }

    func testTheSegmentsStayInPlaceWhateverTheName() throws {
        let rows = Self.secondRow..<Int(Scale.header)
        let short = pixels(try drawn("a"), 0..<Self.width, rows)
        XCTAssertGreaterThan(Set(short).count, 2, "the segments are drawn there")
        XCTAssertTrue(short == pixels(try drawn(long), 0..<Self.width, rows))
        XCTAssertTrue(short == pixels(try drawn("a", leading: 72), 0..<Self.width, rows), "with the sidebar hidden")
    }

    func testALongNameLeavesTheLinksAndTheButtonsInView() throws {
        let buttons = Self.width - 90..<Self.width
        let (short, whole) = (try drawn("a"), try drawn(long))
        XCTAssertTrue(pixels(short, buttons, 0..<Self.secondRow) == pixels(whole, buttons, 0..<Self.secondRow))
        XCTAssertTrue(linkColumns(try drawn("a", isLinked: false)).isEmpty)
        let (near, far) = (linkColumns(short), linkColumns(whole))
        XCTAssertFalse(near.isEmpty)
        XCTAssertEqual(Double(near.count), Double(far.count), accuracy: 3, "the link is whole")
        XCTAssertLessThan(try XCTUnwrap(far.last), buttons.lowerBound)
    }

    /// The columns of the second row where two pictures differ.
    private func changed(_ one: NSBitmapImageRep, _ other: NSBitmapImageRep) -> [Int] {
        (0..<one.pixelsWide).filter { x in
            (Self.secondRow..<Int(Scale.header)).contains { one.colorAt(x: x, y: $0) != other.colorAt(x: x, y: $0) }
        }
    }

    func testItWearsTheTabsColorUnderABandOfIt() throws {
        let color = Core.TabColor.hue(315, step: .light, shade: .soft)
        let parts = { (at: NSColor?) in
            let its = try XCTUnwrap(at)
            return [its.redComponent, its.greenComponent, its.blueComponent].map { Int(($0 * 255).rounded()) }
        }
        for theme in [Theme.dark, .light] {
            let (plain, tinted) = (try drawn("a", theme: theme), try drawn("a", color: color, theme: theme))
            // The band, and under it a corner with nothing else drawn in it.
            let (band, under) = (try parts(tinted.colorAt(x: 5, y: 1)), try parts(tinted.colorAt(x: 5, y: 56)))
            let (desk, whole) = (try parts(plain.colorAt(x: 5, y: 56)), color.rgb)
            XCTAssertEqual(try parts(plain.colorAt(x: 5, y: 1)), desk, "none without a color")
            for (at, part) in [whole.red, whole.green, whole.blue].map(Int.init).enumerated() {
                XCTAssertEqual(Double(band[at]), Double(part), accuracy: 6)
                let share = theme.isLight ? 0.4 : 0.2
                XCTAssertEqual(
                    Double(under[at]), Double(desk[at]) + Double(part - desk[at]) * share, accuracy: 6)
            }
        }
    }

    /// The window at its smallest, with the sidebar as wide as it starts and
    /// as wide as it goes.
    func testEveryButtonAndItsKeyIsInViewInANarrowWindow() throws {
        for (width, keys) in [(452, Self.keys), (452, Self.cmdKeys), (240, Self.keys), (240, Self.cmdKeys)] {
            let none = try drawn("a", keys: keys, lit: "", width: width)
            let first = changed(none, try drawn("a", keys: keys, width: width))
            let last = changed(none, try drawn("a", keys: keys, lit: "Artifacts", width: width))
            XCTAssertGreaterThanOrEqual(try XCTUnwrap(first.first), Int(Scale.wide), "\(width) \(keys)")
            if width == 452, keys == Self.keys { XCTAssertGreaterThan(try XCTUnwrap(last.last), 360, "with its words") }
            XCTAssertLessThanOrEqual(try XCTUnwrap(last.last), width - Int(Scale.wide), "\(width) \(keys)")
        }
    }
}
