import AppKit
import SwitchboardKit
@preconcurrency import WebKit

/// The page of a tab's browser view, in the view's pane: WebKit's own,
/// loaded from its address, with a bar to go by (board 234). It says where
/// the page goes, so the tab's page is the same one wherever it is shown.
///
/// Its keys are the terminal's browser view's (`PageKeys`). One that is the
/// page's while a field of it is being typed in waits for the page to say
/// so, and what is typed meanwhile waits behind it.
final class PageView: NSView, WKNavigationDelegate, NSSearchFieldDelegate {
    /// The pages' cookies and sign-ins, kept apart from any browser's.
    private static let store = WKWebsiteDataStore(
        forIdentifier: UUID(uuidString: "5B1B8A52-7C0E-4F0B-9E43-2D6C1F7A90C4")!)
    private static let blank = "about:blank"

    /// None for one beside an item of mission control's.
    let pane: Int?
    private var address = ""
    /// The addresses it told of that the server hasn't said back.
    private var said: [String] = []
    /// The address the server was last seen to have for it.
    private var listed: String?
    /// The address asked for, until its page opens: kept when it doesn't,
    /// for the reload to ask for again.
    private var asked: String?
    private let moved: (String) -> Void
    private let typed: (String) -> Void
    private let openLink: (URL, Int?) -> Void
    private let close: () -> Void
    /// Where what is copied goes.
    private let pasteboard: NSPasteboard
    private let zooms: SiteZooms?

