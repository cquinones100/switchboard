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
    private static let row = Scale.tab + Scale.wide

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
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(form.headings.enumerated()), id: \.offset) { _, heading in
                        if let title = heading.title {
                            Text(title).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary)
                                .padding(.horizontal, Scale.pad).frame(height: Scale.head).padding(.top, Scale.headGap)
                        }
                        ForEach(heading.categories) { row($0) }
                    }
                }
                .padding(.horizontal, Scale.pad).padding(.vertical, Scale.space)
            }
            .onChange(of: front, initial: true) { _, now in if let now { scroll.scrollTo(now) } }
        }
        .background(RightClick { act(.viewMenu(MissionControl.settings)) })
    }

    private var front: String? { form.headings.flatMap(\.categories).first(where: \.isFront)?.id }

    private func row(_ category: SettingsForm.Category) -> some View {
        let hasKeys = category.isFront && control.focus == .categories
        return HStack(spacing: Scale.space) {
            Text(category.title).fontWeight(category.isFront ? .semibold : .regular).lineLimit(1)
            Spacer(minLength: Scale.lead)
            if category.needsYou > 0 {
                Chip(words: category.needsYou == 1 ? "1 needs you" : "\(category.needsYou) need you", color: Core.ItemState.needsYou.color)
            }
            if category.changed > 0 {
                Chip(words: "\(category.changed) changed", color: hasKeys ? .white : .accentColor)
            }
            Text("\(category.count)").font(.system(size: Scale.small)).opacity(0.6)
        }
        .foregroundStyle(hasKeys ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .opacity(category.isFound ? 1 : 0.4)
        .padding(.horizontal, Scale.pad).frame(height: Scale.row)
        .background(
            hasKeys
                ? AnyShapeStyle(Color.accentColor) : category.isFront ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: Scale.round))
        .contentShape(Rectangle()).lit().id(category.id)
        .onTapGesture { if category.isFound { act(.category(category.id)) } }.pointed(when: category.isFound)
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
                            Text(form.title).font(.system(size: Scale.title, weight: .bold))
                            Text(form.line).foregroundStyle(.secondary).padding(.top, Scale.lead).padding(.bottom, Scale.pad)
                        }
                        ForEach(Array(form.panels.enumerated()), id: \.offset) { _, panel in
                            if let title = panel.title {
                                Text(title).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(.secondary)
                                    .padding(.top, Scale.pad).padding(.bottom, Scale.space)
                            }
                            self.panel(panel)
                        }
                    }
                    .frame(maxWidth: 760, alignment: .leading)
                    .padding(.horizontal, Scale.wide).padding(.vertical, Scale.wide)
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
                    .modifier(Ring(isOn: isChosen && control.focus == .list, radius: Scale.corner))
                    .id(option.id)
            }
        }
        .background(Color(nsColor: .controlBackgroundColor))
        .clipShape(RoundedRectangle(cornerRadius: Scale.corner))
        .overlay { RoundedRectangle(cornerRadius: Scale.corner).strokeBorder(.separator) }
    }
}

/// An option: its name with what is unusual of it, its description under it,
/// whole once it is chosen, and its control.
private struct OptionRow: View {
    let option: SettingsForm.Option
    let isChosen: Bool
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        HStack(spacing: Scale.wide) {
            VStack(alignment: .leading, spacing: Scale.lead) {
                HStack(spacing: Scale.space) {
                    Text(option.title.withMacKeys).fontWeight(.medium).lineLimit(1)
                    if option.isChanged { Chip(words: "Changed", color: .accentColor) }
                }
                Text(option.detail.withMacKeys).font(.system(size: Scale.small)).foregroundStyle(.secondary)
                    .lineLimit(isChosen ? nil : 2).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .onClick { act(.press(row: option.id, in: MissionControl.settings)) }
            .onRightClick { act(.rowMenu(row: option.id, in: MissionControl.settings)) }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
            control
        }
        .padding(.leading, option.isNested ? 3 * Scale.wide : Scale.wide).padding(.trailing, Scale.wide).padding(.vertical, Scale.space)
    }

    @ViewBuilder private var control: some View {
        switch option.control {
        case .onOff(let isOn):
            Toggle(option.title, isOn: Binding { isOn } set: { _ in act(.flip(option: option.id)) })
                .labelsHidden().toggleStyle(.switch).controlSize(.small).tint(.green).focusable(false)
                // A click on it or just past it is the frame's.
                .allowsHitTesting(false).frame(height: Scale.button).onClick { act(.flip(option: option.id)) }
        case .menu:
            button {
                HStack(spacing: Scale.space) {
                    value
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: Scale.glyph, weight: .semibold))
                }
                .padding(.leading, Scale.pad).padding(.trailing, Scale.space).frame(height: Scale.button)
                .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
            }
        case .field:
            button {
                value.foregroundStyle(.secondary).padding(.horizontal, Scale.pad).frame(height: Scale.button)
                    .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: Scale.round))
                    .overlay { RoundedRectangle(cornerRadius: Scale.round).strokeBorder(.separator) }
            }
        case .file:
            button {
                value.padding(.horizontal, Scale.pad).frame(height: Scale.button)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: Scale.round))
            }
        }
    }

    private var value: some View {
        Text(option.value.withMacKeys).font(.system(size: Scale.plain)).lineLimit(1).truncationMode(.middle)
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
        Text(words).font(.system(size: Scale.small, weight: .semibold)).foregroundStyle(color).lineLimit(1).fixedSize()
            .padding(.horizontal, Scale.pad).frame(height: Scale.pill).background(.quaternary, in: Capsule())
    }
}
