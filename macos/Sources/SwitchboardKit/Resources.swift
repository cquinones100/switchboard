import Foundation

/// What a row of the Resources view is (board 266).
enum ResourceRow: Equatable {
    /// `rest` are the processes of an open one that have no row.
    case tab(Core.TabResources, isOpen: Bool, rest: [Core.Process])
    case process(Core.Process, tab: Core.TabId, item: Core.ItemId)
    case slot(Core.SlotUse, kind: String)

    var item: Core.ItemId? { if case .process(_, _, let item) = self { item } else { nil } }
}

/// What the table is sorted by.
public struct ResourceSort: Equatable {
    public enum Column: CaseIterable {
        case name, cpu, memory, pid, tab

        /// The figures start from the largest.
        var isLargestFirst: Bool { self == .cpu || self == .memory }

        public var title: String {
            switch self {
            case .name: "Process Name"
            case .cpu: "% CPU"
            case .memory: "Memory"
            case .pid: "PID"
            case .tab: "Tab"
            }
        }

        fileprivate var words: String {
            switch self {
            case .name: "Sort by process name"
            case .cpu: "Sort by CPU"
            case .memory: "Sort by memory"
            case .pid: "Sort by PID"
            case .tab: "Sort by tab"
            }
        }
    }

    public private(set) var column: Column
    public private(set) var isReversed: Bool

    public init(_ column: Column = .cpu, isReversed: Bool = false) {
        (self.column, self.isReversed) = (column, isReversed)
    }

    /// Whether the largest is at the top, as the heading's arrow says.
    public var isDescending: Bool { column.isLargestFirst != isReversed }

    /// A click on a column's name: sorts by it, or the other way round.
    public mutating func press(_ pressed: Column) {
        self = ResourceSort(pressed, isReversed: pressed == column && !isReversed)
    }

    /// What the view's menu has of it, a terminal's own first.
    public var options: [OptionsMenu.Option] {
        let first: Column = column == .cpu ? .memory : .cpu
        let others = Column.allCases.filter { $0 != first && $0 != column }
        let sorts = ([first] + others).map { OptionsMenu.Option($0.words, .sort(ResourceSort($0))) }
        let turned = ResourceSort(column, isReversed: !isReversed)
        return sorts + [OptionsMenu.Option("Reverse the order", .sort(turned))]
    }

    /// Those of equal value stay as they came.
    private func sorted<T, V: Comparable>(_ things: [T], by value: (T) -> V) -> [T] {
        let valued = things.enumerated().map { (at: $0.offset, value: value($0.element), thing: $0.element) }
        return valued.sorted { a, b in
            if a.value == b.value { return a.at < b.at }
            return isDescending ? a.value > b.value : a.value < b.value
        }.map(\.thing)
    }

    fileprivate func tabs(_ tabs: [ResourceTab]) -> [ResourceTab] {
        switch column {
        case .name: sorted(tabs) { $0.name.lowercased() }
        case .cpu: sorted(tabs) { $0.uses.cpu }
        case .memory: sorted(tabs) { $0.uses.memory }
        case .pid: sorted(tabs) { $0.uses.processes.count }
        case .tab: sorted(tabs) { $0.number }
        }
    }

    fileprivate func processes(_ processes: [Core.Process]) -> [Core.Process] {
        switch column {
        case .name: sorted(processes) { $0.command.lowercased() }
        case .cpu: sorted(processes) { $0.cpu }
        case .memory: sorted(processes) { $0.memory }
        case .pid: sorted(processes) { $0.pid }
        // They are all of one tab.
        case .tab: processes
        }
    }
}

private struct ResourceTab {
    let item: Core.Item
    let uses: Core.TabResources
    let name: String
    let number: Int
}

extension MissionControl {
    public static let resources: Core.ViewId = "resources"
    /// Between a tab's item and one of its processes, in the row's id.
    static let processMark = "/"
    /// The processes an open tab shows, the heaviest, as in a terminal.
    private static let processesShown = 4

