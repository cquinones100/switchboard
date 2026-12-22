import CoreServices
import Foundation

/// A folder watched for changes to anything under it (FSEvents), until it is
/// let go of.
final class FolderWatch {
    struct Change: Equatable {
        let path: String
        /// A folder, or something under it that wasn't said.
        let isOfFolder: Bool

        /// Whether it is in a folder, or a file, whose name starts with a dot.
        func isHidden(in folder: String) -> Bool {
            guard path.hasPrefix(folder + "/") else { return false }
            return path.dropFirst(folder.count).split(separator: "/")
                .contains { $0.hasPrefix(".") }
        }
    }

    let folder: String
    private let changed: ([Change]) -> Void
    private var stream: FSEventStreamRef?

    /// `changed` runs on `queue`, which this is let go of on too.
    init?(_ folder: String, on queue: DispatchQueue, changed: @escaping ([Change]) -> Void) {
        (self.folder, self.changed) = (folder, changed)
        var context = FSEventStreamContext()
        context.info = Unmanaged.passUnretained(self).toOpaque()
        let flags =
            kFSEventStreamCreateFlagUseCFTypes | kFSEventStreamCreateFlagFileEvents
            | kFSEventStreamCreateFlagWatchRoot
        stream = FSEventStreamCreate(
            nil,
            { _, info, _, paths, flags, _ in
                guard let info,
                    let paths = Unmanaged<CFArray>.fromOpaque(paths).takeUnretainedValue()
                        as? [String]
                else { return }
                let watch = Unmanaged<FolderWatch>.fromOpaque(info).takeUnretainedValue()
                watch.changed(paths.enumerated().map { Change($1, flags: flags[$0]) })
            }, &context, [folder] as CFArray, FSEventStreamEventId(kFSEventStreamEventIdSinceNow),
            2, FSEventStreamCreateFlags(flags))
        guard let stream else { return nil }
        FSEventStreamSetDispatchQueue(stream, queue)
        guard FSEventStreamStart(stream) else { return nil }
    }

    deinit {
        guard let stream else { return }
        FSEventStreamStop(stream)
        FSEventStreamInvalidate(stream)
        FSEventStreamRelease(stream)
    }
}

extension FolderWatch.Change {
    fileprivate init(_ path: String, flags: FSEventStreamEventFlags) {
        let folder =
            kFSEventStreamEventFlagItemIsDir | kFSEventStreamEventFlagMustScanSubDirs
            | kFSEventStreamEventFlagRootChanged
        self.init(path: path, isOfFolder: Int(flags) & folder != 0)
    }
}
