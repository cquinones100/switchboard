import Foundation

/// What the app asks of the workspace by its commands, each run as the
/// installed binary's and waited for, so never on the main queue.
extension Server {
    /// What `notes-index` answers.
    struct Notes: Decodable {
        struct Note: Decodable {
            let path: String
            let title: String
            let text: String
        }
        /// The notes' folder.
        let dir: String
        var notes: [Note]
        /// The last one's path while there are more after it.
        let next: String?
        /// The paths of notes that are there and couldn't be read.
        var unread: [String]
    }

    public var drops: Drops { Drops(folder: directory.appending(path: "drops")) }

    /// Types text into a pane as a paste; whether it was.
    public func paste(_ text: String, into pane: Int) -> Bool {
        ask(["send-keys", "-p", "-t", "%\(pane)", "--", text]) != nil
    }

    /// Goes to what was chosen in Spotlight; whether it is still there.
    public func open(_ chosen: Spotlight.Chosen) -> Bool {
        switch chosen {
        case .note(let path):
            // Asked again while the Notes a server brought back is starting.
            for _ in 0..<15 {
                guard let said = ask(["open-note", path]) else { return false }
                if said.isEmpty { return true }
                sleep(1)
            }
            return false
        case .tab(let tab):
            // A server just started takes a moment to name its tabs.
            for attempt in 0..<5 {
                if attempt > 0 { sleep(1) }
                guard let open = tabs() else { return false }
                if let id = find(tab, in: open) {
                    return ask(["switch-client", "-a", "-t", id]) != nil
                }
                if open.first?.server == tab.server { return false }
            }
            return false
        }
    }

    /// The id a tab has now. A server started again brings its tabs back
    /// with their ids, unless it was told to give them new ones.
    private func find(_ tab: Spotlight.OpenTab, in open: [Spotlight.OpenTab]) -> String? {
        let same = open.first { now in
            now.id == tab.id
                && (now.server == tab.server || now.label == tab.label
                    || (tab.path != nil && now.path == tab.path))
        }
        // While its own server runs, a tab without its id has closed.
        let again = open.first { $0.server != tab.server && $0.label == tab.label }
        return (same ?? again)?.id
    }

    /// The open tabs, or `nil` when the server doesn't answer.
    func tabs() -> [Spotlight.OpenTab]? {
        struct List: Decodable {
            struct Session: Decodable { let tabs: [Tab] }
            struct Tab: Decodable {
                let id: String
                let label: String
                let path: String?
            }
            let pid: Int
            let sessions: [Session]
        }
        let list = ask(["list"]).flatMap { try? JSONDecoder().decode(List.self, from: $0) }
        return list.map { list in
            list.sessions.flatMap(\.tabs).map {
                Spotlight.OpenTab(server: list.pid, id: $0.id, label: $0.label, path: $0.path)
            }
        }
    }

    /// Your notes, or only those at `paths`; `nil` where the server refuses.
    func notes(_ paths: [String]) -> Notes? {
        guard var all = page(of: paths, after: []) else { return nil }
        var next = all.next
        while let after = next {
            guard let more = page(of: paths, after: ["--after", after]) else { return nil }
            all.notes += more.notes
            all.unread += more.unread
            next = more.next
        }
        return all
    }

    private func page(of paths: [String], after: [String]) -> Notes? {
        let read = ask(["notes-index"] + after + paths)
        return read.flatMap { try? JSONDecoder().decode(Notes.self, from: $0) }
    }

    private func ask(_ command: [String]) -> Data? {
        output(of: binary, command, environment: environment, seconds: 30)
    }
}
