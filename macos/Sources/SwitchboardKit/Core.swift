import Foundation

/// The core protocol (crates/protocol): everything the server and a frontend
/// say to each other, as the crate's JSON writes it. The app reads and writes
/// the crate's own examples (`CoreTests`), and speaks exactly its version.
///
/// A message or a thing that is one of several kinds names it by `type`, which
/// each such enum here reads and writes with `Kinds` and `Fields`. What is null
/// there may be left out here, which the crate reads as the same.
public enum Core {
    /// The version the app speaks (`switchboard_protocol::VERSION`).
    public static let version = 26
    /// The first byte of every message's frame.
    static let tag: UInt8 = 4

    public typealias TabId = Int
    public typealias PaneId = Int
    public typealias PromptId = String
    /// `owner/repo#41`.
    public typealias PrId = String
    public typealias TicketId = String
    public typealias NoteId = String
    public typealias ViewId = String
    public typealias ItemId = String
    public typealias NotificationId = String
    public typealias QuestionId = UInt64
    public typealias JobId = UInt64
    public typealias PictureId = String
    public typealias RequestId = UInt64
    /// A moment, in milliseconds since the epoch.
    public typealias Millis = Int64

    /// Names are the crate's, `claude_panes_only` being `claudePanesOnly` here.
    static var encoder: JSONEncoder {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        return encoder
    }
    static var decoder: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }
}

// MARK: A thing of several kinds

private struct Name: CodingKey {
    let stringValue: String
    var intValue: Int? { nil }
    init(_ name: String) { stringValue = name }
    init?(stringValue: String) { self.init(stringValue) }
    init?(intValue: Int) { nil }
    static let type = Name("type")
}

/// The fields of a thing whose `type` says its kind.
private struct Fields {
    let kind: String
    private let decoder: Decoder
    private let fields: KeyedDecodingContainer<Name>

    init(_ decoder: Decoder) throws {
        self.decoder = decoder
        fields = try decoder.container(keyedBy: Name.self)
        kind = try fields.decode(String.self, forKey: .type)
    }

    func callAsFunction<T: Decodable>(_ name: String) throws -> T {
        try fields.decode(T.self, forKey: Name(name))
    }

    func ifAny<T: Decodable>(_ name: String) throws -> T? {
        try fields.decodeIfPresent(T.self, forKey: Name(name))
    }

    /// The fields themselves, for a kind that is one thing.
    func all<T: Decodable>() throws -> T { try T(from: decoder) }

    var unknown: Error {
        DecodingError.dataCorruptedError(forKey: .type, in: fields, debugDescription: "no kind \(kind)")
    }
}

extension Encoder {
    fileprivate func put(_ kind: String, _ fields: (String, (any Encodable)?)...) throws {
        var container = container(keyedBy: Name.self)
        try container.encode(kind, forKey: .type)
        for case (let name, let value?) in fields { try container.encode(value, forKey: Name(name)) }
    }

    /// A kind that is one thing, its fields beside the `type`.
    fileprivate func put(_ kind: String, all: any Encodable) throws {
        try all.encode(to: self)
        try put(kind)
    }
}

// MARK: What the app sends

extension Core {
    public enum FrontendMessage: Codable, Equatable {
        case hello(Hello)
        case follow(request: RequestId, parts: [Part])
        case ask(request: RequestId, wanted: Wanted)
        case run(Run)
        case answer(request: RequestId, question: QuestionId, answer: Answer)
        case looking(Looking)
        case input(pane: PaneId, input: Input)
        case notifications(shows: Bool)
        /// In no pane: beside an item of a view (`Work.page`).
        case page(pane: PaneId?, address: String)
        case picture(request: RequestId, name: String, data: String)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "hello": self = .hello(try of.all())
            case "follow": self = .follow(request: try of("request"), parts: try of("parts"))
            case "ask": self = .ask(request: try of("request"), wanted: try of("wanted"))
            case "run": self = .run(try of.all())
            case "answer":
                self = .answer(
                    request: try of("request"), question: try of("question"),
                    answer: try of("answer"))
            case "looking": self = .looking(try of.all())
            case "input": self = .input(pane: try of("pane"), input: try of("input"))
            case "notifications": self = .notifications(shows: try of("shows"))
            case "page": self = .page(pane: try of.ifAny("pane"), address: try of("address"))
            case "picture":
                self = .picture(request: try of("request"), name: try of("name"), data: try of("data"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .hello(let hello): try encoder.put("hello", all: hello)
            case .follow(let request, let parts):
                try encoder.put("follow", ("request", request), ("parts", parts))
            case .ask(let request, let wanted):
                try encoder.put("ask", ("request", request), ("wanted", wanted))
            case .run(let run): try encoder.put("run", all: run)
            case .answer(let request, let question, let answer):
                try encoder.put(
                    "answer", ("request", request), ("question", question), ("answer", answer))
            case .looking(let looking): try encoder.put("looking", all: looking)
            case .input(let pane, let input):
                try encoder.put("input", ("pane", pane), ("input", input))
            case .notifications(let shows): try encoder.put("notifications", ("shows", shows))
            case .page(let pane, let address):
                try encoder.put("page", ("pane", pane), ("address", address))
            case .picture(let request, let name, let data):
                try encoder.put("picture", ("request", request), ("name", name), ("data", data))
            }
        }
    }

