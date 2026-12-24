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
        if let screen = native.Frame { return .screen(screen) }
        if let history = native.History { return .history(history) }
        if let page = native.Page { return .page(tab: page.tab, page.shown) }
        if let shape = native.Pointer { return .pointer(shape) }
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
        if let view = native.View { return .view(tab: view.tab, view.shown) }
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
            struct Shown: Decodable {
                let tab: Int
                let shown: SwitchboardKit.Page?
            }
            struct View: Decodable {
                let tab: Int
                let shown: Viewed?
            }
            struct ViewRun: Decodable {
                let tab: Int
                let offer: String
            }
            let Hello: Hello?
            let View: View?
            struct ViewPicture: Decodable {
                let tab: Int
                let of: String
                let key: UInt64?
            }
            let ViewRun: ViewRun?
            let ViewPicture: ViewPicture?
            let Frame: Screen?
            let History: SwitchboardKit.History?
            let Page: Shown?
            let Pointer: String?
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
