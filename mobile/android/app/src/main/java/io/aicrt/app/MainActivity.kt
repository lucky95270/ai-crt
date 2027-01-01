package io.aicrt.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.net.http.SslError
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.text.InputType
import android.util.Base64
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.ClientCertRequest
import android.webkit.JavascriptInterface
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import android.window.OnBackInvokedDispatcher
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL

class MainActivity : Activity() {
    private data class TrustedOrigin(
        val host: String,
        val port: Int,
    )

    private lateinit var root: FrameLayout
    private lateinit var webView: WebView
    private lateinit var downloadBridge: AndroidDownloadBridge
    private var trustedOrigin: TrustedOrigin? = null
    private var pendingFileChooser: ValueCallback<Array<Uri>>? = null
    @Volatile
    private var gatewayProcess: Process? = null
    @Volatile
    private var generation = 0
    private var settingsPanel: View? = null
    private var statusView: TextView? = null
    private var enabledSwitch: Switch? = null
    private var portInput: EditText? = null

    private val prefs by lazy { getSharedPreferences(PREFS_NAME, MODE_PRIVATE) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        root = FrameLayout(this).apply {
            setBackgroundColor(Color.rgb(8, 13, 16))
        }
        webView = WebView(this).apply {
            setBackgroundColor(Color.rgb(8, 13, 16))
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        root.addView(webView)
        setContentView(root)

        downloadBridge = AndroidDownloadBridge(this)
        webView.addJavascriptInterface(downloadBridge, "AndroidCrtDownloads")
        configureWebView()

        // Settings button overlaid on the top-right corner of the web UI.
        val density = resources.displayMetrics.density
        val gear = Button(this).apply {
            text = "\u2699"
            contentDescription = "Settings"
            textSize = 18f
            setTextColor(Color.rgb(217, 229, 226))
            setBackgroundColor(Color.argb(170, 16, 26, 32))
            minWidth = 0
            minimumWidth = 0
            setPadding(0, 0, 0, 0)
            layoutParams = FrameLayout.LayoutParams(
                (44 * density).toInt(),
                (44 * density).toInt(),
                Gravity.TOP or Gravity.END,
            ).apply {
                topMargin = (10 * density).toInt()
                marginEnd = (10 * density).toInt()
            }
        }
        gear.setOnClickListener { showSettings(null) }
        root.addView(gear)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                ::handleBack,
            )
        }
        startOrShowSettings()
    }

    private fun configureWebView() {
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG)
        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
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

    // ---- Embedded gateway lifecycle -------------------------------------------------

    private fun startOrShowSettings() {
        val enabled = prefs.getBoolean(PREF_ENABLED, true)
        val port = prefs.getInt(PREF_PORT, DEFAULT_PORT)
        if (!enabled) {
            stopGateway()
            showSettings(getString(R.string.service_disabled))
            return
        }
        val token = ++generation
        val app = this
        Thread {
            val result = runCatching { startGateway(port) }
            runOnUiThread {
                if (token != generation || isFinishing || isDestroyed) {
                    return@runOnUiThread
                }
                result.onSuccess {
                    hideSettings()
                    trustedOrigin = TrustedOrigin("127.0.0.1", port)
                    webView.loadUrl("http://127.0.0.1:$port/")
                }.onFailure { error ->
                    showSettings(error.message ?: getString(R.string.service_failed))
                }
            }
        }.start()
    }

    private fun startGateway(port: Int): String {
        if (port !in 1024..65535) {
            throw IllegalStateException(getString(R.string.port_range_error))
        }
        val binary = File(applicationInfo.nativeLibraryDir, "libaicrt.so")
        if (!binary.isFile) {
            throw IllegalStateException(
                getString(R.string.engine_missing, Build.SUPPORTED_ABIS.firstOrNull() ?: "unknown"),
            )
        }
        val webDir = ensureWebAssets()
        stopGateway()
        val logFile = File(filesDir, "gateway.log")
        val builder = ProcessBuilder(
            binary.absolutePath,
            "serve",
            "--bind", "127.0.0.1:$port",
            "--web-root", webDir.absolutePath,
            "--profile-store", File(filesDir, "profiles.json").absolutePath,
            "--known-hosts", File(filesDir, "known_hosts.json").absolutePath,
        )
        builder.environment()["RUST_LOG"] = "warn"
        builder.redirectErrorStream(true)
        builder.redirectOutput(ProcessBuilder.Redirect.appendTo(logFile))
        val process = try {
            builder.start()
        } catch (error: Exception) {
            throw IllegalStateException(
                getString(R.string.engine_start_failed, error.message ?: "exec failed"),
            )
        }
        gatewayProcess = process
        val deadline = System.currentTimeMillis() + STARTUP_TIMEOUT_MS
        while (System.currentTimeMillis() < deadline) {
            if (!process.isAlive) {
                throw IllegalStateException(
                    getString(R.string.engine_exited, tail(logFile)),
                )
            }
            if (healthOk(port)) {
                return "ok"
            }
            Thread.sleep(150)
        }
        stopGateway()
        throw IllegalStateException(getString(R.string.engine_timeout, port, tail(logFile)))
    }

    private fun stopGateway() {
        val process = gatewayProcess ?: return
        gatewayProcess = null
        runCatching { process.destroy() }
        runCatching {
            if (!process.waitFor(1500, java.util.concurrent.TimeUnit.MILLISECONDS)) {
                process.destroyForcibly()
            }
        }
    }

    private fun healthOk(port: Int): Boolean {
        return runCatching {
            val connection = URL("http://127.0.0.1:$port/api/v1/health").openConnection() as HttpURLConnection
            try {
                connection.connectTimeout = 800
                connection.readTimeout = 800
                connection.requestMethod = "GET"
                connection.responseCode == 200
            } finally {
                connection.disconnect()
            }
        }.getOrDefault(false)
    }

    private fun ensureWebAssets(): File {
        val target = File(filesDir, "web")
        val marker = File(target, ".version")
        if (marker.isFile && marker.readText().trim() == BuildConfig.VERSION_NAME && File(target, "index.html").isFile) {
            return target
        }
        target.deleteRecursively()
        target.mkdirs()
        copyAssetDir("web", target)
        marker.writeText(BuildConfig.VERSION_NAME)
        return target
    }

    private fun copyAssetDir(path: String, target: File) {
        val children = assets.list(path) ?: return
        if (children.isEmpty()) {
            assets.open(path).use { input ->
                FileOutputStream(File(target, path.substringAfterLast('/'))).use { output ->
                    input.copyTo(output)
                }
            }
            return
        }
        target.mkdirs()
        for (child in children) {
            val childPath = "$path/$child"
            val grandChildren = assets.list(childPath)
            if (grandChildren.isNullOrEmpty()) {
                assets.open(childPath).use { input ->
                    FileOutputStream(File(target, child)).use { output ->
                        input.copyTo(output)
                    }
                }
            } else {
                copyAssetDir(childPath, File(target, child))
            }
        }
    }

    private fun tail(file: File, lines: Int = 3): String {
        return runCatching {
            file.readLines().takeLast(lines).joinToString(" | ").take(240)
        }.getOrDefault("")
    }

    // ---- Settings overlay -----------------------------------------------------------

    private fun showSettings(message: String?) {
        hideSettings()
        val density = resources.displayMetrics.density
        fun dp(value: Int) = (value * density).toInt()
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(8, 13, 16))
            setPadding(dp(24), dp(32), dp(24), dp(24))
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        panel.addView(TextView(this).apply {
            text = getString(R.string.settings_title, BuildConfig.VERSION_NAME)
            setTextColor(Color.rgb(217, 229, 226))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
            setTypeface(typeface, Typeface.BOLD)
        })
        panel.addView(TextView(this).apply {
            text = getString(R.string.settings_intro)
            setTextColor(Color.rgb(150, 170, 168))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setPadding(0, dp(8), 0, dp(20))
        })

        val toggle = Switch(this).apply {
            text = getString(R.string.enable_service)
            setTextColor(Color.rgb(217, 229, 226))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            isChecked = prefs.getBoolean(PREF_ENABLED, true)
        }
        panel.addView(toggle)
        enabledSwitch = toggle

        panel.addView(TextView(this).apply {
            text = getString(R.string.port_label)
            setTextColor(Color.rgb(217, 229, 226))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            setPadding(0, dp(18), 0, dp(6))
        })
        val port = EditText(this).apply {
            inputType = InputType.TYPE_CLASS_NUMBER
            setText(prefs.getInt(PREF_PORT, DEFAULT_PORT).toString())
            setTextColor(Color.rgb(217, 229, 226))
            setHintTextColor(Color.rgb(120, 140, 138))
            hint = getString(R.string.port_hint)
            setSingleLine(true)
        }
        panel.addView(port)
        portInput = port

        panel.addView(TextView(this).apply {
            text = getString(R.string.port_note)
            setTextColor(Color.rgb(150, 170, 168))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(0, dp(6), 0, dp(16))
        })

        val status = TextView(this).apply {
            text = message ?: getString(R.string.status_ready)
            setTextColor(
                if (message == null) Color.rgb(140, 200, 170) else Color.rgb(240, 170, 120),
            )
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setPadding(0, 0, 0, dp(16))
        }
        panel.addView(status)
        statusView = status

        val save = Button(this).apply {
            text = getString(R.string.save_and_start)
            setOnClickListener { saveAndApply() }
        }
        panel.addView(save)

        val stop = Button(this).apply {
            text = getString(R.string.stop_service)
            setOnClickListener {
                toggle.isChecked = false
                saveAndApply()
            }
        }
        panel.addView(stop)

        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.rgb(8, 13, 16))
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
            addView(panel)
        }
        root.addView(scroll)
        settingsPanel = scroll
    }

    private fun hideSettings() {
        val panel = settingsPanel ?: return
        settingsPanel = null
        statusView = null
        enabledSwitch = null
        portInput = null
        root.removeView(panel)
    }

    private fun saveAndApply() {
        val portText = portInput?.text?.toString()?.trim().orEmpty()
        val port = portText.toIntOrNull()
        if (port == null || port !in 1024..65535) {
            statusView?.text = getString(R.string.port_range_error)
            statusView?.setTextColor(Color.rgb(240, 120, 110))
            return
        }
        val enabled = enabledSwitch?.isChecked ?: true
        prefs.edit()
            .putBoolean(PREF_ENABLED, enabled)
            .putInt(PREF_PORT, port)
            .apply()
        hideSettings()
        startOrShowSettings()
    }

    // ---- Navigation -----------------------------------------------------------------

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        handleBack()
    }

    private fun handleBack() {
        if (settingsPanel != null) {
            hideSettings()
            if (prefs.getBoolean(PREF_ENABLED, true) && trustedOrigin == null) {
                startOrShowSettings()
            }
            return
        }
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
        generation += 1
        pendingFileChooser?.onReceiveValue(null)
        pendingFileChooser = null
        stopGateway()
        if (::webView.isInitialized) {
            if (::downloadBridge.isInitialized) {
                downloadBridge.close()
            }
            webView.stopLoading()
            webView.removeAllViews()
            webView.destroy()
        }
        super.onDestroy()
    }

    private fun isTrustedOrigin(target: Uri): Boolean {
        val trusted = trustedOrigin ?: return false
        val scheme = target.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") {
            return false
        }
        val targetHost = target.host ?: return false
        if (!target.userInfo.isNullOrEmpty()) {
            return false
        }
        val targetPort = if (target.port == -1) (if (scheme == "https") 443 else 80) else target.port
        return targetHost.equals(trusted.host, ignoreCase = true) && targetPort == trusted.port
    }

    private companion object {
        const val FILE_CHOOSER_REQUEST = 4101
        const val PREFS_NAME = "aicrt"
        const val PREF_ENABLED = "service_enabled"
        const val PREF_PORT = "web_port"
        const val DEFAULT_PORT = 8787
        const val STARTUP_TIMEOUT_MS = 8000L
    }
}

