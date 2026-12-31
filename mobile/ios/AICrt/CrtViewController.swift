import UIKit
import WebKit

final class CrtViewController: UIViewController, WKNavigationDelegate {
    private let webView = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    private var trustedOrigin: URL?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(red: 8 / 255, green: 13 / 255, blue: 16 / 255, alpha: 1)
        configureWebView()

        let gateway = ProcessInfo.processInfo.environment["AI_CRT_GATEWAY"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "AICrtGateway") as? String)
            ?? ""
        guard
            let url = URL(string: gateway),
            url.scheme?.lowercased() == "https",
            let host = url.host,
            !host.isEmpty
        else {
            showConfigurationError()
            return
        }
        trustedOrigin = URL(string: "\(url.scheme!)://\(url.authorityString)")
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
        view.addSubview(webView)
        NSLayoutConstraint.activate([
            webView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            webView.topAnchor.constraint(equalTo: view.topAnchor),
            webView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
    }

    private func showConfigurationError() {
        let label = UILabel()
        label.translatesAutoresizingMaskIntoConstraints = false
        label.textColor = .white
        label.textAlignment = .center
        label.numberOfLines = 0
        label.text = "AI CRT\nHTTPS gateway URL required"
        view.addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            label.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            label.leadingAnchor.constraint(greaterThanOrEqualTo: view.leadingAnchor, constant: 24),
            label.trailingAnchor.constraint(lessThanOrEqualTo: view.trailingAnchor, constant: -24),
        ])
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let target = navigationAction.request.url, let trustedOrigin else {
            decisionHandler(.cancel)
            return
        }
        let allowed = target.scheme?.lowercased() == "https"
            && target.host?.caseInsensitiveCompare(trustedOrigin.host ?? "") == .orderedSame
            && target.port == trustedOrigin.port
        decisionHandler(allowed ? .allow : .cancel)
    }
}

private extension URL {
    var authorityString: String {
        if let port {
            return "\(host ?? ""):\(port)"
        }
        return host ?? ""
    }
}
