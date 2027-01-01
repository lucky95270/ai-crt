import UIKit
import WebKit

/// AI CRT iOS client.
///
/// The app bundles the complete web UI (`web/index.html`) and the Rust gateway
/// (`libai_crt_mobile.a`, C ABI from `crates/ai-crt-mobile`). With the default
/// settings (`127.0.0.1:8787`) it runs the gateway in-process on the device and
/// shows the web UI from `http://127.0.0.1:<port>`. A remote `https://` gateway
/// can be configured instead. The gateway can be enabled or disabled and the
/// port chosen in the in-app settings (⚙ button); when disabled (or when the
/// host is not loopback) the bundled offline UI is shown.
final class CrtViewController: UIViewController {
    private let webView = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    private var trustedOrigin: TrustedOrigin?
    private var statusLabel: UILabel?
    private var settingsButton: UIButton?
    private var bundledWebRoot: URL?
    private var bundledMode = false
    private var embeddedActive = false

    private enum DefaultsKey {
        static let enabled = "gateway_enabled"
        static let host = "gateway_host"
        static let port = "gateway_port"
    }

    private static let defaultPort = 8787

    deinit {
        ai_crt_mobile_stop()
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(red: 8.0 / 255.0, green: 13.0 / 255.0, blue: 16.0 / 255.0, alpha: 1)
        configureWebView()
        configureSettingsButton()
        bundledWebRoot = Bundle.main.url(forResource: "web", withExtension: nil)
        loadContent()
    }

    // MARK: - Configuration

