import Foundation

/// The installed `switchboard`, which the app has none of its own of: found
/// from the file install.sh writes, since an app opened from Finder never
/// sees `SWITCHBOARD_BIN_DIR` or your shell's PATH. Being the installed one,
/// it is the binary `switchboard update` and a restart from the palette
/// replace, so the app follows them as a terminal does.
public enum Binary {
    /// The file install.sh writes the binary's path to, on a line of its own.
    public static func pathFile(home: URL) -> URL {
        home.appending(path: ".local/share/switchboard/binary-path")
    }

    /// The binary the file names, else the one where install.sh puts it by
    /// default (a build put there by hand writes no file); `nil` with neither
    /// there to run.
    public static func find(home: URL) -> URL? {
        let named = (try? String(contentsOf: pathFile(home: home), encoding: .utf8))?
            .trimmingCharacters(in: .newlines)
        let usual = home.appending(path: ".local/bin/switchboard")
        return [named.map { URL(filePath: $0) }, usual]
            .compactMap { $0 }
            .first { isProgram($0) }
    }

    private static func isProgram(_ file: URL) -> Bool {
        var isDirectory: ObjCBool = false
        let path = file.path(percentEncoded: false)
        return FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory)
            && !isDirectory.boolValue
            && FileManager.default.isExecutableFile(atPath: path)
    }
}
