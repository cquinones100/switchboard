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
        let view = WorkspaceView(pictures: Pictures())
        view.send = { self.sent.append($0) }
        view.work.now = { self.now }
        view.work.readAgain = { self.again.append($0) }
        view.work.whole = { target, answer in
            self.asked.append(target)
            guard case .pr(let id) = target, let whole = try? self.pr(id, title: titles(id)) else { return }
            answer(.success(whole))
        }
        return view
    }

    private func screen(tab: Int, view: String, panes: String = "[]") throws -> FromServer {
        try Frames.decode(
            tag: 2,
            payload: Data(
                """
                {"Native":{"Frame":{"cols":80,"rows":24,"whole":true,"changed":[],"cursor":null,"pictures":[],
                "tab":\(tab),"panes":\(panes),"view":\(view)}}}
                """.utf8))
    }
    private let area = #"{"x":0,"y":2,"cols":80,"rows":22,"covered":false,"focused":true}"#

    private func keys(_ view: WorkspaceView) throws {
        view.take(
            try Frames.decode(
                tag: 2,
                payload: Data(
                    """
                    {"Native":{"Keys":{"meta":"option","kept":[],"bound":[],"edges":[],"palette":{"key":null,"written":""},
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
        view.take(.view(tab: 1, .pr("acme/web#41", several: true, own: true)))
        view.take(try screen(tab: 1, view: area))
        XCTAssertEqual(self.title(view, 1), "Before")
        XCTAssertEqual(sent, [.view(tab: 1, .offers(["open", "tab-prs", "read-again"]))])
        title = "After"
        view.work.changed(.pr("acme/web#40"))
        XCTAssertEqual(self.title(view, 1), "Before")
        view.work.changed(.pr("acme/web#41"))
        XCTAssertEqual(self.title(view, 1), "After")
        view.take(.view(tab: 1, .pr("acme/web#42", several: true, own: false)))
        XCTAssertEqual(self.title(view, 1), "Another")
        XCTAssertEqual(asked.last, .pr("acme/web#42"))
        view.take(.viewRun(tab: 1, offer: "read-again"))
        XCTAssertEqual(again, [.pr("acme/web#42")])
    }

    func testThePicturesInItsTextAreAskedForOnceAndShown() throws {
        let view = workspace { _ in "It" }
        view.work.whole = { target, answer in
            guard case .pr(let id) = target, let whole = try? self.pr(id, title: "It", text: "```mermaid\\npie\\n```")
            else { return }
            answer(.success(whole))
        }
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(try screen(tab: 1, view: area))
        view.work.changed(.pr("acme/web#41"))
        let asks = sent.filter { $0 == .view(tab: 1, .pictures(diagrams: ["pie"], links: [])) }
        XCTAssertEqual(asks.count, 1)
        view.take(.viewPicture(tab: 1, of: "pie", key: 9))
        XCTAssertEqual(view.work.model(in: 1)?.pictures, [Mission.Diagram(source: "pie", key: 9)])
        // Back from the ticket, it asks again for what the server let go.
        view.take(.view(tab: 1, .ticket("ABC-1")))
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        XCTAssertEqual(sent.filter { $0 == .view(tab: 1, .pictures(diagrams: ["pie"], links: [])) }.count, 2)
    }

    func testAPageUnderTheViewIsOutOfSightUntilItCloses() throws {
        let view = workspace { _ in "It" }
        let pane = #"[{"pane":7,"x":0,"y":2,"cols":80,"rows":22,"scrolls":false,"covered":false,"focused":false}]"#
        view.take(.page(tab: 1, Page(pane: 7, address: "http://127.0.0.1:1/")))
        view.take(try screen(tab: 1, view: "null", panes: pane))
        let page = try XCTUnwrap(view.subviews.first { $0 is PageView })
        XCTAssertFalse(page.isHidden)
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(try screen(tab: 1, view: area, panes: pane))
        XCTAssertTrue(page.isHidden)
        view.take(.view(tab: 1, nil))
        view.take(try screen(tab: 1, view: "null", panes: pane))
        XCTAssertFalse(page.isHidden)
    }

    func testOnlyAWebAddressInItsTextIsOpened() throws {
        var opened: [String] = []
        let view = workspace { _ in "It" }
        view.openLink = { url, _ in opened.append(url.absoluteString) }
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        for link in ["mailto:sam@example.com?body=hi", "file:///etc/hosts", "https://example.com/a"] {
            view.work.perform([.open(link)], in: 1)
        }
        XCTAssertEqual(opened, ["https://example.com/a"])
    }

    func testAnotherBuildOfTheServerIsAskedAgain() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(try screen(tab: 1, view: area))
        XCTAssertEqual(asked.count, 1)
        view.take(.hello(version: 7))
        XCTAssertEqual(asked.count, 2)
    }

    func testOneBackAfterFiveMinutesAwayIsReadAgain() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(try screen(tab: 1, view: area))
        XCTAssertEqual(asked.count, 1)
        for (away, times) in [(60.0, 1), (300.0, 2)] {
            view.take(try screen(tab: 2, view: "null"))
            now += away
            view.take(try screen(tab: 1, view: area))
            XCTAssertEqual(asked.count, times)
        }
    }

    func testAChangeToOneOutOfSightIsReadOnceItIsBack() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(try screen(tab: 1, view: area))
        view.take(try screen(tab: 2, view: "null"))
        view.work.changed(.pr("acme/web#41"))
        XCTAssertEqual(asked.count, 1)
        view.take(try screen(tab: 1, view: area))
        XCTAssertEqual(asked.count, 2)
        view.take(try screen(tab: 1, view: area))
        XCTAssertEqual(asked.count, 2)
    }

    func testAnotherViewInItsPlaceSaysWhatItsMenuCanDoThoughItIsTheSame() throws {
        let view = workspace { _ in "It" }
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(.view(tab: 1, .pr("acme/web#42", several: false, own: true)))
        let offers = ToServer.view(tab: 1, .offers(["open", "read-again"]))
        XCTAssertEqual(sent, [offers, offers])
    }

    func testOnlyTheWorkspacesOwnKeysReachTheServerWhileItHasTheKeys() throws {
        let view = workspace { _ in "It" }
        try keys(view)
        view.take(.view(tab: 1, .pr("acme/web#41", several: false, own: true)))
        view.take(try screen(tab: 1, view: area))
        sent = []
        let window = Key(.char("w"), Mods(ctrl: true)), menu = Key(.char("v"), Mods(alt: true))
        for key in [Key(.char("x")), Key(.char("6")), window, Key(.char("h")), Key(.char("h")), menu] { view.sendKey(.key(key)) }
        view.paste(nil)
        // A digit may be the rest of a tab's number.
        XCTAssertEqual(sent, [.key(Key(.char("6"))), .key(window), .key(Key(.char("h"))), .key(menu)])
        // Closed by a key of its own, which the server is told.
        sent = []
        view.sendKey(.key(Key(.char("q"))))
        XCTAssertEqual(sent, [.view(tab: 1, .closed)])
        XCTAssertNil(view.work.model(in: 1))
        // The pane under it has the keys once the server says so.
        view.take(try screen(tab: 1, view: "null"))
        view.sendKey(.key(Key(.char("x"))))
        XCTAssertEqual(sent.last, .key(Key(.char("x"))))
    }
}
