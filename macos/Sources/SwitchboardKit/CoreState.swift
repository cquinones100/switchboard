import Foundation

/// The parts of the server's state, a pane's screen and what is typed to a
/// pane's program, as the core protocol has them (`Core`).
extension Core {
    /// A part to follow.
    public enum Part: Codable, Hashable {
        case tabs, panes, prompts, prs, tickets, notes, views, notifications, settings, actions, jobs
        case restart
        /// One pane's screen, and the conversation of the Claude in one.
        case grid(PaneId)
        case conversation(PaneId)

        private static let plain: [PartKind: Part] = [
            .tabs: .tabs, .panes: .panes, .prompts: .prompts, .prs: .prs, .tickets: .tickets,
            .notes: .notes, .views: .views, .notifications: .notifications, .settings: .settings,
            .actions: .actions, .jobs: .jobs, .restart: .restart,
        ]

        private enum Name: String, CodingKey { case type, pane }

        public init(from decoder: Decoder) throws {
            let part = try decoder.container(keyedBy: Name.self)
            let kind = try part.decode(PartKind.self, forKey: .type)
            switch kind {
            case .grid: self = .grid(try part.decode(PaneId.self, forKey: .pane))
            case .conversation: self = .conversation(try part.decode(PaneId.self, forKey: .pane))
            default: self = Self.plain[kind]!
            }
        }

        public func encode(to encoder: Encoder) throws {
            var part = encoder.container(keyedBy: Name.self)
            switch self {
            case .grid(let pane):
                try part.encode(PartKind.grid, forKey: .type)
                try part.encode(pane, forKey: .pane)
            case .conversation(let pane):
                try part.encode(PartKind.conversation, forKey: .type)
                try part.encode(pane, forKey: .pane)
            default: try part.encode(Self.plain.first { $0.value == self }!.key, forKey: .type)
            }
        }
    }

    public enum PartKind: String, Codable {
        case tabs, panes, prompts, grid, conversation, prs, tickets, notes, views, notifications
        case settings, actions, jobs, restart
    }

    /// A part whole.
    public enum Holds: Codable, Equatable {
        case tabs(groups: [Group], tabs: [Tab])
        case panes([Pane])
        case prompts([Prompt])
        case grid(Grid)
        case conversation(Conversation)
        case prs([Pr])
        case tickets([Ticket])
        case notes([Note])
        case views([View])
        case notifications([Notification])
        case settings([Setting])
        case actions([Action])
        case jobs([Job])
        case restart(Restart?)

        private enum Name: String, CodingKey {
            case type, groups, tabs, panes, prompts, grid, conversation, prs, tickets, notes, views
            case notifications, settings, actions, jobs, restart
        }

        public init(from decoder: Decoder) throws {
            let of = try decoder.container(keyedBy: Name.self)
            switch try of.decode(PartKind.self, forKey: .type) {
            case .tabs:
                self = .tabs(
                    groups: try of.decode([Group].self, forKey: .groups),
                    tabs: try of.decode([Tab].self, forKey: .tabs))
            case .panes: self = .panes(try of.decode([Pane].self, forKey: .panes))
            case .prompts: self = .prompts(try of.decode([Prompt].self, forKey: .prompts))
            case .grid: self = .grid(try of.decode(Grid.self, forKey: .grid))
            case .conversation:
                self = .conversation(try of.decode(Conversation.self, forKey: .conversation))
            case .prs: self = .prs(try of.decode([Pr].self, forKey: .prs))
            case .tickets: self = .tickets(try of.decode([Ticket].self, forKey: .tickets))
            case .notes: self = .notes(try of.decode([Note].self, forKey: .notes))
            case .views: self = .views(try of.decode([View].self, forKey: .views))
            case .notifications:
                self = .notifications(try of.decode([Notification].self, forKey: .notifications))
            case .settings: self = .settings(try of.decode([Setting].self, forKey: .settings))
            case .actions: self = .actions(try of.decode([Action].self, forKey: .actions))
            case .jobs: self = .jobs(try of.decode([Job].self, forKey: .jobs))
            case .restart: self = .restart(try of.decodeIfPresent(Restart.self, forKey: .restart))
            }
        }

        public func encode(to encoder: Encoder) throws {
            var of = encoder.container(keyedBy: Name.self)
            func put(_ kind: PartKind, _ key: Name, _ value: some Encodable) throws {
                try of.encode(kind, forKey: .type)
                try of.encode(value, forKey: key)
            }
            switch self {
            case .tabs(let groups, let tabs):
                try put(.tabs, .groups, groups)
                try of.encode(tabs, forKey: .tabs)
            case .panes(let panes): try put(.panes, .panes, panes)
            case .prompts(let prompts): try put(.prompts, .prompts, prompts)
            case .grid(let grid): try put(.grid, .grid, grid)
            case .conversation(let said): try put(.conversation, .conversation, said)
            case .prs(let prs): try put(.prs, .prs, prs)
            case .tickets(let tickets): try put(.tickets, .tickets, tickets)
            case .notes(let notes): try put(.notes, .notes, notes)
            case .views(let views): try put(.views, .views, views)
            case .notifications(let told): try put(.notifications, .notifications, told)
            case .settings(let settings): try put(.settings, .settings, settings)
            case .actions(let actions): try put(.actions, .actions, actions)
            case .jobs(let jobs): try put(.jobs, .jobs, jobs)
            case .restart(let restart): try put(.restart, .restart, restart)
            }
        }
    }
}

// MARK: Tabs, panes and prompts

extension Core {
    public struct Group: Codable, Equatable {
        public let key: String
        public let name: String
    }

