import CoreSpotlight
import Foundation

/// Your notes and the open tabs in Spotlight's index, while the server says
/// they are to be (Settings' `mac_spotlight`): all of them as it says so,
/// then the notes that change, as a watch on their folder reports, and the
/// tabs as the server says they changed. Off, all of it is removed. Its work
/// is done in order on a queue of its own, so what was read before the
/// setting went off is never indexed after it.
public final class Spotlight {
    /// What was chosen in Spotlight, its item's identifier this as JSON.
    public enum Chosen: Codable, Hashable {
        case note(path: String)
        case tab(OpenTab)

        public init?(identifier: String) {
            let read = try? JSONDecoder().decode(Chosen.self, from: Data(identifier.utf8))
            guard let read else { return nil }
            self = read
        }

        var identifier: String {
            let encoder = JSONEncoder()
            // The same each time, since an item is removed by it.
            encoder.outputFormatting = .sortedKeys
            // Strings and a number, which always encode.
            return String(decoding: try! encoder.encode(self), as: UTF8.self)
        }
    }

    /// An open tab, by its id in the server of this process, and by its name
    /// and directory for a server started again.
    public struct OpenTab: Codable, Hashable {
        let server: Int
        let id: String
        let label: String
        let path: String?
    }

    struct Item: Equatable {
        let chosen: Chosen
        let title: String
        let text: String?
    }

    /// Items of one kind, removed together.
    enum Kind: String { case notes, tabs }

    /// More changed notes than this at once are read with all the others.
    private static let most = 100

    private let index: SearchIndex
    /// How long until what failed is done again, twice as long each time it
    /// fails up to `longest`.
    private let patience: Double
    private let queue = DispatchQueue(label: "switchboard.spotlight", qos: .utility)
    // The queue's own.
    private var server: Server?
    private var watch: FolderWatch?
    private var isReadingTabs = false
    /// What is to be done again, and how many times the setting was said.
    private var failed: Set<Work> = []
    private var failures: [Work: Int] = [:]
    private var turn = 0

    private static let longest = 3600.0

    private enum Work { case notes, tabs, removal }

    public convenience init() { self.init(index: SystemIndex(), patience: 30) }

    init(index: SearchIndex, patience: Double) { (self.index, self.patience) = (index, patience) }

    /// The server's word, as the app attaches and as the setting changes.
    public func set(on: Bool, server: Server) {
        queue.async { [self] in
            watch = nil
            (failed, failures) = ([], [:])
            turn += 1
            self.server = on ? server : nil
            for work in on ? [Work.tabs, .notes] : [.removal] { run(work) }
        }
    }

    /// A tab opened, closed or was renamed: read once for the changes of a
    /// second.
    public func tabsChanged() {
        queue.async { [self] in
            guard server != nil, !isReadingTabs else { return }
            isReadingTabs = true
            queue.asyncAfter(deadline: .now() + 1) { [self] in
                isReadingTabs = false
                if server != nil { run(.tabs) }
            }
        }
    }

    /// Waits for what was asked so far.
    func settle() { queue.sync {} }

    /// Does it, and again after a while for as long as it fails (a slow
    /// disk, a busy computer) and the setting is as it was.
    private func run(_ work: Work) {
        let isDone: Bool
        switch work {
        case .notes: isDone = indexNotes()
        case .tabs: isDone = indexTabs()
        case .removal: isDone = index.removeAll()
        }
        guard isDone else { return doAgain(work) }
        failed.remove(work)
        failures[work] = nil
    }

    private func doAgain(_ work: Work) {
        guard failed.insert(work).inserted else { return }
        let turn = turn
        let wait = min(patience * pow(2, Double(failures[work, default: 0])), Spotlight.longest)
        failures[work, default: 0] += 1
        queue.asyncAfter(deadline: .now() + wait) { [weak self] in
            guard let self, self.turn == turn, failed.remove(work) != nil else { return }
            run(work)
        }
    }

