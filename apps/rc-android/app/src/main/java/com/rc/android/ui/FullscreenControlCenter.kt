package com.rc.android.ui

import android.os.SystemClock
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.DesktopMac
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.SportsEsports
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rc.android.input.TouchpadRotation
import com.rc.android.input.VirtualGamepadHaptics
import com.rc.android.input.VirtualGamepadLayoutConfig
import com.rc.android.input.WinKeyRemap
import com.rc.android.model.AdaptiveBitrateMode
import com.rc.android.model.AudioState
import com.rc.android.model.ExtendedDisplayEdge
import com.rc.android.model.GDRIVER_FAILED
import com.rc.android.model.GDRIVER_INSTALLED
import com.rc.android.model.GDRIVER_INSTALLING
import com.rc.android.model.GDRIVER_NOT_INSTALLED
import com.rc.android.model.HdrMode
import com.rc.android.model.LiveStats
import com.rc.android.model.MAX_VIRTUAL_DISPLAYS
import com.rc.android.model.QualityPrefs
import com.rc.android.model.RcUiState
import com.rc.android.model.SessionPhase
import com.rc.android.model.TouchMode
import com.rc.android.model.VideoScaleMode
import kotlin.math.roundToInt

internal enum class ControlCenterPage {
    Root,
    Display,
    Quality,
    Audio,
    Gamepad,
    Security,
    KeyboardShortcuts,
    Guide,
}

@Composable
internal fun FullscreenControlCenterPopover(
    state: RcUiState,
    liveStats: State<LiveStats>,
    menuPage: ControlCenterPage,
    onCaptureMouse: (() -> Unit)?,
    onNavigate: (ControlCenterPage) -> Unit,
    gamepadLayout: VirtualGamepadLayoutConfig,
    onGamepadLayoutChange: (VirtualGamepadLayoutConfig) -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onCreateFollowVirtualDisplay: () -> Unit = {},
    onToggleExtendedDisplay: () -> Unit = {},
    onSetExtendedDisplayEdge: (ExtendedDisplayEdge) -> Unit = {},
    onSetTouchpadRotation: (TouchpadRotation) -> Unit = {},
    onSetNaturalScroll: (Boolean) -> Unit = {},
    onSetTouchpadSensitivity: (Float) -> Unit,
    onSetTouchpadScrollSpeed: (Float) -> Unit,
    onSetLowLatencyAudio: (Boolean) -> Unit,
    onSetClipboardSyncEnabled: (Boolean) -> Unit,
    onSyncClipboardNow: () -> Unit,
    onDownloadClipboardFile: (com.rc.android.model.RemoteClipFileItem) -> Unit,
    onPickFilesToUpload: () -> Unit,
    hasPhysicalKeyboard: Boolean = false,
    onSetShowScrollWheel: (Boolean) -> Unit = {},
    onSetMoonlightShortcuts: (Boolean) -> Unit = {},
    onSetWinKeyRemap: (WinKeyRemap) -> Unit = {},
    onOpenCreateVirtualDisplay: () -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onSetAudioVolume: (Int, Boolean) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    onSetHostAudioVolume: (Int, Boolean) -> Unit,
    onSetAudioLossless: (Boolean) -> Unit,
    onSetAudioChannels: (Int) -> Unit,
    onToggleVirtualGamepad: (Boolean) -> Unit,
    onStartEditGamepadLayout: () -> Unit,
    onInstallGamepadDriver: () -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    onToggleAutoPrivacy: () -> Unit,
    onToggleLockOnDisconnect: () -> Unit,
    onSendCtrlAltDel: () -> Unit,
    onDisconnect: () -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    onToggleStatsHud: (Boolean) -> Unit,
    onNativeMultiTouchChange: (Boolean) -> Unit,
    morphOrder: List<String>,
    onMorphOrderChange: (List<String>) -> Unit,
    customMorphKeys: List<MorphShortcutDef>,
    onAddCustomMorphKey: (MorphShortcutDef) -> Unit,
    onDeleteCustomMorphKey: (String) -> Unit,
    morphWidthPct: Int,
    onMorphWidthPctChange: (Int) -> Unit,
    onResetMorphShortcuts: () -> Unit,
    onReplayTouchDemo: () -> Unit,
    onResetOnboarding: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val s = RcL10n.current
    val cfg = LocalConfiguration.current
    val isTablet = cfg.smallestScreenWidthDp >= 600
    val maxPopoverH = (cfg.screenHeightDp.dp - 88.dp).coerceAtLeast(180.dp)
    val maxPopoverW = (cfg.screenWidthDp.dp - 20.dp).coerceAtLeast(240.dp)
    val popoverW = minOf(if (isTablet) 400.dp else 334.dp, maxPopoverW)
    val canCreateVirtualDisplay = state.sessionPhase == SessionPhase.Connected &&
        state.monitors.count { it.isVirtual } < MAX_VIRTUAL_DISPLAYS

    FloatingGlass(
        cornerRadius = 26.dp,
        darkOverlay = true,
        elevation = 20.dp,
        modifier = Modifier
            .width(popoverW)
            .heightIn(max = maxPopoverH),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(Color(0xD618191D))
                .verticalScroll(rememberScrollState())
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                ) {}
                .padding(start = 13.dp, end = 13.dp, top = 11.dp, bottom = 10.dp),
        ) {
            AnimatedContent(
                targetState = menuPage,
                transitionSpec = {
                    val goingForward = targetState != ControlCenterPage.Root && initialState == ControlCenterPage.Root
                    if (goingForward) {
                        (fadeIn(tween(150)) + slideInHorizontally(tween(170)) { it / 5 }) togetherWith
                            (fadeOut(tween(110)) + slideOutHorizontally(tween(150)) { -it / 6 })
                    } else {
                        (fadeIn(tween(150)) + slideInHorizontally(tween(170)) { -it / 5 }) togetherWith
                            (fadeOut(tween(110)) + slideOutHorizontally(tween(150)) { it / 6 })
                    }
                },
                label = "controlCenterPage",
            ) { page ->
                when (page) {
                    ControlCenterPage.Root -> ControlCenterRootPage(
                        state = state,
                        liveStats = liveStats,
                        canCreateVirtualDisplay = canCreateVirtualDisplay,
                        onSelectMonitor = onSelectMonitor,
                        onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
                        onToggleAudioEnabled = onToggleAudioEnabled,
                        onSetAudioVolume = onSetAudioVolume,
                        onToggleHostAudioMute = onToggleHostAudioMute,
                        onSetHostAudioVolume = onSetHostAudioVolume,
                        edgeAutoHide = edgeAutoHide,
                        onToggleEdgeAutoHide = onToggleEdgeAutoHide,
                        onToggleStatsHud = { on -> onUpdateQuality { it.copy(showStatsHud = on) } },
                        onNativeMultiTouchChange = onNativeMultiTouchChange,
                        onSetTouchpadRotation = onSetTouchpadRotation,
                        onSetNaturalScroll = onSetNaturalScroll,
                        onSetTouchpadSensitivity = onSetTouchpadSensitivity,
                        onSetTouchpadScrollSpeed = onSetTouchpadScrollSpeed,
                        onSetLowLatencyAudio = onSetLowLatencyAudio,
                        onSetClipboardSyncEnabled = onSetClipboardSyncEnabled,
                        onSyncClipboardNow = onSyncClipboardNow,
                        onDownloadClipboardFile = onDownloadClipboardFile,
                        onPickFilesToUpload = onPickFilesToUpload,
                        hasPhysicalKeyboard = hasPhysicalKeyboard,
                        onSetShowScrollWheel = onSetShowScrollWheel,
                        onSetMoonlightShortcuts = onSetMoonlightShortcuts,
                        onSetWinKeyRemap = onSetWinKeyRemap,
                        morphOrderCount = morphOrder.size,
                        onCaptureMouse = onCaptureMouse,
                        onNavigate = onNavigate,
                    )

                    ControlCenterPage.Display -> ControlCenterDisplayPage(
                        state = state,
                        onSetMonitorDpi = onSetMonitorDpi,
                        onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                        canCreate = canCreateVirtualDisplay,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onSelectMonitor = onSelectMonitor,
                        onCloseVirtualDisplay = onCloseVirtualDisplay,
                        onCreateFollowVirtualDisplay = onCreateFollowVirtualDisplay,
                        onToggleExtendedDisplay = onToggleExtendedDisplay,
                        onSetExtendedDisplayEdge = onSetExtendedDisplayEdge,
                        onOpenCreateVirtualDisplay = onOpenCreateVirtualDisplay,
                    )

                    ControlCenterPage.Quality -> ControlCenterQualityPage(
                        state = state,
                        liveStats = liveStats,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onUpdateQuality = onUpdateQuality,
                    )

                    ControlCenterPage.Audio -> ControlCenterAudioPage(
                        audio = state.audio,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onSetLossless = onSetAudioLossless,
                        onSetChannels = onSetAudioChannels,
                    )

                    ControlCenterPage.Gamepad -> ControlCenterGamepadPage(
                        virtualGamepadOpen = state.virtualGamepadOpen,
                        gamepadDriverStatus = state.gamepadDriverStatus,
                        gamepadDriverError = state.gamepadDriverError,
                        layout = gamepadLayout,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onToggleGamepad = onToggleVirtualGamepad,
                        onStartEditLayout = onStartEditGamepadLayout,
                        onLayoutChange = onGamepadLayoutChange,
                        onInstallDriver = onInstallGamepadDriver,
                    )

                    ControlCenterPage.Security -> ControlCenterSecurityPage(
                        state = state,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onTogglePrivacyScreen = onTogglePrivacyScreen,
                        onToggleAutoPrivacy = onToggleAutoPrivacy,
                        onToggleLockOnDisconnect = onToggleLockOnDisconnect,
                        onSendCtrlAltDel = onSendCtrlAltDel,
                        onDisconnect = onDisconnect,
                        onShowToast = onShowToast,
                    )

                    ControlCenterPage.KeyboardShortcuts -> MorphShortcutCustomizerContent(
                        isEn = s.isEn,
                        order = morphOrder,
                        customKeys = customMorphKeys,
                        onAddCustomKey = onAddCustomMorphKey,
                        onDeleteCustomKey = onDeleteCustomMorphKey,
                        widthPct = morphWidthPct,
                        onWidthPctChange = onMorphWidthPctChange,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onOrderChange = onMorphOrderChange,
                        onResetDefault = onResetMorphShortcuts,
                        onShowToast = onShowToast,
                        macHost = state.hostMac,
                    )

                    ControlCenterPage.Guide -> ControlCenterGuidePage(
                        activeMode = state.touchMode,
                        isEn = s.isEn,
                        onBack = { onNavigate(ControlCenterPage.Root) },
                        onReplayTouchDemo = onReplayTouchDemo,
                        onResetGuide = onResetOnboarding,
                        macHost = state.hostMac,
                    )
                }
            }
        }
    }
}

