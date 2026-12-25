import Foundation

/// What the app and the server say to each other: src/mux/native/wire.rs's
/// messages, as its JSON writes them. Every place on the screen is in cells,
/// from 0 at the top left.
public enum Wire {
    /// The version of the protocol the app speaks (`native::VERSION`).
    public static let version = 11
}

public struct Mods: Codable, Hashable {
    public var shift = false
    public var alt = false
    public var ctrl = false

    public init(shift: Bool = false, alt: Bool = false, ctrl: Bool = false) {
        (self.shift, self.alt, self.ctrl) = (shift, alt, ctrl)
    }
}

/// A key as the server's input names one (crates/ui/src/input.rs).
public struct Key: Codable, Hashable {
    public enum Code: Codable, Hashable {
        case char(Unicode.Scalar)
        case function(Int)
        /// One with a name: `Enter`, `Tab`, `Left`.
        case named(String)

        private enum Tag: String, CodingKey { case Char, F }

        public init(from decoder: Decoder) throws {
            if let name = try? decoder.singleValueContainer().decode(String.self) {
                self = .named(name)
                return
            }
            let tagged = try decoder.container(keyedBy: Tag.self)
            if let number = try tagged.decodeIfPresent(Int.self, forKey: .F) {
                self = .function(number)
                return
            }
            let text = try tagged.decode(String.self, forKey: .Char)
            guard let scalar = text.unicodeScalars.first else {
                throw DecodingError.dataCorruptedError(
                    forKey: .Char, in: tagged, debugDescription: "no character")
            }
            self = .char(scalar)
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .char(let scalar):
                var tagged = encoder.container(keyedBy: Tag.self)
                try tagged.encode(String(Character(scalar)), forKey: .Char)
            case .function(let number):
                var tagged = encoder.container(keyedBy: Tag.self)
                try tagged.encode(number, forKey: .F)
            case .named(let name):
                var plain = encoder.singleValueContainer()
                try plain.encode(name)
            }
        }
    }

    public let code: Code
    public let mods: Mods

    public init(_ code: Code, _ mods: Mods = Mods()) {
        (self.code, self.mods) = (code, mods)
    }
}

public struct Mouse: Encodable, Equatable {
    public enum Kind: String, Encodable { case press = "Press", release = "Release", drag = "Drag", move = "Move" }
    public enum Button: String, Encodable {
        case left = "Left", middle = "Middle", right = "Right", none = "None"
        case wheelUp = "WheelUp", wheelDown = "WheelDown"
        case wheelLeft = "WheelLeft", wheelRight = "WheelRight"
    }

    public let kind: Kind
    public let button: Button
    public let col: Int
    public let row: Int
    public let mods: Mods

    public init(_ kind: Kind, _ button: Button, col: Int, row: Int, mods: Mods = Mods()) {
        (self.kind, self.button, self.col, self.row, self.mods) = (kind, button, col, row, mods)
    }
}

/// How many cells the window has, and their size together in the display's
/// pixels.
public struct GridSize: Encodable, Equatable {
    public let cols: Int
    public let rows: Int
    public let xpixel: Int
    public let ypixel: Int
}

/// The tab in front and the pane in it with the keys, which what is typed and
/// run is for.
public struct On: Codable, Equatable {
    public let tab: Int
    /// None while the sidebar has the keys, but for the one in front, named
    /// just before a key or a command given there.
    public let pane: Int?

    public init(tab: Int, pane: Int?) { (self.tab, self.pane) = (tab, pane) }
}

