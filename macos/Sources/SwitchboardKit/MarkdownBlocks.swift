import Foundation

/// A description's Markdown as blocks to draw one under another: SwiftUI
/// draws what is inside a line (`AttributedString`), not the blocks.
public enum MarkdownBlock: Equatable {
    case heading(Int, String)
    case paragraph(String)
    /// An item of a list: how deep, its bullet, number or box, its words.
    case item(depth: Int, mark: String, String)
    case quote(String)
    /// A code block, by its language.
    case code(String, String)
    case table([[String]])
    /// A picture on a line of its own, by its link, and the words it has while
    /// it isn't drawn, the terminal views'.
    case picture(String, String)
    case rule

    /// What it says, for a search to look in.
    var words: String {
        switch self {
        case .heading(_, let words), .paragraph(let words), .item(_, _, let words), .quote(let words),
            .code(_, let words), .picture(_, let words):
            words
        case .table(let rows): rows.map { $0.joined(separator: " ") }.joined(separator: "\n")
        case .rule: ""
        }
    }

    public static func parse(_ text: String) -> [MarkdownBlock] {
        var blocks: [MarkdownBlock] = []
        var words: [String] = []
        var isUnderHeader = false
        let end = {
            if !words.isEmpty { blocks.append(.paragraph(words.joined(separator: "\n"))) }
            words = []
        }
        let lines = withoutComments(text).components(separatedBy: "\n")
        var at = 0
        while at < lines.count {
            let line = lines[at]
            let bare = line.trimmingCharacters(in: .whitespaces)
            at += 1
            if let fence = ["```", "~~~"].first(where: bare.hasPrefix) {
                end()
                var code: [String] = []
                while at < lines.count,
                    !lines[at].trimmingCharacters(in: .whitespaces).hasPrefix(fence)
                {
                    code.append(lines[at])
                    at += 1
                }
                at += 1
                let language = bare.drop { $0 == fence.first }.trimmingCharacters(in: .whitespaces)
                blocks.append(.code(language, code.joined(separator: "\n")))
            } else if bare.isEmpty {
                end()
            } else if let heading = heading(bare) {
                end()
                blocks.append(heading)
            } else if let pictures = pictures(bare) {
                end()
                blocks += pictures
            } else if isRule(bare) {
                end()
                blocks.append(.rule)
            } else if bare.hasPrefix(">") {
                end()
                let said = String(bare.dropFirst()).trimmingCharacters(in: .whitespaces)
                if case .quote(let before) = blocks.last {
                    blocks[blocks.count - 1] = .quote(before + "\n" + said)
                } else {
                    blocks.append(.quote(said))
                }
            } else if bare.hasPrefix("|") {
                end()
                let cells = cells(bare)
                let isRuled = cells.allSatisfy { !$0.isEmpty && $0.allSatisfy("-: ".contains) }
                if case .table(let rows) = blocks.last {
                    // Only the line under the header rules it.
                    if !isRuled || !isUnderHeader { blocks[blocks.count - 1] = .table(rows + [cells]) }
                    isUnderHeader = false
                } else {
                    blocks.append(.table([cells]))
                    isUnderHeader = true
                }
            } else if let item = item(line) {
                end()
                if case .item(_, _, let said) = item, let pictures = pictures(said) {
                    blocks += pictures
                } else {
                    blocks.append(item)
                }
            } else if words.isEmpty, line.first == " ", case .item(let depth, let mark, let said) = blocks.last {
                // A line going on with the item before it.
                blocks[blocks.count - 1] = .item(depth: depth, mark: mark, said + "\n" + bare)
            } else {
                words.append(bare)
            }
        }
        end()
        return blocks.map(\.readable)
    }

    /// With what its words have of HTML and pictures made what is drawn
    /// inside a line.
    private var readable: MarkdownBlock {
        switch self {
        case .heading(let level, let words): .heading(level, Self.inline(words))
        case .paragraph(let words): .paragraph(Self.inline(words))
        case .item(let depth, let mark, let words): .item(depth: depth, mark: mark, Self.inline(words))
        case .quote(let words): .quote(Self.inline(words))
        case .table(let rows): .table(rows.map { $0.map(Self.inline) })
        case .code, .picture, .rule: self
        }
    }

