import AppKit
import Combine
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

/// Mission control given the server's parts while it is closed and while it is
/// open, over a window that is never put on the screen.
final class MissionControlPresenterTests: XCTestCase {
    private final class Stage: NSWindow {
        override func makeKeyAndOrderFront(_ sender: Any?) {}
    }

    private var suite = ""
    private var kept: UserDefaults!
    private var workspace: WorkspaceView!
    private var stage: NSWindow!
    private var mission: MissionControlPresenter!
    /// How many times its view was told to draw again.
    private var draws = 0
    private var watch: AnyCancellable?
    private var sent: [ToServer] = []

    override func setUpWithError() throws {
        _ = NSApplication.shared
        suite = "switchboard-tests-\(UUID().uuidString)"
        kept = try XCTUnwrap(UserDefaults(suiteName: suite))
        workspace = WorkspaceView(pictures: Pictures(), defaults: kept)
        stage = Stage(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled],
            backing: .buffered, defer: false)
        stage.isReleasedWhenClosed = false
        stage.contentView = workspace
        let actions = Actions(
            Actions.Outside(
                send: { _ in }, openLink: { _ in }, show: { _ in }, window: { [stage] in stage! },
                welcomed: {}, end: { _ in }, leaveMission: {}, partsChanged: { _ in }, changed: { _ in },
                drew: { _, _ in }, go: { _, _ in }))
        mission = MissionControlPresenter(
            MissionControlPresenter.Outside(
                send: { [weak self] in self?.sent.append($0) }, on: { nil }, actions: actions, keys: { nil }, openLink: { _ in }, changed: {}),
            pictures: Pictures(), over: workspace, kept: kept)
        watch = mission.model.objectWillChange.sink { [weak self] in self?.draws += 1 }
    }

    override func tearDown() {
        watch = nil
        kept.removePersistentDomain(forName: suite)
    }

    /// An Inbox of these items.
    private func parts(_ items: String...) throws -> Core.Parts { try parts(items) }

    private func parts(_ items: [String]) throws -> Core.Parts {
        let items = items.map {
            #"{"id":"\#($0)","title":"\#($0)","detail":"","state":"idle","search_text":"","offers":[]}"#
        }
        let views = """
            {"type":"views","views":[{"id":"inbox","heading":"Day","title":"Inbox","line":"","needs_you":0,
             "state":"idle","groups":[{"title":"Today","is_folded":false,"items":[\(items.joined(separator: ","))]}],"offers":[],
             "standing":{"type":"loaded"}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["inbox"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        return parts
    }

    private var rows: [String] { mission.model.control.sections(of: "inbox").flatMap(\.rows).map(\.id) }
    private var chosen: String? { mission.model.control.chosen(in: "inbox")?.id }

    func testWhatComesWhileItIsClosedIsShownOnlyAsItOpens() throws {
        mission.hold(try parts("a"))
        mission.hold(try parts("a", "b", "c"))
        XCTAssertEqual(draws, 0)
        XCTAssertEqual(mission.model.control.parts, Core.Parts())

        mission.open(Viewing(view: "inbox", item: "b"))
        XCTAssertEqual(draws, 1, "drawn once, with the latest")
        XCTAssertEqual(rows, ["a", "b", "c"])
        XCTAssertEqual(chosen, "b")

        // Closed again, it keeps to what it had until it opens.
        mission.closed()
        draws = 0
        mission.hold(try parts("d", "b"))
        XCTAssertEqual(draws, 0)
        XCTAssertEqual(rows, ["a", "b", "c"])
        mission.open(Viewing(view: "inbox"))
        XCTAssertEqual(rows, ["d", "b"])
        XCTAssertEqual(chosen, "b", "what was chosen stays so")
    }

    func testWhileItIsOpenItFollowsWhatComes() throws {
        mission.hold(try parts("a", "b"))
        mission.open(Viewing(view: "inbox", item: "b"))
        mission.hold(try parts("new", "a", "b", "c"))
        XCTAssertEqual(rows, ["new", "a", "b", "c"])
        XCTAssertEqual(chosen, "b")
    }

    /// Hundreds of them over the rows take SwiftUI seconds to lay out.
    func testTheAppsOwnAppKitViewsAreNoMoreForMoreRows() throws {
        func own(in view: NSView) -> Int {
            let isOwn = Bundle(for: type(of: view)) == Bundle(for: WorkspaceView.self)
            return view.subviews.reduce(isOwn ? 1 : 0) { $0 + own(in: $1) }
        }
        func views(in view: NSView) -> Int { view.subviews.reduce(1) { $0 + views(in: $1) } }
        mission.open(Viewing(view: "inbox"))
        let counts = try [2, 10].map { rows in
            mission.hold(try parts((0..<rows).map { "item \($0)" }))
            RunLoop.main.run(until: .now.addingTimeInterval(0.3))
            return (own: own(in: workspace), all: views(in: workspace))
        }
        XCTAssertGreaterThan(counts[1].all, counts[0].all, "SwiftUI drew the rows")
        XCTAssertEqual(counts[1].own, counts[0].own)
        mission.closed()
    }

    /// Autopilot with an item whose issue has a page, and one with no plan.
    private func autopilot(withPage: Bool = true) throws -> Core.Parts {
        let item = { (id: String, page: String) in
            """
            {"id":"\(id)","title":"\(id)","detail":"","state":"idle","search_text":"","offers":[],
             "work":{"title":"\(id)","says":"","failed":false,"after":[]\(page)}}
            """
        }
        // An address nothing answers at.
        let paged = item("paged", #","page":"http://127.0.0.1:9/issue""#)
        let views = """
            {"type":"views","views":[{"id":"autopilot","heading":"Work","title":"Autopilot","line":"","needs_you":0,
             "state":"idle","groups":[{"title":"Next up","is_folded":false,"items":[\(withPage ? paged + "," : "")\(item("bare", ""))]}],"offers":[],
             "standing":{"type":"loaded"}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["autopilot"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        return parts
    }

    private func wait(_ what: String, until isDone: () -> Bool) {
        let deadline = Date.now.addingTimeInterval(10)
        while !isDone(), Date.now < deadline { RunLoop.main.run(until: .now.addingTimeInterval(0.02)) }
        XCTAssertTrue(isDone(), what)
    }

    func testAKeyTypedInThePageUnderATipIsThePages() throws {
        mission.hold(try autopilot())
        mission.open(Viewing(view: "autopilot", item: "paged"))
        wait("the page in the window") { self.mission.model.page?.window != nil }
        let page = try XCTUnwrap(mission.model.page)
        mission.model.control.give(keysTo: .beside)
        stage.makeFirstResponder(page.web)
        XCTAssertTrue(page.hasKeys)
        let tip = """
            {"front":"Main","shown":[{"id":1,"window":"Main","about":null,"what":{"Cells":{"cols":4,"rows":1,
             "lines":[],"cursor":null,"pictures":[],"seat":null,"passes_keys":true}}}]}
            """
        let boxes = try XCTUnwrap(workspace.boxes)
        boxes.show(try JSONDecoder().decode(Boxes.self, from: Data(tip.utf8)))
        XCTAssertTrue(boxes.isBlocking && boxes.passesKeys)
        stage.makeFirstResponder(page.web)
        sent = []
        let q = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: stage.windowNumber, context: nil,
                characters: "q", charactersIgnoringModifiers: "q", isARepeat: false, keyCode: 12))
        _ = mission.pageTakes(q)
        XCTAssertTrue(mission.isOpen)
        XCTAssertTrue(mission.model.page === page)
        XCTAssertEqual(sent, [.key(Key(.char("q")), on: nil)], "which closes the tip")
        mission.closed()
    }

    func testThePageAndItsKeysStayWhileAnUpdateLeavesItsItemOut() throws {
        mission.hold(try autopilot())
        mission.open(Viewing(view: "autopilot", item: "paged"))
        wait("the page in the window") { self.mission.model.page?.window != nil }
        let page = try XCTUnwrap(mission.model.page)
        mission.model.control.give(keysTo: .beside)
        stage.makeFirstResponder(page.web)
        for hasIt in [false, true] {
            mission.hold(try autopilot(withPage: hasIt))
            RunLoop.main.run(until: .now.addingTimeInterval(0.4))
            XCTAssertTrue(mission.model.page === page)
            XCTAssertTrue(page.hasKeys)
        }
        XCTAssertEqual(mission.model.control.chosen(in: "autopilot")?.id, "paged")
        mission.closed()
    }

    func testTheChosenItemsPageIsBesideTheBoardWhileItIsOpen() throws {
        mission.hold(try autopilot())
        mission.open(Viewing(view: "autopilot", item: "paged"))
        wait("the page") { self.mission.model.page != nil }
        let page = mission.model.page
        mission.hold(try autopilot())
        XCTAssertTrue(mission.model.page === page, "what comes loads it no other time")
        mission.open(Viewing(view: "autopilot", item: "bare"))
        XCTAssertNil(mission.model.page)
        mission.open(Viewing(view: "autopilot", item: "paged"))
        wait("the page again") { self.mission.model.page != nil }
        // It has the keys until it goes, then the board does.
        wait("the page in the window") { self.mission.model.page?.window != nil }
        let again = try XCTUnwrap(mission.model.page)
        stage.makeFirstResponder(again.web)
        XCTAssertTrue(again.hasKeys)
        // A key it has no use for comes up from it, and is not mission control's.
        let escape = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: stage.windowNumber, context: nil,
                characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53))
        let above = sequence(first: again as NSView) { $0.superview }
        let content = try XCTUnwrap(above.first { $0 is KeyView })
        XCTAssertFalse(again.takes(escape, .key(Key(.named("Esc"))), isWorkspaces: false, isBound: false))
        content.keyDown(with: escape)
        XCTAssertNotNil(mission.model.page, "still open")
        mission.model.control.give(keysTo: .beside)
        mission.open(Viewing(view: "autopilot", item: "bare"))
        XCTAssertEqual(mission.model.control.focus, .list)
        XCTAssertFalse(again.hasKeys)
        mission.open(Viewing(view: "autopilot", item: "paged"))
        wait("the page once more") { self.mission.model.page != nil }
        mission.closed()
        XCTAssertNil(mission.model.page)
    }
}