    private var savedHost: String {
        if let stored = UserDefaults.standard.string(forKey: DefaultsKey.host), !stored.isEmpty {
            return stored
        }
        let raw = ProcessInfo.processInfo.environment["AI_CRT_GATEWAY"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "AICrtGateway") as? String)
            ?? "127.0.0.1"
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "127.0.0.1" : trimmed
    }

    private var savedPort: Int {
        let value = UserDefaults.standard.integer(forKey: DefaultsKey.port)
        return value > 0 ? value : Self.defaultPort
    }

    private var gatewayEnabled: Bool {
        if UserDefaults.standard.object(forKey: DefaultsKey.enabled) == nil {
            return true
        }
        return UserDefaults.standard.bool(forKey: DefaultsKey.enabled)
    }

    private var hostIsLoopback: Bool {
        let host = savedHost.lowercased()
        if host == "127.0.0.1" || host == "localhost" || host == "::1" {
            return true
        }
        if let url = URL(string: host), let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" {
            let name = url.host?.lowercased() ?? ""
            return name == "127.0.0.1" || name == "localhost" || name == "::1"
        }
        return false
    }

    /// Builds the URL for a remote gateway from the saved host and port.
    private func remoteGatewayURL() -> URL? {
        let host = savedHost
        if let direct = URL(string: host), let scheme = direct.scheme?.lowercased(), scheme == "http" || scheme == "https" {
            if direct.port != nil {
                return direct
            }
            var components = URLComponents(url: direct, resolvingAgainstBaseURL: false)
            components?.port = savedPort
            return components?.url
        }
        var components = URLComponents()
        components.scheme = "https"
        components.host = host
        components.port = savedPort
        return components.url
    }

    private func loadContent() {
        if !gatewayEnabled {
            stopEmbeddedGateway()
            loadBundledUI(status: "网关已关闭，正在显示内置离线界面（点击 ⚙ 开启并设置端口）")
            return
        }
        if hostIsLoopback {
            startEmbeddedGateway()
            return
        }
        stopEmbeddedGateway()
        guard let url = remoteGatewayURL(), let origin = TrustedOrigin(gatewayURL: url) else {
            loadBundledUI(status: "网关地址无效，正在显示内置离线界面（点击 ⚙ 设置地址与端口）")
            return
        }
        bundledMode = false
        trustedOrigin = origin
        statusLabel?.isHidden = true
        webView.load(URLRequest(url: url))
    }

    // MARK: - Embedded gateway (in-process Rust server)

    private func embeddedDataDirectory() -> String {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let dir = base.appendingPathComponent("ai-crt", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
    }

    private func stopEmbeddedGateway() {
        if embeddedActive || ai_crt_mobile_is_running() != 0 {
            ai_crt_mobile_stop()
        }
        embeddedActive = false
    }

    private func startEmbeddedGateway() {
        let port = savedPort
        guard (1024...65535).contains(port) else {
            showStatus("AI CRT\n端口必须是 1024–65535 之间的整数（点击 ⚙ 修改）")
            return
        }
        guard let webRoot = bundledWebRoot?.path else {
            showStatus("AI CRT\n内置界面资源缺失")
            return
        }
        ai_crt_mobile_stop()
        let dataDir = embeddedDataDirectory()
        let rc = webRoot.withCString { webPtr in
            dataDir.withCString { dataPtr in
                ai_crt_mobile_start(UInt16(port), webPtr, dataPtr)
            }
        }
        let version = String(cString: ai_crt_mobile_version())
        if rc != 0 {
            showStatus("AI CRT v\(version)\n内置网关启动失败（错误码 \(rc)，端口 \(port)），点击 ⚙ 修改端口或关闭网关")
            return
        }
        embeddedActive = true
        bundledMode = false
        trustedOrigin = TrustedOrigin(gatewayURL: URL(string: "http://127.0.0.1:\(port)/")!)
        showStatus("AI CRT v\(version)\n正在启动内置网关 127.0.0.1:\(port) …")
        waitForHealth(port: port, attempt: 0)
    }

    private func waitForHealth(port: Int, attempt: Int) {
        guard gatewayEnabled, hostIsLoopback, let url = URL(string: "http://127.0.0.1:\(port)/api/v1/health") else {
            return
        }
        var request = URLRequest(url: url)
        request.timeoutInterval = 1
        URLSession.shared.dataTask(with: request) { [weak self] _, response, _ in
            let ok = (response as? HTTPURLResponse)?.statusCode == 200
            DispatchQueue.main.async {
                guard let self, self.gatewayEnabled, self.hostIsLoopback, self.savedPort == port else {
                    return
                }
                if ok {
                    self.statusLabel?.isHidden = true
                    if let page = URL(string: "http://127.0.0.1:\(port)/") {
                        self.webView.load(URLRequest(url: page))
                    }
                } else if attempt < 40 {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
                        self.waitForHealth(port: port, attempt: attempt + 1)
                    }
                } else {
                    self.showStatus("AI CRT\n内置网关启动超时（127.0.0.1:\(port)），点击 ⚙ 检查端口")
                }
            }
        }.resume()
    }

    // MARK: - Bundled offline UI

    private func loadBundledUI(status: String) {
        bundledMode = true
        trustedOrigin = nil
        guard let root = bundledWebRoot else {
            showStatus("AI CRT\n内置界面资源缺失")
            return
        }
        let index = root.appendingPathComponent("index.html")
        guard FileManager.default.fileExists(atPath: index.path) else {
            showStatus("AI CRT\n内置界面资源缺失")
            return
        }
        showStatus(status)
        webView.loadFileURL(index, allowingReadAccessTo: root)
    }

    // MARK: - Settings

    private func configureSettingsButton() {
        let button = UIButton(type: .system)
        button.translatesAutoresizingMaskIntoConstraints = false
        button.setTitle("⚙", for: .normal)
        button.titleLabel?.font = UIFont.systemFont(ofSize: 22, weight: .semibold)
        button.setTitleColor(UIColor(red: 217.0 / 255.0, green: 229.0 / 255.0, blue: 226.0 / 255.0, alpha: 1), for: .normal)
        button.backgroundColor = UIColor(red: 16.0 / 255.0, green: 26.0 / 255.0, blue: 32.0 / 255.0, alpha: 0.72)
        button.layer.cornerRadius = 10
        button.accessibilityLabel = "Settings"
        button.addTarget(self, action: #selector(openSettings), for: .touchUpInside)
        view.addSubview(button)
        NSLayoutConstraint.activate([
            button.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 10),
            button.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -10),
            button.widthAnchor.constraint(equalToConstant: 44),
            button.heightAnchor.constraint(equalToConstant: 44),
        ])
        settingsButton = button
    }

    @objc private func openSettings() {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let alert = UIAlertController(
            title: "AI CRT v\(version) 设置",
            message: "开启网关并指定 Web 端口（1024–65535）。地址为 127.0.0.1 / localhost 时在本机运行内置网关；填写其它主机时连接远程 ai-crt 网关。关闭网关后显示内置离线界面。",
            preferredStyle: .alert
        )
        alert.addTextField { field in
            field.placeholder = "网关地址（127.0.0.1 为本机内置网关）"
            field.text = self.savedHost
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
        }
        alert.addTextField { field in
            field.placeholder = "Web 端口"
            field.text = String(self.savedPort)
            field.keyboardType = .numberPad
        }
        alert.addAction(UIAlertAction(title: "取消", style: .cancel))
        alert.addAction(UIAlertAction(title: "关闭网关", style: .destructive) { _ in
            UserDefaults.standard.set(false, forKey: DefaultsKey.enabled)
            self.loadContent()
        })
        alert.addAction(UIAlertAction(title: "保存并启动", style: .default) { _ in
            let host = alert.textFields?.first?.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let portText = alert.textFields?.last?.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            guard !host.isEmpty else {
                self.showStatus("AI CRT\n请输入网关地址")
                return
            }
            guard let port = Int(portText), (1024...65535).contains(port) else {
                self.showStatus("AI CRT\n端口必须是 1024–65535 之间的整数")
                return
            }
            UserDefaults.standard.set(true, forKey: DefaultsKey.enabled)
            UserDefaults.standard.set(host, forKey: DefaultsKey.host)
            UserDefaults.standard.set(port, forKey: DefaultsKey.port)
            self.loadContent()
        })
        present(alert, animated: true)
    }

    // MARK: - WebView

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
            view.bringSubviewToFront(statusLabel)
            if let settingsButton { view.bringSubviewToFront(settingsButton) }
            return
        }
        let label = UILabel()
        label.translatesAutoresizingMaskIntoConstraints = false
        label.textColor = .white
        label.textAlignment = .center
        label.numberOfLines = 0
        label.font = UIFont.systemFont(ofSize: 14, weight: .medium)
        label.backgroundColor = UIColor(red: 8.0 / 255.0, green: 13.0 / 255.0, blue: 16.0 / 255.0, alpha: 0.94)
        label.text = message
        label.layer.cornerRadius = 10
        label.layer.masksToBounds = true
        view.addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            label.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            label.leadingAnchor.constraint(greaterThanOrEqualTo: view.leadingAnchor, constant: 24),
            label.trailingAnchor.constraint(lessThanOrEqualTo: view.trailingAnchor, constant: -24),
        ])
        statusLabel = label
        if let settingsButton { view.bringSubviewToFront(settingsButton) }
    }

    private func showNavigationError(_ error: any Error) {
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain && nsError.code == NSURLErrorCancelled {
            return
        }
        if !bundledMode && !hostIsLoopback {
            loadBundledUI(status: "无法连接网关（\(error.localizedDescription)），已切换到内置界面（点击 ⚙ 修改设置）")
        } else {
            showStatus("AI CRT\n\(error.localizedDescription)")
        }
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

        if bundledMode {
            if let root = bundledWebRoot, target.isFileURL,
               target.standardizedFileURL.path.hasPrefix(root.standardizedFileURL.path) {
                decisionHandler(navigationAction.shouldPerformDownload ? .download : .allow)
                return
            }
            if let scheme = target.scheme?.lowercased(), scheme == "blob" || scheme == "about" {
                decisionHandler(navigationAction.shouldPerformDownload ? .download : .allow)
                return
            }
            decisionHandler(.cancel)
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
        let isTrusted: Bool
        if bundledMode {
            if let root = bundledWebRoot, let target, target.isFileURL {
                isTrusted = target.standardizedFileURL.path.hasPrefix(root.standardizedFileURL.path)
            } else {
                isTrusted = target?.scheme?.lowercased() == "about" || target?.scheme?.lowercased() == "blob"
            }
        } else {
            isTrusted = target.flatMap { trustedOrigin?.allows($0) } ?? false
        }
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
        if !bundledMode {
            statusLabel?.isHidden = true
        }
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
        guard let target = request.url else {
            decisionHandler(.cancel)
            return
        }
        let allowed: Bool
        if bundledMode {
            allowed = target.isFileURL && bundledWebRoot.map { target.standardizedFileURL.path.hasPrefix($0.standardizedFileURL.path) } == true
        } else {
            allowed = trustedOrigin?.allows(target) == true
        }
        guard allowed else {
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
            scheme == "https" || scheme == "http",
            let host = components.host?.lowercased(),
            !host.isEmpty,
            components.path.isEmpty || components.path == "/",
            components.query == nil,
            components.fragment == nil
        else {
            return nil
        }
        // Plain HTTP is only accepted for the loopback interface.
        if scheme == "http" && host != "127.0.0.1" && host != "localhost" && host != "::1" {
            return nil
        }
        let defaultPort = scheme == "https" ? 443 : 80
        let port = components.port ?? defaultPort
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
        let defaultPort = scheme == "https" ? 443 : 80
        return components.user == nil
            && components.password == nil
            && components.scheme?.lowercased() == scheme
            && components.host?.lowercased() == host
            && (components.port ?? defaultPort) == port
    }
}