/// What the app sends (`ClientMsg`, and `FromNative` in its `Native`).
public enum ToServer: Encodable, Equatable {
    case attach(GridSize, cwd: String)
    case resize(GridSize)
    /// What the app has in front, as it changes and as a server says hello.
    case here(On)
    /// The repository the sidebar is filtered to in each session that has a
    /// filter, said as `here` is.
    case repositories([String: String])
    case key(Key, on: On?)
    /// A key for the pane's program, which no binding takes.
    case program(Key, on: On?)
    case paste(String, on: On?)
    case focus(Bool)
    /// The menu bar is opening: the commands as they are now.
    case commands
    /// A command chosen in the menu bar, by its name.
    case run(String, on: On?)
    /// A command of the row chosen in the sidebar, for what it lists.
    case listed(String, on: On)
    /// The command the app's palette ran something of.
    case picked(String)
    /// Whether macOS lets the app show notifications.
    case notices(Bool)
    /// A tab to bring to the front.
    case open(tab: Int)
    /// An answer chosen on a notification, and a reply typed on one, for the
    /// prompt it was shown for.
    case answer(pane: Int, prompt: String, reply: String)
    case reply(pane: Int, prompt: String?, text: String)
    /// The window what is typed goes to from here on.
    case front(WindowName)
    case act(box: UInt64, BoxAct)
    /// The mouse over a box shown as cells, at one of its own.
    case over(box: UInt64, Mouse)
    case mission(MissionAct)
    /// The view the app's own mission control has in front, `nil` once it
    /// closes or the workspace's window has the keys.
    case viewing(Viewing?)
    /// Of the app's own view open in a tab.
    case view(tab: Int, ViewSaid)

    public enum ViewSaid: Encodable, Equatable {
        case closed
        /// Whether it covers its pane now, and whether it has the keys while
        /// that pane is the one in front, as either changes.
        case stands(covers: Bool, keys: Bool)
        /// What its menu can do now, for the palette.
        case offers([String])
        /// The pictures it hasn't, by their source and their link.
        case pictures(diagrams: [String], links: [String])

        private enum Kind: String, CodingKey { case Stands, Offers, Pictures }
        private enum Inside: String, CodingKey { case covers, keys, diagrams, links }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .closed:
                var plain = encoder.singleValueContainer()
                try plain.encode("Closed")
            case .stands(let covers, let keys):
                var of = encoder.container(keyedBy: Kind.self)
                var inside = of.nestedContainer(keyedBy: Inside.self, forKey: .Stands)
                try inside.encode(covers, forKey: .covers)
                try inside.encode(keys, forKey: .keys)
            case .offers(let offers):
                var of = encoder.container(keyedBy: Kind.self)
                try of.encode(offers, forKey: .Offers)
            case .pictures(let diagrams, let links):
                var of = encoder.container(keyedBy: Kind.self)
                var inside = of.nestedContainer(keyedBy: Inside.self, forKey: .Pictures)
                try inside.encode(diagrams, forKey: .diagrams)
                try inside.encode(links, forKey: .links)
            }
        }
    }

    private enum Outer: String, CodingKey { case Attach, Resize, Native }
    private enum Inner: String, CodingKey {
        case Here, Repositories, Key, Program, Paste, Focus, Run, Listed, Picked, Notices, Open, Answer, Reply
        case Front, Act, Over, Mission, Viewing, View
    }

    private struct Attach: Encodable {
        let session: String? = nil
        let cols: Int
        let rows: Int
        let term = "switchboard-app"
        let xpixel: Int
        let ypixel: Int
        let cwd: String
        let native = Wire.version
        /// The app shows the files the server asks it to (`preview`).
        let quick_look = true
        /// The app draws mission control's views itself (`Viewing`).
        let own_views = true
    }

    private struct Pressed: Encodable {
        let on: On?
        let key: SwitchboardKit.Key
    }

    private struct Pasted: Encodable {
        let on: On?
        let text: String
    }

    private struct Ran: Encodable {
        let on: On?
        let name: String
    }

    private struct Answer: Encodable {
        let pane: Int
        let prompt: String
        let reply: String
    }

    private struct Reply: Encodable {
        let pane: Int
        let prompt: String?
        let text: String
    }

    private struct OfView: Encodable {
        let tab: Int
        let said: ViewSaid
    }

    private struct Acted: Encodable {
        let id: UInt64
        let act: BoxAct
    }

    private struct Over: Encodable {
        let id: UInt64
        let mouse: SwitchboardKit.Mouse
    }

    public func encode(to encoder: Encoder) throws {
        var outer = encoder.container(keyedBy: Outer.self)
        switch self {
        case .attach(let size, let cwd):
            let attach = Attach(
                cols: size.cols, rows: size.rows, xpixel: size.xpixel, ypixel: size.ypixel,
                cwd: cwd)
            return try outer.encode(attach, forKey: .Attach)
        case .resize(let size):
            return try outer.encode(size, forKey: .Resize)
        // One with nothing in it is its name alone.
        case .commands:
            return try outer.encode("Commands", forKey: .Native)
        default:
            break
        }
        var inner = outer.nestedContainer(keyedBy: Inner.self, forKey: .Native)
        switch self {
        case .here(let on): try inner.encode(on, forKey: .Here)
        case .repositories(let now): try inner.encode(now, forKey: .Repositories)
        case .key(let key, let on): try inner.encode(Pressed(on: on, key: key), forKey: .Key)
        case .program(let key, let on): try inner.encode(Pressed(on: on, key: key), forKey: .Program)
        case .run(let name, let on): try inner.encode(Ran(on: on, name: name), forKey: .Run)
        case .listed(let name, let on): try inner.encode(Ran(on: on, name: name), forKey: .Listed)
        case .picked(let name): try inner.encode(name, forKey: .Picked)
        case .paste(let text, let on): try inner.encode(Pasted(on: on, text: text), forKey: .Paste)
        case .focus(let has): try inner.encode(has, forKey: .Focus)
        case .notices(let can): try inner.encode(can, forKey: .Notices)
        case .open(let tab): try inner.encode(tab, forKey: .Open)
        case .answer(let pane, let prompt, let reply):
            try inner.encode(Answer(pane: pane, prompt: prompt, reply: reply), forKey: .Answer)
        case .reply(let pane, let prompt, let text):
            try inner.encode(Reply(pane: pane, prompt: prompt, text: text), forKey: .Reply)
        case .front(let window): try inner.encode(window, forKey: .Front)
        case .act(let id, let act): try inner.encode(Acted(id: id, act: act), forKey: .Act)
        case .over(let id, let mouse): try inner.encode(Over(id: id, mouse: mouse), forKey: .Over)
        case .mission(let act): try inner.encode(act, forKey: .Mission)
        case .viewing(let now): try inner.encode(now, forKey: .Viewing)
        case .view(let tab, let said): try inner.encode(OfView(tab: tab, said: said), forKey: .View)
        case .attach, .resize, .commands: break
        }
    }
}