    public struct Tab: Codable, Equatable, Identifiable {
        public let id: TabId
        public let number: Int
        public let name: String
        public let session: String
        public internal(set) var repository: String?
        /// The directory of its main clone, which tells it from another of
        /// the same name.
        public let repositoryKey: String?
        public internal(set) var group: String
        public internal(set) var place: Int
        public let claude: ClaudeState
        public let since: Millis?
        public let badge: Badge
        public let color: TabColor?
        public let waitsOn: String?
        public let doing: Doing?
        public let says: String
        public let lastTurn: Turn?
        public let seen: Bool
        public let flagged: Bool
        public let reminder: Reminder?
        public let directory: String?
        public let branch: String?
        public let pr: PrId?
        public let ticket: TicketId?
        public let note: NoteId?
        public let panes: [PaneId]
    }

    /// The color a tab wears, as the server keeps it.
    public enum TabColor: Codable, Equatable {
        case gray
        case hue(Int, step: Step, shade: Shade)

        public enum Step: String, Codable { case light, deep }
        public enum Shade: String, Codable { case soft, vivid }

        private enum Name: String, CodingKey { case type, hue, step, shade }

        public init(from decoder: Decoder) throws {
            let of = try decoder.container(keyedBy: Name.self)
            switch try of.decode(String.self, forKey: .type) {
            case "gray": self = .gray
            case "hue":
                self = .hue(
                    try of.decode(Int.self, forKey: .hue), step: try of.decode(Step.self, forKey: .step),
                    shade: try of.decode(Shade.self, forKey: .shade))
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .type, in: of, debugDescription: "no such color")
            }
        }

        public func encode(to encoder: Encoder) throws {
            var of = encoder.container(keyedBy: Name.self)
            switch self {
            case .gray: try of.encode("gray", forKey: .type)
            case .hue(let hue, let step, let shade):
                try of.encode("hue", forKey: .type)
                try of.encode(hue, forKey: .hue)
                try of.encode(step, forKey: .step)
                try of.encode(shade, forKey: .shade)
            }
        }
    }

    public enum ClaudeState: String, Codable { case waiting, done, working, background, idle }

    public enum Badge: String, Codable, CaseIterable {
        case waiting, done, working, background, review, ci, queue, deploy, scheduled, monitor, idle
        case queued, merged, landing, failing, flagged, later, reminder, slot
    }

    public struct Doing: Codable, Equatable {
        public let tool: String
        public let argument: String
        public let since: Millis
    }

    public struct Turn: Codable, Equatable {
        public let prompt: String
        /// None until Claude has replied.
        public let reply: String?
        public let at: Millis
    }

    public struct Reminder: Codable, Equatable {
        public let at: Millis
        public let note: String
        public let due: Bool
    }

    public struct Pane: Codable, Equatable, Identifiable {
        public let id: PaneId
        public let tab: TabId
        public let program: String
        public let directory: String?
        public let runsClaude: Bool
        public let address: String?
        public let prompt: PromptId?
        public let page: String?
        public let shown: [Shown]
        public let commands: [Choice]
        public let canStop: Bool
        public let asksUnread: Bool
    }

    public struct Shown: Codable, Equatable {
        public let at: Millis
        public let pictures: [Picture]
        public let beforeAfter: Bool
    }

    public struct Picture: Codable, Equatable {
        public let id: PictureId
        public let title: String
    }

    public struct Prompt: Codable, Equatable, Identifiable {
        public let id: PromptId
        public let pane: PaneId
        public let beforeSession: Bool
        public let question: String
        public let options: [PromptOption]
        public let on: PromptPlace?
        public let several: Bool
        /// Whether part of it is seen only in its pane: an option's preview,
        /// or the start of a question too long to be read whole.
        public let moreInPane: Bool
        public let words: Int?
        public let steps: [Step]
        public let showing: Int?
        public let answers: [Given]
    }

    public struct PromptOption: Codable, Equatable {
        public let number: Int
        public let words: String
        public let detail: String
        public let ticked: Bool?
    }

    public enum PromptPlace: Codable, Equatable {
        case option(Int)
        case submit

        private enum Name: String, CodingKey { case type, number }

        public init(from decoder: Decoder) throws {
            let of = try decoder.container(keyedBy: Name.self)
            switch try of.decode(String.self, forKey: .type) {
            case "option": self = .option(try of.decode(Int.self, forKey: .number))
            case "submit": self = .submit
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .type, in: of, debugDescription: "no such place")
            }
        }

        public func encode(to encoder: Encoder) throws {
            var of = encoder.container(keyedBy: Name.self)
            switch self {
            case .option(let number):
                try of.encode("option", forKey: .type)
                try of.encode(number, forKey: .number)
            case .submit: try of.encode("submit", forKey: .type)
            }
        }
    }

    public struct Step: Codable, Equatable {
        public let name: String
        public let answered: Bool
        public let submits: Bool
    }

    public struct Given: Codable, Equatable {
        public let question: String
        public let answer: String?
        public let step: Int?
    }

    public struct Conversation: Codable, Equatable {
        public let pane: PaneId
        public let id: String
        public let file: String?
        public let messages: [Said]
        public let from: UInt64
        public let earlier: Bool
        /// Whether it holds the pictures its Claude showed.
        public let showsPictures: Bool
    }

    public struct Said: Codable, Equatable {
        public let place: UInt64
        public let who: Who
        public let text: String
        public let pictures: [Picture]
        public let at: Millis?
        public let queued: Bool
    }

    public struct Who: Codable, Equatable {
        public enum Kind: String, Codable { case you, tab, claude, tool, error, showed, task, report }
        public let type: Kind
        /// Another tab's Claude's, the tab none once closed.
        public let tab: TabId?
        public let name: String?
    }
}

// MARK: PRs, tickets and notes

extension Core {
    public struct Read: Codable, Equatable {
        public var at: Millis?
        public let reading: Bool
        public let failed: String?
    }

    public struct Pr: Codable, Equatable, Identifiable {
        public let id: PrId
        public let title: String
        public let url: String
        public let line: String
        public let state: PrState?
        public let inMergeQueue: Bool
        public let review: Review?
        public let checks: CheckCounts
        public var read: Read
    }

