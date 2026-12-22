import CoreText
import XCTest

@testable import SwitchboardKit

final class GridTests: XCTestCase {
    private func font(_ size: CGFloat) -> CTFont { CTFontCreateWithName("Menlo" as CFString, size, nil) }

    func testACellIsWholePixelsOfTheFontsSize() {
        for scale in [1.0, 2.0] {
            let metrics = CellMetrics(font: font(13), scale: scale)
            for side in [metrics.width, metrics.height, metrics.baseline] {
                XCTAssertEqual(side * scale, (side * scale).rounded())
            }
            XCTAssertEqual(metrics.width, 7.83, accuracy: 0.5 / scale)
            XCTAssertGreaterThan(metrics.baseline, metrics.height / 2)
        }
    }

    func testTheGridIsTheWholeCellsAWindowHolds() {
        let metrics = CellMetrics(font: font(13), scale: 2)
        let room = CGSize(width: metrics.width * 80 + 3, height: metrics.height * 24 + 3)
        XCTAssertEqual(
            metrics.grid(in: room),
            GridSize(
                cols: 80, rows: 24, xpixel: Int(metrics.width * 160), ypixel: Int(metrics.height * 48)))
        // A larger font makes a smaller grid, and none is without a cell.
        XCTAssertLessThan(CellMetrics(font: font(20), scale: 2).grid(in: room).cols, 80)
        let least = metrics.grid(in: .zero)
        XCTAssertEqual([least.cols, least.rows], [1, 1])
    }

    func testAPaneWithoutTheKeysIsToldByItsBackground() throws {
        let area = PaneArea(pane: 1, x: 0, y: 0, cols: 2, rows: 1, scrolls: true, covered: false, focused: nil)
        let tint = { (cells: String) in
            let json = """
                {"cols":2,"rows":1,"whole":true,"changed":[{"y":0,"runs":[\(cells)]}],"cursor":null,
                "pictures":[],"tab":null,"panes":[]}
                """
            var drawn = Cells()
            _ = drawn.take(try JSONDecoder().decode(Screen.self, from: Data(json.utf8)))
            return drawn.tint(of: area)
        }
        XCTAssertEqual(try tint(#"{"x":0,"cells":["a","b"],"bg":[9,9,9]}"#), .rgb(9, 9, 9))
        XCTAssertNil(try tint(#"{"x":0,"cells":["a"],"bg":[9,9,9]}"#))
    }
}
