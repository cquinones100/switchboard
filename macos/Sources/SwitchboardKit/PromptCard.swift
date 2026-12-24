import Foundation

/// What a Claude asks in its pane, as the card over it (board 242): the row
/// lit, the words typed, and what a key does. Everything it does names the
/// prompt it shows, which the server refuses once another has its place.
public struct PromptCard: Equatable {
    public enum Row: Equatable {
        case option(Core.PromptOption)
        /// Sends what is ticked.
        case submit
    }

    public enum Does: Equatable {
        /// Not the card's.
        case notIts
        case nothing
        /// Runs an action on the prompt, by its name.
        case run(String, [String: [String]])
    }

    public private(set) var prompt: Core.Prompt
    public private(set) var lit: Int
    public private(set) var typed = ""
    /// Its words are on their way, and stay in it until they are taken.
    private var isSending = false
    /// Submit was chosen with words unsent, which go first.
    private var isSubmitting = false
    /// The prompt as the words were sent.
    private var before: Core.Prompt?

    public init(_ prompt: Core.Prompt) {
        self.prompt = prompt
        lit = 0
        lit = switch prompt.on {
        case .option(let number): prompt.options.firstIndex { $0.number == number } ?? 0
        case .submit: rows.count - 1
        case nil: 0
        }
    }

    public var rows: [Row] {
        prompt.options.map(Row.option) + (prompt.several ? [.submit] : [])
    }

    /// Whether it is the same question, which an answer ticked in it leaves up.
    private func isStill(_ now: Core.Prompt) -> Bool {
        prompt.pane == now.pane && prompt.question == now.question
            && prompt.showing == now.showing
            && prompt.options.map(\.number) == now.options.map(\.number)
    }

    public mutating func take(_ now: Core.Prompt) {
        if isStill(now) {
            prompt = now
            lit = min(lit, max(0, rows.count - 1))
        } else {
            self = PromptCard(now)
        }
    }

    /// Whether what is typed goes in its field.
    public var isTyping: Bool { rows.indices.contains(lit) && takesWords(rows[lit]) }

    public func takesWords(_ row: Row) -> Bool {
        if case .option(let option) = row { option.number == prompt.words } else { false }
    }

    private static let answer = "answer"
    private static let submit = Does.run(answer, ["choice": ["submit"]])
    private static let cancel = Does.run(answer, ["choice": ["cancel"]])

    /// Its option that Esc is beside: the last, when it says no.
    public func isEscs(_ row: Row) -> Bool {
        guard !prompt.several, rows.last == row, case .option(let option) = row else { return false }
        return option.words.lowercased().hasPrefix("no")
    }

    public mutating func choose(_ at: Int) -> Does {
        guard rows.indices.contains(at) else { return .nothing }
        lit = at
        isSubmitting = false
        switch rows[at] {
        case .submit:
            guard isSending || !words.isEmpty else { return Self.submit }
            isSubmitting = true
            return send()
        case .option(let option):
            guard takesWords(rows[at]) else {
                return .run(Self.answer, ["choice": [String(option.number)]])
            }
            return send()
        }
    }

    private var words: String { typed.trimmingCharacters(in: .whitespacesAndNewlines) }

    private mutating func send() -> Does {
        if words.isEmpty || isSending { return .nothing }
        (isSending, before) = (true, prompt)
        return .run(Self.answer, ["words": [words]])
    }

    /// What was left to do until the words were taken: the prompt submitted,
    /// once it shows them ticked in their option, whose own words they hide.
    public mutating func next() -> Does {
        guard isSubmitting, !isSending, let before, prompt.options != before.options,
            prompt.options.contains(where: { $0.number == before.words && $0.ticked == true })
        else { return .nothing }
        isSubmitting = false
        return Self.submit
    }

    /// What came of the answer run.
    public mutating func came(_ wasTaken: Bool) {
        if isSending, wasTaken { typed = "" }
        if !wasTaken { isSubmitting = false }
        isSending = false
    }

    public func step(_ name: String) -> Does { .run("step", ["step": [name]]) }

    public mutating func type(_ text: String) { typed += text }

    public mutating func press(_ key: Key) -> Does {
        if key.mods.alt { return .notIts }
        isSubmitting = false
        switch (key.code, key.mods.ctrl) {
        case (.named("Esc"), false): return Self.cancel
        case (.named("Enter"), false): return choose(lit)
        case (.named("Up"), false), (.char("p"), true): return move(by: -1)
        case (.named("Down"), false), (.char("n"), true): return move(by: 1)
        case (.named("Left"), false) where !prompt.steps.isEmpty, (.named("BackTab"), false) where !prompt.steps.isEmpty:
            return step("back")
        case (.named("Tab"), false) where !prompt.steps.isEmpty && key.mods.shift: return step("back")
        case (.named("Right"), false) where !prompt.steps.isEmpty, (.named("Tab"), false) where !prompt.steps.isEmpty:
            return step("forward")
        case (.named("Tab"), false): return move(by: key.mods.shift ? -1 : 1)
        case (.named("BackTab"), false): return move(by: -1)
        case (.named("Backspace"), false) where isTyping:
            if !typed.isEmpty { typed.removeLast() }
            return .nothing
        case (.char("u"), true) where isTyping:
            typed = ""
            return .nothing
        case (.char(let scalar), false): return press(scalar)
        default: return .notIts
        }
    }

    private mutating func press(_ scalar: Unicode.Scalar) -> Does {
        let named = rows.firstIndex {
            if case .option(let option) = $0 { String(option.number) == String(scalar) } else { false }
        }
        // A number typed in words is one of them.
        if let named, !isTyping || typed.isEmpty && named != lit {
            if !takesWords(rows[named]) { return choose(named) }
            lit = named
            return .nothing
        }
        if isTyping {
            typed.unicodeScalars.append(scalar)
            return .nothing
        }
        if scalar == " ", prompt.several { return choose(lit) }
        return .notIts
    }

    private mutating func move(by step: Int) -> Does {
        if !rows.isEmpty { lit = (lit + step + rows.count) % rows.count }
        return .nothing
    }
}