@Composable
private fun ControlCenterRootPage(
    state: RcUiState,
    liveStats: State<LiveStats>,
    canCreateVirtualDisplay: Boolean,
    onSelectMonitor: (Int) -> Unit,
    onCreateFollowVirtualDisplay: () -> Unit = {},
    onOpenCreateVirtualDisplay: () -> Unit,
    onToggleAudioEnabled: () -> Unit,
    onSetAudioVolume: (Int, Boolean) -> Unit,
    onToggleHostAudioMute: () -> Unit,
    onSetHostAudioVolume: (Int, Boolean) -> Unit,
    edgeAutoHide: Boolean,
    onToggleEdgeAutoHide: (Boolean) -> Unit,
    onToggleStatsHud: (Boolean) -> Unit,
    onNativeMultiTouchChange: (Boolean) -> Unit,
    onSetTouchpadRotation: (TouchpadRotation) -> Unit = {},
    onSetNaturalScroll: (Boolean) -> Unit = {},
    onSetTouchpadSensitivity: (Float) -> Unit,
    onSetTouchpadScrollSpeed: (Float) -> Unit,
    onSetLowLatencyAudio: (Boolean) -> Unit,
    onSetClipboardSyncEnabled: (Boolean) -> Unit,
    onSyncClipboardNow: () -> Unit,
    onDownloadClipboardFile: (com.rc.android.model.RemoteClipFileItem) -> Unit,
    onPickFilesToUpload: () -> Unit,
    hasPhysicalKeyboard: Boolean = false,
    onSetShowScrollWheel: (Boolean) -> Unit = {},
    onSetMoonlightShortcuts: (Boolean) -> Unit = {},
    onSetWinKeyRemap: (WinKeyRemap) -> Unit = {},
    morphOrderCount: Int,
    onCaptureMouse: (() -> Unit)?,
    onNavigate: (ControlCenterPage) -> Unit,
) {
    val s = RcL10n.current
    val stats = liveStats.value
    val fallbackPc = if (s.isEn) "Computer" else "电脑"
    val deviceTitle = state.activeDevice?.name?.ifBlank { fallbackPc } ?: fallbackPc
    val resSummary = when (state.quality.resPreset) {
        0 -> s.fsAuto
        1 -> s.fsNative
        else -> "${state.quality.resPreset}p"
    }
    val fpsSummary = if (state.quality.fpsPreset == 0) s.fsAuto else "${state.quality.fpsPreset}fps"
    val qualitySummary = buildString {
        append("$resSummary · $fpsSummary")
        if (state.streamingHdr) append(" · HDR10")
    }
    val monitorCountSummary = if (s.isEn) "${state.monitors.size}" else "${state.monitors.size} 屏"

    Column(modifier = Modifier.fillMaxWidth()) {
        // Header: green dot + device name + live fps · ms stats
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StatusDot(color = Color(0xFF30D158), size = 7.dp)
            Text(
                text = deviceTitle,
                color = Color.White,
                fontSize = 14.sp,
                lineHeight = 17.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = "${stats.fps} fps · ${stats.rttMs} ms",
                color = Color(0x94EBEBF5),
                fontSize = 11.sp,
                lineHeight = 14.sp,
                style = TextStyle(fontFeatureSettings = "tnum"),
                maxLines = 1,
            )
        }
        P2MenuSep(verticalPadding = 0.dp)
        Spacer(modifier = Modifier.height(7.dp))

        // Current monitor segmented switcher + "+" button + "管理 ›" link
        P2SubHeaderLinkRow(
            left = s.fsCurrentDisplay,
            right = s.fsManage,
            onRightClick = { onNavigate(ControlCenterPage.Display) },
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (state.monitors.isNotEmpty()) {
                val monOptions = state.monitors.mapIndexed { idx, m ->
                    idx to s.monitorTitle(m.index, m.primary, m.isVirtual, m.slot)
                }
                P2SegmentedBar(
                    options = monOptions,
                    selectedValue = state.currentMonitorIndex.coerceIn(0, state.monitors.lastIndex),
                    onSelect = onSelectMonitor,
                    modifier = Modifier.weight(1f),
                )
            } else {
                Text(
                    text = s.vdNoDisplayTitle,
                    color = Color(0x80EBEBF5),
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
            if (!state.hostMac) Box(
                modifier = Modifier
                    .size(34.dp)
                    .clip(CircleShape)
                    .background(if (canCreateVirtualDisplay) Color(0x17FFFFFF) else Color(0x0DFFFFFF))
                    .border(0.75.dp, Color(0x1FFFFFFF), CircleShape)
                    .alpha(if (canCreateVirtualDisplay) 1f else 0.45f)
                    .semantics { contentDescription = s.createVirtualDisplay }
                    .then(
                        if (canCreateVirtualDisplay) {
                            Modifier.liquidPress(pressedScale = 0.9f, onClick = onOpenCreateVirtualDisplay)
                        } else {
                            Modifier
                        },
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.Add,
                    contentDescription = null,
                    tint = Color.White,
                    modifier = Modifier.size(16.dp),
                )
            }
        }

        P2MenuSep()

        // Audio section: summary link to aud subpage + dual volume sliders (Host speaker / Stream to phone)
        P2SubHeaderLinkRow(
            left = s.fsAudio,
            right = state.audio.statusSummary,
            onRightClick = { onNavigate(ControlCenterPage.Audio) },
        )
        P2AudioSliderRow(
            label = s.fsHostSpeaker,
            volume = state.audio.displayHostVolume,
            active = state.audio.displayHostVolume > 0,
            mutedAccent = Color(0xFFFF9F0A),
            onToggleMute = onToggleHostAudioMute,
            onSetVolume = onSetHostAudioVolume,
        )
        Spacer(modifier = Modifier.height(2.dp))
        P2AudioSliderRow(
            label = s.fsStreamToPhone,
            volume = state.audio.displayVolume,
            active = state.audio.enabled && state.audio.volume > 0,
            mutedAccent = RcInk.secondary,
            onToggleMute = onToggleAudioEnabled,
            onSetVolume = onSetAudioVolume,
        )

        P2MenuSep()

        // 4 navigation rows
        P2NavRow(
            icon = if (state.hostMac) Icons.Rounded.DesktopMac else Icons.Rounded.DesktopWindows,
            title = if (state.hostMac) s.fsNavDisplayTitleMac else s.fsNavDisplayTitle,
            subtitle = if (state.hostMac) s.fsNavDisplaySubMac else s.fsNavDisplaySub,
            summary = monitorCountSummary,
            onClick = { onNavigate(ControlCenterPage.Display) },
        )
        P2NavRow(
            icon = Icons.Rounded.Tune,
            title = s.fsNavQualityTitle,
            subtitle = s.fsNavQualitySub,
            summary = qualitySummary,
            onClick = { onNavigate(ControlCenterPage.Quality) },
        )
        if (onCaptureMouse != null) P2NavRow(
            icon = Icons.Rounded.Mouse,
            title = if (s.isEn) "Game mouse" else "游戏鼠标",
            subtitle = if (s.isEn) "Capture external mouse · Esc or Back releases" else "捕获外接鼠标 · 按 Esc 或返回即可释放",
            summary = if (s.isEn) "Capture" else "启用",
            onClick = onCaptureMouse,
        )
        if (!state.hostMac) P2NavRow(
            icon = Icons.Rounded.SportsEsports,
            title = s.fsNavGamepadTitle,
            subtitle = s.fsNavGamepadSub,
            summary = if (state.virtualGamepadOpen) s.fsStateOn else s.fsStateOff,
            onClick = { onNavigate(ControlCenterPage.Gamepad) },
        )
        P2NavRow(
            icon = Icons.Rounded.Shield,
            title = s.fsNavSecurityTitle,
            subtitle = s.fsNavSecuritySub,
            summary = if (state.privacyScreen) s.fsPrivacyOnShort else s.fsSystemControlShort,
            onClick = { onNavigate(ControlCenterPage.Security) },
        )
        P2NavRow(
            icon = Icons.Rounded.Keyboard,
            title = if (s.isEn) "Keyboard Shortcuts" else "自定义键盘快捷键",
            subtitle = if (s.isEn) "Drag to reorder · add or remove keys" else "拖拽排序 · 增删按键",
            summary = if (s.isEn) "$morphOrderCount keys" else "$morphOrderCount 键",
            onClick = { onNavigate(ControlCenterPage.KeyboardShortcuts) },
        )

        P2MenuSep()

        P2ToggleRow(
            title = s.fsShowStatsHudTitle,
            subtitle = if (s.isEn) "Live FPS, resolution, route RTT & bitrate" else "左上角显示实时帧率、分辨率、延迟与码率",
            checked = state.quality.showStatsHud,
            onCheckedChange = onToggleStatsHud,
        )
        P2ToggleRow(
            title = if (s.isEn) "Edge Pill Auto-Hide" else "胶囊贴边缩为光条",
            subtitle = if (s.isEn) "Fold into a light bar at screen edges; tap to expand" else "拖到屏幕边缘自动藏成光条，轻触弹回",
            checked = edgeAutoHide,
            onCheckedChange = onToggleEdgeAutoHide,
        )
        P2ToggleRow(
            title = if (s.isEn) "Virtual Scroll Wheel" else "右下角四向滚轮圆盘",
            subtitle = when {
                !state.showScrollWheel -> if (s.isEn) "Hidden in fullscreen" else "已隐藏右下角四向滚轮圆盘"
                hasPhysicalKeyboard -> if (s.isEn) {
                    "Auto-hidden while a physical keyboard is connected"
                } else {
                    "已检测到物理键盘，当前自动隐藏（断开键盘后恢复）"
                }
                else -> if (s.isEn) {
                    "Bottom-right scroll wheel; auto-hides with physical keyboard"
                } else {
                    "右下角显示四向滚轮圆盘，检测到物理键盘时自动隐藏"
                }
            },
            checked = state.showScrollWheel,
            onCheckedChange = onSetShowScrollWheel,
        )
        if (!state.hostMac) P2ToggleRow(
            title = if (s.isEn) "Native multi-touch" else "原生多点触控",
            subtitle = if (!state.hostSupportsMultiTouch) {
                if (s.isEn) "Requires a supported Windows host and input permission" else "需要支持此功能的 Windows 被控端和输入权限"
            } else if (s.isEn) "In Direct mode, pinch the remote content instead of the local picture"
            else "直触时用双指缩放远程内容，而不是本地画面",
            checked = state.nativeMultiTouch,
            enabled = state.hostSupportsMultiTouch,
            onCheckedChange = onNativeMultiTouchChange,
        )

        Spacer(modifier = Modifier.height(6.dp))
        P2SectionLabel(
            if (s.isEn) "External Touchpad Direction" else "外接触控板方向修正（解决 90° 偏移）",
        )
        val rotOptions = remember(s) {
            listOf(
                TouchpadRotation.Auto.ordinal to (if (s.isEn) "Auto" else "自动"),
                TouchpadRotation.Deg0.ordinal to "0°",
                TouchpadRotation.Deg90.ordinal to "90°",
                TouchpadRotation.Deg180.ordinal to "180°",
                TouchpadRotation.Deg270.ordinal to "270°",
            )
        }
        P2SegmentedBar(
            options = rotOptions,
            selectedValue = state.touchpadRotation.ordinal,
            compactText = true,
            onSelect = { idx ->
                val next = TouchpadRotation.entries.getOrElse(idx) { TouchpadRotation.Auto }
                onSetTouchpadRotation(next)
            },
            modifier = Modifier.padding(bottom = 4.dp),
        )
        P2ToggleRow(
            title = if (s.isEn) "Touchpad Natural Scroll" else "外接触控板自然滚动",
            subtitle = if (s.isEn) "Two-finger scroll follows finger movement" else "双指滑动方向与页面内容一致",
            checked = state.naturalScroll,
            onCheckedChange = onSetNaturalScroll,
        )

        val multipliers = listOf(50, 75, 100, 125, 150, 175, 200)
        P2SectionLabel(if (s.isEn) "Touchpad pointer speed" else "触控板移动速度")
        P2SegmentedBar(multipliers.map { it to "${it}%" }, (state.touchpadSensitivity * 100).toInt(),
            compactText = true, onSelect = { onSetTouchpadSensitivity(it / 100f) })
        P2SectionLabel(if (s.isEn) "Touchpad scroll speed" else "触控板滚动速度")
        P2SegmentedBar(multipliers.map { it to "${it}%" }, (state.touchpadScrollSpeed * 100).toInt(),
            compactText = true, onSelect = { onSetTouchpadScrollSpeed(it / 100f) })
        P2MenuSep()
        P2ToggleRow(
            title = if (s.isEn) "Low-latency audio" else "低延迟音频",
            subtitle = if (s.isEn) "Smaller buffer; turn off if audio breaks up" else "减小缓冲；若声音断续请关闭",
            checked = state.lowLatencyAudio,
            onCheckedChange = onSetLowLatencyAudio,
        )
        P2ToggleRow(
            title = if (s.isEn) "Sync text clipboard" else "双向同步文本剪贴板",
            subtitle = if (s.isEn) "Copies text to and from the connected computer" else "与当前连接的电脑互传复制的文本",
            checked = state.clipboardSyncEnabled,
            onCheckedChange = onSetClipboardSyncEnabled,
        )
        P2ActionRow(if (s.isEn) "Send current clipboard text" else "发送当前剪贴板文本", onClick = onSyncClipboardNow)
        P2ActionRow(if (s.isEn) "Send files to PC" else "发送文件到电脑", onClick = onPickFilesToUpload)
        state.remoteClipboardFiles.filterNot { it.dir }.take(30).forEach { file ->
            P2ActionRow(
                title = file.rel,
                trailingText = if (s.isEn) "Save" else "保存",
                onClick = { onDownloadClipboardFile(file) },
            )
        }
        state.activeFileTransfer?.let { t ->
            Text(
                text = if (t.status == "progress") "${t.name} · ${t.doneBytes} / ${t.totalBytes} B"
                    else "${t.name} · ${t.detail.ifBlank { t.status }}",
                color = Color.White, fontSize = 12.sp,
            )
        }

        P2MenuSep()
        P2ToggleRow(
            title = if (s.isEn) "Moonlight Keyboard Shortcuts" else "Moonlight 键盘快捷键",
            subtitle = if (s.isEn) {
                "Home→Esc, Esc+1~0/-/=→F1~F12, Esc+Q→Menu, Screenshot→Win+Shift+S, Media→F5/F10/F11, Esc+W/Tab/D/E/L/R/S/X"
            } else {
                "键盘Home键映射Esc键，Esc+数字键/符号映射F1到F12，Esc+Q键映射串流菜单，安卓截图键映射Windows截图，安卓上一首/播放暂停/下一首分别映射到F5/F10/F11（另支持 Esc+W/Tab/D/E/L/R/S/X）"
            },
            checked = state.moonlightShortcuts,
            onCheckedChange = onSetMoonlightShortcuts,
        )
        Spacer(modifier = Modifier.height(4.dp))
        P2SectionLabel(
            if (s.isEn) "Physical Keyboard Win Key Mapping" else "物理键盘 Win 键映射（防止系统拦截）",
        )
        val winRemapOptions = remember(s) {
            listOf(
                WinKeyRemap.Default.ordinal to (if (s.isEn) "Default" else "默认"),
                WinKeyRemap.RightAlt.ordinal to (if (s.isEn) "Right Alt" else "右 Alt"),
                WinKeyRemap.CapsLock.ordinal to "Caps",
                WinKeyRemap.RightCtrl.ordinal to (if (s.isEn) "Right Ctrl" else "右 Ctrl"),
            )
        }
        P2SegmentedBar(
            options = winRemapOptions,
            selectedValue = state.winKeyRemap.ordinal,
            compactText = true,
            onSelect = { idx ->
                val next = WinKeyRemap.entries.getOrElse(idx) { WinKeyRemap.Default }
                onSetWinKeyRemap(next)
            },
            modifier = Modifier.padding(bottom = 2.dp),
        )
        Text(
            text = if (s.isEn) {
                "Tap for Start Menu or hold for Win+D / Win+E / Win+Shift+S chords."
            } else {
                "可单击打开开始菜单，或按住组合 Win+D / Win+E / Win+Shift+S 等快捷键"
            },
            color = Color(0x80EBEBF5),
            fontSize = 11.sp,
            lineHeight = 14.sp,
            modifier = Modifier.padding(bottom = 4.dp),
        )

        P2MenuSep()

        P2NavRow(
            icon = Icons.Rounded.TouchApp,
            title = if (s.isEn) "Gesture & UI Guide" else "操作指南",
            subtitle = if (state.hostMac) {
                if (s.isEn) "Touch gestures · keyboard · Mac keys" else "手势说明 · 键盘自定义 · Mac 按键"
            } else if (s.isEn) "Touch gestures · keyboard · gamepad" else "手势说明 · 键盘自定义 · 手柄",
            summary = if (state.touchMode == TouchMode.Direct) {
                if (s.isEn) "Direct" else "直触"
            } else {
                if (s.isEn) "Trackpad" else "触控板"
            },
            onClick = { onNavigate(ControlCenterPage.Guide) },
        )
    }
}

@Composable
private fun ControlCenterDisplayPage(
    state: RcUiState,
    canCreate: Boolean,
    onBack: () -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onCloseVirtualDisplay: (String) -> Unit,
    onSetMonitorDpi: (String, Int) -> Unit,
    onToggleRememberMonitorDpi: () -> Unit,
    onCreateFollowVirtualDisplay: () -> Unit,
    onToggleExtendedDisplay: () -> Unit = {},
    onSetExtendedDisplayEdge: (ExtendedDisplayEdge) -> Unit = {},
    onOpenCreateVirtualDisplay: () -> Unit,
) {
    val s = RcL10n.current
    Column(modifier = Modifier.fillMaxWidth()) {
        val monitors = state.monitors
        val currentIndex = state.currentMonitorIndex
        P2SubHeader(title = if (state.hostMac) s.fsNavDisplayTitleMac else s.fsNavDisplayTitle, onBack = onBack)
        P2SectionLabel(s.fsAllDisplays)

        if (monitors.isEmpty()) {
            Text(
                text = s.vdNoDisplayTitle,
                color = Color(0x80EBEBF5),
                fontSize = 12.sp,
                modifier = Modifier.padding(vertical = 8.dp),
            )
        } else {
            monitors.forEachIndexed { i, m ->
                val isCurrent = i == currentIndex
                val title = s.monitorTitle(m.index, m.primary, m.isVirtual, m.slot)
                val kind = s.monitorKind(m.kind)
                val spec = buildString {
                    append("${m.width}×${m.height} · ${m.hz} Hz${m.scaleLabel}")
                    if (m.isVirtual) {
                        append(" · ${s.monVirtual}")
                        if (kind.isNotEmpty()) append(" ($kind)")
                    }
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(10.dp))
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                            ) { onSelectMonitor(i) },
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(
                                text = title,
                                color = Color.White,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (isCurrent) {
                                Text(
                                    text = "● ${s.fsCurrentBadge}",
                                    color = Color(0xFF30D158),
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                )
                            }
                        }
                        Text(
                            text = spec,
                            color = Color(0x80EBEBF5),
                            fontSize = 11.sp,
                            style = TextStyle(fontFeatureSettings = "tnum"),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(top = 2.dp),
                        )
                    }

                    if (m.isVirtual && !state.hostMac) {
                        P2PillButton(
                            label = s.fsRemove,
                            danger = true,
                            onClick = { onCloseVirtualDisplay(m.id) },
                        )
                    } else {
                        P2PillButton(
                            label = if (isCurrent) s.fsInUse else s.fsSwitch,
                            primary = isCurrent,
                            onClick = { onSelectMonitor(i) },
                        )
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(6.dp))
        if (state.dpiMonitor != null && !state.hostMac) {
            MonitorDpiRow(
                state = state,
                onSet = onSetMonitorDpi,
                onToggleRememberMonitorDpi = onToggleRememberMonitorDpi,
                darkSurface = true,
            )
            Spacer(modifier = Modifier.height(6.dp))
        }
        // Wireless Secondary Display ("无线副屏") toggle + live edge placement
        if (!state.hostMac) {
            val spec = state.phoneSpec
            P2MenuSep()
            P2ToggleRow(
                title = if (s.isEn) "Wireless Extended Display" else "无线副屏模式（局域网超低延迟）",
                subtitle = if (state.extendedDisplayPending) {
                    if (s.isEn) "Creating ${spec.width}×${spec.height} @ ${spec.hz}Hz display…"
                    else "正在创建 ${spec.width}×${spec.height} · ${spec.hz}Hz 扩展屏…"
                } else if (state.extendedDisplayMode) {
                    if (s.isEn) "Active · auto-closes when disconnected"
                    else "已启用 · 断开后自动关闭虚拟屏，不残留副屏"
                } else {
                    if (s.isEn) "Use this screen as a ${spec.width}×${spec.height} ${spec.hz}Hz PC monitor"
                    else "把本机作为 ${spec.width}×${spec.height} · ${spec.hz}Hz 电脑扩展副屏"
                },
                checked = state.extendedDisplayMode || state.extendedDisplayPending,
                enabled = state.sessionPhase == SessionPhase.Connected,
                onCheckedChange = { onToggleExtendedDisplay() },
            )
            P2SectionLabel(if (s.isEn) "Extended Display Position" else "副屏相对主屏位置")
            val edgeOptions = remember(s) {
                listOf(
                    ExtendedDisplayEdge.Left.ordinal to (if (s.isEn) "Left" else "左侧"),
                    ExtendedDisplayEdge.Right.ordinal to (if (s.isEn) "Right" else "右侧"),
                    ExtendedDisplayEdge.Top.ordinal to (if (s.isEn) "Top" else "上方"),
                    ExtendedDisplayEdge.Bottom.ordinal to (if (s.isEn) "Bottom" else "下方"),
                )
            }
            P2SegmentedBar(
                options = edgeOptions,
                selectedValue = state.extendedDisplayEdge.ordinal,
                onSelect = { idx ->
                    val next = ExtendedDisplayEdge.entries.getOrElse(idx) { ExtendedDisplayEdge.Right }
                    onSetExtendedDisplayEdge(next)
                },
                modifier = Modifier.padding(bottom = 8.dp),
            )
            val matchLabel = if (s.isEn) {
                "＋ Match Screen (${spec.width}×${spec.height} · ${spec.hz}Hz)"
            } else {
                "＋ 新建虚拟屏（${spec.width}×${spec.height} · ${spec.hz}Hz）"
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .height(36.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(if (canCreate) Color(0xFF2F80ED) else Color(0x14FFFFFF))
                        .border(0.9.dp, Color(0x40FFFFFF), RoundedCornerShape(999.dp))
                        .alpha(if (canCreate) 1f else 0.45f)
                        .then(
                            if (canCreate) {
                                Modifier.liquidPress(pressedScale = 0.97f, onClick = onCreateFollowVirtualDisplay)
                            } else {
                                Modifier
                            },
                        )
                        .padding(horizontal = 10.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = matchLabel,
                        color = Color.White,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Box(
                    modifier = Modifier
                        .height(36.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(if (canCreate) Color(0x17FFFFFF) else Color(0x0DFFFFFF))
                        .border(0.9.dp, Color(0x33FFFFFF), RoundedCornerShape(999.dp))
                        .alpha(if (canCreate) 1f else 0.45f)
                        .then(
                            if (canCreate) {
                                Modifier.liquidPress(pressedScale = 0.96f, onClick = onOpenCreateVirtualDisplay)
                            } else {
                                Modifier
                            },
                        )
                        .padding(horizontal = 12.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = s.vdModeCustom,
                        color = Color.White,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}

@Composable
private fun ControlCenterQualityPage(
    state: RcUiState,
    liveStats: State<LiveStats>,
    onBack: () -> Unit,
    onUpdateQuality: ((QualityPrefs) -> QualityPrefs) -> Unit,
) {
    val s = RcL10n.current
    val q = state.quality
    val stats = liveStats.value
    val showRouteOption = state.ownRelayCount > 0 || state.activeDevice?.hasSelfHostedRelay == true
    val pathLabel = when (stats.pathKind) {
        "direct" -> s.statusDirect
        "relay" -> s.statusRelay
        "public" -> if (s.isEn) "Trying direct" else "等待直连"
        else -> ""
    }

    val resOptions = remember(s) {
        listOf(
            0 to s.fsAuto,
            1 to s.fsNative,
            1440 to "1440p",
            1080 to "1080p",
            720 to "720p",
        )
    }
    val fpsOptions = remember(s) {
        listOf(
            0 to s.fsAuto,
            60 to "60",
            90 to "90",
            120 to "120",
            144 to "144",
            240 to "240",
        )
    }
    val brOptions = remember(s) {
        listOf(
            0 to s.fsAuto,
            10 to "10M",
            20 to "20M",
            40 to "40M",
            80 to "80M",
            150 to "150M",
        )
    }
    val adaptiveOptions = remember(s) {
        listOf(
            AdaptiveBitrateMode.Balanced.ordinal to (if (s.isEn) "Balanced" else "均衡"),
            AdaptiveBitrateMode.Conservative.ordinal to (if (s.isEn) "Stable" else "稳定"),
            AdaptiveBitrateMode.Aggressive.ordinal to (if (s.isEn) "Quality" else "画质"),
            AdaptiveBitrateMode.Off.ordinal to (if (s.isEn) "Fixed" else "关闭"),
        )
    }
    val hdrOptions = remember(s) {
        listOf(
            HdrMode.Auto.ordinal to s.fsAuto,
            HdrMode.On.ordinal to (if (s.isEn) "On" else "开启"),
            HdrMode.Off.ordinal to (if (s.isEn) "Off" else "关闭"),
        )
    }
    val scaleOptions = remember(s) {
        listOf(
            VideoScaleMode.Fit.ordinal to s.fsScaleFit,
            VideoScaleMode.Fill.ordinal to s.fsScaleFill,
            VideoScaleMode.Stretch.ordinal to s.fsScaleStretch,
        )
    }
    val chromaOptions = remember(s) {
        listOf(
            0 to s.fsChromaSave,
            1 to s.fsChromaSharp,
        )
    }

    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsNavQualityTitle, onBack = onBack)

        P2SectionLabel(if (s.isEn) "Video codec (preference)" else "视频编码偏好")
        val codecs = com.rc.android.model.CodecPref.entries
        P2SegmentedBar(
            options = codecs.map { it.ordinal to if (it.ordinal == 0) s.fsAuto else it.name.uppercase() },
            selectedValue = q.codecPref.ordinal,
            onSelect = { index -> onUpdateQuality { it.copy(codecPref = codecs[index]) } },
        )
        P2SectionLabel(s.fsResolution)
        P2SegmentedBar(
            options = resOptions,
            selectedValue = q.resPreset,
            onSelect = { v -> onUpdateQuality { it.copy(resPreset = v) } },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel("${s.fsFps} (fps)")
        P2SegmentedBar(
            options = fpsOptions,
            selectedValue = q.fpsPreset,
            compactText = true,
            onSelect = { v -> onUpdateQuality { it.copy(fpsPreset = v) } },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel(s.fsBitrateLimit)
        P2SegmentedBar(
            options = brOptions,
            selectedValue = q.mbpsPreset,
            compactText = true,
            onSelect = { v -> onUpdateQuality { it.copy(mbpsPreset = v) } },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel(if (s.isEn) "Smart Bitrate" else "智能码率")
        P2SegmentedBar(
            options = adaptiveOptions,
            selectedValue = q.adaptiveMode.ordinal,
            compactText = true,
            onSelect = { idx ->
                val mode = AdaptiveBitrateMode.entries.getOrElse(idx) { AdaptiveBitrateMode.Balanced }
                onUpdateQuality { it.copy(adaptiveMode = mode) }
            },
            modifier = Modifier.padding(bottom = 4.dp),
        )
        Text(
            text = if (s.isEn) {
                "Auto-adjusts around baseline bitrate from loss/RTT on the host; min/max bounds follow the selected mode."
            } else {
                "根据丢包/延迟自动调节码率，优先由服务端决策。从基准码率开始动态调节，最低与最高范围由所选模式决定。"
            },
            color = Color(0x80EBEBF5),
            fontSize = 11.sp,
            lineHeight = 14.sp,
            modifier = Modifier.padding(bottom = 10.dp),
        )

        val hdrStatusText = when {
            state.streamingHdr -> if (s.isEn) "Active · 10-bit PQ BT.2020 HDR10" else "当前已启用 · 10-bit HDR10 直通输出"
            q.hdrMode == HdrMode.Off -> if (s.isEn) "Disabled (SDR 8-bit)" else "已关闭（SDR 8-bit 输出）"
            state.hostHdrAvailable -> if (s.isEn) "Host HDR detected · switching when supported" else "已检测到主机 HDR · 编码器支持时自动启用"
            else -> if (s.isEn) "Host display is currently SDR" else "主机当前显示器为 SDR（开启 Windows HDR 后自动生效）"
        }
        P2SectionLabel(if (s.isEn) "HDR 10-bit" else "HDR 10-bit")
        P2SegmentedBar(
            options = hdrOptions,
            selectedValue = q.hdrMode.ordinal,
            onSelect = { idx ->
                val mode = HdrMode.entries.getOrElse(idx) { HdrMode.Auto }
                onUpdateQuality { it.copy(hdrMode = mode) }
            },
            modifier = Modifier.padding(bottom = 4.dp),
        )
        Text(
            text = hdrStatusText,
            color = if (state.streamingHdr) Color(0xFF30D158) else Color(0x80EBEBF5),
            fontSize = 11.sp,
            lineHeight = 14.sp,
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel(s.fsScaleModeTitle)
        P2SegmentedBar(
            options = scaleOptions,
            selectedValue = q.scaleMode.ordinal,
            onSelect = { idx ->
                val mode = VideoScaleMode.entries.getOrElse(idx) { VideoScaleMode.Fit }
                onUpdateQuality { it.copy(scaleMode = mode) }
            },
            modifier = Modifier.padding(bottom = 4.dp),
        )

        P2MenuSep()

        P2SectionLabel(s.fsChromaTitle)
        P2SegmentedBar(
            options = chromaOptions,
            selectedValue = if (q.yuv444) 1 else 0,
            onSelect = { v -> onUpdateQuality { it.copy(yuv444 = v == 1) } },
            modifier = Modifier.padding(bottom = 6.dp),
        )

        if (showRouteOption) {
            P2ToggleRow(
                title = s.fsRelayOnlyTitle,
                subtitle = if (pathLabel.isNotEmpty()) {
                    "${s.fsRelayOnlySub} · ${if (s.isEn) "Now: $pathLabel" else "当前：$pathLabel"}"
                } else {
                    s.fsRelayOnlySub
                },
                checked = q.relayOnly,
                onCheckedChange = { on -> onUpdateQuality { it.copy(relayOnly = on) } },
            )
        }

        P2ToggleRow(
            title = s.fsShowStatsHudTitle,
            checked = q.showStatsHud,
            onCheckedChange = { on -> onUpdateQuality { it.copy(showStatsHud = on) } },
        )
    }
}

@Composable
private fun ControlCenterAudioPage(
    audio: AudioState,
    onBack: () -> Unit,
    onSetLossless: (Boolean) -> Unit,
    onSetChannels: (Int) -> Unit,
) {
    val s = RcL10n.current
    val codecOptions = remember(s) {
        listOf(
            0 to s.fsAudioStd,
            1 to s.fsAudioLosslessShort,
        )
    }
    val channelOptions = remember(s) {
        listOf(
            2 to s.fsStereo,
            1 to s.fsMono,
        )
    }
    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsAudioSubTitle, onBack = onBack)

        P2SectionLabel(s.fsAudioCodec)
        P2SegmentedBar(
            options = codecOptions,
            selectedValue = if (audio.lossless) 1 else 0,
            onSelect = { onSetLossless(it == 1) },
            modifier = Modifier.padding(bottom = 10.dp),
        )

        P2SectionLabel(s.fsAudioChannel)
        P2SegmentedBar(
            options = channelOptions,
            selectedValue = audio.channels,
            onSelect = { onSetChannels(it) },
        )
    }
}

@Composable
private fun ControlCenterGamepadPage(
    virtualGamepadOpen: Boolean,
    gamepadDriverStatus: Int,
    gamepadDriverError: String,
    layout: VirtualGamepadLayoutConfig,
    onBack: () -> Unit,
    onToggleGamepad: (Boolean) -> Unit,
    onStartEditLayout: () -> Unit,
    onLayoutChange: (VirtualGamepadLayoutConfig) -> Unit,
    onInstallDriver: () -> Unit,
) {
    val s = RcL10n.current
    val context = LocalContext.current
    var lastPreviewMs by remember { mutableLongStateOf(0L) }

    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsNavGamepadTitle, onBack = onBack)

        P2ToggleRow(
            title = s.fsShowGamepad,
            subtitle = s.fsShowGamepadSub,
            checked = virtualGamepadOpen,
            onCheckedChange = onToggleGamepad,
        )

        val lockForced = layout.pureGamepadMode
        P2ToggleRow(
            title = if (s.isEn) "Lock Touch (No Mouse)" else "防误触锁定（屏蔽鼠标）",
            subtitle = if (lockForced) {
                if (s.isEn) "Locked on in Pure Gamepad mode" else "纯手柄模式下强制开启，防止误触桌面"
            } else {
                if (s.isEn) "Block stray touches outside gamepad buttons" else "拦截空白区触摸，滑出按键也不会甩飞鼠标"
            },
            checked = layout.effectiveLockTouch,
            enabled = !lockForced,
            onCheckedChange = { next ->
                onLayoutChange(layout.copy(lockTouch = next))
            },
        )

        P2ToggleRow(
            title = if (s.isEn) "Pure Gamepad (Black Screen)" else "纯手柄模式（黑屏省电）",
            subtitle = if (s.isEn) "OLED black background, controls only" else "手机纯黑省电只显示按键，无线当手柄用",
            checked = layout.pureGamepadMode,
            onCheckedChange = { next ->
                onLayoutChange(layout.copy(pureGamepadMode = next))
                if (next && !virtualGamepadOpen) {
                    onToggleGamepad(true)
                }
            },
        )

        Spacer(modifier = Modifier.height(6.dp))
        P2ActionRow(
            title = s.fsEditGamepadLayout,
            trailingText = if (s.isEn) "Position · Size · Per-key feel ›" else "位置 · 大小 · 单键手感 ›",
            onClick = onStartEditLayout,
        )
        Spacer(modifier = Modifier.height(6.dp))

        // Overall transparency (0% = fully opaque, 100% = fully transparent)
        val transparency = (1f - layout.alpha).coerceIn(0f, 1f)
        val transparencyPct = (transparency * 100f).roundToInt().coerceIn(0, 100)
        P2GamepadSliderRow(
            label = s.fsGpOpacity,
            valueText = "$transparencyPct%",
            fraction = transparency,
            onFractionChange = { f ->
                onLayoutChange(layout.withAlpha(1f - f.coerceIn(0f, 1f)))
            },
        )

        Spacer(modifier = Modifier.height(6.dp))

        // Game rumble strength (0%–100% / Off) with live preview
        val rumPct = (layout.rumbleStrength * 100f).roundToInt().coerceIn(0, 100)
        P2GamepadSliderRow(
            label = s.fsGpGameRumble,
            valueText = if (rumPct == 0) (if (s.isEn) "Off" else "关") else "$rumPct%",
            fraction = layout.rumbleStrength.coerceIn(0f, 1f),
            onFractionChange = { f ->
                val updated = layout.withRumbleStrength(f)
                onLayoutChange(updated)
                val now = SystemClock.elapsedRealtime()
                if (f > 0.01f && now - lastPreviewMs >= 160L) {
                    lastPreviewMs = now
                    VirtualGamepadHaptics.playRumblePreview(context, f)
                }
            },
        )

        P2MenuSep()

        // Real ViGEmBus driver status row
        val driverSub = when (gamepadDriverStatus) {
            GDRIVER_INSTALLED -> s.fsGpDriverReadySub
            GDRIVER_NOT_INSTALLED -> s.fsGpDriverMissingSub
            GDRIVER_INSTALLING -> s.fsGpDriverInstallingSub
            GDRIVER_FAILED -> gamepadDriverError.ifBlank { s.fsGpDriverFailedSub }
            else -> s.fsGpDriverUnknownSub
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = s.fsGpDriverTitle,
                    color = Color.White,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = driverSub,
                    color = if (gamepadDriverStatus == GDRIVER_FAILED) Color(0xFFFF6961) else Color(0x80EBEBF5),
                    fontSize = 11.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp),
                )
            }
            when (gamepadDriverStatus) {
                GDRIVER_INSTALLED -> {
                    P2StatusBadge(text = s.fsGpDriverReadyBadge, accentGreen = true)
                }
                GDRIVER_NOT_INSTALLED -> {
                    P2PillButton(
                        label = s.btnInstallGamepadDriver,
                        primary = true,
                        onClick = onInstallDriver,
                    )
                }
                GDRIVER_INSTALLING -> {
                    Box(
                        modifier = Modifier
                            .height(28.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color(0x14FFFFFF))
                            .border(0.75.dp, Color(0x1FFFFFFF), RoundedCornerShape(999.dp))
                            .padding(horizontal = 12.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator(
                            color = Color.White,
                            strokeWidth = 2.dp,
                            modifier = Modifier.size(14.dp),
                        )
                    }
                }
                GDRIVER_FAILED -> {
                    P2PillButton(
                        label = s.retry,
                        danger = true,
                        onClick = onInstallDriver,
                    )
                }
                else -> {
                    P2StatusBadge(text = s.fsGpDriverOldBadge, accentGreen = false)
                }
            }
        }
    }
}

@Composable
private fun ControlCenterSecurityPage(
    state: RcUiState,
    onBack: () -> Unit,
    onTogglePrivacyScreen: () -> Unit,
    onToggleAutoPrivacy: () -> Unit,
    onToggleLockOnDisconnect: () -> Unit,
    onSendCtrlAltDel: () -> Unit,
    onDisconnect: () -> Unit,
    onShowToast: (String) -> Unit,
) {
    val s = RcL10n.current
    val canTogglePrivacy = state.sessionPhase == SessionPhase.Connected &&
        state.privacyAllowed &&
        state.pendingPrivacy == null
    val lockForced = state.privacyScreen
    val privacySub = when {
        !state.privacyAllowed -> s.privacyNoPerm
        state.pendingPrivacy == true -> s.privacyStarting
        state.pendingPrivacy == false -> s.privacyStopping
        state.privacyScreen -> s.privacyOnDesc
        else -> s.privacyOffDesc
    }

    Column(modifier = Modifier.fillMaxWidth()) {
        P2SubHeader(title = s.fsNavSecurityTitle, onBack = onBack)

        P2ToggleRow(
            title = s.privacyScreen,
            subtitle = privacySub,
            checked = state.pendingPrivacy ?: state.privacyScreen,
            enabled = canTogglePrivacy,
            onCheckedChange = { onTogglePrivacyScreen() },
        )

        P2ToggleRow(
            title = s.privacyAutoEnable,
            subtitle = if (s.isEn) "Auto-enable privacy screen next time you connect" else "下次连入该主机时自动启用隐私屏",
            checked = state.vdisplayPref.autoPrivacy,
            enabled = state.privacyAllowed,
            onCheckedChange = { onToggleAutoPrivacy() },
        )

        P2ToggleRow(
            title = s.lockOnDisconnect,
            subtitle = when {
                lockForced -> s.fsPrivacyForcedLockSub
                state.hostMac -> s.fsLockOnDiscMacSub
                else -> s.fsLockOnDiscNormalSub
            },
            checked = state.vdisplayPref.lockOnDisconnect || lockForced,
            enabled = state.privacyAllowed && !lockForced,
            lockedBadge = if (lockForced) s.fsPrivacyLockedBadge else null,
            onDisabledClick = if (lockForced) {
                { onShowToast(s.fsPrivacyForcedLockSub) }
            } else {
                null
            },
            onCheckedChange = { onToggleLockOnDisconnect() },
        )

        P2MenuSep()

        if (state.hostMac) {
            P2ActionRow(
                title = s.fsForceQuitMac,
                trailingText = "⌥⌘Esc",
                onClick = onSendCtrlAltDel,
            )
        } else {
            P2ActionRow(
                title = s.fsSendCtrlAltDel,
                trailingText = s.fsSecurityScreenHint,
                onClick = onSendCtrlAltDel,
            )
        }
        Spacer(modifier = Modifier.height(6.dp))
        P2ActionRow(
            title = s.fsDisconnectRemote,
            danger = true,
            trailingIcon = Icons.Rounded.PowerSettingsNew,
            onClick = onDisconnect,
        )
    }
}

@Composable
private fun P2SubHeader(
    title: String,
    onBack: () -> Unit,
) {
    val s = RcL10n.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier
                .height(26.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(Color(0x1AFFFFFF))
                .border(0.75.dp, Color(0x1AFFFFFF), RoundedCornerShape(999.dp))
                .liquidPress(pressedScale = 0.94f, onClick = onBack)
                .padding(start = 5.dp, end = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowLeft,
                contentDescription = null,
                tint = Color.White,
                modifier = Modifier.size(15.dp),
            )
            Text(
                text = s.back,
                color = Color.White,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
        }
        Text(
            text = title,
            color = Color.White,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
    P2MenuSep(verticalPadding = 0.dp)
    Spacer(modifier = Modifier.height(10.dp))
}

@Composable
private fun P2SubHeaderLinkRow(
    left: String,
    right: String,
    onRightClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 2.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = left,
            color = Color(0x8FEBEBF5),
            fontSize = 11.5.sp,
            lineHeight = 14.sp,
            fontWeight = FontWeight.Normal,
            maxLines = 1,
        )
        Spacer(modifier = Modifier.weight(1f))
        Row(
            modifier = Modifier
                .clip(RoundedCornerShape(999.dp))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onRightClick,
                )
                .padding(horizontal = 2.dp, vertical = 1.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = right,
                color = Color(0xBDFFFFFF),
                fontSize = 11.5.sp,
                lineHeight = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 176.dp),
            )
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = Color(0x94FFFFFF),
                modifier = Modifier.size(14.dp),
            )
        }
    }
}

@Composable
private fun P2SectionLabel(text: String) {
    Text(
        text = text,
        color = Color(0x8FEBEBF5),
        fontSize = 11.5.sp,
        lineHeight = 14.sp,
        fontWeight = FontWeight.Normal,
        maxLines = 1,
        modifier = Modifier.padding(start = 2.dp, bottom = 4.dp),
    )
}

@Composable
private fun P2MenuSep(verticalPadding: Dp = 6.dp) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = verticalPadding)
            .height(0.75.dp)
            .background(Color(0x17FFFFFF)),
    )
}

