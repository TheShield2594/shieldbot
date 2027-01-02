// The server's web app in a web view.
import SwiftUI
import WebKit

struct ServerView: View {
    let server: URL
    let forget: () -> Void
    @State private var error: String?
    @State private var attempt = 0

    var body: some View {
        if let error {
            VStack(spacing: 16) {
                Text("Can't reach your server").font(.title2.bold())
                Text(error).foregroundStyle(.secondary).multilineTextAlignment(.center)
                Button("Try again") { self.error = nil; attempt += 1 }.buttonStyle(.borderedProminent)
                Button("Change server", action: forget)
            }
            .padding(32)
        } else {
            WebView(server: server, forget: forget, failed: { error = $0 })
                .id(attempt)
                .ignoresSafeArea(.container, edges: .bottom)
        }
    }
}

struct WebView: UIViewRepresentable {
    let server: URL
    let forget: () -> Void
    let failed: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        config.userContentController.addScriptMessageHandler(context.coordinator, contentWorld: .page, name: "superbot")
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.contentInsetAdjustmentBehavior = .never
        context.coordinator.start(view)
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}

    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        view.configuration.userContentController.removeAllScriptMessageHandlers()
    }

    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandlerWithReply, WKDownloadDelegate {
        private let parent: WebView
        private weak var view: WKWebView?
        private var loaded = false

        init(_ parent: WebView) { self.parent = parent }

        func start(_ view: WKWebView) {
            self.view = view
            NotificationCenter.default.addObserver(self, selector: #selector(openTapped), name: AppDelegate.tapped, object: nil)
            view.load(URLRequest(url: parent.server))
        }

        @objc private func openTapped() {
            guard loaded, let view, let bot = AppDelegate.tappedBot else { return }
            AppDelegate.tappedBot = nil
            view.callAsyncJavaScript("window.openBot?.(bot)", arguments: ["bot": bot], in: nil, in: .page)
        }

        private func isServer(host: String?, port: Int?) -> Bool {
            host == parent.server.host && (port ?? 443) == (parent.server.port ?? 443)
        }

        // Messages from the page: "push" returns this phone's push address, "server" changes the server.
        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage, replyHandler reply: @escaping (Any?, String?) -> Void) {
            let origin = message.frameInfo.securityOrigin
            guard message.frameInfo.isMainFrame, isServer(host: origin.host, port: origin.port == 0 ? nil : origin.port) else { return reply(nil, "Not allowed") }
            switch message.body as? String {
            case "push":
                AppDelegate.pushToken { result in
                    switch result {
                    case .success(let token):
                        #if DEBUG
                        let sandbox = true
                        #else
                        let sandbox = false
                        #endif
                        reply(["apns": token, "sandbox": sandbox], nil)
                    case .failure(let error):
                        reply(nil, error.localizedDescription)
                    }
                }
            case "server":
                reply(nil, nil)
                parent.forget()
            default:
                reply(nil, "Unknown message")
            }
        }

        // Files and backups: save to a private folder, then offer Apple's share sheet (Save to Files, AirDrop, Mail).
        private var saved: [ObjectIdentifier: URL] = [:]

        func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
            download.delegate = self
        }

        func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename name: String, completionHandler: @escaping (URL?) -> Void) {
            guard ((response as? HTTPURLResponse)?.statusCode ?? 200) < 300 else {
                completionHandler(nil)
                return note("The file isn't there any more.")
            }
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            do { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) } catch { return completionHandler(nil) }
            let file = folder.appendingPathComponent(name)
            saved[ObjectIdentifier(download)] = file
            completionHandler(file)
        }

        func downloadDidFinish(_ download: WKDownload) {
            guard let file = saved.removeValue(forKey: ObjectIdentifier(download)) else { return }
            guard let view, let root = view.window?.rootViewController, root.presentedViewController == nil else { return }
            let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
            sheet.completionWithItemsHandler = { _, _, _, _ in try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
            // iPads need to know where the sheet points.
            sheet.popoverPresentationController?.sourceView = view
            sheet.popoverPresentationController?.sourceRect = CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 0, height: 0)
            sheet.popoverPresentationController?.permittedArrowDirections = []
            root.present(sheet, animated: true)
        }

        func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
            guard let file = saved.removeValue(forKey: ObjectIdentifier(download)) else { return }
            try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
            note("The download didn't finish. \(error.localizedDescription)")
        }

        private func note(_ message: String) {
            guard let view else { return }
            show(message, on: view, buttons: [("OK", {})], blocked: {})
        }

        // Navigation: the server stays in the app, other sites open in Safari.
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            if action.shouldPerformDownload, let url = action.request.url, isServer(host: url.host, port: url.port) { return decisionHandler(.download) }
            guard let url = action.request.url, action.targetFrame?.isMainFrame == true, url.scheme == "https" || url.scheme == "http",
                  !isServer(host: url.host, port: url.port) else { return decisionHandler(.allow) }
            UIApplication.shared.open(url)
            decisionHandler(.cancel)
        }

        func webView(_ webView: WKWebView, createWebViewWith config: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            if let url = action.request.url, url.scheme == "https" || url.scheme == "http" { UIApplication.shared.open(url) }
            return nil
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            loaded = true
            openTapped()
        }

        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
            let e = error as NSError
            // Replaced by another load, or handed to Safari.
            if (e.domain == NSURLErrorDomain && e.code == NSURLErrorCancelled) || (e.domain == "WebKitErrorDomain" && e.code == 102) { return }
            parent.failed(error.localizedDescription)
        }

        // iOS stops the page's process when memory is low.
        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            webView.load(URLRequest(url: parent.server))
        }

        // alert(), confirm(), and prompt() do nothing in a web view unless the app shows them.
        func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler done: @escaping () -> Void) {
            show(message, on: webView, buttons: [("OK", done)], blocked: done)
        }

        func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler done: @escaping (Bool) -> Void) {
            show(message, on: webView, buttons: [("Cancel", { done(false) }), ("OK", { done(true) })], blocked: { done(false) })
        }

        func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo, completionHandler done: @escaping (String?) -> Void) {
            show(prompt, on: webView, text: defaultText ?? "", buttons: [("OK", { done(defaultText) })], blocked: { done(nil) })
        }

        private func show(_ message: String, on view: UIView, text: String? = nil, buttons: [(String, () -> Void)], blocked: () -> Void) {
            guard let root = view.window?.rootViewController, root.presentedViewController == nil else { return blocked() }
            let alert = UIAlertController(title: nil, message: message, preferredStyle: .alert)
            // The web app only uses prompt() to show text to copy.
            if let text { alert.addTextField { $0.text = text } }
            for (title, tap) in buttons {
                alert.addAction(UIAlertAction(title: title, style: title == "Cancel" ? .cancel : .default) { _ in tap() })
            }
            root.present(alert, animated: true)
        }
    }
}
