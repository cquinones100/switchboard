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
        VStack(alignment: .leading, spacing: 14) {
            ForEach(Array(repositories.enumerated()), id: \.offset) { _, repository in
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text(repository.name).fontWeight(.semibold)
                        Spacer(minLength: 8)
                        Text(repository.way)
                    }
                    .font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1).padding(.horizontal, 5)
                    if let note = repository.note {
                        Text(note).font(.system(size: 11)).foregroundStyle(.secondary).padding(.horizontal, 5)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(Array(repository.trains.enumerated()), id: \.offset) { _, train in card(train) }
                }
            }
        }
        .padding(.horizontal, 4).padding(.vertical, 6)
    }

    private func card(_ train: MissionControl.LandingTrain) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 5) {
                if train.state == .passed { Image(systemName: "checkmark").font(.system(size: 11, weight: .bold)) }
                Text(train.name).fontWeight(.semibold)
                Spacer(minLength: 8)
                Text(train.words).font(.system(size: 12)).monospacedDigit()
                    .foregroundStyle(train.hasFailed ? Core.ItemState.failed.color : .secondary)
            }
            .foregroundStyle(headColor(train.state)).lineLimit(1).padding(.horizontal, 12).frame(height: 32)
            if let progress = train.progress {
                Progress(ended: progress, hasFailed: train.hasFailed).padding(.horizontal, 12).padding(.bottom, 6)
            }
            ForEach(train.prs) { pr in
                LandingRow(pr: pr, isChosen: pr.id == chosen, hasKeys: hasKeys).modifier(mouse(pr.row))
            }
        }
        .padding(4)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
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
        .frame(height: 4)
        .accessibilityLabel("\(Int((ended * 100).rounded()))% of its checks ended")
    }
}

private struct LandingRow: View {
    let pr: MissionControl.LandingPr
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        HStack(spacing: 8) {
            Text(pr.place.map(String.init) ?? "").monospacedDigit().foregroundStyle(.secondary).frame(width: 18)
            VStack(alignment: .leading, spacing: 1) {
                Text(pr.title).fontWeight(.medium)
                Text(pr.about).font(.system(size: 11)).foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            Text(pr.waitsOn).font(.system(size: 11)).foregroundStyle(.secondary)
        }
        .lineLimit(1).padding(.horizontal, 10).frame(height: 44)
        .background(
            isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 8))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: 8))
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
                said.font(.system(size: 13)).padding(.horizontal, 24).padding(.vertical, 20)
                    .frame(width: room.size.width, alignment: .topLeading)
            }
        }
        .modifier(Ring(isOn: hasKeys, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }
    }

    private var said: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(pr.title).font(.system(size: 19, weight: .bold)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text(pr.facts).foregroundStyle(.secondary).padding(.top, 4)
            HStack(spacing: 8) {
                ForEach(Array(pr.chips.enumerated()), id: \.offset) { at, chip in
                    Text(chip).font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(at == 0 ? Color(nsColor: .systemBlue) : .primary)
                        .padding(.horizontal, 8).frame(height: 20).background(.quaternary, in: Capsule())
                }
            }
            .padding(.top, 10)
            Text(pr.says).lineSpacing(4).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                .padding(.top, 14)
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
                Text("Couldn't be read again: \(failed)").foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 6)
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
            Spacer(minLength: 8)
            Text(words)
        }
        .font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
        .padding(.top, 20).padding(.bottom, 6)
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
        HStack(spacing: 7) {
            Image(systemName: mark.symbol).font(.system(size: 10, weight: .bold)).foregroundStyle(mark.color)
                .frame(width: 12).accessibilityLabel(mark.says)
            Text(name)
            Spacer(minLength: 8)
            Text(words).foregroundStyle(.secondary).monospacedDigit()
        }
        .lineLimit(1).frame(height: 24).accessibilityElement(children: .combine)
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
