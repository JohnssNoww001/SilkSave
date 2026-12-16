package com.snapsave.app

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.fragment.app.FragmentActivity
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import com.snapsave.app.data.SettingsStore
import com.snapsave.app.navigation.Screen
import com.snapsave.app.navigation.SilkNavGraph
import com.snapsave.app.services.RustBridge
import com.snapsave.app.ui.components.AnimatedFolderIcon
import com.snapsave.app.ui.theme.LocalSilkPalette
import com.snapsave.app.ui.theme.SilkTheme

class MainActivity : FragmentActivity() {

    private var pendingIncomingUrls by mutableStateOf<List<String>>(emptyList())

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        pendingIncomingUrls = extractUrlsFromIntent(intent)

        setContent {
            val settings by SettingsStore.state.collectAsState()
            SilkTheme(theme = settings.theme, accentHex = settings.accentHex) {
                SilkRootShell(
                    incomingUrls = pendingIncomingUrls,
                    onIncomingConsumed = { pendingIncomingUrls = emptyList() }
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val extracted = extractUrlsFromIntent(intent)
        if (extracted.isNotEmpty()) {
            pendingIncomingUrls = extracted
        }
    }

    private fun extractUrlsFromIntent(intent: Intent?): List<String> {
        if (intent == null) return emptyList()
        val found = mutableListOf<String>()
        when (intent.action) {
            Intent.ACTION_SEND -> {
                intent.getStringExtra(Intent.EXTRA_TEXT)?.let { found.addAll(extractLinks(it)) }
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                intent.getStringArrayListExtra(Intent.EXTRA_TEXT)?.forEach { found.addAll(extractLinks(it)) }
                intent.getStringExtra(Intent.EXTRA_TEXT)?.let { found.addAll(extractLinks(it)) }
            }
            Intent.ACTION_VIEW -> {
                val data: Uri? = intent.data
                if (data?.scheme == "silksave") {
                    data.getQueryParameter("url")?.let { found.add(it) }
                }
            }
        }
        return found.distinct()
    }

    private fun extractLinks(text: String): List<String> {
        val regex = Regex("""https?://[^\s"'<>]+""")
        return regex.findAll(text).map { it.value.trimEnd('.', ',', ';', ')') }.toList()
    }
}

@Composable
private fun SilkRootShell(
    incomingUrls: List<String>,
    onIncomingConsumed: () -> Unit
) {
    val p = LocalSilkPalette.current
    val context = LocalContext.current
    val navController = rememberNavController()
    val backStack by navController.currentBackStackEntryAsState()
    val currentRoute = backStack?.destination?.route ?: Screen.Downloader.route

    val progressMap by RustBridge.progressFlow.collectAsState()
    val activeCount by remember {
        derivedStateOf {
            progressMap.values.count {
                it.status == "QUEUED" || it.status == "DOWNLOADING"
            }
        }
    }

    val notifLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { _ -> }

    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
            if (!granted) notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    // Navigate to Downloader automatically when external link arrives via Share / silksave://
    LaunchedEffect(incomingUrls) {
        if (incomingUrls.isNotEmpty() && currentRoute != Screen.Downloader.route) {
            navController.navigate(Screen.Downloader.route) {
                launchSingleTop = true
            }
        }
    }

    val isTopLevel = currentRoute in setOf(
        Screen.Downloader.route,
        Screen.Transfers.route,
        Screen.Studio.route,
        Screen.Vault.route
    )

    val rootBackground = if (p.isAurora) {
        Modifier.background(
            Brush.verticalGradient(
                listOf(p.primary.copy(alpha = 0.14f), p.bgBase, p.bgBase)
            )
        )
    } else {
        Modifier.background(p.bgBase)
    }

    Scaffold(
        modifier = Modifier
            .fillMaxSize()
            .then(rootBackground),
        containerColor = Color.Transparent,
        topBar = {
            if (isTopLevel) {
                SilkTopBar(
                    title = when (currentRoute) {
                        Screen.Transfers.route -> "Transfers & Library"
                        Screen.Studio.route -> "Media Studio"
                        Screen.Vault.route -> "Encrypted Vault"
                        else -> "SILK"
                    },
                    isBrand = currentRoute == Screen.Downloader.route,
                    onOpenSniffer = { navController.navigate(Screen.Sniffer.route) },
                    onOpenSettings = { navController.navigate(Screen.Settings.route) }
                )
            }
        },
        bottomBar = {
            if (isTopLevel) {
                SilkBottomBar(
                    currentRoute = currentRoute,
                    activeCount = activeCount,
                    onSelect = { route ->
                        if (route != currentRoute) {
                            navController.navigate(route) {
                                popUpTo(Screen.Downloader.route) { saveState = true }
                                launchSingleTop = true
                                restoreState = true
                            }
                        }
                    }
                )
            }
        }
    ) { innerPadding ->
        SilkNavGraph(
            navController = navController,
            incomingUrls = incomingUrls,
            onIncomingConsumed = onIncomingConsumed,
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
        )
    }
}

@Composable
private fun SilkTopBar(
    title: String,
    isBrand: Boolean,
    onOpenSniffer: () -> Unit,
    onOpenSettings: () -> Unit
) {
    val p = LocalSilkPalette.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(p.bgSurface)
            .windowInsetsPadding(WindowInsets.statusBars)
            .height(56.dp)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Box(
                modifier = Modifier
                    .size(30.dp)
                    .clip(RoundedCornerShape(9.dp))
                    .background(Brush.linearGradient(listOf(p.primary, p.green))),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = Icons.Rounded.Download,
                    contentDescription = null,
                    tint = Color.White,
                    modifier = Modifier.size(18.dp)
                )
            }
            Column {
                Text(
                    text = title,
                    fontSize = if (isBrand) 18.sp else 16.sp,
                    fontWeight = FontWeight.ExtraBold,
                    letterSpacing = if (isBrand) 2.sp else 0.sp,
                    color = p.textMain,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }

        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Row(
                modifier = Modifier
                    .clip(CircleShape)
                    .background(p.bgCard)
                    .border(1.dp, p.borderSubtle, CircleShape)
                    .clickable(onClick = onOpenSniffer)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                Icon(
                    imageVector = Icons.Rounded.Language,
                    contentDescription = "Sniffer",
                    tint = p.cyan,
                    modifier = Modifier.size(16.dp)
                )
                Text(
                    text = "Sniffer",
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Bold,
                    color = p.textMain
                )
            }

            IconButton(
                onClick = onOpenSettings,
                modifier = Modifier
                    .size(34.dp)
                    .clip(CircleShape)
                    .background(p.bgCard)
                    .border(1.dp, p.borderSubtle, CircleShape)
            ) {
                Icon(
                    imageVector = Icons.Rounded.Settings,
                    contentDescription = "Settings",
                    tint = p.textMuted,
                    modifier = Modifier.size(18.dp)
                )
            }
        }
    }
}

