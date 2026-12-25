import SwiftUI
import SwitchboardKit

/// Which row the mouse chooses: the one it moves onto, never one the keys
/// scrolled under it.
private struct Follows: ViewModifier {
    let isChosen: Bool
    let choose: () -> Void
    private static var last = NSPoint.zero

    func body(content: Content) -> some View {
        content.onContinuousHover { phase in
            guard case .active = phase else { return }
            let now = NSEvent.mouseLocation
            defer { Follows.last = now }
            if now != Follows.last, !isChosen { choose() }
        }
    }
}

private struct KeyLabel: View {
    @Environment(\.look) private var look
    let key: String
    var isOnAccent = false

    var body: some View {
        Text(key.withMacKeys)
            .font(.system(size: 11.5, design: .monospaced))
            .foregroundStyle(isOnAccent ? look.onAccent : look.dim)
    }
}

private struct Facts: View {
    @Environment(\.look) private var look
    let facts: [Fact]

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(Array(facts.enumerated()), id: \.offset) { _, fact in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if !fact.label.isEmpty {
                        Text(fact.label).foregroundStyle(look.yellow)
                            .font(.system(size: 11.5, design: .monospaced))
                    }
                    Text(fact.words.withMacKeys).foregroundStyle(look.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .font(.system(size: 12))
    }
}

/// A menu: board 235.
struct MenuBoxView: View {
    @Environment(\.look) private var look
    let menu: MenuBox
    let act: (BoxAct) -> Void

    private static let row = 26.0, heading = 24.0

    /// The options scroll in what a long request above them leaves, never
    /// the request, which an option may approve.
    private var most: CGFloat {
        let lines = menu.body.split(separator: "\n", omittingEmptySubsequences: false).count
        return max(140, 420 - CGFloat(max(0, lines - 6)) * 15)
    }

    /// Room for the server's 72 columns where a line needs it.
    private var width: CGFloat {
        let lines = menu.body.split(separator: "\n").map(\.count)
        let labels = menu.options.map { $0.label.count + $0.aside.count }
        return (lines.max() ?? 0) > 42 || (labels.max() ?? 0) > 42 ? 560 : 340
    }

    private func height(_ option: MenuBox.Option) -> CGFloat {
        Self.row + (option.detail.isEmpty ? 0 : 16)
    }

    private var height: CGFloat {
        let headed = menu.options.filter { $0.heading != nil }.count
        return menu.options.reduce(0) { $0 + height($1) } + CGFloat(headed) * Self.heading
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !menu.title.isEmpty {
                Text(menu.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(look.text)
            }
            if !menu.body.isEmpty {
                Text(menu.body).font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(look.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            search
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(menu.options.enumerated()), id: \.offset) { at, option in
                            if let heading = option.heading {
                                Text(heading).font(.system(size: 11, weight: .semibold))
                                    .foregroundStyle(look.dim).padding(.horizontal, 8)
                                    .frame(height: Self.heading, alignment: .bottomLeading)
                            }
                            row(option, at).id(at)
                        }
                    }
                }
                .frame(height: min(height, most))
                .onChange(of: menu.chosen, initial: true) { scroll.scrollTo(menu.chosen) }
            }
            if let about = menu.about {
                Divider()
                Text(about.heading).font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(look.text)
                Facts(facts: about.facts)
            }
            if !menu.under.isEmpty { Facts(facts: menu.under) }
            if let foot = menu.foot { Facts(facts: [foot]) }
        }
        .padding(12)
        .frame(width: width)
    }

    private var search: some View {
        HStack {
            TypedText(typed: menu.search, placeholder: "Filter").font(.system(size: 12.5))
            if menu.search == nil {
                KeyLabel(key: "/")
            } else {
                Text("\(menu.options.count)/\(menu.of)").font(.system(size: 11))
                    .foregroundStyle(look.dim)
            }
        }
        .padding(.horizontal, 8).frame(height: 26)
        .background(look.field, in: RoundedRectangle(cornerRadius: 6)).pointed(.iBeam)
    }

    private func row(_ option: MenuBox.Option, _ at: Int) -> some View {
        let isChosen = at == menu.chosen
        return Button { act(.take(at)) } label: {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 8) {
                    Text(option.label.withMacKeys).fontWeight(isChosen ? .semibold : .regular)
                        .lineLimit(1).minimumScaleFactor(0.6).layoutPriority(1)
                        .foregroundStyle(isChosen ? look.onAccent : look.text)
                    Spacer(minLength: 0)
                    Text(option.aside).font(.system(size: 11.5)).lineLimit(1)
                        .foregroundStyle(isChosen ? look.onAccent : look.dim)
                    if let key = option.key { KeyLabel(key: key, isOnAccent: isChosen) }
                }
                if !option.detail.isEmpty {
                    Text(option.detail).font(.system(size: 11)).lineLimit(1)
                        .foregroundStyle(isChosen ? look.onAccent : look.dim)
                }
            }
            .font(.system(size: 13)).padding(.horizontal, 8)
            .frame(maxWidth: .infinity, minHeight: height(option), maxHeight: height(option))
            .background(isChosen ? look.accent : .clear, in: RoundedRectangle(cornerRadius: 5))
        }
        .buttonStyle(Bare()).focusable(false)
        .modifier(Follows(isChosen: isChosen) { act(.go(at)) })
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
}