    /// The tabs, each with its processes under it while it is open, then the
    /// commands at the slots for heavy work. The chosen process (`kept`) keeps
    /// its row however light it gets, and a filter goes through all of them.
    func resourceSections(keeping kept: String?) -> [Section] {
        let groups = parts.views[Self.resources]?.groups ?? []
        let isFiltered = front == Self.resources && filter?.text.isEmpty == false
        let tabs = groups.flatMap(\.items).compactMap { item -> ResourceTab? in
            guard let uses = item.resources else { return nil }
            let tab = parts.tabs[uses.tab]
            return ResourceTab(item: item, uses: uses, name: tab?.name ?? item.title, number: tab?.number ?? .max)
        }
        let rows = sort.tabs(tabs).flatMap { tab in
            let isOpen = isFiltered || folds[tab.item.id] == true
            return self.rows(of: tab, isOpen: isOpen, isFiltered: isFiltered, keeping: kept)
        }
        let slots = groups.flatMap { group in
            group.items.compactMap { item in item.slot.map { row(of: $0, item, in: group.title) } }
        }
        let sections = [("Tabs", rows), ("Slots", slots)]
        return sections.filter { !$0.1.isEmpty }.map { Section(title: $0.0, state: .idle, rows: $0.1) }
    }

    private func rows(of tab: ResourceTab, isOpen: Bool, isFiltered: Bool, keeping kept: String?) -> [Row] {
        let target = Core.Target.item(view: Self.resources, item: tab.item.id)
        let all = tab.uses.processes
        let id = { (process: Core.Process) in "\(tab.item.id)\(Self.processMark)\(process.pid)" }
        let isShown = { (at: Int, process: Core.Process) in
            isFiltered || at < Self.processesShown || id(process) == kept
        }
        let shown = all.enumerated().filter { isShown($0.offset, $0.element) }.map(\.element)
        let rest = all.enumerated().filter { !isShown($0.offset, $0.element) }.map(\.element)
        let figures = { (cpu: Double, memory: Int) in "\(Core.percent(cpu)) · \(Core.bytes(memory))" }
        let commands = all.map { "\($0.name) \($0.command) \($0.pid)" }.joined(separator: " ")
        let row = Row(
            id: tab.item.id, title: tab.name, under: [tab.item.detail].filter { !$0.isEmpty }, right: figures(tab.uses.cpu, tab.uses.memory),
            rightState: tab.uses.cpuHeavy || tab.uses.memoryHeavy ? .failed : nil, state: tab.item.state,
            number: parts.tabs[tab.uses.tab]?.number, target: target, beside: .whole(.offers(on: target)),
            words: "\(tab.item.title) \(tab.name) \(commands)".lowercased(),
            resource: .tab(tab.uses, isOpen: isOpen, rest: isOpen ? rest : []))
        if !isOpen { return [row] }
        return [row] + sort.processes(shown).map { process in
            // Its menu is its tab's, as in a terminal.
            Row(
                id: id(process), title: process.command, under: [], right: figures(process.cpu, process.memory),
                rightState: nil, state: .idle, number: nil, target: target, beside: .whole(.process(process.pid)),
                words: "\(process.name) \(process.command) \(process.pid)".lowercased(),
                resource: .process(process, tab: tab.uses.tab, item: tab.item.id))
        }
    }

    private func row(of use: Core.SlotUse, _ item: Core.Item, in kind: String) -> Row {
        let target = Core.Target.item(view: Self.resources, item: item.id)
        return Row(
            id: item.id, title: use.command,
            under: [kind, parts.tabs[use.tab]?.name].compactMap { $0 },
            right: use.place.map { "\(Core.ordinal($0)) in line" } ?? "holds a slot", rightState: nil,
            state: item.state, number: parts.tabs[use.tab]?.number, target: target, beside: .whole(.offers(on: target)),
            words: "\(item.title) \(use.command) \(kind)".lowercased(), resource: .slot(use, kind: kind))
    }

    // MARK: Opening a tab to its processes

    private var heavyTabs: [Core.ItemId] {
        let items = parts.views[Self.resources]?.groups.flatMap(\.items) ?? []
        return items.filter { $0.resources.map { $0.cpuHeavy || $0.memoryHeavy } == true }.map(\.id)
    }

