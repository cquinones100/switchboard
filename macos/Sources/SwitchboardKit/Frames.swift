import Foundation

/// The protocol's frames (src/mux/proto.rs): a tag byte, a big-endian length
/// and the payload, JSON but for bytes meant for a terminal and a picture's
/// or a file's.
public enum Frames {
    private static let raw: UInt8 = 1
    private static let json: UInt8 = 2
    private static let data: UInt8 = 3
    private static let tags = [raw, json, data, Core.tag]
    static let header = 5
    static let longest = 64 * 1024 * 1024

    public enum Broken: Error, Equatable {
        case unknownTag(UInt8)
        case tooLong(Int)
        case cutShort
    }

    public static func encode(_ message: ToServer) throws -> Data {
        try framed(json, JSONEncoder().encode(message))
    }

    static func framed(_ tag: UInt8, _ payload: Data) throws -> Data {
        guard payload.count <= longest else { throw Broken.tooLong(payload.count) }
        return Data([tag]) + length(payload.count) + payload
    }

    private static func length(_ count: Int) -> Data {
        withUnsafeBytes(of: UInt32(count).bigEndian) { Data($0) }
    }

    /// The tag and the payload's length of a header.
    static func parse(header: Data) throws -> (tag: UInt8, length: Int) {
        let tag = header[header.startIndex]
        guard tags.contains(tag) else { throw Broken.unknownTag(tag) }
        let length = number(header.dropFirst())
        guard length <= longest else { throw Broken.tooLong(length) }
        return (tag, length)
    }

    private static func number(_ bytes: Data) -> Int {
        bytes.prefix(4).reduce(0) { $0 << 8 | Int($1) }
    }

    static func decode(tag: UInt8, payload: Data) throws -> FromServer {
        switch tag {
        case raw:
            return .output
        case data:
            guard payload.count >= 4 else { throw Broken.cutShort }
            let length = number(payload)
            let rest = payload.dropFirst(4)
            guard rest.count >= length else { throw Broken.cutShort }
            let what = try JSONDecoder().decode(What.self, from: rest.prefix(length))
            let bytes = Data(rest.dropFirst(length))
            if let picture = what.Picture {
                return .picture(
                    key: picture.key, width: picture.width, height: picture.height, pixels: bytes)
            }
            return what.Pdf.map { .pdf(key: $0.key, bytes) } ?? .other
        default:
            return try message(payload)
        }
    }

    /// Mission control closing, whose null reads as no message at all.
    private static let closed = Data(#"{"Native":{"Mission":null}}"#.utf8)

    private static func message(_ payload: Data) throws -> FromServer {
        // A message with nothing in it is a string alone; the app has no use
        // for any.
        guard payload.first == UInt8(ascii: "{") else { return .other }
        if payload == closed { return .mission(nil) }
        let message = try JSONDecoder().decode(Message.self, from: payload)
        if let exit = message.Exit { return .exit(message: exit.message) }
        if message.Output != nil { return .output }
        guard let native = message.Native else { return .other }
        if let hello = native.Hello { return .hello(version: hello.version) }
        if let went = native.Go { return .go(tab: went.tab, pane: went.pane) }
        if let opened = native.Show {
            return .show(tab: opened.tab, pane: opened.pane, opened.place)
        }
        if let name = native.Do { return .perform(name) }
        if let look = native.Look { return .look(isLight: look.light, easy: look.easy, stopped: look.stopped) }
        if let pane = native.Load { return .load(pane: pane) }
        if let its = native.Find { return .find(pane: its.pane, words: its.words) }
        if let text = native.Clipboard { return .clipboard(text) }
        if let keys = native.Forget { return .forget(keys) }
        if let keys = native.Keys { return .keys(keys) }
        if let commands = native.Commands { return .commands(commands) }
        if native.Palette != nil { return .palette }
        if let notice = native.Notice { return .notice(notice) }
        if let waiting = native.Waiting { return .waiting(waiting) }
        if let preview = native.Preview { return .preview(files: preview.files) }
        if let spotlight = native.Spotlight { return .spotlight(on: spotlight.on) }
        if native.TabsChanged != nil { return .tabsChanged }
        if let viewing = native.OpenView { return .openView(viewing) }
        if native.CloseViews != nil { return .closeViews }
        if let view = native.View { return .view(tab: view.tab, view.view) }
        if let left = native.ViewLeft { return .viewLeft(tab: left.tab) }
        if let run = native.ViewRun { return .viewRun(tab: run.tab, offer: run.offer) }
        if let of = native.ViewPicture { return .viewPicture(tab: of.tab, of: of.of, key: of.key) }
        if let boxes = native.Boxes { return .boxes(boxes) }
        if let mission = native.Mission { return .mission(mission) }
        return .other
    }

    // The messages as JSON has them: one key, the message's name.
    private struct Message: Decodable {
        struct Exit: Decodable { let message: String? }
        struct Native: Decodable {
            struct Hello: Decodable { let version: Int }
            struct Preview: Decodable { let files: [String] }
            struct Spotlight: Decodable { let on: Bool }
            struct Empty: Decodable {}
            struct Opened: Decodable {
                let tab: Int
                let pane: Int
                let place: Arrangement.Place
            }
            struct Found: Decodable {
                let pane: Int
                let words: String
            }
            struct Look: Decodable {
                let light: Bool
                let easy: [Int]
                let stopped: [String]
            }
            struct View: Decodable {
                let tab: Int
                let view: AppView?
            }
            struct ViewRun: Decodable {
                let tab: Int
                let offer: String
            }
            let Hello: Hello?
            struct ViewPicture: Decodable {
                let tab: Int
                let of: String
                let key: UInt64?
            }
            struct Left: Decodable { let tab: Int }
            let View: View?
            let ViewLeft: Left?
            let ViewRun: ViewRun?
            let ViewPicture: ViewPicture?
            let Go: On?
            let Show: Opened?
            let Do: String?
            let Look: Look?
            let Load: Int?
            let Find: Found?
            let Clipboard: String?
            let Forget: [UInt64]?
            let Keys: KeyTable?
            let Commands: [Command]?
            let Palette: Empty?
            let Notice: SwitchboardKit.Notice?
            let Waiting: SwitchboardKit.Waiting?
            let Preview: Preview?
            let Spotlight: Spotlight?
            let TabsChanged: Empty?
            let OpenView: Viewing?
            let CloseViews: Empty?
            let Boxes: SwitchboardKit.Boxes?
            let Mission: SwitchboardKit.Mission?
        }
        let Exit: Exit?
        let Output: [UInt8]?
        let Native: Native?
    }

    private struct What: Decodable {
        struct Picture: Decodable {
            let key: UInt64
            let width: Int
            let height: Int
        }
        struct Pdf: Decodable { let key: UInt64 }
        let Picture: Picture?
        let Pdf: Pdf?
    }
}
