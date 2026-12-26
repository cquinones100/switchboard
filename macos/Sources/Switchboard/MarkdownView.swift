import SwiftUI
import SwitchboardKit

/// A description's Markdown, its Mermaid diagrams and its pictures as the
/// server had them, by their source and their link.
struct MarkdownView: View {
    @Environment(\.look) private var look
    let text: String
    let diagrams: [Mission.Diagram]
    @ObservedObject var pictures: Pictures
    /// What its blocks are scrolled to by (`WorkPage.block`), for a text a
    /// search looks in.
    var place: String?
    @Environment(\.sought) private var sought

    var body: some View {
        VStack(alignment: .leading, spacing: Scale.pad) {
            ForEach(Array(MarkdownBlock.parse(text).enumerated()), id: \.offset) { at, block in
                if let place {
                    draw(block).id(WorkPage.block(place, at))
                } else {
                    draw(block)
                }
            }
        }
        .font(.system(size: Scale.text)).foregroundStyle(look.text).textSelection(.enabled)
        .tint(look.accent)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func inline(_ text: String) -> LinkedText {
        let how = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible)
        let said = try? AttributedString(markdown: text, options: how)
        return LinkedText(marked(said ?? AttributedString(text)))
    }

    static func linked(_ words: String, to link: String) -> AttributedString {
        var said = AttributedString(words)
        said.link = URL(string: link)
        return said
    }

    private func marked(_ text: AttributedString) -> AttributedString {
        text.marking(sought, in: look)
    }

    @ViewBuilder private func draw(_ block: MarkdownBlock) -> some View {
        switch block {
        case .heading(let level, let words):
            inline(words).font(.system(size: level < 3 ? Scale.title : Scale.text, weight: level == 1 ? .bold : .semibold))
                .padding(.top, Scale.lead)
        case .paragraph(let words):
            inline(words).fixedSize(horizontal: false, vertical: true)
        case .item(let depth, let mark, let words):
            HStack(alignment: .firstTextBaseline, spacing: Scale.space) {
                Text(mark).foregroundStyle(look.dim)
                inline(words).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.leading, Double(depth) * 2 * Scale.space)
        case .quote(let words):
            inline(words).foregroundStyle(look.dim).padding(.leading, Scale.pad)
                .overlay(alignment: .leading) { Rectangle().fill(look.line).frame(width: 3) }
        case .code(_, let code):
            if let image = diagram(code) {
                Image(decorative: image, scale: 1).resizable().interpolation(.high)
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: CGFloat(image.width) / 2)
                    .accessibilityLabel("Diagram")
            } else {
                Text(marked(AttributedString(code))).font(.system(size: Scale.small, design: .monospaced))
                    .fixedSize(horizontal: false, vertical: true).padding(Scale.pad)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(look.list, in: RoundedRectangle(cornerRadius: Scale.round))
            }
        case .table(let rows):
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Scale.wide, verticalSpacing: Scale.space) {
                ForEach(Array(rows.enumerated()), id: \.offset) { at, row in
                    GridRow {
                        ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                            inline(cell).fontWeight(at == 0 ? .semibold : .regular)
                        }
                    }
                }
            }
        case .picture(let link, let words):
            if let image = diagram(link) {
                Image(decorative: image, scale: 1).resizable().interpolation(.high)
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: CGFloat(image.width) / 2)
                    .accessibilityLabel("Picture")
            } else {
                LinkedText(marked(Self.linked(words, to: link))).fixedSize(horizontal: false, vertical: true)
            }
        case .rule: Divider()
        }
    }

    private func diagram(_ code: String) -> CGImage? {
        let bare = { (text: String) in text.trimmingCharacters(in: .whitespacesAndNewlines) }
        let found = diagrams.first { bare($0.source) == bare(code) }
        return found.flatMap { pictures.images[$0.key] }
    }
}
