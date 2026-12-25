import Foundation

/// The app as a frontend of the core protocol, on a connection of its own
/// beside the native one: the parts it follows (the actions, the tabs, their
/// panes, what their Claudes ask, the screens shown, the jobs, Switchboard's
/// restart, and what mission control shows) as they stand, and what it asks and runs, each
/// answered once.
/// Everything here is the main queue's.
public final class CoreClient {
    /// What the server tells the app to do or to show.
    public enum Told: Equatable {
        /// The parts, or what the connection may do, have changed.
        case changed
        /// These rows of a pane's screen, its cursor or its pictures have.
        case drew(Core.PaneId, IndexSet)
        case ask(Core.Question)
        case takeDown(Core.QuestionId)
        case done(Core.Done)
        case refused(String)
        case show(files: [String])
        case copy(String)
        /// What a PR or a ticket holds may have changed, or any of them's.
        case read(Core.Target?)
    }

    public private(set) var welcome: Core.Welcome?
    /// The actions the connection may run.
    public private(set) var actions: [Core.Action] = []
    /// What mission control shows, the tabs, prompts, PRs and tickets that the
    /// workspace shows too among it.
    public internal(set) var parts = Core.Parts()
    private var hasTabs = false
    private var held: [Core.PaneId: Core.Pane]?
    private var grids: [Core.PaneId: PaneGrid] = [:]
    /// The panes whose screens it asked to be sent.
    private var followed: [Core.PaneId] = []
    /// The asks to follow panes, which are answered only when refused.
    private var following: Set<Core.RequestId> = []
    private var jobs: [Core.Job] = []
    /// As each was last sent, a PR but for when it was read.
    private var prs: [Core.PrId: Core.Pr] = [:]
    private var tickets: [Core.TicketId: Core.Ticket] = [:]
    /// The jobs this app's own actions started, until each has ended.
    public private(set) var started: Set<Core.JobId>

    private var socket: Socket<Core.ServerMessage>?
    private let told: (Told) -> Void
    private let end: (Connection.End) -> Void
    private var requests: Core.RequestId = 0
    private var asked: [Core.RequestId: (Core.Reply) -> Void] = [:]
    private var ran: [Core.RequestId: (Core.Outcome) -> Bool] = [:]
    /// The longest picture the server takes (src/remote/images.rs).
    private static let longestPicture = 20 * 1024 * 1024
    private var looked: Core.Looking?

    /// Said of an action the server went before answering.
    public static let lost = "The server went before it answered, so this may not have run."
    static let away = "The server isn't answering, so this didn't run."
    /// Whether an action, or a yes to one, isn't answered yet.
    public var isWaiting: Bool { !ran.isEmpty }

    /// Says hello. `started` is the jobs of the connection this one follows.
    /// `told` and `end` run on the main queue, `end` once and
    /// last, and not after `close`. `nil` when no server answers.
    public init?(
        to server: Server, patience: Double = Connection.patience, started: Set<Core.JobId> = [],
        told: @escaping (Told) -> Void, end: @escaping (Connection.End) -> Void
    ) {
        guard let descriptor = server.connection() else { return nil }
        (self.told, self.end, self.started) = (told, end, started)
        let socket = Socket(
            descriptor, decode: { try Core.message(tag: $0, payload: $1) },
            receive: { [self] in take($0) }, gone: { [self] in finish(.gone) })
        self.socket = socket
        send(
            .hello(
                Core.Hello(
                    frontend: .mac, version: Core.version, parts: Self.parts, last: nil)))
        socket.start()
        DispatchQueue.main.asyncAfter(deadline: .now() + patience) { [weak self] in
            guard let self, welcome == nil else { return }
            // The native connection told its version, so it is only slow.
            finish(.gone)
        }
    }

    // The socket holds the client until one of these.
    public func close() {
        socket?.end()
        socket = nil
        (asked, ran) = ([:], [:])
    }

