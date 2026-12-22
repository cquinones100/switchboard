import AppKit
import SwitchboardKit
import UniformTypeIdentifiers

/// What was dropped on a pane, read off the drag's pasteboard as it lands:
/// files, or an image with no file behind it, as data or as a file its app
/// writes once asked (a browser's).
enum Dropped {
    case files([URL])
    case image(Data)
    case promised([NSFilePromiseReceiver])

    private static let images: [NSPasteboard.PasteboardType] =
        [.png] + [UTType.jpeg, .gif, .webP].map { .init($0.identifier) } + [.tiff]

    static let types: [NSPasteboard.PasteboardType] =
        [.fileURL] + images + NSFilePromiseReceiver.readableDraggedTypes.map { .init($0) }

    static func isIn(_ pasteboard: NSPasteboard) -> Bool {
        pasteboard.availableType(from: [.fileURL] + images) != nil
            || !promises(pasteboard).isEmpty
    }

    init?(_ pasteboard: NSPasteboard) {
        let files = pasteboard.readObjects(
            forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
        if let files, !files.isEmpty {
            self = .files(files)
        } else if let type = pasteboard.availableType(from: Dropped.images),
            let image = pasteboard.data(forType: type)
        {
            self = .image(image)
        } else {
            let promised = Dropped.promises(pasteboard)
            if promised.isEmpty { return nil }
            self = .promised(promised)
        }
    }

    /// The images promised, and no other file.
    private static func promises(_ pasteboard: NSPasteboard) -> [NSFilePromiseReceiver] {
        let all = pasteboard.readObjects(forClasses: [NSFilePromiseReceiver.self])
        return (all as? [NSFilePromiseReceiver] ?? []).filter { promise in
            promise.fileTypes.contains { UTType($0)?.conforms(to: .image) == true }
        }
    }

    /// Gives the files, an image saved in `drops` first, off the main queue:
    /// promised ones each as it is written, and none for one that couldn't be.
    func files(savingIn drops: Drops, each: @escaping ([URL]) -> Void) {
        let save = { (image: Data?) in each(image.flatMap(drops.save).map { [$0] } ?? []) }
        let queue = DispatchQueue.global(qos: .userInitiated)
        switch self {
        case .files(let files): queue.async { each(files) }
        case .image(let image): queue.async { save(image) }
        case .promised(let promises):
            let writing = OperationQueue()
            writing.maxConcurrentOperationCount = 1
            let files = FileManager.default
            for promise in promises {
                let folder = files.temporaryDirectory.appending(path: "drop-\(UUID())")
                try? files.createDirectory(at: folder, withIntermediateDirectories: true)
                promise.receivePromisedFiles(
                    atDestination: folder, options: [:], operationQueue: writing
                ) { file, error in
                    save(error == nil ? try? Data(contentsOf: file) : nil)
                    try? files.removeItem(at: folder)
                }
            }
        }
    }
}
