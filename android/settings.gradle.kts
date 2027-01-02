// The Android build: the binding as an AAR (ggtts) and the library behind the system speech engine (system).
// scripts/android_build.sh runs it after building the native library, and checks what it made; see android/README.md.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "ggtts-android"
include(":ggtts", ":system")
// A LiteRT benchmark app for measuring the codec decoder on a phone (#584): built only when asked for with
// -Pggtts.litertBench=true, so the release build and CI never fetch LiteRT.
if (providers.gradleProperty("ggtts.litertBench").orNull == "true") {
    include(":litert-bench")
}
