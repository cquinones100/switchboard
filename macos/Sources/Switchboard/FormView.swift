import SwiftUI
import SwitchboardKit

final class FormModel: ObservableObject {
    @Published var form: ActionForm
    /// Why it didn't run, or a picture wasn't taken.
    @Published var wrong: String?
    /// Whether it was sent and isn't answered yet.
    @Published var isRunning = false
    /// How many pictures the server hasn't said it has yet, and whether it
    /// runs once it has them all.
    @Published var keeping = 0
    @Published var runsOnceKept = false

    /// The server's command it stands for.
    let command: String?

    init(_ form: ActionForm, for command: String? = nil) { (self.form, self.command) = (form, command) }
}

/// Board 247: what an action needs, a row for each.
struct FormView: View {
    @ObservedObject var model: FormModel
    let addPictures: (Int) -> Void
    let cancel: () -> Void
    let run: () -> Void
    @FocusState private var typing: ActionForm.Focus?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(model.form.title).font(.system(size: Scale.title, weight: .semibold)).padding(.bottom, Scale.pad)
            ForEach(Array(model.form.fields.enumerated()), id: \.element.id) { at, field in
                row(field, at)
            }
            HStack(spacing: Scale.space) {
                Text(model.wrong ?? "")
                    .font(.system(size: Scale.plain))
                    .foregroundStyle(Color(nsColor: .systemRed))
                    .lineLimit(2)
                Spacer(minLength: Scale.space)
                PanelButton(
                    words: "Cancel", key: "esc", isMain: false,
                    hasKeys: model.form.focus == .cancel, act: cancel)
                PanelButton(
                    words: model.isRunning || model.runsOnceKept ? "Running…" : "Run", key: "⌘↩", isMain: true, hasKeys: model.form.focus == .run,
                    takesClicks: !model.isRunning && !model.runsOnceKept, act: run)
            }
            .padding(.top, Scale.wide)
        }
        .padding(Scale.wide)
        .frame(width: 500)
        .onAppear { typing = model.form.focus }
        .onChange(of: model.form.focus) { _, now in typing = now }
        .onChange(of: typing) { _, now in
            if let now, now != model.form.focus { model.form.focus = now }
        }
    }

    private func row(_ field: ActionForm.Field, _ at: Int) -> some View {
        let hasKeys = model.form.focus == .field(at)
        return HStack(alignment: .top, spacing: Scale.wide) {
            Text(field.need.words)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.trailing)
                .frame(width: 86, alignment: .trailing)
                .padding(.top, Scale.fieldGap)
            VStack(alignment: .leading, spacing: Scale.lead) {
                if field.need.takes == .pictures {
                    pictures(field, at, hasKeys)
                } else {
                    TextField(hint(of: field), text: $model.form.fields[at].typed, axis: field.isList ? .horizontal : .vertical)
                        .lineLimit(field.isList ? 1...1 : 1...6)
                        .textFieldStyle(.plain)
                        .focused($typing, equals: .field(at))
                        .modifier(FieldLook(hasKeys: hasKeys))
                        .accessibilityLabel(field.need.words)
                }
                if hasKeys, field.isList, !field.shown.isEmpty { choices(field, at) }
            }
        }
        .font(.system(size: Scale.text))
        .padding(.vertical, Scale.space)
    }

    /// What it is given with nothing typed, or that it can be left out.
    private func hint(of field: ActionForm.Field) -> String {
        if field.need.optional { return "Optional" }
        return field.isList && field.shown.indices.contains(field.chosen)
            ? field.shown[field.chosen].words : ""
    }

    private func pictures(_ field: ActionForm.Field, _ at: Int, _ hasKeys: Bool) -> some View {
        Button { addPictures(at) } label: {
            Text(model.keeping > 0 ? "Adding…" : field.pictures.isEmpty ? "Add pictures…" : field.pictures.joined(separator: ", "))
                .foregroundStyle(.secondary)
                .lineLimit(2)
                .modifier(FieldLook(hasKeys: hasKeys))
        }
        .buttonStyle(.plain).pointed()
    }

    private func choices(_ field: ActionForm.Field, _ at: Int) -> some View {
        ScrollViewReader { scroll in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(Array(field.shown.enumerated()), id: \.offset) { index, choice in
                        ChoiceRow(
                            choice: choice, isChosen: index == field.chosen,
                            isTicked: field.need.takes == .choices && field.picked.contains(choice.value)
                        )
                        .id(index)
                        .onClick { model.form.pick(index, in: at) }
                    }
                }
                .padding(Scale.lead)
            }
            .frame(height: min(CGFloat(field.shown.count) * Scale.row + 2 * Scale.lead, 164))
            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: Scale.round))
            .onAppear { scroll.scrollTo(field.chosen) }
            .onChange(of: field.chosen) { _, now in scroll.scrollTo(now) }
        }
    }
}

private struct ChoiceRow: View {
    let choice: Core.Choice
    let isChosen: Bool
    let isTicked: Bool
    @State private var isUnderMouse = false

    var body: some View {
        HStack(spacing: Scale.space) {
            if isTicked { Image(systemName: "checkmark") }
            Text(choice.words).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: Scale.space)
            Text(choice.detail.isEmpty ? choice.group ?? "" : choice.detail)
                .font(.system(size: Scale.plain)).foregroundStyle(.secondary).lineLimit(1)
        }
        .padding(.horizontal, Scale.pad)
        .frame(height: Scale.row)
        .background(
            Color.accentColor.opacity(isChosen ? 0.25 : isUnderMouse ? 0.1 : 0),
            in: RoundedRectangle(cornerRadius: Scale.round))
        .contentShape(Rectangle())
        .onHover { isUnderMouse = $0 }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
    }
}

/// A field filled in, ringed while it has the keys.
struct FieldLook: ViewModifier {
    let hasKeys: Bool

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, Scale.pad)
            .padding(.vertical, Scale.lead)
            .frame(maxWidth: .infinity, minHeight: Scale.field, alignment: .leading)
            .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
            .overlay(
                RoundedRectangle(cornerRadius: Scale.round)
                    .strokeBorder(Color.accentColor.opacity(hasKeys ? 0.9 : 0), lineWidth: 2))
            .contentShape(Rectangle())
    }
}
