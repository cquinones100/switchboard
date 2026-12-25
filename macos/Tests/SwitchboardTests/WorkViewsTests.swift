import AppKit
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

/// The app's own views of the tabs' PRs and tickets, as the workspace has
/// them: opened, read and closed as the server says, and by their keys.
final class WorkViewsTests: XCTestCase {
    private var sent: [ToServer] = []
    private var asked: [Core.Target] = []
    private var again: [Core.Target] = []
    private var now = Date(timeIntervalSince1970: 1_790_000_000)
    private let suite = "switchboard-tests-\(UUID().uuidString)"
    private lazy var defaults = UserDefaults(suiteName: suite)!

    override func tearDown() { defaults.removePersistentDomain(forName: suite) }

    /// A view by the pane there is, over it or beside it.
    private func by(_ shown: Viewed, covers: Bool = true) -> AppView {
        AppView(shown, over: 7, covers: covers, keys: true)
    }

    /// Another tab comes to the front, with none.
    private func goAway(_ view: WorkspaceView) {
        view.work.place(nil, in: 2, hasKeys: false, look: Look(theme: .dark))
    }

    private func pr(_ id: Core.PrId, title: String, text: String = "Why.") throws -> WorkView.Whole {
        let number = id.split(separator: "#")[1]
        let json = """
            {"pr":{"id":"\(id)","title":"\(title)","url":"https://github.com/acme/web/pull/\(number)",
             "line":"","state":"open","in_merge_queue":false,"review":null,
             "checks":{"passed":0,"failed":0,"running":0},
             "read":{"at":1790000000000,"reading":false,"failed":null}},"checks":[],"text":"\(text)","about":null}
            """
        return .pr(try Core.decoder.decode(Core.WholePr.self, from: Data(json.utf8)))
    }

    /// A workspace whose PRs are titled as `titles` has them.
    private func workspace(_ titles: @escaping (Core.PrId) -> String) -> WorkspaceView {
        _ = NSApplication.shared
        var arranged = Arrangement()
        arranged.focus(7)
        let kept = try? JSONEncoder().encode(Desk.Kept(front: 1, arrangements: [1: arranged]))
        defaults.set(kept, forKey: "desk")
        let view = WorkspaceView(pictures: Pictures(), defaults: defaults)
        view.setFrameSize(NSSize(width: 1300, height: 800))
        view.outside.send = { self.sent.append($0) }
        view.work.now = { self.now }
        view.work.readAgain = { self.again.append($0) }
        view.work.whole = { target, answer in
            self.asked.append(target)
            guard case .pr(let id) = target, let whole = try? self.pr(id, title: titles(id)) else { return }
            answer(.success(whole))
        }
        return view
    }


    private func keys(_ view: WorkspaceView) throws {
        view.take(
            try Frames.decode(
                tag: 2,
                payload: Data(
                    """
                    {"Native":{"Keys":{"meta":"option","kept":[],"bound":[],"edges":[],"alone":[],"tabs":[],"palette":{"key":null,"written":""},
                    "plain":[{"code":{"Char":"w"},"mods":{"shift":false,"alt":false,"ctrl":true}}],
                    "starts":[{"code":{"Char":"w"},"mods":{"shift":false,"alt":false,"ctrl":true}}]}}}
                    """.utf8)))
    }

    private func title(_ view: WorkspaceView, _ tab: Int) -> String? {
        view.work.model(in: tab)?.view.page(at: now)?.title
    }

