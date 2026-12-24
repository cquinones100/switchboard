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
        VStack(alignment: .leading, spacing: 9) {
            ForEach(Array(MarkdownBlock.parse(text).enumerated()), id: \.offset) { at, block in
                if let place {
                    draw(block).id(WorkPage.block(place, at))
                } else {
                    draw(block)
                }
            }
        }
        .font(.system(size: 13)).foregroundStyle(look.text).textSelection(.enabled)
        .tint(look.accent)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func inline(_ text: String) -> Text {
        let how = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible)
        var said = (try? AttributedString(markdown: text, options: how)) ?? AttributedString(text)
        // A picture among words is its own words, which open it.
        for run in said.runs where run.link == nil {
            if let picture = run.imageURL { said[run.range].link = picture }
        }
        return Text(marked(said))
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
            inline(words).font(.system(size: [18, 16, 14.5][min(level, 3) - 1], weight: .semibold))
                .padding(.top, 4)
        case .paragraph(let words):
            inline(words).fixedSize(horizontal: false, vertical: true)
        case .item(let depth, let mark, let words):
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text(mark).foregroundStyle(look.dim)
                inline(words).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.leading, CGFloat(depth) * 14)
        case .quote(let words):
            inline(words).foregroundStyle(look.dim).padding(.leading, 10)
                .overlay(alignment: .leading) { Rectangle().fill(look.line).frame(width: 3) }
        case .code(_, let code):
            if let image = diagram(code) {
                Image(decorative: image, scale: 1).resizable().interpolation(.high)
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: CGFloat(image.width) / 2)
                    .accessibilityLabel("Diagram")
            } else {
                Text(marked(AttributedString(code))).font(.system(size: 11.5, design: .monospaced))
                    .fixedSize(horizontal: false, vertical: true).padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(look.list, in: RoundedRectangle(cornerRadius: 6))
            }
        case .table(let rows):
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 14, verticalSpacing: 5) {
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
                Text(marked(Self.linked(words, to: link))).fixedSize(horizontal: false, vertical: true)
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
