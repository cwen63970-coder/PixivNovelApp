plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.an.pixivnovel"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.an.pixivnovel.rust"
        minSdk = 24
        targetSdk = 34
        versionCode = 13
        versionName = "0.3.5"

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    signingConfigs {
        // 固定的调试签名：GitHub Actions 上每次构建都用同一把 key，
        // 这样同包名的新旧 APK 可以互相覆盖安装。
        create("sharedDebug") {
            storeFile = file("pixivnovel-debug.jks")
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
    }

    buildTypes {
        debug {
            signingConfig = signingConfigs.getByName("sharedDebug")
        }
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("androidx.core:core:1.13.1")
}

// 构建 APK 前自动交叉编译 Rust JNI 库（需要 cargo-ndk 与 Android NDK）。
val buildRustBridge = tasks.register<Exec>("buildRustBridge") {
    workingDir = rootProject.file("rust")
    commandLine(
        "cargo", "ndk", "-t", "arm64-v8a",
        "-o", "../app/src/main/jniLibs",
        "build", "--release", "--locked", "-p", "pixiv-bridge"
    )
}

tasks.named("preBuild") {
    dependsOn(buildRustBridge)
}
