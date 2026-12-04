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

// #756: the Qualcomm NPU (`--es accel npu`) needs LiteRT's Qualcomm dispatch and compiler plugin (Apache-2.0) and
// Qualcomm's QNN runtime, which is under Qualcomm's own AI Stack License (revocable, with an indemnity; object code may
// be redistributed only inside an application). Neither is fetched unless -Pggtts.litertNpu=true is given, so building
// the bench does not accept that licence for anyone who did not ask for the NPU.
val npu = providers.gradleProperty("ggtts.litertNpu").orNull == "true"

android {
    // The QNN libraries are opened from the app's native library directory, so they must be extracted to it.
    packaging { jniLibs { useLegacyPackaging = npu } }
    // Its own package, so it installs beside a CPU/GPU bench without replacing it or its files.
    if (npu) defaultConfig { applicationIdSuffix = ".npu" }
}

dependencies {
    // Google's LiteRT runtime and its GPU accelerator, pinned (Apache-2.0).
    implementation("com.google.ai.edge.litert:litert:2.4.1")
    implementation("com.google.ai.edge.litert:litert-gpu:2.4.1")
    if (npu) {
        // sha256 bcdb085afef54baea3624fa6effc98c0535a06aad97e969f7e87b25303e8599d as downloaded 2026-12-03 (Google Maven);
        // recorded, not verified by the build (this project has no Gradle dependency verification).
        implementation("com.google.ai.edge.litert:litert-npu-runtime-qualcomm:2.4.1")
        // sha256 02fb79bc70368e86a27c4d26f54cb030f51575f18ee1cc9bd5f2fdf195b30f6c as downloaded 2026-12-03 (Maven Central);
        // recorded, not verified by the build.
        implementation("com.qualcomm.qti:qnn-runtime:2.52.0")
    }
}
