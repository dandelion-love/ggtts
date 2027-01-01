// The smallest app that speaks with the ggtts AAR. Put the AAR at libs/ggtts.aar, or name it with -Pggtts.aar=<path>.
import java.util.zip.ZipFile

plugins {
    id("com.android.application") version "8.7.3"
    id("org.jetbrains.kotlin.android") version "2.0.21"
}

val aar = file(providers.gradleProperty("ggtts.aar").getOrElse("libs/ggtts.aar"))
if (!aar.isFile) {
    throw GradleException("no ggtts AAR at $aar: download it from a ggtts release, or pass -Pggtts.aar=<path>")
}
ZipFile(aar).use {
    if (it.getEntry("jni/arm64-v8a/libggtts_ffi.so") == null) {
        throw GradleException("$aar is not a ggtts AAR: it has no jni/arm64-v8a/libggtts_ffi.so")
    }
}

android {
    namespace = "ggtts.sample"
    compileSdk = 35
    // The launcher icon the ggtts apps share.
    sourceSets["main"].res.srcDir("../launcher/res")

    defaultConfig {
        applicationId = "ggtts.sample"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "1.0"
        ndk { abiFilters += "arm64-v8a" } // the one ABI in the AAR
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation(files(aar))
}
