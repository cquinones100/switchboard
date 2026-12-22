import AppKit

/// The keyboard as the server's input names keys, what a terminal would send
/// it with Option as Alt.
public enum KeyMap {
    /// The keys that type nothing, by their key code.
    private static let named: [UInt16: Key.Code] = [
        36: .named("Enter"), 76: .named("Enter"), 48: .named("Tab"), 51: .named("Backspace"),
        53: .named("Esc"), 123: .named("Left"), 124: .named("Right"), 125: .named("Down"),
        126: .named("Up"), 115: .named("Home"), 119: .named("End"), 116: .named("PageUp"),
        121: .named("PageDown"), 114: .named("Insert"), 117: .named("Delete"),
        122: .function(1), 120: .function(2), 99: .function(3), 118: .function(4),
        96: .function(5), 97: .function(6), 98: .function(7), 100: .function(8),
        101: .function(9), 109: .function(10), 103: .function(11), 111: .function(12),
        105: .function(13), 107: .function(14), 113: .function(15), 106: .function(16),
        64: .function(17), 79: .function(18), 80: .function(19), 90: .function(20),
    ]

    /// Notes' easy mode's Cmd keys, sent as the Ctrl-Alt-Shift ones Ghostty
    /// sends for them (src/mux/passthrough.rs).
    private static let easyMode: [String: Unicode.Scalar] = ["s": "s", "z": "z", "Z": "y", "x": "x"]

    /// The keys an event is: one but where a key types several characters,
    /// none for a Cmd key the server has no use for.
    public static func keys(for event: NSEvent) -> [Key] {
        let mods = mods(of: event.modifierFlags)
        if event.modifierFlags.contains(.command) {
            let isCommandAlone = !mods.alt && !mods.ctrl
            let typed = event.characters(byApplyingModifiers: mods.shift ? .shift : []) ?? ""
            guard isCommandAlone, let key = easyMode[typed] else { return [] }
            return [Key(.char(key), Mods(shift: true, alt: true, ctrl: true))]
        }
        if let code = named[event.keyCode] { return [Key(code, mods)] }
        return characters(of: event, mods).unicodeScalars.compactMap { key($0, mods) }
    }

    private static func characters(of event: NSEvent, _ mods: Mods) -> String {
        if !mods.alt && !mods.ctrl { return event.characters ?? "" }
        // What the key types without them, or, on a layout with no Latin
        // letters, what it is in a shortcut.
        let shift: NSEvent.ModifierFlags = mods.shift ? .shift : []
        let typed = event.characters(byApplyingModifiers: shift) ?? ""
        if typed.unicodeScalars.allSatisfy(\.isASCII) { return typed }
        let latin = event.characters(byApplyingModifiers: shift.union(.command)) ?? ""
        return !latin.isEmpty && latin.unicodeScalars.allSatisfy(\.isASCII) ? latin : typed
    }

    /// Shift is in the character itself, but for a letter, which Ctrl makes
    /// the same one with and without it.
    static func key(_ scalar: Unicode.Scalar, _ mods: Mods) -> Key? {
        let isMacsOwn = (0xF700...0xF8FF).contains(scalar.value)
        if isMacsOwn { return nil }
        var mods = mods
        mods.shift = mods.shift && scalar.properties.isCased
        return Key(.char(scalar), mods)
    }

    public static func mods(of flags: NSEvent.ModifierFlags) -> Mods {
        Mods(
            shift: flags.contains(.shift), alt: flags.contains(.option),
            ctrl: flags.contains(.control))
    }
}
