import SwiftUI
import SwitchboardKit

final class OptionsModel: ObservableObject {
    @Published var menu: OptionsMenu
    init(_ menu: OptionsMenu) { self.menu = menu }
}

final class ViewsPickerModel: ObservableObject {
    @Published var picker: ViewsPicker
    init(_ picker: ViewsPicker) { self.picker = picker }
}

private struct PanelLook: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.separator))
            .clipShape(RoundedRectangle(cornerRadius: 12))
    }
}

/// What can be done to an item or a view.
struct OptionsView: View {
    @ObservedObject var model: OptionsModel
    let take: (OptionsMenu.Outcome) -> Void

    private static let most = 14

    var body: some View {
        let menu = model.menu
        // What is answered here is shown whole.
        let hasAnswers = menu.options?.contains(where: \.isAnswer) == true
        VStack(alignment: .leading, spacing: 4) {
            Text(menu.title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                .lineLimit(hasAnswers ? nil : menu.note.isEmpty ? 1 : 3).fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 10).padding(.top, 4)
            if !menu.detail.isEmpty {
                Text(menu.detail).font(.system(size: 12, design: .monospaced)).foregroundStyle(.secondary)
                    .lineLimit(menu.note.isEmpty ? nil : 10).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 10).padding(.bottom, 4)
            }
            if !menu.note.isEmpty {
                Text(menu.note).font(.system(size: 11)).foregroundStyle(.secondary)
                    .padding(.horizontal, 10).padding(.bottom, 4)
            }
            if let filter = menu.filter {
                TypedText(typed: filter.typed, placeholder: "Filter", hasKeys: menu.isFiltering)
                    .font(.system(size: 13)).padding(.horizontal, 10).frame(height: 26).pointed(.iBeam)
            }
            if menu.options == nil {
                line("Looking…")
            } else if menu.shown.isEmpty {
                line(menu.options == [] ? "Nothing can be done with it here." : "Nothing matches")
            } else {
                options(menu)
            }
            if menu.options?.contains(where: { $0.whyNot != nil }) == true {
                Text(menu.shown.isEmpty ? " " : menu.shown[menu.chosen].whyNot ?? " ")
                    .font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(2, reservesSpace: true)
                    .padding(.horizontal, 10)
            }
        }
        .padding(6).frame(width: 340, alignment: .leading)
        .modifier(PanelLook())
    }

    private func line(_ words: String) -> some View {
        Text(words).font(.system(size: 13)).foregroundStyle(.secondary)
            .padding(.horizontal, 10).frame(height: 30)
    }

    private func options(_ menu: OptionsMenu) -> some View {
        let shown = Array(menu.shown.enumerated())
        // Answers are shown whole, however long.
        let answers = shown.filter { $0.element.isAnswer }, rest = shown.filter { !$0.element.isAnswer }
        return VStack(spacing: 0) {
            ForEach(answers, id: \.offset) { row($1, $0, isChosen: $0 == menu.chosen) }
            if !answers.isEmpty, !rest.isEmpty { Divider().padding(.horizontal, 10).padding(.vertical, 4) }
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(rest, id: \.offset) { row($1, $0, isChosen: $0 == menu.chosen).id($0) }
                    }
                }
                .frame(height: CGFloat(min(rest.count, Self.most)) * 30)
                .onChange(of: menu.chosen) { _, now in scroll.scrollTo(now) }
            }
        }
    }

    private func row(_ option: OptionsMenu.Option, _ at: Int, isChosen: Bool) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 1) {
                Text(option.isAnswer ? option.words : option.words.withMacKeys)
                if !option.detail.isEmpty { Text(option.detail).font(.system(size: 11)).opacity(0.75) }
            }
            .lineLimit(option.isAnswer ? nil : 1).fixedSize(horizontal: false, vertical: option.isAnswer)
            Spacer(minLength: 8)
            let key = model.menu.isNumbered && at < 9 ? "\(at + 1)" : option.key
            Text(key).font(.system(size: 11)).opacity(0.6)
        }
        .font(.system(size: 13)).padding(.horizontal, 10).padding(.vertical, option.isAnswer ? 5 : 0)
        .frame(minHeight: 30, maxHeight: option.isAnswer ? nil : 30)
        .opacity(option.whyNot == nil ? 1 : 0.5)
        .foregroundStyle(isChosen ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .background(isChosen ? Color.accentColor : .clear, in: RoundedRectangle(cornerRadius: 7))
        .contentShape(Rectangle())
        .onHover { if $0 { model.menu.light(at) } }
        .onTapGesture { take(.take(option)) }.pointed(when: option.whyNot == nil)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
    }
}

/// "Several views at once…".
struct ViewsPickerView: View {
    @ObservedObject var model: ViewsPickerModel
    let take: (ViewsPicker.Outcome) -> Void