    private static func withoutComments(_ text: String) -> String {
        text.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "(?s)<!--.*?-->", with: "", options: .regularExpression)
    }

    private static func heading(_ line: String) -> MarkdownBlock? {
        let level = line.prefix { $0 == "#" }.count
        let rest = line.dropFirst(level)
        guard (1...6).contains(level), rest.first == " " else { return nil }
        return .heading(level, rest.trimmingCharacters(in: .whitespaces))
    }

    private enum Piece {
        /// What is left as it is written.
        case text(String)
        /// A tag that only lays out what is in it.
        case tag
        case picture(link: String, alt: String)
        case link(String, to: String)
    }

    /// A line's words, with the pictures in it, Markdown's or the `<img>`
    /// GitHub writes for one pasted, and its other HTML taken apart.
    private static func pieces(_ text: String) -> [Piece] {
        let special =
            #/(?<code>`+[^`]+`+)|\[!\[(?<badge>[^\]]*)\]\([^)]*\)\]\((?<to>[^)\s]+)[^)]*\)|!\[(?<alt>[^\]]*)\]\((?<source>[^)\s]+)[^)]*\)|<img\s(?<image>[^>]*)>|<a\s[^>]*?href="(?<href>[^"]+)"[^>]*>(?<words>[^<]+)<\/a>|(?<break><br\s*\/?>)|<\/?(?:a|b|strong|i|em|p|div|span|center|picture|source|details|summary|sub|sup|kbd)(?:\s[^>]*)?>/#
            .ignoresCase()
        var (pieces, at): ([Piece], String.Index) = ([], text.startIndex)
        for found in text.matches(of: special) {
            pieces.append(.text(String(text[at..<found.range.lowerBound])))
            at = found.range.upperBound
            let it = found.output
            if it.code != nil {
                pieces.append(.text(String(it.0)))
            } else if let badge = it.badge, let to = it.to {
                pieces.append(.link(said(String(badge)), to: String(to)))
            } else if let alt = it.alt, let source = it.source {
                pieces.append(.picture(link: String(source), alt: String(alt)))
            } else if let image = it.image {
                let source = image.firstMatch(of: #/\bsrc="([^"]+)"/#)?.output.1 ?? ""
                let alt = image.firstMatch(of: #/\balt="([^"]*)"/#)?.output.1 ?? ""
                pieces.append(.picture(link: plain(source), alt: plain(alt)))
            } else if let href = it.href, let words = it.words {
                pieces.append(.link(plain(words), to: plain(href)))
            } else {
                pieces.append(it.break == nil ? .tag : .text("\n"))
            }
        }
        return pieces + [.text(String(text[at...]))]
    }

    private static func plain(_ html: Substring) -> String {
        html.replacingOccurrences(of: "&quot;", with: "\"").replacingOccurrences(of: "&amp;", with: "&")
    }

    /// The words of a picture that isn't drawn, the terminal views'.
    private static func said(_ alt: String) -> String {
        let alt = alt.trimmingCharacters(in: .whitespaces)
        return alt.isEmpty ? "Image →" : "Image: \(alt) →"
    }

    /// The pictures of a line that has nothing else.
    private static func pictures(_ line: String) -> [MarkdownBlock]? {
        var pictures: [MarkdownBlock] = []
        for piece in pieces(line) {
            switch piece {
            case .picture(let link, let alt) where link.hasPrefix("https:"): pictures.append(.picture(link, said(alt)))
            case .text(let words) where words.allSatisfy(\.isWhitespace): break
            case .tag: break
            default: return nil
            }
        }
        return pictures.isEmpty ? nil : pictures
    }

    /// A block's words in Markdown alone, a picture among them a link to it.
    private static func inline(_ text: String) -> String {
        pieces(text).map { piece in
            switch piece {
            case .text(let words): words
            case .tag: ""
            case .picture(let link, let alt): linked(said(alt), to: link)
            case .link(let words, let to): linked(words, to: to)
            }
        }.joined()
    }

    private static func linked(_ words: String, to link: String) -> String {
        let written = words.replacing(#/[\[\]\\`*_<]/#) { "\\" + $0.output }
        return "[\(written)](<\(link)>)"
    }

    private static func isRule(_ line: String) -> Bool {
        let marks = line.filter { $0 != " " }
        guard marks.count >= 3, let first = marks.first else { return false }
        return "-*_".contains(first) && marks.allSatisfy { $0 == first }
    }

    private static func cells(_ line: String) -> [String] {
        var inside = Substring(line).dropFirst()
        if inside.last == "|" { inside = inside.dropLast() }
        return inside.split(separator: "|", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespaces) }
    }

    private static func item(_ line: String) -> MarkdownBlock? {
        let indent = line.prefix { $0 == " " || $0 == "\t" }
        let depth = indent.reduce(0) { $0 + ($1 == "\t" ? 4 : 1) } / 2
        let rest = line.dropFirst(indent.count)
        let number = rest.prefix { $0.isASCII && $0.isNumber }
        var mark = "•"
        var said: Substring
        if let first = rest.first, "-*+".contains(first), rest.dropFirst().first == " " {
            said = rest.dropFirst(2)
        } else if !number.isEmpty, number.count < 10,
            [". ", ") "].contains(String(rest.dropFirst(number.count).prefix(2)))
        {
            mark = number + "."
            said = rest.dropFirst(number.count + 2)
        } else {
            return nil
        }
        for (box, drawn) in [("[ ] ", "☐"), ("[x] ", "☑"), ("[X] ", "☑")] where said.hasPrefix(box) {
            (mark, said) = (drawn, said.dropFirst(4))
        }
        return .item(depth: depth, mark: mark, said.trimmingCharacters(in: .whitespaces))
    }
}
