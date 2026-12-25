import Foundation

/// Switchboard's restart as the sidebar's row and its steps say it.
extension Core.Restart {
    /// Clears how one failed from every sidebar (crates/protocol,
    /// `names::CLEAR_FAILED_RESTART`).
    public static let clearFailed = "clear-failed-restart"

    public var isGoing: Bool { if case .going = state { true } else { false } }
    public var hasFailed: Bool { if case .failed = state { true } else { false } }

    public var words: String {
        switch state {
        case .going(.update, _): "Updating"
        case .going(.build, _): "Building"
        case .going(.install, _): "Installing"
        case .going(.restart, _): "Restarting"
        case .done(let commit): "Restarted on \(commit)"
        case .failed(let cargo, _, _): cargo ? "Build failed" : "Not restarted"
        }
    }

    public var note: String? {
        switch state {
        case .going(.restart, _): "every pane kept"
        case .failed: "click for why"
        case .going, .done: nil
        }
    }

    /// How much of the build is done, by the last one's count.
    public var portion: Double? {
        guard case .going(_, let built?) = state, built.of > 0 else { return nil }
        return min(1, Double(built.done) / Double(built.of))
    }

    /// How long it has taken, until the restart itself.
    public func taken(by now: Date) -> String? {
        switch state {
        case .going(.restart, _), .done, .failed: nil
        case .going: Self.taken(since: started, by: now)
        }
    }

    /// Cargo's lines on what failed, else why nothing was built.
    public var failure: String? {
        guard case .failed(_, let why, let lines) = state else { return nil }
        return lines.isEmpty ? why : lines.joined(separator: "\n")
    }

    /// "41s", "2m 05s".
    static func taken(since: Core.Millis, by now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince1970 - Double(since) / 1000))
        return seconds < 60 ? "\(seconds)s" : String(format: "%dm %02ds", seconds / 60, seconds % 60)
    }
}

extension Core.Restart.Step {
    public var words: String {
        switch stage {
        case .update: state == .done ? "Fetched" : "Fetching"
        case .build: state == .done ? "Built" : "Building"
        case .install: "Install"
        case .restart: "Restart"
        }
    }

    public func note(by now: Date) -> String {
        let going = since.map { Core.Restart.taken(since: $0, by: now) }
        return [detail.isEmpty ? nil : detail, going].compactMap { $0 }.joined(separator: ", ")
    }
}
