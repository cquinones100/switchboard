import Foundation

/// Mission control's Settings as the app draws it (board 267): the categories
/// and your own files, and the options of the one in front, or, while a filter
/// searches them, every option it finds. Made from the core protocol's
/// `settings` view.
public struct SettingsForm: Equatable {
    public struct Category: Equatable, Identifiable {
        /// Its first option, which choosing it chooses.
        public let id: String
        public let title: String
        public let count: Int
        public let changed: Int
        /// How many of its options wait on you: a repository with no way to
        /// land, or one that isn't set up there.
        public let needsYou: Int
        public let isFront: Bool
        /// Whether the filter leaves any of it.
        public let isFound: Bool
    }

    public struct Heading: Equatable {
        public let title: String?
        public let categories: [Category]
    }

    public struct Option: Equatable, Identifiable {
        public let row: MissionControl.Row
        public let title: String
        public let detail: String
        public let control: Core.SettingControl
        public let value: String
        public let isChanged: Bool
        /// Whether it is a setting of the repository over it.
        public let isNested: Bool
        public var id: String { row.id }
    }

    public struct Panel: Equatable {
        /// None over the options of the category in front, which the form's
        /// own title names.
        public let title: String?
        public let options: [Option]
    }

    public let headings: [Heading]
    public let title: String
    public let line: String
    public let panels: [Panel]

    init(_ all: [MissionControl.Section], listing: MissionControl.Listing, searched: String?) {
        let found = Set(listing.sections.flatMap(\.rows).map(\.id))
        let chosen = listing.chosen?.id
        let front = all.first { $0.rows.contains { $0.id == chosen } }
        var headings: [Heading] = []
        for section in all {
            guard let first = section.rows.first else { continue }
            let category = Category(
                id: section.rows.first { found.contains($0.id) }?.id ?? first.id, title: Self.title(of: section),
                count: section.rows.count, changed: Self.changed(in: section),
                needsYou: section.rows.filter { $0.state == .needsYou }.count, isFront: section == front,
                isFound: section.rows.contains { found.contains($0.id) })
            let title = section.heading.map(Self.capitalized)
            if let last = headings.last, last.title == title {
                headings[headings.count - 1] = Heading(title: title, categories: last.categories + [category])
            } else {
                headings.append(Heading(title: title, categories: [category]))
            }
        }
        self.headings = headings
        if let searched {
            let count = found.count
            title = "Matching “\(searched)”"
            line =
                "\(Self.counted(count, "option")) in \(listing.sections.count) "
                + (listing.sections.count == 1 ? "category" : "categories")
            panels = listing.sections.map { section in
                let heading = section.heading.map { "\(Self.capitalized($0)) · " } ?? ""
                return Panel(title: heading + Self.title(of: section), options: section.rows.compactMap(Self.option))
            }
        } else {
            title = front.map(Self.title) ?? ""
            line = front.map(Self.line) ?? ""
            panels = front.map { [Panel(title: nil, options: $0.rows.compactMap(Self.option))] } ?? []
        }
    }

    private static func option(_ row: MissionControl.Row) -> Option? {
        guard let option = row.option else { return nil }
        return Option(
            row: row, title: row.title.trimmingCharacters(in: .whitespaces), detail: row.under.first ?? "",
            control: option.control, value: option.value, isChanged: option.changed,
            isNested: row.title.hasPrefix(" "))
    }

    private static func changed(in section: MissionControl.Section) -> Int {
        section.rows.filter { $0.option?.changed == true }.count
    }

    private static func counted(_ count: Int, _ what: String) -> String {
        "\(count) \(what)\(count == 1 ? "" : "s")"
    }

    private static func line(of section: MissionControl.Section) -> String {
        let count = counted(section.rows.count, "option")
        let file = section.rows.first?.option?.file
        if let file, file != section.title { return "\(count) · kept in \(file)" }
        return switch changed(in: section) {
        case 0: count
        case 1: "\(count) · 1 changed from its default"
        case let changed: "\(count) · \(changed) changed from their defaults"
        }
    }

    /// A file by its own name, and a category as the Mac's headings are.
    private static func title(of section: MissionControl.Section) -> String {
        section.rows.first?.option?.file == section.title ? section.title : capitalized(section.title)
    }

    private static let small: Set = ["a", "an", "and", "at", "for", "in", "of", "on", "or", "the", "to"]

    static func capitalized(_ words: String) -> String {
        words.split(separator: " ").map(String.init).enumerated().map { at, word in
            at > 0 && small.contains(word) ? word : word.prefix(1).uppercased() + word.dropFirst()
        }
        .joined(separator: " ")
    }
}

extension MissionControl {
    /// Whether Settings is in front by itself, its categories beside its
    /// options.
    public var showsCategories: Bool { isAlone && front == Self.settings && says(front) == nil }

    private var searched: String? {
        let typed = (filter?.text ?? "").trimmingCharacters(in: .whitespaces)
        return typed.isEmpty ? nil : typed
    }

    /// Whether only the options of the category in front are shown, where a
    /// filter shows every category it finds something in.
    var showsOneCategory: Bool { showsCategories && searched == nil }

    public func settingsForm(of listing: Listing) -> SettingsForm {
        SettingsForm(itemSections(of: Self.settings), listing: listing, searched: searched)
    }

    /// Chooses the first option of the category this many on.
    mutating func stepCategory(_ by: Int) {
        let sections = sections(of: Self.settings)
        guard let now = chosen(in: Self.settings),
            let at = sections.firstIndex(where: { $0.rows.contains { $0.id == now.id } })
        else { return }
        let to = min(max(at + by, 0), sections.count - 1)
        if to != at { choose(sections[to].rows[0].id, in: Self.settings) }
    }

    /// A category pressed with the mouse: the categories have the keys, and
    /// its first option is chosen.
    public mutating func press(category option: String) {
        choose(option, in: Self.settings)
        give(keysTo: .categories)
    }
}
