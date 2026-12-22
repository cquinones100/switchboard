import XCTest

@testable import SwitchboardKit

final class SpotlightTests: XCTestCase {
    private var home: URL!

    override func setUpWithError() throws { home = try temporaryHome() }
    override func tearDownWithError() throws { try FileManager.default.removeItem(at: home) }

    /// Spotlight's index stood in for.
    private final class Index: SearchIndex {
        private let lock = NSLock()
        private var held: [String: (Spotlight.Item, Spotlight.Kind)] = [:]

        var titles: [Spotlight.Chosen: String] {
            lock.withLock {
                Dictionary(uniqueKeysWithValues: held.values.map { ($0.0.chosen, $0.0.title) })
            }
        }

        func add(_ items: [Spotlight.Item], _ kind: Spotlight.Kind) -> Bool {
            lock.withLock { for item in items { held[item.chosen.identifier] = (item, kind) } }
            return true
        }
        func remove(_ identifiers: [String]) -> Bool {
            lock.withLock { for identifier in identifiers { held[identifier] = nil } }
            return true
        }
        func remove(_ kind: Spotlight.Kind) -> Bool {
            lock.withLock { held = held.filter { $0.value.1 != kind } }
            return true
        }
        func removeAll() -> Bool {
            lock.withLock { held = [:] }
            return true
        }
    }

    /// A server whose commands answer with the files `list` and `notes` in
    /// the home, or `changed` for notes asked for by their paths.
    private func server() throws -> Server {
        let script = """
            [ "$1" = list ] && exec cat "$HOME/list"
            [ $# -gt 1 ] && exec cat "$HOME/changed"
            exec cat "$HOME/notes"
            """
        let binary = try program(script, at: home.appending(path: "bin/switchboard"))
        let environment = ["HOME": home.path, "PATH": "/usr/bin:/bin"]
        return Server(binary: binary, environment: environment, home: home)
    }

    private func write(_ text: String, _ name: String) throws {
        try text.write(to: home.appending(path: name), atomically: true, encoding: .utf8)
    }

    private func wait(_ what: String, until isDone: () -> Bool) {
        let deadline = Date.now.addingTimeInterval(30)
        while !isDone() && Date.now < deadline { usleep(50_000) }
        XCTAssertTrue(isDone(), what)
    }

    private func tab(_ id: String, _ label: String, server: Int = 7, path: String? = nil)
        -> Spotlight.Chosen
    {
        .tab(Spotlight.OpenTab(server: server, id: id, label: label, path: path))
    }

    func testItHoldsTheNotesAndTabsWhileOnAndNothingOnceOff() throws {
        let server = try server()
        let folder = home.appending(path: "Mine")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // As the server says it, links followed.
        let dir = try XCTUnwrap(realpath(folder.path, nil).map { String(cString: $0) })
        try write(
            #"{"pid":7,"sessions":[{"tabs":[{"id":"@1","label":"planning","more":1}]}]}"#, "list")
        try write(
            #"{"dir":"\#(dir)","notes":["#
                + #"{"path":"\#(dir)/A.md","title":"A","text":"a"},"#
                + #"{"path":"\#(dir)/B.md","title":"B","text":"b"}],"unread":[]}"#, "notes")
        try write(
            #"{"dir":"\#(dir)","notes":["#
                + #"{"path":"\#(dir)/A.md","title":"A again","text":"a"}],"unread":[]}"#, "changed")
        let index = Index()
        let spotlight = Spotlight(index: index, patience: 1)
        spotlight.set(on: true, server: server)
        spotlight.settle()
        let (a, b) = (Spotlight.Chosen.note(path: "\(dir)/A.md"), Spotlight.Chosen.note(path: "\(dir)/B.md"))
        XCTAssertEqual(index.titles, [tab("@1", "planning"): "planning", a: "A", b: "B"])

        try write(#"{"pid":7,"sessions":[{"tabs":[{"id":"@2","label":"building"}]}]}"#, "list")
        spotlight.tabsChanged()
        wait("the tab renamed") { index.titles[tab("@2", "building")] == "building" }
        XCTAssertNil(index.titles[tab("@1", "planning")])

        try "a".write(to: folder.appending(path: "A.md"), atomically: false, encoding: .utf8)
        wait("the note that changed") { index.titles[a] == "A again" }
        try "b".write(to: folder.appending(path: "B.md"), atomically: false, encoding: .utf8)
        wait("the note that is none any more") { index.titles[b] == nil }

        spotlight.set(on: false, server: server)
        spotlight.tabsChanged()
        spotlight.settle()
        XCTAssertEqual(index.titles, [:])
    }

    func testNotesThatCouldNotBeReadAreReadAgain() throws {
        let server = try server()
        let index = Index()
        let spotlight = Spotlight(index: index, patience: 0.2)
        spotlight.set(on: true, server: server)
        spotlight.settle()
        XCTAssertEqual(index.titles, [:])
        try write(
            #"{"dir":"\#(home.path)","notes":[{"path":"/n/A.md","title":"A","text":"a"}],"unread":[]}"#, "notes")
        wait("the notes") { index.titles == [.note(path: "/n/A.md"): "A"] }
        // One that can't be read keeps what it had.
        try write(#"{"dir":"\#(home.path)","notes":[],"unread":["/n/A.md"]}"#, "notes")
        spotlight.set(on: true, server: server)
        spotlight.settle()
        XCTAssertEqual(index.titles, [.note(path: "/n/A.md"): "A"])
        spotlight.set(on: false, server: server)
        spotlight.settle()
    }

    func testATabChosenIsFoundOnceRenamedAndOnceTheServerStartedAgain() throws {
        let binary = try program(
            """
            [ "$1" = list ] && exec cat "$HOME/list"
            echo "$@" >> "$HOME/asked"
            """, at: home.appending(path: "bin/switchboard"))
        let environment = ["HOME": home.path, "PATH": "/usr/bin:/bin"]
        let server = Server(binary: binary, environment: environment, home: home)
        let tabs = #"{"id":"@1","label":"planning"},{"id":"@3","label":"building","path":"/b"}"#
        try write(#"{"pid":7,"sessions":[{"tabs":[\#(tabs)]}]}"#, "list")
        XCTAssertTrue(server.open(tab("@3", "its name before")))
        XCTAssertTrue(server.open(tab("@3", "its title, not looked up yet", server: 6, path: "/b")))
        XCTAssertTrue(server.open(tab("@3", "planning", server: 6)))
        XCTAssertFalse(server.open(tab("@4", "building")), "closed, another having its name")
        let asked = try String(contentsOf: home.appending(path: "asked"), encoding: .utf8)
        XCTAssertEqual(asked, ["@3", "@3", "@1"].map { "switch-client -a -t \($0)\n" }.joined())
    }

    func testWhatIsChosenIsNamedByItsItem() {
        for chosen in [Spotlight.Chosen.note(path: "/n/a:b.md"), tab("@12", "a: b", path: "/a \"b\"")] {
            XCTAssertEqual(Spotlight.Chosen(identifier: chosen.identifier), chosen)
        }
        XCTAssertNil(Spotlight.Chosen(identifier: "other"))
    }

    func testAChangeIsHiddenByADotUnderTheFolderAlone() {
        let isHidden = { FolderWatch.Change(path: $0, isOfFolder: false).isHidden(in: "/.n/Notes") }
        XCTAssertTrue(isHidden("/.n/Notes/.trash/a.md"))
        XCTAssertTrue(isHidden("/.n/Notes/.notes.json"))
        XCTAssertFalse(isHidden("/.n/Notes/Work/a.md"))
    }
}
