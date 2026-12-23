import AppKit

/// The keyboard as the server's input names keys. Its Alt (`M-`) is the key
/// the server's table says (src/mux/native/mac_keys.rs): Option, every Cmd key
/// then macOS's, or Cmd, but for the keys macOS keeps, which the table says
/// along with where the bindings on them moved, Option then typing letters.
public enum KeyMap {
    /// What becomes of a key pressed.
    public enum Press: Equatable {
        /// Whether it is an `M-` key for the server.
        public var isMeta: Bool { if case .key(let key) = self { key.mods.alt } else { false } }


        /// To the server, which does what it is bound to or passes it on.
        case key(Key)
        /// To the pane's program, past the bindings.
        case program(Key)
        /// What the text input makes of it.
        case text
        /// macOS's, or a menu's.
        case mac
    }

    /// The Cmd keys the app's own menus take while nothing is bound to them:
    /// the text's size.
    static let menus: Set<Unicode.Scalar> = ["+", "-", "0"]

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
    private static let easyMode: [Unicode.Scalar: Unicode.Scalar] = [
        "s": "s", "z": "z", "Z": "y", "x": "x",
    ]

    /// What a key pressed is. `keys` is the server's table, with none yet
    /// every Cmd key macOS's; `isEasy` whether the pane takes easy mode's
    /// keys.
    public static func press(for event: NSEvent, keys: KeyTable?, isEasy: Bool) -> Press {
        let mods = mods(of: event.modifierFlags)
        if event.modifierFlags.contains(.command) {
            return command(event, mods, keys, isEasy)
        }
        // Option while it isn't the server's Alt.
        let isMacsOption = mods.alt && keys?.meta != .option
        if let code = named[event.keyCode] {
            return isMacsOption ? .program(withOption(code, mods)) : .key(Key(code, mods))
        }
        let isShortcut = mods.ctrl || (mods.alt && !isMacsOption)
        guard isShortcut, let key = character(of: event, mods) else { return .text }
        return isMacsOption ? .program(key) : .key(key)
    }

    private static func command(
        _ event: NSEvent, _ mods: Mods, _ keys: KeyTable?, _ isEasy: Bool
    ) -> Press {
        // With Option too, it is macOS's or no key.
        guard let keys, !mods.alt else { return .mac }
        let held = Mods(shift: mods.shift, alt: true, ctrl: mods.ctrl)
        let pressed = named[event.keyCode].map { Key($0, held) } ?? character(of: event, held)
        guard let pressed = pressed?.normalized else { return .mac }
        if isEasy, !mods.ctrl, case .char(let typed) = pressed.code, let key = easyMode[typed] {
            return .key(Key(.char(key), Mods(shift: true, alt: true, ctrl: true)))
        }
        if keys.meta == .option { return .mac }
        if let bound = keys.bound[pressed] { return .key(bound) }
        if keys.kept.contains(pressed) { return .mac }
        if case .char(let scalar) = pressed.code, menus.contains(scalar), !mods.ctrl { return .mac }
        return .key(pressed)
    }

    /// Option with a key that types nothing, as a Mac's terminals send it:
    /// by a word to the left and right, else as Alt.
    private static func withOption(_ code: Key.Code, _ mods: Mods) -> Key {
        if mods == Mods(alt: true) {
            if code == .named("Left") { return Key(.char("b"), mods) }
            if code == .named("Right") { return Key(.char("f"), mods) }
        }
        return Key(code, mods)
    }

    /// Text typed, dictated or composed, as the keys that type it.
    public static func keys(typing text: String) -> [Key] {
        text.unicodeScalars.compactMap { key($0, Mods()) }
    }

    /// The key of what an event types without its modifiers but Shift, or,
    /// on a layout with no Latin letters, what it is in a shortcut.
    private static func character(of event: NSEvent, _ mods: Mods) -> Key? {
        let shift: NSEvent.ModifierFlags = mods.shift ? .shift : []
        let typed = shortcut(
            event.characters(byApplyingModifiers: shift) ?? "",
            withCommand: event.characters(byApplyingModifiers: shift.union(.command)) ?? "")
        return typed.unicodeScalars.first.flatMap { key($0, mods) }
    }

