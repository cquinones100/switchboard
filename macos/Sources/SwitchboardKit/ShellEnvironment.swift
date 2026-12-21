import Foundation

/// The environment a terminal would give the server. An app opened from
/// Finder has launchd's, whose PATH lacks what your shell's startup files
/// add (Homebrew, `~/.local/bin`), and every pane, and the server's own `git`
/// and `claude`, take theirs from the server: so your login shell is asked
/// for its environment. The server keeps what it starts with for its life, so
/// one is never started on less: with no answer there is no environment.
public enum ShellEnvironment {
    /// How long the shell's startup files may take.
    static let patience = 10.0

    /// What the shell sets for itself, and what would name another server or
    /// pane when the app is started from inside one.
    static let leftOut: Set = [
        "_", "SHLVL", "PWD", "OLDPWD", "SWITCHBOARD", "SWITCHBOARD_PANE",
    ]

    public static func read(from own: [String: String]) -> [String: String]? {
        let shell = own["SHELL"].flatMap { $0.isEmpty ? nil : $0 } ?? "/bin/zsh"
        // What the startup files print comes before the mark.
        let mark = "switchboard-\(UUID())"
        let printed = output(
            of: URL(filePath: shell),
            ["-l", "-i", "-c", "printf %s \(mark); /usr/bin/env -0"],
            environment: own, seconds: patience)
        guard var environment = printed.flatMap({ parse($0, after: mark) }) else { return nil }
        environment = environment.filter { !leftOut.contains($0.key) }
        // A terminal sets the locale, not the shell; without one, programs
        // (pbcopy among them) don't read text as UTF-8.
        let isLocaleSet = ["LC_ALL", "LC_CTYPE", "LANG"].contains {
            environment[$0]?.isEmpty == false
        }
        if !isLocaleSet { environment["LANG"] = utf8Locale(Locale.current) }
        return environment
    }

    /// Your locale as LANG names it, else American English where the system
    /// has none for its language and region together.
    static func utf8Locale(_ locale: Locale) -> String {
        let language = locale.language.languageCode?.identifier ?? "en"
        let name = "\(language)_\(locale.region?.identifier ?? "US").UTF-8"
        guard let known = newlocale(LC_CTYPE_MASK, name, nil) else { return "en_US.UTF-8" }
        freelocale(known)
        return name
    }

    /// The variables of `env -0`'s output after `mark`; `nil` when there are
    /// none.
    static func parse(_ printed: Data, after mark: String) -> [String: String]? {
        guard let marked = printed.range(of: Data(mark.utf8)) else { return nil }
        var environment: [String: String] = [:]
        for entry in printed[marked.upperBound...].split(separator: 0) {
            let text = String(decoding: entry, as: UTF8.self)
            guard let equals = text.firstIndex(of: "=") else { continue }
            environment[String(text[..<equals])] = String(text[text.index(after: equals)...])
        }
        return environment.isEmpty ? nil : environment
    }
}
