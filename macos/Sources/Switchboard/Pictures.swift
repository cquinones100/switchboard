import AppKit
import PDFKit
import SwitchboardKit

/// The pictures and PDFs the server sent, by their keys, each kept until it
/// says it may be let go of.
final class Pictures: ObservableObject {
    @Published private(set) var images: [UInt64: CGImage] = [:]
    @Published private(set) var pdfs: [UInt64: PDFDocument] = [:]
    /// Why the PDFs sent that can't be shown aren't.
    @Published private(set) var unreadable: [UInt64: String] = [:]

    func take(_ key: UInt64, width: Int, height: Int, pixels: Data) {
        images[key] = image(width: width, height: height, pixels: pixels)
    }

    func take(_ key: UInt64, pdf: Data) {
        pdfs[key] = PDFDocument(data: pdf)
        if pdfs[key] == nil {
            unreadable[key] = "This PDF can't be read"
        } else if pdfs[key]?.isLocked == true {
            unreadable[key] = "This PDF needs a password: open it in your PDF viewer from the ⋯ menu"
        }
    }

    func forget(_ keys: [UInt64]) {
        for key in keys {
            images[key] = nil
            pdfs[key] = nil
            unreadable[key] = nil
        }
    }

    func clear() { (images, pdfs, unreadable) = ([:], [:], [:]) }

    private func image(width: Int, height: Int, pixels: Data) -> CGImage? {
        guard width > 0, height > 0, pixels.count >= width * height * 4,
            let provider = CGDataProvider(data: pixels as CFData),
            let space = CGColorSpace(name: CGColorSpace.sRGB)
        else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: width * 4, space: space,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: provider,
            decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// Draws the part of a picture that shows, `rect` giving the rectangle
    /// some cells fill in a context whose y grows down.
    func draw(
        _ placed: Placed, in context: CGContext, rect: (_ x: Int, _ y: Int, _ cols: Int, _ rows: Int) -> CGRect
    ) {
        guard let picture = images[placed.key], placed.from.count == 2, placed.of.count == 2 else {
            return
        }
        var box = rect(
            placed.x - placed.from[0], placed.y - placed.from[1], placed.of[0], placed.of[1])
        if !placed.stretched {
            let size = CGSize(width: picture.width, height: picture.height)
            let fit = min(box.width / size.width, box.height / size.height)
            box = box.insetBy(
                dx: (box.width - size.width * fit) / 2, dy: (box.height - size.height * fit) / 2)
        }
        context.saveGState()
        context.clip(to: rect(placed.x, placed.y, placed.cols, placed.rows))
        context.interpolationQuality = .high
        // An image is drawn with y growing up.
        context.translateBy(x: box.minX, y: box.maxY)
        context.scaleBy(x: 1, y: -1)
        context.draw(picture, in: CGRect(origin: .zero, size: box.size))
        context.restoreGState()
    }
}
