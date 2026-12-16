package com.ruddo.nextcloudalbumsync.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable

/**
 * Material Design 3 theme that follows the system light/dark setting
 * (matching the `values` / `values-night` platform themes the window uses,
 * so the window background and the Compose content never disagree).
 */
@Composable
fun NextcloudAlbumSyncTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme(),
        content = content,
    )
}