@Composable
private fun P2NavRow(
    icon: ImageVector,
    title: String,
    subtitle: String,
    summary: String,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .liquidPress(pressedScale = 0.98f, onClick = onClick)
            .padding(horizontal = 4.dp, vertical = 5.5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        Box(
            modifier = Modifier
                .size(26.dp)
                .clip(CircleShape)
                .background(Color(0x17FFFFFF)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = Color(0xE6FFFFFF),
                modifier = Modifier.size(14.dp),
            )
        }
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = title,
                color = Color.White,
                fontSize = 13.sp,
                lineHeight = 16.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = subtitle,
                color = Color(0x80EBEBF5),
                fontSize = 10.5.sp,
                lineHeight = 13.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = summary,
                color = Color(0x94EBEBF5),
                fontSize = 11.5.sp,
                lineHeight = 14.sp,
                maxLines = 1,
            )
            Icon(
                imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = Color(0x8CEBEBF5),
                modifier = Modifier.size(14.dp),
            )
        }
    }
}

@Composable
private fun P2ToggleRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    subtitle: String? = null,
    enabled: Boolean = true,
    lockedBadge: String? = null,
    onDisabledClick: (() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .alpha(if (enabled || lockedBadge != null) 1f else 0.55f)
            .then(
                if (!enabled && onDisabledClick != null) {
                    Modifier.clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onDisabledClick,
                    )
                } else {
                    Modifier
                },
            )
            .padding(horizontal = 2.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = title,
                    color = Color.White,
                    fontSize = 13.sp,
                    lineHeight = 16.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (lockedBadge != null) {
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color(0x1AFFFFFF))
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Lock,
                            contentDescription = null,
                            tint = Color(0xC7FFFFFF),
                            modifier = Modifier.size(10.dp),
                        )
                        Text(
                            text = lockedBadge,
                            color = Color(0xC7FFFFFF),
                            fontSize = 10.sp,
                            lineHeight = 12.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                        )
                    }
                }
            }
            if (!subtitle.isNullOrEmpty()) {
                Text(
                    text = subtitle,
                    color = Color(0x80EBEBF5),
                    fontSize = 10.5.sp,
                    lineHeight = 13.5.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 1.dp),
                )
            }
        }
        P2Switch(
            checked = checked,
            enabled = enabled,
            onCheckedChange = onCheckedChange,
            onDisabledClick = onDisabledClick,
        )
    }
}

