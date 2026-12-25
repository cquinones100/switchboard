import Foundation

/// The repository the app's sidebar is filtered to in a session, by the
/// directory of its main clone, apart from the terminal's sidebar.
public struct RepositoryFilter: Codable, Equatable {
    /// As many as the terminal's sidebar keeps (src/sidebar/mod.rs).
    static let most = 20

    public private(set) var repository: String?
    /// The ones it was filtered to, the last first.
    private(set) var recent: [String] = []
    /// Whether Other repos is unfolded.
    var isOpen = false

    /// Filters it to a repository, or to none, with Other repos folded.
    mutating func set(_ now: String?) {
        (repository, isOpen) = (now, false)
        guard let now else { return }
        recent = Array(([now] + recent.filter { $0 != now }).prefix(Self.most))
    }
}

extension Core.Parts {
    /// The groups of the other repositories' tabs under a filter: those whose
    /// reminder is due, and the rest.
    static let elsewhere = "reminders-elsewhere", others = "other-repos"

    /// The tabs in the groups a sidebar filtered to a repository has.
    func filed(under repository: String?) -> Core.Parts {
        guard let repository else { return self }
        let order = Dictionary(groups.enumerated().map { ($1.key, $0) }) { first, _ in first }
        let rest = tabs.values.filter { $0.repositoryKey != repository }
        let due = rest.filter { $0.reminder?.due == true }.sorted { $0.number < $1.number }
        let others = rest.filter { $0.reminder?.due != true }.sorted {
            (order[$0.group] ?? order.count, $0.place) < (order[$1.group] ?? order.count, $1.place)
        }
        var filed = self
        for (group, its) in [(Self.elsewhere, due), (Self.others, others)] {
            for (place, tab) in its.enumerated() {
                filed.tabs[tab.id]?.group = group
                filed.tabs[tab.id]?.place = place
            }
        }
        filed.groups += [
            Core.Group(key: Self.elsewhere, name: "Reminders elsewhere"), Core.Group(key: Self.others, name: "Other repos"),
        ]
        return filed
    }

    /// Whether the sidebar leaves a tab out: its reminder is to come, and
    /// Settings' "Reminders in the sidebar" is off.
    func isLeftOut(_ tab: Core.Tab) -> Bool {
        settings["sidebar_reminders"] == .on(false) && tab.group == "later" && tab.reminder != nil
    }
}

/// The repositories a session's tabs are in, to filter the sidebar to one.
struct Repositories {
    /// Each one's directory and how many tabs are in it, those picked last
    /// first, then those of the tabs last in front, then by name.
    let all: [(key: String, tabs: Int)]

    init(of tabs: [Core.Tab], recent: [String] = [], fronted: [Core.TabId] = []) {
        let counted = Dictionary(tabs.compactMap { tab in tab.repositoryKey.map { ($0, 1) } }, uniquingKeysWith: +)
        let visited = fronted.compactMap { id in tabs.first { $0.id == id }?.repositoryKey }
        let rank = { (key: String) in
            (recent.firstIndex(of: key) ?? .max, visited.firstIndex(of: key) ?? .max, Self.name(of: key).lowercased(), key)
        }
        all = counted.map { ($0.key, $0.value) }.sorted { rank($0.key) < rank($1.key) }
    }

    static func name(of key: String) -> String { key.split(separator: "/").last.map(String.init) ?? key }

    /// Whether another has a folder of the same name.
    func isShared(_ key: String) -> Bool { title(of: key) != Self.name(of: key) }

    /// Its folder's name, after as many of those it is in as tell it from
    /// another of the same name.
    func title(of key: String) -> String {
        let folders = key.split(separator: "/")
        let same = all.map { $0.key.split(separator: "/") }.filter { $0 != folders && $0.last == folders.last }
        let count = (1...max(1, folders.count)).first { count in
            !same.contains { $0.suffix(count) == folders.suffix(count) }
        }
        return folders.isEmpty ? key : folders.suffix(count ?? folders.count).joined(separator: "/")
    }

    /// The list of them, on the one to go to: the last one picked that isn't
    /// the one there is.
    func menu(now: String?) -> OptionsMenu {
        let every = OptionsMenu.Option("Every repository", .repository(nil), detail: now == nil ? "Now" : "")
        let rows = all.map { key, tabs in
            let count = tabs == 1 ? "1 tab" : "\(tabs) tabs"
            return OptionsMenu.Option(title(of: key), .repository(key), detail: key == now ? "\(count) · now" : count)
        }
        var menu = OptionsMenu("Filter the sidebar to a repository")
        let options = now == nil ? rows + [every] : [every] + rows
        let next = options.firstIndex { if case .repository(let key?) = $0.does { key != now } else { false } }
        menu.start(options, choosing: next ?? 0)
        return menu
    }
}
