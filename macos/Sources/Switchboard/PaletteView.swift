import SwiftUI
import SwitchboardKit

/// The palette while it is up: what is typed, and the row that is lit.
final class PaletteModel: ObservableObject {
    @Published private(set) var palette: Palette
    @Published var typed = "" {
        didSet {
            if typed == oldValue { return }
            lit = nil
            match()
        }
    }
    @Published private(set) var rows: [Palette.Row] = []
    /// None lit by you is the first.
    @Published private var lit: Palette.Row.ID?
    /// The row chosen before the server said what can be done to its thing.
    var waiting: Palette.Row.ID?

    /// How many rows a page is.
    static let page = 9

    init(_ palette: Palette) {
        self.palette = palette
        match()
    }

    func show(_ now: Palette) {
        palette = now
        match()
    }

    private func match() { rows = palette.matching(typed) }

    var chosen: Palette.Row? { rows.first { $0.id == lit } ?? rows.first }

    func light(_ row: Palette.Row) { lit = row.id }

    /// Lights the row this many on: a step goes round, a page stops at the end.
    func move(by step: Int) {
        guard let chosen, let at = rows.firstIndex(where: { $0.id == chosen.id }) else { return }
        let to = at + step
        let isStep = abs(step) == 1
        lit = rows[isStep ? (to + rows.count) % rows.count : min(max(to, 0), rows.count - 1)].id
    }
}

/// Board 246.
struct PaletteView: View {
    @ObservedObject var model: PaletteModel
    let choose: (Palette.Row) -> Void
    @FocusState private var isTyping: Bool
    /// The mouse as it last moved, so rows scrolled under it aren't lit.
    @State private var mouse: CGPoint?

    var body: some View {
        VStack(spacing: 0) {
            TextField("What do you want to do?", text: $model.typed)
                .textFieldStyle(.plain)
                .font(.system(size: 19))
                .focused($isTyping)
                .padding(.horizontal, 18)
                .frame(height: 56)
            Divider()
            rows
            Divider()
            footer
        }
        .frame(width: 620, height: 494)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(.separator))
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .onAppear { isTyping = true }
    }

    private var rows: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(model.rows) { row in
                        PaletteRow(row: row, isChosen: row.id == model.chosen?.id)
                            .onTapGesture { choose(row) }.pointed(when: row.whyNot == nil)
                            .onContinuousHover(coordinateSpace: .global) { phase in
                                guard case .active(let at) = phase else { return }
                                if let mouse, mouse != at { model.light(row) }
                                mouse = at
                            }
                    }
                }
                .padding(6)
            }
            .overlay {
                if model.rows.isEmpty { Text("Nothing matches").foregroundStyle(.secondary) }
            }
            .onChange(of: model.chosen?.id) { _, id in if let id { scroll.scrollTo(id) } }
        }
    }

    private var footer: some View {
        Text((model.chosen?.about ?? "").withMacKeys)
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .lineLimit(2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 18)
            .frame(height: 58)
    }
}

private struct PaletteRow: View {
    let row: Palette.Row
    let isChosen: Bool

    var body: some View {
        HStack(spacing: 10) {
            Text(row.title.withMacKeys).lineLimit(1)
            Text(row.group).font(.system(size: 12)).italic().foregroundStyle(.secondary)
            Spacer(minLength: 8)
            if !row.key.isEmpty { KeyMark(key: row.key) }
        }
        .font(.system(size: 13))
        .opacity(row.whyNot == nil ? 1 : 0.45)
        .padding(.horizontal, 12)
        .frame(height: 36)
        .background(
            isChosen ? AnyShapeStyle(Color.accentColor.opacity(0.25)) : AnyShapeStyle(.clear),
            in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
        .accessibilityHint(row.about)
    }
}