private data class NavTabItem(
    val route: String,
    val label: String,
    val icon: ImageVector? = null,
    val useAnimatedFolder: Boolean = false
)

@Composable
private fun SilkBottomBar(
    currentRoute: String,
    activeCount: Int,
    onSelect: (String) -> Unit
) {
    val p = LocalSilkPalette.current
    val items = remember {
        listOf(
            NavTabItem(Screen.Downloader.route, "Download", Icons.Rounded.Bolt),
            NavTabItem(Screen.Transfers.route, "Library", useAnimatedFolder = true),
            NavTabItem(Screen.Studio.route, "Studio", Icons.Rounded.AutoAwesome),
            NavTabItem(Screen.Vault.route, "Vault", Icons.Rounded.Lock)
        )
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(p.bgSurface)
            .border(1.dp, p.borderSubtle)
            .windowInsetsPadding(WindowInsets.navigationBars)
            .height(62.dp)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceEvenly
    ) {
        items.forEach { tab ->
            val selected = currentRoute == tab.route
            Column(
                modifier = Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(12.dp))
                    .background(if (selected) p.primary.copy(alpha = 0.14f) else Color.Transparent)
                    .clickable { onSelect(tab.route) }
                    .padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center
            ) {
                Box(contentAlignment = Alignment.TopEnd) {
                    if (tab.useAnimatedFolder) {
                        AnimatedFolderIcon(isOpen = selected, size = 22.dp)
                    } else if (tab.icon != null) {
                        Icon(
                            imageVector = tab.icon,
                            contentDescription = tab.label,
                            tint = if (selected) p.primary else p.textMuted,
                            modifier = Modifier.size(21.dp)
                        )
                    }
                    if (tab.route == Screen.Transfers.route && activeCount > 0) {
                        Box(
                            modifier = Modifier
                                .padding(start = 16.dp)
                                .size(15.dp)
                                .clip(CircleShape)
                                .background(p.cyan),
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                text = activeCount.coerceAtMost(9).toString(),
                                fontSize = 9.sp,
                                fontWeight = FontWeight.ExtraBold,
                                color = Color.White
                            )
                        }
                    }
                }
                Spacer(Modifier.height(3.dp))
                Text(
                    text = tab.label,
                    fontSize = 10.5.sp,
                    fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                    color = if (selected) p.textMain else p.textMuted,
                    maxLines = 1
                )
            }
        }
    }
}
