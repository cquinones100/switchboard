import AppKit

/// How the workspace's keys are pressed, `M-` written as `alt`
/// (src/mux/native/mac_keys.rs, where the rule that moves one off a key the
/// Mac keeps is).
public struct KeyTable: Decodable, Equatable {
    /// The key that is `M-`, as Settings' `mac_meta_key` has it.
    public enum Meta: String, Decodable {
        case option, cmd

        public var flag: NSEvent.ModifierFlags { self == .option ? .option : .command }
    }

    public let meta: Meta
    /// The `M-` keys left to macOS and the app's own menus.
    public let kept: Set<Key>
    /// Each bound key by how it is pressed.
    public let bound: [Key: Key]
    /// The keys that move a pane's edge, and by how many of a terminal's
    /// columns, left below none.
    public let edges: [Key: Int]
    /// What opens the palette, which no command is.
    public let palette: Shortcut
    /// The bound keys that aren't `M-`'s, and those of them whose next key
    /// is the workspace's too, whatever it is.
    public let plain: Set<Key>
    public let starts: Set<Key>
    /// The keys bound with no prefix, and so not for the program in the pane.
    let alone: Set<Key>
    /// What goes to each tab, the first's first.
    public let tabs: [Shortcut]

    /// The keys something is run by, as they are pressed.
    public struct Shortcut: Decodable, Equatable {
        /// The one key; none for keys pressed one after another, or with none
        /// bound.
        public let key: Key?
        /// In the Mac's marks, empty with none.
        public let written: String
    }

    private enum Name: String, CodingKey { case meta, kept, bound, edges, palette, plain, starts, alone, tabs }

    private struct Edge: Decodable {
        let key: Key
        let columns: Int
    }

    public init(from decoder: Decoder) throws {
        let table = try decoder.container(keyedBy: Name.self)
        meta = try table.decode(Meta.self, forKey: .meta)
        palette = try table.decode(Shortcut.self, forKey: .palette)
        alone = Set(try table.decode([Key].self, forKey: .alone).map(\.normalized))
        tabs = try table.decode([Shortcut].self, forKey: .tabs)
        kept = Set(try table.decode([Key].self, forKey: .kept))
        let edges = try table.decode([Edge].self, forKey: .edges)
        self.edges = Dictionary(edges.map { ($0.key, $0.columns) }) { first, _ in first }
        plain = Set(try table.decode([Key].self, forKey: .plain))
        starts = Set(try table.decode([Key].self, forKey: .starts).map(\.normalized))
        let pairs = try table.decode([[Key]].self, forKey: .bound).filter { $0.count == 2 }
        bound = Dictionary(pairs.map { ($0[0], $0[1]) }) { first, _ in first }
    }

    /// Whether a key to be sent takes the next with it.
    public func leads(_ key: Key) -> Bool { starts.contains(key.normalized) }

    /// The tab a key to be sent goes to, by its number.
    public func tab(_ key: Key) -> Int? {
        let sent = tabs.map { its in its.key.map { bound[$0.normalized] ?? $0.normalized } }
        return sent.firstIndex(of: key.normalized).map { $0 + 1 }
    }

    /// Whether a key to be sent is bound, and so not for the program in the
    /// pane.
    public func isBound(_ key: Key) -> Bool { alone.contains(key.normalized) }

    /// Whether a key as pressed is bound.
    public func isBoundAsPressed(_ key: Key) -> Bool { bound[key.normalized] != nil }

    /// Whether a key pressed is the palette's.
    public func opensPalette(_ press: KeyMap.Press) -> Bool {
        guard case .key(let pressed) = press, let its = palette.key?.normalized else { return false }
        return pressed.normalized == bound[its] ?? its
    }

    /// Whether a Cmd key, Cmd written as `alt`, is macOS's or a menu's.
    func leavesToMac(_ key: Key) -> Bool {
        if meta == .option { return true }
        if bound[key] != nil { return false }
        if kept.contains(key) { return true }
        guard case .char(let scalar) = key.code, !key.mods.ctrl else { return false }
        return KeyMap.menus.contains(scalar)
    }