    private func finish(_ why: Connection.End) {
        if socket == nil { return }
        let (unanswered, unfinished) = (asked, ran)
        close()
        for reply in unanswered.values { reply(.refused(why: "The server went before it answered.")) }
        for came in unfinished.values where !came(.refused(why: Self.lost)) {
            told(.refused(Self.lost))
        }
        end(why)
    }

    private static let parts: [Core.Part] = [.actions, .tabs, .panes, .prompts, .prs, .tickets, .jobs, .views, .notifications, .settings, .restart]

    private func send(_ message: Core.FrontendMessage) {
        socket?.send { try Core.frame(message) }
    }

    // MARK: What the app says

    /// Whether it has been sent the tabs and the panes there are.
    public var isReady: Bool { hasTabs && held != nil }
    /// The tabs, by their numbers.
    public var inOrder: [Core.Tab] { parts.tabs.values.sorted { $0.number < $1.number } }
    public var panes: [Core.PaneId: Core.Pane] { held ?? [:] }
    public func tab(_ id: Core.TabId) -> Core.Tab? { parts.tabs[id] }
    public func tab(of pane: Core.PaneId) -> Core.TabId? { panes[pane]?.tab }
    public func pr(_ id: Core.PrId) -> Core.Pr? { parts.prs[id] }
    public func ticket(_ id: Core.TicketId) -> Core.Ticket? { parts.tickets[id] }
    public func grid(of pane: Core.PaneId) -> PaneGrid? { grids[pane] }

    /// Has these panes' screens sent as they change, in place of the ones
    /// before. One the server doesn't list, not yet or no more, would have
    /// the lot refused.
    public func follow(_ panes: [Core.PaneId]) {
        guard isReady else { return }
        let panes = panes.filter { self.panes[$0] != nil }
        if panes == followed { return }
        followed = panes
        grids = grids.filter { panes.contains($0.key) }
        let request = next()
        following.insert(request)
        send(.follow(request: request, parts: Self.parts + panes.map(Core.Part.grid)))
    }

    /// Reads rows of a pane's history into its text.
    public func history(
        of pane: Core.PaneId, _ rows: Range<Int>, _ came: @escaping (@escaping (inout PaneText) -> Void) -> Void
    ) {
        let request = next()
        asked[request] = { reply in
            came { text in
                if case .history(_, let total, let lines) = reply, total >= rows.lowerBound {
                    text.take(rows.lowerBound..<min(rows.upperBound, total), lines, total: total)
                }
            }
        }
        send(
            .ask(
                request: request,
                wanted: .history(pane: pane, first: rows.lowerBound, rows: rows.count)))
    }

    /// A picture's file; `nil` for one that has gone.
    public func picture(_ id: Core.PictureId, _ came: @escaping (Data?) -> Void) {
        let request = next()
        asked[request] = { reply in
            guard case .picture(_, _, let data) = reply else { return came(nil) }
            came(Data(base64Encoded: data))
        }
        send(.ask(request: request, wanted: .picture(id)))
    }

    /// For the program in a pane.
    public func give(_ key: Key, to pane: Core.PaneId) {
        let (code, held) = key.core
        send(.input(pane: pane, input: .key(code, held: held)))
    }

    public func give(_ mouse: Mouse, to pane: Core.PaneId) {
        send(.input(pane: pane, input: .mouse(mouse.core)))
    }

    /// The app's own view of a pane's page went to an address, or, in no pane,
    /// one beside an item of mission control's.
    public func went(to address: String, in pane: Core.PaneId?) {
        send(.page(pane: pane, address: address))
    }

    /// The jobs under way that this app started.
    public var underWay: [Core.Job] { jobs.filter { started.contains($0.id) && $0.end == nil } }

