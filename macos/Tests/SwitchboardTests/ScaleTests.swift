import AppKit
import SwiftUI
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

/// The sizes boards 273 to 275 state for their look in between.
final class ScaleTests: XCTestCase {
    func testItHoldsTheBoardsSizes() {
        XCTAssertEqual([Scale.text, Scale.title, Scale.plain, Scale.small], [12.5, 13, 12, 11])
        XCTAssertEqual([Scale.top, Scale.header, Scale.caption, Scale.foot, Scale.head], [36, 58, 24, 24, 22])
        XCTAssertEqual([Scale.row, Scale.tab, Scale.card, Scale.field, Scale.button], [22, 38, 72, 24, 20])
        XCTAssertEqual([Scale.pill, Scale.pillWidth, Scale.band], [16, 28, 3])
        XCTAssertEqual([Scale.lead, Scale.space, Scale.pad, Scale.wide], [3, 6, 8, 10])
        XCTAssertEqual([Scale.gap, Scale.cardPad, Scale.headGap, Scale.fieldGap], [6, 6, 2, 4])
        XCTAssertEqual(Scale.inset, CGSize(width: 10, height: 8))
        XCTAssertEqual([Scale.round, Scale.corner], [5, 8])
    }

    func testWhatIsPressedIsAtLeast18PointsHigh() {
        for size in [Scale.button, Scale.field, Scale.row, Scale.foot, Scale.head] {
            XCTAssertGreaterThanOrEqual(size, 18)
        }
    }

    func testTheHeadersRowsFitInIt() {
        let segments = Scale.button + 2 * Scale.track
        let rows = (Scale.top - Scale.button) / 2 + Scale.button + Scale.lead + segments
        XCTAssertLessThanOrEqual(rows, Scale.header)
    }

    /// What the boards say fits in their 820 points of window, and in the
    /// palette and a tab's menu.
    func testAsMuchFitsAsTheBoardsSay() {
        let pane = 820 - Scale.header - 2 * Scale.gap - Scale.caption - 2 * Scale.inset.height
        XCTAssertEqual(Int(pane / 18), 39, "rows of the terminal's own text")
        XCTAssertEqual(PaletteModel.page + 1, 18)
        XCTAssertEqual(OptionsView.most, 19)
    }

    /// A view's text, rows, paddings, gaps and corners are the scale's. What
    /// a pane draws in its cells is the terminal's.
    func testNoViewSetsASizeOfItsOwn() throws {
        let sources = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../Sources/Switchboard").standardizedFileURL
        let number = #"-?[1-9][0-9]*(\.[0-9]+)?\b(?! \*)"#
        let own = try [
            #"\.system\(size: ([^),]*[?:] )?"# + number + #"(?! \?)"#,
            #"(ystemFont|Font)\(ofSize: "# + number,
            #"\.padding\(([^()]*[,?:] )?"# + number,
            #"\b[sS]pacing(: |\()"# + number,
            #"\b[gG]ap( =|:) ([^,)]*[?:] )?"# + number,
            #"cornerRadius( =|:) -?([4-9]|[1-9][0-9])\b"#,
            // A line and a picture's room are no row's height, nor a bar's end a corner.
            #"\.frame\([^()]*\b(minH|h)eight: ([4-9]|[1-5][0-9])(\.[0-9]+)?\b"#,
        ].map { try NSRegularExpression(pattern: $0) }
        let files = try FileManager.default.contentsOfDirectory(at: sources, includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "swift" && $0.lastPathComponent != "Look.swift" }
        XCTAssertGreaterThan(files.count, 30)
        for file in files {
            for (at, line) in try String(contentsOf: file, encoding: .utf8).components(separatedBy: "\n").enumerated() {
                let whole = NSRange(line.startIndex..., in: line)
                XCTAssertFalse(
                    own.contains { $0.firstMatch(in: line, range: whole) != nil },
                    "\(file.lastPathComponent):\(at + 1) sets its own: \(line.trimmingCharacters(in: .whitespaces))")
            }
        }
    }
}