    public enum PrState: String, Codable { case draft, open, merged, closed }
    public enum Review: String, Codable {
        case needed, approved
        case changesAsked = "changes_asked"
    }

    public struct CheckCounts: Codable, Equatable {
        public let passed: Int
        public let failed: Int
        public let running: Int
    }

    public struct WholePr: Codable, Equatable {
        public var pr: Pr
        public let checks: [Check]
        public let text: String?
        /// None until it has been read whole.
        public let about: PrAbout?
    }

    public struct Check: Codable, Equatable {
        public let name: String
        public let state: CheckState
        /// None where nothing says which are.
        public let required: Bool?
        /// How long it ran, once it has ended.
        public let took: Millis?
    }

    public enum CheckState: String, Codable { case passed, failed, running }

    public struct Ticket: Codable, Equatable, Identifiable {
        public let id: TicketId
        public let title: String
        public let url: String?
        public let line: String
        public let state: TicketState?
        public var read: Read
    }

    public enum TicketState: String, Codable { case open, working, done, dropped }

    public struct WholeTicket: Codable, Equatable {
        public var ticket: Ticket
        public let text: String?
        /// None until it has been read whole.
        public let about: TicketAbout?
    }

    public struct Note: Codable, Equatable, Identifiable {
        public let id: NoteId
        public let title: String
        public let line: String
        public let state: NoteState
        public let read: Read
    }

    public enum NoteState: String, Codable {
        case open, done
        case noChecklist = "no_checklist"
    }

    public struct WholeNote: Codable, Equatable {
        public let note: Note
        public let text: String

        /// A plan's words under its title, as the terminal has them
        /// (`plan_body`, src/tickets/notes.rs): without its heading and the
        /// `Item:` line after it.
        public var plan: String {
            var lines = text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)[...]
            func skipBlank() { lines = lines.drop { $0.allSatisfy(\.isWhitespace) } }
            skipBlank()
            if lines.first?.hasPrefix("# ") == true { lines.removeFirst() }
            skipBlank()
            if lines.first?.hasPrefix("Item:") == true { lines.removeFirst() }
            skipBlank()
            return lines.joined(separator: "\n")
        }
    }
}

// MARK: Mission control's views

extension Core {
    public struct View: Codable, Equatable, Identifiable {
        public let id: ViewId
        /// The heading it is listed under.
        public let heading: String
        public let title: String
        public let line: String
        /// What keeps it from all it could show, said under its header.
        public let note: String?
        public let needsYou: Int
        public let state: ItemState
        public let groups: [ItemGroup]
        public let offers: [Offer]
        public let standing: Standing
        /// When what it lists was last looked up, for the CI and the PRs view
        /// while its last look answered.
        public let readAt: Millis?
        public let holds: ViewHolds?
    }

    public struct Standing: Codable, Equatable {
        public enum Kind: String, Codable {
            case loading, loaded, empty, failed
            case needsSetup = "needs_setup"
        }
        public let type: Kind
        public let words: String?
        /// A failed view's words for having had none.
        public let empty: String?
    }

    public struct ItemGroup: Codable, Equatable {
        public let title: String
        /// What it is listed under with others, as Settings' categories are.
        public let heading: String?
        /// The item it is itself, for one acted on as an item of the view is.
        public let item: ItemId?
        /// Folded to its heading. Its items are here all the same, which a
        /// filter looks through.
        public let isFolded: Bool
        public let items: [Item]
    }

    public struct Item: Codable, Equatable, Identifiable {
        public let id: ItemId
        public let title: String
        public let detail: String
        public let time: Millis?
        public let state: ItemState
        /// The tab it leads to (a reminder's).
        public let tab: TabId?
        /// The PR or the ticket it is about, which `Wanted` asks for whole.
        public let pr: PrId?
        public let ticket: TicketId?
        /// Words a filter finds it by beside its title and detail.
        public let searchText: String
        /// The sub-heading it is under in a long group split by channel,
        /// repository or routine.
        public let part: String?
        /// What became of a notification, while their history is kept.
        public let notice: Notice?
        /// The run of CI it is.
        public let run: CiRun?
        /// The routine it is, in the Routines view.
        public let routine: Routine?
        /// What a notification of the Inbox tells of its ticket.
        public let news: News?
        /// The option it is, in the Settings view.
        public let option: SettingOption?
        /// What the tab it is uses, in the Resources view.
        public let resources: TabResources?
        /// The command it is, at a slot of the queue for heavy work or
        /// waiting for one, whose kind is its group's title.
        public let slot: SlotUse?
        /// How autopilot's work on it goes, for one of its items.
        public let work: Work?
        /// The key it is, in the Keys view.
        public let key: BoundKey?
        /// Where one of the PRs view's stands on its board.
        public let board: BoardPr?
        /// What a row of the Reopen view brings back.
        public let reopens: Reopens?
        /// The work it is, in the Work map.
        public let mapped: MapWork?
        /// The thread, message or reminder it is, in the Slack view.
        public let slack: SlackRow?
        /// Where one of the Tickets view's stands.
        public let stands: TicketStands?
        public let offers: [Offer]
    }

    /// A key and what it is bound to, which its item's title says.
    public struct BoundKey: Codable, Equatable {
        /// As a terminal's view writes it ("M-j", "M-b d", "J K").
        public let keys: String
        /// More on what it does.
        public let about: String
        public let tags: [String]
        /// A command's first tag, or the app whose own key it is.
        public let part: String
        public let section: KeySection
        /// The letters and digits it is pressed as with Alt, in capitals.
        public let letters: [String]
        /// Whether `keys.json` binds it.
        public let yours: Bool
        /// How often it was pressed this week, none while that isn't counted.
        public let pressed: Int?
        /// What alone takes it ("the sidebar"), so it can't be pressed from
        /// here.
        public let only: String?
    }

