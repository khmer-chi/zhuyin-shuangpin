plugins {
    id("com.android.application")
}

android {
    namespace = "im.taiwan.zhuyin"
    compileSdk = 36

    defaultConfig {
        applicationId = "im.taiwan.zhuyin"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // dict.bin / lm.bin are copied out of the APK once; keep them uncompressed so that is fast.
    androidResources {
        noCompress += listOf("bin")
    }
}

dependencies {
    // Google sign-in for 同步 (Credential Manager)
    implementation("androidx.credentials:credentials:1.6.0")
    implementation("androidx.credentials:credentials-play-services-auth:1.6.0")
    implementation("com.google.android.libraries.identity.googleid:googleid:1.1.1")
    // 同步方案 subscription (Google Play Billing; plain Java API, no Kotlin metadata to clash with)
    implementation("com.android.billingclient:billing:9.1.0")
    // 同步: scan another device's QR code (Google code scanner: no camera permission, the UI runs in Play services)
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
}