    public enum Frontend: String, Codable { case terminal, mac, phone }

    public struct Hello: Codable, Equatable {
        public let frontend: Frontend
        public let version: Int
        public let parts: [Part]
        /// What it has already, when it was connected before.
        public let last: Last?
    }

    /// A change's number, the run of the server that counted it, and the parts
    /// held whole up to it.
    public struct Last: Codable, Equatable {
        public let run: String
        public let change: UInt64
        public let parts: [Part]
    }

    public enum Wanted: Codable, Hashable {
        case history(pane: PaneId, first: Int, rows: Int)
        case earlier(pane: PaneId, before: UInt64)
        case pr(PrId)
        case ticket(TicketId)
        case note(NoteId)
        case picture(PictureId)
        /// The part of a failed check's log that says why: the item it is in,
        /// and its `FailedCheck.id`.
        case checkLog(item: ItemId, check: String)
        /// More of a process the Resources view lists, by its pid.
        case process(Int)
        /// A closed tab's, by its item in the Reopen view.
        case lastScreen(ItemId)
        /// The messages of a row of the Slack view.
        case slackThread(item: ItemId)
        /// An item of the notifications whole.
        case notice(item: ItemId)
        /// What can be done to a thing now.
        case offers(on: Target)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "history":
                self = .history(pane: try of("pane"), first: try of("first"), rows: try of("rows"))
            case "earlier": self = .earlier(pane: try of("pane"), before: try of("before"))
            case "pr": self = .pr(try of("pr"))
            case "ticket": self = .ticket(try of("ticket"))
            case "note": self = .note(try of("note"))
            case "picture": self = .picture(try of("picture"))
            case "check_log": self = .checkLog(item: try of("item"), check: try of("check"))
            case "process": self = .process(try of("pid"))
            case "last_screen": self = .lastScreen(try of("item"))
            case "slack_thread": self = .slackThread(item: try of("item"))
            case "notice": self = .notice(item: try of("item"))
            case "offers": self = .offers(on: try of("on"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .history(let pane, let first, let rows):
                try encoder.put("history", ("pane", pane), ("first", first), ("rows", rows))
            case .earlier(let pane, let before):
                try encoder.put("earlier", ("pane", pane), ("before", before))
            case .pr(let pr): try encoder.put("pr", ("pr", pr))
            case .ticket(let ticket): try encoder.put("ticket", ("ticket", ticket))
            case .note(let note): try encoder.put("note", ("note", note))
            case .picture(let picture): try encoder.put("picture", ("picture", picture))
            case .checkLog(let item, let check):
                try encoder.put("check_log", ("item", item), ("check", check))
            case .process(let pid): try encoder.put("process", ("pid", pid))
            case .lastScreen(let item): try encoder.put("last_screen", ("item", item))
            case .slackThread(let item): try encoder.put("slack_thread", ("item", item))
            case .notice(let item): try encoder.put("notice", ("item", item))
            case .offers(let on): try encoder.put("offers", ("on", on))
            }
        }
    }

    public struct Run: Codable, Equatable {
        public let request: RequestId
        public let action: String
        public let on: Target
        /// What it needs, by each need's name.
        public let given: [String: [String]]
    }

    /// What the app shows, by which the server knows what is seen and which
    /// frontend was used last.
    public struct Looking: Codable, Equatable {
        public let tab: TabId?
        public let focused: Bool
        public let panes: [OnScreen]

