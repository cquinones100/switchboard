import SwiftUI
import SwitchboardKit
import XCTest

@testable import Switchboard

/// The keys of the app's own panels, each moved round and answered by the
/// keyboard alone.
final class PanelTests: XCTestCase {
    private func question(_ takes: String, yes: String, ends: Bool) throws -> Core.Question {
        let json = """
            {"id":1,"words":"Close the tab?","list":["cargo build"],"about":{"type":"nothing"},
             "takes":\(takes),"yes":\(yes),"ends":\(ends)}
            """
        return try JSONDecoder().decode(Core.Question.self, from: Data(json.utf8))
    }

    private func choice(_ value: String) -> String {
        #"{"value":"\#(value)","words":"\#(value)","detail":"","group":null}"#
    }

    func testTheYesIsAtTheRightWithReturnWhereverTheServerHasIt() throws {
        let model = AskModel(
            try question(
                #"{"type":"choices","choices":[\#(choice("yes")),\#(choice("no"))]}"#, yes: #""yes""#,
                ends: true))
        XCTAssertEqual(model.choices.map(\.value), ["no", "yes"])
        XCTAssertEqual(model.answer, .choice("yes"))
        model.move(by: 1)
        XCTAssertEqual(model.answer, .choice("no"))
    }

    func testAQuestionTakingWordsGoesRoundItsFieldAndButtons() throws {
        let model = AskModel(try question(#"{"type":"words"}"#, yes: "null", ends: false))
        XCTAssertNil(model.answer, "nothing typed")
        model.typed = " 1234 "
        XCTAssertEqual(model.answer, .words("1234"))
        model.move(by: 1)
        XCTAssertEqual(model.answer, .closed)
        model.move(by: 1)
        XCTAssertEqual(model.answer, .words("1234"))
        model.move(by: 1)
        XCTAssertEqual(model.focus, 0)
    }

    func testAPanelIsAsLargeAsWhatItShows() throws {
        let json = """
            {"name":"x","words":"X","detail":"","tags":[],"on":"nothing",
             "needs":[{"name":"one","words":"One","takes":"choice","optional":false}]}
            """
        let action = try JSONDecoder().decode(Core.Action.self, from: Data(json.utf8))
        let one = try JSONDecoder().decode(Core.Choice.self, from: Data(choice("a").utf8))
        let model = FormModel(ActionForm(action, on: .nothing, choices: ["one": [one]]))
        let panel = KeyPanel(
            .sheet, FormView(model: model, addPictures: { _ in }, cancel: {}, run: {}))
        let height = { () -> CGFloat in
            RunLoop.main.run(until: .now.addingTimeInterval(0.2))
            panel.layoutIfNeeded()
            return panel.contentLayoutRect.height
        }
        let whole = height()
        model.form.focus = .run
        XCTAssertLessThan(height(), whole, "its choices put away")
        model.form.focus = .field(0)
        XCTAssertEqual(height(), whole)
    }

    private func key(_ code: UInt16, _ typed: String, _ held: NSEvent.ModifierFlags = []) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: held, timestamp: 0, windowNumber: 0,
                context: nil, characters: typed, charactersIgnoringModifiers: typed, isARepeat: false,
                keyCode: code))
    }

    func testThePanelsKeysAreReadWithWhatIsHeld() throws {
        XCTAssertEqual(try key(36, "\r").panelKey, .enter)
        XCTAssertEqual(try key(36, "\r", .command).panelKey, .commandEnter)
        XCTAssertNil(try key(36, "\r", .option).panelKey)
        XCTAssertEqual(try key(48, "\t", .shift).panelKey, .backTab)
        XCTAssertEqual(try key(45, "n", .control).panelKey, .down)
        // An arrow is held with the function key and the number pad's.
        XCTAssertEqual(try key(125, "", [.function, .numericPad]).panelKey, .down)
        XCTAssertNil(try key(2, "d").panelKey)
    }
}
