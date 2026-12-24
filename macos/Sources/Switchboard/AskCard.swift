import SwiftUI
import SwitchboardKit

/// What a Claude asks, over the pane it asks in (board 242): its question, a
/// row an option with the number that chooses it, and Return on the one lit.
struct AskCard: View {
    @Environment(\.look) private var look
    @Environment(\.composed) private var composed
    @Environment(\.caret) private var caret
    let card: PromptCard
    /// The most of its pane it may cover.
    let room: CGSize
    /// Whether the card's pane has the keys, so its rows say theirs.
    let hasKeys: Bool
    let choose: (Int) -> Void
    let step: (String) -> Void
    let cancel: () -> Void

    var body: some View {
        ViewThatFits(in: .vertical) {
            whole(scrolls: false)
            whole(scrolls: true)
            ScrollView { whole(scrolls: false) }
        }
        .frame(width: room.width).frame(maxHeight: room.height)
    }

    /// With a question too long for the room, that alone scrolls, its options
    /// in sight.
    private func whole(scrolls: Bool) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if !card.prompt.steps.isEmpty { steps }
            HStack(alignment: scrolls ? .top : .firstTextBaseline, spacing: 8) {
                Circle().fill(Color.orange).frame(width: 8, height: 8).padding(.top, scrolls ? 4 : 0)
                if scrolls {
                    VStack(alignment: .leading, spacing: 4) {
                        ScrollView { question.frame(maxWidth: .infinity, alignment: .leading) }
                            .scrollIndicators(.visible)
                            .frame(minHeight: 60, idealHeight: 60)
                            .id(card.prompt.question)
                        Text("There is more of this: scroll, or press Page Down")
                            .font(.system(size: 11, weight: .medium)).foregroundStyle(.orange)
                    }
                } else {
                    question
                }
                Spacer(minLength: 0)
                Button(action: cancel) {
                    Image(systemName: "xmark").foregroundStyle(look.dim).frame(width: 18, height: 18)
                }
                .buttonStyle(Bare()).focusable(false).lit()
                .help("Cancel (Esc)").accessibilityLabel("Cancel")
            }
            if !card.prompt.answers.isEmpty { answers }
            VStack(spacing: 2) {
                ForEach(Array(card.rows.enumerated()), id: \.offset) { at, row in option(row, at) }
            }
        }
        .padding(14)
        .background(look.ask, in: RoundedRectangle(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).stroke(look.edge) }
        .shadow(color: .black.opacity(0.3), radius: 12, y: 4)
        .padding(12)
    }

    /// Its first line, then the rest, a command it asks to run among it.
    private var question: some View {
        let lines = card.prompt.question.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: true)
        return VStack(alignment: .leading, spacing: 3) {
            Text(lines.first.map(String.init) ?? "Claude asks").font(.system(size: 13, weight: .semibold))
                .foregroundStyle(look.text)
            if lines.count > 1 {
                Text(lines[1]).font(.system(size: 12, design: .monospaced)).foregroundStyle(look.quiet)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var steps: some View {
        HStack(spacing: 6) {
            ForEach(Array(card.prompt.steps.enumerated()), id: \.offset) { at, its in
                let isShowing = at == card.prompt.showing
                Button { step(its.name) } label: {
                    HStack(spacing: 4) {
                        if its.answered { Image(systemName: "checkmark").font(.system(size: 9)) }
                        Text(its.name).font(.system(size: 11, weight: .medium))
                    }
                    .foregroundStyle(isShowing ? look.text : look.quiet)
                    .padding(.horizontal, 8).frame(height: 20)
                    .background(isShowing ? look.lit : .clear, in: RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(Bare()).focusable(false).lit()
            }
        }
    }

    private var answers: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(card.prompt.answers.enumerated()), id: \.offset) { _, given in
                Text("\(given.question)  \(Text(given.answer ?? "not answered").foregroundColor(look.text))")
                    .font(.system(size: 12)).foregroundStyle(look.quiet)
            }
        }
    }

    private func option(_ row: PromptCard.Row, _ at: Int) -> some View {
        let isLit = at == card.lit
        return Button { choose(at) } label: {
            HStack(spacing: 10) {
                mark(row, isLit)
                VStack(alignment: .leading, spacing: 1) {
                    if card.takesWords(row), isLit || !card.typed.isEmpty {
                        field(row, isLit)
                    } else {
                        Text(words(row)).font(.system(size: 13, weight: .medium))
                    }
                    if case .option(let option) = row, !option.detail.isEmpty {
                        Text(option.detail).font(.system(size: 11)).opacity(0.75)
                    }
                }
                Spacer(minLength: 0)
                if hasKeys {
                    Text(isLit ? "↩" : card.isEscs(row) ? "esc" : "").font(.system(size: 11)).opacity(0.7)
                }
            }
            .multilineTextAlignment(.leading)
            .foregroundStyle(isLit ? .white : look.text)
            .padding(.horizontal, 10).padding(.vertical, 5).frame(minHeight: 32)
            .background(isLit ? look.ring : .clear, in: RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(Bare()).focusable(false).lit()
    }

    private func words(_ row: PromptCard.Row) -> String {
        if case .option(let option) = row { option.words } else { "Submit" }
    }

    @ViewBuilder private func mark(_ row: PromptCard.Row, _ isLit: Bool) -> some View {
        let back = isLit ? Color.white.opacity(0.25) : look.lit
        if case .option(let option) = row {
            if let isTicked = option.ticked {
                Image(systemName: isTicked ? "checkmark.square.fill" : "square").font(.system(size: 14))
            }
            Text(verbatim: "\(option.number)").font(.system(size: 11, weight: .medium))
                .frame(width: 18, height: 18).background(back, in: RoundedRectangle(cornerRadius: 4))
        } else {
            Image(systemName: "arrow.up").font(.system(size: 10, weight: .semibold))
                .frame(width: 18, height: 18).background(back, in: RoundedRectangle(cornerRadius: 4))
        }
    }

    private func field(_ row: PromptCard.Row, _ isLit: Bool) -> some View {
        let isEmpty = card.typed.isEmpty && composed.isEmpty
        return HStack(spacing: 0) {
            Text("\(card.typed)\(Text(isLit ? composed : "").underline())").truncationMode(.head)
            if isLit, hasKeys {
                Rectangle().fill(.white).frame(width: 1.5, height: 16)
                    .background(
                        GeometryReader { place in
                            let at = place.frame(in: .global)
                            Color.clear.onChange(of: at, initial: true) { caret.rect = at }
                        })
            }
            if isEmpty { Text(words(row)).opacity(0.6) }
        }
        .font(.system(size: 13)).lineLimit(1)
    }
}

/// The colors of the workspace's window (boards 242 and 243), the system's
/// rather than the terminal's.
extension Look {
    var ring: Color { shade(0x0A84FF, 0x007AFF) }
    var ask: Color { shade(0x2A2A2E, 0xFFFFFF) }
    var side: Color { shade(0x2A2A2C, 0xECECEE) }
    var desk: Color { shade(0x1E1E20, 0xF6F6F7) }
    /// The row or the segment in front.
    var lit: Color { (theme.isLight ? Color.black : .white).opacity(theme.isLight ? 0.09 : 0.13) }
    var edge: Color { (theme.isLight ? Color.black : .white).opacity(0.12) }
    var quiet: Color { (theme.isLight ? Color.black : .white).opacity(0.55) }
}
