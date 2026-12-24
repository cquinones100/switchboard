import Foundation

/// The app attached to the server, over the native protocol (`Wire`).
public final class Connection {
    public enum End: Equatable {
        /// The server is from before the protocol: it drew for a terminal, or
        /// never answered.
        case serverTooOld
        /// The server speaks this version of a protocol the app speaks
        /// `speaks` of: the native one (`Wire.version`) or the core's
        /// (`Core.version`).
        case otherVersion(Int, speaks: Int)
        /// The server ended it, saying why (you detached, it was stopped).
        case ended(String?)
        /// The server went away without a word.
        case gone

        public var isServerTooOld: Bool {
            switch self {
            case .serverTooOld: true
            case .otherVersion(let version, let speaks): version <= speaks
            case .ended, .gone: false
            }
        }
    }

    /// How long the server has to answer an attach.
    public static let patience = 5.0

    private var socket: Socket<FromServer>?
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
        (self.receive, self.end) = (receive, end)
        let socket = Socket(
            descriptor, decode: Frames.decode, receive: { [self] in take($0) },
            gone: { [self] in finish(.gone) })
        self.socket = socket
        send(.attach(size, cwd: home.path(percentEncoded: false)))
        socket.start()
        DispatchQueue.main.asyncAfter(deadline: .now() + patience) { [weak self] in
            guard let self, !isGreeted else { return }
            finish(.serverTooOld)
        }
    }

    public func send(_ message: ToServer) { socket?.send { try Frames.encode(message) } }

    /// Ends it here, with no `end`. The socket holds the connection until one
    /// of these.
    public func close() {
        isOver = true
        socket?.end()
        socket = nil
    }

    private func finish(_ why: End) {
        if isOver { return }
        close()
        end(why)
    }

    private func take(_ message: FromServer) {
        if isOver { return }
        switch message {
        case .hello(let version) where version == Wire.version:
            // Another is the next build's, after an upgrade in place.
            if isGreeted { receive(message) }
            isGreeted = true
        case .hello(let version):
            finish(.otherVersion(version, speaks: Wire.version))
        case .exit(let message):
            finish(.ended(message))
        case .output:
            finish(.serverTooOld)
        default:
            receive(message)
        }
    }
}