    public enum KeySection: String, Codable { case workspace, apps, palette }

    /// One of your PRs on the PRs view's board.
    public struct BoardPr: Codable, Equatable {
        public let column: PrColumn
        /// Those asked to review it who are still to.
        public let asked: [String]
        public let approvedBy: [String]
        /// Where it is in its merge queue ("train 1a2b", "GitHub's, 3rd").
        public let landing: String?
        public let mergedBy: MergedBy?
    }

    /// The PRs view's columns, in order; `merged` holds those of this week.
    public enum PrColumn: String, Codable {
        case draft, approved, landing, merged
        case inReview = "in_review"
        case changesAsked = "changes_asked"
    }

    public struct MergedBy: Codable, Equatable {
        public let name: String
        /// Whether that is you.
        public let you: Bool
    }

    /// A worktree and the tab in it, a second tab in one, or a tab in none.
    public struct MapWork: Codable, Equatable {
        /// Its repository's key.
        public let repository: String
        public let worktree: String?
        /// Its branch, or its directory's name.
        public let branch: String
        public let place: String
        /// None until it was the chosen item.
        public let counts: BranchCounts?
        public let pr: WorkPr?
        public let ticket: String?
        public let prompt: String
        public let usedAt: Millis?
        /// Whether its PR has merged and no tab is in it.
        public let merged: Bool
    }

    public struct BranchCounts: Codable, Equatable {
        public let ahead: Int?
        /// None with no upstream.
        public let toPush: Int?
    }

    public struct WorkPr: Codable, Equatable {
        public let number: Int
        public let words: String
        public let state: ItemState
    }

    public struct WorkRepository: Codable, Equatable {
        public let key: String
        public let name: String
        /// None for the tabs in no repository.
        public let place: String?
        public let lands: String?
    }

    /// What someone did on a ticket that you haven't read of yet.
    public struct News: Codable, Equatable {
        public let by: String
        public let did: Did
        /// The start of what they wrote.
        public let said: String?
        /// That comment, by its id in the ticket read whole.
        public let comment: String?
        /// The newest commit on a default branch that names the ticket.
        public let landed: LandedCommit?
    }

    public enum Did: String, Codable { case assigned, commented, mentioned }

    public struct LandedCommit: Codable, Equatable {
        public let hash: String
        public let subject: String
        public let at: Millis
        public let files: [String]
    }

    /// CPU is in percent of one core, and memory in bytes.
    public struct TabResources: Codable, Equatable {
        public let tab: TabId
        public let cpu: Double
        public let memory: Int
        /// Whether it uses so much that it needs you.
        public let cpuHeavy: Bool
        public let memoryHeavy: Bool
        /// The heaviest first.
        public let processes: [Process]
        public let history: UsageHistory
    }

    public struct Process: Codable, Equatable {
        public let pid: Int
        public let name: String
        /// What it was started as.
        public let command: String
        public let cpu: Double
        public let memory: Int
        public let cpuHeavy: Bool
        public let memoryHeavy: Bool
    }

    /// The last two minutes, the oldest first.
    public struct UsageHistory: Codable, Equatable {
        /// How many readings two minutes are.
        public static let most = 40
        public let cpu: [Double]
        public let memory: [Int]
    }

    public struct ProcessDetail: Codable, Equatable {
        public let pid: Int
        public let started: Millis?
        public let directory: String?
        public let parent: ParentProcess?
        public let history: UsageHistory
    }

    public struct ParentProcess: Codable, Equatable {
        public let pid: Int
        public let name: String
    }

    public struct SlotUse: Codable, Equatable {
        public let tab: TabId
        public let command: String
        /// Its place among those waiting, none for one holding a slot.
        public let place: Int?
        public let since: Millis
    }

    /// A row of the Slack view: a thread, or a message or reminder in none.
    public struct SlackRow: Codable, Equatable {
        public let section: SlackSection
        /// The conversation it is in, as Slack names it.
        public let place: String
        /// Who started it, and what they wrote first.
        public let by: SlackPerson
        public let text: String
        /// When it started, for one that did before what the view lists.
        public let started: Millis?
        public let people: [SlackPerson]
        public let replies: Int
        /// How many of its messages are new to you.
        public let new: Int
        /// You wrote it.
        public let mine: Bool
        /// You wrote after it.
        public let answered: Bool
        /// The reaction to your message that brought it.
        public let reaction: SlackReaction?
        /// Why it couldn't be marked read in Slack.
        public let markFailed: String?
        /// Once this changes there is more of its thread to ask for.
        public let threadAt: Millis?
    }

    public struct SlackSection: Codable, Equatable {
        public enum Kind: String, Codable { case mentions, threads, reminders, direct, channel }
        public let id: String
        public let kind: Kind
        /// A channel's has no `#`.
        public let title: String
        /// Whose direct messages they are.
        public let person: SlackPerson?
    }

    public struct SlackPerson: Codable, Equatable {
        public let name: String
        /// Their photo, once it has been read.
        public let photo: PictureId?
    }

    public struct SlackReaction: Codable, Equatable {
        public let by: String
        public let emoji: String
    }

    /// The messages of a row of the Slack view, and what they name of your
    /// work.
    public struct SlackThread: Codable, Equatable {
        public let item: ItemId
        /// The conversation it is in, as Slack names it.
        public let place: String
        public let replies: Int
        /// The oldest first.
        public let messages: [SlackMessage]
        /// Whether the rest of it is still to be read.
        public let reading: Bool
        /// Whether these are the thread's own, as last read.
        public let kept: Bool
        public let failed: String?
        public let tickets: [SlackTicket]
        public let events: [SlackEvent]
    }

    public struct SlackMessage: Codable, Equatable {
        public let by: SlackPerson
        public let at: Millis
        public let text: String
        /// A reply that is new to you.
        public let new: Bool
        public let reactions: [SlackReactions]
        public let files: [SlackFile]
    }

