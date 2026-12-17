plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.ruddo.nextcloudalbumsync"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.ruddo.nextcloudalbumsync"
        minSdk = 24
        targetSdk = 35
        // Cargo.toml is the single source of truth for the version;
        // scripts/build-android.sh passes -PappVersion/-PappVersionCode
        // derived from it. The defaults keep plain ./gradlew builds working.
        versionCode = (findProperty("appVersionCode")?.toString() ?: "100").toInt()
        versionName = findProperty("appVersion")?.toString() ?: "0.2.0"
    }

    buildFeatures {
        compose = true
        // Exposes BuildConfig.VERSION_NAME (from versionName above), the
        // single source of truth for the app version string in code.
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }
}

// Built-in Kotlin: jvmTarget defaults to compileOptions.targetCompatibility (17).
dependencies {
    implementation(platform("androidx.compose:compose-bom:2025.10.00"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.9.3")

    // Networking + JSON for the Memories API client (Gson over org.json so
    // the client is unit-testable on the JVM, where Android's org.json is
    // stubbed out).
    implementation("com.squareup.okhttp3:okhttp:5.1.0")
    implementation("com.google.code.gson:gson:2.12.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.1")

    testImplementation("junit:junit:4.13.2")
    testImplementation("com.squareup.okhttp3:mockwebserver:5.1.0")
}
