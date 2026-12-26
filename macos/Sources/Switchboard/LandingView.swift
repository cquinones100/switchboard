import SwiftUI
import SwitchboardKit

/// The Landing view's list (board 259): each repository's trains, a card
/// each, with how far its CI is and the PRs on it.
struct LandingList: View {
    let repositories: [MissionControl.LandingRepository]
    let chosen: String?
    let hasKeys: Bool
    let mouse: (MissionControl.Row) -> ItemMouse

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.wide) {
            ForEach(Array(repositories.enumerated()), id: \.offset) { _, repository in
                VStack(alignment: .leading, spacing: Scale.space) {
                    HStack {
                        Text(repository.name).fontWeight(.semibold)
                        Spacer(minLength: Scale.space)
                        Text(repository.way)
                    }
                    .font(.system(size: Scale.small)).foregroundStyle(.secondary).lineLimit(1).padding(.horizontal, Scale.space)
                    if let note = repository.note {
                        Text(note).font(.system(size: Scale.small)).foregroundStyle(.secondary).padding(.horizontal, Scale.space)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(Array(repository.trains.enumerated()), id: \.offset) { _, train in card(train) }
                }
            }
        }
        .padding(.horizontal, Scale.lead).padding(.vertical, Scale.space)
    }

    private func card(_ train: MissionControl.LandingTrain) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Scale.space) {
                if train.state == .passed { Image(systemName: "checkmark").font(.system(size: Scale.small, weight: .bold)) }
                Text(train.name).fontWeight(.semibold)
                Spacer(minLength: Scale.space)
                Text(train.words).font(.system(size: Scale.plain)).monospacedDigit()
                    .foregroundStyle(train.hasFailed ? Core.ItemState.failed.color : .secondary)
            }
            .foregroundStyle(headColor(train.state)).lineLimit(1).padding(.horizontal, Scale.pad).frame(height: Scale.row)
            if let progress = train.progress {
                Progress(ended: progress, hasFailed: train.hasFailed).padding(.horizontal, Scale.pad).padding(.bottom, Scale.space)
            }
            ForEach(train.prs) { pr in
                LandingRow(pr: pr, isChosen: pr.id == chosen, hasKeys: hasKeys).modifier(mouse(pr.row))
            }
        }
        .padding(Scale.lead)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.corner))
        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
    }

    private func headColor(_ state: Core.ItemState) -> Color {
        state == .passed || state == .failed ? state.color : .primary
    }
}

private struct Progress: View {
    let ended: Double
    let hasFailed: Bool

    var body: some View {
        GeometryReader { room in
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                Capsule().fill(hasFailed ? Core.ItemState.failed.color : Color(nsColor: .systemBlue))
                    .frame(width: room.size.width * ended)
            }
        }
        .frame(height: Scale.meter)
        .accessibilityLabel("\(Int((ended * 100).rounded()))% of its checks ended")
    }
}

private struct LandingRow: View {
    let pr: MissionControl.LandingPr
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        HStack(spacing: Scale.space) {
            Text(pr.place.map(String.init) ?? "").monospacedDigit().foregroundStyle(.secondary).frame(width: 18)
            VStack(alignment: .leading, spacing: Scale.lead) {
                Text(pr.title).fontWeight(.medium)
                Text(pr.about).font(.system(size: Scale.small)).foregroundStyle(.secondary)
            }
            Spacer(minLength: Scale.space)
            Text(pr.waitsOn).font(.system(size: Scale.small)).foregroundStyle(.secondary)
        }
        .lineLimit(1).padding(.horizontal, Scale.pad).frame(height: Scale.tab)
        .background(
            isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: Scale.round))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: Scale.round))
    }
}

