import AppKit
import SwitchboardKit
import UserNotifications

/// The server's notices as macOS notifications, with a waiting Claude's
/// answers as their buttons and a field for a reply.
final class Notifications: NSObject, UNUserNotificationCenterDelegate {
    /// Whether macOS lets the app show one, each time it is looked at.
    var allowed: (Bool) -> Void = { _ in }
    /// What was chosen on one.
    var choose: (Notice, Notice.Choice) -> Void = { _, _ in }

    private static let answer = "answer-"
    private static let reply = "reply"
    private static let kept = "notice"

    /// `nil` for a program run outside its bundle, as `swift run` does,
    /// which macOS gives no notifications.
    private let center = Bundle.main.bundleIdentifier == nil ? nil : UNUserNotificationCenter.current()
    /// The buttons of the notifications shown, by the notification's name.
    private var categories: [String: UNNotificationCategory] = [:]

    override init() {
        super.init()
        center?.delegate = self
    }

    /// Asks for leave the first time, and says whether there is any.
    func askLeave() {
        guard let center else { return allowed(false) }
        center.requestAuthorization(options: [.alert, .badge]) { [weak self] _, _ in
            self?.look()
        }
    }

    /// Looks again, since it may have changed in System Settings.
    func look() {
        center?.getNotificationSettings { [weak self] settings in
            let isAllowed = settings.authorizationStatus == .authorized
            DispatchQueue.main.async { self?.allowed(isAllowed) }
        }
    }

    func show(_ notice: Notice) {
        guard let center else { return }
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.text
        if let kept = try? JSONEncoder().encode(notice) { content.userInfo = [Self.kept: kept] }
        let identifier = notice.identifier
        let request = { UNNotificationRequest(identifier: identifier, content: content, trigger: nil) }
        guard let ask = notice.ask else { return center.add(request()) }
        content.categoryIdentifier = identifier
        categories[identifier] = UNNotificationCategory(
            identifier: identifier, actions: buttons(ask), intentIdentifiers: [])
        center.setNotificationCategories(Set(categories.values))
        // Reading them back waits until they are set, so the notification
        // has its buttons.
        center.getNotificationCategories { _ in center.add(request()) }
    }

    /// None works while the screen is locked.
    private func buttons(_ ask: Notice.Ask) -> [UNNotificationAction] {
        ask.answers.enumerated().map { place, answer in
            UNNotificationAction(
                identifier: Self.answer + String(place), title: answer.label,
                options: .authenticationRequired)
        } + [
            UNTextInputNotificationAction(
                identifier: Self.reply, title: "Reply…", options: .authenticationRequired,
                textInputButtonTitle: "Send", textInputPlaceholder: "Tell Claude")
        ]
    }

    /// Takes away the notifications of the waits that are over.
    func keep(_ waiting: Waiting) {
        guard let center else { return }
        center.getDeliveredNotifications { [weak self] shown in
            let over = Notice.over(shown.map(\.request.identifier), waiting)
            center.removeDeliveredNotifications(withIdentifiers: over)
            DispatchQueue.main.async { over.forEach { self?.categories[$0] = nil } }
        }
    }

    /// Takes away every wait's as the app quits, since nothing would take
    /// their answers.
    func letGo() {
        center?.removeDeliveredNotifications(withIdentifiers: Array(categories.keys))
    }

    /// Shown with the app in front too, as the banner in their place was.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let content = response.notification.request.content
        let notice = (content.userInfo[Self.kept] as? Data)
            .flatMap { try? JSONDecoder().decode(Notice.self, from: $0) }
        let choice = choice(response)
        DispatchQueue.main.async { [self] in
            if let notice, let choice { choose(notice, choice) }
            completionHandler()
        }
    }

    private func choice(_ response: UNNotificationResponse) -> Notice.Choice? {
        if let typed = response as? UNTextInputNotificationResponse { return .reply(typed.userText) }
        let action = response.actionIdentifier
        if action == UNNotificationDefaultActionIdentifier { return .click }
        guard action.hasPrefix(Self.answer) else { return nil }
        return Int(action.dropFirst(Self.answer.count)).map { .answer($0) }
    }
}
