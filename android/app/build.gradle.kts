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
