import AppKit
@preconcurrency import WebKit

/// What the browser view asks of the page in it, by a script in every frame,
/// apart from the page's own: whether a field is being typed in and what is
/// chosen, what can be clicked, and to scroll. What the scripts look for is
/// what the terminal's do (src/browser/cdp.rs).
final class PageContent {
    /// Whether a field of the page is being typed in, and the text chosen.
    struct State {
        var isTyping = false
        var chosen = ""
    }

    /// Keeps the frame that last took the focus, which only it can say of.
    private final class Focus: NSObject, WKScriptMessageHandler {
        var frame: WKFrameInfo?

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            frame = message.frameInfo
        }
    }

    private static let world = WKContentWorld.world(name: "switchboard")
    private let web: WKWebView
    private let focus = Focus()

    init(_ web: WKWebView) {
        self.web = web
        let controller = web.configuration.userContentController
        controller.add(focus, contentWorld: Self.world, name: "focused")
        controller.addUserScript(
            WKUserScript(source: Self.script, injectionTime: .atDocumentStart, forMainFrameOnly: false, in: Self.world))
    }

    /// Another page opened.
    func opened() { focus.frame = nil }

    func state(_ then: @escaping (State) -> Void) {
        ask("state()") { [weak self] said in
            guard let self, Self.isInFrame(said) else { return then(Self.state(said)) }
            // One not heard of yet has the key, rather than lose what is typed.
            guard let frame = focus.frame else { return then(State(isTyping: true)) }
            ask("state()", in: frame) { then(Self.isInFrame($0) ? State(isTyping: true) : Self.state($0)) }
        }
    }

    private static func isInFrame(_ said: Any?) -> Bool { (said as? [String: Any])?["isFrame"] as? Bool == true }

    private static func state(_ said: Any?) -> State {
        let said = said as? [String: Any]
        return State(isTyping: said?["isTyping"] as? Bool ?? false, chosen: said?["chosen"] as? String ?? "")
    }

    /// Where each thing in sight that can be clicked takes a click, and its
    /// top left corner, in the web view.
    func clickable(_ then: @escaping ([(click: CGPoint, corner: CGPoint)]) -> Void) {
        ask("clickable()") { [web] said in
            let zoom = web.pageZoom
            then(
                (said as? [[Double]] ?? []).filter { $0.count == 4 }.map {
                    (CGPoint(x: $0[0] * zoom, y: $0[1] * zoom), CGPoint(x: $0[2] * zoom, y: $0[3] * zoom))
                })
        }
    }

    /// Scrolls what is under the middle of the view, by points of it.
    func scroll(by points: Double) { ask("scroll({ by: by })", ["by": points / web.pageZoom]) }
    func scrollHalf(isDown: Bool) { ask("scroll({ by: innerHeight / 2 * way })", ["way": isDown ? 1 : -1]) }
    func scrollToEnd(isBottom: Bool) { ask("scroll({ isBottom })", ["isBottom": isBottom]) }

    /// Finds words from the top, or on from the last match, going round at
    /// the end: how many there are, `nil` for none.
    func find(_ words: String, isBack: Bool = false, isFresh: Bool, _ then: @escaping (Int?) -> Void) {
        ask("count(words, isFresh)", ["words": words, "isFresh": isFresh]) { [web] said in
            let how = WKFindConfiguration()
            how.backwards = isBack
            web.find(words, configuration: how) { then($0.matchFound ? said as? Int ?? 0 : nil) }
        }
    }

    /// Clicks a point of the web view as the mouse does.
    func click(_ point: CGPoint) {
        guard let window = web.window else { return }
        let send = { (type: NSEvent.EventType, press: (NSEvent) -> Void) in
            NSEvent.mouseEvent(
                with: type, location: self.web.convert(point, to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0
            ).map(press)
        }
        send(.leftMouseDown, web.mouseDown)
        send(.leftMouseUp, web.mouseUp)
    }

    private func ask(
        _ call: String, _ given: [String: Any] = [:], in frame: WKFrameInfo? = nil,
        _ then: @escaping (Any?) -> Void = { _ in }
    ) {
        web.callAsyncJavaScript("return switchboard.\(call) ?? 0", arguments: given, in: frame, in: Self.world) {
            then(try? $0.get())
        }
    }

    /// A frame of another site is out of the page's reach, so a scroll goes
    /// on to it, and back from one with nowhere to go, as a message.
    private static let script = #"""
        (() => {
          const under = (x, y) => {
            let e = document.elementFromPoint(x, y);
            while (e && e.shadowRoot) {
              const inner = e.shadowRoot.elementFromPoint(x, y);
              if (!inner || inner === e) break;
              e = inner;
            }
            return e;
          };
          const above = e => e.parentElement || (e.getRootNode() instanceof ShadowRoot ? e.getRootNode().host : null);
          const isFrame = e => !!e && (e.tagName === 'IFRAME' || e.tagName === 'FRAME');
          const focused = () => {
            let e = document.activeElement;
            while (e && e.shadowRoot && e.shadowRoot.activeElement) e = e.shadowRoot.activeElement;
            return e;
          };
          const typeless = ['button', 'submit', 'reset', 'checkbox', 'radio', 'image', 'file', 'color', 'range'];
          const state = () => {
            const e = focused();
            const isInput = !!e && e.tagName === 'INPUT', isArea = !!e && e.tagName === 'TEXTAREA';
            const isTyping = document.designMode === 'on' ||
              !!e && (e.isContentEditable || isArea || e.tagName === 'SELECT' || isInput && !typeless.includes(e.type));
            const isField = (isInput || isArea) && typeof e.selectionStart === 'number' && e.type !== 'password';
            const chosen = isField ? e.value.slice(e.selectionStart, e.selectionEnd) : String(getSelection() || '');
            return { isFrame: isFrame(e), isTyping, chosen };
          };
          const what = 'a[href], button, input:not([type=hidden]), textarea, select, summary, label, [role=button], [role=link], [role=tab], [role=checkbox], [role=menuitem], [role=option], [onclick], [tabindex]:not([tabindex="-1"]), [contenteditable=""], [contenteditable=true]';
          const clickable = () => {
            const w = innerWidth, h = innerHeight, at = [], seen = new Set();
            const view = visualViewport || { offsetLeft: 0, offsetTop: 0, scale: 1 };
            const shown = (x, y) => [(x - view.offsetLeft) * view.scale, (y - view.offsetTop) * view.scale];
            for (const e of document.querySelectorAll(what)) {
              if (e.disabled) continue;
              const r = [...e.getClientRects()].find(r =>
                r.width > 2 && r.height > 2 && r.bottom > 0 && r.right > 0 && r.top < h && r.left < w);
              if (!r) continue;
              const x = Math.min(Math.max((Math.max(r.left, 0) + Math.min(r.right, w)) / 2, 0), w - 1);
              const y = Math.min(Math.max((Math.max(r.top, 0) + Math.min(r.bottom, h)) / 2, 0), h - 1);
              const top = document.elementFromPoint(x, y);
              if (!top || !(e === top || e.contains(top) || top.contains(e))) continue;
              const key = Math.round(x) + ',' + Math.round(y);
              if (seen.has(key)) continue;
              seen.add(key);
              at.push([...shown(x, y), ...shown(Math.max(r.left, 0), Math.max(r.top, 0))]);
            }
            return at;
          };
          const count = (words, isFresh) => {
            if (isFresh) getSelection().removeAllRanges();
            const text = (document.body ? document.body.innerText : '').toLowerCase(), its = words.toLowerCase();
            let count = 0;
            for (let i = 0; its && (i = text.indexOf(its, i)) !== -1; i += its.length) count++;
            return count;
          };
          const message = 'switchboard-scroll';
          const scroll = (how, from = under(innerWidth / 2, innerHeight / 2)) => {
            const root = document.scrollingElement || document.documentElement;
            // One laid out from its bottom up, as a chat is, starts there at 0.
            const ends = e => {
              const room = e.scrollHeight - e.clientHeight, its = getComputedStyle(e);
              return its.display.includes('flex') && its.flexDirection === 'column-reverse' ? [-room, 0] : [0, room];
            };
            const takes = e => {
              const [top, bottom] = ends(e);
              if (bottom - top <= 1 || how.by === undefined) return bottom - top > 1;
              return how.by > 0 ? e.scrollTop < bottom - 1 : e.scrollTop > top + 1;
            };
            const move = e => how.by === undefined
              ? e.scrollTo({ top: ends(e)[how.isBottom ? 1 : 0], behavior: 'instant' })
              : e.scrollBy({ top: how.by, behavior: 'instant' });
            // Its overflow is the view's, though it still says it has one.
            const isBodysTheViews = getComputedStyle(document.documentElement).overflowY === 'visible';
            for (let e = from; e && e !== root; e = above(e)) {
              if (e === document.body && isBodysTheViews) continue;
              if (isFrame(e) && !how.isBack) return e.contentWindow.postMessage({ [message]: how }, '*');
              const overflow = getComputedStyle(e).overflowY;
              if ((overflow === 'auto' || overflow === 'scroll') && takes(e)) return move(e);
            }
            if (takes(root)) move(root);
            else if (parent !== window) parent.postMessage({ [message]: { ...how, isBack: true } }, '*');
          };
          addEventListener('message', event => {
            const how = event.data && event.data[message];
            if (!how) return;
            event.stopImmediatePropagation();
            if (!how.isBack) return scroll(how);
            const from = [...document.querySelectorAll('iframe, frame')].find(e => e.contentWindow === event.source);
            if (from) scroll(how, from);
          }, true);
          // Not a click, which may leave the focus in another frame, as one on
          // an editor's toolbar does.
          for (const its of ['focus', 'focusin'])
            addEventListener(its, () => {
              if (!isFrame(focused())) webkit.messageHandlers.focused.postMessage(0);
            }, true);
          globalThis.switchboard = { state, clickable, count, scroll };
        })();
        """#
}

/// The labels over what can be clicked, which take no clicks themselves.
final class PageHintsView: NSView {
    private static let font = NSFont.monospacedSystemFont(ofSize: Scale.small, weight: .bold)
    var labels: [(text: String, corner: CGPoint)] = [] { didSet { needsDisplay = true } }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func draw(_ dirtyRect: NSRect) {
        for label in labels {
            let text = NSAttributedString(
                string: label.text.uppercased(), attributes: [.font: Self.font, .foregroundColor: NSColor.black])
            let size = text.size()
            var chip = NSRect(x: label.corner.x, y: label.corner.y, width: size.width + 2 * Scale.lead, height: size.height + Scale.track)
            chip.origin.x = max(0, min(chip.minX, bounds.maxX - chip.width))
            chip.origin.y = max(0, min(chip.minY, bounds.maxY - chip.height))
            let shape = NSBezierPath(roundedRect: chip.insetBy(dx: 0.5, dy: 0.5), xRadius: Scale.round, yRadius: Scale.round)
            NSColor.systemYellow.setFill()
            shape.fill()
            NSColor.black.withAlphaComponent(0.4).setStroke()
            shape.stroke()
            text.draw(at: NSPoint(x: chip.minX + Scale.lead, y: chip.minY + Scale.track / 2))
        }
    }
}

/// The address, which a click edits whole, as `C-l` does.
final class AddressField: NSTextField {
    var clicked: () -> Void = {}

    override func mouseDown(with event: NSEvent) {
        if currentEditor() == nil { clicked() } else { super.mouseDown(with: event) }
    }
}