    /// Whether Cmd with a character, a capital with Shift, is a menu's to take.
    public func givesMenus(_ scalar: Unicode.Scalar) -> Bool {
        leavesToMac(Key(.char(scalar), Mods(alt: true)))
    }

    /// Whether a key pressed over a view of the app's own is the workspace's:
    /// any `M-` key, and a bound one.
    public func isWorkspaces(_ key: Key) -> Bool {
        key.mods.alt || plain.contains(key.normalized)
    }

    /// Whether a key typed in a web page is the workspace's: any `M-` key
    /// with Cmd, but with Option, which types and edits there, a bound one;
    /// and a bound one with neither, or that takes the next with it.
    public func takesFromPage(_ key: Key) -> Bool {
        if key.mods.alt { return meta == .cmd || isBoundAsPressed(key) }
        return plain.contains(key.normalized) || leads(key)
    }
}

/// A command of the palette's.
public struct Command: Decodable, Equatable {
    public let name: String
    public let words: String
    /// Its first tag.
    public let menu: String
    public let key: Key?
    /// Its key in the Mac's marks, for one a menu can't show as its own:
    /// keys pressed one after another, or the front app's.
    public let written: String
    /// It can't be used now.
    public let hidden: Bool
    /// More on it.
    public let detail: String
    public let tags: [String]
    /// The core protocol's actions it is, which the palette lists in its
    /// place: two when it goes back and forth.
    public let actions: [String]
    /// Whether it is the app's own rather than the server's: it moves around
    /// the window.
    public let own: Bool
    /// For a command of the app in front, what `run-in-app` takes for it.
    public let inApp: String?

    private enum CodingKeys: String, CodingKey {
        case name, words, menu, key, written, hidden, detail, tags, actions, own
        case inApp = "in_app"
    }

    public var title: String { key == nil ? titleWithKey : words }

    /// The words with the key written after them, for an item whose own key
    /// is the Mac's.
    public var titleWithKey: String { written.isEmpty ? words : "\(words)  \(written)" }

    public static let closeTab = "close-tab"

    /// The commands with a key in every Mac app, by the character it is with
    /// Cmd. While Cmd is `M-`, a binding on that key comes first.
    public static let macs: [String: Unicode.Scalar] = [
        closeTab: "w", "new-claude-tab": "t", "search-everything": "f", "settings": ",",
    ]
}

extension [Command] {
    /// The key of the one a press runs, or the palette's or a tab's, as it is
    /// written (`Command.pressed`); empty for none.
    public func written(_ press: KeyMap.Press, _ event: NSEvent, _ keys: KeyTable?) -> String {
        if let keys, keys.opensPalette(press) { return keys.palette.written }
        switch press {
        case .key(let key):
            if let keys, let number = keys.tab(key) { return keys.tabs[number - 1].written }
            let its = first { its in
                its.key.map { keys?.bound[$0.normalized] ?? $0.normalized } == key.normalized
            }
            return its?.pressed(keys) ?? ""
        case .mac:
            let held = event.modifierFlags.intersection([.command, .option, .control, .shift])
            if held != .command { return "" }
            return "⌘\((event.charactersIgnoringModifiers ?? "").uppercased())"
        case .program, .text: return ""
        }
    }
}

/// The commands as the menu bar has them: a menu for each first tag with
/// enough of them to be worth its room, and the rest in one, More, each tag
/// a submenu there.
public struct CommandMenus: Equatable {
    public struct Menu: Equatable {
        public let tag: String
        public let commands: [Command]

        public var title: String { CommandMenus.title(of: tag) }
    }

    static func title(of tag: String) -> String {
        let names = [
            "aws": "AWS", "github": "GitHub", "mission": "Mission Control", "pr": "PR",
        ]
        return names[tag] ?? tag.prefix(1).uppercased() + tag.dropFirst()
    }

    /// How many commands give a tag a menu in the bar.
    static let enough = 4

