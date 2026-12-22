import Foundation

/// A notification the server has the app show (src/mux/native/wire.rs's
/// `Notice`). It is kept whole with the notification, so what is chosen on
/// one says which prompt it was shown for.
public struct Notice: Codable, Equatable {
    public struct Answer: Codable, Equatable {
        public let reply: String
        public let label: String

        public init(reply: String, label: String) {
            (self.reply, self.label) = (reply, label)
        }
    }

    /// What a waiting Claude can be told: one of `answers`, and always your
    /// own words.
    public struct Ask: Codable, Equatable {
        public let pane: Int
        /// The prompt on its screen, `nil` when the server can't read it.
        public let prompt: String?
        public let answers: [Answer]

        public init(pane: Int, prompt: String?, answers: [Answer]) {
            (self.pane, self.prompt, self.answers) = (pane, prompt, answers)
        }
    }

    public let title: String
    public let text: String
    /// The tab a click opens.
    public let tab: Int?
    public let ask: Ask?

    public init(title: String, text: String, tab: Int?, ask: Ask?) {
        (self.title, self.text, self.tab, self.ask) = (title, text, tab, ask)
    }

    /// What was done on it.
    public enum Choice: Equatable {
        case click
        /// The answer at this place in `ask`'s.
        case answer(Int)
        case reply(String)
    }

    /// What the server is told of a choice; `nil` when there is nothing to
    /// tell it.
    public func message(for choice: Choice) -> ToServer? {
        switch choice {
        case .click:
            return tab.map { .open(tab: $0) }
        case .answer(let place):
            guard let ask, let prompt = ask.prompt, ask.answers.indices.contains(place) else {
                return nil
            }
            return .answer(pane: ask.pane, prompt: prompt, reply: ask.answers[place].reply)
        case .reply(let text):
            return ask.map { .reply(pane: $0.pane, prompt: $0.prompt, text: text) }
        }
    }

    private static let waits = "wait-"

    /// Its notification's name: a tab has one of its waits at a time, the
    /// next question in the place of the last.
    public var identifier: String {
        guard ask != nil, let tab else { return UUID().uuidString }
        return Notice.waits + String(tab)
    }

    /// Of the notifications showing, those of waits that are over.
    public static func over(_ identifiers: [String], _ waiting: Waiting) -> [String] {
        let still = Set(waiting.tabs.map { waits + String($0.tab) })
        return identifiers.filter { $0.hasPrefix(waits) && !still.contains($0) }
    }
}

/// The tabs waiting on you, for the Dock's badge and the menu bar.
public struct Waiting: Decodable, Equatable {
    public struct Tab: Decodable, Equatable {
        public let tab: Int
        public let number: Int
        public let name: String
        public let about: String
        /// Looked at since it began to wait.
        public let seen: Bool

        /// Its row in the menu.
        public var title: String {
            let named = "\(number)  \(name)"
            return about.isEmpty ? named : "\(named) (\(about))"
        }
    }

    /// Whether the badge and the menu bar item show at all.
    public let on: Bool
    public let tabs: [Tab]

    public static let off = Waiting(on: false, tabs: [])

    /// The Dock's badge: the tabs you haven't looked at yet.
    public var badge: String? {
        let unseen = tabs.filter { !$0.seen }.count
        return on && unseen > 0 ? String(unseen) : nil
    }

    /// The count beside the menu bar's icon: every tab still waiting.
    public var count: String { tabs.isEmpty ? "" : String(tabs.count) }
}