        public init(tab: TabId?, focused: Bool, panes: [OnScreen] = []) {
            (self.tab, self.focused, self.panes) = (tab, focused, panes)
        }
    }

    public struct OnScreen: Codable, Equatable {
        public let pane: PaneId
        public let cols: Int
        public let rows: Int

        public init(pane: PaneId, cols: Int, rows: Int) {
            (self.pane, self.cols, self.rows) = (pane, cols, rows)
        }
    }
}

// MARK: What the server sends

extension Core {
    public enum ServerMessage: Codable, Equatable {
        /// The version the server speaks, to a frontend of another; the
        /// connection ends after it.
        case version(Int)
        case welcome(Welcome)
        case state(change: UInt64, parts: [Holds])
        case changed(change: UInt64, to: Change)
        case reply(request: RequestId, Reply)
        case outcome(request: RequestId, Outcome)
        /// A question this frontend's own action didn't raise.
        case question(Question)
        case questionGone(QuestionId)
        case clipboard(String)
        case show(files: [String])

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "version": self = .version(try of("version"))
            case "welcome": self = .welcome(try of.all())
            case "state": self = .state(change: try of("change"), parts: try of("parts"))
            case "changed": self = .changed(change: try of("change"), to: try of("to"))
            case "reply": self = .reply(request: try of("request"), try of("reply"))
            case "outcome": self = .outcome(request: try of("request"), try of("outcome"))
            case "question": self = .question(try of("question"))
            case "question_gone": self = .questionGone(try of("question"))
            case "clipboard": self = .clipboard(try of("text"))
            case "show": self = .show(files: try of("files"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .version(let version): try encoder.put("version", ("version", version))
            case .welcome(let welcome): try encoder.put("welcome", all: welcome)
            case .state(let change, let parts):
                try encoder.put("state", ("change", change), ("parts", parts))
            case .changed(let change, let to):
                try encoder.put("changed", ("change", change), ("to", to))
            case .reply(let request, let reply):
                try encoder.put("reply", ("request", request), ("reply", reply))
            case .outcome(let request, let outcome):
                try encoder.put("outcome", ("request", request), ("outcome", outcome))
            case .question(let question): try encoder.put("question", ("question", question))
            case .questionGone(let question): try encoder.put("question_gone", ("question", question))
            case .clipboard(let text): try encoder.put("clipboard", ("text", text))
            case .show(let files): try encoder.put("show", ("files", files))
            }
        }
    }

    /// What a connection may see and do.
    public struct Welcome: Codable, Equatable {
        public let run: String
        public let parts: [PartKind]
        public let views: [ViewId]
        /// The actions it may run, by name.
        public let actions: [String]
        public let options: [String]
        public let claudePanesOnly: Bool
        public let listedPlacesOnly: Bool
    }

