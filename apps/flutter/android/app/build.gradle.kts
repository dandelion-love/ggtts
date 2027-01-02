plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "dev.ggtts.ggtts_app"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        // TODO: Specify your own unique Application ID (https://developer.android.com/studio/build/application-id.html).
        applicationId = "dev.ggtts.ggtts_app"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    // The Kotlin binding (android/ggtts) and the shared Android system TTS engine (android/system), compiled from
    // their own sources: no copies, and no AAR whose jniLibs would add a second libggtts_ffi.so. The binding loads
    // the app's own libggtts_ffi.so, which tool/build_native.sh builds with the JNI entry points.
    val sharedAndroid = rootProject.projectDir.parentFile.parentFile.parentFile.resolve("android")
    sourceSets["main"].res.srcDir(sharedAndroid.resolve("launcher/res"))
    sourceSets["main"].java.srcDirs(
        sharedAndroid.resolve("ggtts/src/main/kotlin"),
        sharedAndroid.resolve("system/src/main/kotlin"),
    )

    testOptions.unitTests.all {
        it.systemProperty("ggtts.repoRoot", rootProject.projectDir.parentFile.parentFile.parentFile.absolutePath)
    }

    buildTypes {
        debug {
            if (System.getenv("GGTTS_ISOLATED_ANDROID_DIAGNOSTICS") == "1") {
                applicationIdSuffix = ".designprobe"
            }
            // The device UI flows (tool/device_flows.py) install as their own app, so a run never replaces or
            // uninstalls the installed app or its model folder.
            if (System.getenv("GGTTS_UI_FLOWS") == "1") {
                applicationIdSuffix = ".uiflows"
            }
            // A device check of one change installs as its own app the same way, under a suffix it names, such as
            // GGTTS_APPLICATION_ID_SUFFIX=.systts: the installed app, its data and its signing key are left alone.
            System.getenv("GGTTS_APPLICATION_ID_SUFFIX")?.takeIf { it.matches(Regex("\\.[a-z0-9]+")) }?.let {
                applicationIdSuffix = it
            }
        }
        release {
            // The binding's JNI entry points are named after ggtts.Native and its callback interface: keep them.
            proguardFiles(rootProject.projectDir.parentFile.parentFile.parentFile.resolve("android/ggtts/consumer-rules.pro"))
            proguardFiles("voice-encoder.pro")
            // Local and CI builds use a disposable signature. The isolated tag job
            // replaces it and pins the release certificate before checksumming (#1064).
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}


dependencies {
    // FileProvider, for sharing a saved read (ReadFiles). The plugins already bring this library into the app.
    implementation("androidx.core:core:1.13.1")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.16")
}
