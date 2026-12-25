import Foundation

/// The Landing view (board 259): each repository's trains, with how far their
/// CI is, and the PRs on each, from what the protocol's view holds.
extension MissionControl {
    public struct LandingRepository: Equatable {
        public let name: String
        public let way: String
        public let note: String?
        public let trains: [LandingTrain]
    }

    public struct LandingTrain: Equatable {
        public let name: String
        public let state: Core.ItemState
        /// How far its CI is and since when, or when it merged.
        public let words: String
        /// The part of its checks that have ended, none where nothing is said
        /// of them.
        public let progress: Double?
        public let hasFailed: Bool
        public let prs: [LandingPr]
    }

    public struct LandingPr: Equatable, Identifiable {
        public let row: Row
        public let title: String
        public let place: Int?
        /// `PR 2040 · tab 5`.
        public let about: String
        /// The same with its repository, where it is read.
        public let facts: String
        public let waitsOn: String
        /// Where it stands in a word or two, then its place in line.
        public let chips: [String]
        public let says: String
        public let steps: [LandingStep]
        public var id: String { row.id }
    }

    public struct LandingStep: Equatable {
        public let name: String
        public let state: Core.StepState
        public let line: String
    }

    /// The trains of the rows listed, in their order: a filter leaves out
    /// what it doesn't find. None for a view that holds none.
    public func landing(of listing: Listing, in view: Core.ViewId, now: Date = .now) -> [LandingRepository]? {
        guard case .landing(let repositories) = parts.views[view]?.holds else { return nil }
        let rows = Dictionary(listing.sections.flatMap(\.rows).map { ($0.id, $0) }) { first, _ in first }
        let isFiltered = view == front && filter?.text.isEmpty == false
        return repositories.compactMap { one in
            let trains = one.trains.compactMap { train(of: $0, rows: rows, now: now) }
            if trains.isEmpty, isFiltered || one.note == nil { return nil }
            // Without its owner, as the app names one everywhere.
            let name = one.name.split(separator: "/").last.map(String.init) ?? one.name
            return LandingRepository(name: name, way: one.way, note: one.note, trains: trains)
        }
    }

    /// The PR read beside the Landing view's list.
    public func landingPr(chosenIn listing: Listing, now: Date = .now) -> LandingPr? {
        guard let chosen = listing.chosen else { return nil }
        let trains = landing(of: listing, in: front, now: now)?.flatMap(\.trains)
        return trains?.flatMap(\.prs).first { $0.id == chosen.id }
    }

    private func train(of train: Core.Train, rows: [String: Row], now: Date) -> LandingTrain? {
        let prs = train.items.compactMap { item in rows[item.item].map { pr(of: item, row: $0, now: now) } }
        if prs.isEmpty { return nil }
        let isMerged = train.state == .passed
        var words: [String] = []
        if isMerged {
            words = train.since.map { [Core.ago($0, now: now)] } ?? []
        } else {
            if train.since != nil { words.append("CI") }
            if let checks = train.checks, checks.total > 0 {
                words.append("\(checks.ended) of \(checks.total) checks")
                if checks.failed > 0 { words.append("\(checks.failed) failed") }
            }
            if let since = train.since { words.append(Core.took(Core.millis(now) - since, isRough: true)) }
        }
        let on = train.on.map { ", on top of \($0)" } ?? ""
        let counted = train.checks.flatMap { $0.total > 0 ? Double($0.ended) / Double($0.total) : nil }
        return LandingTrain(
            name: train.name, state: train.state, words: words.joined(separator: " · ") + on,
            progress: isMerged ? nil : counted ?? (train.since == nil ? nil : 0),
            hasFailed: (train.checks?.failed ?? 0) > 0, prs: prs)
    }

    private func pr(of item: Core.LandingItem, row: Row, now: Date) -> LandingPr {
        let tab = item.tab.flatMap { parts.tabs[$0] }.map { "tab \($0.number)" }
        // A PR of no tab's is someone's, or yours left with none.
        let whose = tab ?? item.author ?? "no tab"
        var facts = item.number.map { ["PR \($0)"] } ?? []
        if case .whole(.pr(let pr)) = row.beside { facts.append(pr.repository) }
        return LandingPr(
            row: row, title: item.title, place: item.place,
            about: item.number.map { "PR \($0) · \(whose)" } ?? row.under.joined(separator: " · "),
            facts: (facts + [whose]).joined(separator: " · "), waitsOn: item.waitsOn,
            chips: [item.stands] + (item.place.map { ["\(Core.ordinal($0)) in line"] } ?? []),
            says: item.says,
            steps: item.steps.map { step in
                let at = step.at.map { Core.ago($0, now: now) }
                return LandingStep(name: step.name, state: step.state, line: at ?? step.line)
            })
    }
}

extension Core.CheckCounts {
    var ended: Int { passed + failed }
    var total: Int { ended + running }

    /// `4 passed, 1 failed`, of those there are.
    public var words: String {
        let counted = [(failed, "failed"), (running, "running"), (passed, "passed")]
        return counted.filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: ", ")
    }
}

extension Core {
    static func millis(_ date: Date) -> Millis { Millis(date.timeIntervalSince1970 * 1000) }

    /// `when`, said of something past: "12 minutes ago", "Mon".
    static func ago(_ at: Millis, now: Date = .now, in calendar: Calendar = .current) -> String {
        let said = when(at, now: now, in: calendar)
        let isCounted = ["minute", "minutes", "hour", "hours"].contains { said.hasSuffix(" \($0)") }
        return isCounted ? "\(said) ago" : said == "now" ? "just now" : said
    }

    /// How long something took: `22s`, `3m 10s`, `1h 5m`; to the minute when
    /// it is still going.
    public static func took(_ time: Millis, isRough: Bool = false) -> String {
        let seconds = max(0, Int(time / 1000))
        let minutes = seconds / 60
        if minutes >= 60 { return "\(minutes / 60)h \(minutes % 60)m" }
        if isRough { return minutes < 1 ? "<1m" : "\(minutes)m" }
        return minutes < 1 ? "\(seconds)s" : "\(minutes)m \(seconds % 60)s"
    }

    static func ordinal(_ n: Int) -> String {
        let isTeen = (11...13).contains(n % 100)
        let ends = [1: "st", 2: "nd", 3: "rd"]
        return "\(n)\(isTeen ? "th" : ends[n % 10] ?? "th")"
    }
}
