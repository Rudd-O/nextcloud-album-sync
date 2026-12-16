// Root build file: declares the plugin versions used by the :app module.
plugins {
    id("com.android.application") version "9.0.0" apply false
    // AGP 9.0 has built-in Kotlin — no kotlin-android plugin. The Compose
    // compiler plugin is still required; declaring it at >= 2.2.10 makes
    // Gradle align its Kotlin Gradle plugin to that version (2.2.20 here,
    // which satisfies AGP 9.0's KGP >= 2.2.10 minimum).
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.20" apply false
}
