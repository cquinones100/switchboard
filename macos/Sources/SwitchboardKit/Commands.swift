import AppKit

/// How the workspace's keys are pressed, Cmd written as `alt`
/// (src/mux/native/mac_keys.rs, where the rule that moves one off a key the
/// Mac keeps is).
public struct KeyTable: Decodable, Equatable {
    /// The keys left to macOS and the app's own menus.
    public let kept: Set<Key>
    /// Each bound key by how it is pressed.
    public let bound: [Key: Key]

    private enum Name: String, CodingKey { case kept, bound }

    public init(from decoder: Decoder) throws {
        let table = try decoder.container(keyedBy: Name.self)
        kept = Set(try table.decode([Key].self, forKey: .kept))
        let pairs = try table.decode([[Key]].self, forKey: .bound).filter { $0.count == 2 }
        bound = Dictionary(pairs.map { ($0[0], $0[1]) }) { first, _ in first }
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

    public var title: String {
        key == nil && !written.isEmpty ? "\(words)  \(written)" : words
    }
}

/// The commands as the menu bar has them: a menu for each first tag with
/// enough of them to be worth its room, and the rest in one, More, each tag
/// a submenu there.
public struct CommandMenus: Equatable {
    public struct Menu: Equatable {
        public let tag: String
        public let commands: [Command]

        public var title: String {
            let names = [
                "aws": "AWS", "github": "GitHub", "mission": "Mission Control", "pr": "PR",
            ]
            return names[tag] ?? tag.prefix(1).uppercased() + tag.dropFirst()
        }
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