    /// One change to a part of the state. A thing takes the place of the one
    /// with its id, or is new.
    public enum Change: Codable, Equatable {
        case whole(Holds)
        case groups([Group])
        case tab(Tab)
        case tabGone(TabId)
        case pane(Pane)
        case paneGone(PaneId)
        case prompt(Prompt)
        case promptGone(PromptId)
        case grid(GridChange)
        case said(pane: PaneId, messages: [Said])
        case pr(Pr)
        case prGone(PrId)
        case ticket(Ticket)
        case ticketGone(TicketId)
        case note(Note)
        case noteGone(NoteId)
        case view(View)
        case viewGone(ViewId)
        case notification(Notification)
        case notificationGone(NotificationId)
        case setting(Setting)
        case actions([Action])
        case job(Job)
        case jobGone(JobId)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "whole": self = .whole(try of("part"))
            case "groups": self = .groups(try of("groups"))
            case "tab": self = .tab(try of("tab"))
            case "tab_gone": self = .tabGone(try of("tab"))
            case "pane": self = .pane(try of("pane"))
            case "pane_gone": self = .paneGone(try of("pane"))
            case "prompt": self = .prompt(try of("prompt"))
            case "prompt_gone": self = .promptGone(try of("prompt"))
            case "grid": self = .grid(try of("grid"))
            case "said": self = .said(pane: try of("pane"), messages: try of("messages"))
            case "pr": self = .pr(try of("pr"))
            case "pr_gone": self = .prGone(try of("pr"))
            case "ticket": self = .ticket(try of("ticket"))
            case "ticket_gone": self = .ticketGone(try of("ticket"))
            case "note": self = .note(try of("note"))
            case "note_gone": self = .noteGone(try of("note"))
            case "view": self = .view(try of("view"))
            case "view_gone": self = .viewGone(try of("view"))
            case "notification": self = .notification(try of("notification"))
            case "notification_gone": self = .notificationGone(try of("notification"))
            case "setting": self = .setting(try of("setting"))
            case "actions": self = .actions(try of("actions"))
            case "job": self = .job(try of("job"))
            case "job_gone": self = .jobGone(try of("job"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .whole(let part): try encoder.put("whole", ("part", part))
            case .groups(let groups): try encoder.put("groups", ("groups", groups))
            case .tab(let tab): try encoder.put("tab", ("tab", tab))
            case .tabGone(let tab): try encoder.put("tab_gone", ("tab", tab))
            case .pane(let pane): try encoder.put("pane", ("pane", pane))
            case .paneGone(let pane): try encoder.put("pane_gone", ("pane", pane))
            case .prompt(let prompt): try encoder.put("prompt", ("prompt", prompt))
            case .promptGone(let prompt): try encoder.put("prompt_gone", ("prompt", prompt))
            case .grid(let grid): try encoder.put("grid", ("grid", grid))
            case .said(let pane, let messages):
                try encoder.put("said", ("pane", pane), ("messages", messages))
            case .pr(let pr): try encoder.put("pr", ("pr", pr))
            case .prGone(let pr): try encoder.put("pr_gone", ("pr", pr))
            case .ticket(let ticket): try encoder.put("ticket", ("ticket", ticket))
            case .ticketGone(let ticket): try encoder.put("ticket_gone", ("ticket", ticket))
            case .note(let note): try encoder.put("note", ("note", note))
            case .noteGone(let note): try encoder.put("note_gone", ("note", note))
            case .view(let view): try encoder.put("view", ("view", view))
            case .viewGone(let view): try encoder.put("view_gone", ("view", view))
            case .notification(let told):
                try encoder.put("notification", ("notification", told))
            case .notificationGone(let told):
                try encoder.put("notification_gone", ("notification", told))
            case .setting(let setting): try encoder.put("setting", ("setting", setting))
            case .actions(let actions): try encoder.put("actions", ("actions", actions))
            case .job(let job): try encoder.put("job", ("job", job))
            case .jobGone(let job): try encoder.put("job_gone", ("job", job))
            }
        }
    }

    /// What was asked for.
    public enum Reply: Codable, Equatable {
        case history(pane: PaneId, total: Int, rows: [Row])
        case earlier(pane: PaneId, messages: [Said], from: UInt64, earlier: Bool)
        case pr(WholePr)
        case ticket(WholeTicket)
        case note(WholeNote)
        case picture(PictureId, media: String, data: String)
        case checkLog(CheckLog)
        case process(ProcessDetail)
        /// The last lines a closed tab's screen showed.
        case lastScreen([String])
        case slackThread(SlackThread)
        case notice(WholeNotice)
        case offers([Offer])
        case kept(PictureId)
        case refused(why: String)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "history":
                self = .history(pane: try of("pane"), total: try of("total"), rows: try of("rows"))
            case "earlier":
                self = .earlier(
                    pane: try of("pane"), messages: try of("messages"), from: try of("from"),
                    earlier: try of("earlier"))
            case "pr": self = .pr(try of("pr"))
            case "ticket": self = .ticket(try of("ticket"))
            case "note": self = .note(try of("note"))
            case "picture":
                self = .picture(try of("picture"), media: try of("media"), data: try of("data"))
            case "check_log": self = .checkLog(try of("log"))
            case "process": self = .process(try of("process"))
            case "last_screen": self = .lastScreen(try of("lines"))
            case "slack_thread": self = .slackThread(try of("thread"))
            case "notice": self = .notice(try of("notice"))
            case "offers": self = .offers(try of("offers"))
            case "kept": self = .kept(try of("picture"))
            case "refused": self = .refused(why: try of("why"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .history(let pane, let total, let rows):
                try encoder.put("history", ("pane", pane), ("total", total), ("rows", rows))
            case .earlier(let pane, let messages, let from, let earlier):
                try encoder.put(
                    "earlier", ("pane", pane), ("messages", messages), ("from", from),
                    ("earlier", earlier))
            case .pr(let pr): try encoder.put("pr", ("pr", pr))
            case .ticket(let ticket): try encoder.put("ticket", ("ticket", ticket))
            case .note(let note): try encoder.put("note", ("note", note))
            case .picture(let picture, let media, let data):
                try encoder.put("picture", ("picture", picture), ("media", media), ("data", data))
            case .checkLog(let log): try encoder.put("check_log", ("log", log))
            case .process(let process): try encoder.put("process", ("process", process))
            case .lastScreen(let lines): try encoder.put("last_screen", ("lines", lines))
            case .slackThread(let thread): try encoder.put("slack_thread", ("thread", thread))
            case .notice(let notice): try encoder.put("notice", ("notice", notice))
            case .offers(let offers): try encoder.put("offers", ("offers", offers))
            case .kept(let picture): try encoder.put("kept", ("picture", picture))
            case .refused(let why): try encoder.put("refused", ("why", why))
            }
        }
    }
}

