package com.rc.android

import android.Manifest
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Build
import android.content.res.Configuration
import android.hardware.SensorManager
import android.os.Bundle
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.OrientationEventListener
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ExperimentalAnimationApi
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.updateTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.rc.android.input.ExternalMouseButtons
import com.rc.android.input.ExternalPointerMotionMeta
import com.rc.android.input.GameMouseCapture
import com.rc.android.input.KeyMapperAction
import com.rc.android.input.KeyboardShortcutConfig
import com.rc.android.input.PhysicalKeyboardMapper
import com.rc.android.input.TouchpadTransform
import com.rc.android.model.AppLayer
import com.rc.android.model.FullscreenOrientation
import com.rc.android.model.SessionPhase
import com.rc.android.model.ThemeMode
import com.rc.android.model.backLeavesAtOnce
import com.rc.android.state.RcViewModel
import com.rc.android.ui.CreateVirtualDisplayOverlay
import com.rc.android.ui.DevicesScreen
import com.rc.android.ui.FloatingGlass
import com.rc.android.ui.FullscreenScreen
import com.rc.android.ui.HubScreen
import com.rc.android.ui.QrScannerScreen
import com.rc.android.ui.ReleaseNotesOverlay
import com.rc.android.update.ReleaseNotesPayload
import com.rc.android.update.ReleaseNotesStore
import com.rc.android.ui.RcTheme
import com.rc.android.ui.RcThemeColors
import com.rc.android.ui.SettingsScreen
import com.rc.android.ui.liquidPress
import com.rc.android.ui.resolveRcStrings

