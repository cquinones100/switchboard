import AppKit
import SwitchboardKit
@preconcurrency import WebKit

/// What a page asks the app for: a message, a question or words of yours as
/// a sheet, a file to send it, and a window, which goes on in its own.
final class PageDialogs: NSObject, WKUIDelegate {
    func webView(
        _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
        for action: WKNavigationAction, windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if PageAddress.isAllowed(action.request.url) { webView.load(action.request) }
        return nil
    }

    func webView(
        _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void
    ) {
        ask(webView, alert(message, frame)) { _ in completionHandler() }
    }

    func webView(
        _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void
    ) {
        let alert = alert(message, frame)
        alert.addButton(withTitle: "Cancel")
        ask(webView, alert, then: completionHandler)
    }

    func webView(
        _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String,
        defaultText: String?, initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping (String?) -> Void
    ) {
        let alert = alert(prompt, frame)
        alert.addButton(withTitle: "Cancel")
        let field = NSTextField(string: defaultText ?? "")
        field.frame = NSRect(x: 0, y: 0, width: 240, height: Scale.field)
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        ask(webView, alert) { completionHandler($0 ? field.stringValue : nil) }
    }

    func webView(
        _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void
    ) {
        guard let window = shown(webView) else { return completionHandler(nil) }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.beginSheetModal(for: window) { completionHandler($0 == .OK ? panel.urls : nil) }
    }

    private func alert(_ words: String, _ frame: WKFrameInfo) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = "\(frame.securityOrigin.host) says"
        alert.informativeText = words
        alert.addButton(withTitle: "OK")
        return alert
    }

    private func ask(_ web: WKWebView, _ alert: NSAlert, then: @escaping (Bool) -> Void) {
        guard let window = shown(web) else { return then(false) }
        alert.beginSheetModal(for: window) { then($0 == .alertFirstButtonReturn) }
    }

    /// The window of a page in front; one behind asks nothing.
    private func shown(_ web: WKWebView) -> NSWindow? { web.isHiddenOrHasHiddenAncestor ? nil : web.window }
}