    /// In the app's own menu, and in Help.
    public let app: [Command]
    public let help: [Command]
    public let bar: [Menu]
    public let more: [Menu]

    public init(_ commands: [Command]) {
        var byTag = Dictionary(grouping: commands, by: \.menu)
        app = byTag.removeValue(forKey: "switchboard") ?? []
        help = byTag.removeValue(forKey: "help") ?? []
        let menus = byTag.map { Menu(tag: $0.key, commands: $0.value) }
            .sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
        bar = menus.filter { $0.commands.count >= Self.enough }
        more = menus.filter { $0.commands.count < Self.enough }
    }
}

extension KeyTable {
    /// The table the server last sent, which the keys words name are shown by.
    public static var current: KeyTable?

    private static let named: [String: (code: Key.Code, mark: String)] = [
        "Space": (.char(" "), "Space"), "Enter": (.named("Enter"), "↩"),
        "Tab": (.named("Tab"), "⇥"), "BTab": (.named("BackTab"), "⇧⇥"),
        "Escape": (.named("Esc"), "⎋"), "Esc": (.named("Esc"), "⎋"),
        "BSpace": (.named("Backspace"), "⌫"), "Delete": (.named("Delete"), "⌦"),
        "Left": (.named("Left"), "←"), "Right": (.named("Right"), "→"),
        "Up": (.named("Up"), "↑"), "Down": (.named("Down"), "↓"),
        "Home": (.named("Home"), "↖"), "End": (.named("End"), "↘"),
        "PPage": (.named("PageUp"), "⇞"), "NPage": (.named("PageDown"), "⇟"),
        "IC": (.named("Insert"), "Insert"), "DC": (.named("Delete"), "⌦"),
    ]
    /// The mark of a key by its name, none for one that has none.
    static func mark(named name: String) -> String? { named[name]?.mark }

    private static let written = try! NSRegularExpression(
        pattern: #"(?<![\w-])(C-)?M-(S-)?((?:Space|Enter|BTab|Tab|Escape|Esc|BSpace|Delete|Left|Right|Up|Down|Home|End|PPage|NPage|IC|DC|F\d+)\b|\S(?![A-Za-z0-9]))"#)

    /// The words with each `M-` key in them in the Mac's marks, as the table
    /// has it pressed: `M-d` is `⌥D`, or with Cmd `⌘D`, and `M-c`, moved off
    /// the Mac's own, `⌃⌘C`.
    public static func marking(_ table: KeyTable?, in words: String) -> String {
        let text = NSMutableString(string: words)
        let all = NSRange(location: 0, length: text.length)
        for found in written.matches(in: words, range: all).reversed() {
            let holds = { (group: Int) in found.range(at: group).location != NSNotFound }
            let name = text.substring(with: found.range(at: 3))
            let function = name.count > 1 ? Int(name.dropFirst()).map(Key.Code.function) : nil
            guard
                let code = named[name]?.code ?? function
                    ?? name.unicodeScalars.first.map(Key.Code.char)
            else { continue }
            let key = Key(code, Mods(shift: holds(2), alt: true, ctrl: holds(1))).normalized
            let pressed = table?.bound.first { $0.value == key }?.key ?? key
            var isShifted = pressed.mods.shift || pressed.code == .named("BackTab")
            var mark = named.values.first { $0.code == pressed.code }?.mark ?? name
            if case .char(let scalar) = pressed.code, scalar != " " {
                isShifted = isShifted || scalar.properties.isUppercase
                mark = String(Character(scalar)).uppercased()
            }
            if case .function(let number) = pressed.code { mark = "F\(number)" }
            if pressed.code == .named("BackTab") { mark = "⇥" }
            let isCmd = table?.meta == .cmd
            let (ctrl, shift) = (pressed.mods.ctrl ? "⌃" : "", isShifted ? "⇧" : "")
            let alt = pressed.mods.alt ? (isCmd ? "⌘" : "⌥") : ""
            let held = isCmd ? ctrl + shift + alt : ctrl + alt + shift
            text.replaceCharacters(in: found.range, with: held + mark)
        }
        return text as String
    }
}
