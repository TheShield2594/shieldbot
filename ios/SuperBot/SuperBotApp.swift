// The iPhone app: the server's own web app, plus Apple notifications. Keep it thin.
import SwiftUI
import UserNotifications

@main
struct SuperBotApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @AppStorage("server") private var server = ""

    var body: some Scene {
        WindowGroup {
            ZStack {
                Color(red: 0.05, green: 0.05, blue: 0.05).ignoresSafeArea()
                if let url = URL(string: server), url.host != nil {
                    ServerView(server: url, forget: { server = "" })
                } else {
                    SetupView(save: { server = $0.absoluteString })
                }
            }
            .preferredColorScheme(.dark)
        }
    }
}

/// Asks for the server's address on the first start.
struct SetupView: View {
    let save: (URL) -> Void
    @State private var address = ""
    @State private var error = ""
    @State private var checking = false

    var body: some View {
        VStack(spacing: 16) {
            Text("SuperBot").font(.largeTitle.bold())
            Text("Enter your server's address.").foregroundStyle(.secondary)
            TextField("superbot.example.com", text: $address)
                .textFieldStyle(.roundedBorder)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .onSubmit { connect() }
            if !error.isEmpty { Text(error).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center) }
            Button(checking ? "Connecting…" : "Connect") { connect() }
                .buttonStyle(.borderedProminent)
                .disabled(checking || address.isEmpty)
        }
        .padding(32)
        .frame(maxWidth: 420)
    }

    private func connect() {
        guard !checking else { return }
        var text = address.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.contains("://") { text = "https://" + text }
        guard let parts = URLComponents(string: text), parts.scheme == "https", let host = parts.host, !host.isEmpty else {
            error = "That isn't an https:// address."
            return
        }
        var root = URLComponents()
        root.scheme = "https"
        root.host = host
        root.port = parts.port
        root.path = "/"
        guard let url = root.url else { return }
        error = ""
        checking = true
        Task { @MainActor in
            defer { checking = false }
            // Public on every SuperBot, so it works before login.
            let reply = try? await URLSession.shared.data(from: url.appendingPathComponent("manifest.webmanifest"))
            if let (data, _) = reply, String(decoding: data, as: UTF8.self).contains("\"SuperBot\"") {
                save(url)
            } else {
                error = "No SuperBot answered there. Check the address, and that your VPN is on if you use one."
            }
        }
    }
}

final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    typealias TokenReply = (Result<String, Error>) -> Void
    private static var waiting: [TokenReply] = []
    /// The Bot from a tapped notification, until the page opens it.
    static var tappedBot: String?
    static let tapped = Notification.Name("tapped")

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    /// Asks for permission if needed, then for this phone's push address.
    static func pushToken(_ reply: @escaping TokenReply) {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { ok, _ in
            DispatchQueue.main.async {
                guard ok else { return reply(.failure(PushError.blocked)) }
                waiting.append(reply)
                UIApplication.shared.registerForRemoteNotifications()
            }
        }
    }

    enum PushError: LocalizedError {
        case blocked
        var errorDescription: String? { "Notifications are off. Turn them on in Settings, Notifications, SuperBot." }
    }

    private static func finish(_ result: Result<String, Error>) {
        let replies = waiting
        waiting = []
        replies.forEach { $0(result) }
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
        Self.finish(.success(token.map { String(format: "%02x", $0) }.joined()))
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        Self.finish(.failure(error))
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void) {
        if let bot = response.notification.request.content.userInfo["bot"] as? String, !bot.isEmpty {
            Self.tappedBot = bot
            NotificationCenter.default.post(name: Self.tapped, object: nil)
        }
        done()
    }
}
