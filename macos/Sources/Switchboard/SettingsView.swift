import SwiftUI
import SwitchboardKit

/// Mission control's Settings (board 267), as System Settings has it: the
/// categories and your own files, and the options of the one in front as a
/// form.
struct SettingsView: View {
    let control: MissionControl
    let form: SettingsForm
    let chosen: String?
    let act: (MissionControlView.Act) -> Void

    /// An option's with a line under it, which the keys that go half a page
    /// count by.
    private static let row = 56.0

    var body: some View {
        HStack(spacing: 0) {
            categories.frame(width: 264)
            Divider()
            options
        }
    }

    private var categories: some View {
        ScrollViewReader { scroll in
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(form.headings.enumerated()), id: \.offset) { _, heading in
                        if let title = heading.title {
                            Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                                .padding(.horizontal, 10).frame(height: 26).padding(.top, 4)
                        }
                        ForEach(heading.categories) { row($0) }
                    }
                }
                .padding(.horizontal, 10).padding(.vertical, 8)
            }
            .onChange(of: front, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
        }
        .background(RightClick { act(.viewMenu(MissionControl.settings)) })
    }

    private var front: String? { form.headings.flatMap(\.categories).first(where: \.isFront)?.id }

    private func row(_ category: SettingsForm.Category) -> some View {
        let hasKeys = category.isFront && control.focus == .categories
        return HStack(spacing: 8) {
            Text(category.title).fontWeight(category.isFront ? .semibold : .regular).lineLimit(1)
            Spacer(minLength: 4)
            if category.needsYou > 0 {
                Chip(words: category.needsYou == 1 ? "1 needs you" : "\(category.needsYou) need you", color: Core.ItemState.needsYou.color)
            }
            if category.changed > 0 {
                Chip(words: "\(category.changed) changed", color: hasKeys ? .white : .accentColor)
            }
            Text("\(category.count)").font(.system(size: 11)).opacity(0.6)
        }
        .foregroundStyle(hasKeys ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .opacity(category.isFound ? 1 : 0.4)
        .padding(.horizontal, 10).frame(height: 28)
        .background(
            hasKeys
                ? AnyShapeStyle(Color.accentColor) : category.isFront ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle()).lit().id(category.id)
        .onTapGesture { if category.isFound { act(.category(category.id)) } }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(category.isFront ? [.isButton, .isSelected] : .isButton)
    }

    private var options: some View {
        GeometryReader { room in
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if form.panels.isEmpty {
                            Text("Nothing matches").foregroundStyle(.secondary)
                        } else {
                            Text(form.title).font(.system(size: 19, weight: .bold))
                            Text(form.line).foregroundStyle(.secondary).padding(.top, 4).padding(.bottom, 12)
                        }
                        ForEach(Array(form.panels.enumerated()), id: \.offset) { _, panel in
                            if let title = panel.title {
                                Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                                    .padding(.top, 10).padding(.bottom, 6)
                            }
                            self.panel(panel)
                        }
                    }
                    .frame(maxWidth: 760, alignment: .leading)
                    .padding(.horizontal, 26).padding(.vertical, 16)
                    .frame(minWidth: room.size.width, minHeight: room.size.height, alignment: .topLeading)
                    .background(RightClick { act(.viewMenu(MissionControl.settings)) })
                }
                .onChange(of: chosen, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
            }
            .onChange(of: max(1, Int(room.size.height / Self.row)), initial: true) { _, now in act(.rows(now)) }
        }
    }

    private func panel(_ panel: SettingsForm.Panel) -> some View {
        LazyVStack(spacing: 0) {
            ForEach(panel.options) { option in
                let isChosen = option.id == chosen
                OptionRow(option: option, isChosen: isChosen, act: act)
                    .background(isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear))
                    .overlay(alignment: .bottom) { if option.id != panel.options.last?.id { Divider() } }
                    .modifier(Ring(isOn: isChosen && control.focus == .list, radius: 9))
                    .id(option.id)
            }
        }
        .background(Color(nsColor: .controlBackgroundColor))
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
    }
}

/// An option: its name with what is unusual of it, its description under it,
/// whole once it is chosen, and its control.
private struct OptionRow: View {
    let option: SettingsForm.Option
    let isChosen: Bool
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        HStack(spacing: 18) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(option.title.withMacKeys).fontWeight(.medium).lineLimit(1)
                    if option.isChanged { Chip(words: "Changed", color: .accentColor) }
                }
                Text(option.detail.withMacKeys).font(.system(size: 11.5)).foregroundStyle(.secondary)
                    .lineLimit(isChosen ? nil : 2).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { act(.press(row: option.id, in: MissionControl.settings)) }
            .onRightClick { act(.rowMenu(row: option.id, in: MissionControl.settings)) }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
            control
        }
        .padding(.leading, option.isNested ? 32 : 14).padding(.trailing, 14).padding(.vertical, 10)
    }

    @ViewBuilder private var control: some View {
        switch option.control {
        case .onOff(let isOn):
            Toggle(option.title, isOn: Binding { isOn } set: { _ in act(.flip(option: option.id)) })
                .labelsHidden().toggleStyle(.switch).controlSize(.small).tint(.green).focusable(false)
        case .menu:
            button {
                HStack(spacing: 8) {
                    value
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 8, weight: .semibold))
                }
                .padding(.leading, 9).padding(.trailing, 6).frame(height: 22)
                .background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
            }
        case .field:
            button {
                value.foregroundStyle(.secondary).padding(.horizontal, 8).frame(height: 22)
                    .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 5))
                    .overlay { RoundedRectangle(cornerRadius: 5).strokeBorder(.separator) }
            }
        case .file:
            button {
                value.padding(.horizontal, 10).frame(height: 22)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
            }
        }
    }

    private var value: some View {
        Text(option.value.withMacKeys).font(.system(size: 12)).lineLimit(1).truncationMode(.middle)
            .frame(maxWidth: 220).fixedSize()
    }

    private func button(_ label: () -> some View) -> some View {
        Button { act(.change(option: option.id)) } label: { label() }
            .buttonStyle(Bare()).focusable(false).lit()
            .accessibilityLabel("\(option.title): \(option.value)")
    }
}

private struct Chip: View {
    let words: String
    let color: Color

    var body: some View {
        Text(words).font(.system(size: 11, weight: .semibold)).foregroundStyle(color).lineLimit(1).fixedSize()
            .padding(.horizontal, 8).frame(height: 16).background(.quaternary, in: Capsule())
    }
}
