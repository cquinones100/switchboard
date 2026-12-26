import AppKit
import SwitchboardKit

/// What the window shows while it has no workspace: a line saying how the
/// server is, what to know about it below, which can be selected and copied,
/// and a button for what there is to do.
final class StatusView: NSView {
    private let heading = NSTextField(labelWithString: "")
    private let detail = NSTextField(wrappingLabelWithString: "")
    private let button = PointedButton(title: "", target: nil, action: nil)
    private let act: (Status.Remedy) -> Void
    private var remedy: Status.Remedy?

    init(act: @escaping (Status.Remedy) -> Void) {
        self.act = act
        super.init(frame: .zero)
        heading.font = .systemFont(ofSize: Scale.title, weight: .semibold)
        detail.textColor = .secondaryLabelColor
        detail.isSelectable = true
        button.target = self
        button.action = #selector(press)
        button.bezelStyle = .rounded
        button.keyEquivalent = "\r"
        let stack = NSStackView(views: [heading, detail, button])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = Scale.wide
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.widthAnchor.constraint(equalToConstant: 440),
        ])
    }

    required init?(coder: NSCoder) { nil }

    func show(_ status: Status) {
        heading.stringValue = status.title
        detail.stringValue = status.detail
        remedy = status.remedy
        button.title = status.remedy?.rawValue ?? ""
        button.isHidden = status.remedy == nil
    }

    @objc private func press() {
        if let remedy { act(remedy) }
    }
}