// MARK: Actions, their outcomes, questions and jobs

extension Core {
    /// An action the connection may use.
    public struct Action: Codable, Equatable {
        public let name: String
        public let words: String
        public let detail: String
        /// What it is about, the first its group.
        public let tags: [String]
        public let on: Kind
        public let needs: [Need]
    }

    /// The kinds of thing an action acts on.
    public enum Kind: String, Codable {
        case nothing, tab, pane, prompt, pr, ticket, note, view, item, notification, setting, job
    }

    /// A thing, by its id.
    public enum Target: Codable, Hashable {
        case nothing
        case tab(TabId)
        case pane(PaneId)
        case prompt(PromptId)
        case pr(PrId)
        case ticket(TicketId)
        case note(NoteId)
        case view(ViewId)
        case item(view: ViewId, item: ItemId)
        case notification(NotificationId)
        case setting(String)
        case job(JobId)

        public var kind: Kind {
            switch self {
            case .nothing: .nothing
            case .tab: .tab
            case .pane: .pane
            case .prompt: .prompt
            case .pr: .pr
            case .ticket: .ticket
            case .note: .note
            case .view: .view
            case .item: .item
            case .notification: .notification
            case .setting: .setting
            case .job: .job
            }
        }

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "nothing": self = .nothing
            case "tab": self = .tab(try of("tab"))
            case "pane": self = .pane(try of("pane"))
            case "prompt": self = .prompt(try of("prompt"))
            case "pr": self = .pr(try of("pr"))
            case "ticket": self = .ticket(try of("ticket"))
            case "note": self = .note(try of("note"))
            case "view": self = .view(try of("view"))
            case "item": self = .item(view: try of("view"), item: try of("item"))
            case "notification": self = .notification(try of("notification"))
            case "setting": self = .setting(try of("setting"))
            case "job": self = .job(try of("job"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            let name = kind.rawValue
            switch self {
            case .nothing: try encoder.put(name)
            case .tab(let id), .pane(let id): try encoder.put(name, (name, id))
            case .prompt(let id), .pr(let id), .ticket(let id), .note(let id), .view(let id),
                .notification(let id), .setting(let id):
                try encoder.put(name, (name, id))
            case .item(let view, let item): try encoder.put(name, ("view", view), ("item", item))
            case .job(let id): try encoder.put(name, (name, id))
            }
        }
    }

    /// Something an action needs beside the thing it acts on.
    public struct Need: Codable, Equatable {
        public let name: String
        public let words: String
        public let takes: Takes
        /// Whether the action runs without it.
        public let optional: Bool
    }

    public enum Takes: String, Codable {
        case choice, choices, words, pictures
        /// One of the choices, or words typed.
        case choiceOrWords = "choice_or_words"
    }

    public struct Choice: Codable, Equatable {
        public let value: String
        public let words: String
        public let detail: String
        /// The heading it goes under.
        public let group: String?
    }

    /// An action as it stands for one thing now.
    public struct Offer: Codable, Equatable {
        public let action: String
        public let words: String
        public let allowed: Bool
        public let whyNot: String?
        /// Whether it asks a question before it does anything.
        public let asks: Bool
        /// The choices for each need that has any, by the need's name.
        public let choices: [String: [Choice]]
    }

    public enum Outcome: Codable, Equatable {
        case done(Done)
        case refused(why: String)
        case asks(Question)
        case started(job: JobId)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "done": self = .done(try of.all())
            case "refused": self = .refused(why: try of("why"))
            case "asks": self = .asks(try of("question"))
            case "started": self = .started(job: try of("job"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .done(let done): try encoder.put("done", all: done)
            case .refused(let why): try encoder.put("refused", ("why", why))
            case .asks(let question): try encoder.put("asks", ("question", question))
            case .started(let job): try encoder.put("started", ("job", job))
            }
        }
    }

