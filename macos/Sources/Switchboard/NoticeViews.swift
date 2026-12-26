import AppKit
import SwiftUI
import SwitchboardKit

/// A source's symbol on its color, as Notification Center shows an app's
/// (board 262).
private struct SourceIcon: View {
    let source: String
    let kind: MissionControl.NoticeRow.Kind
    var side = Scale.face

    var body: some View {
        look.frame(width: side, height: side)
            .background(color, in: RoundedRectangle(cornerRadius: side / 4))
            .foregroundStyle(.white).accessibilityLabel(source)
    }

    @ViewBuilder private var look: some View {
        if source == "Calendar" {
            Text(Date.now, format: .dateTime.day()).font(.system(size: side / 2, weight: .semibold))
        } else {
            Image(systemName: symbol).font(.system(size: side / 2, weight: .semibold))
        }
    }

    private var symbol: String {
        if kind == .failing { return "xmark" }
        return switch source {
        case "Slack": "number"
        case "Inbox": "tray.fill"
        case "PRs": "arrow.triangle.branch"
        case "Autopilot": "arrow.triangle.2.circlepath"
        case "Routines": "clock.fill"
        case "Notes": "note.text"
        case "Tabs": "rectangle.stack.fill"
        default: "bell.fill"
        }
    }

    private var color: Color {
        if kind == .failing { return Color(red: 0.85, green: 0.33, blue: 0.31) }
        return switch source {
        case "Slack": Color(red: 0.48, green: 0.24, blue: 0.62)
        case "Inbox": Color(red: 0.36, green: 0.42, blue: 0.84)
        case "PRs": Color(red: 0.19, green: 0.63, blue: 0.31)
        case "Autopilot": Color(red: 0.37, green: 0.36, blue: 0.90)
        case "Calendar": Color(red: 1, green: 0.27, blue: 0.23)
        case "Routines": Color(red: 0.16, green: 0.55, blue: 0.62)
        case "Notes": Color(red: 0.80, green: 0.58, blue: 0.10)
        default: Color(nsColor: .systemGray)
        }
    }
}

/// A notification's card, or its source's heading: over the cards, or a
/// folded source's stack.
struct NoticeRowView: View {
    let row: MissionControl.Row
    let notice: MissionControl.NoticeRow
    /// Given, so that how long ago it says goes on.
    let age: String
    let isChosen: Bool
    /// Whether its words are read here, with nothing beside the list.
    let isOpen: Bool
    let hasKeys: Bool

