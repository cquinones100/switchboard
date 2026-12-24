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
}
