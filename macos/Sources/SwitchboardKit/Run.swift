import Foundation

/// What `program` prints, or `nil` when it can't start, fails or takes
/// longer than `seconds`, when it is ended. Its output goes through a file
/// rather than a pipe, which something it left running could hold open.
func output(
    of program: URL, _ arguments: [String], environment: [String: String], seconds: Double
) -> Data? {
    let file = FileManager.default.temporaryDirectory.appending(path: "switchboard-\(UUID())")
    let path = file.path(percentEncoded: false)
    guard FileManager.default.createFile(
        atPath: path, contents: nil, attributes: [.posixPermissions: 0o600]),
        let out = try? FileHandle(forWritingTo: file)
    else { return nil }
    defer { try? FileManager.default.removeItem(at: file) }

    let process = Process()
    process.executableURL = program
    process.arguments = arguments
    process.environment = environment
    process.standardInput = FileHandle.nullDevice
    process.standardOutput = out
    process.standardError = FileHandle.nullDevice
    let ended = DispatchSemaphore(value: 0)
    process.terminationHandler = { _ in ended.signal() }
    guard (try? process.run()) != nil else { return nil }
    guard ended.wait(timeout: .now() + seconds) == .success else {
        // An interactive shell ignores SIGTERM.
        kill(process.processIdentifier, SIGKILL)
        return nil
    }
    guard process.terminationStatus == 0 else { return nil }
    return try? Data(contentsOf: file)
}