    var body: some View {
        if let heading = notice.heading {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Text(notice.source)
                    Spacer(minLength: Scale.space)
                    Text("\(heading.count)")
                }
                .font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary)
                .padding(.horizontal, Scale.pad).frame(height: Scale.head)
                .background {
                    if isChosen, !heading.isFolded { RoundedRectangle(cornerRadius: Scale.round).fill(.quaternary) }
                }
                .modifier(Ring(isOn: isChosen && hasKeys && !heading.isFolded, radius: Scale.round))
                if heading.isFolded { stack(heading) }
            }
            .padding(.top, Scale.headGap).padding(.bottom, heading.isFolded ? Scale.gap : Scale.headGap)
        } else {
            card(title: row.title, kind: notice.kind, says: row.right)
                .opacity(row.isDimmed ? 0.6 : 1)
                .padding(.bottom, Scale.space)
        }
    }

    private func stack(_ heading: MissionControl.NoticeRow.Heading) -> some View {
        card(title: heading.newest.title, kind: heading.newest.kind, says: heading.newest.says)
            .opacity(heading.newest.isDimmed ? 0.6 : 1)
            .padding(.bottom, heading.count > 1 ? Scale.gap : 0)
            .background {
                if heading.count > 1 {
                    // The edge of the one under it.
                    RoundedRectangle(cornerRadius: Scale.corner).fill(Color(nsColor: .controlBackgroundColor))
                        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
                        .padding(.horizontal, Scale.pad).padding(.top, Scale.pad)
                }
            }
    }

    private func card(title: String, kind: MissionControl.NoticeRow.Kind, says: String) -> some View {
        HStack(alignment: .top, spacing: Scale.pad) {
            SourceIcon(source: notice.source, kind: kind).padding(.top, Scale.lead)
            VStack(alignment: .leading, spacing: Scale.lead) {
                HStack(alignment: .firstTextBaseline) {
                    Text(title.withMacKeys).fontWeight(.semibold).lineLimit(1)
                    Spacer(minLength: Scale.space)
                    Text([says, age].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.system(size: Scale.small)).monospacedDigit().foregroundStyle(.secondary).fixedSize()
                }
                ForEach(row.under, id: \.self) { line in
                    Text(line.withMacKeys).font(.system(size: Scale.plain)).foregroundStyle(.secondary)
                        .lineLimit(isOpen ? 6 : 2).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, Scale.pad).padding(.vertical, Scale.space)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(isChosen ? AnyShapeStyle(Color.accentColor.opacity(0.14)) : AnyShapeStyle(.clear))
        .background(Color(nsColor: .controlBackgroundColor))
        .clipShape(RoundedRectangle(cornerRadius: Scale.corner))
        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
        .modifier(Ring(isOn: isChosen && hasKeys, radius: Scale.corner))
    }
}

/// The chosen notification whole, as the view it came from shows it: a Slack
/// message's thread and what it names of your work, or its own words.
struct NoticePane: View {
    let source: MissionControl.NoticeRow
    let reply: Core.Reply?
    let control: MissionControl
    let faces: [Core.PictureId: CGImage]
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            switch reply {
            case .notice(let whole):
                head(whole)
                Divider().padding(.vertical, Scale.wide)
                text(whole)
                NoticeButtons(buttons: whole.buttons, target: whole.target, act: act).padding(.top, Scale.wide)
            case .refused(let why): Text(why).foregroundStyle(.secondary).textSelection(.enabled)
            default: Text("Loading…").foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .modifier(Ring(isOn: control.focus == .beside, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private func head(_ whole: Core.WholeNotice) -> some View {
        HStack(spacing: Scale.pad) {
            SourceIcon(
                source: source.source, kind: source.heading?.newest.kind ?? source.kind, side: 34)
            VStack(alignment: .leading, spacing: Scale.lead) {
                Text(whole.place.withMacKeys).font(.system(size: Scale.title, weight: .bold)).lineLimit(2)
                if !whole.facts.isEmpty {
                    Text(whole.facts).font(.system(size: Scale.plain)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
        }
        .textSelection(.enabled)
    }

    private func text(_ whole: Core.WholeNotice) -> some View {
        let scroll = control.beside
        return GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                VStack(alignment: .leading, spacing: Scale.wide) {
                    if let thread = whole.thread {
                        SlackMessages(
                            thread: thread, markFailed: nil, tabs: control.parts.tabs, pictures: faces,
                            play: control.isListed(thread) ? { show($0, of: thread) } : nil)
                    }
                    if !whole.text.isEmpty { LinkedText(linked(whole.text.withMacKeys)).lineSpacing(Scale.leading) }
                    SlackWork(tickets: whole.tickets, events: [], tabs: control.parts.tabs)
                }
                .textSelection(.enabled)
                // A hosting view of its own, which takes no environment.
                .environment(\.openURL, OpenURLAction { url in
                    act(whole.offer(opening: url).map { .offer($0, on: whole.target) } ?? .open(url))
                    return .handled
                })
                .font(.system(size: Scale.text)).padding(.trailing, Scale.pad)
                .frame(width: room.size.width, alignment: .topLeading)
            }
        }
    }

    private func show(_ file: String, of thread: Core.SlackThread) {
        act(.offer(MissionControl.showing(file: file), on: .item(view: MissionControl.slack, item: thread.item)))
    }
}

/// What a notification's own buttons do: go to what it is about or dismiss it.
struct NoticeButtons: View {
    let buttons: [Core.NoticeButton]
    let target: Core.Target
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        HStack(spacing: Scale.pad) {
            ForEach(Array(buttons.enumerated()), id: \.offset) { at, button in
                let isFirst = at == 0 && button.offer.action != "dismiss"
                Button { act(.offer(button.offer, on: target)) } label: {
                    Text(button.words).fontWeight(.medium)
                        .foregroundStyle(isFirst ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                        .padding(.horizontal, Scale.wide).frame(height: Scale.field)
                        .background(
                            isFirst ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.quaternary),
                            in: RoundedRectangle(cornerRadius: Scale.round))
                }
                .buttonStyle(Bare()).focusable(false).lit()
            }
        }
    }
}

/// What another view shows of what a notification is about, over the
/// notification's own buttons.
struct NoticeOver<Shown: View>: View {
    let buttons: [Core.NoticeButton]
    let target: Core.Target
    let act: (MissionControlView.Act) -> Void
    @ViewBuilder let shown: Shown

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            shown
            if !buttons.isEmpty {
                Divider()
                NoticeButtons(buttons: buttons, target: target, act: act).padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
            }
        }
    }
}

extension MissionControl.NoticeRow {
    /// The menu of the notification shown beside it.
    var menu: MissionControlView.Act { heading.map { .newestMenu($0.newest) } ?? .itemMenu }
}

extension Core.WholeNotice {
    fileprivate var target: Core.Target { .item(view: MissionControl.notifications, item: item) }
}

/// Words with their links to press and whoever they mention marked.
private func linked(_ text: String) -> AttributedString {
    var marked = AttributedString(text)
    let whole = NSRange(text.startIndex..., in: text)
    let links = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
    for found in links?.matches(in: text, range: whole) ?? [] {
        guard let url = found.url, ["http", "https"].contains(url.scheme), let at = Range(found.range, in: marked)
        else { continue }
        marked[at].link = url
    }
    for found in text.matches(of: #/(?:^|\s)(@[\w.\-]+)/#) {
        guard let at = Range(NSRange(found.output.1.startIndex..<found.output.1.endIndex, in: text), in: marked)
        else { continue }
        marked[at].foregroundColor = .accentColor
    }
    return marked
}
