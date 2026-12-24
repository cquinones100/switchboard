import Foundation

/// Mission control as its window shows it (src/mission/described.rs).
public struct Mission: Decodable, Equatable {
    public enum Keys: String, Decodable {
        case views = "Views", viewsFilter = "ViewsFilter", filter = "Filter", list = "List"
        case beside = "Beside"
    }
    public struct Group: Decodable, Equatable {
        public let name: String
        public let views: [Named]
    }
    public struct Named: Decodable, Equatable {
        public let place: Int
        public let title: String
        public let count: Words?
    }
    /// Words that look alike.
    public struct Words: Decodable, Equatable {
        public let text: String
        public let fg: CellColor
        public let bold: Bool
        public let chip: Bool
    }
    public struct Shown: Decodable, Equatable {
        public let place: Int
        public let cell: Int
        public let title: String
        public let front: Bool
        public let says: [Words]
        /// Its words are Switchboard's own, the keys they name among them.
        public let own: Bool
        /// Its sections stand side by side.
        public let board: Bool
        public let across: Int
        public let columns: [Column]
        public let totals: [String]
        public let sections: [Section]
        public let chosen: Int
        public let beside: Beside?
    }
    public struct Column: Decodable, Equatable {
        public let heading: String
        public let right: Bool
    }
    public struct Section: Decodable, Equatable {
        public let title: [Words]
        public let count: Int?
        public let at: Int?
        public let cards: Bool
        public let under: Bool
        public let items: [Entry]
    }
    public struct Entry: Decodable, Equatable {
        public let at: Int
        public let lead: [Words]
        public let right: [Words]
        public let cells: [String]
        public let body: [Paragraph]
        public let foot: [Words]
    }
    public struct Paragraph: Decodable, Equatable {
        public let label: Words?
        public let words: [Words]
    }
    public struct Beside: Decodable, Equatable {
        public let title: String
        public let facts: [Words]
        public let text: Text
        /// Which item's it is.
        public let of: String
        public let top: Int
        public let last: Int
        /// The first of the lines given, of how many there are.
        public let from: Int
        public let total: Int
        public let cols: Int?
    }
    public struct Diagram: Decodable, Equatable {
        public let source: String
        public let key: UInt64

        public init(source: String, key: UInt64) { (self.source, self.key) = (source, key) }
    }
    public enum Text: Equatable {
        case markdown(String, [Diagram])
        case lines([[Words]])
    }

    public let groups: [Group]
    public let nav_filter: Typed?
    public let keys: Keys
    public let title: String
    public let subtitle: [Words]
    public let filter: Typed?
    public let filters: Bool
    public let naming: String?
    public let note: String?
    public let views: [Shown]
}

extension Mission.Text: Decodable {
    private struct Named: Decodable {
        struct Markdown: Decodable {
            let text: String
            let diagrams: [Mission.Diagram]
        }
        let Markdown: Markdown?
        let Lines: [[Mission.Words]]?
    }

    public init(from decoder: Decoder) throws {
        let named = try Named(from: decoder)
        if let markdown = named.Markdown {
            self = .markdown(markdown.text, markdown.diagrams)
        } else {
            self = .lines(named.Lines ?? [])
        }
    }
}

/// What the mouse does in mission control's window (`described::Act`).
public enum MissionAct: Encodable, Equatable {
    case view(Int), viewMenu(Int), row(Int), rowMenu(Int), cell(Int), scroll(Int), resize(Int)
    case filter, viewsFilter, close
    /// An item of a view without the keys, by its cell: given them, and chosen.
    case cellRow(Int, Int)
    /// The most the pane beside scrolls, and the lines it shows.
    case fits(last: Int, rows: Int)

    public func encode(to encoder: Encoder) throws {
        if case .fits(let last, let rows) = self {
            return try ["Fits": ["last": last, "rows": rows]].encode(to: encoder)
        }
        if case .cellRow(let cell, let at) = self {
            return try ["CellRow": [cell, at]].encode(to: encoder)
        }
        let (name, number): (String, Int?) =
            switch self {
            case .view(let place): ("View", place)
            case .viewMenu(let place): ("ViewMenu", place)
            case .row(let at): ("Row", at)
            case .rowMenu(let at): ("RowMenu", at)
            case .cell(let cell): ("Cell", cell)
            case .scroll(let lines): ("Scroll", lines)
            case .resize(let cols): ("Resize", cols)
            case .filter: ("Filter", nil)
            case .viewsFilter: ("ViewsFilter", nil)
            case .close: ("Close", nil)
            case .cellRow: ("CellRow", nil)
            case .fits: ("Fits", nil)
            }
        guard let number else { return try name.encode(to: encoder) }
        try [name: number].encode(to: encoder)
    }
}
