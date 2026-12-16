package com.snapsave.app.navigation

import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import com.snapsave.app.ui.screens.DownloaderScreen
import com.snapsave.app.ui.screens.SettingsScreen
import com.snapsave.app.ui.screens.SnifferScreen
import com.snapsave.app.ui.screens.StudioScreen
import com.snapsave.app.ui.screens.TransfersLibraryScreen
import com.snapsave.app.ui.screens.VaultScreen

sealed class Screen(val route: String, val title: String) {
    data object Downloader : Screen("downloader", "SILK Downloader")
    data object Transfers : Screen("transfers", "Transfers & Library")
    data object Studio : Screen("studio", "Media Studio")
    data object Vault : Screen("vault", "Encrypted Vault")
    data object Sniffer : Screen("sniffer", "Live Stream Sniffer")
    data object Settings : Screen("settings", "Settings")
}

@Composable
fun SilkNavGraph(
    navController: NavHostController,
    incomingUrls: List<String>,
    onIncomingConsumed: () -> Unit,
    modifier: Modifier = Modifier
) {
    NavHost(
        navController = navController,
        startDestination = Screen.Downloader.route,
        modifier = modifier,
        // Zero-overhead transitions keep navigation instant on 60Hz and low-RAM phones.
        enterTransition = { EnterTransition.None },
        exitTransition = { ExitTransition.None },
        popEnterTransition = { EnterTransition.None },
        popExitTransition = { ExitTransition.None }
    ) {
        composable(Screen.Downloader.route) {
            DownloaderScreen(
                incomingUrls = incomingUrls,
                onIncomingConsumed = onIncomingConsumed,
                onOpenSniffer = { navController.navigate(Screen.Sniffer.route) },
                onOpenVault = { navController.navigate(Screen.Vault.route) }
            )
        }
        composable(Screen.Transfers.route) {
            TransfersLibraryScreen(
                onReanalyzeUrl = { url ->
                    navController.navigate(Screen.Downloader.route) {
                        launchSingleTop = true
                    }
                    // Handled via shared callback if passed; simplified direct route.
                    DownloaderScreenHolder.pendingUrl = url
                }
            )
        }
        composable(Screen.Studio.route) {
            StudioScreen()
        }
        composable(Screen.Vault.route) {
            VaultScreen()
        }
        composable(Screen.Sniffer.route) {
            SnifferScreen(onBack = { navController.popBackStack() })
        }
        composable(Screen.Settings.route) {
            SettingsScreen(onBack = { navController.popBackStack() })
        }
    }
}

object DownloaderScreenHolder {
    @Volatile
    var pendingUrl: String? = null
}