    static func shortcut(_ typed: String, withCommand latin: String) -> String {
        let isLatin = { (text: String) in text.unicodeScalars.allSatisfy(\.isASCII) }
        return isLatin(typed) || latin.isEmpty || !isLatin(latin) ? typed : latin
    }

    /// Shift is in the character itself, but for a letter, which Ctrl makes
    /// the same one with and without it, and Space.
    static func key(_ scalar: Unicode.Scalar, _ mods: Mods) -> Key? {
        let isMacsOwn = (0xF700...0xF8FF).contains(scalar.value)
        if isMacsOwn { return nil }
        var mods = mods
        mods.shift = mods.shift && (scalar.properties.isCased || scalar == " ")
        return Key(.char(scalar), mods)
    }

    public static func mods(of flags: NSEvent.ModifierFlags) -> Mods {
        Mods(
            shift: flags.contains(.shift), alt: flags.contains(.option),
            ctrl: flags.contains(.control))
    }
}

extension Key {
    /// The form the server's tables are in (`Key::normalized`): a letter
    /// with Shift is its capital, but with Ctrl it is lowercase with Shift
    /// beside it, and Shift-Tab is a key of its own.
    var normalized: Key {
        switch code {
        case .char(let scalar) where scalar.properties.isCased:
            let text = String(Character(scalar))
            let isCapital = scalar.properties.isUppercase
            if mods.ctrl {
                let lower = text.lowercased().unicodeScalars
                return Key(lower.count == 1 ? .char(lower.first!) : code, mods)
            }
            guard mods.shift || isCapital else { return self }
            let upper = text.uppercased().unicodeScalars
            guard upper.count == 1 else { return self }
            return Key(.char(upper.first!), Mods(alt: mods.alt))
        case .named("Tab") where mods.shift:
            return Key(.named("BackTab"), Mods(alt: mods.alt, ctrl: mods.ctrl))
        default:
            return self
        }
    }

    /// The key as a menu item's equivalent, `alt` being `meta`.
    public func equivalent(
        _ meta: KeyTable.Meta
    ) -> (key: String, modifiers: NSEvent.ModifierFlags)? {
        let names: [String: Int] = [
            "Enter": NSCarriageReturnCharacter, "Tab": NSTabCharacter, "BackTab": NSBackTabCharacter,
            "Backspace": NSBackspaceCharacter, "Esc": 0x1B, "Left": NSLeftArrowFunctionKey,
            "Right": NSRightArrowFunctionKey, "Up": NSUpArrowFunctionKey,
            "Down": NSDownArrowFunctionKey, "Home": NSHomeFunctionKey, "End": NSEndFunctionKey,
            "PageUp": NSPageUpFunctionKey, "PageDown": NSPageDownFunctionKey,
            "Insert": NSInsertFunctionKey, "Delete": NSDeleteFunctionKey,
        ]
        let key = normalized
        var modifiers: NSEvent.ModifierFlags = []
        if key.mods.alt { modifiers.insert(meta.flag) }
        if key.mods.ctrl { modifiers.insert(.control) }
        if key.mods.shift { modifiers.insert(.shift) }
        let text: String
        switch key.code {
        case .char(let scalar):
            if scalar.properties.isUppercase { modifiers.insert(.shift) }
            text = String(Character(scalar)).lowercased()
        case .function(let number):
            guard let scalar = Unicode.Scalar(NSF1FunctionKey + number - 1) else { return nil }
            text = String(Character(scalar))
        case .named(let name):
            guard let scalar = names[name].flatMap(Unicode.Scalar.init) else { return nil }
            if name == "BackTab" { modifiers.insert(.shift) }
            text = String(Character(scalar))
        }
        return (text, modifiers)
    }
}
