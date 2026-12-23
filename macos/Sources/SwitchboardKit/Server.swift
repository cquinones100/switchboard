import AppKit
import Darwin

/// The workspace's server: whether one listens, and starting the installed
/// binary's when none does, as the terminal client does
/// (src/mux/socket.rs): `switchboard server` in a session of its own, so it
/// outlives the app, its output appended to `server.log`. The server's own
/// lock keeps two started at once to one.
public struct Server {
    public enum Failure: Error, Equatable {
        case cannotStart(String)
        case notListening(log: String)
    }

    let binary: URL
    let environment: [String: String]
    let directory: URL

    /// How long a release may take to download, and a build to be made.
    private static let patience = 1800.0

    /// Brings the server to the app's build, keeping every pane; gives why it
    /// didn't. The installed binary is first replaced by the app's release
    /// when it is older, or when a restart on it was tried and wasn't enough
    /// (`isStillTooOld`). No release has the commit of an app built from a
    /// clone: unless the binary is of it, the clone's latest main is built and
    /// restarted on (`switchboard upgrade --latest`), after a restart on the
    /// binary, since only a server itself built from a clone can.
    public func upgrade(to app: AppBuild?, isStillTooOld: Bool) -> String? {
        guard let app else { return said(by: ["upgrade"], seconds: 60) }
        // git, and what the setup looks for, are on your shell's PATH.
        let environment = ShellEnvironment.read(from: environment) ?? environment
        let installed = installedBuild
        guard app.isRelease else {
            let failure = said(by: ["upgrade"], seconds: 60)
            let isTheApps = app.build.commit != nil && installed?.commit == app.build.commit
            return isTheApps || failure != nil
                ? failure
                : said(by: ["upgrade", "--latest"], in: environment, seconds: Self.patience)
        }
        if isStillTooOld || installed?.isOlder(than: app.build) != false {
            let failure = said(
                by: ["update", "--tag", "v\(app.build.version)", "--force"], in: environment,
                seconds: Self.patience)
            // The setup it ends with may fail with the binary in place.
            let now = installedBuild
            let isInstalled = failure == nil || now != installed || now == app.build
            guard isInstalled, now?.version == app.build.version else {
                return failure ?? "switchboard \(app.build.version) wasn't installed."
            }
        }
        return said(by: ["upgrade"], seconds: 60)
    }

    /// Brings the installed app to the binary's build, which ends this one and
    /// opens it again (src/update/app.rs); gives why it didn't.
    public func updateApp() -> String? {
        let environment = ShellEnvironment.read(from: environment) ?? environment
        return said(by: ["update", "--app"], in: environment, seconds: Self.patience)
    }

    private var installedBuild: Build? {
        output(of: binary, ["--version"], environment: environment, seconds: 10)
            .flatMap { Build(said: String(decoding: $0, as: UTF8.self)) }
    }

    /// Why `switchboard` with these arguments failed; `nil` when it didn't.
    private func said(
        by arguments: [String], in environment: [String: String]? = nil, seconds: Double
    ) -> String? {
        let ran = run(
            binary, arguments, environment: environment ?? self.environment, seconds: seconds)
        guard let ran else {
            return "switchboard \(arguments.joined(separator: " ")) didn't finish."
        }
        return ran.status == 0 ? nil : String(decoding: ran.errors, as: UTF8.self)
    }

    /// Opens a link as every link Switchboard opens is (src/links.rs), in the
    /// browser profile its site has, the workspace saying where it goes, as
    /// for one opened by the program in `pane`; one it can't, and a mail's, as
    /// macOS does.
    public func open(_ url: URL, from pane: Int?) {
        let isWebPage = ["http", "https"].contains(url.scheme?.lowercased())
        guard isWebPage else {
            NSWorkspace.shared.open(url)
            return
        }
        var environment = environment
        if let pane {
            environment["SWITCHBOARD"] = socket
            environment["SWITCHBOARD_PANE"] = "%\(pane)"
        }
        DispatchQueue.global(qos: .userInitiated).async { [environment] in
            let ran = run(
                binary, ["open-url", url.absoluteString], environment: environment, seconds: 30)
            if ran?.status != 0 { NSWorkspace.shared.open(url) }
        }
    }

