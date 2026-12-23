import Foundation

/// Which build of Switchboard something is: the version and commit
/// `switchboard --version` prints (`switchboard 0.2.0 (1a2b3c4d5e6f)`), which
/// build.sh writes in the app's Info.plist too.
public struct Build: Equatable {
    public let version: String
    /// `nil` when it isn't known.
    public let commit: String?

    public init(version: String, commit: String?) {
        (self.version, self.commit) = (version, commit)
    }

    init?(said: String) {
        let words = said.split(whereSeparator: \.isWhitespace)
        guard words.count >= 2, words[0] == "switchboard" else { return nil }
        let commit = words.count > 2 ? words[2].trimmingCharacters(in: ["(", ")"]) : "unknown"
        self.init(version: String(words[1]), commit: commit == "unknown" ? nil : commit)
    }

    func isOlder(than other: Build) -> Bool {
        version.compare(other.version, options: .numeric) == .orderedAscending
    }
}

/// The app's own build, and whether it is a release's rather than one built
/// from a clone, which says where the switchboard to match it comes from.
public struct AppBuild: Equatable {
    public let build: Build
    public let isRelease: Bool

    public init(_ build: Build, isRelease: Bool) {
        (self.build, self.isRelease) = (build, isRelease)
    }

    /// What an app's Info.plist says; `nil` for a program run outside its
    /// bundle.
    public init?(info: [String: Any]) {
        guard let version = info["CFBundleShortVersionString"] as? String else { return nil }
        let commit = info["SwitchboardCommit"] as? String
        self.init(
            Build(version: version, commit: commit == "unknown" ? nil : commit),
            isRelease: info["SwitchboardRelease"] as? String == "yes")
    }
}