    var body: some View {
        let picker = model.picker
        VStack(alignment: .leading, spacing: 12) {
            Text("Views at once").font(.system(size: 15, weight: .semibold))
            HStack(alignment: .top, spacing: 18) {
                let half = (picker.headings.count + 1) / 2
                column(Array(picker.headings.prefix(half)))
                column(Array(picker.headings.dropFirst(half)))
            }
            HStack(spacing: 6) {
                ForEach(Array(MissionControl.Several.Layout.allCases.enumerated()), id: \.offset) { at, layout in
                    let isPicked = picker.picked.layout == layout
                    Text("\(layout.words)  \(at + 1)").font(.system(size: 12, weight: .medium))
                        .padding(.horizontal, 12).frame(height: 26)
                        .background(
                            isPicked ? AnyShapeStyle(Color.accentColor.opacity(0.3)) : AnyShapeStyle(.quaternary),
                            in: RoundedRectangle(cornerRadius: 6))
                        .overlay {
                            RoundedRectangle(cornerRadius: 6).strokeBorder(
                                Color.accentColor.opacity(isPicked && picker.focus == .layout ? 0.9 : 0),
                                lineWidth: 2)
                        }
                        .contentShape(Rectangle()).onTapGesture { model.picker.lay(layout) }.pointed(when: !isPicked)
                        .accessibilityAddTraits(isPicked ? [.isButton, .isSelected] : .isButton)
                }
            }
            HStack(spacing: 8) {
                Text(picker.wrong ?? "Space picks · J K reorder").font(.system(size: 12))
                    .foregroundStyle(picker.wrong == nil ? .secondary : Color(nsColor: .systemRed))
                Spacer(minLength: 8)
                PanelButton(words: "Cancel", key: "esc", isMain: false, hasKeys: picker.focus == .cancel) {
                    take(.close)
                }
                PanelButton(words: "Show", key: "↩", isMain: true, hasKeys: picker.focus != .cancel) {
                    model.picker.show().map(take)
                }
            }
        }
        .padding(18).frame(width: 460)
        .modifier(PanelLook())
    }

    private func column(_ headings: [MissionControl.Heading]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(headings, id: \.title) { heading in
                Text(heading.title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                    .padding(.horizontal, 8).padding(.top, 8).padding(.bottom, 3)
                ForEach(heading.views) { row($0) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func row(_ view: MissionControl.Named) -> some View {
        let place = model.picker.picked.views.firstIndex(of: view.id)
        let isChosen = model.picker.focus == .views && model.picker.chosen == view.id
        return HStack {
            Text(view.title).lineLimit(1)
            Spacer(minLength: 6)
            if let place { Text("\(place + 1)").fontWeight(.semibold).foregroundStyle(Color.accentColor) }
        }
        .font(.system(size: 13)).padding(.horizontal, 8).frame(height: 26)
        .background(Color.accentColor.opacity(isChosen ? 0.25 : 0), in: RoundedRectangle(cornerRadius: 6))
        .onClick { model.picker.pick(view.id) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(place == nil ? .isButton : [.isButton, .isSelected])
    }
}

/// Mission control's keys, which `?` lists.
struct MissionKeysView: View {
    private static let keys = [
        ("h j k l, arrows, ⌃N ⌃P", "Move between cards or rows"),
        ("h l, j k, ⇧H ⇧L", "In Reminders: a day, a week, a month"),
        ("⌃N ⌃P", "In Reminders: the next or the previous reminder"),
        ("h l, j k", "In Settings: a category, an option"),
        ("h l", "The day before or after, in Calendar"),
        ("h l, j k", "In the Map: along the links, up and down a column"),
        ("⌘+ ⌘− ⌘0", "In the Map: zoom in or out, fit the window"),
        ("g G", "The first or the last"),
        ("⌃D ⌃U", "Half a page down or up"),
        ("J K", "Scroll the pane or the page beside a line"),
        ("h l, j k", "In Keys: the last or the next group, and a key of the group in front"),
        ("⌃W h l w W", "Go between the list of views, the list and what is beside it"),
        ("M-⎋", "Give the keys back to the list from the pane or the page beside"),
        ("⌃W j k", "The next or the last section"),
        ("Your keys that resize a pane", "Resize the list of views or the pane beside"),
        ("1 to 9", "Choose that tab, in Tabs"),
        ("h l", "In Resources: close or open a tab's processes"),
        ("n r e p o x", "In Routines: new, run now, edit, pause or resume, open its session, delete"),
        ("h l", "In Slack: go between its sections, the threads and the thread"),
        ("] [", "The next or the last view"),
        ("M-] M-[", "The next or the last group of views"),
        ("M-{ M-}", "Back or forward through tabs and views"),
        ("⇥ ⇧⇥", "Go round the parts of the window, or the views shown at once"),
        ("v", "Go to a view by its name"),
        ("/", "Filter"),
        ("↩ Space", "What can be done with the chosen item"),
        ("⇧F10", "The same, or the view's with nothing chosen"),
        ("m", "What can be done with the view"),
        ("⎋", "Clear the filter, go back to one view, or close"),
        ("q ⌃C M-Space M-w", "Close"),
        ("M-1 to M-9", "Close, and go to that tab"),
        ("M-T", "Close, and reopen the last closed tab"),
        ("M-p", "The palette"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Mission control's keys").font(.system(size: 15, weight: .semibold))
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 18, verticalSpacing: 5) {
                ForEach(Self.keys, id: \.1) { key, what in
                    GridRow {
                        Text(key.withMacKeys).foregroundStyle(.secondary)
                        Text(what)
                    }
                }
            }
            .font(.system(size: 13))
        }
        .padding(20).fixedSize()
        .modifier(PanelLook())
    }
}
