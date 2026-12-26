import AppKit
import SwiftUI
import SwitchboardKit

/// What the app does over the core protocol: its palette, the form an action
/// that needs more is asked for in, the server's questions as sheets, and what
/// comes of an action. The window under them draws the panes from the same
/// connection (`shown`); the native one runs the commands that are no action
/// of the core protocol's yet.
final class Actions {
    /// What the window has in front, and the panes on its screen.
    struct InFront: Equatable {
        var tab: Core.TabId?
        /// None while the app's own view has the keys: what is done to a pane
        /// isn't for the one under it, which a server's command closing the
        /// view would then end.
        var pane: Core.PaneId?
        var panes: [Core.OnScreen] = []
    }

    /// What the app itself does for it.
    struct Outside {
        /// Sends the native connection something.
        let send: (ToServer) -> Void
        let openLink: (URL) -> Void
        let show: ([String]) -> Void
        /// The window what comes up belongs over.
        let window: () -> NSWindow
        /// The connection was let in.
        let welcomed: () -> Void
        /// What a PR or a ticket holds may have changed, or any of them's.
        var read: (Core.Target?) -> Void = { _ in }
        /// The server speaks another version.
        let end: (Connection.End) -> Void
        /// Mission control closes: something goes to a tab.
        let leaveMission: () -> Void
        /// What mission control shows has changed.
        let partsChanged: (Core.Parts) -> Void
        /// The connection, as another is made and as the parts it follows
        /// change.
        let changed: (CoreClient?) -> Void
        /// Some rows of a pane's screen changed.
        let drew: (Core.PaneId, IndexSet) -> Void
        /// Brings a tab to the front, or a pane of it.
        let go: (Core.TabId, Core.PaneId?) -> Void
    }

    private let outside: Outside
    private var server: Server?
    private var client: CoreClient?
    /// The jobs this app's actions started, from one connection to the next.
    private var started: Set<Core.JobId> = []
    private var retry: DispatchWorkItem?
    private var delay = Actions.shortest
    private static let shortest = 0.5
    private static let longest = 30.0

    var inFront = InFront() { didSet { if inFront != oldValue { look() } } }
    /// Whether the workspace's window has the keys, or what is up over it:
    /// under mission control, its tab isn't looked at.
    var isWorkspaceInFront = false { didSet { if isWorkspaceInFront != oldValue { look() } } }
    var commands: [Command] = [] { didSet { updatePalette() } }

    private(set) var palette: (panel: KeyPanel, model: PaletteModel)?
    private var offers: [Core.Target: [Core.Offer]] = [:]
    private var asked: Set<Core.Target> = []
    private var paletteWatch: Any?

    /// The menu of a tab in the sidebar.
    private(set) lazy var tabMenu = TabMenuPanel(
        TabMenuPanel.Outside(
            window: outside.window, client: { [weak self] in self?.client }, commands: { [weak self] in self?.commands ?? [] },
            take: { [weak self] in self?.take($0, on: $1) }, go: { [weak self] in self?.outside.go($0, nil) },
            say: { [weak self] in self?.say($0, isWrong: true) }))

    /// A form, or the question asked first of those waiting: one sheet shows
    /// at a time.
    private(set) var form: (panel: KeyPanel, model: FormModel)?
    private(set) var question: (panel: KeyPanel, model: AskModel)?
    private var questions: [Core.Question] = []

    private(set) var said = Said()
    private var saidPanel: (panel: NSPanel, view: NSHostingView<SaidView>)?
    private var saidUntil: DispatchWorkItem?