    public struct SlackReactions: Codable, Equatable {
        public let emoji: String
        public let count: Int
        /// You are one of them.
        public let mine: Bool
    }

    public struct SlackFile: Codable, Equatable {
        /// What `play-media` is given to show it.
        public let id: String
        public let name: String
        public let isVideo: Bool
        /// It has been read, so it can be shown.
        public let kept: Bool
        /// The picture, or a video's first frame, once it has been read.
        public let picture: PictureId?
        public let failed: String?
    }

    public struct SlackTicket: Codable, Equatable {
        public let name: String
        /// Empty when it isn't known, as its state is.
        public let title: String
        public let state: String
        /// The tab on it.
        public let tab: TabId?
    }

    public struct SlackEvent: Codable, Equatable {
        public let title: String
        /// None for one that lasts all day, as its end is.
        public let starts: Millis?
        public let ends: Millis?
    }

    /// The checks of a PR, or of a merge queue's train.
    public struct CiRun: Codable, Equatable {
        /// `owner/repo`.
        public let repository: String
        public let branch: String
        /// Several for a train.
        public let prs: [Int]
        /// None for a train, whose item's detail says where it is.
        public let checks: CheckCounts?
        /// In seconds, once none of its checks runs.
        public let took: Int?
        /// While any runs.
        public let since: Millis?
        /// Where it is in a merge queue.
        public let landing: String?
        public let failed: [FailedCheck]
    }

    public struct FailedCheck: Codable, Equatable {
        public let id: String
        public let name: String
        public let url: String?
        /// Its GitHub Actions job.
        public let job: String?
        /// In seconds.
        public let took: Int?
        /// The line of its log that says why.
        public let why: String?
    }

    /// The step of a failed check's log that failed, or the end of a log with
    /// no steps.
    public struct CheckLog: Codable, Equatable {
        public let item: ItemId
        public let check: String
        /// What the step runs.
        public let step: String
        /// Its first line's number in the whole log.
        public let first: Int
        public let lines: [String]
        /// Which of the lines says why, from 0.
        public let whyAt: Int?
    }

    /// An option as the Settings view lists it: one of Switchboard's settings,
    /// a setting in a file of your own, or how a repository lands.
    public struct SettingOption: Codable, Equatable {
        public let control: SettingControl
        /// Its value in words.
        public let value: String
        /// Whether that differs from its default, which only Switchboard's
        /// own settings have.
        public let changed: Bool
        /// The file of your own it is in.
        public let file: String?
    }

    /// How an option is changed: turned on or off, chosen from a list, typed
    /// in, or its whole file opened in an editor.
    public enum SettingControl: Codable, Equatable {
        case onOff(Bool)
        case menu, field, file

        private enum Name: String, CodingKey { case type, on }

        public init(from decoder: Decoder) throws {
            let of = try decoder.container(keyedBy: Name.self)
            switch try of.decode(String.self, forKey: .type) {
            case "switch": self = .onOff(try of.decode(Bool.self, forKey: .on))
            case "menu": self = .menu
            case "field": self = .field
            case "file": self = .file
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .type, in: of, debugDescription: "no such control")
            }
        }

