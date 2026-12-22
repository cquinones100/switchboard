import XCTest

@testable import SwitchboardKit

final class PaneScrollTests: XCTestCase {
    /// 10 rows of a pane with 100, as the server gives them.
    private func history(top: Int, total: Int = 100) -> History {
        let first = max(0, top - 10)
        return History(
            pane: 1, total: total, top: top, visible: 10, first: first,
            given: min(top + 20, total) - first, rows: [])
    }

    private func live() -> PaneScroll {
        var scroll = PaneScroll(pane: 1)
        XCTAssertNil(scroll.take(history(top: 90), isAnswering: true))
        return scroll
    }

    func testPartOfARowMovesTheRowsAndAsksForEachWholeOne() {
        var scroll = live()
        XCTAssertTrue(scroll.isLive)
        XCTAssertEqual(scroll.move(back: 0.25), 1)
        XCTAssertEqual(scroll.position, 89.75)
        XCTAssertNil(scroll.move(back: 0.5))
        XCTAssertEqual(scroll.move(back: 2), 2)
        XCTAssertEqual(scroll.position, 87.25)
        XCTAssertEqual(scroll.move(back: -1), -1)
        XCTAssertFalse(scroll.isLive)
    }

    func testWhatIsScrolledBeforeTheRowsComeIsKept() {
        var scroll = PaneScroll(pane: 1)
        XCTAssertNil(scroll.move(back: 1.5))
        XCTAssertEqual(scroll.take(history(top: 90), isAnswering: true), 2)
        XCTAssertEqual(scroll.position, 88.5)
    }

    func testItGoesNoFurtherThanTheRowsItHas() {
        var scroll = live()
        XCTAssertEqual(scroll.move(back: 50), 10)
        XCTAssertEqual(scroll.position, 80)
        XCTAssertNil(scroll.take(history(top: 80), isAnswering: true))
        XCTAssertEqual(scroll.move(back: -50), -10)
        XCTAssertNil(scroll.take(history(top: 90), isAnswering: true))
        XCTAssertTrue(scroll.isLive)
    }

    func testRowsOnTheWayToWhereItAskedChangeNothing() {
        var scroll = live()
        XCTAssertEqual(scroll.move(back: 5.5), 6)
        XCTAssertNil(scroll.take(history(top: 88), isAnswering: true))
        XCTAssertEqual(scroll.position, 84.5)
        // The server never got there: it goes where the server is.
        scroll.settle()
        XCTAssertEqual(scroll.position, 88.5)
    }

    func testAMoveByAnotherClientIsFollowed() {
        var scroll = live()
        XCTAssertEqual(scroll.move(back: 5.5), 6)
        XCTAssertNil(scroll.take(history(top: 40), isAnswering: false))
        XCTAssertEqual(scroll.position, 40.5)
        XCTAssertNil(scroll.take(history(top: 90), isAnswering: false))
        XCTAssertTrue(scroll.isLive)
    }

    func testTheScrollerGoesAnywhere() {
        var scroll = live()
        XCTAssertEqual(scroll.move(to: 0), 90)
        XCTAssertEqual(scroll.position, 0)
    }
}
