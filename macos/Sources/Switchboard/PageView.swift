import AppKit
import SwitchboardKit

/// Over a browser view's pane, under its header line: the page's address,
/// and a button opening it in your browser, since the server sends the app
/// no picture of the page.
final class PageView: NSView {
    private let address = NSTextField(labelWithString: "")
    private let button = NSButton(title: "Open in Your Browser", target: nil, action: nil)
    private var url: URL?
    private var pane: Int?
    var open: (URL, Int?) -> Void = { _, _ in }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        address.lineBreakMode = .byTruncatingMiddle
        address.textColor = .secondaryLabelColor
        address.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.target = self
        button.action = #selector(pressed)
        button.bezelStyle = .rounded
        let stack = NSStackView(views: [address, button])
        stack.orientation = .vertical
        stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -32),
        ])
    }

    required init?(coder: NSCoder) { nil }

    func show(_ page: Page, background: RGB) {
        layer?.backgroundColor = background.cgColor
        address.stringValue = page.address
        url = WebLink.url(page.address)
        pane = page.pane
        button.isHidden = url == nil
    }

    /// Only its button takes the mouse; the rest is the pane's.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === button ? hit : nil
    }

    @objc private func pressed() {
        if let url { open(url, pane) }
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
