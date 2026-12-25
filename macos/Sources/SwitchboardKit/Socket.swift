import Darwin
import Foundation

/// One connection to the server's socket: its frames read on a thread of
/// their own and given in order on the main queue, what is sent written on a
/// queue, so nothing drawn waits on the socket.
final class Socket<Message> {
    private let descriptor: Int32
    private let writing = DispatchQueue(label: "switchboard.writing", qos: .userInteractive)
    private let decode: (UInt8, Data) throws -> Message
    private let receive: (Message) -> Void
    private let gone: () -> Void
    /// The main queue's.
    private var isOver = false

    /// Takes over a connected descriptor. `receive` and `gone` run on the main
    /// queue, `gone` once and last, for a stream that ended or that `decode`
    /// can't read, and not once it was ended here.
    init(
        _ descriptor: Int32, decode: @escaping (UInt8, Data) throws -> Message,
        receive: @escaping (Message) -> Void, gone: @escaping () -> Void
    ) {
        self.descriptor = descriptor
        (self.decode, self.receive, self.gone) = (decode, receive, gone)
        // A write to a server that went away is an error, not a signal.
        var on: Int32 = 1
        setsockopt(
            descriptor, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
    }

    // The thread reading holds the connection until its socket ends.
    deinit { close(descriptor) }

    func start() {
        let thread = Thread { [self] in read() }
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    func send(_ frame: @escaping () throws -> Data) {
        writing.async { [self] in
            guard let frame = try? frame() else { return }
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

    func end() {
        if isOver { return }
        isOver = true
        shutdown(descriptor, SHUT_RDWR)
    }

    private func read() {
        while let header = read(count: Frames.header),
            let (tag, length) = try? Frames.parse(header: header),
            let payload = read(count: length),
            let message = try? decode(tag, payload)
        {
            DispatchQueue.main.async { [self] in if !isOver { receive(message) } }
        }
        DispatchQueue.main.async { [self] in
            if isOver { return }
            end()
            gone()
        }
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