@Composable
private fun P2ActionRow(
    title: String,
    trailingText: String? = null,
    trailingIcon: ImageVector? = null,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val bg = if (danger) Color(0x14FF453A) else Color(0x0FFFFFFF)
    val border = if (danger) Color(0x33FF453A) else Color(0x14FFFFFF)
    val contentColor = if (danger) Color(0xFFFF6961) else Color.White

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(bg)
            .border(0.75.dp, border, RoundedCornerShape(14.dp))
            .liquidPress(pressedScale = 0.98f, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = title,
            color = contentColor,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (trailingText != null) {
            Text(
                text = trailingText,
                color = contentColor.copy(alpha = 0.58f),
                fontSize = 11.5.sp,
                maxLines = 1,
            )
        }
        if (trailingIcon != null) {
            Icon(
                imageVector = trailingIcon,
                contentDescription = null,
                tint = contentColor,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

@Composable
private fun P2PillButton(
    label: String,
    primary: Boolean = false,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val bg = when {
        primary -> Color.White
        danger -> Color(0x1FFF453A)
        else -> Color(0x1FFFFFFF)
    }
    val border = when {
        primary -> Color.White
        danger -> Color(0x3DFF453A)
        else -> Color(0x24FFFFFF)
    }
    val textColor = when {
        primary -> Color(0xFF111111)
        danger -> Color(0xFFFF6961)
        else -> Color.White
    }
    Box(
        modifier = Modifier
            .height(28.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .border(0.75.dp, border, RoundedCornerShape(999.dp))
            .liquidPress(pressedScale = 0.94f, onClick = onClick)
            .padding(horizontal = 11.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = textColor,
            fontSize = 11.5.sp,
            fontWeight = if (primary) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
private fun P2StatusBadge(
    text: String,
    accentGreen: Boolean,
) {
    val bg = if (accentGreen) Color(0x1F30D158) else Color(0x14FFFFFF)
    val border = if (accentGreen) Color(0x4030D158) else Color(0x1FFFFFFF)
    val color = if (accentGreen) Color(0xFF30D158) else Color(0xD1EBEBF5)
    Box(
        modifier = Modifier
            .height(26.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .border(0.75.dp, border, RoundedCornerShape(999.dp))
            .padding(horizontal = 11.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            color = color,
            fontSize = 11.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
private fun P2Switch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    enabled: Boolean = true,
    onDisabledClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val haptics = LocalHapticFeedback.current
    val trackW = 36.dp
    val trackH = 20.dp
    val pad = 2.dp
    val knobSize = 16.dp
    val track by animateColorAsState(
        targetValue = if (checked) Color(0xE8FFFFFF) else Color(0x22FFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchTrack",
    )
    val rim by animateColorAsState(
        targetValue = if (checked) Color(0x00FFFFFF) else Color(0x2AFFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchRim",
    )
    val knobColor by animateColorAsState(
        targetValue = if (checked) Color(0xFF18191D) else Color(0xB8FFFFFF),
        animationSpec = tween(180),
        label = "p2SwitchKnobColor",
    )
    val knobX by animateDpAsState(
        targetValue = if (checked) trackW - pad * 2 - knobSize else 0.dp,
        animationSpec = spring(dampingRatio = 0.72f, stiffness = 460f),
        label = "p2SwitchKnobX",
    )
    Box(
        modifier = modifier
            .size(width = trackW, height = trackH)
            .alpha(if (enabled) 1f else 0.68f)
            .clip(CircleShape)
            .background(track)
            .border(0.75.dp, rim, CircleShape)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ) {
                if (enabled) {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onCheckedChange(!checked)
                } else {
                    onDisabledClick?.invoke()
                }
            }
            .padding(pad),
    ) {
        Box(
            modifier = Modifier
                .offset(x = knobX)
                .size(knobSize)
                .clip(CircleShape)
                .background(knobColor),
        )
    }
}

@Composable
private fun P2SegmentedBar(
    options: List<Pair<Int, String>>,
    selectedValue: Int,
    onSelect: (Int) -> Unit,
    compactText: Boolean = false,
    modifier: Modifier = Modifier,
) {
    if (options.isEmpty()) return
    val currentOnSelect by rememberUpdatedState(onSelect)
    val haptics = LocalHapticFeedback.current
    val selectedIndex = options.indexOfFirst { it.first == selectedValue }.coerceAtLeast(0)
    val thumbPosState = animateFloatAsState(
        targetValue = selectedIndex.toFloat(),
        animationSpec = spring(dampingRatio = 0.85f, stiffness = Spring.StiffnessMediumLow),
        label = "p2SegThumb",
    )
    val pillShape = RoundedCornerShape(999.dp)
    BoxWithConstraints(
        modifier = modifier
            .fillMaxWidth()
            .height(34.dp)
            .clip(pillShape)
            .background(Color(0x13FFFFFF))
            .border(0.75.dp, Color(0x17FFFFFF), pillShape)
            .padding(3.dp),
    ) {
        val segW = maxWidth / options.size
        Box(
            modifier = Modifier
                .offset { IntOffset((segW.toPx() * thumbPosState.value).roundToInt(), 0) }
                .width(segW)
                .fillMaxHeight()
                .clip(pillShape)
                .background(
                    Brush.verticalGradient(
                        listOf(Color(0x42FFFFFF), Color(0x24FFFFFF)),
                    ),
                )
                .border(0.75.dp, Color(0x38FFFFFF), pillShape),
        )
        Row(modifier = Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
            options.forEachIndexed { i, (value, label) ->
                key(value) {
                    val selected = i == selectedIndex
                    val showSep = i > 0 && i != selectedIndex && i - 1 != selectedIndex
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                            ) {
                                if (!selected) {
                                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                    currentOnSelect(value)
                                }
                            }
                            .padding(horizontal = 3.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (showSep) {
                            Box(
                                modifier = Modifier
                                    .align(Alignment.CenterStart)
                                    .width(0.75.dp)
                                    .height(14.dp)
                                    .background(Color(0x1FFFFFFF)),
                            )
                        }
                        Text(
                            text = label,
                            color = if (selected) Color.White else Color(0xADFFFFFF),
                            fontSize = if (compactText) 11.sp else 11.5.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun P2AudioSliderRow(
    label: String,
    volume: Int,
    active: Boolean,
    mutedAccent: Color,
    onToggleMute: () -> Unit,
    onSetVolume: (Int, Boolean) -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val currentOnSetVolume by rememberUpdatedState(onSetVolume)
    var dragging by remember { mutableStateOf(false) }
    var dragFraction by remember { mutableStateOf(volume / 100f) }

    val shownVolume = if (dragging) (dragFraction * 100f).roundToInt().coerceIn(0, 100) else volume
    val activeFraction = if (dragging) dragFraction.coerceIn(0f, 1f) else (volume / 100f).coerceIn(0f, 1f)
    val isNowActive = if (dragging) shownVolume > 0 else active

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .size(24.dp)
                .clip(CircleShape)
                .liquidPress(pressedScale = 0.88f, onClick = onToggleMute),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = if (isNowActive) {
                    Icons.AutoMirrored.Rounded.VolumeUp
                } else {
                    Icons.AutoMirrored.Rounded.VolumeOff
                },
                contentDescription = label,
                tint = if (isNowActive) RcInk.primary else mutedAccent,
                modifier = Modifier.size(15.dp),
            )
        }
        Text(
            text = label,
            color = Color(0xB8EBEBF5),
            fontSize = 11.5.sp,
            lineHeight = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.width(62.dp),
        )
        P2Slider(
            fraction = activeFraction,
            dragging = dragging,
            accentColor = if (isNowActive) Color(0xFFF5F5F7) else mutedAccent,
            onDragStart = { frac ->
                dragging = true
                dragFraction = frac
                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                currentOnSetVolume((frac * 100f).roundToInt().coerceIn(0, 100), false)
            },
            onDragMove = { frac, changed ->
                dragFraction = frac
                if (changed) {
                    currentOnSetVolume((frac * 100f).roundToInt().coerceIn(0, 100), false)
                }
            },
            onDragEnd = { frac ->
                dragging = false
                dragFraction = frac
                currentOnSetVolume((frac * 100f).roundToInt().coerceIn(0, 100), true)
            },
            modifier = Modifier.weight(1f),
        )
        Text(
            text = "$shownVolume%",
            color = RcInk.primary,
            fontSize = 11.5.sp,
            lineHeight = 14.sp,
            style = TextStyle(fontFeatureSettings = "tnum"),
            textAlign = TextAlign.End,
            maxLines = 1,
            modifier = Modifier.width(34.dp),
        )
    }
}

@Composable
private fun P2GamepadSliderRow(
    label: String,
    valueText: String,
    fraction: Float,
    onFractionChange: (Float) -> Unit,
) {
    val currentOnChange by rememberUpdatedState(onFractionChange)
    var dragging by remember { mutableStateOf(false) }

    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            text = label,
            color = Color(0x8FEBEBF5),
            fontSize = 11.5.sp,
            modifier = Modifier.padding(start = 2.dp),
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            P2Slider(
                fraction = fraction,
                dragging = dragging,
                accentColor = Color(0xFFF5F5F7),
                onDragStart = { frac ->
                    dragging = true
                    currentOnChange(frac)
                },
                onDragMove = { frac, _ ->
                    currentOnChange(frac)
                },
                onDragEnd = { frac ->
                    dragging = false
                    currentOnChange(frac)
                },
                modifier = Modifier.weight(1f),
            )
            Text(
                text = valueText,
                color = RcInk.primary,
                fontSize = 12.sp,
                style = TextStyle(fontFeatureSettings = "tnum"),
                textAlign = TextAlign.End,
                maxLines = 1,
                modifier = Modifier.width(36.dp),
            )
        }
    }
}

@Composable
internal fun P2Slider(
    fraction: Float,
    dragging: Boolean,
    accentColor: Color,
    onDragStart: (Float) -> Unit,
    onDragMove: (Float, Boolean) -> Unit,
    onDragEnd: (Float) -> Unit,
    modifier: Modifier = Modifier,
) {
    val thumbSize = 17.dp
    val trackHeight = 4.dp
    val density = LocalDensity.current
    val thumbRadiusPx = with(density) { (thumbSize / 2).toPx() }
    val currentOnStart by rememberUpdatedState(onDragStart)
    val currentOnMove by rememberUpdatedState(onDragMove)
    val currentOnEnd by rememberUpdatedState(onDragEnd)
    val thumbScale by animateFloatAsState(
        targetValue = if (dragging) 1.12f else 1f,
        animationSpec = spring(dampingRatio = 0.8f, stiffness = Spring.StiffnessMediumLow),
        label = "p2SliderThumb",
    )

    BoxWithConstraints(
        modifier = modifier
            .height(28.dp)
            .pointerInput(thumbRadiusPx) {
                fun xToFraction(xPx: Float): Float {
                    val travel = (size.width.toFloat() - 2f * thumbRadiusPx).coerceAtLeast(1f)
                    return ((xPx - thumbRadiusPx) / travel).coerceIn(0f, 1f)
                }

                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    var lastFrac = xToFraction(down.position.x)
                    var lastPct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                    currentOnStart(lastFrac)
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id }
                                ?: event.changes.firstOrNull()
                                ?: break
                            if (!change.pressed) {
                                change.consume()
                                break
                            }
                            if (change.positionChange() != androidx.compose.ui.geometry.Offset.Zero) {
                                change.consume()
                                lastFrac = xToFraction(change.position.x)
                                val pct = (lastFrac * 100f).roundToInt().coerceIn(0, 100)
                                val changed = pct != lastPct
                                lastPct = pct
                                currentOnMove(lastFrac, changed)
                            }
                        }
                    } finally {
                        currentOnEnd(lastFrac)
                    }
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        val clamped = fraction.coerceIn(0f, 1f)
        val usableWidth = (maxWidth - thumbSize).coerceAtLeast(0.dp)

        Canvas(
            modifier = Modifier
                .fillMaxWidth()
                .height(trackHeight)
                .align(Alignment.Center),
        ) {
            val r = size.height / 2f
            drawRoundRect(
                color = RcInk.fill,
                cornerRadius = CornerRadius(r, r),
                size = size,
            )
            val travelPx = (size.width - 2f * thumbRadiusPx).coerceAtLeast(0f)
            val fillWidth = (thumbRadiusPx + travelPx * clamped).coerceIn(0f, size.width)
            if (clamped > 0f && fillWidth > 0f) {
                drawRoundRect(
                    color = accentColor,
                    cornerRadius = CornerRadius(r, r),
                    size = Size(fillWidth, size.height),
                )
            }
        }

        Box(
            modifier = Modifier
                .offset(x = usableWidth * clamped)
                .size(thumbSize)
                .scale(thumbScale)
                .shadow(3.dp, CircleShape)
                .clip(CircleShape)
                .background(Color.White),
        )
    }
}
