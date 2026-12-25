import Foundation

/// A key of the Keys view as the app draws it (board 268): each key it is
/// pressed as in the Mac's symbols.
public struct KeyRow: Equatable {
    /// A key, or a word between keys ("or", "–").
    public struct Cap: Equatable {
        public let words: String
        public let isKey: Bool

        public init(_ words: String, isKey: Bool = true) { (self.words, self.isKey) = (words, isKey) }
    }

    public let key: Core.BoundKey
    public let caps: [Cap]
    /// What it belongs to, as its row says it.
    public let part: String
    public let isMacs: Bool
    /// What the group it is listed in stands under, the workspace's for the
    /// app's own keys about tabs.
    fileprivate(set) var listed: Core.KeySection

    init(_ key: Core.BoundKey, caps: [Cap], isMacs: Bool = false) {
        (self.key, self.caps, self.isMacs, listed) = (key, caps, isMacs, key.section)
        part = key.section == .apps ? Self.titled(key.part) : CommandMenus.title(of: key.part)
    }

    public var written: String { caps.map(\.words).joined(separator: " ") }
    public var tags: String { key.tags.joined(separator: ", ") }
    public var from: String { isMacs ? "macOS" : key.yours ? "Yours" : "Default" }

    /// An app's name as a heading has it: "Mission Control".
    static func titled(_ name: String) -> String {
        name.split(separator: " ").map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ")
    }
}

// MARK: The Mac's symbols

extension KeyRow {
    private static let names = [
        "enter": "Enter", "↵": "Enter", "tab": "Tab", "esc": "Escape", "escape": "Escape", "space": "Space",
        "bspace": "BSpace", "backspace": "BSpace", "delete": "Delete", "left": "Left", "right": "Right",
        "up": "Up", "down": "Down", "home": "Home", "end": "End", "btab": "BTab", "ppage": "PPage",
        "npage": "NPage", "pageup": "PPage", "pagedown": "NPage",
    ]
    private static let joining: Set<String> = ["or", "to", "then"]

    /// The keys a terminal's view writes ("M-b d", "C-w h", "Ctrl-Shift-P",
    /// "M-1 to M-9", "Enter or click"), each as it is pressed on a Mac.
    static func caps(of keys: String, _ table: KeyTable?) -> [Cap] {
        var isProse = false
        let apart = [("hjkl", "h j k l"), ("↑↓", "↑ ↓"), ("←→", "← →")].reduce(keys) { $0.replacing($1.0, with: $1.1) }
        return apart.split(separator: " ").map { part in
            var token = String(part)
            if token.count > 1, token.hasPrefix("(") { token.removeFirst() }
            // Nor the parenthesis of `M-)`.
            if token.count > 1, token.hasSuffix(")"), !token.hasSuffix("-)") { token.removeLast() }
            // A list's comma, never the one of `M-,`.
            if token.count > 1, token.hasSuffix(","), !token.hasSuffix("-,") { token.removeLast() }
            if token == "to" { return Cap("–", isKey: false) }
            if joining.contains(token) { return Cap(token, isKey: false) }
            if isWord(token) || isProse && token.count == 1 && token.first!.isLowercase {
                isProse = true
                return Cap(token, isKey: false)
            }
            isProse = false
            return Cap(mark(token, table))
        }
    }

    /// Whether it is a word rather than a key or two keys of Vim's (`gw`).
    private static func isWord(_ token: String) -> Bool {
        if names[token] != nil { return false }
        let isLetters = token.allSatisfy { $0.isLowercase && $0.isASCII }
        return isLetters && token.count > 2 || ["on", "in", "at", "of"].contains(token)
    }

    private static func mark(_ token: String, _ table: KeyTable?) -> String {
        var (rest, ctrl, alt, shift) = (Substring(token), false, false, false)
        let held: [(String, () -> Void)] = [
            ("Ctrl-", { ctrl = true }), ("C-", { ctrl = true }), ("^", { ctrl = true }),
            ("Shift-", { shift = true }), ("S-", { shift = true }), ("⇧", { shift = true }),
            ("M-", { alt = true }),
        ]
        while let (start, hold) = held.first(where: { rest.hasPrefix($0.0) && rest.count > $0.0.count }) {
            hold()
            rest = rest.dropFirst(start.count)
        }
        let name = names[rest.lowercased()].flatMap { rest.count > 1 || rest == "↵" ? $0 : nil } ?? String(rest)
        if alt {
            let key = (ctrl ? "C-" : "") + "M-" + (shift ? "S-" : "") + name
            return KeyTable.marking(table, in: key)
        }
        let isCapital = name.count == 1 && name.first!.isUppercase && !ctrl
        let mark = KeyTable.mark(named: name) ?? (name.count == 1 ? name.uppercased() : name)
        return (ctrl ? "⌃" : "") + (shift || isCapital ? "⇧" : "") + mark
    }