class MainActivity : ComponentActivity() {
    private val vm: RcViewModel by viewModels()
    private val gameMouse by lazy { GameMouseCapture(vm) }
    private val physicalKeyboard = PhysicalKeyboardMapper()
    private var toggleFullscreenMenu: (() -> Unit)? = null
    private var isFullscreenMenuOpen: () -> Boolean = { false }
    private var rawTouchpadLastX = Float.NaN
    private var rawTouchpadLastY = Float.NaN
    private var localEscapeDownTime = -1L
    private var lostWindowFocus = false
    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    @OptIn(ExperimentalAnimationApi::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(
                android.graphics.Color.TRANSPARENT,
                android.graphics.Color.TRANSPARENT,
            ),
            navigationBarStyle = SystemBarStyle.auto(
                android.graphics.Color.TRANSPARENT,
                android.graphics.Color.TRANSPARENT,
            ),
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            }
        }
        vm.ensureInitialized(this)
        // The "正在控制 X" notification (its 断开 button) needs this on Android 13+.
        vm.askNotificationPermission = {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            ) {
                notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }

        setContent {
            val state by vm.ui.collectAsState()
            // Passed down as State and read only where shown, so 4 Hz updates skip this tree.
            val liveStats = vm.liveStats.collectAsState()
            val updater = remember { vm.updater(this@MainActivity) }
            val updatePhase by updater.phase.collectAsState()
            var settingsOpen by remember { mutableStateOf(false) }
            var qrScannerOpen by remember { mutableStateOf(false) }
            var openAddSheetTrigger by remember { mutableIntStateOf(0) }
            var postUpdateNotes by remember { mutableStateOf<ReleaseNotesPayload?>(null) }
            var manualReleaseNotes by remember { mutableStateOf<ReleaseNotesPayload?>(null) }
            val config = LocalConfiguration.current
            val systemDark = isSystemInDarkTheme()
            val isDark = when (state.themeMode) {
                ThemeMode.Light -> false
                ThemeMode.Dark -> true
                ThemeMode.System -> systemDark
            }
            val strings = remember(state.appLanguage, config) { resolveRcStrings(state.appLanguage) }
            LaunchedEffect(Unit) {
                postUpdateNotes = ReleaseNotesStore.pendingOnLaunch(
                    context = this@MainActivity,
                    currentVersion = updater.currentVersion,
                    currentCode = updater.currentCode,
                    isEn = strings.isEn,
                )
            }
            var fullscreenMenuOpen by remember { mutableStateOf(false) }
            DisposableEffect(Unit) {
                toggleFullscreenMenu = {
                    val next = !fullscreenMenuOpen
                    if (next) gameMouse.release()
                    fullscreenMenuOpen = next
                }
                isFullscreenMenuOpen = { fullscreenMenuOpen }
                onDispose {
                    toggleFullscreenMenu = null
                    isFullscreenMenuOpen = { false }
                }
            }
            var lastHubBackMs by remember { mutableLongStateOf(0L) }
            var prevLayer by remember { mutableStateOf(state.layer) }
            var hubInheritedLandscape by remember { mutableStateOf(false) }

            LaunchedEffect(state.layer, state.fullscreenOrientation) {
                val cameFromFullscreen = prevLayer == AppLayer.Fullscreen
                prevLayer = state.layer
                when (state.layer) {
                    AppLayer.Devices -> {
                        hubInheritedLandscape = false
                        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                    }
                    AppLayer.Hub -> {
                        val curLand = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
                        if (cameFromFullscreen &&
                            curLand &&
                            requestedOrientation == ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                        ) {
                            // Keep landscape when stepping out of Fullscreen so quick pit-stops in Hub
                            // stay aligned with how the user is holding the phone; upright listener below
                            // unlocks back to UNSPECIFIED once the phone is held vertically.
                            hubInheritedLandscape = true
                        } else {
                            hubInheritedLandscape = false
                            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                        }
                    }
                    AppLayer.Fullscreen -> {
                        hubInheritedLandscape = false
                        requestedOrientation = when (state.fullscreenOrientation) {
                            FullscreenOrientation.Landscape -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                            FullscreenOrientation.Portrait -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
                            FullscreenOrientation.Auto -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                        }
                    }
                }
            }

            // One-way upright auto-recovery: only active while Hub holds an inherited landscape lock.
            // Ignores flat/lying-down (ORIENTATION_UNKNOWN), pauses when backgrounded/locked, and
            // unlocks cleanly once the phone is held upright (±25°) for 350ms.
            DisposableEffect(hubInheritedLandscape, state.layer) {
                if (!hubInheritedLandscape || state.layer != AppLayer.Hub) {
                    onDispose { }
                } else {
                    var uprightSinceMs = 0L
                    val listener = object : OrientationEventListener(
                        this@MainActivity,
                        SensorManager.SENSOR_DELAY_UI,
                    ) {
                        override fun onOrientationChanged(orientation: Int) {
                            if (orientation == ORIENTATION_UNKNOWN) {
                                uprightSinceMs = 0L
                                return
                            }
                            val isUpright = orientation <= 25 || orientation >= 335
                            if (isUpright) {
                                val now = SystemClock.uptimeMillis()
                                if (uprightSinceMs == 0L) {
                                    uprightSinceMs = now
                                } else if (now - uprightSinceMs >= 350L) {
                                    hubInheritedLandscape = false
                                    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                                }
                            } else {
                                uprightSinceMs = 0L
                            }
                        }
                    }
                    val lifecycleObs = LifecycleEventObserver { _, event ->
                        when (event) {
                            Lifecycle.Event.ON_RESUME -> {
                                uprightSinceMs = 0L
                                if (hubInheritedLandscape && listener.canDetectOrientation()) {
                                    listener.enable()
                                }
                            }
                            Lifecycle.Event.ON_PAUSE -> {
                                uprightSinceMs = 0L
                                listener.disable()
                            }
                            else -> Unit
                        }
                    }
                    lifecycle.addObserver(lifecycleObs)
                    if (lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) && listener.canDetectOrientation()) {
                        listener.enable()
                    }
                    onDispose {
                        lifecycle.removeObserver(lifecycleObs)
                        listener.disable()
                    }
                }
            }

            LaunchedEffect(state.layer, state.sessionPhase, config.orientation, config.smallestScreenWidthDp, isDark, qrScannerOpen) {
                applySystemBars(state.layer, isDark || qrScannerOpen)
                if (state.layer != AppLayer.Fullscreen) {
                    fullscreenMenuOpen = false
                    physicalKeyboard.reset()
                }
                val liveSession = state.sessionPhase == SessionPhase.Connecting ||
                    state.sessionPhase == SessionPhase.WaitingConsent ||
                    state.sessionPhase == SessionPhase.Connected ||
                    state.sessionPhase == SessionPhase.Paused
                if (state.layer != AppLayer.Devices && liveSession) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }

            val videoRate = state.streamMeta.fps.takeIf { it > 0 } ?: state.quality.fpsPreset
            LaunchedEffect(state.layer, videoRate) {
                val disp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) display else null
                if (disp != null) {
                    val attrs = window.attributes
                    if (state.layer == AppLayer.Fullscreen && videoRate > 0) {
                        val cur = disp.mode
                        val sameRes = disp.supportedModes.filter {
                            it.physicalWidth == cur.physicalWidth && it.physicalHeight == cur.physicalHeight
                        }
                        val targetMode = sameRes.filter {
                            val multiple = kotlin.math.round(it.refreshRate / videoRate)
                            multiple >= 1f && kotlin.math.abs(it.refreshRate - multiple * videoRate) <= 1f
                        }.minByOrNull { it.refreshRate }
                            ?: sameRes.filter { it.refreshRate >= videoRate - 1f }.minByOrNull { it.refreshRate }
                            ?: sameRes.maxByOrNull { it.refreshRate }
                        if (targetMode != null) {
                            var changed = false
                            if (attrs.preferredDisplayModeId != targetMode.modeId) {
                                attrs.preferredDisplayModeId = targetMode.modeId
                                changed = true
                            }
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                                attrs.preferredRefreshRate != targetMode.refreshRate
                            ) {
                                attrs.preferredRefreshRate = targetMode.refreshRate
                                changed = true
                            }
                            if (changed) {
                                runCatching { window.attributes = attrs }
                            }
                        }
                    } else if (attrs.preferredDisplayModeId != 0 ||
                        (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && attrs.preferredRefreshRate != 0f)
                    ) {
                        attrs.preferredDisplayModeId = 0
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                            attrs.preferredRefreshRate = 0f
                        }
                        runCatching { window.attributes = attrs }
                    }
                }
            }

            val uploadFilesLauncher = rememberLauncherForActivityResult(
                contract = ActivityResultContracts.OpenMultipleDocuments(),
            ) { uris ->
                if (uris.isNotEmpty()) {
                    vm.pushStagedFilesToHost(uris)
                }
            }

            DisposableEffect(Unit) {
                val cm = getSystemService(CLIPBOARD_SERVICE) as? android.content.ClipboardManager
                val listener = android.content.ClipboardManager.OnPrimaryClipChangedListener {
                    val current = vm.ui.value
                    if (!current.clipboardSyncEnabled || current.sessionPhase != com.rc.android.model.SessionPhase.Connected ||
                        !hasWindowFocus()
                    ) return@OnPrimaryClipChangedListener
                    val clip = cm?.primaryClip ?: return@OnPrimaryClipChangedListener
                    if (clip.itemCount > 0) {
                        val txt = clip.getItemAt(0)?.text?.toString().orEmpty()
                        if (txt.isNotEmpty()) {
                            vm.syncLocalClipboardToHost(txt)
                        }
                    }
                }
                cm?.addPrimaryClipChangedListener(listener)
                onDispose { cm?.removePrimaryClipChangedListener(listener) }
            }

            LaunchedEffect(state.layer, state.streamingHdr) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    val wantColorMode = if (state.layer == AppLayer.Fullscreen && state.streamingHdr) {
                        ActivityInfo.COLOR_MODE_HDR
                    } else {
                        ActivityInfo.COLOR_MODE_DEFAULT
                    }
                    if (window.colorMode != wantColorMode) {
                        runCatching { window.colorMode = wantColorMode }
                    }
                }
            }

            BackHandler(enabled = state.layer != AppLayer.Devices) {
                when (state.layer) {
                    AppLayer.Fullscreen -> {
                        if (fullscreenMenuOpen) {
                            fullscreenMenuOpen = false
                        } else {
                            vm.returnToHub()
                        }
                    }
                    AppLayer.Hub -> {
                        val now = System.currentTimeMillis()
                        if (state.sessionPhase.backLeavesAtOnce()) {
                            lastHubBackMs = 0L
                            vm.disconnectAndReturnToDevices()
                        } else if (now - lastHubBackMs <= 2_500L) {
                            lastHubBackMs = 0L
                            vm.disconnectAndReturnToDevices()
                        } else {
                            lastHubBackMs = now
                            vm.showToast(strings.toastBackAgain)
                        }
                    }
                    AppLayer.Devices -> {}
                }
            }

            val activeReleaseNotes = manualReleaseNotes
                ?: postUpdateNotes?.takeIf { state.layer == AppLayer.Devices && !settingsOpen && !qrScannerOpen }

            BackHandler(enabled = activeReleaseNotes != null) {
                if (manualReleaseNotes != null) {
                    manualReleaseNotes = null
                } else {
                    ReleaseNotesStore.markSeen(this@MainActivity, updater.currentCode)
                    postUpdateNotes = null
                }
            }

            BackHandler(enabled = settingsOpen && state.layer == AppLayer.Devices) {
                settingsOpen = false
            }

            BackHandler(enabled = state.createDisplayOpen) {
                vm.dismissCreateVirtualDisplay()
            }

            RcTheme(darkTheme = isDark, strings = strings) {
                val c = RcThemeColors.current
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(c.bg),
                ) {
                    AnimatedContent(
                        targetState = state.layer,
                        transitionSpec = {
                            val forward = targetState.ordinal > initialState.ordinal
                            val enter = fadeIn(tween(190)) + scaleIn(
                                initialScale = if (forward) 0.968f else 1.022f,
                                animationSpec = spring(
                                    dampingRatio = Spring.DampingRatioNoBouncy,
                                    stiffness = Spring.StiffnessMediumLow,
                                ),
                            )
                            val exit = fadeOut(tween(145)) + scaleOut(
                                targetScale = if (forward) 1.022f else 0.972f,
                                animationSpec = tween(145),
                            )
                            enter togetherWith exit
                        },
                        label = "layerTransition",
                    ) { layer ->
                        when (layer) {
                            AppLayer.Devices -> Box(Modifier.fillMaxSize()) {
                                val settingsTransition = updateTransition(settingsOpen, label = "settingsVis")
                                val qrTransition = updateTransition(qrScannerOpen, label = "qrVis")
                                val devicesAnimationsActive =
                                    !(settingsTransition.currentState && settingsTransition.targetState) &&
                                        !(qrTransition.currentState && qrTransition.targetState)
                                DevicesScreen(
                                    state = state,
                                    onOpenSettings = { settingsOpen = true },
                                    onRefreshScan = { vm.triggerScan(this@MainActivity) },
                                    onToggleOrientation = { toggleOrientation() },
                                    onPasteCode = { vm.pasteCode(it) },
                                    onClearPasteFeedback = { vm.clearPasteFeedback() },
                                    onOpenScanner = { qrScannerOpen = true },
                                    openAddSheetTrigger = openAddSheetTrigger,
                                    animationsActive = devicesAnimationsActive,
                                    onSelectDevice = { dev ->
                                        val (w, h) = currentScreenPixels()
                                        vm.connectToDevice(dev, w, h, currentScreenHz())
                                    },
                                    onConnectExtendedDisplay = { dev ->
                                        val (w, h) = currentScreenPixels()
                                        vm.connectAsExtendedDisplay(dev, w, h, currentScreenHz())
                                    },
                                    onRememberDevice = { vm.rememberDevice(it.id) },
                                    onAgreeRemember = { vm.agreeRemember(it.id) },
                                    onRefuseRemember = { vm.refuseRemember(it.id) },
                                    onCancelRemember = { vm.cancelRemember(it.id) },
                                    onForgetDevice = { vm.forgetDevice(it.id) },
                                    onRenameDevice = { dev, alias -> vm.renameDevice(dev.id, alias) },
                                    onRetryDevice = {
                                        vm.retryDevice(it.id)
                                        vm.showToast(strings.toastRechecking)
                                    },
                                    onUpdateWindows = vm::updateWindows,
                                    onWakeDevice = { vm.wakeDevice(it) },
                                )
                                settingsTransition.AnimatedVisibility(
                                    visible = { it },
                                    enter = fadeIn(tween(180)) + slideInHorizontally(tween(240)) { it / 3 },
                                    exit = fadeOut(tween(150)) + slideOutHorizontally(tween(200)) { it / 3 },
                                ) {
                                    SettingsScreen(
                                        localDeviceId = state.localDeviceId,
                                        customName = state.customName,
                                        modelName = state.modelName,
                                        maxNameLen = RcViewModel.MAX_NAME_LEN,
                                        onSetName = { vm.setDeviceName(it) },
                                        themeMode = state.themeMode,
                                        onSetThemeMode = { vm.setThemeMode(it) },
                                        appLanguage = state.appLanguage,
                                        onSetAppLanguage = { vm.setAppLanguage(it) },
                                        ownRelays = state.ownRelays,
                                        onSetPrimaryRelay = { vm.setPrimaryRelay(it) },
                                        networkCheck = state.networkCheck,
                                        onRunNetworkCheck = { vm.runNetworkCheck(this@MainActivity, updater.currentVersion) },
                                        onCopyNetworkReport = { vm.copyNetworkReport(this@MainActivity) },
                                        version = updater.currentVersion,
                                        update = updatePhase,
                                        onCheckUpdate = { updater.check() },
                                        onUpdateNow = { updater.update() },
                                        onCancelUpdate = { updater.cancel() },
                                        onRetryUpdate = { updater.retry() },
                                        onInstall = { updater.install() },
                                        onOpenReleaseNotes = {
                                            manualReleaseNotes = ReleaseNotesStore.currentNotes(
                                                context = this@MainActivity,
                                                currentVersion = updater.currentVersion,
                                                currentCode = updater.currentCode,
                                                isEn = strings.isEn,
                                            )
                                        },
                                        onBack = { settingsOpen = false },
                                    )
                                }
                                qrTransition.AnimatedVisibility(
                                    visible = { it },
                                    enter = fadeIn(tween(200)),
                                    exit = fadeOut(tween(160)),
                                ) {
                                    QrScannerScreen(
                                        onDecodedCode = { code ->
                                            qrScannerOpen = false
                                            vm.pasteCode(code, showToastResult = true)
                                        },
                                        onSwitchToPaste = {
                                            qrScannerOpen = false
                                            openAddSheetTrigger += 1
                                        },
                                        onClose = { qrScannerOpen = false },
                                    )
                                }
                            }

                            AppLayer.Hub -> {
                                HubScreen(
                                    state = state,
                                    liveStats = liveStats,
                                    onBackToDevices = { vm.disconnectAndReturnToDevices() },
                                    onEnterFullscreen = { vm.enterFullscreen() },
                                    onFocusWindow = { vm.focusWindow(it) },
                                    onMoveWindowToMonitor = { win, mon -> vm.moveWindowToMonitor(win, mon) },
                                    onSelectMonitor = { vm.selectMonitor(it) },
                                    onOpenCreateVirtualDisplay = {
                                        val (w, h) = currentScreenPixels()
                                        vm.refreshPhoneDisplaySpec(w, h, currentScreenHz())
                                        vm.openCreateVirtualDisplay(forNoDisplay = false)
                                    },
                                    onCloseVirtualDisplay = { vm.closeVirtualDisplay(it) },
                                    onInstallVirtualDisplayDriver = { vm.installVirtualDisplayDriver() },
                                    onReconnect = {
                                        val (w, h) = currentScreenPixels()
                                        vm.reconnectActive(w, h, currentScreenHz())
                                    },
                                    onToggleOrientation = {
                                        hubInheritedLandscape = false
                                        toggleOrientation()
                                    },
                                    onSurfaceReady = { vm.attachSurface(AppLayer.Hub, it) },
                                    onSurfaceDestroyed = { vm.detachSurface(AppLayer.Hub, it) },
                                )
                            }

                            AppLayer.Fullscreen -> {
                                val hostCursor = vm.hostCursor.collectAsState()
                                FullscreenScreen(
                                    state = state,
                                    liveStats = liveStats,
                                    hostCursor = hostCursor,
                                    menuExpanded = fullscreenMenuOpen,
                                    onMenuExpandedChange = {
                                        if (it) gameMouse.release()
                                        fullscreenMenuOpen = it
                                    },
                                    onReturnToHub = { vm.returnToHub() },
                                    onDisconnect = { vm.disconnectAndReturnToDevices() },
                                    onToggleOrientation = { toggleOrientation() },
                                    onSetTouchMode = { vm.setTouchMode(it) },
                                    onNativeMultiTouchChange = vm::setNativeMultiTouch,
                                    onTouchFrame = vm::sendTouchFrame,
                                    onUpdateQuality = { vm.setQuality(it) },
                                    onToggleAudioEnabled = { vm.toggleAudioEnabled() },
                                    onSetAudioVolume = { vol, commit -> vm.setAudioVolume(vol, commit) },
                                    onToggleHostAudioMute = { vm.toggleHostAudioMute() },
                                    onSetHostAudioVolume = { vol, commit -> vm.setHostAudioVolume(vol, commit) },
                                    onSetAudioLossless = { vm.setAudioLossless(it) },
                                    onSetAudioChannels = { vm.setAudioChannels(it) },
                                    onSelectMonitor = { vm.selectMonitor(it) },
                                    onCreateFollowVirtualDisplay = {
                                        val (w, h) = currentScreenPixels()
                                        vm.createFollowVirtualDisplay(w, h, currentScreenHz())
                                    },
                                    onToggleExtendedDisplay = {
                                        val (w, h) = currentScreenPixels()
                                        vm.toggleExtendedDisplayMode(w, h, currentScreenHz())
                                    },
                                    onSetExtendedDisplayEdge = { vm.setExtendedDisplayEdge(it) },
                                    onSetTouchpadRotation = { vm.setTouchpadRotation(it) },
                                    onSetNaturalScroll = { vm.setNaturalScroll(it) },
                                    onSetTouchpadSensitivity = { vm.setTouchpadSensitivity(it) },
                                    onSetTouchpadScrollSpeed = { vm.setTouchpadScrollSpeed(it) },
                                    onSetLowLatencyAudio = { vm.setLowLatencyAudio(it) },
                                    onSetClipboardSyncEnabled = { vm.setClipboardSyncEnabled(it) },
                                    onSyncClipboardNow = {
                                        val cm = getSystemService(CLIPBOARD_SERVICE) as? android.content.ClipboardManager
                                        val txt = cm?.primaryClip?.takeIf { it.itemCount > 0 }
                                            ?.getItemAt(0)?.text?.toString().orEmpty()
                                        if (txt.isNotEmpty()) {
                                            vm.syncLocalClipboardToHost(txt, force = true)
                                            vm.showToast(if (strings.isEn) "Clipboard sent" else "已同步剪贴板文本到电脑")
                                        } else {
                                            vm.showToast(if (strings.isEn) "Clipboard is empty" else "本机剪贴板暂无文本")
                                        }
                                    },
                                    onDownloadClipboardFile = { vm.downloadClipboardFile(it) },
                                    onPickFilesToUpload = { uploadFilesLauncher.launch(arrayOf("*/*")) },
                                    onSetShowScrollWheel = { vm.setShowScrollWheel(it) },
                                    onSetMoonlightShortcuts = { vm.setMoonlightShortcuts(it) },
                                    onSetWinKeyRemap = { vm.setWinKeyRemap(it) },
                                    onOpenCreateVirtualDisplay = {
                                        val (w, h) = currentScreenPixels()
                                        vm.refreshPhoneDisplaySpec(w, h, currentScreenHz())
                                        vm.openCreateVirtualDisplay(forNoDisplay = false)
                                    },
                                    onCloseVirtualDisplay = { vm.closeVirtualDisplay(it) },
                                    onSetMonitorDpi = vm::setMonitorDpi,
                                    onToggleRememberMonitorDpi = vm::toggleRememberMonitorDpi,
                                    onInstallVirtualDisplayDriver = { vm.installVirtualDisplayDriver() },
                                    onTogglePrivacyScreen = { vm.togglePrivacyScreen() },
                                    onToggleAutoPrivacy = { vm.toggleAutoPrivacy() },
                                    onToggleLockOnDisconnect = { vm.toggleLockOnDisconnect() },
                                    onMouseMove = { x, y -> vm.sendMouseMove(x, y) },
                                    onMouseButton = { b, d -> vm.sendMouseButton(b, d) },
                                    externalMouseState = vm.externalMouseState,
                                    gameMouse = gameMouse,
                                    onPen = { phase, x, y, p, tx, ty, fl -> vm.sendPen(phase, x, y, p, tx, ty, fl) },
                                    onWheel = { d, h -> vm.sendWheel(d, h) },
                                    onSendText = { vm.sendText(it) },
                                    onSendKey = { scan, down -> vm.sendKey(scan, down) },
                                    onTapKey = { vm.tapKey(it) },
                                    onTapChord = { m, k -> vm.tapChord(m, k) },
                                    onShowToast = { vm.showToast(it) },
                                    onToggleVirtualGamepad = { vm.setVirtualGamepadOpen(it) },
                                    onVirtualGamepadState = { b, lt, rt, lx, ly, rx, ry ->
                                        vm.updateVirtualGamepad(b, lt, rt, lx, ly, rx, ry)
                                    },
                                    onInstallGamepadDriver = { vm.installGamepadDriver() },
                                    onDismissGamepadDriverBanner = { vm.dismissGamepadDriverBanner() },
                                    onSurfaceReady = { vm.attachSurface(AppLayer.Fullscreen, it) },
                                    onSurfaceDestroyed = { vm.detachSurface(AppLayer.Fullscreen, it) },
                                )
                            }
                        }
                    }

                    val incomingAsk = if (state.layer != AppLayer.Devices) {
                        state.devices.firstOrNull { it.ask == "in" }
                    } else {
                        null
                    }
                    AnimatedVisibility(
                        visible = incomingAsk != null,
                        enter = fadeIn(tween(180)) + slideInVertically(initialOffsetY = { -it / 2 }),
                        exit = fadeOut(tween(150)) + slideOutVertically(targetOffsetY = { -it / 2 }),
                        modifier = Modifier
                            .align(Alignment.TopCenter)
                            .statusBarsPadding()
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                    ) {
                        val req = incomingAsk
                        if (req != null) {
                            val isFull = state.layer == AppLayer.Fullscreen
                            FloatingGlass(
                                cornerRadius = 22.dp,
                                darkOverlay = isFull,
                                elevation = 14.dp,
                                modifier = Modifier.widthIn(max = 420.dp),
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(start = 15.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    androidx.compose.foundation.layout.Column(modifier = Modifier.weight(1f)) {
                                        Text(
                                            text = strings.incomingAskTitle(req.name),
                                            color = if (isFull) Color.White else c.label,
                                            fontSize = 13.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        Text(
                                            text = strings.incomingAskSubtitle,
                                            color = if (isFull) Color(0xA8EBEBF5) else c.label2,
                                            fontSize = 11.5.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    Box(
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(999.dp))
                                            .background(if (isFull) Color(0x24FFFFFF) else c.bgField)
                                            .liquidPress(pressedScale = 0.94f) { vm.refuseRemember(req.id) }
                                            .padding(horizontal = 11.dp, vertical = 6.dp),
                                    ) {
                                        Text(
                                            text = strings.btnRefuse,
                                            color = if (isFull) Color.White else c.label,
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.SemiBold,
                                        )
                                    }
                                    Box(
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(999.dp))
                                            .background(if (isFull) Color(0xFFF5F5F7) else c.accent)
                                            .liquidPress(pressedScale = 0.94f) { vm.agreeRemember(req.id) }
                                            .padding(horizontal = 11.dp, vertical = 6.dp),
                                    ) {
                                        Text(
                                            text = strings.btnAgree,
                                            color = if (isFull) Color(0xFF141519) else c.onPrimary,
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.SemiBold,
                                        )
                                    }
                                }
                            }
                        }
                    }

                    CreateVirtualDisplayOverlay(
                        visible = state.createDisplayOpen && state.layer != AppLayer.Devices,
                        forNoDisplay = state.createDisplayForNoDisplay,
                        vdriverStatus = state.vdriverStatus,
                        vdriverError = state.vdriverError,
                        virtualCount = state.monitors.count { it.isVirtual },
                        phoneSpec = state.phoneSpec,
                        pref = state.vdisplayPref,
                        onDismiss = { vm.dismissCreateVirtualDisplay() },
                        onInstallDriver = { vm.installVirtualDisplayDriver() },
                        onCreate = { autoMode, w, h, hz ->
                            vm.createVirtualDisplay(autoMode, w, h, hz)
                        },
                    )

                    ReleaseNotesOverlay(
                        payload = activeReleaseNotes,
                        onDismiss = {
                            if (manualReleaseNotes != null) {
                                manualReleaseNotes = null
                            } else {
                                ReleaseNotesStore.markSeen(this@MainActivity, updater.currentCode)
                                postUpdateNotes = null
                            }
                        },
                    )

                    // Floating Liquid Glass Toast
                    AnimatedVisibility(
                        visible = state.toastMessage != null,
                        enter = fadeIn(tween(160)) + slideInVertically(
                            initialOffsetY = { it / 2 },
                            animationSpec = spring(
                                dampingRatio = Spring.DampingRatioNoBouncy,
                                stiffness = Spring.StiffnessMedium,
                            ),
                        ),
                        exit = fadeOut(tween(140)) + slideOutVertically(targetOffsetY = { it / 2 }),
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .navigationBarsPadding()
                            .padding(bottom = 26.dp),
                    ) {
                        FloatingGlass(
                            cornerRadius = 999.dp,
                            darkOverlay = false,
                            elevation = 10.dp,
                        ) {
                            Text(
                                text = state.toastMessage.orEmpty(),
                                color = c.label,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp),
                            )
                        }
                    }
                }
            }
        }
        // Android broadcasts capture changes down the View tree. The observer never receives
        // focus or input, and remains present to release a late grant after leaving Fullscreen.
        addContentView(object : View(this@MainActivity) {
            override fun onPointerCaptureChange(hasCapture: Boolean) {
                gameMouse.onCaptureChanged(hasCapture, this)
            }
        }, ViewGroup.LayoutParams(0, 0))
    }

    private fun isNightMode(): Boolean =
        (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

    private fun isEffectiveDark(): Boolean = when (vm.ui.value.themeMode) {
        ThemeMode.Light -> false
        ThemeMode.Dark -> true
        ThemeMode.System -> isNightMode()
    }

    override fun onResume() {
        super.onResume()
        // Also scans the LAN; computers waiting out a redial backoff are tried now.
        vm.onForeground(this)
        vm.updater(this).onResume()
        applySystemBars(vm.ui.value.layer, isEffectiveDark())
    }

    override fun onPause() {
        physicalKeyboard.reset()
        rawTouchpadLastX = Float.NaN
        rawTouchpadLastY = Float.NaN
        gameMouse.releaseByUser()
        super.onPause()
        if (!isChangingConfigurations) vm.onGamepadPause()
    }

    override fun onStop() {
        super.onStop()
        // Left the screen or the screen went off (not a rotation): the computer
        // pauses the picture, and after 3 minutes the session ends.
        if (!isChangingConfigurations) vm.onBackground()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            // Don't acquire from an old (or background-delivered) host hint just by alt-tabbing back.
            if (lostWindowFocus) gameMouse.releaseByUser()
            lostWindowFocus = false
            applySystemBars(vm.ui.value.layer, isEffectiveDark())
        } else {
            lostWindowFocus = true
            physicalKeyboard.reset()
            rawTouchpadLastX = Float.NaN
            rawTouchpadLastY = Float.NaN
            gameMouse.releaseByUser()
            vm.releaseAllInput()
        }
    }

    override fun onPointerCaptureChanged(hasCapture: Boolean) {
        gameMouse.onCaptureChanged(hasCapture, window.decorView)
    }

    private fun buildMotionMeta(ev: MotionEvent): ExternalPointerMotionMeta {
        val isExt = TouchpadTransform.isExternalPointerEvent(ev)
        if (!isExt) {
            return ExternalPointerMotionMeta(
                isExternalPointer = false,
                actionMasked = ev.actionMasked,
                eventTimeMs = ev.eventTime,
            )
        }
        val cls = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) ev.classification else 0
        val isTwoFingerSwipe = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE &&
            cls == MotionEvent.CLASSIFICATION_TWO_FINGER_SWIPE
        val isPinch = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE &&
            cls == MotionEvent.CLASSIFICATION_PINCH
        val scrollX = if (isTwoFingerSwipe && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            ev.getAxisValue(MotionEvent.AXIS_GESTURE_SCROLL_X_DISTANCE)
        } else {
            0f
        }
        val scrollY = if (isTwoFingerSwipe && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            ev.getAxisValue(MotionEvent.AXIS_GESTURE_SCROLL_Y_DISTANCE)
        } else {
            0f
        }
        val pinchScale = if (isPinch && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            ev.getAxisValue(MotionEvent.AXIS_GESTURE_PINCH_SCALE_FACTOR)
        } else {
            1f
        }
        return ExternalPointerMotionMeta(
            isExternalPointer = true,
            isRawTouchpad = TouchpadTransform.isRawTouchpadEvent(ev),
            isTwoFingerSwipe = isTwoFingerSwipe,
            isPinch = isPinch,
            rawButtonMask = ev.buttonState,
            gestureScrollX = scrollX,
            gestureScrollY = scrollY,
            pinchScaleFactor = pinchScale,
            actionMasked = ev.actionMasked,
            eventTimeMs = ev.eventTime,
        )
    }

    private fun handleRawTouchpadMotion(ev: MotionEvent): Boolean {
        val st = vm.ui.value
        if (st.layer != AppLayer.Fullscreen || isFullscreenMenuOpen() || gameMouse.granted) return false
        val rot = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            display?.rotation ?: android.view.Surface.ROTATION_0
        } else {
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay?.rotation ?: android.view.Surface.ROTATION_0
        }
        val (w, h) = currentScreenPixels()
        val portraitNatural = TouchpadTransform.isPortraitNaturalDisplay(rot, w, h)
        val rotDeg = TouchpadTransform.resolveCapturedRotationDegrees(st.touchpadRotation, rot, portraitNatural)
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                rawTouchpadLastX = ev.x
                rawTouchpadLastY = ev.y
                val buttons = ExternalMouseButtons.fromAndroidMask(ev.buttonState)
                if (buttons.isNotEmpty()) {
                    vm.externalMouseState.onPress(buttons, ev.eventTime, vm::sendMouseButton)
                }
                return true
            }
            MotionEvent.ACTION_MOVE, MotionEvent.ACTION_HOVER_MOVE -> {
                val curX = ev.x
                val curY = ev.y
                if (!rawTouchpadLastX.isNaN() && !rawTouchpadLastY.isNaN()) {
                    val (rx, ry) = TouchpadTransform.rotateDelta(curX - rawTouchpadLastX, curY - rawTouchpadLastY, rotDeg)
                    val st = vm.ui.value
                    val dx = kotlin.math.round(rx * st.touchpadSensitivity).toInt()
                    val dy = kotlin.math.round(ry * st.touchpadSensitivity).toInt()
                    if (dx != 0 || dy != 0) vm.sendMouseDelta(dx, dy)
                }
                rawTouchpadLastX = curX
                rawTouchpadLastY = curY
                val buttons = ExternalMouseButtons.fromAndroidMask(ev.buttonState)
                vm.externalMouseState.onMove(buttons.isNotEmpty(), buttons, ev.eventTime, vm::sendMouseButton)
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                rawTouchpadLastX = Float.NaN
                rawTouchpadLastY = Float.NaN
                val buttons = ExternalMouseButtons.fromAndroidMask(ev.buttonState)
                vm.externalMouseState.onRelease(buttons.isNotEmpty(), buttons, ev.eventTime, vm::sendMouseButton)
                return true
            }
        }
        return false
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        val meta = buildMotionMeta(ev)
        vm.externalMouseState.updateMotionMeta(meta)
        if (meta.isRawTouchpad && handleRawTouchpadMotion(ev)) {
            return true
        }
        return super.dispatchTouchEvent(ev)
    }

    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        val meta = buildMotionMeta(ev)
        vm.externalMouseState.updateMotionMeta(meta)
        if (vm.handleGamepadMotionEvent(ev)) {
            return true
        }
        if (meta.isRawTouchpad && handleRawTouchpadMotion(ev)) {
            return true
        }
        if (vm.ui.value.layer == AppLayer.Fullscreen && TouchpadTransform.isExternalPointerEvent(ev)) {
            when (ev.actionMasked) {
                MotionEvent.ACTION_SCROLL -> {
                    val st = vm.ui.value
                    val rotDeg = TouchpadTransform.resolveUncapturedRotationDegrees(st.touchpadRotation)
                    val rawH = ev.getAxisValue(MotionEvent.AXIS_HSCROLL)
                    val rawV = ev.getAxisValue(MotionEvent.AXIS_VSCROLL)
                    val (sh, sv) = TouchpadTransform.transformScroll(rawH, rawV, rotDeg, st.naturalScroll)
                    val v = (sv * 120f * st.touchpadScrollSpeed).toInt()
                    val h = (sh * 120f * st.touchpadScrollSpeed).toInt()
                    if (v != 0) vm.sendWheel(v, horizontal = false)
                    if (h != 0) vm.sendWheel(h, horizontal = true)
                    return true
                }
                MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                    val btn = ev.actionButton
                    val now = SystemClock.uptimeMillis()
                    val isPress = ev.actionMasked == MotionEvent.ACTION_BUTTON_PRESS
                    if (btn == MotionEvent.BUTTON_SECONDARY || btn == MotionEvent.BUTTON_BACK) {
                        vm.recordMouseSecondaryOrBackMotion(now)
                    } else if (btn == MotionEvent.BUTTON_FORWARD) {
                        vm.recordMouseForwardMotion(now)
                    }
                    val handled = super.dispatchGenericMotionEvent(ev)
                    val isNonPrimary = btn == MotionEvent.BUTTON_SECONDARY ||
                        btn == MotionEvent.BUTTON_TERTIARY ||
                        btn == MotionEvent.BUTTON_BACK ||
                        btn == MotionEvent.BUTTON_FORWARD
                    // AndroidComposeView.dispatchGenericMotionEvent does not deliver ACTION_BUTTON_PRESS/RELEASE
                    // to pointerInput; sync idempotently here so button-only right/middle/side clicks always
                    // reach Windows without duplicating ACTION_DOWN/UP clicks.
                    if (!isFullscreenMenuOpen() && !gameMouse.granted &&
                        (isNonPrimary || vm.externalMouseState.currentHeldButtons().isNotEmpty())
                    ) {
                        vm.externalMouseState.syncActionButton(
                            actionButtonMask = btn,
                            pressed = isPress,
                            fullButtonMask = ev.buttonState,
                            nowMs = now,
                            sendMouseButton = vm::sendMouseButton,
                        )
                    }
                    // Always consume non-primary mouse buttons in Fullscreen so ViewRootImpl
                    // never falls back to synthesizing KEYCODE_BACK (which would exit Fullscreen).
                    if (isNonPrimary) {
                        return true
                    }
                    return handled
                }
            }
        }
        return super.dispatchGenericMotionEvent(ev)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_ESCAPE && (gameMouse.armed || event.downTime == localEscapeDownTime)) {
            localEscapeDownTime = if (event.action == KeyEvent.ACTION_UP) -1L else event.downTime
            gameMouse.releaseByUser()
            return true
        }
        if (vm.handleGamepadKeyEvent(event)) {
            return true
        }
        if (
            vm.ui.value.layer == AppLayer.Fullscreen &&
            TouchpadTransform.isExternalPointerKeyEvent(event) &&
            (event.action == KeyEvent.ACTION_DOWN || event.action == KeyEvent.ACTION_UP)
        ) {
            val isDown = event.action == KeyEvent.ACTION_DOWN
            val isRepeat = event.repeatCount > 0
            val now = SystemClock.uptimeMillis()
            when (event.keyCode) {
                KeyEvent.KEYCODE_BACK -> return vm.handleMouseBackKey(isDown, isRepeat, now)
                KeyEvent.KEYCODE_FORWARD -> return vm.handleMouseForwardKey(isDown, isRepeat, now)
            }
        }
        val device = event.device
        if (com.rc.android.ui.shouldForwardHardwareKeyToRemote(
                isFullscreen = vm.ui.value.layer == AppLayer.Fullscreen,
                editTextFocused = currentFocus is EditText,
                deviceId = event.deviceId,
                hasDevice = device != null,
                isVirtualDevice = device?.isVirtual ?: true,
                isKeyboardSource = event.isFromSource(InputDevice.SOURCE_KEYBOARD),
                flags = event.flags,
                keyCode = event.keyCode,
            )
        ) {
            if (event.action == KeyEvent.ACTION_MULTIPLE) {
                @Suppress("DEPRECATION")
                val chars = event.characters
                if (!chars.isNullOrEmpty()) {
                    vm.sendText(chars)
                    return true
                }
            }
            if (event.action == KeyEvent.ACTION_DOWN || event.action == KeyEvent.ACTION_UP) {
                val st = vm.ui.value
                val actions = physicalKeyboard.onKeyEvent(
                    keyCode = event.keyCode,
                    isDown = event.action == KeyEvent.ACTION_DOWN,
                    repeatCount = event.repeatCount,
                    hasModifierHeld = event.isCtrlPressed || event.isAltPressed || event.isShiftPressed,
                    config = KeyboardShortcutConfig(
                        moonlightShortcuts = st.moonlightShortcuts,
                        winKeyRemap = st.winKeyRemap,
                        hostMac = st.hostMac,
                    ),
                )
                if (actions != null) {
                    for (act in actions) {
                        when (act) {
                            is KeyMapperAction.SendKey -> vm.sendKey(act.scan, act.down)
                            is KeyMapperAction.TapKey -> vm.tapKey(act.scan)
                            is KeyMapperAction.TapChord -> vm.tapChord(act.scans)
                            KeyMapperAction.ToggleStreamMenu -> toggleFullscreenMenu?.invoke()
                        }
                    }
                    return true
                }
            }
        }
        return super.dispatchKeyEvent(event)
    }

    private fun currentScreenPixels(): Pair<Int, Int> {
        return if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.R) {
            val bounds = windowManager.currentWindowMetrics.bounds
            bounds.width() to bounds.height()
        } else {
            val dm = resources.displayMetrics
            dm.widthPixels to dm.heightPixels
        }
    }

    private fun currentScreenHz(): Int {
        val disp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) display else null
        val hz = disp?.refreshRate ?: @Suppress("DEPRECATION") windowManager.defaultDisplay?.refreshRate ?: 60f
        return kotlin.math.round(hz).toInt().coerceIn(60, 240)
    }

    private fun toggleOrientation() {
        val isLand = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        val nextPref = if (isLand) FullscreenOrientation.Portrait else FullscreenOrientation.Landscape
        if (vm.ui.value.layer == AppLayer.Fullscreen) {
            vm.setFullscreenOrientation(nextPref)
        }
        requestedOrientation = if (isLand) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
    }

    private fun applySystemBars(layer: AppLayer, isDark: Boolean) {
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        val lightIcons = when (layer) {
            AppLayer.Fullscreen -> false
            else -> !isDark
        }
        controller.isAppearanceLightStatusBars = lightIcons
        controller.isAppearanceLightNavigationBars = lightIcons

        val isLandscape = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE

        when {
            // Fullscreen on all devices: hide both status & navigation bars
            layer == AppLayer.Fullscreen -> {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
            }
            // Landscape (phones and tablets): vertical space is scarce, so hide the status bar
            isLandscape -> {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.statusBars())
                controller.show(WindowInsetsCompat.Type.navigationBars())
            }
            // Portrait: show system bars normally
            else -> {
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
        }
    }
}