        public func encode(to encoder: Encoder) throws {
            var of = encoder.container(keyedBy: Name.self)
            switch self {
            case .onOff(let on):
                try of.encode("switch", forKey: .type)
                try of.encode(on, forKey: .on)
            case .menu: try of.encode("menu", forKey: .type)
            case .field: try of.encode("field", forKey: .type)
            case .file: try of.encode("file", forKey: .type)
            }
        }
    }

    /// A prompt of yours run on a schedule. When it runs next is its item's
    /// time.
    public struct Routine: Codable, Equatable {
        public enum Going: String, Codable { case waiting, running }
        /// When it runs, in words.
        public let schedule: String
        /// Whether it runs again and again, rather than once.
        public let repeats: Bool
        public let paused: Bool
        public let going: Going?
        public let directory: String
        public let prompt: String
        /// The tools a run may use.
        public let tools: [String]
        /// Its latest runs, the newest first.
        public let runs: [RoutineRun]
        /// This week's runs, a list a day from Monday to Sunday.
        public let week: [[RoutineRuns]]
        /// What Claude replied in the last run that wasn't skipped.
        public let output: String?
    }

    public struct RoutineRun: Codable, Equatable {
        public let at: Millis
        public let outcome: RoutineOutcome
        /// The reply's first line, or why it failed or didn't run.
        public let words: String
        public let seconds: Int
        /// In dollars.
        public let spent: Double
    }

    /// A day's runs that went one way.
    public struct RoutineRuns: Codable, Equatable {
        public let outcome: RoutineOutcome
        public let count: Int
    }

    public enum RoutineOutcome: String, Codable { case ran, late, skipped, failed }

    /// Where a ticket of yours stands, and who and what is on it.
    public struct TicketStands: Codable, Equatable {
        public let column: TicketColumn
        /// Its state in its own service's words ("In Review").
        public let status: String
        public let priority: TicketPriority?
        public let assignee: String?
        /// The tab working on it.
        public let tab: TabId?
        /// With no tab on it, the PR whose branch names it.
        public let pr: PrId?
        /// When anything of it last changed in its service.
        public let updatedAt: Millis?
    }

    public enum TicketColumn: String, Codable {
        case todo, done, closed
        case inProgress = "in_progress"
        case inReview = "in_review"
    }

    public enum TicketPriority: String, Codable { case urgent, high, medium, low }

    /// A notification whole, as the view it came from shows it.
    public struct WholeNotice: Codable, Equatable {
        public let item: ItemId
        /// Where it happened, else its title.
        public let place: String
        /// The title of the view that lists what it is about.
        public let view: String?
        /// Its own words, empty for one with a thread.
        public let text: String
        /// Why a Slack message is among yours.
        public let why: String
        public let thread: SlackThread?
        /// Whether more of its thread is being read.
        public let reading: Bool
        /// The tickets it names, but for those its thread has.
        public let tickets: [SlackTicket]
        public let offers: [Offer]
    }

    public struct Notice: Codable, Equatable {
        public enum InSidebar: String, Codable { case shown, dismissed, read, older }
        public let sidebar: InSidebar
        /// What it led to ("you went to tab 5").
        public let ledTo: String?
    }

    public struct Work: Codable, Equatable {
        /// The item's words, without the issue they start with.
        public let title: String
        /// The open tab working it.
        public let tab: TabId?
        /// Its place in line, from 1, before a tab has it.
        public let place: Int?
        /// An issue's, 1 the highest.
        public let priority: Int?
        /// Where it is, in words.
        public let says: String
        /// The stages it has been through, once a tab has it.
        public let progress: Progress?
        public let failed: Bool
        /// When its tab opened, and when it landed.
        public let started: Millis?
        public let ended: Millis?
        /// The way its repository lands, while it is landing.
        public let landsBy: String?
        /// The open items it waits on.
        public let after: [Blocker]
        /// The web page of its issue or ticket, while the browser view is on.
        public let page: String?
        public let plan: NoteId?
        /// Differs once the plan's text does.
        public let planEdition: String?
        /// Why there is no plan to show, for one with none.
        public let noPlan: String?
    }

    /// An open item another one waits on.
    public struct Blocker: Codable, Equatable {
        public let title: String
        public let tab: TabId?
        public let plan: NoteId?
    }

    /// A closed tab, a past session or a worktree no tab has open, whose item's
    /// time is when it closed or was last used.
    public struct Reopens: Codable, Equatable {
        public enum Kind: String, Codable {
            case tab, session, worktree
            case mergedWorktree = "merged_worktree"
            /// The line over the merged ones, which acts on them all.
            case mergedWorktrees = "merged_worktrees"
        }
        public let kind: Kind
        /// Where it worked, the home as `~`.
        public let directory: String
        public let branch: String?
        /// Its Claude's last prompt.
        public let prompt: String?
        /// What became of its work, or where a worktree's stands.
        public let outcome: String?
        public let opened: Millis?
        public let turns: Int?
        /// "a tab in ~/web, …", empty for the line over the merged worktrees.
        public let bringsBack: String
        /// Whether its last screen was kept (`Wanted.lastScreen`).
        public let hasScreen: Bool
    }

    public enum ItemState: String, Codable {
        case working, landing, passed, failed, idle
        case needsYou = "needs_you"
    }

    public enum ViewHolds: Codable, Equatable {
        case usage(Usage)
        case autopilot(AutopilotRun?)
        case landing([LandingRepository])
        /// The whole computer, none until it has been read, and the queue for
        /// heavy work's slots.
        case resources(Computer?, slots: [Slots])
        /// How often each letter and digit was pressed with Alt this week,
        /// none while that isn't counted.
        case keys(week: [String: Int]?)
        case calendar(CalendarDays)
        case workMap([WorkRepository])

        private enum Name: String, CodingKey { case type, run, repositories, computer, slots, week }

        public init(from decoder: Decoder) throws {
            let of = try decoder.container(keyedBy: Name.self)
            switch try of.decode(String.self, forKey: .type) {
            case "usage": self = .usage(try Usage(from: decoder))
            case "autopilot":
                self = .autopilot(try of.decodeIfPresent(AutopilotRun.self, forKey: .run))
            case "landing":
                self = .landing(try of.decode([LandingRepository].self, forKey: .repositories))
            case "resources":
                self = .resources(
                    try of.decodeIfPresent(Computer.self, forKey: .computer),
                    slots: try of.decode([Slots].self, forKey: .slots))
            case "keys": self = .keys(week: try of.decodeIfPresent([String: Int].self, forKey: .week))
            case "calendar": self = .calendar(try CalendarDays(from: decoder))
            case "work_map":
                self = .workMap(try of.decode([WorkRepository].self, forKey: .repositories))
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .type, in: of, debugDescription: "holds no such thing")
            }
        }

        public func encode(to encoder: Encoder) throws {
            if case .usage(let usage) = self { try usage.encode(to: encoder) }
            if case .calendar(let calendar) = self { try calendar.encode(to: encoder) }
            var of = encoder.container(keyedBy: Name.self)
            switch self {
            case .usage: try of.encode("usage", forKey: .type)
            case .autopilot(let run):
                try of.encode("autopilot", forKey: .type)
                try of.encodeIfPresent(run, forKey: .run)
            case .landing(let repositories):
                try of.encode("landing", forKey: .type)
                try of.encode(repositories, forKey: .repositories)
            case .resources(let computer, let slots):
                try of.encode("resources", forKey: .type)
                try of.encodeIfPresent(computer, forKey: .computer)
                try of.encode(slots, forKey: .slots)
            case .keys(let week):
                try of.encode("keys", forKey: .type)
                try of.encodeIfPresent(week, forKey: .week)
            case .calendar: try of.encode("calendar", forKey: .type)
            case .workMap(let repositories):
                try of.encode("work_map", forKey: .type)
                try of.encode(repositories, forKey: .repositories)
            }
        }
    }

    public struct Computer: Codable, Equatable {
        /// In percent of all its cores, as in its history.
        public let cpu: Double?
        public let cores: Int
        public let memoryUsed: Int
        public let memoryTotal: Int
        public let history: UsageHistory
        /// Switchboard's own, in percent of one core.
        public let ownCpu: Double
        public let ownMemory: Int
    }

    /// One kind of slot for heavy work.
    public struct Slots: Codable, Equatable {
        public let name: String
        public let cap: Int
        public let held: Int
    }

    /// What lands in a repository one way.
    public struct LandingRepository: Codable, Equatable {
        public let name: String
        public let way: String
        /// What stops it, and how its full tests went.
        public let note: String?
        public let trains: [Train]
    }

    /// PRs that land together, or that stand alike.
    public struct Train: Codable, Equatable {
        public let name: String
        public let state: ItemState
        public let checks: CheckCounts?
        /// When its CI started, or it merged.
        public let since: Millis?
        /// The train it is built on top of.
        public let on: String?
        public let items: [LandingItem]
    }

    public struct LandingItem: Codable, Equatable {
        public let item: ItemId
        public let title: String
        public let number: Int?
        public let place: Int?
        public let tab: TabId?
        public let author: String?
        public let waitsOn: String
        public let stands: String
        public let says: String
        public let steps: [LandingStep]
    }

    public struct LandingStep: Codable, Equatable {
        public let name: String
        public let state: StepState
        public let line: String
        public let at: Millis?
    }

    public enum StepState: String, Codable {
        case done, now, failed
        case needsYou = "needs_you"
        case toCome = "to_come"
    }

    public struct Usage: Codable, Equatable {
        public let limits: [Limit]
        public let spentToday: Double
        public let spentThisWeek: Double
        public let tabs: [Spender]
        public let charts: UsageCharts?
    }

    public struct UsageCharts: Codable, Equatable {
        /// Today, a step a quarter hour.
        public let today: UsageSpan
        /// The last seven days, a step a day.
        public let week: UsageSpan
    }

    public struct UsageSpan: Codable, Equatable {
        public let spent: Double
        /// When each step starts.
        public let steps: [Millis]
        /// Those that spent in it, the most first.
        public let tabs: [TabUse]
        /// Those that spent in it, the most first, then the open ones that
        /// didn't. A tab's steps are its sessions'.
        public let sessions: [SessionUse]
        /// None while requests aren't counted.
        public let requests: Requests?
    }

    public struct TabUse: Codable, Equatable {
        public let id: ItemId
        /// None once it has closed.
        public let tab: TabId?
        public let number: Int?
        public let name: String
        public let spent: Double
        /// When it first spent in the span, and its dollars an hour since.
        public let since: Millis?
        public let rate: Double?
    }

    public struct SessionUse: Codable, Equatable {
        public let id: ItemId
        public let title: String
        /// The `TabUse` it ran in.
        public let ranIn: ItemId
        public let tab: TabId?
        public let tabName: String
        public let spent: Double
        public let since: Millis?
        public let rate: Double?
        /// The prompts you gave it over its whole life.
        public let turns: Int?
        public let models: [ModelUse]
        /// How full an open one's context is, in percent.
        public let context: Double?
        public let steps: [StepSpent]
    }

    public struct ModelUse: Codable, Equatable {
        public let name: String
        public let spent: Double
    }

    public struct StepSpent: Codable, Equatable {
        /// Its place in the span's steps.
        public let step: Int
        public let spent: Double
    }

    /// The requests made to services outside the computer.
    public struct Requests: Codable, Equatable {
        /// When each step of theirs starts: an hour of today, or a day.
        public let steps: [Millis]
        /// The busiest first.
        public let services: [ServiceUse]
    }

    public struct ServiceUse: Codable, Equatable {
        public let id: ItemId
        public let name: String
        public let count: Int
        public let protocols: [Counted]
        /// What made the requests.
        public let sources: [Counted]
        public let steps: [Int]
    }

    public struct Counted: Codable, Equatable {
        public let name: String
        public let count: Int
    }

    public struct Limit: Codable, Equatable {
        public let key: String
        public let name: String
        public let used: Double
        public let resetsAt: Millis?
        public let pace: Double?
        public let state: LimitState
    }

    public enum LimitState: String, Codable { case fine, near, reached }

    public struct Spender: Codable, Equatable {
        public let tab: TabId?
        public let number: Int?
        public let name: String
        public let spent: Double
    }

    public struct AutopilotRun: Codable, Equatable {
        public let note: String
        public let paused: Bool
        public let pausedAt: Millis?
        public let away: Bool
        public let held: String?
        public let said: String
        public let tabsAtOnce: Int
        public let spent: Double
        public let spendLimit: Double?
        public let weekly: WeeklyLimit?
        public let doneBy: String
        public let landedToday: Int
        public let tabs: [AutopilotTab]

        /// Why it opens nothing now and what it last said, whole.
        public var stops: [String] {
            let state = paused ? "Paused by you" : away ? "Paused while you're away" : nil
            return [state, held.map(AutopilotBoard.sentence), said.isEmpty ? nil : AutopilotBoard.sentence(said)]
                .compactMap { $0 }
        }
    }

    public struct WeeklyLimit: Codable, Equatable {
        public let limit: Double
        public let used: Double
        public let resetsAt: Millis
    }

    public struct AutopilotTab: Codable, Equatable {
        public let tab: TabId
        public let group: String
        public let started: Millis?
    }
}

