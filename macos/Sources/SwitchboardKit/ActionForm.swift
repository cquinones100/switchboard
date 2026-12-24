import Foundation

/// What an action needs beside the thing it acts on, asked for as one form
/// (board 247): a field for each need, with the choices the offer gave it,
/// then Cancel and the button that runs it. Tab goes round them all.
public struct ActionForm: Equatable {
    public struct Field: Equatable, Identifiable {
        public let need: Core.Need
        public let choices: [Core.Choice]
        /// What is typed: the words themselves, or what the choices are
        /// searched by.
        public var typed = "" {
            didSet {
                guard typed != oldValue else { return }
                if need.takes != .choices { picked = [] }
                chosen = 0
            }
        }
        /// The values chosen, or the pictures' ids.
        public private(set) var picked: [String] = []
        /// Which of `shown` is lit.
        public private(set) var chosen = 0
        /// The pictures' names, as given.
        public private(set) var pictures: [String] = []

        public var id: String { need.name }
        public var isList: Bool { [.choice, .choices, .choiceOrWords].contains(need.takes) }

        /// The choices that have every word typed, and, where words do as
        /// well, the words typed as they are.
        public var shown: [Core.Choice] {
            if let own = picked.first, need.takes != .choices {
                let isListed = choices.contains { $0.value == own }
                return choices + (isListed ? [] : [Self.asTyped(own)])
            }
            let terms = typed.lowercased().split(whereSeparator: \.isWhitespace)
            let found = choices.filter { choice in
                let text = "\(choice.words) \(choice.detail) \(choice.group ?? "")".lowercased()
                return terms.allSatisfy { text.contains($0) }
            }
            let words = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            let isOne = choices.contains { $0.words == words }
            guard need.takes == .choiceOrWords, !words.isEmpty, !isOne else { return found }
            return found + [Self.asTyped(words)]
        }

        private static func asTyped(_ words: String) -> Core.Choice {
            Core.Choice(value: words, words: "“\(words)”", detail: "As typed", group: nil)
        }

        /// What the action is given for it.
        var given: [String] {
            let words = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            switch need.takes {
            case .words: return words.isEmpty ? [] : [words]
            case .pictures, .choices: return picked
            case .choice, .choiceOrWords:
                if !picked.isEmpty { return picked }
                // One left untouched is given only when it has to be.
                if words.isEmpty, need.optional { return [] }
                return shown.indices.contains(chosen) ? [shown[chosen].value] : []
            }
        }

        mutating func move(by step: Int) {
            let count = shown.count
            if count == 0 { return }
            chosen = (chosen + step + count) % count
            // One taken already gives way to the one lit now.
            if !picked.isEmpty, need.takes != .choices { pick(chosen) }
        }

        mutating func pick(_ at: Int) {
            guard shown.indices.contains(at) else { return }
            let choice = shown[at]
            if need.takes == .choices {
                chosen = at
                if let there = picked.firstIndex(of: choice.value) {
                    picked.remove(at: there)
                } else {
                    picked.append(choice.value)
                }
                return
            }
            typed = choices.contains(choice) ? choice.words : choice.value
            picked = [choice.value]
            chosen = shown.firstIndex { $0.value == choice.value } ?? 0
        }

        public mutating func add(picture id: String, named name: String) {
            picked.append(id)
            pictures.append(name)
        }
    }

    /// What has the keys.
    public enum Focus: Hashable {
        case field(Int)
        case cancel, run
    }

    public let action: String
    public let on: Core.Target
    public let title: String
    public var fields: [Field]
    public var focus: Focus

    public init(_ action: Core.Action, on: Core.Target, choices: [String: [Core.Choice]]) {
        (self.action, self.on, title) = (action.name, on, action.words)
        fields = action.needs.map { Field(need: $0, choices: choices[$0.name] ?? []) }
        focus = .field(0)
    }

    /// A reminder's words, from the one the tab has.
    public mutating func start(remindedOf words: String?) {
        guard action == "remind", let words else { return }
        for at in fields.indices where fields[at].need.takes == .words { fields[at].typed = words }
    }

    /// The first need left out that the action doesn't run without.
    public var missing: Field? { fields.first { !$0.need.optional && $0.given.isEmpty } }

    public var given: [String: [String]] {
        let filled = fields.map { ($0.need.name, $0.given) }.filter { !$0.1.isEmpty }
        return Dictionary(filled) { first, _ in first }
    }

    private var stops: [Focus] { fields.indices.map(Focus.field) + [.cancel, .run] }

    public mutating func tab(back: Bool = false) {
        let at = stops.firstIndex(of: focus) ?? 0
        focus = stops[(at + (back ? stops.count - 1 : 1)) % stops.count]
    }

    /// Lights another of the choices of the field with the keys.
    public mutating func move(by step: Int) {
        if case .field(let at) = focus, fields[at].isList { fields[at].move(by: step) }
    }

    /// Takes a choice, and goes on to what is next, but where several may be
    /// taken.
    public mutating func pick(_ choice: Int, in field: Int) {
        fields[field].pick(choice)
        if fields[field].need.takes != .choices { focus = stops[field + 1] == .cancel ? .run : stops[field + 1] }
    }
}
