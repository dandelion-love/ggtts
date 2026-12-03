// A one-screen benchmark that times a LiteRT model's signatures on a phone, on CPU (XNNPACK) or GPU (#584). Built only
// with -Pggtts.litertBench=true (see settings.gradle.kts); it is not part of a release. Run it with `adb shell am start`
// (see LiteRtBench.kt).
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "ggtts.litertbench"
    compileSdk = 35

    defaultConfig {
        applicationId = "ggtts.litertbench"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1"
        ndk { abiFilters += "arm64-v8a" }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        // LiteRT 2.4.1's Kotlin API was compiled by a newer Kotlin than this project's plugin (metadata 2.4 against
        // 2.0). This module calls only plain classes and methods from it, so the version check is skipped here alone.
        freeCompilerArgs.add("-Xskip-metadata-version-check")
    }
}

dependencies {
    // Google's LiteRT runtime and its GPU accelerator, pinned (Apache-2.0).
    implementation("com.google.ai.edge.litert:litert:2.4.1")
    implementation("com.google.ai.edge.litert:litert-gpu:2.4.1")
}