/// A view of mission control's, with the item chosen in it and its filter.
public struct Viewing: Codable, Equatable {
    public let view: Core.ViewId
    public let item: String?
    public let filter: String?
    /// The views shown beside it, with several at once.
    public let others: [Core.ViewId]
    /// The day chosen in Reminders' month, or the one Calendar shows
    /// (`2026-11-10`), none for today.
    public let day: String?

    public init(
        view: Core.ViewId, item: String? = nil, filter: String? = nil, others: [Core.ViewId] = [],
        day: String? = nil
    ) {
        (self.view, self.item, self.filter, self.others, self.day) = (view, item, filter, others, day)
    }
}

/// What the server sends the app.
public enum FromServer: Equatable {
    /// Bytes for a terminal, which only a server from before the native
    /// protocol sends the app.
    case output
    case exit(message: String?)
    case hello(version: Int)
    /// A tab to bring to the front, or a pane of it to give the keys.
    case go(tab: Int, pane: Int?)
    /// A pane something the app did opened, and where it goes.
    case show(tab: Int, pane: Int, Arrangement.Place)
    /// A command that only moves around or arranges the app's screen, by its
    /// name.
    case perform(String)
    /// The theme, the panes that take easy mode's keys, and what the health
    /// light names.
    case look(isLight: Bool, easy: [Int], stopped: [String])
    /// A pane's page is to be read again where it is.
    case load(pane: Int)
    /// Words in a pane's rows are to be gone to, in copy mode.
    case find(pane: Int, words: String)
    case clipboard(String)
    case forget([UInt64])
    case keys(KeyTable)
    case commands([Command])
    /// The palette was asked for: the app opens its own.
    case palette
    /// Files to show together in Quick Look, by their paths.
    case preview(files: [String])
    /// Whether your notes and tabs are to be in Spotlight's index.
    case spotlight(on: Bool)
    /// A tab opened, closed or was renamed, said while they are to be.
    case tabsChanged
    case picture(key: UInt64, width: Int, height: Int, pixels: Data)
    case pdf(key: UInt64, Data)
    case boxes(Boxes)
    /// Mission control, `nil` once it has closed.
    case mission(Mission?)
    /// Mission control was asked for: the app opens its own on a view.
    case openView(Viewing)
    case closeViews
    case notice(Notice)
    case waiting(Waiting)
    /// The app's own view of a PR or a ticket to open in a tab, or to close.
    case view(tab: Int, AppView?)
    /// Its pane has the keys now rather than the view beside it.
    case viewLeft(tab: Int)
    /// Something of its menu's for that view to do, by its name.
    case viewRun(tab: Int, offer: String)
    /// A picture that view asked for, and the key of its pixels, none for a
    /// diagram that can't be drawn.
    case viewPicture(tab: Int, of: String, key: UInt64?)
    /// One the app has no use for, or a later server's.
    case other
}