/// The chosen PR: where it stands, its steps to landing and its own checks.
struct LandingPane: View {
    let pr: MissionControl.LandingPr
    let reply: Core.Reply?
    let scroll: MissionControl.Scroll
    let hasKeys: Bool
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                said.font(.system(size: Scale.text)).padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
                    .frame(width: room.size.width, alignment: .topLeading)
            }
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var said: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(pr.title).font(.system(size: Scale.title, weight: .bold)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text(pr.facts).foregroundStyle(.secondary).padding(.top, Scale.lead)
            HStack(spacing: Scale.space) {
                ForEach(Array(pr.chips.enumerated()), id: \.offset) { at, chip in
                    Text(chip).font(.system(size: Scale.small, weight: .semibold))
                        .foregroundStyle(at == 0 ? Color(nsColor: .systemBlue) : .primary)
                        .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(.quaternary, in: Capsule())
                }
            }
            .padding(.top, Scale.pad)
            Text(pr.says).lineSpacing(Scale.leading).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                .padding(.top, Scale.wide)
            if !pr.steps.isEmpty {
                title("Steps")
                ForEach(pr.steps, id: \.name) { Line(mark: $0.state.mark, name: $0.name, words: $0.line) }
            }
            checks
        }
    }

    @ViewBuilder private var checks: some View {
        switch reply {
        case .pr(let whole):
            title("Checks on the PR", whole.pr.checks.words)
            ForEach(Array(whole.checks.enumerated()), id: \.offset) { _, check in
                Line(mark: check.state.mark, name: check.name, words: check.took.map { Core.took($0) } ?? "")
            }
            let read = whole.pr.read
            if whole.checks.isEmpty {
                Text(read.reading ? "Reading them…" : read.failed ?? "It has none.").foregroundStyle(.secondary)
            } else if let failed = read.failed {
                Text(failed).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, Scale.space)
            }
        case .refused(let why):
            title("Checks on the PR")
            Text(why).foregroundStyle(.secondary).textSelection(.enabled)
        default:
            title("Checks on the PR")
            Text("Loading…").foregroundStyle(.secondary)
        }
    }

    private func title(_ name: String, _ words: String = "") -> some View {
        HStack {
            Text(name)
            Spacer(minLength: Scale.space)
            Text(words)
        }
        .font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary)
        .padding(.top, Scale.wide).padding(.bottom, Scale.space)
    }
}

private struct Mark {
    let symbol: String
    let color: Color
    let says: String
}

private struct Line: View {
    let mark: Mark
    let name: String
    let words: String

    var body: some View {
        HStack(spacing: Scale.space) {
            Image(systemName: mark.symbol).font(.system(size: Scale.small, weight: .bold)).foregroundStyle(mark.color)
                .frame(width: 12).accessibilityLabel(mark.says)
            Text(name)
            Spacer(minLength: Scale.space)
            Text(words).foregroundStyle(.secondary).monospacedDigit()
        }
        .lineLimit(1).frame(height: Scale.row).accessibilityElement(children: .combine)
    }
}

extension Core.StepState {
    fileprivate var mark: Mark {
        switch self {
        case .done: Mark(symbol: "checkmark", color: Core.ItemState.passed.color, says: "Done")
        case .now: Mark(symbol: "circle.fill", color: Color(nsColor: .systemBlue), says: "Now")
        case .needsYou: Mark(symbol: "circle.fill", color: Core.ItemState.needsYou.color, says: "Needs you")
        case .failed: Mark(symbol: "xmark", color: Core.ItemState.failed.color, says: "Failed")
        case .toCome: Mark(symbol: "circle", color: .secondary, says: "To come")
        }
    }
}

extension Core.CheckState {
    fileprivate var mark: Mark {
        switch self {
        case .passed: Mark(symbol: "checkmark", color: Core.ItemState.passed.color, says: "Passed")
        case .failed: Mark(symbol: "xmark", color: Core.ItemState.failed.color, says: "Failed")
        case .running: Mark(symbol: "circle.fill", color: Color(nsColor: .systemBlue), says: "Running")
        }
    }
}
