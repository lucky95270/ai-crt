plugins {
    id("com.android.application")
}

val gatewayUrl = providers.gradleProperty("aiCrtGatewayUrl")
    .orElse(providers.environmentVariable("AI_CRT_GATEWAY"))
    .orElse("https://localhost:8787")
    .get()
val releaseKeystore = providers.environmentVariable("AI_CRT_ANDROID_KEYSTORE").orNull

android {
    namespace = "io.aicrt.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.aicrt.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        buildConfigField("String", "AI_CRT_GATEWAY", "\"${gatewayUrl.replace("\"", "\\\"")}\"")
    }

    signingConfigs {
        if (!releaseKeystore.isNullOrBlank()) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = providers.environmentVariable("AI_CRT_ANDROID_STORE_PASSWORD").orNull
                keyAlias = providers.environmentVariable("AI_CRT_ANDROID_KEY_ALIAS").orNull
                keyPassword = providers.environmentVariable("AI_CRT_ANDROID_KEY_PASSWORD").orNull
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
}