// MARK: Notifications and settings

extension Core {
    public struct Notification: Codable, Equatable, Identifiable {
        public let id: NotificationId
        public let title: String
        public let text: String
        public let at: Millis
        public let tab: TabId?
        public let asks: NotificationAsk?
        public let read: Bool
    }

    public struct NotificationAsk: Codable, Equatable {
        public let pane: PaneId
        public let prompt: PromptId?
        public let answers: [Choice]
    }

    public struct Setting: Codable, Equatable {
        public let name: String
        public let category: String
        public let words: String
        public let detail: String
        public let kind: SettingKind
        public let choices: [Choice]
        public let value: SettingValue
        public let scope: SettingScope
    }

    public enum SettingKind: String, Codable {
        case words
        case onOff = "on_off"
        case oneOf = "one_of"
    }

    public enum SettingValue: Codable, Equatable {
        case on(Bool)
        case text(String)

        public init(from decoder: Decoder) throws {
            let value = try decoder.singleValueContainer()
            if let on = try? value.decode(Bool.self) {
                self = .on(on)
            } else {
                self = .text(try value.decode(String.self))
            }
        }

        public func encode(to encoder: Encoder) throws {
            var value = encoder.singleValueContainer()
            switch self {
            case .on(let on): try value.encode(on)
            case .text(let text): try value.encode(text)
            }
        }
    }