/// A yes or no: board 236.
struct QuestionView: View {
    @Environment(\.look) private var look
    let question: Question
    let act: (BoxAct) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(question.text).font(.system(size: 14, weight: .semibold))
                .foregroundStyle(look.text).fixedSize(horizontal: false, vertical: true)
            if !question.list.isEmpty {
                let isLong = question.list.count > 12
                let lines = VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(question.list.enumerated()), id: \.offset) { _, line in
                        Text(line).fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Group {
                    if isLong { ScrollView { lines }.frame(height: 260) } else { lines }
                }
                .font(.system(size: 12.5)).foregroundStyle(look.text).padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(look.field, in: RoundedRectangle(cornerRadius: 8))
            }
            HStack(spacing: 10) {
                let pages = question.list.count > 12 ? "   page down for the rest of \(question.list.count)" : ""
                Text("↵ or y Yes   esc or n No" + pages).font(.system(size: 11.5))
                    .foregroundStyle(look.dim)
                Spacer()
                button("No", .no, isChosen: question.chosen != .yes, fill: look.line, look.text)
                button("Yes", .yes, isChosen: question.chosen == .yes, fill: look.accent, look.onAccent)
            }
        }
        .padding(20).frame(width: 460).background(look.box)
    }

    private func button(
        _ name: String, _ answer: BoxAct, isChosen: Bool, fill: Color, _ text: Color
    ) -> some View {
        Button { act(answer) } label: {
            Text(name).font(.system(size: 13, weight: .medium)).foregroundStyle(text)
                .frame(width: 76, height: 28)
                .background(fill, in: RoundedRectangle(cornerRadius: 7))
                .overlay {
                    // What Enter takes.
                    RoundedRectangle(cornerRadius: 7).inset(by: -3)
                        .stroke(look.accent.opacity(isChosen ? 0.5 : 0), lineWidth: 2)
                }
        }
        .buttonStyle(Bare()).focusable(false).lit()
    }
}

/// A list to pick from, the palette among them: board 237.
struct ListBoxView: View {
    @Environment(\.look) private var look
    let list: ListBox
    let act: (BoxAct) -> Void

