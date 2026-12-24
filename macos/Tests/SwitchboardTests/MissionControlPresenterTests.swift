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

    override func setUpWithError() throws {
        _ = NSApplication.shared
        suite = "switchboard-tests-\(UUID().uuidString)"
        kept = try XCTUnwrap(UserDefaults(suiteName: suite))
        workspace = WorkspaceView(pictures: Pictures(), defaults: kept)
        stage = Stage(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled],
            backing: .buffered, defer: true)
        stage.isReleasedWhenClosed = false
        stage.contentView = workspace
        let actions = Actions(
            Actions.Outside(
                send: { _ in }, openLink: { _ in }, show: { _ in }, window: { [stage] in stage! },
                welcomed: {}, end: { _ in }, leaveMission: {}, partsChanged: { _ in }, changed: { _ in },
                drew: { _, _ in }, go: { _, _ in }))
        mission = MissionControlPresenter(
            MissionControlPresenter.Outside(
                send: { _ in }, on: { nil }, actions: actions, keys: { nil }, openLink: { _ in }, changed: {}),
            pictures: Pictures(), over: workspace, kept: kept)
        watch = mission.model.objectWillChange.sink { [weak self] in self?.draws += 1 }
    }

    override func tearDown() {
        watch = nil
        kept.removePersistentDomain(forName: suite)
    }

    /// An Inbox of these items.
    private func parts(_ items: String...) throws -> Core.Parts {
        let items = items.map {
            #"{"id":"\#($0)","title":"\#($0)","detail":"","state":"idle","search_text":"","offers":[]}"#
        }
        let views = """
            {"type":"views","views":[{"id":"inbox","heading":"Day","title":"Inbox","line":"","needs_you":0,
             "state":"idle","groups":[{"title":"Today","items":[\(items.joined(separator: ","))]}],"offers":[],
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
}