    /// One that needs you opens by itself, unless you closed it while it did:
    /// one going over the line and back would open again at every reading.
    mutating func openHeavyTabs() {
        for tab in heavyTabs { folds[tab] = folds[tab] ?? true }
    }

    /// A filter shows every tab open, so there is nothing to change while one
    /// is on.
    public var canFold: Bool { front != Self.resources || filter?.text.isEmpty != false }

    /// Opens a tab to its processes, or closes it.
    public mutating func fold(_ tab: Core.ItemId) {
        guard canFold else { return }
        let isOpen = folds[tab] == true
        let hasChosen = chosen(in: Self.resources)?.item == tab
        // Closed while it is calm, it still opens once it needs you.
        folds[tab] = !isOpen ? true : heavyTabs.contains(tab) ? false : nil
        // A process that goes leaves its tab chosen.
        if isOpen, hasChosen { choose(tab, in: Self.resources) }
    }

    /// `l` opens the chosen tab; `h` closes it, from a process going to its
    /// tab first.
    mutating func openChosenTab(_ isOpening: Bool) {
        guard let row = chosen(in: Self.resources), let resource = row.resource else { return }
        switch resource {
        case .process(_, _, let item): if !isOpening { choose(item, in: Self.resources) }
        case .tab: if (folds[row.id] == true) != isOpening { fold(row.id) }
        case .slot: break
        }
    }

    /// What a row's menu offers by this name, of this process.
    fileprivate func offer(_ action: String, of pid: String, in item: Core.ItemId) -> Core.Offer? {
        let items = parts.views[Self.resources]?.groups.flatMap(\.items) ?? []
        return items.first { $0.id == item }?.offers.first {
            $0.allowed && $0.action == action && $0.choices["process"]?.first?.value == pid
        }
    }
}

extension Core {
    /// `38%`, `0.4%` under one.
    static func percent(_ cpu: Double) -> String {
        String(format: cpu > 0 && cpu < 1 ? "%.1f%%" : "%.0f%%", cpu)
    }

    /// `2.0 GB` or `202 MB`, as the server says them.
    static func bytes(_ count: Int) -> String {
        let (megabyte, gigabyte) = (1_048_576.0, 1_073_741_824.0)
        let count = Double(count)
        return count >= gigabyte
            ? String(format: "%.1f GB", count / gigabyte) : "\(Int((count / megabyte).rounded())) MB"
    }
}

/// The table as the app draws it: a line a tab, those of its processes under
/// it, then the computer and the slots.
public struct ResourcesTable: Equatable {
    public struct Line: Equatable, Identifiable {
        public enum Kind: Equatable { case tab(isOpen: Bool), process, rest }

        public let id: String
        public let kind: Kind
        public let name: String
        public let cpu: String
        public let memory: String
        /// A tab's how many it has.
        public let pid: String
        /// Its key, and what the tab is doing on a tab's own line.
        public let tab: String
        public let isCpuHeavy: Bool
        public let isMemoryHeavy: Bool
    }

    public struct Chart: Equatable {
        /// Each reading's part of the most the chart shows, the oldest first.
        public let points: [Double]
    }

    public struct Total: Equatable {
        public let title: String
        public let words: String
        public let chart: Chart
    }

    public struct Slots: Equatable {
        public struct Use: Equatable, Identifiable {
            public let id: String
            public let words: String
        }

        public let name: String
        /// `1 of 2`.
        public let held: String
        public let uses: [Use]
    }

    public let lines: [Line]
    public let totals: [Total]
    public let slots: [Slots]
    /// Switchboard's own, none until it has been read.
    public let own: String?

