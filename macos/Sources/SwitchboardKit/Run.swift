import Foundation

struct Ran {
    let status: Int32
    let output: Data
    let errors: Data
}

/// Runs `program` to its end, or `nil` when it can't start or takes longer
/// than `seconds`, when it is ended. What it prints goes through files
/// rather than pipes, which something it left running could hold open.
func run(
    _ program: URL, _ arguments: [String], environment: [String: String], seconds: Double
) -> Ran? {
    guard let out = Capture(), let errors = Capture() else { return nil }
    let process = Process()
    process.executableURL = program
    process.arguments = arguments
    process.environment = environment
    process.standardInput = FileHandle.nullDevice
    process.standardOutput = out.handle
    process.standardError = errors.handle
    let ended = DispatchSemaphore(value: 0)
    process.terminationHandler = { _ in ended.signal() }
    guard (try? process.run()) != nil else { return nil }
    guard ended.wait(timeout: .now() + seconds) == .success else {
        // An interactive shell ignores SIGTERM.
        kill(process.processIdentifier, SIGKILL)
        return nil
    }
    return Ran(status: process.terminationStatus, output: out.read(), errors: errors.read())
}

/// What `program` prints, or `nil` when it doesn't run to its end or fails.
func output(
    of program: URL, _ arguments: [String], environment: [String: String], seconds: Double
) -> Data? {
    let ran = run(program, arguments, environment: environment, seconds: seconds)
    return ran.flatMap { $0.status == 0 ? $0.output : nil }
}

/// A file only you can read, which a program prints into, gone with it.
private final class Capture {
    let handle: FileHandle
    private let file: URL

    init?() {
        file = FileManager.default.temporaryDirectory.appending(path: "switchboard-\(UUID())")
        let isMade = FileManager.default.createFile(
            atPath: file.path(percentEncoded: false), contents: nil,
            attributes: [.posixPermissions: 0o600])
        guard isMade, let handle = try? FileHandle(forWritingTo: file) else { return nil }
        self.handle = handle
    }

    func read() -> Data { (try? Data(contentsOf: file)) ?? Data() }

    deinit { try? FileManager.default.removeItem(at: file) }
}
