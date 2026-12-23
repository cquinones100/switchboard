import Darwin
import Foundation

/// The app attached to the server: its messages read on a thread of their
/// own and given in order on the main queue, what the app sends written on a
/// queue, so nothing drawn waits on the socket.
public final class Connection {
    public enum End: Equatable {
        /// The server is from before the native protocol: it drew for a
        /// terminal, or never answered.
        case serverTooOld
        /// The server speaks this version of the protocol, not the app's.
        case otherVersion(Int)
        /// The server ended it, saying why (you detached, it was stopped).
        case ended(String?)
        /// The server went away without a word.
        case gone

        public var isServerTooOld: Bool {
            switch self {
            case .serverTooOld: true
            case .otherVersion(let version): version <= Wire.version
            case .ended, .gone: false
            }
        }
    }

    /// How long the server has to answer an attach.
    public static let patience = 5.0

    private let descriptor: Int32
    private let writing = DispatchQueue(label: "switchboard.writing")
    private let patience: Double
    private let receive: (FromServer) -> Void
    private let end: (End) -> Void
    // Both the main queue's.
    private var isGreeted = false
    private var isOver = false

    /// Attaches with a grid of `size`. `receive` and `end` run on the main
    /// queue, `end` once and last. `nil` when no server answers.
    public init?(
        to server: Server, size: GridSize, home: URL, patience: Double = Connection.patience,
        receive: @escaping (FromServer) -> Void, end: @escaping (End) -> Void
    ) {
        guard let descriptor = server.connection() else { return nil }
        self.descriptor = descriptor
        (self.patience, self.receive, self.end) = (patience, receive, end)
        // A write to a server that went away is an error, not a signal.
        var on: Int32 = 1
        setsockopt(
            descriptor, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        send(.attach(size, cwd: home.path(percentEncoded: false)))
        let thread = Thread { [self] in read() }
        thread.qualityOfService = .userInteractive
        thread.start()
        DispatchQueue.main.asyncAfter(deadline: .now() + patience) { [weak self] in
            guard let self, !isGreeted else { return }
            finish(.serverTooOld)
        }
    }

    // The thread reading holds the connection until its socket ends.
    deinit { close(descriptor) }

    public func send(_ message: ToServer) {
        writing.async { [self] in
            guard let frame = try? Frames.encode(message) else { return }
            frame.withUnsafeBytes { bytes in
                var written = 0
                while written < bytes.count {
                    let count = write(
                        descriptor, bytes.baseAddress! + written, bytes.count - written)
                    if count < 0 && errno == EINTR { continue }
                    guard count > 0 else { return }
                    written += count
                }
            }
        }
    }

    private func finish(_ why: End) {
        if isOver { return }
        isOver = true
        shutdown(descriptor, SHUT_RDWR)
        end(why)
    }

    private func take(_ message: FromServer) {
        if isOver { return }
        switch message {
        case .hello(let version) where version == Wire.version:
            isGreeted = true
        case .hello(let version):
            finish(.otherVersion(version))
        case .exit(let message):
            finish(.ended(message))
        case .output:
            finish(.serverTooOld)
        default:
            receive(message)
        }
    }

    private func read() {
        while let header = read(count: Frames.header),
            let (tag, length) = try? Frames.parse(header: header),
            let payload = read(count: length),
            let message = try? Frames.decode(tag: tag, payload: payload)
        {
            DispatchQueue.main.async { [self] in take(message) }
        }
        DispatchQueue.main.async { [self] in finish(.gone) }
    }

    /// Exactly `count` bytes, or `nil` once the stream ends.
    private func read(count: Int) -> Data? {
        var bytes = Data(count: count)
        let isWhole = bytes.withUnsafeMutableBytes { room in
            var got = 0
            while got < count {
                let more = Darwin.read(descriptor, room.baseAddress! + got, count - got)
                if more < 0 && errno == EINTR { continue }
                guard more > 0 else { return false }
                got += more
            }
            return true
        }
        return isWhole ? bytes : nil
    }
}
