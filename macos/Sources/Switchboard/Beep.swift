import AppKit

/// The sound for what can't be done. A test hears none, and takes `play` to
/// check there would be one.
enum Beep {
    static var play: () -> Void = NSClassFromString("XCTestCase") == nil ? { NSSound.beep() } : {}
}
