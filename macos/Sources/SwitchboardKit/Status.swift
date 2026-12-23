import Foundation

/// What the window says while it shows no workspace, and what its button
/// does about it.
public struct Status: Equatable {
    public enum Remedy: String {
        case tryAgain = "Try Again"
        case open = "Open the Workspace"
        /// `Server.upgrade`.
        case upgrade = "Upgrade the Server"
        /// `Server.updateApp`.
        case updateApp = "Update the App"
    }

    public let title: String
    public let detail: String
    public let remedy: Remedy?

    public init(title: String, detail: String, remedy: Remedy? = nil) {
        (self.title, self.detail, self.remedy) = (title, detail, remedy)
    }

    public static let looking = Status(title: "Looking for the server…", detail: "")
    public static let upgrading = Status(
        title: "Upgrading the server…",
        detail: """
            Every tab and what runs in it is kept. It can take minutes when switchboard is \
            downloaded or built first.
            """)
    public static let updatingApp = Status(
        title: "Updating the app…",
        detail: "It opens again once the server's build of it is installed.")

    /// Finds the binary and starts its server when none runs. It waits on
    /// your shell and on the server, so it runs off the main thread.
    public static func findServer(
        home: URL, own: [String: String]
    ) -> Result<Server, StatusError> {
        guard let binary = Binary.find(home: home) else {
            return .failure(
                "Switchboard isn't installed",
                "The app needs the switchboard program, which install.sh installs.")
        }
        let running = Server(binary: binary, environment: own, home: home)
        if running.isRunning { return .success(running) }
        let version = output(
            of: binary, ["--version"], environment: own, seconds: 10
        ).map { String(decoding: $0, as: UTF8.self) }?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let path = binary.path(percentEncoded: false)
        let program = [version, path].compactMap { $0 }.joined(separator: "\n")
        guard let environment = ShellEnvironment.read(from: own) else {
            return .failure(
                "The server isn't running",
                """
                Your shell didn't give its environment, which the server needs to find your \
                programs. Run switchboard in a terminal to start it.

                \(program)
                """)
        }
        let server = Server(binary: binary, environment: environment, home: home)
        do {
            try server.ensureRunning()
            return .success(server)
        } catch Server.Failure.notListening(let log) {
            return .failure("The server didn't start", "Its log is \(log).\n\n\(program)")
        } catch Server.Failure.cannotStart(let why) {
            return .failure("The server couldn't be started", "\(why)\n\n\(program)")
        } catch {
            return .failure(
                "The server couldn't be started", "\(error.localizedDescription)\n\n\(program)")
        }
    }

    /// Why the workspace isn't shown any more. A server still too old once
    /// it was upgraded runs a binary that is itself older than the app, and an
    /// app still open once it was updated isn't the installed one.
    public static func after(
        _ end: Connection.End, wasUpgraded: Bool, wasAppUpdated: Bool, isRelease: Bool
    ) -> Status {
        switch end {
        case .otherVersion(let version, let speaks) where version > speaks:
            if wasAppUpdated {
                return Status(
                    title: "The app is still too old for the server",
                    detail: """
                        The one in ~/Applications is of the installed switchboard's build. If \
                        this is another copy, quit it and open that one. A server started from another \
                        copy of switchboard may be newer: update the installed one first.
                        """,
                    remedy: .tryAgain)
            }
            return Status(
                title: "The app is too old for the server",
                detail: """
                    Updating installs the app of the server's build and opens it again. Every tab \
                    and what runs in it is kept.
                    """,
                remedy: .updateApp)
        case .serverTooOld, .otherVersion:
            if wasUpgraded {
                return Status(
                    title: "The switchboard program is too old for the app",
                    detail: isRelease
                        ? """
                        The server was restarted and still can't draw for the app. Upgrading again \
                        installs the app's own release over the switchboard installed, unless that \
                        is newer. A server started from another copy of switchboard restarts on \
                        that copy: update that one first.
                        """
                        : """
                        The server was restarted on the latest main and still can't draw for the \
                        app, which was built from a commit main lacks. Build and install \
                        switchboard from that commit, then upgrade again.
                        """,
                    remedy: .upgrade)
            }
            return Status(
                title: "The server is too old for the app",
                detail: """
                    Upgrading brings switchboard up to date with the app, when the one installed \
                    is older, and restarts the server on it, keeping every tab and what runs in it.
                    """,
                remedy: .upgrade)
        case .ended(let message):
            return Status(
                title: "The workspace is closed", detail: message ?? "", remedy: .open)
        case .gone:
            return Status(
                title: "The server went away",
                detail: "Its connection ended without a word. Its log is server.log, in its state folder.",
                remedy: .open)
        }
    }

    /// Trying again attaches, since the server may be gone, or restarted with
    /// something lost, as well as still too old.
    public static func notUpgraded(_ why: String) -> Status {
        Status(
            title: "The upgrade didn't go through whole",
            detail: why.trimmingCharacters(in: .whitespacesAndNewlines), remedy: .tryAgain)
    }

    public static func appNotUpdated(_ why: String) -> Status {
        Status(
            title: "The app wasn't updated",
            detail: why.trimmingCharacters(in: .whitespacesAndNewlines), remedy: .tryAgain)
    }
}

/// Why there is no server to attach to.
public struct StatusError: Error, Equatable {
    public let status: Status
}

extension Result where Failure == StatusError {
    fileprivate static func failure(_ title: String, _ detail: String) -> Self {
        .failure(StatusError(status: Status(title: title, detail: detail, remedy: .tryAgain)))
    }
}