    /// What can be done to a thing now; none for one that has gone.
    public func offers(on target: Core.Target, _ answer: @escaping ([Core.Offer]) -> Void) {
        let request = next()
        asked[request] = { reply in
            if case .offers(let offers) = reply { answer(offers) } else { answer([]) }
        }
        send(.ask(request: request, wanted: .offers(on: target)))
    }

    /// A PR or a ticket whole, or why it can't be had.
    public func whole(_ wanted: Core.Wanted, _ answer: @escaping (Core.Reply) -> Void) {
        let request = next()
        asked[request] = answer
        send(.ask(request: request, wanted: wanted))
    }

    /// A PR or a ticket whole for the app's own view of it, or why it can't be
    /// read.
    public func whole(
        _ target: Core.Target, _ answer: @escaping (Result<WorkView.Whole, Refusal>) -> Void
    ) {
        let wanted: Core.Wanted
        switch target {
        case .pr(let pr): wanted = .pr(pr)
        case .ticket(let ticket): wanted = .ticket(ticket)
        default: return
        }
        whole(wanted) { reply in
            switch reply {
            case .pr(let pr): answer(.success(.pr(pr)))
            case .ticket(let ticket): answer(.success(.ticket(ticket)))
            case .refused(let why): answer(.failure(Refusal(why: why)))
            default: break
            }
        }
    }

    /// Told of each action run, before it is.
    public var running: (String, Core.Target) -> Void = { _, _ in }

    /// Runs an action; what comes of it is `told`, unless `came`, given it
    /// first, says it has dealt with it.
    public func run(
        _ action: String, on: Core.Target, given: [String: [String]] = [:],
        came: @escaping (Core.Outcome) -> Bool = { _ in false }
    ) {
        if socket == nil {
            if !came(.refused(why: Self.away)) { told(.refused(Self.away)) }
            return
        }
        running(action, on)
        let request = next()
        ran[request] = came
        send(.run(Core.Run(request: request, action: action, on: on, given: given)))
    }

    public func answer(_ question: Core.QuestionId, _ answer: Core.Answer) {
        let request = next()
        if answer != .closed { ran[request] = { _ in false } }
        send(.answer(request: request, question: question, answer: answer))
    }

    /// Gives a picture to be sent with an action; `kept` has its id, or why
    /// it wasn't taken.
    public func give(
        picture name: String, _ data: Data, kept: @escaping (Result<Core.PictureId, Refusal>) -> Void
    ) {
        if data.count > Self.longestPicture {
            return kept(.failure(Refusal(why: "\(name) is over 20 MB.")))
        }
        let request = next()
        asked[request] = { reply in
            switch reply {
            case .kept(let id): kept(.success(id))
            case .refused(let why): kept(.failure(Refusal(why: why)))
            default: break
            }
        }
        send(.picture(request: request, name: name, data: data.base64EncodedString()))
    }

    public struct Refusal: Error, Equatable { public let why: String }

    /// Says what the app has in front, when it differs from the last said.
    public func look(at now: Core.Looking) {
        if now == looked { return }
        looked = now
        send(.looking(now))
    }

    private func next() -> Core.RequestId {
        requests += 1
        return requests
    }

    // MARK: What the server says

    private func take(_ message: Core.ServerMessage) {
        if socket == nil { return }
        switch message {
        case .version(let version):
            finish(.otherVersion(version, speaks: Core.version))
        case .welcome(let welcome):
            self.welcome = welcome
            parts.listed = welcome.views
            told(.changed)
        case .state(_, let parts):
            let isAllScreens = parts.allSatisfy { if case .grid = $0 { true } else { false } }
            if !isAllScreens { (prs, tickets) = ([:], [:]) }
            parts.forEach(hold)
            if isAllScreens { return }
            changed()
            // What it missed isn't said, so any of them may have changed.
            told(.read(nil))
        case .changed(_, .grid(let change)):
            guard let rows = grids[change.pane]?.take(change) else { return }
            told(.drew(change.pane, rows))
        case .changed(_, .whole(.grid(let grid))): hold(.grid(grid))
        case .changed(_, let change):
            take(change)
            changed()

        case .reply(let request, let reply): asked.removeValue(forKey: request)?(reply)
        case .outcome(let request, _) where following.contains(request):
            // A pane closed as it was asked for, which is said next.
            followed = []
        case .outcome(let request, let outcome):
            if ran.removeValue(forKey: request)?(outcome) != true { take(outcome) }
        case .question(let question): told(.ask(question))
        case .questionGone(let question): told(.takeDown(question))
        case .clipboard(let text): told(.copy(text))
        case .show(let files): told(.show(files: files))
        }
    }