    /// The one key it is with each key held apart ("⌥", "⇧", "A"), as the
    /// chosen one is drawn; its keys as they are when it is several.
    public var large: [Cap] {
        guard caps.count == 1, let one = caps.first, one.isKey else { return caps }
        let held = one.words.prefix { "⌃⌥⇧⌘".contains($0) }
        let rest = one.words.dropFirst(held.count)
        return held.map { Cap(String($0)) } + (rest.isEmpty ? [] : [Cap(String(rest))])
    }
}

// MARK: The app's own keys

extension KeyRow {
    /// A key every Mac app has, which no table of the workspace's binds.
    private struct Macs {
        let written: String
        let does: String
        let tags: [String]
        /// With Cmd, which `M-` may be: then it is the app's only while
        /// nothing is bound to it.
        var scalar: Unicode.Scalar?
    }

    private static let macs = [
        Macs(written: "⌘T", does: "New tab, running Claude, in a directory you pick", tags: ["tabs", "new"], scalar: "t"),
        Macs(written: "⌘W", does: "Close the tab in front, asking first, or mission control", tags: ["tabs", "close"], scalar: "w"),
        Macs(written: "⇧⌘W", does: "Close the window", tags: ["tabs", "close"], scalar: "W"),
        Macs(written: "⌘F", does: "Search the open tabs, notes, Linear, GitHub and Slack at once", tags: ["find"], scalar: "f"),
        Macs(written: "⌘,", does: "Settings", tags: ["settings"], scalar: ","),
        Macs(written: "⌘X", does: "Cut", tags: ["edit"], scalar: "x"),
        Macs(written: "⌘C", does: "Copy", tags: ["edit"], scalar: "c"),
        Macs(written: "⌘V", does: "Paste", tags: ["edit"], scalar: "v"),
        Macs(written: "⌘+", does: "Larger text", tags: ["text"], scalar: "+"),
        Macs(written: "⌘-", does: "Smaller text", tags: ["text"], scalar: "-"),
        Macs(written: "⌘0", does: "Text at its usual size", tags: ["text"], scalar: "0"),
        Macs(written: "⌘M", does: "Minimize the window", tags: ["window"], scalar: "m"),
        Macs(written: "⌘H", does: "Hide Switchboard", tags: ["window"], scalar: "h"),
        Macs(written: "⌥⌘H", does: "Hide the other apps", tags: ["window"]),
        Macs(written: "⌘Q", does: "Quit Switchboard, its tabs going on", tags: ["window"], scalar: "q"),
    ]

    /// Those the app takes, by how the workspace's are pressed, with what
    /// each does.
    static func ofTheApp(_ table: KeyTable?) -> [(does: String, row: KeyRow)] {
        macs.filter { its in its.scalar.map { table?.givesMenus($0) ?? true } ?? true }.map { its in
            let key = Core.BoundKey(
                keys: "", about: "", tags: its.tags, part: "Mac app", section: .apps, letters: [], yours: false,
                pressed: nil, only: "the Mac app")
            return (its.does, KeyRow(key, caps: [Cap(its.written)], isMacs: true))
        }
    }
}

extension MissionControl.Row {
    /// Why it can't be pressed from here, for a key only an app takes.
    public var notHere: String? {
        guard let key, let only = key.key.only else { return nil }
        return "\(key.written) is \(only)'s: press it there."
    }
}

// MARK: The view

extension MissionControl {
    public static let keys: Core.ViewId = "keys"

    /// The view's rows, a section a group: a command's tag, an app, or the
    /// commands with no key.
    static func keySections(of view: Core.View?, _ table: KeyTable?) -> [Section] {
        guard let view, view.groups.contains(where: { !$0.items.isEmpty }) else { return [] }
        var sections = view.groups.compactMap { group -> Section? in
            let rows = group.items.compactMap { item in
                item.key.map { key in
                    row(
                        item.id, item.title, KeyRow(key, caps: KeyRow.caps(of: key.keys, table)), part: item.part,
                        on: .item(view: keys, item: item.id), found: item.searchText)
                }
            }
            guard let first = rows.first?.key else { return nil }
            let title = first.key.section == .palette ? "Palette Only" : first.key.section == .apps
                ? KeyRow.titled(group.title) : CommandMenus.title(of: group.title)
            return Section(title: title, state: .idle, rows: rows)
        }
        let macs = KeyRow.ofTheApp(table).map { does, key in
            row("mac:\(key.written)", does, key, part: nil, on: .nothing, found: "")
        }
        let tabs = sections.firstIndex { $0.holds(.workspace) && $0.title == "Tabs" }
        let isOfTabs = { (row: Row) in tabs != nil && row.key?.key.tags.first == "tabs" }
        if let tabs {
            let its = sections[tabs]
            let added = macs.filter(isOfTabs).map { row in
                var row = row
                row.key?.listed = .workspace
                return row
            }
            sections[tabs] = Section(title: its.title, state: its.state, rows: its.rows + added)
        }
        let own = Section(title: "Mac App", state: .idle, rows: macs.filter { !isOfTabs($0) })
        sections.insert(own, at: sections.firstIndex { !$0.holds(.workspace) } ?? sections.count)
        return sections
    }