    init(_ outside: Outside) {
        self.outside = outside
        for name in [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
                [weak self] _ in self?.look()
            }
        }
    }

    // MARK: The connection

    /// Connects, once the workspace shows, and again whenever the connection
    /// is lost while it still does.
    func connect(to server: Server) {
        self.server = server
        delay = Self.shortest
        open()
    }

    func stop() {
        // Said over what the window shows in the workspace's place.
        let isLost =
            client?.isWaiting == true || said.line?.words == CoreClient.lost
            || form?.model.wrong == CoreClient.lost
        retry?.cancel()
        client?.close()
        (server, client, retry, started) = (nil, nil, nil, [])
        (inFront, commands) = (InFront(), [])
        closePalette()
        tabMenu.close()
        closeForm()
        questions = []
        showQuestion()
        saidUntil?.cancel()
        said = Said()
        drawSaid()
        if isLost { say(CoreClient.lost, isWrong: true) }
    }

    /// How many times the server has answered, each on a connection of its own.
    private(set) var connections = 0
    private weak var welcomed: CoreClient?

    private func open() {
        guard let server else { return }
        client = CoreClient(
            to: server, started: started, told: { [weak self] in self?.take($0) },
            end: { [weak self] in self?.ended($0) })
        if client == nil { return again() }
        look()
    }

    private func ended(_ why: Connection.End) {
        started = client?.started ?? []
        client = nil
        // Its questions went with it, and what a tab's menu has yet to list.
        tabMenu.close()
        questions = []
        showQuestion()
        said.jobs = []
        drawSaid()
        // Until it is back the palette has the server's commands alone.
        (offers, asked) = ([:], [])
        palette?.model.waiting = nil
        updatePalette()
        switch why {
        case .otherVersion, .serverTooOld: outside.end(why)
        case .ended, .gone: again()
        }
    }

    private func again() {
        let work = DispatchWorkItem { [weak self] in self?.open() }
        retry = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
        delay = min(delay * 2, Self.longest)
    }

    private func look() {
        client?.look(
            at: Core.Looking(
                tab: inFront.tab, focused: isWorkspaceInFront && NSApp.isActive, panes: inFront.panes))
    }

    private func take(_ told: CoreClient.Told) {
        switch told {
        case .changed:
            if said.jobs != client?.underWay ?? [] {
                said.jobs = client?.underWay ?? []
                drawSaid()
            }
            if let client, client.welcome != nil {
                if client !== welcomed { (welcomed, connections) = (client, connections + 1) }
                delay = Self.shortest
                outside.welcomed()
            }
            outside.changed(client)
            if let parts = client?.parts, parts.hasViews { outside.partsChanged(parts) }
            updatePalette()
            askOffers()
        case .drew(let pane, let rows): outside.drew(pane, rows)
        case .ask(let question):
            questions.append(question)
            showQuestion()
        case .takeDown(let id):
            questions.removeAll { $0.id == id }
            showQuestion()
        case .done(let done): take(done)
        case .refused(let why): say(why, isWrong: true)
        case .show(let files): outside.show(files)
        case .copy(let text): copy(text)
        case .read(let target): outside.read(target)
        }
    }

    // MARK: A PR and a ticket whole

    /// Asked again by `Outside.read` once a server that isn't answering does.
    func whole(
        _ target: Core.Target, _ answer: @escaping (Result<WorkView.Whole, CoreClient.Refusal>) -> Void
    ) { client?.whole(target, answer) }

    func readAgain(_ target: Core.Target) {
        guard let client else { return say(Self.notAnswering, isWrong: true) }
        client.run("read-again", on: target)
    }

    // MARK: What comes of an action

    private func take(_ done: Core.Done) {
        if let text = done.copy { copy(text) }
        if let words = done.say ?? (done.copy == nil ? nil : "Copied") { say(words, isWrong: false) }
        if done.go != nil { outside.leaveMission() }
        switch done.go {
        case .tab(let tab): outside.go(tab, nil)
        case .pane(let pane):
            if let tab = client?.tab(of: pane) ?? inFront.tab { outside.go(tab, pane) }
        case nil: break
        }
        if let url = done.open.flatMap(URL.init(string:)) { outside.openLink(url) }
    }

    private func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    func say(_ words: String, isWrong: Bool) {
        let words = words.trimmingCharacters(in: .whitespacesAndNewlines)
        if words.isEmpty { return }
        said.line = Said.Line(words: words, isWrong: isWrong)
        drawSaid()
        NSAccessibility.post(
            element: NSApp as Any, notification: .announcementRequested,
            userInfo: [
                .announcement: words, .priority: NSAccessibilityPriorityLevel.high.rawValue,
            ])
        let over = DispatchWorkItem { [weak self] in self?.dismiss() }
        saidUntil?.cancel()
        saidUntil = over
        // Longer for more to read, and for what went wrong.
        let seconds = min((isWrong ? 6 : 3) + Double(words.count) / 25, 15)
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: over)
    }

    private func dismiss() {
        said.line = nil
        drawSaid()
    }

    private func drawSaid() {
        if said.isEmpty {
            saidPanel.map { put(away: $0.panel) }
            saidPanel = nil
            return
        }
        let view = SaidView(said: said) { [weak self] in self?.dismiss() }
        if saidPanel == nil {
            let panel = NSPanel(
                contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
                defer: false)
            panel.isReleasedWhenClosed = false
            panel.appearanceSource = NSApp
            panel.isOpaque = false
            panel.backgroundColor = .clear
            panel.hasShadow = true
            let hosting = NSHostingView(rootView: view)
            panel.contentView = hosting
            saidPanel = (panel, hosting)
        }
        guard let (panel, hosting) = saidPanel else { return }
        hosting.rootView = view
        let size = hosting.fittingSize
        let window = panel.parent ?? outside.window()
        panel.setFrame(
            NSRect(
                x: window.frame.midX - size.width / 2, y: window.frame.minY + 28,
                width: size.width, height: size.height), display: true)
        if panel.parent == nil { window.addChildWindow(panel, ordered: .above) }
    }

    private func put(away panel: NSPanel) {
        panel.parent?.removeChildWindow(panel)
        panel.orderOut(nil)
    }

    /// A window changed size: what is up over it goes back to its place.
    func layOut() {
        if let palette { place(palette.panel) }
        if saidPanel != nil { drawSaid() }
    }

    /// A window is about to go: what is up over it goes over the one left,
    /// but the palette, which closes with it.
    func leave(_ window: NSWindow) {
        if palette?.panel.parent === window { closePalette() }
        for panel in [form?.panel, question?.panel] {
            guard let panel, panel.sheetParent === window else { continue }
            window.endSheet(panel)
            outside.window().beginSheet(panel)
        }
        if let panel = saidPanel?.panel, panel.parent === window {
            put(away: panel)
            drawSaid()
        }
    }

    // MARK: The palette

    /// Opens the palette over the window in front, on what is in front now; a
    /// form or a question up keeps the keys.
    func openPalette() {
        if let palette { return palette.panel.makeKeyAndOrderFront(nil) }
        guard server != nil, form == nil, question == nil else { return }
        outside.send(.commands)
        (offers, asked) = ([:], [])
        let model = PaletteModel(Palette(at: place()))
        let panel = KeyPanel(.floating, PaletteView(model: model) { [weak self] in self?.choose($0) })
        panel.press = { [weak self] in self?.palettePress($0) ?? false }
        palette = (panel, model)
        askOffers()
        updatePalette()
        place(panel)
        // Which puts it on the screen, its parent being there.
        outside.window().addChildWindow(panel, ordered: .above)
        panel.makeKey()
        // A click elsewhere in the app closes it; going to another app
        // leaves it.
        paletteWatch = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification, object: panel, queue: .main
        ) { [weak self] _ in
            DispatchQueue.main.async {
                guard let self, let up = self.palette?.panel, up === panel else { return }
                if NSApp.isActive, !up.isKeyWindow { self.closePalette() }
            }
        }
    }

    private func place() -> Palette.Place {
        Palette.Place(
            tab: inFront.tab, pane: inFront.pane, holding: inFront.tab.flatMap { client?.tab($0) })
    }

    private func place(_ panel: NSPanel) {
        let over = (panel.parent ?? outside.window()).frame
        let top = max(12, min(96, (over.height - panel.frame.height) / 2))
        panel.setFrameOrigin(
            NSPoint(x: over.midX - panel.frame.width / 2, y: over.maxY - top - panel.frame.height))
    }

    private func closePalette() {
        paletteWatch.map(NotificationCenter.default.removeObserver)
        paletteWatch = nil
        guard let (panel, _) = palette else { return }
        palette = nil
        let under = panel.parent
        let hadKeys = panel.isKeyWindow
        put(away: panel)
        if hadKeys { under?.makeKeyAndOrderFront(nil) }
    }

    /// Asks what can be done to each thing where the palette was opened.
    private func askOffers() {
        guard let palette, let client, client.welcome != nil else { return }
        for target in palette.model.palette.place.targets where asked.insert(target).inserted {
            client.offers(on: target) { [weak self] offers in
                guard let self, self.palette?.model === palette.model else { return }
                self.offers[target] = offers
                updatePalette()
            }
        }
    }

    private func updatePalette() {
        guard let model = palette?.model else { return }
        var now = model.palette
        now.place.tab.flatMap { client?.tab($0) }.map { now.hold($0) }
        now.update(
            commands: commands, keys: KeyTable.current, actions: client?.actions ?? [],
            allowed: client?.welcome?.actions ?? [], offers: offers)
        model.show(now)
        if let waiting = model.waiting, let row = now.rows.first(where: { $0.id == waiting }),
            now.isKnown(row)
        {
            model.waiting = nil
            choose(row)
        }
    }

    private func palettePress(_ event: NSEvent) -> Bool {
        guard let model = palette?.model else { return false }
        let keys = KeyTable.current
        if keys?.opensPalette(KeyMap.press(for: event, keys: keys, isEasy: false)) == true {
            closePalette()
            return true
        }
        switch event.panelKey {
        case .up: model.move(by: -1)
        case .down: model.move(by: 1)
        case .pageUp: model.move(by: -PaletteModel.page)
        case .pageDown: model.move(by: PaletteModel.page)
        case .enter: model.chosen.map(choose)
        case .escape: closePalette()
        // The field is all there is to go to.
        case .tab, .backTab: break
        case .commandEnter, .left, .right, .space, nil: return false
        }
        return true
    }

    private func choose(_ row: Palette.Row) {
        guard let model = palette?.model else { return }
        model.light(row)
        // Its why is under the rows.
        if row.whyNot != nil { return Beep.play() }
        let now = model.palette
        if !now.isKnown(row) {
            model.waiting = row.id
            return
        }
        closePalette()
        perform(row, in: now)
    }

    private func perform(_ row: Palette.Row, in now: Palette) {
        if let form = now.form(for: row) { return show(form, for: row.command) }
        pick(row.command)
        switch row.does {
        case .action(let name, let on): client?.run(name, on: on)
        case .inApp(let value, let pane, let command):
            if now.runsInApp(pane), let client {
                client.run(Palette.runInApp, on: .pane(pane), given: [Palette.commandNeed: [value]])
            } else {
                run(command, at: now.place)
            }
        case .command(let command): run(command, at: now.place)
        }
    }

    // MARK: What mission control asks for

    /// What can be done to each of these now, in their order; nothing while
    /// the server isn't answering.
    func offers(on targets: [Core.Target], _ answer: @escaping ([OptionsMenu.Option]) -> Void) {
        guard let client, client.welcome != nil else { return answer([]) }
        var known: [Core.Target: [Core.Offer]] = [:]
        if targets.isEmpty { return answer([]) }
        for target in targets {
            client.offers(on: target) { offers in
                known[target] = offers
                guard known.count == targets.count else { return }
                answer(targets.flatMap { OptionsMenu.Option.offered(known[$0] ?? [], on: $0) })
            }
        }
    }

    /// Asks for what is read beside mission control's list.
    func whole(_ wanted: Core.Wanted, _ answer: @escaping (Core.Reply) -> Void) {
        client?.whole(wanted, answer)
    }

    /// A web page mission control shows went to an address.
    func went(to address: String) { client?.went(to: address, in: nil) }

    /// Asks for a closed tab's last screen, by its item in the Reopen view.
    func lastScreen(of item: Core.ItemId, _ answer: @escaping (Core.Reply) -> Void) {
        client?.whole(.lastScreen(item), answer)
    }

    /// Does what was offered, asking first for what it needs. `ended` runs
    /// once it is done or wasn't, of one that asks for nothing.
    func take(_ offer: Core.Offer, on target: Core.Target, ended: @escaping (_ isDone: Bool) -> Void = { _ in }) {
        guard let client else {
            ended(false)
            return say(Self.notAnswering, isWrong: true)
        }
        let action = client.actions.first { $0.name == offer.action && $0.on == target.kind }
        guard let action, !action.needs.isEmpty else {
            // A menu's option is told from another of its name by its choice.
            let given = offer.choices.mapValues { $0.prefix(1).map(\.value) }
            return client.run(offer.action, on: target, given: given) { outcome in
                if case .done = outcome { ended(true) } else { ended(false) }
                return false
            }
        }
        var form = ActionForm(action, on: target, choices: offer.choices)
        if case .tab(let tab) = target { form.start(remindedOf: client.tab(tab)?.reminder?.note) }
        show(form, for: nil)
    }

    /// Says which of the server's commands runs, just before it does.
    private func pick(_ command: String?) {
        if let command { outside.send(.picked(command)) }
    }

    /// The menu of what can be done to the tab in front, its PR, its ticket
    /// and its note, under a button.
    func openTabMenu(under view: NSView) {
        guard let client, let tab = inFront.tab else { return Beep.play() }
        let place = Palette.Place(tab: tab, pane: nil, holding: client.tab(tab))
        let targets = place.targets.filter { $0 != .nothing }
        var given: [Core.Target: [Core.Offer]] = [:]
        for target in targets {
            client.offers(on: target) { [weak self, weak view] offers in
                given[target] = offers
                guard let self, let view, view.window != nil, given.count == targets.count else { return }
                var palette = Palette(at: place)
                palette.update(
                    commands: commands, keys: KeyTable.current, actions: client.actions,
                    allowed: client.welcome?.actions ?? [], offers: given)
                let menu = NSMenu()
                menu.autoenablesItems = false
                for row in palette.rows {
                    guard case .action(_, let on) = row.does, on != .nothing else { continue }
                    let item = ActionItem(row.key.isEmpty ? row.title : "\(row.title)  \(row.key)") { [weak self] in
                        self?.perform(row, in: palette)
                    }
                    item.isEnabled = row.whyNot == nil
                    item.toolTip = row.about
                    menu.addItem(item)
                }
                menu.popUp(positioning: nil, at: NSPoint(x: 0, y: view.bounds.maxY + Scale.fieldGap), in: view)
            }
        }
    }

    /// Runs a command over the native connection, on what the palette was
    /// opened on.
    private func run(_ command: String, at place: Palette.Place) {
        // One no longer there would leave it to act on what is in front.
        if place.tab != inFront.tab || place.pane != inFront.pane {
            let tab = place.tab.flatMap { client?.tab($0) }
            guard let tab, place.pane.map(tab.panes.contains) ?? true else {
                let why = client?.welcome == nil ? Self.notAnswering : "Where the palette was opened has closed."
                return say(why, isWrong: true)
            }
        }
        outside.send(.run(command, on: place.tab.map { On(tab: $0, pane: place.pane) }))
    }

    // MARK: A form

    private func show(_ form: ActionForm, for command: String?) {
        let model = FormModel(form, for: command)
        let panel = KeyPanel(
            .sheet,
            FormView(
                model: model, addPictures: { [weak self] in self?.addPictures(to: $0) },
                cancel: { [weak self] in self?.closeForm() }, run: { [weak self] in self?.runForm() }))
        panel.press = { [weak self] in self?.formPress($0) ?? false }
        self.form = (panel, model)
        outside.window().beginSheet(panel)
    }

    private func closeForm() {
        guard let (panel, _) = form else { return }
        form = nil
        panel.sheetParent?.endSheet(panel)
        panel.orderOut(nil)
        showQuestion()
    }

    static let notAnswering = "The server isn't answering. Try again in a moment."

    private func runForm() {
        guard let model = form?.model else { return }
        if let missing = model.form.missing {
            model.wrong = "\(missing.need.words) is needed."
            if let at = model.form.fields.firstIndex(of: missing) { model.form.focus = .field(at) }
            return Beep.play()
        }
        guard let client else {
            model.wrong = Self.notAnswering
            return
        }
        if model.isRunning { return }
        model.runsOnceKept = model.keeping > 0
        if model.runsOnceKept { return }
        (model.isRunning, model.wrong) = (true, nil)
        let ready = model.form
        pick(model.command)
        // It stays up until it has run, so a refusal loses nothing typed.
        client.run(ready.action, on: ready.on, given: ready.given) { [weak self] outcome in
            guard let self, form?.model === model else { return false }
            model.isRunning = false
            if case .refused(let why) = outcome {
                model.wrong = why
                return true
            }
            closeForm()
            return false
        }
    }

    private func formPress(_ event: NSEvent) -> Bool {
        guard let model = form?.model else { return false }
        var field: (at: Int, it: ActionForm.Field)?
        if case .field(let at) = model.form.focus { field = (at, model.form.fields[at]) }
        switch event.panelKey {
        case .commandEnter: runForm()
        case .escape: closeForm()
        case .tab: model.form.tab()
        case .backTab: model.form.tab(back: true)
        case .up where field?.it.isList == true: model.form.move(by: -1)
        case .down where field?.it.isList == true: model.form.move(by: 1)
        case .enter:
            switch model.form.focus {
            case .cancel: closeForm()
            case .run: runForm()
            case .field(let at):
                let field = model.form.fields[at]
                if field.need.takes == .pictures {
                    addPictures(to: at)
                } else if field.isList, !field.shown.isEmpty {
                    model.form.pick(field.chosen, in: at)
                } else {
                    model.form.tab()
                }
            }
        case .space where field == nil: model.form.focus == .cancel ? closeForm() : runForm()
        case .space where field?.it.need.takes == .pictures: addPictures(to: field?.at ?? 0)
        case .left where field == nil, .right where field == nil:
            model.form.focus = model.form.focus == .run ? .cancel : .run
        default: return false
        }
        return true
    }

    private func addPictures(to at: Int) {
        guard let (panel, model) = form else { return }
        let picker = NSOpenPanel()
        picker.allowedContentTypes = [.image]
        picker.allowsMultipleSelection = true
        picker.beginSheetModal(for: panel) { [weak self] answer in
            guard answer == .OK else { return }
            for file in picker.urls {
                guard let data = try? Data(contentsOf: file) else {
                    model.wrong = "\(file.lastPathComponent) can't be read."
                    continue
                }
                guard let client = self?.client else {
                    model.wrong = Self.notAnswering
                    continue
                }
                model.keeping += 1
                client.give(picture: file.lastPathComponent, data) { kept in
                    model.keeping -= 1
                    switch kept {
                    case .success(let id):
                        model.form.fields[at].add(picture: id, named: file.lastPathComponent)
                    case .failure(let refusal): (model.wrong, model.runsOnceKept) = (refusal.why, false)
                    }
                    guard let self, model.runsOnceKept, model.keeping == 0, self.form?.model === model
                    else { return }
                    self.runForm()
                }
            }
        }
    }

    // MARK: A question

    /// Shows the first question waiting, once no form is up, and takes down
    /// one that has gone.
    private func showQuestion() {
        if let (panel, model) = question, model.question != questions.first {
            question = nil
            panel.sheetParent?.endSheet(panel)
            panel.orderOut(nil)
        }
        guard question == nil, form == nil, let next = questions.first else { return }
        closePalette()
        tabMenu.close()
        let model = AskModel(next)
        let panel = KeyPanel(.sheet, AskView(model: model) { [weak self] in self?.answer($0) })
        panel.press = { [weak self] in self?.questionPress($0) ?? false }
        question = (panel, model)
        outside.window().beginSheet(panel)
        if !NSApp.isActive { NSApp.requestUserAttention(.informationalRequest) }
    }

    private func answer(_ answer: Core.Answer) {
        guard let asked = question?.model.question else { return }
        client?.answer(asked.id, answer)
        questions.removeAll { $0.id == asked.id }
        showQuestion()
    }

    private func questionPress(_ event: NSEvent) -> Bool {
        guard let model = question?.model else { return false }
        let isInField = model.takesWords && model.focus == 0
        switch event.panelKey {
        case .escape: answer(.closed)
        case .tab: model.move(by: 1)
        case .backTab: model.move(by: -1)
        case .right where !isInField, .down where !isInField: model.move(by: 1)
        case .left where !isInField, .up where !isInField: model.move(by: -1)
        case .space where isInField: return false
        case .enter, .space:
            if let given = model.answer { answer(given) } else { Beep.play() }
        default: return false
        }
        return true
    }
}
