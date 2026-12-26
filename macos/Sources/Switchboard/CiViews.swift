import SwiftUI
import SwitchboardKit

/// How a run of CI stands, as board 258 marks it.
private struct RunMark: View {
    let state: Core.ItemState

    var body: some View {
        switch state {
        case .working:
            Circle().stroke(.quaternary, lineWidth: 3)
                .overlay {
                    Circle().trim(from: 0, to: 0.33)
                        .stroke(Color.accentColor, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                }
                .padding(Scale.lead).accessibilityLabel("Running")
        case .passed: mark("checkmark", "Passed")
        default: mark("xmark", "Failed")
        }
    }

    private func mark(_ symbol: String, _ says: String) -> some View {
        Image(systemName: symbol).font(.system(size: Scale.glyph, weight: .bold)).foregroundStyle(.white)
            .frame(width: Scale.pill, height: Scale.pill).background(state.color, in: Circle())
            .accessibilityLabel(says)
    }
}

/// A run, or under it one of its checks that failed.
struct CiRunRow: View {
    let row: MissionControl.Row
    let ci: MissionControl.CiRow
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        HStack(spacing: Scale.pad) {
            if ci.check == nil {
                RunMark(state: row.state).frame(width: Scale.pill, height: Scale.pill)
            } else {
                Image(systemName: "xmark").font(.system(size: Scale.small, weight: .bold))
                    .foregroundStyle(Core.ItemState.failed.color).accessibilityLabel("Failed")
            }
            VStack(alignment: .leading, spacing: Scale.lead) {
                Text(row.title).fontWeight(.medium).lineLimit(1)
                ForEach(row.under, id: \.self) { line in
                    Text(line).font(.system(size: Scale.small)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: Scale.space)
            VStack(alignment: .trailing, spacing: Scale.lead) {
                if !row.right.isEmpty { Text(row.right).monospacedDigit() }
                if ci.check == nil, !ci.place.isEmpty { Text(ci.place.withMacKeys) }
            }
            .font(.system(size: Scale.small)).foregroundStyle(.secondary).fixedSize()
        }
        .padding(.leading, ci.check == nil ? Scale.pad : Scale.pill + 2 * Scale.pad).padding(.trailing, Scale.pad).padding(.vertical, Scale.space)
        .background(
            isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: Scale.round))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: Scale.round))
        .padding(.bottom, Scale.lead)
    }
}

/// The chosen failed check: its name, whose it is, and the part of its log
/// that says why, scrolled to the line that does.
struct CheckLogPane: View {
    let run: Core.CiRun
    let check: Core.FailedCheck
    let reply: Core.Reply?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            head.padding(.horizontal, Scale.wide).padding(.top, Scale.wide).padding(.bottom, Scale.pad)
            Divider()
            log.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(Color(nsColor: .textBackgroundColor))
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var head: some View {
        let row = MissionControl.CiRow(of: check, in: run)
        var facts = [row.facts]
        if case .checkLog(let log) = reply {
            facts.append(log.step.isEmpty ? "the log's last lines" : "failed in \(log.step)")
        }
        return VStack(alignment: .leading, spacing: Scale.lead) {
            HStack(spacing: Scale.pad) {
                RunMark(state: .failed)
                Text(check.name).font(.system(size: Scale.title, weight: .semibold)).lineLimit(1)
                Spacer(minLength: Scale.space)
                Text(row.ran()).font(.system(size: Scale.plain)).monospacedDigit().foregroundStyle(.secondary)
            }
            Text(facts.filter { !$0.isEmpty }.joined(separator: " · ")).font(.system(size: Scale.plain))
                .foregroundStyle(.secondary).lineLimit(1)
        }
        .textSelection(.enabled)
    }

    @ViewBuilder private var log: some View {
        switch reply {
        case .checkLog(let log):
            GeometryReader { room in
                ScrolledText(
                    top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                    fits: { act(.fits(last: $0, rows: $1)) }
                ) {
                    LogLines(log: log) { act(.startAt($0)) }
                        .frame(width: room.size.width, alignment: .topLeading)
                }
            }
        case .refused(let why):
            Text(why).foregroundStyle(.secondary).textSelection(.enabled).padding(Scale.wide)
        default: Text("Loading…").foregroundStyle(.secondary).padding(Scale.wide)
        }
    }
}

/// A log's lines, numbered as in the whole of it, those that say why lit.
private struct LogLines: View {
    let log: Core.CheckLog
    /// Told where the line that says why is, in the pane's lines.
    let foundWhy: (Int) -> Void
    private static let space = "log"

    var body: some View {
        let why = log.why
        let digits = String(log.first + log.lines.count).count
        VStack(alignment: .leading, spacing: 0) {
            ForEach(log.lines.indices, id: \.self) { at in
                let isWhy = why.contains(at)
                HStack(alignment: .firstTextBaseline, spacing: Scale.wide) {
                    let number = String(log.first + at)
                    Text(String(repeating: " ", count: digits - number.count) + number)
                        .foregroundStyle(isWhy ? AnyShapeStyle(Core.ItemState.failed.color) : AnyShapeStyle(.tertiary))
                    Text(Self.marked(log.lines[at])).fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                    Spacer(minLength: 0)
                }
                .frame(minHeight: Scale.textLine)
                .padding(.horizontal, Scale.wide)
                .background(isWhy ? Core.ItemState.failed.color.opacity(0.18) : .clear)
                .background { if at == why.first { place } }
            }
        }
        .font(.system(size: Scale.small, design: .monospaced)).padding(.vertical, Scale.pad)
        .coordinateSpace(name: Self.space)
    }

    private var place: some View {
        GeometryReader { line in
            let at = Int(line.frame(in: .named(Self.space)).minY / Scale.textLine)
            Color.clear.onChange(of: at, initial: true) { _, now in foundWhy(now) }
        }
    }

    /// How each test went, in color, which the log as it is read has none of.
    private static func marked(_ line: String) -> AttributedString {
        var marked = AttributedString(line)
        if let failed = marked.range(of: "FAILED") {
            marked[failed].foregroundColor = Core.ItemState.failed.color
        } else if line.hasSuffix("... ok"), let ok = marked.range(of: "ok", options: .backwards) {
            marked[ok].foregroundColor = Core.ItemState.passed.color
        }
        return marked
    }
}
