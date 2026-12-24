import AppKit
import Network
import SwitchboardKit
@preconcurrency import WebKit
import XCTest

@testable import Switchboard

/// The browser view's keys on a page of WebKit's own.
final class PageViewTests: XCTestCase {
    private final class Stage: NSWindow {
        override var isKeyWindow: Bool { true }
    }

    private struct Late: Error { let what: String }

    private var folder: URL!
    private var window: NSWindow!
    private var page: PageView!
    private let pasteboard = NSPasteboard.withUniqueName()
    private var typed: [String] = []
    private var closed = 0

    override func setUp() {
        _ = NSApplication.shared
        folder = URL.temporaryDirectory.appending(path: "page-\(UUID().uuidString)")
        window = Stage(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 436), styleMask: [.titled], backing: .buffered,
            defer: false)
        window.isReleasedWhenClosed = false
        page = make()
    }

    override func tearDown() {
        window.contentView = nil
        window.close()
        try? FileManager.default.removeItem(at: folder)
    }

    private func make() -> PageView {
        let page = PageView(
            pane: 1, pasteboard: pasteboard, zooms: SiteZooms(in: folder), moved: { _ in },
            typed: { [weak self] in self?.typed.append($0) }, openLink: { _, _ in },
            close: { [weak self] in self?.closed += 1 })
        page.frame = NSRect(x: 0, y: 0, width: 600, height: 436)
        window.contentView = page
        return page
    }

    private func wait(_ what: String, until isDone: () throws -> Bool) throws {
        let deadline = Date.now.addingTimeInterval(10)
        while try !isDone() {
            guard Date.now < deadline else { throw Late(what: what) }
            RunLoop.main.run(until: .now.addingTimeInterval(0.02))
        }
    }

    private func load(_ body: String, at address: String = "http://localhost/") throws {
        page.web.loadHTMLString("<!doctype html><body style='margin:0'>\(body)", baseURL: URL(string: address))
        try wait("the page") { try !self.page.web.isLoading && self.read("document.readyState") == "complete" }
        window.makeFirstResponder(page.web)
    }

    /// What a script of the page's own world says.
    private func read(_ script: String) throws -> String {
        var said: String?
        page.web.evaluateJavaScript("String(\(script))") { said = $0 as? String ?? "\(String(describing: $1))" }
        let deadline = Date.now.addingTimeInterval(10)
        while said == nil {
            guard Date.now < deadline else { throw Late(what: script) }
            RunLoop.main.run(until: .now.addingTimeInterval(0.01))
        }
        return said!
    }

    private func reads(_ script: String, _ what: String) throws {
        try wait("\(script) to be \(what), not \(try read(script))") { try self.read(script) == what }
    }

    /// The keys pressed with Ctrl, which go by where they are.
    private static let codes: [String: UInt16] = ["d": 2, "u": 32, "l": 37, "=": 24, "0": 29]

    /// Types a key as the window's monitor and then the window give it.
    private func press(
        _ typed: String, _ held: NSEvent.ModifierFlags = [], code: UInt16? = nil, as its: KeyMap.Press? = nil
    ) throws {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: held, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: typed,
                charactersIgnoringModifiers: typed, isARepeat: false, keyCode: code ?? Self.codes[typed] ?? 0))
        let press = its ?? KeyMap.press(for: event, keys: nil, isEasy: false)
        if !page.takes(event, press, isWorkspaces: false, isBound: false) { window.sendEvent(event) }
    }

    private func type(_ text: String) throws { for its in text { try press(String(its)) } }
    private func esc() throws { try press("\u{1B}", code: 53) }
    private func enter() throws { try press("\r", code: 36) }

    private func shown<View: NSView>(_ kind: View.Type) -> [View] {
        func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }
        return all(page).compactMap { $0 as? View }
    }

    private var address: AddressField { shown(AddressField.self)[0] }
    private var labels: [(text: String, corner: CGPoint)] { shown(PageHintsView.self)[0].labels }
    private func says(_ text: String) -> Bool { shown(NSTextField.self).contains { !$0.isHidden && $0.stringValue == text } }

    func testVimiumsKeysScrollThePage() throws {
        try load("<div style='height:5000px'></div>")
        try press("j")
        try reads("scrollY", "80")
        try type("jk")
        try reads("scrollY", "80")
        try press("d", .control)
        try reads("scrollY", "280")
        try press("u", .control)
        try reads("scrollY", "80")
        try press("G")
        try reads("scrollY", "4600")
        try type("gg")
        try reads("scrollY", "0")

        // The body's overflow is the view's here, though it has more than fits.
        try load(
            "<!doctype html><style>html, body { height: 100% } body { overflow-x: hidden }</style>"
                + "<div style='height:5000px'></div>")
        try press("j")
        try reads("scrollY", "80")
    }

    func testAPanelLaidOutFromItsBottomScrolls() throws {
        try load(
            "<div id=d style='display:flex;flex-direction:column-reverse;height:400px;overflow:auto'>"
                + "<div style='height:2000px;flex:none'></div></div>")
        try press("k")
        try reads("d.scrollTop", "-80")
        try type("gg")
        try reads("d.scrollTop", "-1600")
        try press("j")
        try reads("d.scrollTop", "-1520")
        try press("G")
        try reads("d.scrollTop", "0")
    }

    func testALabelTakesTheKeysFromTheBar() throws {
        try load("<input id=i style='width:200px'>")
        for bar in [{ try self.press("\u{F709}", code: 97) }, { try self.press("l", .control) }] {
            try bar()
            try press(";", .option, code: 41, as: .key(Key(.char(";"), Mods(alt: true))))
            try wait("its label") { self.labels.count == 1 }
            try press("s")
            try press("x")
            try reads("i.value", "x")
            _ = try read("(i.value = '', i.blur())")
        }
    }

    func testTheyGoBackAndForward() throws {
        // Only a page of a server's has a place in the history, and only one a
        // person left is gone back to.
        let listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { connection in
            connection.start(queue: .global())
            connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { _, _, _, _ in
                let body = "<!doctype html><a href='/two'>two</a>"
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n"
                let answer = head + "Content-Length: \(body.utf8.count)\r\n\r\n" + body
                connection.send(content: Data(answer.utf8), completion: .contentProcessed { _ in connection.cancel() })
            }
        }
        listener.start(queue: .global())
        defer { listener.cancel() }
        try wait("the server") { (listener.port?.rawValue ?? 0) != 0 }
        page.show("http://localhost:\(listener.port!.rawValue)/one")
        let isAt = { (path: String) in { self.page.web.url?.path == path && !self.page.web.isLoading } }
        try wait("the page", until: isAt("/one"))
        window.makeFirstResponder(page.web)
        try type("fs")
        try wait("the link", until: isAt("/two"))
        try press("H")
        try wait("the page before", until: isAt("/one"))
        try press("L")
        try wait("the page after", until: isAt("/two"))
    }

    func testAPanelOfThePagesOwnScrollsAndAFrameDoes() throws {
        try load("<div id=p style='height:400px;overflow:auto'><div style='height:2000px'></div></div>")
        try press("G")
        try reads("p.scrollTop", "1600")

        // One with nowhere to go has the page round it scroll.
        for (inside, scrolls) in [("3000px", "f.contentWindow.scrollY"), ("10px", "scrollY")] {
            try load(
                "<iframe id=f style='width:100%;height:390px;border:0' srcdoc='<div style=height:\(inside)></div>'></iframe>"
                    + "<div style='height:2000px'></div>")
            try press("j")
            try reads(scrolls, "80")
        }
    }

    func testTheyAreTypedIntoAField() throws {
        try load("<input id=i><div style='height:5000px'></div>")
        _ = try read("i.focus()")
        try type("jf/ggy")
        try reads("i.value", "jf/ggy")
        XCTAssertEqual(try read("scrollY"), "0")
        XCTAssertTrue(labels.isEmpty)

        // One that edits doesn't overtake what is typed before it.
        _ = try read("i.value = 'one two'")
        try press("f")
        try press("\u{7F}", .option, code: 51)
        try reads("i.value", "one ")

        try load("<iframe id=f srcdoc='<input id=i>'></iframe>")
        try wait("the frame") { try self.read("!!f.contentWindow.i") == "true" }
        _ = try read("f.contentWindow.i.focus()")
        try type("jf/")
        try reads("f.contentWindow.i.value", "jf/")
        // A click on a toolbar beside it that leaves the focus there.
        _ = try read("document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))")
        try type("jf/")
        try reads("f.contentWindow.i.value", "jf/jf/")
        // Or one in a frame of its own.
        try load("<iframe id=f srcdoc='<input id=i>'></iframe><iframe id=g srcdoc='<b>B</b>'></iframe>")
        try wait("the frames") {
            try self.read("!!f.contentWindow.i && !!g.contentDocument.querySelector('b')") == "true"
        }
        _ = try read("f.contentWindow.i.focus()")
        _ = try read(
            "g.contentDocument.body.dispatchEvent(new g.contentWindow.MouseEvent('mousedown', { bubbles: true }))")
        try type("jf/")
        try reads("f.contentWindow.i.value", "jf/")
    }

    func testFindingCountsAndStepsThroughTheMatches() throws {
        try load("<p>one word</p><p>two word</p><p>three WORD</p>")
        let chosen = "getSelection().anchorNode?.data?.split(' ')[0]"
        try type("/word")
        try wait("the count") { self.says("3 matches") }
        try reads(chosen, "one")
        try enter()
        XCTAssertTrue(page.web === window.firstResponder)
        for (key, on) in [("n", "two"), ("n", "three"), ("n", "one"), ("N", "three")] {
            try press(key)
            try reads(chosen, on)
        }
        try wait("what n found") { self.says("/word · 3 matches · n next, N previous") }

        try type("/zzz")
        try wait("none") { self.says("no matches") }
        try esc()
        XCTAssertFalse(address.isHidden)
        try press("/")
        try wait("the field") { self.address.isHidden }
        try press("\u{7F}", code: 51)
        XCTAssertFalse(address.isHidden)
    }

    func testTypingALabelClicksWhatItIsOn() throws {
        try load(
            "<button onclick='document.title=1'>a</button><br><button style='margin:50px' onclick='document.title=2'>b</button>"
                + "<button style='position:absolute;top:3000px'>out of sight</button>")
        try press("f")
        try wait("the labels") { self.labels.count == 2 }
        XCTAssertEqual(labels[1].corner.x, 50, accuracy: 2)
        try esc()
        XCTAssertTrue(labels.isEmpty)
        // Typed before the page has answered, one clicks all the same.
        try type("fa")
        try reads("document.title", "2")
        XCTAssertTrue(labels.isEmpty)

        try press("=", .control)
        try press("f")
        try wait("the labels, zoomed") { self.labels.count == 2 }
        try press("s")
        try reads("document.title", "1")

        // Every M- key is the workspace's while Cmd is it, and this one is the
        // page's all the same, until something is bound to it.
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: ";", charactersIgnoringModifiers: ";",
                isARepeat: false, keyCode: 41))
        let its = KeyMap.Press.key(Key(.char(";"), Mods(alt: true)))
        XCTAssertFalse(page.takes(event, its, isWorkspaces: true, isBound: true))
        XCTAssertTrue(page.takes(event, its, isWorkspaces: true, isBound: false))
        try wait("the labels by M-;") { self.labels.count == 2 }
    }

    func testAPageThatDoesNotAnswerKeepsNoKeyOfTheViews() throws {
        try load("a")
        page.web.evaluateJavaScript("setTimeout(() => { const at = Date.now(); while (Date.now() - at < 4000); })")
        RunLoop.main.run(until: .now.addingTimeInterval(0.2))
        try press("j")
        try press("l", .control)
        let asked = Date.now
        try wait("the address") { self.address.currentEditor() != nil }
        XCTAssertLessThan(Date.now.timeIntervalSince(asked), 3)
    }

    func testWhatWasSaidGoesWithThePage() throws {
        try load("<p id=p>some words</p><a href='#there'>there</a>")
        _ = try read("getSelection().selectAllChildren(p)")
        try press("y")
        try wait("the copy") { self.says("Copied 10 characters") }
        _ = try read("location.href = '#there'")
        try wait("the address") { !self.says("Copied 10 characters") }
    }

    func testWhatIsChosenIsCopied() throws {
        try load("<p id=p>some words</p>")
        pasteboard.clearContents()
        _ = try read("getSelection().selectAllChildren(p)")
        try press("y")
        try wait("the copy") { self.pasteboard.string(forType: .string) == "some words" }
        XCTAssertTrue(says("Copied 10 characters"))
    }

    func testAZoomIsKeptForTheSite() throws {
        try load("a", at: "http://localhost/a")
        try press("=", .control)
        try press("=", .control)
        XCTAssertEqual(page.web.pageZoom, 1.25)
        page = make()
        try load("b", at: "http://localhost/b")
        XCTAssertEqual(page.web.pageZoom, 1.25)
        try press("0", .control)
        XCTAssertEqual(page.web.pageZoom, 1)
        XCTAssertEqual(SiteZooms(in: folder).zoom(of: URL(string: "http://localhost/")), 100)
    }

    func testTheAddressIsEditedWithVimsKeys() throws {
        try load("a", at: "http://localhost/some")
        try press("l", .control)
        XCTAssertEqual(address.currentEditor()?.selectedRange, NSRange(location: 0, length: 21))
        XCTAssertTrue(says("INSERT"))
        try esc()
        XCTAssertTrue(says("NORMAL"))
        try type("bcw")
        XCTAssertTrue(says("INSERT"))
        try type("other")
        try press("\u{F709}", code: 97)
        XCTAssertTrue(says("INSERT"), "F6 loses nothing typed")
        try esc()
        try press("≈", .option, code: 7, as: .key(Key(.char("x"), Mods(alt: true))))
        XCTAssertEqual(address.stringValue, "http://localhost/other", "nothing typed")
        try type("0x")
        try press("u")
        XCTAssertEqual(address.stringValue, "http://localhost/other")
        try enter()
        XCTAssertEqual(typed, ["http://localhost/other"])
        XCTAssertTrue(page.web === window.firstResponder)

        try press("l", .control)
        try esc()
        try esc()
        XCTAssertTrue(page.web === window.firstResponder)
        XCTAssertEqual(typed.count, 1)
    }

    func testTheBarsButtonsAreSteppedThrough() throws {
        try load("<div style='height:5000px'></div>")
        let f6 = { try self.press("\u{F709}", code: 97) }
        try f6()
        try press("j")
        try f6()
        try press("j")
        try reads("scrollY", "80")
        try f6()
        page.clicked()
        try press("j")
        try reads("scrollY", "160")
        try f6()
        for _ in 0..<3 { try press("\t", code: 48) }
        try enter()
        XCTAssertNotNil(address.currentEditor(), "the address")
        // On from it to the menu, there being no zoom, and to ×.
        try press("\t", code: 48)
        try press("\u{F703}", code: 124)
        try press(" ")
        XCTAssertEqual(closed, 1)
        try esc()
        try press("k")
        try reads("scrollY", "80")
    }
}