    func testAChangeReadsItAgainAndAnotherPRPickedShows() throws {
        var title = "Before"
        let view = workspace { $0 == "acme/web#41" ? title : "Another" }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: true, own: true))))
        view.changed()
        XCTAssertEqual(self.title(view, 1), "Before")
        XCTAssertEqual(sent, [.view(tab: 1, .offers(["open", "tab-prs", "read-again"]))])
        title = "After"
        view.work.changed(.pr("acme/web#40"))
        XCTAssertEqual(self.title(view, 1), "Before")
        view.work.changed(.pr("acme/web#41"))
        XCTAssertEqual(self.title(view, 1), "After")
        view.take(.view(tab: 1, by(.pr("acme/web#42", several: true, own: false))))
        XCTAssertEqual(self.title(view, 1), "Another")
        XCTAssertEqual(asked.last, .pr("acme/web#42"))
        view.take(.viewRun(tab: 1, offer: "read-again"))
        XCTAssertEqual(again, [.pr("acme/web#42")])
    }

    func testOneReadAgainLeavesTheSidebarItsKeys() throws {
        let view = workspace { _ in "It" }
        view.changed()
        view.take(.perform("focus-sidebar"))
        let opened = by(.pr("acme/web#41", several: false, own: true))
        view.take(.view(tab: 1, opened))
        XCTAssertFalse(view.sidebar.hasKeys, "opened, it takes them")
        view.take(.perform("focus-sidebar"))
        view.take(.view(tab: 1, opened))
        XCTAssertTrue(view.sidebar.hasKeys)
        view.take(.view(tab: 1, by(.ticket("ABC-1"))))
        XCTAssertFalse(view.sidebar.hasKeys)
    }

    func testThePicturesInItsTextAreAskedForOnceAndShown() throws {
        let view = workspace { _ in "It" }
        view.work.whole = { target, answer in
            guard case .pr(let id) = target, let whole = try? self.pr(id, title: "It", text: "```mermaid\\npie\\n```")
            else { return }
            answer(.success(whole))
        }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        view.changed()
        view.work.changed(.pr("acme/web#41"))
        let asks = sent.filter { $0 == .view(tab: 1, .pictures(diagrams: ["pie"], links: [])) }
        XCTAssertEqual(asks.count, 1)
        view.take(.viewPicture(tab: 1, of: "pie", key: 9))
        XCTAssertEqual(view.work.model(in: 1)?.pictures, [Mission.Diagram(source: "pie", key: 9)])
        // Back from the ticket, it asks again for what the server let go.
        view.take(.view(tab: 1, by(.ticket("ABC-1"))))
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        XCTAssertEqual(sent.filter { $0 == .view(tab: 1, .pictures(diagrams: ["pie"], links: [])) }.count, 2)
    }

    func testThePaneUnderTheViewIsOutOfSightUntilItCloses() throws {
        let view = workspace { _ in "It" }
        view.changed()
        let pane = try XCTUnwrap(view.subviews.first { $0 is PaneView })
        let whole = pane.frame
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        XCTAssertTrue(pane.isHidden)
        view.take(.view(tab: 1, nil))
        XCTAssertFalse(pane.isHidden)
        XCTAssertEqual(pane.frame, whole)
    }

    func testBesideItsPaneTheTwoShareItsRoomAndTheKeysGoBetweenThem() throws {
        let view = workspace { _ in "It" }
        view.changed()
        let pane = try XCTUnwrap(view.subviews.first { $0 is PaneView })
        let whole = pane.frame
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true), covers: false)))
        sent = []
        XCTAssertFalse(pane.isHidden)
        XCTAssertEqual(pane.frame.width, ((whole.width - Arrangement.gap) / 2).rounded())
        let model = try XCTUnwrap(view.work.model(in: 1))
        XCTAssertTrue(model.hasKeys)
        view.take(.perform("select-pane-left"))
        XCTAssertFalse(model.hasKeys)
        XCTAssertEqual(sent, [.view(tab: 1, .stands(covers: false, keys: false))])
        view.take(.perform("select-pane-right"))
        XCTAssertTrue(model.hasKeys)
        view.take(.perform("next-pane"))
        XCTAssertFalse(model.hasKeys)
        view.take(.perform("last-pane"))
        XCTAssertTrue(model.hasKeys)
        view.take(.viewLeft(tab: 1))
        XCTAssertFalse(model.hasKeys)
        // Too narrow for the two, it goes over the pane, with the keys, and
        // beside it again.
        view.setFrameSize(NSSize(width: 800, height: 800))
        view.changed()
        XCTAssertTrue(pane.isHidden && model.hasKeys)
        XCTAssertEqual(sent.last, .view(tab: 1, .stands(covers: true, keys: true)))
        // Told of again, as when it is read, it still goes back.
        sent = []
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true), covers: false)))
        view.changed()
        XCTAssertTrue(pane.isHidden)
        XCTAssertTrue(sent.contains(.view(tab: 1, .stands(covers: true, keys: true))))
        view.setFrameSize(NSSize(width: 1300, height: 800))
        view.changed()
        XCTAssertFalse(pane.isHidden)
        XCTAssertEqual(sent.last, .view(tab: 1, .stands(covers: false, keys: true)))
    }

    func testOnlyAWebAddressInItsTextIsOpened() throws {
        var opened: [String] = []
        let view = workspace { _ in "It" }
        view.outside.openLink = { url, _ in opened.append(url.absoluteString) }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        for link in ["mailto:sam@example.com?body=hi", "file:///etc/hosts", "https://example.com/a"] {
            view.work.perform([.open(link)], in: 1)
        }
        XCTAssertEqual(opened, ["https://example.com/a"])
    }

    func testAnotherBuildOfTheServerIsAskedAgain() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        view.changed()
        XCTAssertEqual(asked.count, 1)
        view.take(.hello(version: Wire.version))
        XCTAssertEqual(asked.count, 2)
    }

    func testOneBackAfterFiveMinutesAwayIsReadAgain() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        view.changed()
        XCTAssertEqual(asked.count, 1)
        for (away, times) in [(60.0, 1), (300.0, 2)] {
            goAway(view)
            now += away
            view.changed()
            XCTAssertEqual(asked.count, times)
        }
    }

    func testAChangeToOneOutOfSightIsReadOnceItIsBack() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        view.changed()
        goAway(view)
        view.work.changed(.pr("acme/web#41"))
        XCTAssertEqual(asked.count, 1)
        view.changed()
        XCTAssertEqual(asked.count, 2)
        view.changed()
        XCTAssertEqual(asked.count, 2)
    }

    func testAnotherViewInItsPlaceSaysWhatItsMenuCanDoThoughItIsTheSame() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        view.take(.view(tab: 1, by(.pr("acme/web#42", several: false, own: true))))
        let offers = ToServer.view(tab: 1, .offers(["open", "read-again"]))
        XCTAssertEqual(sent, [offers, offers])
    }

    func testOnlyTheWorkspacesOwnKeysReachTheServerWhileItHasTheKeys() throws {
        let view = workspace { _ in "It" }
        try keys(view)
        view.take(.view(tab: 1, by(.pr("acme/web#41", several: false, own: true))))
        view.changed()
        sent = []
        let window = Key(.char("w"), Mods(ctrl: true)), menu = Key(.char("v"), Mods(alt: true))
        for key in [Key(.char("x")), Key(.char("6")), window, Key(.char("h")), Key(.char("h")), menu] { view.sendKey(.key(key)) }
        view.paste(nil)
        let on = On(tab: 1, pane: nil)
        XCTAssertEqual(sent, [.key(window, on: on), .key(Key(.char("h")), on: on), .key(menu, on: on)])
        // Closed by a key of its own, which the server is told.
        sent = []
        view.sendKey(.key(Key(.char("q"))))
        XCTAssertEqual(sent, [.view(tab: 1, .closed)])
        XCTAssertNil(view.work.model(in: 1))
        view.sendKey(.key(Key(.char("x"))))
        XCTAssertEqual(sent.last, .key(Key(.char("x")), on: on))
    }
}
