import java.util.Properties

plugins {
    id("com.android.application")
}

// Upload key for Google Play (secrets/android-upload.properties, gitignored; see README).
// Play re-signs with its own app signing key, so this only proves uploads come from us.
val uploadProps = Properties().apply {
    rootProject.file("../secrets/android-upload.properties").takeIf { it.exists() }?.inputStream()?.use { load(it) }
}

android {
    namespace = "im.taiwan.zhuyin"
    compileSdk = 36

    defaultConfig {
        applicationId = "im.taiwan.zhuyin"
        minSdk = 26
        targetSdk = 36
        // Play needs a new versionCode for every upload: ZSP_VERSION_CODE=… ./android/build.sh --release
        versionCode = (System.getenv("ZSP_VERSION_CODE") ?: "1").toInt()
        versionName = "0.1.7"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    signingConfigs {
        if (uploadProps.getProperty("storeFile") != null) {
            create("upload") {
                storeFile = file(uploadProps.getProperty("storeFile"))
                storePassword = uploadProps.getProperty("storePassword")
                keyAlias = uploadProps.getProperty("keyAlias")
                keyPassword = uploadProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("upload")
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
    // ExploreByTouchHelper: TalkBack reads the keys drawn on the keyboard's canvas
    implementation("androidx.customview:customview:1.1.0")
    // Google sign-in for 同步 (Credential Manager)
    implementation("androidx.credentials:credentials:1.6.0")
    implementation("androidx.credentials:credentials-play-services-auth:1.6.0")
    implementation("com.google.android.libraries.identity.googleid:googleid:1.1.1")
    // 同步方案 subscription (Google Play Billing; plain Java API, no Kotlin metadata to clash with)
    implementation("com.android.billingclient:billing:9.1.0")
    // 同步: scan another device's QR code (Google code scanner: no camera permission, the UI runs in Play services)
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    testImplementation("junit:junit:4.13.2")
}
