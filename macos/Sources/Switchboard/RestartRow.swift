import AppKit
import SwiftUI
import SwitchboardKit

/// Switchboard's restart at the top of the sidebar, as the terminal's build
/// row has it: the stage it is at, then the build it came to, or that it
/// failed until that is read. A click opens its steps beside it.
struct RestartRow: View {
    @Environment(\.look) private var look
    let restart: Core.Restart
    let isChosen: Bool
    let isLit: Bool
    /// Where it was last drawn, which its steps open beside.
    let place: Caret
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            HStack(spacing: Scale.space) {
                mark.frame(width: Scale.pill)
                Text(restart.words).font(.system(size: Scale.plain, weight: .medium)).foregroundStyle(color).layoutPriority(1)
                if let note = restart.note {
                    Text(note).font(.system(size: Scale.small)).foregroundStyle(isLit ? .white.opacity(0.8) : look.quiet)
                }
                if let portion = restart.portion { ProgressView(value: portion).controlSize(.small) }
                Spacer(minLength: 0)
                TimelineView(.periodic(from: .now, by: 1)) { now in
                    if let taken = restart.taken(by: now.date) {
                        Text(taken).font(.system(size: Scale.small).monospacedDigit())
                            .foregroundStyle(isLit ? .white.opacity(0.8) : look.quiet)
                    }
                }
                .layoutPriority(1)
            }
            .lineLimit(1).padding(.horizontal, Scale.pad).frame(height: Scale.row)
            .background(isLit ? look.ring : isChosen ? look.lit : .clear, in: RoundedRectangle(cornerRadius: Scale.round))
            .background {
                GeometryReader { room in
                    let at = room.frame(in: .global)
                    Color.clear.onChange(of: at, initial: true) { place.rect = at }
                }
            }
        }
        .buttonStyle(Bare()).focusable(false).lit()
        .padding(.horizontal, Scale.pad).padding(.bottom, Scale.fieldGap)
        .accessibilityLabel([restart.words, restart.note].compactMap { $0 }.joined(separator: ", "))
    }

    @ViewBuilder private var mark: some View {
        switch restart.state {
        case .going: ProgressView().controlSize(.mini)
        case .done: Image(systemName: "checkmark.circle").foregroundStyle(color)
        case .failed: Image(systemName: "xmark.circle").foregroundStyle(color)
        }
    }

    private var color: Color {
        if isLit { return .white }
        return switch restart.state {
        case .going: look.text
        case .done: .green
        case .failed: .red
        }
    }
}

/// Each step of the restart, and what stopped it.
struct RestartStepsView: View {
    @Environment(\.look) private var look
    let restart: Core.Restart

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.space) {
            Text(restart.hasFailed ? restart.words : "Restarting Switchboard").font(.system(size: Scale.text, weight: .semibold))
            if let head = restart.head { Text(head).font(.system(size: Scale.small)).foregroundStyle(look.quiet) }
            TimelineView(.periodic(from: .now, by: 1)) { now in
                VStack(alignment: .leading, spacing: Scale.space) {
                    ForEach(restart.steps, id: \.stage) { step in
                        HStack(spacing: Scale.space) {
                            mark(step.state).frame(width: Scale.pill)
                            Text(step.words).foregroundStyle(step.state == .toCome ? look.quiet : look.text)
                            Text(step.note(by: now.date)).foregroundStyle(look.quiet).monospacedDigit()
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            if let portion = restart.portion { ProgressView(value: portion) }
            if let failure = restart.failure {
                Text(failure).font(.system(size: Scale.small, design: .monospaced)).foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .font(.system(size: Scale.plain)).foregroundStyle(look.text)
        .padding(Scale.wide).frame(width: restart.hasFailed ? 520 : 320, alignment: .leading)
    }

    @ViewBuilder private func mark(_ state: Core.Restart.Step.State) -> some View {
        switch state {
        case .toCome: Image(systemName: "circle").foregroundStyle(look.quiet)
        case .going: ProgressView().controlSize(.mini)
        case .done: Image(systemName: "checkmark.circle").foregroundStyle(.green)
        case .failed: Image(systemName: "xmark.circle").foregroundStyle(.red)
        }
    }
}

/// Puts the steps up in a popover beside the row, which never has the keys:
/// they stay with what had them.
final class RestartSteps {
    /// What closes them, as a press anywhere else in the app does.
    static let closes = Key(.named("Esc"), Mods(alt: true))

    /// Where the row was last drawn, from its window's top left.
    let row = Caret()
    private var popover: NSPopover?
    private let host = NSHostingView(rootView: AnyView(EmptyView()))
    private var observer: Any?

    deinit { observer.map(NotificationCenter.default.removeObserver) }

    var isUp: Bool { popover != nil }

    /// Shows them beside the row in `view`, or takes them away.
    func show(_ restart: Core.Restart?, in view: NSView, look: Look) {
        guard let restart, let window = view.window else {
            popover?.close()
            popover = nil
            return
        }
        host.rootView = AnyView(RestartStepsView(restart: restart).environment(\.look, look))
        if let popover {
            popover.contentSize = host.fittingSize
            return
        }
        let holder = NSViewController()
        holder.view = host
        let popover = NSPopover()
        popover.behavior = .applicationDefined
        popover.animates = false
        popover.contentViewController = holder
        popover.contentSize = host.fittingSize
        popover.appearance = window.appearance
        self.popover = popover
        popover.show(relativeTo: rect(in: view), of: view, preferredEdge: .maxX)
        // A click on them makes their window key.
        observer.map(NotificationCenter.default.removeObserver)
        observer = NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification, object: host.window, queue: nil
        ) { [weak window] _ in window?.makeKey() }
        if host.window?.isKeyWindow == true { window.makeKey() }
    }

    private func rect(in view: NSView) -> NSRect {
        guard let window = view.window else { return .zero }
        var at = row.rect
        at.origin.y = window.frame.height - at.maxY
        return view.convert(at, from: nil)
    }

    /// Whether a press closes them: one anywhere, on them too, but on their
    /// row, which closes them itself.
    func isClosed(by event: NSEvent, in view: NSView) -> Bool {
        guard isUp, [.leftMouseDown, .rightMouseDown].contains(event.type) else { return false }
        return event.window !== view.window || !rect(in: view).contains(view.convert(event.locationInWindow, from: nil))
    }
}