/// A color: the app's own text or background, one of the 256, or its pixels.
public enum CellColor: Decodable, Hashable {
    case standard
    case index(UInt8)
    case rgb(UInt8, UInt8, UInt8)

    public init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() {
            self = .standard
        } else if let index = try? value.decode(UInt8.self) {
            self = .index(index)
        } else {
            let parts = try value.decode([UInt8].self)
            guard parts.count == 3 else {
                throw DecodingError.dataCorruptedError(in: value, debugDescription: "not a color")
            }
            self = .rgb(parts[0], parts[1], parts[2])
        }
    }
}

public struct Attributes: OptionSet, Hashable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }

    public static let bold = Attributes(rawValue: 1)
    public static let dim = Attributes(rawValue: 2)
    public static let italic = Attributes(rawValue: 4)
    public static let underlined = Attributes(rawValue: 8)
    public static let reversed = Attributes(rawValue: 64)
    public static let hidden = Attributes(rawValue: 128)
    public static let crossedOut = Attributes(rawValue: 256)
}

/// Cells side by side that look alike.
public struct Run: Decodable, Equatable {
    public let x: Int
    /// Each cell's text, empty for one the wide character before it covers.
    public let cells: [String]
    public let fg: CellColor
    public let bg: CellColor
    public let attributes: Attributes
    public let link: String?

    private enum Name: String, CodingKey { case x, cells, fg, bg, attrs, link }

    public init(from decoder: Decoder) throws {
        let run = try decoder.container(keyedBy: Name.self)
        x = try run.decode(Int.self, forKey: .x)
        cells = try run.decode([String].self, forKey: .cells)
        fg = try run.decodeIfPresent(CellColor.self, forKey: .fg) ?? .standard
        bg = try run.decodeIfPresent(CellColor.self, forKey: .bg) ?? .standard
        attributes = Attributes(rawValue: try run.decodeIfPresent(Int.self, forKey: .attrs) ?? 0)
        link = try run.decodeIfPresent(String.self, forKey: .link)
    }
}

public struct Row: Decodable, Equatable {
    public let y: Int
    public let runs: [Run]
}

public struct Cursor: Decodable, Equatable {
    public enum Shape: String, Decodable {
        case standard = "Default", block = "Block", underline = "Underline", bar = "Bar"
    }
    public let x: Int
    public let y: Int
    public let shape: Shape
    public let blinks: Bool
}

/// A part of a picture on the screen: the picture fills a box of `of` cells,
/// of which the part from `from` shows at `x`, `y`, `cols` by `rows` cells.
public struct Placed: Decodable, Equatable {
    public let key: UInt64
    public let x: Int
    public let y: Int
    public let cols: Int
    public let rows: Int
    /// Columns, then rows.
    public let from: [Int]
    public let of: [Int]
    /// Stretched to its box, else as large as fits in the box's middle.
    public let stretched: Bool
}
