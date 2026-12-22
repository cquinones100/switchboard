import QuickLookUI

/// The app's Quick Look panel, over its window, on the files the server
/// last asked it to show, stepped through with the arrows.
final class QuickLook: NSObject, QLPreviewPanelDataSource {
    private var files: [URL] = []

    func show(_ files: [URL], over window: NSWindow) {
        self.files = files
        // The panel is controlled from the window with the keys.
        NSApp.activate()
        guard let panel = QLPreviewPanel.shared() else { return }
        if panel.isVisible {
            panel.reloadData()
            panel.currentPreviewItemIndex = 0
        } else {
            window.makeKeyAndOrderFront(nil)
        }
        panel.makeKeyAndOrderFront(nil)
    }

    func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int { files.count }

    func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int) -> QLPreviewItem! {
        files[index] as NSURL
    }
}