    let web: WKWebView
    private let content: PageContent
    private let dialogs = PageDialogs()
    /// When its process last stopped by itself.
    private var stopped: Date?
    private let bar = NSStackView()
    private let field = AddressField()
    private let find = NSSearchField()
    /// The mode the address is edited in, or how many matches there are.
    private let aside = NSTextField(labelWithString: "")
    private let failure = NSTextField(wrappingLabelWithString: "")
    private lazy var back = button("chevron.left", "Back", #selector(goBack))
    private lazy var forward = button("chevron.right", "Forward", #selector(goForward))
    private lazy var again = button("arrow.clockwise", "Read the page again (⌃R)", #selector(reload))
    private lazy var zoom = PointedButton(title: "", target: self, action: #selector(makeTextUsualSize))
    private lazy var more = button("ellipsis", "More (⌃O)", #selector(showMenu))
    private lazy var shut = button("xmark", "Close", #selector(closePage))
    private var watching: [NSKeyValueObservation] = []

    private var keys = PageKeys()
    /// A key typed, and what it is to the view.
    private typealias Typed = (event: NSEvent, press: KeyMap.Press, key: Key?)
    /// How many answers it waits for from the page, and what was typed since.
    private var asking = 0
    private var waiting: [Typed] = []
    /// Another as the view loses the keys, which an answer then comes too
    /// late for.
    private var turn = 0
    /// The last keys given to the page, which WebKit sends through the app
    /// again when the page has no use for one.
    private var given: [NSEvent] = []
    private var hints: PageHints?
    private let hintsView = PageHintsView()
    private var hintsWatch: Any?
    /// The button of the bar with the keys, after `F6`.
    private var button: NSView? { didSet { if button !== oldValue { drawButton(oldValue) } } }
    /// The address as it is edited.
    private var line: VimLine?
    /// What was last found.
    private var sought = ""
    /// Whether what was typed to find is still looked for.
    private var isFinding = false
    /// What is said in the address's place until the next key.
    private var note: String? { didSet { sayAddress() } }
    private var percent = 100
    private var keysWatch: NSKeyValueObservation?
    private var zoomsWatch: NSObjectProtocol?

    init(
        pane: Int?, pasteboard: NSPasteboard, zooms: SiteZooms?, moved: @escaping (String) -> Void, typed: @escaping (String) -> Void,
        openLink: @escaping (URL, Int?) -> Void, isClosable: Bool = true, close: @escaping () -> Void
    ) {
        (self.pane, self.moved, self.typed) = (pane, moved, typed)
        (self.openLink, self.close) = (openLink, close)
        (self.pasteboard, self.zooms) = (pasteboard, zooms)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = Self.store
        // Sites that ask for a browser they know are told WebKit's.
        configuration.applicationNameForUserAgent = "Version/17.4 Safari/605.1.15"
        configuration.preferences.isElementFullscreenEnabled = true
        web = WKWebView(frame: .zero, configuration: configuration)
        content = PageContent(web)
        super.init(frame: .zero)
        wantsLayer = true
        web.navigationDelegate = self
        web.uiDelegate = dialogs
        web.allowsBackForwardNavigationGestures = true
        web.allowsMagnification = true
        field.delegate = self
        field.clicked = { [weak self] in self?.editAddress() }
        field.bezelStyle = .roundedBezel
        field.placeholderString = "An address, or words to search for"
        field.setAccessibilityLabel("Address")
        field.lineBreakMode = .byTruncatingTail
        field.cell?.sendsActionOnEndEditing = false
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        find.delegate = self
        find.placeholderString = "Find on the page"
        find.isHidden = true
        find.setContentHuggingPriority(.defaultLow, for: .horizontal)
        find.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        aside.font = .systemFont(ofSize: Scale.small)
        aside.textColor = .secondaryLabelColor
        aside.isHidden = true
        zoom.bezelStyle = .inline
        zoom.heightAnchor.constraint(equalToConstant: Scale.button).isActive = true
        zoom.isHidden = true
        shut.isHidden = !isClosable
        for view in [back, forward, again, field, find, aside, zoom, more, shut] {
            bar.addArrangedSubview(view)
        }
        bar.spacing = Scale.space
        bar.edgeInsets = NSEdgeInsets(top: 0, left: Scale.wide, bottom: 0, right: Scale.wide)
        failure.isHidden = true
        failure.alignment = .center
        failure.textColor = .labelColor
        failure.drawsBackground = true
        failure.backgroundColor = .windowBackgroundColor
        for view in [bar, web, hintsView, failure] { addSubview(view) }
        sayKeys()
        watch()
        zoomsWatch = NotificationCenter.default.addObserver(forName: Self.zoomed, object: nil, queue: .main) {
            [weak self] note in
            if note.object as? PageView !== self { self?.readZoom() }
        }
    }

    deinit {
        zoomsWatch.map(NotificationCenter.default.removeObserver)
        hintsWatch.map(NSEvent.removeMonitor)
    }

    /// Names its buttons' `M-` keys as they are pressed now.
    func sayKeys() {
        back.toolTip = "Back (M-[)".withMacKeys
        forward.toolTip = "Forward (M-])".withMacKeys
        shut.toolTip = "Close (M-Escape)".withMacKeys
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        bar.frame = NSRect(x: 0, y: 0, width: bounds.width, height: Scale.top)
        web.frame = NSRect(
            x: 0, y: Scale.top, width: bounds.width,
            height: max(0, bounds.height - Scale.top))
        if hintsView.frame != web.frame { putHintsAway() }
        hintsView.frame = web.frame
        let margin = CGFloat(4 * Scale.wide)
        failure.frame = web.frame.insetBy(dx: margin, dy: max(0, web.frame.height / 2 - margin))
    }

    /// Where the server has its page, which it is told of as it goes there by
    /// itself too. Only a change of it is news: until the server has heard
    /// where the page went, it goes on listing the address before.
    func show(_ page: String) {
        if page == listed { return }
        listed = page
        if let at = said.firstIndex(of: page) {
            said.removeSubrange(...at)
        } else if page != address {
            said = []
            load(page)
        }
    }

    /// Tells a server connected to again where it went meanwhile.
    func sayAgain() {
        said = []
        if let listed, listed != address {
            said = [address]
            moved(address)
        }
    }

    /// Goes to an address with no server to say it back.
    func go(to page: String) {
        (listed, said) = (page, [])
        load(page)
    }

    /// Scrolls it by lines, or by half of what it shows, whatever has the keys.
    func scroll(lines: Int) { content.scroll(by: Double(lines) * Self.scroll) }
    func scrollHalf(_ way: Int) { content.scrollHalf(isDown: way > 0) }

    /// Reads the page again where it is.
    func goAgain() { load(address) }

    /// The server's address checked again here, since only these may load. A
    /// blank one is an address bar to type in.
    private func load(_ text: String) {
        address = text
        ask(for: text)
    }

    /// `address` stays what the server knows until a page it wasn't told of
    /// opens, which it is told then.
    private func ask(for text: String) {
        failure.isHidden = true
        if text == Self.blank { return }
        guard let url = URL(string: text), PageAddress.isAllowed(url) else {
            failure.stringValue = "The browser view doesn't open \(text)"
            failure.isHidden = false
            return
        }
        let isPart = PageAddress.isPart(url, of: web.backForwardList.currentItem?.url)
        asked = isPart ? nil : text
        web.load(URLRequest(url: url))
    }

    private func watch() {
        watching = [
            web.observe(\.url) { [weak self] _, _ in self?.wentElsewhere() },
            web.observe(\.title) { [weak self] _, _ in self?.sayAddress() },
            web.observe(\.canGoBack, options: .initial) { [weak self] web, _ in
                self?.back.isEnabled = web.canGoBack
            },
            web.observe(\.canGoForward, options: .initial) { [weak self] web, _ in
                self?.forward.isEnabled = web.canGoForward
            },
        ]
    }

    private func wentElsewhere() {
        sayAddress()
        guard asked == nil, let url = web.url, PageAddress.isAllowed(url), url.absoluteString != address else {
            return
        }
        forgetNote()
        address = url.absoluteString
        said.append(address)
        moved(address)
    }

    /// Where it is, or is going.
    private var current: URL? {
        asked.flatMap { URL(string: $0) } ?? web.url ?? URL(string: address)
    }

    private var isBlank: Bool { address == Self.blank }

    private var isEditing: Bool { field.currentEditor() != nil }

    /// Where it is and its title, or while it is edited, the address alone.
    private func sayAddress() {
        guard !isEditing else { return }
        if let note {
            field.attributedStringValue = NSAttributedString(
                string: note, attributes: [.foregroundColor: NSColor.secondaryLabelColor])
            return
        }
        let url = current
        let port = url?.port.map { ":\($0)" } ?? ""
        let host = (url?.host(percentEncoded: false) ?? "") + port
        let path = url?.path(percentEncoded: false) ?? ""
        let place = NSMutableAttributedString(
            string: host + (path == "/" ? "" : path), attributes: [.foregroundColor: NSColor.labelColor])
        if let title = web.title, !title.isEmpty {
            place.append(
                NSAttributedString(
                    string: " · \(title)", attributes: [.foregroundColor: NSColor.secondaryLabelColor]))
        }
        field.attributedStringValue = place
    }

    // MARK: The keys

    /// Whether what is typed goes to the page or its bar.
    var hasKeys: Bool {
        (window?.firstResponder as? NSView)?.isDescendant(of: self) == true
    }

    func takeKeys() {
        if isBlank { editAddress() } else { window?.makeFirstResponder(web) }
    }

    private var webHasKeys: Bool {
        (window?.firstResponder as? NSView)?.isDescendant(of: web) == true
    }

    override func viewWillMove(toWindow window: NSWindow?) {
        super.viewWillMove(toWindow: window)
        loseKeys()
        keysWatch = window?.observe(\.firstResponder) { [weak self] _, _ in
            if self?.hasKeys == false { self?.loseKeys() }
        }
    }

    private func loseKeys() {
        (asking, waiting, button) = (0, [], nil)
        turn += 1
        putHintsAway()
    }

    /// Takes a key that is the view's, or that may be until the page says;
    /// the rest are the page's. The workspace has its own but for the view's
    /// `M-` ones, `M-;` among them while nothing is bound to it.
    func takes(_ event: NSEvent, _ press: KeyMap.Press, isWorkspaces: Bool, isBound: Bool) -> Bool {
        let key: Key? =
            switch press {
            case .key(let key): key
            case .text: KeyMap.keys(typing: event.characters ?? "").first
            case .program, .mac: nil
            }
        if let key, key.mods.alt, case .act(let act) = keys.press(key), !(isBound && act == .hints) {
            if hints == nil { note = nil }
            perform(act)
            return true
        }
        if isWorkspaces { return false }
        if asking > 0 {
            waiting.append((event, press, key))
            return true
        }
        let isTaken = run((event, press, key))
        if !isTaken { remember(event) }
        return isTaken
    }

    private func run(_ typed: Typed) -> Bool {
        let isCommanding = isEditing && line.map { $0.mode != .insert } ?? false
        let types = hints == nil && button == nil && !isCommanding
        if typed.press == .mac || typed.key?.mods.alt == true && types { return false }
        if note != nil, hints == nil { note = nil }
        let key = typed.key
        if let key, let step = SiteZooms.Step(key) {
            perform(.zoom(step))
            return true
        }
        if hints != nil {
            key.map(pressHint)
            return true
        }
        if !webHasKeys { return pressInBar(key) }
        if button != nil {
            key.map(pressButton)
            return true
        }
        guard let key else { return false }
        let does = keys.press(key)
        switch does {
        case .pages: return false
        case .act(let act): perform(act)
        case .unlessTyping, .copyOrPages:
            ask(content.state, orElse: { [weak self] in self?.give(typed) }) { [weak self] state in
                guard let self else { return }
                if let act = does.act(isTyping: state.isTyping, hasChosen: !state.chosen.isEmpty) {
                    perform(act, chosen: state.chosen)
                } else {
                    give(typed)
                }
            }
        }
        return true
    }

    /// How long a page may take to answer before the keys go on without it.
    private static let patience = 1.0

    /// Asks the page, what is typed until it answers coming after. One stuck
    /// in a script of its own is not waited for long.
    private func ask<Answer>(
        _ ask: (@escaping (Answer) -> Void) -> Void, orElse giveUp: @escaping () -> Void = {},
        _ then: @escaping (Answer) -> Void
    ) {
        asking += 1
        let its = turn
        var isAnswered = false
        ask { [weak self] answer in
            guard let self, its == turn else { return }
            isAnswered = true
            asking -= 1
            then(answer)
            while asking == 0, !waiting.isEmpty {
                let next = waiting.removeFirst()
                if !run(next) { give(next) }
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.patience) { [weak self] in
            guard let self, its == turn, !isAnswered else { return }
            let typed = waiting
            (asking, waiting) = (0, [])
            turn += 1
            giveUp()
            typed.forEach(self.runUnanswered)
        }
    }

    /// The view's own keys work with no answer, the rest being those of what
    /// has the keys: the bar, or the page.
    private func runUnanswered(_ typed: Typed) {
        var keys = PageKeys()
        let isOwn = typed.key.map { if case .act = keys.press($0) { true } else { false } } ?? false
        let isBars = !webHasKeys || button != nil
        if !(isOwn || isBars) || !run(typed) { give(typed) }
    }

    /// Gives a key to what has the keys, or a menu, as the app does.
    private func give(_ typed: Typed) {
        remember(typed.event)
        if typed.press == .mac { NSApp.sendEvent(typed.event) } else { window?.sendEvent(typed.event) }
    }

    /// Whether it had a key already, which comes back when the page has no
    /// use for it.
    func hasGiven(_ event: NSEvent) -> Bool { given.contains { $0 === event } }

    private func remember(_ event: NSEvent) { given = given.suffix(15) + [event] }

    /// A click takes the keys from the bar's button.
    func clicked() { button = nil }

    private func perform(_ act: PageKeys.Act, chosen: String = "") {
        switch act {
        case .back: goBack()
        case .forward: goForward()
        case .close: closePage()
        case .reload: reload()
        case .menu: showMenu()
        case .editAddress: editAddress()
        case .buttons: goToButtons()
        case .zoom(let step): zoom(step)
        case .hints: showHints()
        case .copy: copy(chosen)
        case .find: startFind()
        case .findAgain(let isBack): findAgain(isBack: isBack)
        case .scroll(let isDown): content.scroll(by: isDown ? Self.scroll : -Self.scroll)
        case .scrollHalf(let isDown): content.scrollHalf(isDown: isDown)
        case .scrollToEnd(let isBottom): content.scrollToEnd(isBottom: isBottom)
        case .wait: break
        }
    }

    /// How far `j` and `k` go, as far at any zoom.
    private static let scroll = 80.0

    private func copy(_ text: String) {
        pasteboard.clearContents()
        pasteboard.setString(text, forType: .string)
        note = "Copied \(text.count) characters"
    }

    // MARK: The labels

    private func showHints() {
        ask(content.clickable, orElse: { [weak self] in self?.note = "The page doesn't answer" }) { [weak self] places in
            guard let self else { return }
            putHintsAway()
            hints = PageHints(places)
            guard hints != nil else { return note = "Nothing on the page in sight can be clicked" }
            note = "Type a label to click it · Esc puts them away"
            drawHints()
            let away: NSEvent.EventTypeMask = [.leftMouseDown, .rightMouseDown, .otherMouseDown, .scrollWheel]
            hintsWatch.map(NSEvent.removeMonitor)
            hintsWatch = NSEvent.addLocalMonitorForEvents(matching: away) { [weak self] event in
                self?.putHintsAway()
                return event
            }
        }
    }

    private func drawHints() { hintsView.labels = hints?.left.map { ($0.label, $0.corner) } ?? [] }

    private func putHintsAway() {
        guard hints != nil else { return }
        (hints, note) = (nil, nil)
        hintsWatch.map(NSEvent.removeMonitor)
        hintsWatch = nil
        drawHints()
    }

    /// What was said, or labeled, was of the page before.
    private func forgetNote() {
        putHintsAway()
        if note != nil { note = nil }
    }

    private func pressHint(_ key: Key) {
        switch hints?.press(key) {
        case .narrowed: drawHints()
        case .gone: putHintsAway()
        case .click(let point):
            putHintsAway()
            clicked()
            window?.makeFirstResponder(web)
            content.click(point)
        case .nothing, nil: break
        }
    }

    // MARK: The bar's buttons

    private var stops: [NSView] { [back, forward, again, field, zoom, more, shut].filter { !$0.isHidden } }

    private func goToButtons() {
        window?.makeFirstResponder(web)
        button = button == nil ? back : nil
    }

    /// Past either end the page has the keys again.
    private func step(from: NSView, by: Int) {
        let stops = stops
        let to = (stops.firstIndex(of: from) ?? 0) + by
        button = stops.indices.contains(to) ? stops[to] : nil
    }

    private func pressButton(_ key: Key) {
        guard let its = button else { return }
        switch (key.normalized.code, key.normalized.mods) {
        case (.named("Tab"), Mods()), (.named("Right"), Mods()): step(from: its, by: 1)
        case (.named("BackTab"), Mods()), (.named("Left"), Mods()): step(from: its, by: -1)
        case (.named("Esc"), _), (.function(6), _): button = nil
        case (.char("l"), Mods(ctrl: true)): editAddress()
        case (.named("Enter"), Mods()), (.char(" "), Mods()):
            if its === field { return editAddress() }
            (its as? NSButton)?.performClick(nil)
            if its.isHidden { button = nil }
        default: break
        }
    }

    private func drawButton(_ before: NSView?) {
        before?.layer?.borderWidth = 0
        button?.wantsLayer = true
        button?.layer?.cornerRadius = Scale.round
        button?.layer?.borderWidth = 2
        button?.layer?.borderColor = NSColor.controlAccentColor.cgColor
    }

    // MARK: The address and the find field

    /// A key while either is typed in, which types what isn't taken.
    private func pressInBar(_ key: Key?) -> Bool {
        if isEditing, let mode = line?.mode, mode != .insert {
            key.map(pressInLine)
            return true
        }
        guard let key else { return false }
        if key == Key(.char("u"), Mods(ctrl: true)) {
            (window?.firstResponder as? NSTextView)?.deleteToBeginningOfLine(nil)
            return true
        }
        var typing = PageKeys()
        guard case .act(let act) = typing.press(key) else { return false }
        // It would lose what is typed.
        let isOverTheAddress = act == .buttons && isEditing
        if !isOverTheAddress { perform(act) }
        return true
    }

    private func editAddress() {
        stopFinding()
        (button, note) = (nil, nil)
        field.stringValue = isBlank ? "" : current?.absoluteString ?? address
        line = VimLine(field.stringValue)
        window?.makeFirstResponder(field)
        field.currentEditor()?.selectAll(nil)
        sayMode()
    }

    private func sayMode() {
        aside.isHidden = line == nil
        switch line?.mode {
        case .insert: aside.stringValue = "INSERT"
        case .normal: aside.stringValue = "NORMAL"
        case .visual: aside.stringValue = "VISUAL"
        case nil: aside.stringValue = ""
        }
    }

    /// Puts the address in the field as Vim's keys left it.
    private func drawLine() {
        guard let line, let editor = field.currentEditor() else { return }
        if editor.string != line.string { editor.string = line.string }
        editor.selectedRange = line.selection
        sayMode()
    }

    private func pressInLine(_ key: Key) {
        guard var its = line, let editor = field.currentEditor() else { return }
        switch key.normalized.code {
        case .named("Enter"): return go()
        case .named("Tab"): return leaveAddress(by: 1)
        case .named("BackTab"): return leaveAddress(by: -1)
        default: break
        }
        // A click put the cursor elsewhere.
        if editor.selectedRange != its.selection { its.go(to: editor.selectedRange.location) }
        its.register = pasteboard.string(forType: .string) ?? ""
        let held = its.register
        let does = its.press(key)
        if its.register != held {
            pasteboard.clearContents()
            pasteboard.setString(its.register, forType: .string)
        }
        line = its
        if does == .leave { window?.makeFirstResponder(web) } else { drawLine() }
    }

    /// Tab goes on to the button after it, or before.
    private func leaveAddress(by step: Int) {
        window?.makeFirstResponder(web)
        self.step(from: field, by: step)
    }

    private func startFind() {
        (button, note) = (nil, nil)
        find.stringValue = ""
        aside.stringValue = ""
        window?.makeFirstResponder(web)
        (field.isHidden, find.isHidden, aside.isHidden) = (true, false, false)
        window?.makeFirstResponder(find)
    }

    private func stopFinding() {
        if find.isHidden { return }
        (field.isHidden, find.isHidden, aside.isHidden) = (false, true, true)
        sayAddress()
    }

    /// Finds what is typed so far, from the top, once what was typed before
    /// is found: each starts from what the one before chose.
    private func findTyped() {
        let words = find.stringValue
        if words.isEmpty { aside.stringValue = "" }
        if words.isEmpty || isFinding { return }
        isFinding = true
        content.find(words, isFresh: true) { [weak self] matches in
            guard let self else { return }
            isFinding = false
            let isStill = find.stringValue == words
            if !isStill { return findTyped() }
            if !find.isHidden { aside.stringValue = Self.said(matches) }
        }
    }

    /// Words a frame of the page has are found, but not counted.
    private static func said(_ matches: Int?) -> String {
        switch matches {
        case nil: "no matches"
        case 0: "found"
        case 1: "1 match"
        case let matches?: "\(matches) matches"
        }
    }

    private func keepFound() {
        sought = find.stringValue
        keys.hasFound = !sought.isEmpty
        window?.makeFirstResponder(web)
        stopFinding()
        if keys.hasFound { note = "/\(sought) · n next, N previous" }
    }

    private func findAgain(isBack: Bool) {
        let words = sought
        ask({ [content] in content.find(words, isBack: isBack, isFresh: false, $0) }) { [weak self] matches in
            self?.note =
                matches == nil
                ? "No matches for \(words)" : "/\(words) · \(Self.said(matches)) · n next, N previous"
        }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        let isFind = control === find
        switch selector {
        case #selector(NSResponder.insertNewline(_:)): isFind ? keepFound() : go()
        case #selector(NSResponder.cancelOperation(_:)) where isFind,
            #selector(NSResponder.deleteBackward(_:)) where isFind && textView.string.isEmpty:
            window?.makeFirstResponder(web)
            stopFinding()
        case #selector(NSResponder.cancelOperation(_:)):
            line?.leaveInsert(textView.string, cursor: textView.selectedRange().upperBound)
            drawLine()
        case #selector(NSResponder.insertTab(_:)) where !isFind: leaveAddress(by: 1)
        case #selector(NSResponder.insertBacktab(_:)) where !isFind: leaveAddress(by: -1)
        default: return false
        }
        return true
    }

    func controlTextDidChange(_ notification: Notification) {
        if notification.object as? NSTextField === find { return findTyped() }
        guard let mode = line?.mode, mode != .insert, let editor = field.currentEditor() else { return }
        line?.took(editor.string)
        drawLine()
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        if notification.object as? NSTextField === find { return stopFinding() }
        DispatchQueue.main.async { [weak self] in
            guard let self, !isEditing else { return }
            line = nil
            if find.isHidden { sayMode() }
            sayAddress()
        }
    }

    private func go() {
        let text = field.stringValue
        window?.makeFirstResponder(web)
        typed(text)
        sayAddress()
    }

    // MARK: The bar

    private func button(_ symbol: String, _ says: String, _ action: Selector) -> NSButton {
        let image = NSImage(systemSymbolName: symbol, accessibilityDescription: says) ?? NSImage()
        let button = PointedButton(image: image, target: self, action: action)
        button.isBordered = false
        button.toolTip = says
        button.contentTintColor = .secondaryLabelColor
        button.widthAnchor.constraint(equalToConstant: Scale.button).isActive = true
        button.heightAnchor.constraint(equalToConstant: Scale.button).isActive = true
        return button
    }

    /// Whether the word of one that didn't open stays until it is left.
    private var isLasting = false
    /// Whether a page is still shown under it.
    private var hasPageUnder: Bool { !failure.isHidden && isLasting && web.url != nil }

    private func offerBack() {
        guard hasPageUnder else { return }
        failure.stringValue += "\n" + "M-[ goes back to the page before".withMacKeys
        back.isEnabled = true
    }

    /// Back from a page that didn't open is the one still shown.
    @objc private func goBack() {
        guard hasPageUnder else { return _ = web.goBack() }
        asked = nil
        failure.isHidden = true
        back.isEnabled = web.canGoBack
        wentElsewhere()
    }

    @objc private func goForward() { web.goForward() }
    @objc private func closePage() { close() }
    @objc private func findOnPage() { startFind() }

    @objc private func reload() {
        if let asked { ask(for: asked) } else if web.url == nil { load(address) } else {
            failure.isHidden = true
            web.reload()
        }
    }

    @objc private func openInBrowser() {
        if let url = current { openLink(url, pane) }
    }

    @objc private func copyAddress() {
        pasteboard.clearContents()
        pasteboard.setString(current?.absoluteString ?? address, forType: .string)
    }

    @objc private func showMenu() {
        let menu = NSMenu()
        let item = { (title: String, action: Selector) in
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            menu.addItem(item)
        }
        item("Open in Your Browser", #selector(openInBrowser))
        item("Copy Address", #selector(copyAddress))
        item("Find on the Page…", #selector(findOnPage))
        menu.addItem(.separator())
        item("Zoom In", #selector(makeTextLarger))
        item("Zoom Out", #selector(makeTextSmaller))
        item("Usual Size", #selector(makeTextUsualSize))
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: more.bounds.maxY + Scale.fieldGap), in: more)
    }

    // The View menu's, which come here while the page has the keys.
    @objc func makeTextLarger(_ sender: Any?) { zoom(.larger) }
    @objc func makeTextSmaller(_ sender: Any?) { zoom(.smaller) }
    @objc func makeTextUsualSize(_ sender: Any?) { zoom(.usual) }

    /// Told to the other pages, one of which may be of the same site.
    private static let zoomed = Notification.Name("switchboard.page.zoomed")

    /// Zooms the site, which stays so.
    private func zoom(_ step: SiteZooms.Step) {
        let to = SiteZooms.zoom(percent, step)
        if to == percent { return }
        show(zoom: to)
        guard let zooms else { return }
        do {
            try zooms.keep(to, of: web.url)
            NotificationCenter.default.post(name: Self.zoomed, object: self)
        } catch {
            note = "Couldn't keep the site's zoom in \(zooms.file.path): \(error.localizedDescription)"
        }
    }

    private func readZoom() { show(zoom: zooms?.zoom(of: web.url) ?? percent) }

    /// The labels go, being where things were.
    private func show(zoom to: Int) {
        if to == percent { return }
        putHintsAway()
        percent = to
        web.pageZoom = Double(to) / 100
        zoom.title = "\(to)%"
        zoom.isHidden = to == 100
        if zoom.isHidden, button === zoom { button = nil }
    }

    // MARK: Where it may go

    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        let url = action.request.url
        if action.targetFrame?.isMainFrame == false {
            return decisionHandler(PageAddress.isAllowedInFrame(url) ? .allow : .cancel)
        }
        let isClicked = action.navigationType == .linkActivated
        let isForBrowser =
            isClicked && (action.modifierFlags.contains(.command) || !PageAddress.isAllowed(url))
        if isForBrowser, let link = url.flatMap({ WebLink.url($0.absoluteString) }) {
            openLink(link, pane)
            return decisionHandler(.cancel)
        }
        let isAllowed = PageAddress.isAllowed(url)
        if isAllowed, !action.shouldPerformDownload { return decisionHandler(.allow) }
        decisionHandler(.cancel)
        // A page trying another app's address by itself says nothing.
        guard isClicked || asked != nil else { return }
        let why = isAllowed ? "is a download" : "isn't an https:// page or one on this computer"
        refuse(url, why)
    }

    func webView(
        _ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
        decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
    ) {
        if response.canShowMIMEType { return decisionHandler(.allow) }
        decisionHandler(.cancel)
        if response.isForMainFrame { refuse(response.response.url, "isn't something it can show") }
    }

    /// Says why a page isn't opened: for good when it was asked for, else
    /// over the page a moment. The one still shown goes on as the tab's.
    private func refuse(_ url: URL?, _ why: String) {
        failure.stringValue = "The browser view didn't open \(url?.absoluteString ?? "it"): it \(why)"
        failure.isHidden = false
        isLasting = asked != nil
        let isPassing = !isLasting
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            asked = nil
            wentElsewhere()
            offerBack()
        }
        guard isPassing else { return }
        let said = failure.stringValue
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in
            if self?.failure.stringValue == said { self?.failure.isHidden = true }
        }
    }

    func webView(
        _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: Error
    ) {
        let error = error as NSError
        let isGivenUp = error.domain == NSURLErrorDomain && error.code == NSURLErrorCancelled
        // WebKit's own is for a policy that canceled it, which said why.
        let failed = (error.userInfo[NSURLErrorFailingURLErrorKey] as? URL)?.absoluteString
        if isGivenUp || error.domain == "WebKitErrorDomain" {
            if let asked, failed == nil || URL(string: asked) == URL(string: failed ?? "") {
                self.asked = nil
                wentElsewhere()
            }
            return
        }
        asked = failed ?? asked
        sayAddress()
        failure.stringValue = "The page didn't open: \(error.localizedDescription)"
        failure.isHidden = false
        isLasting = true
        offerBack()
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        failure.isHidden = true
        content.opened()
        forgetNote()
        readZoom()
        let wasSent = asked != nil && web.url?.absoluteString == address && address == listed
        asked = nil
        back.isEnabled = web.canGoBack
        // One opened where the server has it is said too, to be counted.
        if wasSent { moved(address) } else { wentElsewhere() }
    }

    /// Read again, unless it stops as soon as it is.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        let isStopping = stopped.map { Date().timeIntervalSince($0) < 30 } ?? false
        stopped = Date()
        guard isStopping else { return _ = webView.reload() }
        isLasting = false
        failure.stringValue = "The page keeps stopping. ⌃R reads it again"
        failure.isHidden = false
    }
}

/// The links the app opens: a program in a pane can name any address, and
/// only a web page's or a mail's is safe to hand to the system.
enum WebLink {
    static func url(_ address: String) -> URL? {
        guard let url = URL(string: address), let scheme = url.scheme?.lowercased(),
            ["https", "http", "mailto"].contains(scheme)
        else { return nil }
        return url
    }
}