    /// The binary's server under `environment`, whose
    /// `SWITCHBOARD_STATE_DIR` moves its state as it does for the binary.
    public init(binary: URL, environment: [String: String], home: URL) {
        self.binary = binary
        self.environment = environment
        let moved = environment["SWITCHBOARD_STATE_DIR"].flatMap { $0.isEmpty ? nil : $0 }
        directory =
            moved.map { URL(filePath: $0) } ?? home.appending(path: ".local/state/switchboard")
    }

    private var socket: String { directory.appending(path: "sock").path(percentEncoded: false) }
    private var log: String { directory.appending(path: "server.log").path(percentEncoded: false) }

    /// Whether a server answers on the socket.
    public var isRunning: Bool {
        guard let descriptor = connection() else { return false }
        close(descriptor)
        return true
    }

    /// A connection to the socket, the caller's to close; `nil` when no
    /// server answers.
    func connection() -> Int32? {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let path = Array(socket.utf8)
        let room = MemoryLayout.size(ofValue: address.sun_path)
        guard path.count < room else { return nil }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path) }
        let descriptor = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard descriptor >= 0 else { return nil }
        let isConnected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) == 0
            }
        }
        if isConnected { return descriptor }
        close(descriptor)
        return nil
    }

    /// Starts a server when none answers, and waits up to `seconds` for it to
    /// listen.
    public func ensureRunning(seconds: Double = 10) throws {
        if isRunning { return }
        do {
            try FileManager.default.createDirectory(
                at: directory, withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700])
        } catch {
            throw Failure.cannotStart(error.localizedDescription)
        }
        let child = try start()
        let deadline = Date.now.addingTimeInterval(seconds)
        while Date.now < deadline {
            if isRunning { return }
            Thread.sleep(forTimeInterval: 0.05)
            // Reaped should it exit; one that lost the lock to a server
            // started elsewhere does while that one comes up.
            var status: Int32 = 0
            waitpid(child, &status, WNOHANG)
        }
        throw Failure.notListening(log: log)
    }

    /// Spawned with posix_spawn, since Foundation's Process can't give it a
    /// session of its own.
    private func start() throws -> pid_t {
        var files: posix_spawn_file_actions_t?
        posix_spawn_file_actions_init(&files)
        defer { posix_spawn_file_actions_destroy(&files) }
        posix_spawn_file_actions_addopen(&files, STDIN_FILENO, "/dev/null", O_RDONLY, 0)
        posix_spawn_file_actions_addopen(
            &files, STDOUT_FILENO, log, O_WRONLY | O_CREAT | O_APPEND, 0o600)
        posix_spawn_file_actions_adddup2(&files, STDOUT_FILENO, STDERR_FILENO)

        var attributes: posix_spawnattr_t?
        posix_spawnattr_init(&attributes)
        defer { posix_spawnattr_destroy(&attributes) }
        // The thread this runs on, one of Dispatch's, has nearly every signal
        // blocked, which the server would keep: it couldn't be ended or told
        // of its own programs' ends.
        var none = sigset_t()
        sigemptyset(&none)
        posix_spawnattr_setsigmask(&attributes, &none)
        var every = sigset_t()
        sigfillset(&every)
        posix_spawnattr_setsigdefault(&attributes, &every)
        posix_spawnattr_setflags(
            &attributes,
            Int16(
                POSIX_SPAWN_SETSID | POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGMASK
                    | POSIX_SPAWN_SETSIGDEF))

        let program = binary.path(percentEncoded: false)
        var arguments = cStrings([program, "server"])
        var variables = cStrings(environment.map { "\($0.key)=\($0.value)" })
        defer { (arguments + variables).forEach { free($0) } }
        var child: pid_t = 0
        let failed = posix_spawn(&child, program, &files, &attributes, &arguments, &variables)
        guard failed == 0 else {
            throw Failure.cannotStart(String(cString: strerror(failed)))
        }
        return child
    }
}

/// The strings as C takes a list of them, ended by a null; each is the
/// caller's to free.
private func cStrings(_ strings: [String]) -> [UnsafeMutablePointer<CChar>?] {
    strings.map { strdup($0) } + [nil]
}
