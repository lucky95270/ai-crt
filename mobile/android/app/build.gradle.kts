import java.net.URI

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

fun String.asJavaStringLiteral(): String = replace("\\", "\\\\")
    .replace("\"", "\\\"")
    .replace("\r", "\\r")
    .replace("\n", "\\n")

val gatewayUrl = providers.gradleProperty("aiCrtGatewayUrl")
    .orElse(providers.environmentVariable("AI_CRT_GATEWAY"))
    .orElse("https://localhost:8787")
    .get()
val appVersionName = providers.gradleProperty("aiCrtVersionName")
    .orElse("0.1.0")
    .get()
    .trim()
val appVersionCode = providers.gradleProperty("aiCrtVersionCode")
    .orElse("1")
    .get()
    .trim()
    .toIntOrNull()
    ?: error("aiCrtVersionCode must be an integer")
require(appVersionName.isNotEmpty()) { "aiCrtVersionName must not be empty" }
require(appVersionCode > 0) { "aiCrtVersionCode must be positive" }
val releaseKeystore = providers.environmentVariable("AI_CRT_ANDROID_KEYSTORE")
    .orNull
    ?.takeIf { it.isNotBlank() }
val releaseStorePassword = providers.environmentVariable("AI_CRT_ANDROID_STORE_PASSWORD").orNull
val releaseKeyAlias = providers.environmentVariable("AI_CRT_ANDROID_KEY_ALIAS").orNull
val releaseKeyPassword = providers.environmentVariable("AI_CRT_ANDROID_KEY_PASSWORD").orNull

require(runCatching { URI(gatewayUrl) }.getOrNull()?.let { uri ->
    uri.scheme.equals("https", ignoreCase = true) &&
        !uri.host.isNullOrBlank() &&
        uri.rawUserInfo == null
} == true) {
    "aiCrtGatewayUrl must be an HTTPS URL without user info"
}

if (releaseKeystore != null) {
    val missing = buildList {
        if (releaseStorePassword.isNullOrBlank()) add("AI_CRT_ANDROID_STORE_PASSWORD")
        if (releaseKeyAlias.isNullOrBlank()) add("AI_CRT_ANDROID_KEY_ALIAS")
        if (releaseKeyPassword.isNullOrBlank()) add("AI_CRT_ANDROID_KEY_PASSWORD")
    }
    require(missing.isEmpty()) {
        "Android release signing is incomplete; missing: ${missing.joinToString()}"
    }
}

android {
    namespace = "io.aicrt.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.aicrt.app"
        minSdk = 26
        targetSdk = 35
        versionCode = appVersionCode
        versionName = appVersionName
        buildConfigField("String", "AI_CRT_GATEWAY", "\"${gatewayUrl.asJavaStringLiteral()}\"")
    }

    signingConfigs {
        if (!releaseKeystore.isNullOrBlank()) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            if (!releaseKeystore.isNullOrBlank()) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    buildFeatures {
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        abortOnError = true
        checkReleaseBuilds = true
    }
}