    public init(_ listing: MissionControl.Listing, in parts: Core.Parts) {
        let rows = listing.sections.flatMap(\.rows)
        var lines: [Line] = []
        // What comes after the processes of the tab being listed.
        var rest: Line?
        for row in rows {
            switch row.resource {
            case .tab(let uses, let isOpen, let others):
                rest.map { lines.append($0) }
                let tab = parts.tabs[uses.tab]
                let group = parts.groups.first { $0.key == tab?.group }?.name
                let key = tab.map { Self.key(of: $0) } ?? ""
                lines.append(
                    Line(
                        id: row.id, kind: .tab(isOpen: isOpen), name: row.title, cpu: Self.tenth(uses.cpu),
                        memory: Core.bytes(uses.memory), pid: Self.counted(uses.processes.count),
                        tab: [key, group ?? ""].filter { !$0.isEmpty }.joined(separator: " "),
                        isCpuHeavy: uses.cpuHeavy, isMemoryHeavy: uses.memoryHeavy))
                rest = others.isEmpty ? nil : Self.rest(others, of: row.id, key: key)
            case .process(let process, let tab, _):
                lines.append(
                    Line(
                        id: row.id, kind: .process, name: process.command, cpu: Self.tenth(process.cpu),
                        memory: Core.bytes(process.memory), pid: "\(process.pid)",
                        tab: parts.tabs[tab].map { Self.key(of: $0) } ?? "", isCpuHeavy: false,
                        isMemoryHeavy: false))
            case .slot, nil: break
            }
        }
        rest.map { lines.append($0) }
        self.lines = lines

        guard case .resources(let computer, let kinds) = parts.views[MissionControl.resources]?.holds else {
            (totals, slots, own) = ([], [], nil)
            return
        }
        totals = computer.map { computer in
            [
                Total(
                    title: "CPU",
                    words: "\(computer.cpu.map { Core.percent($0) } ?? "–") of \(computer.cores) cores",
                    chart: Chart(computer.history.cpu, most: 100)),
                Total(
                    title: "Memory",
                    words: Self.used(computer.memoryUsed, of: computer.memoryTotal),
                    chart: Chart(computer.history.memory.map(Double.init), most: Double(computer.memoryTotal))),
            ]
        } ?? []
        own = computer.map { "\(Core.percent($0.ownCpu)) · \(Core.bytes($0.ownMemory))" }
        slots = kinds.map { kind in
            Slots(
                name: kind.name, held: "\(kind.held) of \(kind.cap)",
                uses: rows.compactMap { row in
                    guard case .slot(let use, kind.name) = row.resource else { return nil }
                    let key = parts.tabs[use.tab].map { Self.key(of: $0) }
                    let waits = use.place.map { "waits, \(Core.ordinal($0))" }
                    // The program and what it does, as the server names it.
                    let command = use.command.split(separator: " ").prefix(2).joined(separator: " ")
                    return Slots.Use(
                        id: row.id, words: [key, command, waits].compactMap { $0 }.joined(separator: " "))
                })
        }
    }

    /// `21.4 of 32 GB`.
    private static func used(_ used: Int, of total: Int) -> String {
        let gigabytes = { (count: Int) in String(format: "%.1f", Double(count) / 1_073_741_824) }
        let whole = gigabytes(total)
        return "\(gigabytes(used)) of \(whole.hasSuffix(".0") ? String(whole.dropLast(2)) : whole) GB"
    }

    private static func key(of tab: Core.Tab) -> String { tab.number < 10 ? "M-\(tab.number)" : "\(tab.number)" }
    private static func tenth(_ cpu: Double) -> String { String(format: "%.1f", cpu) }
    static func counted(_ processes: Int) -> String { processes == 1 ? "1 proc" : "\(processes) procs" }

    private static func rest(_ others: [Core.Process], of tab: String, key: String) -> Line {
        var names: [String] = []
        for name in others.map(\.name) where !names.contains(name) { names.append(name) }
        let more = names.count > 2 ? "…" : ""
        return Line(
            id: "\(tab) rest", kind: .rest,
            name: "\(others.count) more: \(names.prefix(2).joined(separator: ", "))\(more)",
            cpu: tenth(others.reduce(0) { $0 + $1.cpu }), memory: Core.bytes(others.reduce(0) { $0 + $1.memory }),
            pid: "", tab: key, isCpuHeavy: false, isMemoryHeavy: false)
    }
}

extension ResourcesTable.Chart {
    /// The most is raised to what was reached.
    init(_ readings: [Double], most: Double) {
        let top = max(most, readings.max() ?? 0)
        points = readings.suffix(Core.UsageHistory.most).map { top > 0 ? $0 / top : 0 }
    }
}

