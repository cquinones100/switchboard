import Foundation

/// What the window says: the server's state, and the binary it runs.
public struct Status: Equatable {
    public let title: String
    public let detail: String

    /// Finds the binary and starts its server when none runs. It waits on
    /// your shell and on the server, so it runs off the main thread.
    public static func check(home: URL, own: [String: String]) -> Status {
        guard let binary = Binary.find(home: home) else {
            return Status(
                title: "Switchboard isn't installed",
                detail: "The app needs the switchboard program, which install.sh installs.")
        }
        let version = output(
            of: binary, ["--version"], environment: own, seconds: 10
        ).map { String(decoding: $0, as: UTF8.self) }?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let path = binary.path(percentEncoded: false)
        let program = [version, path].compactMap { $0 }.joined(separator: "\n")
        let running = Status(
            title: "The server is running",
            detail: "Run switchboard in a terminal to open the workspace.\n\n\(program)")
        if Server(binary: binary, environment: own, home: home).isRunning { return running }
        guard let environment = ShellEnvironment.read(from: own) else {
            return Status(
                title: "The server isn't running",
                detail: """
                    Your shell didn't give its environment, which the server needs to find your \
                    programs. Run switchboard in a terminal to start it.

                    \(program)
                    """)
        }
        do {
            try Server(binary: binary, environment: environment, home: home).ensureRunning()
            return running
        } catch Server.Failure.notListening(let log) {
            return Status(
                title: "The server didn't start",
                detail: "Its log is \(log).\n\n\(program)")
        } catch Server.Failure.cannotStart(let why) {
            return Status(title: "The server couldn't be started", detail: "\(why)\n\n\(program)")
        } catch {
            return Status(
                title: "The server couldn't be started",
                detail: "\(error.localizedDescription)\n\n\(program)")
        }
    }
}