    private func take(_ outcome: Core.Outcome) {
        switch outcome {
        case .done(let done): told(.done(done))
        case .refused(let why): told(.refused(why))
        case .asks(let question): told(.ask(question))
        case .started(let job):
            started.insert(job)
            changed()
        }
    }

    private func hold(_ part: Core.Holds) {
        switch part {
        case .actions(let actions): self.actions = actions
        case .tabs:
            hasTabs = true
            parts.hold(part)
        case .panes(let panes):
            held = Dictionary(panes.map { ($0.id, $0) }) { _, last in last }
        case .grid(let grid):
            // One let go of since it was sent.
            guard followed.contains(grid.pane) else { return }
            grids[grid.pane] = PaneGrid(grid)
            told(.drew(grid.pane, IndexSet(integersIn: 0..<grid.rows)))
        case .jobs(let jobs): self.jobs = jobs
        case .prs(let prs):
            prs.forEach(learn)
            parts.hold(part)
        case .tickets(let tickets):
            tickets.forEach(learn)
            parts.hold(part)
        default: parts.hold(part)
        }
    }

    /// Says so when a PR or a ticket says something else than when it was
    /// last sent. When a PR was read is when a lookup last answered, which
    /// isn't something else, or an open view would be read whole at each
    /// one; a ticket's is when it was read whole.
    private func learn(_ pr: Core.Pr) {
        var now = pr
        now.read.at = nil
        if let was = prs.updateValue(now, forKey: pr.id), was != now { told(.read(.pr(pr.id))) }
    }

    private func learn(_ ticket: Core.Ticket) {
        if let was = tickets.updateValue(ticket, forKey: ticket.id), was != ticket {
            told(.read(.ticket(ticket.id)))
        }
    }

    private func take(_ change: Core.Change) {
        switch change {
        case .whole(let part): hold(part)
        case .actions(let actions): self.actions = actions
        case .pane(let pane): held?[pane.id] = pane
        case .paneGone(let pane): held?[pane] = nil
        case .pr(let pr):
            learn(pr)
            parts.take(change)
        case .ticket(let ticket):
            learn(ticket)
            parts.take(change)
        case .job(let job):
            if let at = jobs.firstIndex(where: { $0.id == job.id }) {
                jobs[at] = job
            } else {
                jobs.append(job)
            }
        case .jobGone(let job):
            jobs.removeAll { $0.id == job }
            started.remove(job)
        default: parts.take(change)
        }
    }

    /// Says what changed, and each of the app's own jobs that has ended.
    private func changed() {
        let over = jobs.filter { started.contains($0.id) && $0.end != nil }
        started.subtract(over.map(\.id))
        told(.changed)
        for job in over {
            switch job.end {
            case .done(let done): told(.done(done))
            case .failed(let why): told(.refused(why))
            case nil: break
            }
        }
    }
}

extension Core {
    static func frame(_ message: some Encodable) throws -> Data {
        try Frames.framed(tag, encoder.encode(message))
    }

    /// Any other frame is of a server from before the core protocol.
    static func message(tag: UInt8, payload: Data) throws -> ServerMessage {
        guard tag == Core.tag else { throw Frames.Broken.unknownTag(tag) }
        return try decoder.decode(ServerMessage.self, from: payload)
    }
}