    private static func row(
        _ id: String, _ title: String, _ key: KeyRow, part: String?, on target: Core.Target, found: String
    ) -> Row {
        let words = [title, key.tags, key.key.tags.map { "#\($0)" }.joined(separator: " "), found, key.written, key.part]
        return Row(
            id: id, title: title, under: key.tags.isEmpty ? [] : [key.tags], right: key.written, rightState: nil,
            state: .idle, number: nil, target: target, beside: .whole(.offers(on: .item(view: keys, item: id))),
            part: part, words: words.joined(separator: " ").lowercased(), key: key)
    }
}

extension MissionControl.Section {
    fileprivate func holds(_ section: Core.KeySection) -> Bool { rows.first?.key?.listed == section }
}

/// The Keys view's board: its groups, the keyboard with the week's presses,
/// and the chosen key, of a listing of it.
public struct KeysBoard: Equatable {
    public struct Group: Equatable, Identifiable {
        /// Its first key, which choosing it chooses.
        public let id: String
        public let title: String
        public let count: Int
        public let isFront: Bool
    }

    public struct Heading: Equatable {
        public let title: String
        public let groups: [Group]
    }

    /// A key of the keyboard.
    public struct Letter: Equatable {
        public let letter: Character
        /// How often it was pressed beside the most pressed one, up to 1.
        public let share: Double
        /// Whether the group in front binds it.
        public let isOutlined: Bool
        /// What a click on it chooses.
        public let row: String?
    }

    public let headings: [Heading]
    public let front: MissionControl.Section?
    /// None while the presses aren't counted.
    public let keyboard: [[Letter]]?
    public let chosen: MissionControl.Row?
    /// "Your most used", for one pressed this week.
    public let rank: String?

    public init(_ control: MissionControl, _ listing: MissionControl.Listing) {
        let week: [String: Int]? =
            if case .keys(let week) = control.parts.views[MissionControl.keys]?.holds { week } else { nil }
        let sections = listing.sections
        chosen = listing.chosen
        let front = sections.first { $0.rows.contains { $0.id == listing.chosen?.id } }
        self.front = front
        let named: [(Core.KeySection, String)] = [
            (.workspace, "Workspace"), (.apps, "Each App's Own"), (.palette, "No Key"),
        ]
        headings = named.compactMap { section, title in
            let groups = sections.filter { $0.holds(section) }.map { its in
                Group(
                    id: its.rows[0].id, title: its.title, count: its.rows.count,
                    isFront: its.rows[0].id == front?.rows[0].id)
            }
            return groups.isEmpty ? nil : Heading(title: title, groups: groups)
        }
        let all = sections.flatMap(\.rows)
        rank = listing.chosen?.key?.key.pressed.flatMap { its in
            guard its > 0 else { return nil }
            let place = 1 + control.keyRows.flatMap(\.rows).filter { ($0.key?.key.pressed ?? 0) > its }.count
            if place == 1 { return "Your most used" }
            let words = NumberFormatter()
            (words.numberStyle, words.locale) = (.ordinal, Locale(identifier: "en_US"))
            return "Your \(words.string(from: place as NSNumber) ?? "\(place)") most used"
        }
        keyboard = week.map { week in
            func rows(_ rows: [MissionControl.Row]) -> [String: String] {
                let bound = rows.flatMap { row in (row.key?.key.letters ?? []).map { ($0, row.id) } }
                return Dictionary(bound) { first, _ in first }
            }
            let (its, any) = (rows(front?.rows ?? []), rows(all))
            let most = Double(max(1, week.values.max() ?? 1))
            return ["1234567890", "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"].map { line in
                line.map { letter in
                    let name = String(letter)
                    return Letter(
                        letter: letter, share: Double(week[name] ?? 0) / most, isOutlined: its[name] != nil,
                        row: its[name] ?? any[name])
                }
            }
        }
    }
}
