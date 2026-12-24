import AppKit
import SwitchboardKit
@preconcurrency import WebKit

/// The page of a tab's browser view, in the view's pane: WebKit's own,
/// loaded from its address, with a bar to go by (board 234). It says where
/// the page goes, so the tab's page is the same one wherever it is shown.
final class PageView: NSView, WKNavigationDelegate, NSSearchFieldDelegate {
    /// The pages' cookies and sign-ins, kept apart from any browser's.
    private static let store = WKWebsiteDataStore(
        forIdentifier: UUID(uuidString: "5B1B8A52-7C0E-4F0B-9E43-2D6C1F7A90C4")!)
    private static let barHeight = 36.0
    private static let blank = "about:blank"

    let pane: Int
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

    private let web: WKWebView
    private let dialogs = PageDialogs()
    /// When its process last stopped by itself.
    private var stopped: Date?
    private let bar = NSStackView()
    private let field = NSTextField()
    private let find = NSSearchField()
    private let failure = NSTextField(wrappingLabelWithString: "")
    private lazy var back = button("chevron.left", "Back", #selector(goBack))
    private lazy var forward = button("chevron.right", "Forward", #selector(goForward))
    private lazy var again = button("arrow.clockwise", "Read the page again (⌃R)", #selector(reload))
    private lazy var zoom = NSButton(title: "", target: self, action: #selector(makeTextUsualSize))
    private lazy var more = button("ellipsis", "More (⌃O)", #selector(showMenu))
    private lazy var shut = button("xmark", "Close", #selector(closePage))
    private var watching: [NSKeyValueObservation] = []

    init(
        pane: Int, moved: @escaping (String) -> Void, typed: @escaping (String) -> Void,
        openLink: @escaping (URL, Int?) -> Void, close: @escaping () -> Void
    ) {
        (self.pane, self.moved, self.typed) = (pane, moved, typed)
        (self.openLink, self.close) = (openLink, close)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = Self.store
        // Sites that ask for a browser they know are told WebKit's.
        configuration.applicationNameForUserAgent = "Version/17.4 Safari/605.1.15"
        configuration.preferences.isElementFullscreenEnabled = true
        web = WKWebView(frame: .zero, configuration: configuration)
        super.init(frame: .zero)
        wantsLayer = true
        web.navigationDelegate = self
        web.uiDelegate = dialogs
        web.allowsBackForwardNavigationGestures = true
        web.allowsMagnification = true
        field.delegate = self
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
        find.widthAnchor.constraint(equalToConstant: 180).isActive = true
        zoom.bezelStyle = .inline
        zoom.isHidden = true
        for view in [back, forward, again, field, zoom, find, more, shut] {
            bar.addArrangedSubview(view)
        }
        bar.spacing = 6
        bar.edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10)
        failure.isHidden = true
        failure.alignment = .center
        failure.textColor = .labelColor
        failure.drawsBackground = true
        failure.backgroundColor = .windowBackgroundColor
        for view in [bar, web, failure] { addSubview(view) }
        sayKeys()
        watch()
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
        bar.frame = NSRect(x: 0, y: 0, width: bounds.width, height: Self.barHeight)
        web.frame = NSRect(
            x: 0, y: Self.barHeight, width: bounds.width,
            height: max(0, bounds.height - Self.barHeight))
        failure.frame = web.frame.insetBy(dx: 40, dy: max(0, web.frame.height / 2 - 40))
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

    /// The view's own keys, the rest being the page's.
    func press(_ key: Key) -> Bool {
        switch (key.code, key.mods) {
        case (.char("["), Mods(alt: true)): goBack()
        case (.char("]"), Mods(alt: true)): goForward()
        case (.named("Esc"), Mods(alt: true)): closePage()
        case (.char("l"), Mods(ctrl: true)): editAddress()
        case (.char("f"), Mods(ctrl: true)): startFind()
        case (.char("r"), Mods(ctrl: true)): reload()
        case (.char("o"), Mods(ctrl: true)): showMenu()
        default: return false
        }
        return true
    }

    private func editAddress() {
        field.stringValue = isBlank ? "" : current?.absoluteString ?? address
        window?.makeFirstResponder(field)
        field.currentEditor()?.selectAll(nil)
    }

    private func startFind() {
        find.isHidden = false
        window?.makeFirstResponder(find)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.insertNewline(_:)):
            control === find ? findNext(isBack: NSEvent.modifierFlags.contains(.shift)) : go()
        case #selector(NSResponder.cancelOperation(_:)):
            if control === find { find.isHidden = true }
            takeKeys()
            sayAddress()
        default: return false
        }
        return true
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        if notification.object as? NSTextField === field {
            DispatchQueue.main.async { [weak self] in self?.sayAddress() }
        }
    }

    private func go() {
        let text = field.stringValue
        window?.makeFirstResponder(web)
        typed(text)
        sayAddress()
    }

    private func findNext(isBack: Bool) {
        let how = WKFindConfiguration()
        how.backwards = isBack
        web.find(find.stringValue, configuration: how) { if !$0.matchFound { Beep.play() } }
    }

    // MARK: The bar

    private func button(_ symbol: String, _ says: String, _ action: Selector) -> NSButton {
        let image = NSImage(systemSymbolName: symbol, accessibilityDescription: says) ?? NSImage()
        let button = NSButton(image: image, target: self, action: action)
        button.isBordered = false
        button.toolTip = says
        button.contentTintColor = .secondaryLabelColor
        button.widthAnchor.constraint(equalToConstant: 22).isActive = true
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
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(current?.absoluteString ?? address, forType: .string)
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
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: more.bounds.maxY + 4), in: more)
    }

    // The View menu's, which come here while the page has the keys.
    @objc func makeTextLarger(_ sender: Any?) { setZoom(web.pageZoom * 1.1) }
    @objc func makeTextSmaller(_ sender: Any?) { setZoom(web.pageZoom / 1.1) }
    @objc func makeTextUsualSize(_ sender: Any?) { setZoom(1) }

    private func setZoom(_ by: CGFloat) {
        let near = abs(by - 1) < 0.04 ? 1 : by
        web.pageZoom = min(max(near, 0.3), 4)
        zoom.title = "\(Int((web.pageZoom * 100).rounded()))%"
        zoom.isHidden = web.pageZoom == 1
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