    private static let row = 28.0
    private var width: CGFloat { list.beside ? 940 : 780 }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            field
            ForEach(Array(list.header.enumerated()), id: \.offset) { _, line in
                Text(line).font(.system(size: 12)).foregroundStyle(look.dim).lineLimit(1)
                    .padding(.horizontal, 18).padding(.bottom, 6)
            }
            Divider()
            if list.beside {
                HStack(spacing: 0) {
                    rows.frame(width: 440)
                    Divider()
                    ScrollView { preview.padding(14) }.frame(maxWidth: .infinity)
                }
                .frame(height: 420)
            } else {
                rows.frame(height: min(max(CGFloat(list.rows.count), 1) * Self.row + 12, 420))
                if !list.preview.isEmpty {
                    Divider()
                    preview.lineLimit(6).padding(.horizontal, 18).padding(.vertical, 12)
                }
            }
            if !list.keys.isEmpty {
                HStack(spacing: 14) {
                    ForEach(Array(list.keys.enumerated()), id: \.offset) { _, fact in
                        HStack(spacing: 5) {
                            KeyLabel(key: fact.label)
                            Text(fact.words.withMacKeys).font(.system(size: 11.5)).foregroundStyle(look.dim)
                        }
                    }
                }
                .padding(.horizontal, 18).padding(.bottom, 10).padding(.top, list.beside ? 10 : 0)
            }
        }
        .frame(width: width)
    }

    private var field: some View {
        HStack(spacing: 12) {
            // The palette's prompt is a shell's; the boards ask in words.
            let asks = list.title == "Actions" ? "What do you want to do?" : list.title
            TypedText(typed: list.typed, placeholder: asks).font(.system(size: 18))
            Text("\(list.matched)/\(list.of)").font(.system(size: 12)).foregroundStyle(look.dim)
        }
        .padding(.horizontal, 18).frame(height: 50).pointed(.iBeam)
    }

    private var preview: some View {
        // Its first line is the chosen one's name.
        let lines = list.preview.withMacKeys.split(separator: "\n", maxSplits: 1)
        let name = Text(lines.first ?? "").fontWeight(.semibold).foregroundStyle(look.text)
        let rest = Text(lines.count > 1 ? "\n" + lines[1] : "").foregroundStyle(look.dim)
        return Text("\(name)\(rest)").font(.system(size: 12)).lineSpacing(2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var rows: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 0) {
                    if list.rows.isEmpty {
                        Text("Nothing matches").font(.system(size: 13)).foregroundStyle(look.dim)
                            .frame(height: Self.row)
                    }
                    ForEach(Array(list.rows.enumerated()), id: \.offset) { offset, one in
                        row(one, list.first + offset).id("row \(list.first + offset)")
                    }
                }
                .padding(6)
            }
            .onChange(of: list.chosen, initial: true) { scroll.scrollTo("row \(list.chosen)") }
        }
    }

    @ViewBuilder private func row(_ row: ListBox.Row, _ at: Int) -> some View {
        if row.heading {
            Text(row.text).font(.system(size: 11, weight: .semibold)).foregroundStyle(look.dim)
                .frame(maxWidth: .infinity, minHeight: Self.row, alignment: .bottomLeading)
                .padding(.horizontal, 12)
        } else {
            let isChosen = at == list.chosen
            let button = Button { act(.take(at)) } label: {
                HStack(spacing: 10) {
                    if row.marked { Image(systemName: "checkmark").font(.system(size: 10)) }
                    matched(row, isChosen).lineLimit(1)
                    Spacer(minLength: 8)
                    Text(row.tags).font(.system(size: 11.5)).lineLimit(1)
                        .foregroundStyle(isChosen ? look.onAccent : look.dim)
                    if !row.key.isEmpty {
                        KeyLabel(key: row.key, isOnAccent: isChosen)
                            .frame(minWidth: 48, alignment: .trailing)
                    }
                }
                .font(.system(size: 13)).padding(.horizontal, 12).frame(height: Self.row)
                .foregroundStyle(isChosen ? look.onAccent : look.text)
                .background(isChosen ? look.accent : .clear, in: RoundedRectangle(cornerRadius: 6))
            }
            button.buttonStyle(Bare()).focusable(false).disabled(row.off)
                .opacity(row.off ? 0.55 : 1)
                .modifier(Follows(isChosen: isChosen || row.off) { act(.go(at)) })
                .accessibilityAddTraits(isChosen ? .isSelected : [])
        }
    }

    /// The row's text, the characters that match in the accent.
    private func matched(_ row: ListBox.Row, _ isChosen: Bool) -> Text {
        var text = AttributedString(row.text)
        let places = Set(row.matches)
        for (at, index) in text.unicodeScalars.indices.enumerated() where places.contains(at) {
            let next = text.unicodeScalars.index(after: index)
            text[index..<next].inlinePresentationIntent = .stronglyEmphasized
            if !isChosen { text[index..<next].foregroundColor = look.accent }
        }
        return Text(text).fontWeight(isChosen ? .semibold : .regular)
    }
}

/// What a key or a command has to say.
struct NoticeView: View {
    @Environment(\.look) private var look
    let notice: MessageBox
    let act: (BoxAct) -> Void

    private static let width = 520.0

    var body: some View {
        if notice.last > 0 {
            // As tall as the window lets it be.
            ScrolledText(top: notice.top, last: notice.last, moved: { act(.go(notice.top + $0)) }) {
                words.environment(\.look, look)
            }
            .frame(width: Self.width, height: nil).frame(minHeight: 60, idealHeight: 4000)
        } else {
            words
        }
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(notice.text.withMacKeys).font(.system(size: 13)).foregroundStyle(look.text)
                .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            if !notice.list.isEmpty { Facts(facts: notice.list) }
        }
        .padding(18).frame(width: Self.width, alignment: .leading)
    }
}