/// The chosen row, beside the table.
public struct ResourceDetail: Equatable {
    public struct Graph: Equatable {
        public let title: String
        public let words: String
        public let chart: ResourcesTable.Chart
    }

    public struct Fact: Equatable {
        public let name: String
        public let words: String
    }

    /// What its red button does: ends the process, or stops the command.
    public struct Ending: Equatable {
        public let words: String
        public let offer: Core.Offer
        public let target: Core.Target
    }

    public let title: String
    public let about: String
    /// Why it needs you.
    public let warnings: [String]
    public let graphs: [Graph]
    public let facts: [Fact]
    /// Its tab, and that tab's number.
    public let tab: Core.TabId
    public let number: Int?
    /// None for what its menu can't end.
    public let ending: Ending?

    public init?(_ row: MissionControl.Row, _ reply: Core.Reply?, in control: MissionControl, now: Date = .now) {
        guard let resource = row.resource else { return nil }
        let name = { (tab: Core.TabId) in
            control.parts.tabs[tab].map { "In \($0.name), tab \($0.number)" } ?? "In a closed tab"
        }
        let fact = { (name: String, words: String?) in words.map { Fact(name: name, words: $0) } }
        switch resource {
        case .tab(let uses, _, _):
            (tab, title, ending) = (uses.tab, row.title, nil)
            let processes = uses.processes.count
            let counted = processes == 1 ? "1 process" : "\(processes) processes"
            about = [control.parts.tabs[uses.tab].map { "Tab \($0.number)" }, counted].compactMap { $0 }
                .joined(separator: " · ")
            warnings = Self.warnings(uses.cpuHeavy, uses.memoryHeavy)
            graphs = Self.graphs(uses.cpu, uses.memory, uses.history)
            facts = []
        case .process(let process, let tab, let item):
            self.tab = tab
            (title, about) = (process.command, name(tab))
            warnings = Self.warnings(process.cpuHeavy, process.memoryHeavy)
            var detail: Core.ProcessDetail?
            if case .process(let told) = reply, told.pid == process.pid { detail = told }
            graphs = Self.graphs(process.cpu, process.memory, detail?.history)
            facts = [
                fact("PID", "\(process.pid)"),
                fact("Parent", detail?.parent.map { "\($0.name), \($0.pid)" }),
                fact("Running", detail?.started.map { Core.took(Core.millis(now) - $0) }),
                fact("Directory", detail?.directory),
            ].compactMap { $0 }
            ending = control.offer("end-process", of: "\(process.pid)", in: item).map {
                Ending(words: "End…", offer: $0, target: row.target)
            }
        case .slot(let use, let kind):
            (tab, title, about) = (use.tab, use.command, name(use.tab))
            (warnings, graphs) = ([], [])
            facts = [
                Fact(name: "Slot", words: kind),
                use.place.map { Fact(name: "Waiting", words: "\(Core.ordinal($0)) in line") },
                Fact(name: "For", words: Core.took(Core.millis(now) - use.since)),
            ].compactMap { $0 }
            let pid = row.id.split(separator: ":").last.map(String.init) ?? ""
            ending = control.offer("stop-command", of: pid, in: row.id).map {
                Ending(words: "Stop…", offer: $0, target: row.target)
            }
        }
        number = control.parts.tabs[tab]?.number
    }

    private static func warnings(_ isCpuHeavy: Bool, _ isMemoryHeavy: Bool) -> [String] {
        (isCpuHeavy ? ["A core pegged"] : []) + (isMemoryHeavy ? ["Over 4 GB"] : [])
    }

    private static func graphs(_ cpu: Double, _ memory: Int, _ history: Core.UsageHistory?) -> [Graph] {
        let used = history?.memory.map(Double.init) ?? []
        return [
            Graph(
                title: "CPU, Last 2 Minutes", words: Core.percent(cpu),
                chart: ResourcesTable.Chart(history?.cpu ?? [], most: 100)),
            // Twice what it uses, so that a rise shows.
            Graph(
                title: "Memory", words: Core.bytes(memory),
                chart: ResourcesTable.Chart(used, most: Double(memory) * 2)),
        ]
    }
}
