import Foundation

/// The app's windows, each with boxes of its own (src/ui/windows.rs).
public enum WindowName: String, Codable { case main = "Main", mission = "Mission" }

/// The boxes the app draws itself (src/mux/native/wire.rs's `Boxes`): what
/// each holds as the server says it, which decides what a key does in one.
public struct Boxes: Decodable, Equatable {
    /// The window that has the keys.
    public let front: WindowName
    /// Bottom first, the last in each window taking its keys.
    public let shown: [Box]
}

public struct Box: Decodable, Equatable, Identifiable {
    public let id: UInt64
    public let window: WindowName
    /// The tab it is about.
    public let about: String?
    public let what: What

    public enum What: Equatable {
        case menu(MenuBox)
        case question(Question)
        case list(ListBox)
        case message(MessageBox)
        case cells(CellsBox)
        case looks(Looks)
        /// A later server's.
        case other
    }

    /// Whether what is typed goes on to what is under it.
    public var passesKeys: Bool {
        if case .cells(let cells) = what { cells.passesKeys == true } else { false }
    }

    /// Whether it has a place among the panes, rather than over them all.
    public var isAmongPanes: Bool {
        switch what {
        case .looks: true
        case .cells(let cells): cells.seat != nil
        default: false
        }
    }
}

extension Box.What: Decodable {
    private struct Named: Decodable {
        let Described: Described?
        let Cells: CellsBox?
        let Looks: SwitchboardKit.Looks?
    }
    private struct Described: Decodable {
        let Menu: MenuBox?
        let Question: SwitchboardKit.Question?
        let List: ListBox?
        let Message: MessageBox?
    }

    public init(from decoder: Decoder) throws {
        let named = try Named(from: decoder)
        if let menu = named.Described?.Menu {
            self = .menu(menu)
        } else if let question = named.Described?.Question {
            self = .question(question)
        } else if let list = named.Described?.List {
            self = .list(list)
        } else if let message = named.Described?.Message {
            self = .message(message)
        } else if let cells = named.Cells {
            self = .cells(cells)
        } else if let looks = named.Looks {
            self = .looks(looks)
        } else {
            self = .other
        }
    }
}

/// Text being typed, its cursor in characters.
public struct Typed: Decodable, Equatable {
    public let text: String
    public let cursor: Int

    public init(text: String, cursor: Int) { (self.text, self.cursor) = (text, cursor) }

    /// What is before the cursor and after it.
    public var parts: (before: String, after: String) {
        // The server counts Unicode scalars, as Rust's `chars` does.
        let scalars = text.unicodeScalars
        let at = scalars.index(
            scalars.startIndex, offsetBy: max(0, cursor), limitedBy: scalars.endIndex)
        let place = at ?? scalars.endIndex
        return (String(scalars[..<place]), String(scalars[place...]))
    }
}

public struct Fact: Decodable, Equatable {
    public let label: String
    public let words: String
}

public struct MenuBox: Decodable, Equatable {
    public struct About: Decodable, Equatable {
        public let heading: String
        public let facts: [Fact]
    }
    public struct Option: Decodable, Equatable {
        public let heading: String?
        public let label: String
        public let key: String?
        public let aside: String
        public let detail: String
    }
    public let title: String
    public let body: String
    public let search: Typed?
    public let of: Int
    public let options: [Option]
    public let chosen: Int
    public let about: About?
    public let under: [Fact]
    public let foot: Fact?
}

public struct Question: Decodable, Equatable {
    public enum Answer: String, Decodable { case yes = "Yes", no = "No", close = "Close" }
    public let text: String
    public let list: [String]
    public let chosen: Answer
}

public struct ListBox: Decodable, Equatable {
    public struct Row: Decodable, Equatable {
        public let text: String
        /// The characters that match what is typed.
        public let matches: [Int]
        public let tags: String
        public let key: String
        public let off: Bool
        public let heading: Bool
        public let marked: Bool
    }
    public let title: String
    public let prompt: String
    public let typed: Typed
    public let header: [String]
    public let matched: Int
    public let of: Int
    public let first: Int
    public let rows: [Row]
    public let chosen: Int
    public let preview: String
    public let beside: Bool
    public let keys: [Fact]
}

public struct MessageBox: Decodable, Equatable {
    public let text: String
    public let list: [Fact]
    /// How many of its rows are scrolled past, and the most that can be.
    public let top: Int
    public let last: Int
}

/// A box of a kind of its own, as cells.
public struct CellsBox: Decodable, Equatable {
    public let cols: Int
    public let rows: Int
    public let lines: [Row]
    public let cursor: Cursor?
    public let pictures: [Placed]
    /// Its place among the panes; in the window's middle, over them all, with
    /// none.
    public let seat: Seat?
    /// Whether what is typed goes on to what is under it: a tip, the
    /// restart's steps. An older server doesn't say.
    public let passesKeys: Bool?

    private enum CodingKeys: String, CodingKey {
        case cols, rows, lines, cursor, pictures, seat, passesKeys = "passes_keys"
    }
}

/// The place of a box that leaves the panes around it to be used.
public struct Seat: Decodable, Equatable {
    /// The pane it is over; beside them all with none.
    public let pane: Core.PaneId?
    public let hasKeys: Bool

    private enum CodingKeys: String, CodingKey { case pane, hasKeys = "has_keys" }
}

/// What `switchboard look` shows beside a tab's pane.
public struct Looks: Decodable, Equatable {
    public struct Item: Decodable, Equatable {
        public let title: String
        public let key: UInt64
        public let pdf: Bool
        public let width: Int
        public let height: Int
    }
    /// The pane they are for.
    public let pane: Int
    /// Whether they go over that pane rather than beside it.
    public let over: Bool
    public let title: String
    public let tab: String
    public let items: [Item]
    public let chosen: Int?
    public let first: Int

    /// What the panel's bar says after its title.
    public var subtitle: String {
        let pdfs = items.filter(\.pdf).count
        let counted = { (count: Int, one: String) in
            count == 0 ? nil : "\(count) \(one)\(count == 1 ? "" : "s")"
        }
        let pictures = counted(items.count - pdfs, "picture")
        // Its title may be how many there are.
        let isSaid = pictures.map(title.contains) == true
        let parts = [isSaid ? nil : pictures, counted(pdfs, "PDF"), tab]
        return parts.compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// What the mouse did to a box.
public enum BoxAct: Encodable, Equatable {
    case go(Int)
    case take(Int)
    case yes, no, close

    private enum Name: String, CodingKey { case Go, Take }

    public func encode(to encoder: Encoder) throws {
        switch self {
        case .go(let row):
            var named = encoder.container(keyedBy: Name.self)
            try named.encode(row, forKey: .Go)
        case .take(let row):
            var named = encoder.container(keyedBy: Name.self)
            try named.encode(row, forKey: .Take)
        case .yes: try "Yes".encode(to: encoder)
        case .no: try "No".encode(to: encoder)
        case .close: try "Close".encode(to: encoder)
        }
    }
}
