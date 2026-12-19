// The demo app: one screen that loads the model files the user picks and speaks one line with either engine, through
// the binding in :ggtts (built as an AAR). No model ships with it; see android/README.md. Its screen is built from
// AndroidX and Material Components (Material 3, views); the AAR and the binding stay free of dependencies.
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val recoveryTestBuild = providers.gradleProperty("ggtts.recoveryTest").orNull == "true"

android {
    namespace = "ggtts.demo"
    sourceSets["main"].res.srcDir(rootProject.file("launcher/res"))
    compileSdk = 35
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = if (recoveryTestBuild) "ggtts.demo.recovery" else "ggtts.demo"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "0.1"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        testApplicationId = if (recoveryTestBuild) "ggtts.demo.recovery.test" else "ggtts.demo.recoverytest"
        ndk { abiFilters += "arm64-v8a" }
    }

    // kotlinx-coroutines (which AndroidX brings) ships DebugProbesKt.bin for its debug agent; an app never uses it, and
    // the APK check refuses any .bin as a possible model file.
    packaging { resources { excludes += "DebugProbesKt.bin" } }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

// AboutTest reads the manifest to hold the screen's "no internet permission" sentence to it, and the screen's tests
// read MainActivity.kt's source. Declared as inputs so a change to either re-runs the tests instead of reusing an
// up-to-date result.
tasks.withType<Test>().configureEach {
    inputs.file("../../schemas/ggtts-options-1.schema.json").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.file("src/main/AndroidManifest.xml").withPathSensitivity(PathSensitivity.RELATIVE)
    // WordsTest and AboutTest read the string resources and the screen's source, which a code change alone would miss.
    inputs.dir("src/main/res/values").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.dir("src/main/res/values-zh-rHK").withPathSensitivity(PathSensitivity.RELATIVE)
    // IncomingTest reads MainActivity's onCreate to hold its re-creation guard to it (Launch.takesIntent), and
    // MediaControlsTest reads its showStatus and setBusy to hold the Pause button's refresh to them.
    inputs.file("src/main/kotlin/ggtts/demo/MainActivity.kt").withPathSensitivity(PathSensitivity.RELATIVE)
    // A failing test prints its whole message in the build log, so a CI failure can be read there (the HTML report
    // stays on the runner). FeedbackHostBrowserTest's message carries the browser driver's output.
    testLogging {
        events("failed")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        showStandardStreams = false
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation(project(":ggtts"))
    implementation(project(":system"))
    implementation("androidx.activity:activity:1.9.3")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("com.google.android.material:material:1.12.0")
    testImplementation("junit:junit:4.13.2")
    // Use the Android org.json on the host JVM instead of the SDK stub.
    testImplementation("com.vaadin.external.google:android-json:0.0.20131108.vaadin1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("junit:junit:4.13.2")
}
