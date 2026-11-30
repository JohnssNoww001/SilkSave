package com.snapsave.app.navigation

import androidx.compose.runtime.Composable
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import com.snapsave.app.ui.screens.BrowseScreen
import com.snapsave.app.ui.screens.DownloadsScreen
import com.snapsave.app.ui.screens.HomeScreen
import com.snapsave.app.ui.screens.SplashScreen
import com.snapsave.app.ui.screens.StatusScreen
import com.snapsave.app.ui.screens.VaultScreen
import com.snapsave.app.ui.screens.VideoToAudioScreen

sealed class Screen(val route: String) {
    data object Splash : Screen("splash")
    data object Home : Screen("home")
    data object Browse : Screen("browse")
    data object Status : Screen("status")
    data object Downloads : Screen("downloads")
    data object Vault : Screen("vault")
    data object VideoToAudio : Screen("video_to_audio")
}

@Composable
fun NavGraph(
    navController: NavHostController,
    sharedUrl: String? = null
) {
    NavHost(
        navController = navController,
        startDestination = Screen.Splash.route
    ) {
        composable(Screen.Splash.route) {
            SplashScreen(
                onSplashFinished = {
                    navController.navigate(Screen.Home.route) {
                        popUpTo(Screen.Splash.route) { inclusive = true }
                    }
                }
            )
        }

        composable(Screen.Home.route) {
            HomeScreen(
                sharedUrl = sharedUrl,
                onNavigateToVault = {
                    navController.navigate(Screen.Vault.route)
                },
                onNavigateToVideoToAudio = {
                    navController.navigate(Screen.VideoToAudio.route)
                }
            )
        }

        composable(Screen.Browse.route) {
            BrowseScreen()
        }

        composable(Screen.Status.route) {
            StatusScreen()
        }

        composable(Screen.Downloads.route) {
            DownloadsScreen(
                onNavigateToVault = {
                    navController.navigate(Screen.Vault.route)
                }
            )
        }

        composable(Screen.Vault.route) {
            VaultScreen(
                onNavigateBack = {
                    navController.popBackStack()
                }
            )
        }

        composable(Screen.VideoToAudio.route) {
            VideoToAudioScreen(
                onNavigateBack = {
                    navController.popBackStack()
                }
            )
        }
    }
}
