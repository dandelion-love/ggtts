// The Android system text-to-speech engine, shared by every app that hosts it: which engine speaks which language,
// the saved voice, the one loaded engine an app shares with it, synthesis into the platform's callback, and the
// settings sample sentence. An app adds its own TextToSpeechService that resolves model files its way and calls
// SynthesisSession; the Flutter app's AppTtsService is the one host. No AndroidX: the binding in :ggtts is its only
// dependency.
plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "ggtts.system"
    compileSdk = 35

    defaultConfig {
        minSdk = 24
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

tasks.withType<Test>().configureEach {
    testLogging {
        events("failed")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    api(project(":ggtts"))
    testImplementation("junit:junit:4.13.2")
}