    /// What a finished action leaves for the app to do.
    public struct Done: Codable, Equatable {
        public let say: String?
        public let copy: String?
        public let go: Go?
        /// The address of a link to open.
        public let open: String?
    }

    public enum Go: Codable, Equatable {
        case tab(TabId)
        case pane(PaneId)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "tab": self = .tab(try of("tab"))
            case "pane": self = .pane(try of("pane"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .tab(let tab): try encoder.put("tab", ("tab", tab))
            case .pane(let pane): try encoder.put("pane", ("pane", pane))
            }
        }
    }

    public struct Question: Codable, Equatable {
        public let id: QuestionId
        public let words: String
        /// What a yes acts on, a line each.
        public let list: [String]
        public let about: Target
        public let takes: Asked
        /// The value of the choice that is a yes.
        public let yes: String?
        /// Whether that yes ends something.
        public let ends: Bool
    }

    public enum Asked: Codable, Equatable {
        case choices([Choice])
        case words

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "choices": self = .choices(try of("choices"))
            case "words": self = .words
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .choices(let choices): try encoder.put("choices", ("choices", choices))
            case .words: try encoder.put("words")
            }
        }
    }

    public enum Answer: Codable, Equatable {
        case choice(String)
        case words(String)
        /// Closed with no answer, which is never a yes.
        case closed

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "choice": self = .choice(try of("value"))
            case "words": self = .words(try of("text"))
            case "closed": self = .closed
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .choice(let value): try encoder.put("choice", ("value", value))
            case .words(let text): try encoder.put("words", ("text", text))
            case .closed: try encoder.put("closed")
            }
        }
    }

    /// Something under way.
    public struct Job: Codable, Equatable, Identifiable {
        public let id: JobId
        public let action: String?
        public let about: Target
        public let words: String
        public let step: String
        public let progress: Progress?
        public let started: Millis
        /// What came of it, once it has ended.
        public let end: End?
    }

    public struct Progress: Codable, Equatable {
        public let done: Int
        public let of: Int
    }

    public enum End: Codable, Equatable {
        case done(Done)
        case failed(why: String)

        public init(from decoder: Decoder) throws {
            let of = try Fields(decoder)
            switch of.kind {
            case "done": self = .done(try of.all())
            case "failed": self = .failed(why: try of("why"))
            default: throw of.unknown
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .done(let done): try encoder.put("done", all: done)
            case .failed(let why): try encoder.put("failed", ("why", why))
            }
        }
    }
}

// MARK: Switchboard's restart

extension Core {
    /// Switchboard's restart on the latest main, which builds it first.
    public struct Restart: Codable, Equatable {
        public enum Stage: String, Codable { case update, build, install, restart }

        public enum State: Codable, Equatable {
            /// The crates built of how many the last build counted, while it
            /// builds.
            case going(Stage, built: Progress?)
            case done(commit: String)
            /// Whether cargo failed, rather than what comes before it.
            case failed(cargo: Bool, why: String, lines: [String])

            public init(from decoder: Decoder) throws {
                let of = try Fields(decoder)
                switch of.kind {
                case "going": self = .going(try of("stage"), built: try of.ifAny("built"))
                case "done": self = .done(commit: try of("commit"))
                case "failed":
                    self = .failed(cargo: try of("cargo"), why: try of("why"), lines: try of("lines"))
                default: throw of.unknown
                }
            }

            public func encode(to encoder: Encoder) throws {
                switch self {
                case .going(let stage, let built):
                    try encoder.put("going", ("stage", stage), ("built", built))
                case .done(let commit): try encoder.put("done", ("commit", commit))
                case .failed(let cargo, let why, let lines):
                    try encoder.put("failed", ("cargo", cargo), ("why", why), ("lines", lines))
                }
            }
        }

        public struct Step: Codable, Equatable {
            public enum State: String, Codable {
                case toCome = "to_come"
                case going, done, failed
            }
            public let stage: Stage
            public let state: State
            public let detail: String
            public let since: Millis?
        }

        public let started: Millis
        public let head: String?
        public let state: State
        public let steps: [Step]
    }
}