    public enum SettingScope: String, Codable {
        case everywhere
        case thisComputer = "this_computer"
    }
}

// MARK: A pane's screen

extension Core {
    public struct Grid: Codable, Equatable {
        public let pane: PaneId
        public let cols: Int
        public let rows: Int
        public let lines: [Row]
        public let cursor: Cursor?
        public let pictures: [Placed]
        public let takesMouse: Bool
        public let wheelAsArrows: Bool
        public let history: Int
    }

    public struct GridChange: Codable, Equatable {
        public let pane: PaneId
        public let lines: [Row]
        public let cursor: Cursor?
        public let pictures: [Placed]
        public let takesMouse: Bool
        public let wheelAsArrows: Bool
        public let history: Int
    }

    public struct Row: Codable, Equatable {
        public let row: Int
        public let runs: [Cells]
        public let wraps: Bool
    }

    /// Cells side by side that look alike (`grid::Run`).
    public struct Cells: Codable, Equatable {
        public let col: Int
        public let cells: [String]
        public let foreground: Color
        public let background: Color
        public let styles: [Style]
        public let link: String?
    }

    /// The app's own, one of the terminal's 256, or red, green and blue.
    public enum Color: Codable, Equatable {
        case standard
        case index(UInt8)
        case rgb([UInt8])

        public init(from decoder: Decoder) throws {
            let value = try decoder.singleValueContainer()
            if value.decodeNil() {
                self = .standard
            } else if let index = try? value.decode(UInt8.self) {
                self = .index(index)
            } else {
                self = .rgb(try value.decode([UInt8].self))
            }
        }

        public func encode(to encoder: Encoder) throws {
            var value = encoder.singleValueContainer()
            switch self {
            case .standard: try value.encodeNil()
            case .index(let index): try value.encode(index)
            case .rgb(let parts): try value.encode(parts)
            }
        }
    }

    public enum Style: String, Codable {
        case bold, dim, italic, underlined, blinking, reversed, hidden
        case crossedOut = "crossed_out"
    }

    public struct Cursor: Codable, Equatable {
        public enum Shape: String, Codable {
            case standard = "default"
            case block, underline, bar
        }
        public let col: Int
        public let row: Int
        public let shape: Shape
        public let blinks: Bool
    }

    public struct Placed: Codable, Equatable {
        public let picture: PictureId
        public let col: Int
        public let row: Int
        public let cols: Int
        public let rows: Int
        public let fromCol: Int
        public let fromRow: Int
        public let ofCols: Int
        public let ofRows: Int
        public let stretched: Bool
    }
}

// MARK: What is typed to a pane's program

extension Core {
    public enum Input: Codable, Equatable {
        case key(KeyCode, held: Held)
        case paste(String)
        case mouse(Mouse)

        private enum Name: String, CodingKey { case type, code, held, text }

        public init(from decoder: Decoder) throws {
            let of = try decoder.container(keyedBy: Name.self)
            switch try of.decode(String.self, forKey: .type) {
            case "key":
                self = .key(
                    try of.decode(KeyCode.self, forKey: .code),
                    held: try of.decode(Held.self, forKey: .held))
            case "paste": self = .paste(try of.decode(String.self, forKey: .text))
            case "mouse": self = .mouse(try Mouse(from: decoder))
            default:
                throw DecodingError.dataCorruptedError(
                    forKey: .type, in: of, debugDescription: "no such input")
            }
        }

        public func encode(to encoder: Encoder) throws {
            if case .mouse(let mouse) = self { try mouse.encode(to: encoder) }
            var of = encoder.container(keyedBy: Name.self)
            switch self {
            case .key(let code, let held):
                try of.encode("key", forKey: .type)
                try of.encode(code, forKey: .code)
                try of.encode(held, forKey: .held)
            case .paste(let text):
                try of.encode("paste", forKey: .type)
                try of.encode(text, forKey: .text)
            case .mouse: try of.encode("mouse", forKey: .type)
            }
        }
    }

    public struct Held: Codable, Equatable {
        public let shift: Bool
        public let alt: Bool
        public let ctrl: Bool
    }

    public enum KeyCode: Codable, Equatable {
        case char(String)
        case f(Int)
        /// One with a name: `enter`, `back_tab`, `left`.
        case named(String)

        private enum Name: String, CodingKey { case char, f }

        public init(from decoder: Decoder) throws {
            if let name = try? decoder.singleValueContainer().decode(String.self) {
                self = .named(name)
                return
            }
            let of = try decoder.container(keyedBy: Name.self)
            if let number = try of.decodeIfPresent(Int.self, forKey: .f) {
                self = .f(number)
            } else {
                self = .char(try of.decode(String.self, forKey: .char))
            }
        }

        public func encode(to encoder: Encoder) throws {
            switch self {
            case .named(let name):
                var plain = encoder.singleValueContainer()
                try plain.encode(name)
            case .char(let char):
                var of = encoder.container(keyedBy: Name.self)
                try of.encode(char, forKey: .char)
            case .f(let number):
                var of = encoder.container(keyedBy: Name.self)
                try of.encode(number, forKey: .f)
            }
        }
    }

    public struct Mouse: Codable, Equatable {
        public enum Kind: String, Codable { case press, release, drag, move }
        public enum Button: String, Codable {
            case none, left, middle, right
            case wheelUp = "wheel_up", wheelDown = "wheel_down"
            case wheelLeft = "wheel_left", wheelRight = "wheel_right"
        }
        public let kind: Kind
        public let button: Button
        public let col: Int
        public let row: Int
        public let held: Held
    }
}
