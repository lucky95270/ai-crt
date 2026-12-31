import UIKit
import WebKit

final class CrtViewController: UIViewController {
    private let webView = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    private var trustedOrigin: TrustedOrigin?
    private var statusLabel: UILabel?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(red: 8.0 / 255.0, green: 13.0 / 255.0, blue: 16.0 / 255.0, alpha: 1)
        configureWebView()

        let rawGateway = ProcessInfo.processInfo.environment["AI_CRT_GATEWAY"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "AICrtGateway") as? String)
            ?? ""
        let gateway = rawGateway.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: gateway), let origin = TrustedOrigin(gatewayURL: url) else {
            showStatus("AI CRT\nHTTPS gateway URL required")
            return
        }
        trustedOrigin = origin
        webView.load(URLRequest(url: url))
    }

    private func configureWebView() {
        #if DEBUG
        if #available(iOS 16.4, *) {
            webView.isInspectable = true
        }
        #endif
        webView.translatesAutoresizingMaskIntoConstraints = false
        webView.navigationDelegate = self
        webView.configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        webView.allowsBackForwardNavigationGestures = false
        webView.scrollView.keyboardDismissMode = .interactive
        view.addSubview(webView)
        NSLayoutConstraint.activate([
            webView.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
            webView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            webView.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
        ])
    }

    private func showStatus(_ message: String) {
        if let statusLabel {
            statusLabel.text = message
            statusLabel.isHidden = false
            return
        }
        let label = UILabel()
        label.translatesAutoresizingMaskIntoConstraints = false
        label.textColor = .white
        label.textAlignment = .center
        label.numberOfLines = 0
        label.backgroundColor = UIColor(red: 8.0 / 255.0, green: 13.0 / 255.0, blue: 16.0 / 255.0, alpha: 0.94)
        label.text = message
        view.addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            label.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            label.leadingAnchor.constraint(greaterThanOrEqualTo: view.leadingAnchor, constant: 24),
            label.trailingAnchor.constraint(lessThanOrEqualTo: view.trailingAnchor, constant: -24),
        ])
        statusLabel = label
    }

    private func showNavigationError(_ error: any Error) {
        showStatus("AI CRT\n\(error.localizedDescription)")
    }
}

extension CrtViewController: WKNavigationDelegate {
    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
    ) {
        guard let target = navigationAction.request.url else {
            decisionHandler(.cancel)
            return
        }

        if navigationAction.shouldPerformDownload && target.scheme?.lowercased() == "blob" {
            decisionHandler(.download)
            return
        }

        guard let trustedOrigin, trustedOrigin.allows(target) else {
            decisionHandler(.cancel)
            return
        }
        decisionHandler(navigationAction.shouldPerformDownload ? .download : .allow)
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationResponse: WKNavigationResponse,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationResponsePolicy) -> Void
    ) {
        let target = navigationResponse.response.url
        let isTrusted = target.flatMap { trustedOrigin?.allows($0) } ?? false
        let isBlob = navigationResponse.isForMainFrame && target?.scheme?.lowercased() == "blob"
        let isBlankFrame = !navigationResponse.isForMainFrame
            && target?.scheme?.lowercased() == "about"
            && target?.absoluteString.caseInsensitiveCompare("about:blank") == .orderedSame
        guard isTrusted || isBlob || isBlankFrame else {
            decisionHandler(.cancel)
            return
        }
        guard navigationResponse.isForMainFrame else {
            decisionHandler(.allow)
            return
        }
        decisionHandler(!isBlob && navigationResponse.canShowMIMEType ? .allow : .download)
    }

    func webView(
        _ webView: WKWebView,
        navigationAction: WKNavigationAction,
        didBecome download: WKDownload
    ) {
        download.delegate = self
    }

    func webView(
        _ webView: WKWebView,
        navigationResponse: WKNavigationResponse,
        didBecome download: WKDownload
    ) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        statusLabel?.isHidden = true
    }

    func webView(
        _ webView: WKWebView,
        didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: any Error
    ) {
        showNavigationError(error)
    }

    func webView(
        _ webView: WKWebView,
        didFail navigation: WKNavigation!,
        withError error: any Error
    ) {
        showNavigationError(error)
    }

    func webView(
        _ webView: WKWebView,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping @MainActor @Sendable (
            URLSession.AuthChallengeDisposition,
            URLCredential?
        ) -> Void
    ) {
        if challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust {
            completionHandler(.performDefaultHandling, nil)
        } else {
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }
}

extension CrtViewController: WKDownloadDelegate {
    func download(
        _ download: WKDownload,
        decideDestinationUsing response: URLResponse,
        suggestedFilename: String,
        completionHandler: @escaping @MainActor @Sendable (URL?) -> Void
    ) {
        guard let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else {
            completionHandler(nil)
            return
        }
        let safeName = URL(fileURLWithPath: suggestedFilename).lastPathComponent
        let baseName = safeName.isEmpty ? "download.bin" : safeName
        let normalizedName = ["/", ".", ".."].contains(baseName) ? "download.bin" : baseName
        var destination = documents.appendingPathComponent(normalizedName)
        let baseURL = URL(fileURLWithPath: normalizedName)
        let stem = baseURL.deletingPathExtension().lastPathComponent
        let pathExtension = baseURL.pathExtension
        var suffix = 1
        while FileManager.default.fileExists(atPath: destination.path) {
            let nextName = pathExtension.isEmpty
                ? "\(stem)-\(suffix)"
                : "\(stem)-\(suffix).\(pathExtension)"
            destination = documents.appendingPathComponent(nextName)
            suffix += 1
        }
        completionHandler(destination)
    }

    func download(
        _ download: WKDownload,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        decisionHandler: @escaping @MainActor @Sendable (WKDownload.RedirectPolicy) -> Void
    ) {
        guard let target = request.url, trustedOrigin?.allows(target) == true else {
            decisionHandler(.cancel)
            return
        }
        decisionHandler(.allow)
    }

    func download(
        _ download: WKDownload,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping @MainActor @Sendable (
            URLSession.AuthChallengeDisposition,
            URLCredential?
        ) -> Void
    ) {
        if challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust {
            completionHandler(.performDefaultHandling, nil)
        } else {
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }

    func download(_ download: WKDownload, didFailWithError error: any Error, resumeData: Data?) {
        showStatus("AI CRT\n\(error.localizedDescription)")
    }

    func downloadDidFinish(_ download: WKDownload) {
        statusLabel?.isHidden = true
    }
}

private struct TrustedOrigin {
    let scheme: String
    let host: String
    let port: Int

    init?(gatewayURL: URL) {
        guard
            let components = URLComponents(url: gatewayURL, resolvingAgainstBaseURL: false),
            components.user == nil,
            components.password == nil,
            let scheme = components.scheme?.lowercased(),
            scheme == "https",
            let host = components.host?.lowercased(),
            !host.isEmpty,
            components.path.isEmpty || components.path == "/",
            components.query == nil,
            components.fragment == nil
        else {
            return nil
        }
        let port = components.port ?? 443
        guard (1...65535).contains(port) else {
            return nil
        }
        self.scheme = scheme
        self.host = host
        self.port = port
    }

    func allows(_ url: URL) -> Bool {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return false
        }
        return components.user == nil
            && components.password == nil
            && components.scheme?.lowercased() == scheme
            && components.host?.lowercased() == host
            && (components.port ?? 443) == port
    }
}
