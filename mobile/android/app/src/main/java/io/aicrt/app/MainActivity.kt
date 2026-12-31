package io.aicrt.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.net.http.SslError
import android.os.Build
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.ValueCallback
import android.webkit.ClientCertRequest
import android.webkit.SslErrorHandler
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.window.OnBackInvokedDispatcher

class MainActivity : Activity() {
    private data class TrustedOrigin(
        val host: String,
        val port: Int,
    )

    private lateinit var webView: WebView
    private var trustedOrigin: TrustedOrigin? = null
    private var pendingFileChooser: ValueCallback<Array<Uri>>? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val gatewayOverride = if (BuildConfig.DEBUG) {
            intent.getStringExtra("gateway")
        } else {
            null
        }
        val gateway = gatewayOverride ?: BuildConfig.AI_CRT_GATEWAY
        val parsedGateway = parseGateway(gateway)

        webView = WebView(this).apply {
            setBackgroundColor(Color.rgb(8, 13, 16))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        setContentView(webView)

        if (parsedGateway == null) {
            webView.loadData(
                "<html><body style='background:#080d10;color:#d9e5e2;font-family:sans-serif;padding:24px'>" +
                    "<h1>AI CRT</h1><p>HTTPS gateway URL required.</p></body></html>",
                "text/html",
                "UTF-8",
            )
            return
        }

        trustedOrigin = TrustedOrigin(
            host = parsedGateway.host.lowercase(),
            port = parsedGateway.port,
        )
        configureWebView()
        webView.loadUrl(parsedGateway.url)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                ::handleBack,
            )
        }
    }

    private fun configureWebView() {
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG)
        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            databaseEnabled = false
            allowFileAccess = false
            allowContentAccess = false
            setSupportMultipleWindows(false)
            javaScriptCanOpenWindowsAutomatically = false
            mediaPlaybackRequiresUserGesture = true
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            safeBrowsingEnabled = true
        }
        webView.webChromeClient = object : WebChromeClient() {
            override fun onShowFileChooser(
                webView: WebView?,
                filePathCallback: ValueCallback<Array<Uri>>?,
                fileChooserParams: FileChooserParams?,
            ): Boolean {
                pendingFileChooser?.onReceiveValue(null)
                pendingFileChooser = filePathCallback
                val chooser = runCatching {
                    fileChooserParams?.createIntent()
                        ?: Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = "*/*"
                        }
                }.getOrNull()
                if (chooser == null) {
                    pendingFileChooser = null
                    filePathCallback?.onReceiveValue(null)
                    return false
                }
                return try {
                    @Suppress("DEPRECATION")
                    startActivityForResult(chooser, FILE_CHOOSER_REQUEST)
                    true
                } catch (_: ActivityNotFoundException) {
                    pendingFileChooser = null
                    filePathCallback?.onReceiveValue(null)
                    false
                }
            }
        }
        webView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                return !isTrustedOrigin(request.url)
            }

            override fun onReceivedSslError(
                view: WebView,
                handler: SslErrorHandler,
                error: SslError,
            ) {
                handler.cancel()
            }

            override fun onReceivedClientCertRequest(view: WebView, request: ClientCertRequest) {
                request.cancel()
            }
        }
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        handleBack()
    }

    private fun handleBack() {
        if (::webView.isInitialized && webView.canGoBack()) {
            webView.goBack()
        } else {
            finish()
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == FILE_CHOOSER_REQUEST) {
            val callback = pendingFileChooser
            pendingFileChooser = null
            callback?.onReceiveValue(
                WebChromeClient.FileChooserParams.parseResult(resultCode, data),
            )
            return
        }
        super.onActivityResult(requestCode, resultCode, data)
    }

    override fun onPause() {
        if (::webView.isInitialized) {
            webView.onPause()
        }
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        if (::webView.isInitialized) {
            webView.onResume()
        }
    }

    override fun onDestroy() {
        pendingFileChooser?.onReceiveValue(null)
        pendingFileChooser = null
        if (::webView.isInitialized) {
            webView.stopLoading()
            webView.removeAllViews()
            webView.destroy()
        }
        super.onDestroy()
    }

    private fun parseGateway(raw: String): ParsedGateway? {
        val uri = runCatching { Uri.parse(raw) }.getOrNull() ?: return null
        if (!uri.scheme.equals("https", ignoreCase = true)) {
            return null
        }
        val host = uri.host
        if (host.isNullOrBlank() || !uri.userInfo.isNullOrEmpty()) {
            return null
        }
        val explicitPort = uri.port
        if (explicitPort != -1 && explicitPort !in 1..65535) {
            return null
        }
        return ParsedGateway(
            url = raw,
            host = host,
            port = if (explicitPort == -1) 443 else explicitPort,
        )
    }

    private fun isTrustedOrigin(target: Uri): Boolean {
        val trusted = trustedOrigin ?: return false
        if (!target.scheme.equals("https", ignoreCase = true)) {
            return false
        }
        val targetHost = target.host ?: return false
        if (!target.userInfo.isNullOrEmpty()) {
            return false
        }
        val targetPort = if (target.port == -1) 443 else target.port
        return targetHost.equals(trusted.host, ignoreCase = true) && targetPort == trusted.port
    }

    private data class ParsedGateway(
        val url: String,
        val host: String,
        val port: Int,
    )

    private companion object {
        const val FILE_CHOOSER_REQUEST = 4101
    }
}