    private func indexTabs() -> Bool {
        guard let open = server?.tabs() else { return false }
        let items = open.map { Item(chosen: .tab($0), title: $0.label, text: nil) }
        return index.remove(.tabs) && index.add(items, .tabs)
    }

    private func indexNotes() -> Bool {
        guard let server, var read = server.notes([]) else { return false }
        var isWhole = true
        if watch?.folder != read.dir {
            // Watched before they are read again, so no change falls between.
            watch = FolderWatch(read.dir, on: queue) { [weak self] in self?.noted($0) }
            let again = server.notes([])
            isWhole = again != nil
            read = again ?? read
        }
        // What one that couldn't be read had is kept until it can be.
        let isRead = read.unread.isEmpty
        return (!isRead || index.remove(.notes)) && index.add(items(read), .notes) && isRead
            && isWhole
    }

    /// The notes' folder changed.
    private func noted(_ changes: [FolderWatch.Change]) {
        guard let server, let watch else { return }
        let seen = changes.filter { !$0.isHidden(in: watch.folder) }
        let notes = Set(seen.map(\.path).filter { $0.hasSuffix(".md") })
        // A folder moved says nothing of the notes in it.
        if seen.contains(where: \.isOfFolder) || notes.count > Spotlight.most {
            return run(.notes)
        }
        if notes.isEmpty { return }
        guard let read = server.notes(notes.sorted()) else { return doAgain(.notes) }
        let gone = notes.subtracting(read.notes.map(\.path)).subtracting(read.unread)
        let isDone =
            index.remove(gone.map { Chosen.note(path: $0).identifier })
            && index.add(items(read), .notes) && read.unread.isEmpty
        if !isDone { doAgain(.notes) }
    }

    private func items(_ read: Server.Notes) -> [Item] {
        read.notes.map { Item(chosen: .note(path: $0.path), title: $0.title, text: $0.text) }
    }
}

/// Where items are put, for the tests to stand in for; each says whether it
/// did.
protocol SearchIndex {
    func add(_ items: [Spotlight.Item], _ kind: Spotlight.Kind) -> Bool
    func remove(_ identifiers: [String]) -> Bool
    func remove(_ kind: Spotlight.Kind) -> Bool
    func removeAll() -> Bool
}

/// Spotlight's own, each change waited for so that they are made in order.
private struct SystemIndex: SearchIndex {
    private let index = CSSearchableIndex.default()

    func add(_ items: [Spotlight.Item], _ kind: Spotlight.Kind) -> Bool {
        if items.isEmpty { return true }
        let made = items.map { item in
            let about = CSSearchableItemAttributeSet(contentType: .text)
            about.title = item.title
            about.displayName = item.title
            about.textContent = item.text
            return CSSearchableItem(
                uniqueIdentifier: item.chosen.identifier, domainIdentifier: kind.rawValue,
                attributeSet: about)
        }
        return wait { index.indexSearchableItems(made, completionHandler: $0) }
    }

    func remove(_ identifiers: [String]) -> Bool {
        if identifiers.isEmpty { return true }
        return wait { index.deleteSearchableItems(withIdentifiers: identifiers, completionHandler: $0) }
    }

    func remove(_ kind: Spotlight.Kind) -> Bool {
        wait {
            index.deleteSearchableItems(
                withDomainIdentifiers: [kind.rawValue], completionHandler: $0)
        }
    }

    func removeAll() -> Bool { wait { index.deleteAllSearchableItems(completionHandler: $0) } }

    private func wait(_ change: (@escaping (Error?) -> Void) -> Void) -> Bool {
        let done = DispatchSemaphore(value: 0)
        var failure: Error?
        change { error in
            failure = error
            done.signal()
        }
        guard done.wait(timeout: .now() + 30) == .success else { return false }
        if let failure { NSLog("Spotlight's index: %@", "\(failure)") }
        return failure == nil
    }
}
