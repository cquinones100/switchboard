import XCTest

@testable import SwitchboardKit

/// Settings' categories, the options of the one in front and its keys, from a
/// `settings` view as the server sends it.
final class MissionSettingsTests: XCTestCase {
    private func option(
        _ id: String, _ title: String, _ control: String, _ value: String, changed: Bool = false,
        file: String? = nil, state: String = "idle"
    ) -> String {
        """
        {"id":"\(id)","title":"\(title)","detail":"About \(title)","state":"\(state)","search_text":"\(id)","offers":[],
         "option":{"control":\(control),"value":"\(value)","changed":\(changed),
          "file":\(file.map { "\"\($0)\"" } ?? "null")}}
        """
    }

    private func control(isEmpty: Bool = false) throws -> MissionControl {
        let menu = #"{"type":"menu"}"#
        let group = { (title: String, heading: String?, items: [String]) in
            """
            {"title":"\(title)","heading":\(heading.map { "\"\($0)\"" } ?? "null"),
             "is_folded":false,"items":[\(items.joined(separator: ","))]}
            """
        }
        let groups = [
            group("This computer", nil, [option("computer:github", "GitHub", #"{"type":"switch","on":true}"#, "on")]),
            group(
                "Tabs and header", nil,
                [
                    option("setting:names", "Names", #"{"type":"switch","on":false}"#, "off", changed: true),
                    option("setting:colors", "Tab colors", menu, "vivid", changed: true),
                    option("setting:home", "Folder", #"{"type":"field"}"#, "Home"),
                ]),
            group(
                "Repositories", nil,
                [
                    option("repo:acme/web:lands", "acme/web", menu, "not set", file: "repos.json", state: "needs_you"),
                    option("repo:acme/web:tickets", "  Tickets", menu, "github", file: "repos.json"),
                ]),
            group("Slack", "Mission control", [option("setting:slack", "Slack view", menu, "15 seconds")]),
            group("browser.json", "Your files", [option("own:browser.json:", "Browser", #"{"type":"file"}"#, "edit", file: "browser.json")]),
        ]
        let views = """
            {"type":"views","views":[{"id":"settings","heading":"System","title":"Settings","line":"a line","needs_you":0,
             "state":"idle","groups":[\(isEmpty ? "" : groups.joined(separator: ","))],"offers":[],
             "standing":{"type":"\(isEmpty ? "loading" : "loaded")"}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["settings"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        var control = MissionControl()
        control.hold(parts)
        control.show("settings")
        return control
    }

    private func form(_ control: MissionControl) -> SettingsForm {
        control.settingsForm(of: control.listing(of: "settings"))
    }

    private func front(_ control: MissionControl) -> String? {
        form(control).headings.flatMap(\.categories).first(where: \.isFront)?.title
    }

    private func chosen(_ control: MissionControl) -> String? { control.chosen(in: "settings")?.id }

    @discardableResult
    private func press(_ keys: Key..., in control: inout MissionControl) -> MissionControl.Effect? {
        keys.reduce(nil) { control.press($1) }
    }

    private let tab = Key(.named("Tab"))
    private let enter = Key(.named("Enter"))
    private let window = Key(.char("w"), Mods(ctrl: true))
    private func key(_ char: Unicode.Scalar) -> Key { Key(.char(char)) }

    func testTheCategoriesAreListedUnderTheirHeadingsWithWhatChanged() throws {
        let form = form(try control())
        XCTAssertEqual(form.headings.map(\.title), [nil, "Mission Control", "Your Files"])
        let categories = form.headings.flatMap(\.categories)
        XCTAssertEqual(
            categories.map(\.title), ["This Computer", "Tabs and Header", "Repositories", "Slack", "browser.json"])
        XCTAssertEqual(categories.map(\.count), [1, 3, 2, 1, 1])
        XCTAssertEqual(categories.map(\.changed), [0, 2, 0, 0, 0])
        XCTAssertEqual(categories.map(\.needsYou), [0, 0, 1, 0, 0])
        XCTAssertEqual(categories.map(\.isFront), [true, false, false, false, false])
    }

    func testTheOptionsOfTheCategoryInFrontAreAFormOfTheirControls() throws {
        var control = try control()
        press(key("l"), in: &control)
        var form = form(control)
        XCTAssertEqual(form.title, "Tabs and Header")
        XCTAssertEqual(form.line, "3 options · 2 changed from their defaults")
        XCTAssertEqual(form.panels.map(\.title), [nil])
        let options = form.panels[0].options
        XCTAssertEqual(options.map(\.control), [.onOff(false), .menu, .field])
        XCTAssertEqual(options.map(\.value), ["off", "vivid", "Home"])
        XCTAssertEqual(options.map(\.isChanged), [true, true, false])
        XCTAssertEqual(options[0].detail, "About Names")

        press(key("l"), in: &control)
        form = self.form(control)
        XCTAssertEqual(form.line, "2 options · kept in repos.json")
        XCTAssertEqual(form.panels[0].options.map(\.title), ["acme/web", "Tickets"])
        XCTAssertEqual(form.panels[0].options.map(\.isNested), [false, true])
    }

    func testHAndLGoByCategoryAndJAndKByOption() throws {
        var control = try control()
        press(key("l"), key("j"), in: &control)
        XCTAssertEqual(chosen(control), "setting:colors")
        press(key("l"), in: &control)
        XCTAssertEqual(chosen(control), "repo:acme/web:lands", "a category's first option")
        press(key("k"), in: &control)
        XCTAssertEqual(front(control), "Tabs and Header", "on into the category before")
        press(key("h"), key("h"), in: &control)
        XCTAssertEqual(chosen(control), "computer:github")
        XCTAssertEqual(press(enter, in: &control), .itemMenu)
        XCTAssertEqual(press(key("m"), in: &control), .viewMenu)
    }

    func testTheCategoriesTakeTheKeysAndGiveThemBack() throws {
        var control = try control()
        press(window, key("h"), in: &control)
        XCTAssertEqual(control.focus, .categories)
        press(key("j"), in: &control)
        XCTAssertEqual(front(control), "Tabs and Header")
        XCTAssertNil(press(enter, in: &control))
        XCTAssertEqual(control.focus, .list)
        press(key("j"), tab, in: &control)
        XCTAssertEqual(control.focus, .menu, "the options in front are one stop")
        press(Key(.named("BackTab")), in: &control)
        XCTAssertEqual(control.focus, .list)
        XCTAssertEqual(chosen(control), "setting:colors")
        press(Key(.named("BackTab")), in: &control)
        XCTAssertEqual(control.focus, .categories)
        press(window, key("h"), in: &control)
        XCTAssertEqual(control.focus, .views)

        control.press(category: "setting:slack")
        XCTAssertEqual(control.focus, .categories)
        XCTAssertEqual(front(control), "Slack")
    }

    func testAFilterSearchesEveryCategory() throws {
        var control = try control()
        control.show("settings", filteredBy: "slack")
        var form = form(control)
        XCTAssertEqual(form.title, "Matching “slack”")
        XCTAssertEqual(form.line, "1 option in 1 category")
        XCTAssertEqual(form.panels.map(\.title), ["Mission Control · Slack"])
        XCTAssertEqual(form.headings.flatMap(\.categories).map(\.isFound), [false, false, false, true, false])
        control.show("settings", filteredBy: "setting:")
        form = self.form(control)
        XCTAssertEqual(form.line, "4 options in 2 categories")
        press(tab, in: &control)
        XCTAssertEqual(chosen(control), "setting:slack", "each category found is a stop")
        control.show("settings", filteredBy: "nothing has this")
        XCTAssertTrue(self.form(control).panels.isEmpty)
    }

    func testAmongSeveralViewsOrBeforeItLoadsThereAreNoCategories() throws {
        var control = try control()
        XCTAssertTrue(control.showsCategories)
        control.showSeveral(.init(views: ["settings", "tabs"], layout: .side))
        XCTAssertFalse(control.showsCategories)
        XCTAssertEqual(control.sections(of: "settings")[1].rows.map(\.right), ["off", "vivid", "Home"])
        XCTAssertFalse(try self.control(isEmpty: true).showsCategories)
    }
}
