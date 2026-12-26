import SwiftUI
import SwitchboardKit

/// A question of the server's while its sheet is up: the choice with the
/// keys, or the words typed.
final class AskModel: ObservableObject {
    let question: Core.Question
    /// The yes last, at the right, wherever the server had it.
    let choices: [Core.Choice]
    @Published var typed = ""
    @Published var focus: Int

    init(_ question: Core.Question) {
        self.question = question
        guard case .choices(let all) = question.takes else {
            // The field, then Cancel, then the button that answers.
            (choices, focus) = ([], 0)
            return
        }
        let yes = all.filter { $0.value == question.yes }
        choices = all.filter { $0.value != question.yes } + yes
        focus = yes.isEmpty ? 0 : choices.count - 1
    }

    var takesWords: Bool { question.takes == .words }

    /// What Tab goes round.
    var stops: Int { takesWords ? 3 : choices.count }

    func move(by step: Int) { if stops > 0 { focus = (focus + step + stops) % stops } }

    /// What Return answers; `nil` while there is nothing typed.
    var answer: Core.Answer? {
        guard takesWords else {
            return choices.indices.contains(focus) ? .choice(choices[focus].value) : nil
        }
        return focus == 1 ? .closed : words.map { .words($0) }
    }

    /// The words typed, if any.
    var words: String? {
        let words = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        return words.isEmpty ? nil : words
    }
}

/// Board 248: a question as a sheet.
struct AskView: View {
    @ObservedObject var model: AskModel
    let answer: (Core.Answer) -> Void
    @FocusState private var isTyping: Bool

    /// How many choices stand side by side as buttons.
    private static let most = 3

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.wide) {
            Text(model.question.words.withMacKeys)
                .font(.system(size: Scale.title, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
            if !model.question.list.isEmpty { list }
            if model.takesWords {
                TextField("", text: $model.typed)
                    .textFieldStyle(.plain)
                    .focused($isTyping)
                    .modifier(FieldLook(hasKeys: model.focus == 0))
                    .accessibilityLabel(model.question.words)
            }
            if model.choices.count > Self.most {
                VStack(alignment: .leading, spacing: Scale.lead) { buttons }
            } else {
                HStack(spacing: Scale.space) {
                    Spacer()
                    buttons
                }
            }
        }
        .font(.system(size: Scale.text))
        .padding(Scale.wide)
        .frame(width: 420)
        .onAppear { isTyping = model.takesWords }
        .onChange(of: model.focus) { _, now in isTyping = model.takesWords && now == 0 }
        .onChange(of: isTyping) { _, now in if now { model.focus = 0 } }
    }

    private var list: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Scale.lead) {
                ForEach(Array(model.question.list.enumerated()), id: \.offset) { Text($0.element) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Scale.pad)
        }
        .frame(height: min(CGFloat(model.question.list.count) * Scale.row + 2 * Scale.pad, 180))
        .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: Scale.round))
    }

    @ViewBuilder private var buttons: some View {
        if model.takesWords {
            PanelButton(words: "Cancel", key: "esc", isMain: false, hasKeys: model.focus == 1) {
                answer(.closed)
            }
            PanelButton(
                words: "OK", key: "↩", isMain: true, hasKeys: model.focus == 2, takesClicks: model.words != nil
            ) {
                model.focus = 2
                if let words = model.answer { answer(words) }
            }
        } else {
            ForEach(Array(model.choices.enumerated()), id: \.offset) { at, choice in
                let isYes = choice.value == model.question.yes
                PanelButton(
                    words: choice.words, key: model.focus == at ? "↩" : nil, isMain: isYes,
                    ends: isYes && model.question.ends, hasKeys: model.focus == at
                ) { answer(.choice(choice.value)) }
            }
        }
    }
}