class AndroidDownloadBridge(
    private val activity: MainActivity,
) {
    private val lock = Any()
    private var output: OutputStream? = null
    private var target: File? = null
    private var bytesWritten = 0L

    @JavascriptInterface
    fun beginDownload(rawName: String): Boolean = synchronized(lock) {
        cleanupLocked(deleteTarget = true)
        val root = activity.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
            ?: File(activity.filesDir, "downloads")
        if (!root.exists() && !root.mkdirs()) {
            return@synchronized false
        }
        val name = safeName(rawName)
        val destination = uniqueFile(root, name)
        return@synchronized try {
            target = destination
            output = FileOutputStream(destination, false)
            bytesWritten = 0
            true
        } catch (_: Exception) {
            cleanupLocked(deleteTarget = true)
            false
        }
    }

    @JavascriptInterface
    fun appendChunk(base64: String): Boolean = synchronized(lock) {
        val stream = output ?: return@synchronized false
        return@synchronized try {
            val bytes = Base64.decode(base64, Base64.DEFAULT)
            if (bytesWritten + bytes.size > MAX_DOWNLOAD_BYTES) {
                cleanupLocked(deleteTarget = true)
                false
            } else {
                stream.write(bytes)
                bytesWritten += bytes.size
                true
            }
        } catch (_: Exception) {
            cleanupLocked(deleteTarget = true)
            false
        }
    }

    @JavascriptInterface
    fun finishDownload(): String = synchronized(lock) {
        val completed = target
        return@synchronized try {
            output?.flush()
            output?.close()
            output = null
            target = null
            val path = completed?.absolutePath.orEmpty()
            if (path.isNotEmpty()) {
                activity.runOnUiThread {
                    Toast.makeText(activity, "Saved to $path", Toast.LENGTH_LONG).show()
                }
            }
            path
        } catch (_: Exception) {
            cleanupLocked(deleteTarget = true)
            ""
        }
    }

    @JavascriptInterface
    fun abortDownload() {
        synchronized(lock) {
            cleanupLocked(deleteTarget = true)
        }
    }

    fun close() {
        synchronized(lock) {
            cleanupLocked(deleteTarget = true)
        }
    }

    private fun cleanupLocked(deleteTarget: Boolean) {
        runCatching { output?.close() }
        output = null
        if (deleteTarget) {
            runCatching { target?.delete() }
        }
        target = null
        bytesWritten = 0
    }

    private fun safeName(rawName: String): String {
        val leaf = rawName
            .substringAfterLast('/')
            .substringAfterLast('\\')
            .trim()
            .take(200)
        return if (leaf.isEmpty() || leaf == "." || leaf == "..") "download.bin" else leaf
    }

    private fun uniqueFile(root: File, name: String): File {
        var candidate = File(root, name)
        if (!candidate.exists()) {
            return candidate
        }
        val dot = name.lastIndexOf('.')
        val stem = if (dot > 0) name.substring(0, dot) else name
        val extension = if (dot > 0) name.substring(dot) else ""
        var suffix = 1
        while (candidate.exists()) {
            candidate = File(root, "$stem-$suffix$extension")
            suffix += 1
        }
        return candidate
    }

    private companion object {
        const val MAX_DOWNLOAD_BYTES = 64L * 1024L * 1024L
    }
}
