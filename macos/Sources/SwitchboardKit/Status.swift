import Foundation

/// What the window says while it shows no workspace, and what its button
/// does about it.
public struct Status: Equatable {
    public enum Remedy: String {
        case tryAgain = "Try Again"
        case open = "Open the Workspace"
        /// `switchboard upgrade`.
        case upgrade = "Upgrade the Server"
    }

    public let title: String
    public let detail: String
    public let remedy: Remedy?

    public init(title: String, detail: String, remedy: Remedy? = nil) {
        (self.title, self.detail, self.remedy) = (title, detail, remedy)
    }

    public static let looking = Status(title: "Looking for the server…", detail: "")
    public static let upgrading = Status(
        title: "Upgrading the server…", detail: "Every tab and what runs in it is kept.")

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
    /// it was upgraded runs a binary that is itself older than the app.
    public static func after(_ end: Connection.End, wasUpgraded: Bool) -> Status {
        switch end {
        case .otherVersion(let version) where version > Wire.version:
            return Status(
                title: "The app is too old for the server",
                detail: """
                    Run switchboard update in a terminal, which updates the app too, then open it \
                    again.
                    """)
        case .serverTooOld, .otherVersion:
            if wasUpgraded {
                return Status(
                    title: "The switchboard program is too old for the app",
                    detail: """
                        The server was restarted on it and still can't draw for the app. Run \
                        switchboard update in a terminal, then upgrade the server.
                        """,
                    remedy: .upgrade)
            }
            return Status(
                title: "The server is too old for the app",
                detail: """
                    It was started from an earlier switchboard. Upgrading (switchboard upgrade) \
                    restarts it on the one installed now, keeping every tab and what runs in it.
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
