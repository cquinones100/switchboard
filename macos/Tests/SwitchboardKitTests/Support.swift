import Foundation

/// A home for one test, under /tmp since a socket's path can't be over 104
/// bytes.
func temporaryHome() throws -> URL {
    let home = URL(filePath: "/tmp/sbapp-\(UUID().uuidString.prefix(8))")
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    return home
}

/// A script standing in for a program.
func program(_ script: String, at file: URL) throws -> URL {
    try FileManager.default.createDirectory(
        at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try "#!/bin/sh\n\(script)\n".write(to: file, atomically: true, encoding: .utf8)
    try FileManager.default.setAttributes(
        [.posixPermissions: 0o755], ofItemAtPath: file.path(percentEncoded: false))
    return file
}
