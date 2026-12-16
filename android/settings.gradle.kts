// Gradle settings for the native Android app (Kotlin + Jetpack Compose).
// The Rust core stays at the repository root for the desktop builds; this
// directory is a self-contained Android Gradle project.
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

rootProject.name = "NextcloudAlbumSync"
include(":app")
