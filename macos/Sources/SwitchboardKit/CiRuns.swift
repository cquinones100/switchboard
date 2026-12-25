import Foundation

/// Mission control's CI view as board 258 draws it: the runs by repository,
/// each failed check of one a row of its own under it.
extension MissionControl {
    static let ci: Core.ViewId = "ci"

    /// What a row of the CI view is: a run, or one of its failed checks.
    public struct CiRow: Equatable {
        /// The run's item, which a check's row is of too.
        let item: Core.ItemId
        public let run: Core.CiRun
        public let check: Core.FailedCheck?
        /// The key of the tab its PR is open in, or that it is landing.
        public let place: String

        /// A failed check by itself, as it is read beside the list.
        public init(of check: Core.FailedCheck, in run: Core.CiRun) {
            self.init(item: "", run: run, check: check, place: "")
        }

        init(item: Core.ItemId, run: Core.CiRun, check: Core.FailedCheck?, place: String) {
            (self.item, self.run, self.check, self.place) = (item, run, check, place)
        }

        /// Whose the check read beside the list is.
        public var facts: String { [run.branch, prs].filter { !$0.isEmpty }.joined(separator: " · ") }

        var prs: String {
            let numbers = run.prs.map(String.init)
            guard let last = numbers.last else { return "" }
            return numbers.count == 1
                ? "PR \(last)" : "PRs \(numbers.dropLast().joined(separator: ", ")) and \(last)"
        }

        /// How long it took, or has so far.
        public func ran(now: Date = .now) -> String {
            if let check { return check.took.map(Core.ran) ?? "" }
            if let since = run.since {
                let minutes = max(0, Int(now.timeIntervalSince1970 - Double(since) / 1000) / 60)
                let long = minutes < 60 ? "\(minutes)m" : "\(minutes / 60)h \(minutes % 60)m"
                return minutes == 0 ? "Just started" : "\(long) so far"
            }
            return run.took.map(Core.ran) ?? ""
        }

        /// Whether an option of the run's menu belongs in this row's: a
        /// check's leaves out the logs and the pages of the others.
        public func has(_ offer: Core.Offer) -> Bool {
            guard let check else { return true }
            func given(_ need: String) -> String? { offer.choices[need]?.first?.value }
            switch offer.action {
            case "read-log": return given("job") == check.job
            case "open-link":
                let link = given("link")
                return link == check.url || !run.failed.contains { $0.url == link }
            default: return true
            }
        }
    }

    /// Between a run's item and the check in the id of a check's row.
    static let checkMark = "\n"

    /// The runs by repository, those whose items come first, the failing, at
    /// the top.
    func ciSections() -> [Section] {
        let items = (parts.views[Self.ci]?.groups ?? []).flatMap(\.items)
        var repositories: [String] = []
        var rows: [String: [Row]] = [:]
        for item in items {
            guard let run = item.run else { continue }
            if rows[run.repository] == nil { repositories.append(run.repository) }
            rows[run.repository, default: []] += ciRows(of: item, run)
        }
        let short = { (repository: String) in String(repository.split(separator: "/").last ?? "") }
        return repositories.map { repository in
            let isAlone = repositories.filter { short($0) == short(repository) }.count == 1
            return Section(
                title: isAlone ? short(repository) : repository, state: .idle, rows: rows[repository] ?? [])
        }
    }

    private func ciRows(of item: Core.Item, _ run: Core.CiRun) -> [Row] {
        let words = ([item.title, item.detail, item.searchText, run.branch] + run.failed.map(\.name))
            .joined(separator: " ").lowercased()
        let goes = item.offers.first { $0.action == "go-to-tab" }?.choices["tab"]?.first
        let tab = goes.flatMap { Int($0.value) }.flatMap { parts.tabs[$0] }
        let key = tab.map { $0.number < 10 ? "M-\($0.number)" : "Tab \($0.number)" }
        let place = key ?? (run.landing == nil ? "" : "Merge queue")
        let target = Core.Target.item(view: Self.ci, item: item.id)
        func row(_ check: Core.FailedCheck?) -> Row {
            let ci = CiRow(item: item.id, run: run, check: check, place: place)
            let counted = run.checks.map { counts in
                let total = counts.passed + counts.failed + counts.running
                return counts.failed > 0
                    ? "\(counts.failed) of \(total) checks failed" : "\(counts.passed) of \(total) checks"
            }
            // A train's own words say that it is landing.
            let under = [ci.prs, counted ?? item.detail, counted == nil ? "" : run.landing ?? ""]
            let read = check ?? run.failed.first
            var row = Row(
                id: check.map { item.id + Self.checkMark + $0.id } ?? item.id,
                title: check?.name ?? (run.branch.isEmpty ? item.title : run.branch),
                under: check == nil ? [under.filter { !$0.isEmpty }.joined(separator: " · ")] : [],
                right: ci.ran(), rightState: nil, state: check == nil ? item.state : .failed, number: nil,
                target: target, whole: read.map { .checkLog(item: item.id, check: $0.id) }, words: words)
            row.ci = ci
            return row
        }
        return [row(nil)] + run.failed.map(row)
    }

    /// How many lines of a log stay over the one that says why.
    static let aboveWhy = 6
}

extension Core.CheckLog {
    /// The lines that say why: the one found, and those under it set further
    /// in, which go on with it.
    public var why: Range<Int> {
        guard let whyAt, lines.indices.contains(whyAt) else { return 0..<0 }
        func indent(_ line: String) -> Int { line.prefix { $0 == " " || $0 == "\t" }.count }
        let rest = lines[(whyAt + 1)...].prefix { line in
            !line.allSatisfy(\.isWhitespace) && indent(line) > indent(lines[whyAt])
        }
        return whyAt..<rest.endIndex
    }
}

extension Core {
    /// How long something ran ("45s", "4m 12s", "1h 03m").
    static func ran(_ seconds: Int) -> String {
        let two = { (n: Int) in n < 10 ? "0\(n)" : "\(n)" }
        if seconds < 60 { return "\(max(0, seconds))s" }
        if seconds < 3600 { return "\(seconds / 60)m \(two(seconds % 60))s" }
        return "\(seconds / 3600)h \(two(seconds % 3600 / 60))m"
    }
}
