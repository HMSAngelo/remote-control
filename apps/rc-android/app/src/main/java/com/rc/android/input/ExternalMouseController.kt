package com.rc.android.input

/**
 * Pure state machine for external Bluetooth / USB mouse input on Android.
 *
 * Host mouse button indices match `apps/remote-control/src/inject.rs` and `apps/rc-ios`:
 * - 0: Left (primary)
 * - 1: Right (secondary)
 * - 2: Middle (tertiary)
 * - 3: X1 (back)
 * - 4: X2 (forward)
 *
 * Handles:
 * 1. Exact button-set diffing for single clicks, drags, and chorded multi-button presses.
 * 2. Fallback to left click when a mouse reports an empty button mask on ACTION_DOWN.
 * 3. Deduplicating / translating Android OEM `KEYCODE_BACK` (and `KEYCODE_FORWARD`) events
 *    emitted from `InputDevice.SOURCE_MOUSE` so right-clicking never exits Fullscreen to Hub
 *    and ROMs that only emit `KEYCODE_BACK` for mouse right-click still trigger Windows right-click.
 */
object ExternalMouseButtons {
    const val HOST_LEFT = 0
    const val HOST_RIGHT = 1
    const val HOST_MIDDLE = 2
    const val HOST_X1 = 3
    const val HOST_X2 = 4

    fun fromFlags(
        primary: Boolean,
        secondary: Boolean,
        tertiary: Boolean,
        back: Boolean,
        forward: Boolean,
    ): Set<Int> {
        if (!primary && !secondary && !tertiary && !back && !forward) return emptySet()
        val result = LinkedHashSet<Int>(2)
        if (primary) result.add(HOST_LEFT)
        if (secondary) result.add(HOST_RIGHT)
        if (tertiary) result.add(HOST_MIDDLE)
        if (back) result.add(HOST_X1)
        if (forward) result.add(HOST_X2)
        return result
    }

    /** Converts Android `MotionEvent.BUTTON_*` bitmasks (1=PRIMARY, 2=SECONDARY, 4=TERTIARY, 8=BACK, 16=FORWARD). */
    fun fromAndroidMask(mask: Int): Set<Int> = fromFlags(
        primary = (mask and 1) != 0,
        secondary = (mask and 2) != 0,
        tertiary = (mask and 4) != 0,
        back = (mask and 8) != 0,
        forward = (mask and 16) != 0,
    )
}

/**
 * Synchronous snapshot of the live Android `MotionEvent` recorded in `Activity.dispatchTouchEvent`
 * and `Activity.dispatchGenericMotionEvent` right before Jetpack Compose dispatches it.
 *
 * Necessary because Android 14+ `TouchpadInputMapper` (e.g. Samsung Galaxy Tab S8+ Book Cover
 * POGO Trackpad on One UI 6.1) emits `SOURCE_MOUSE` events with `TOOL_TYPE_FINGER`, which
 * Jetpack Compose's `MotionEventAdapter` maps to `PointerType.Touch` instead of `PointerType.Mouse`,
 * and also emits touchpad two-finger scroll/pinch via `CLASSIFICATION_TWO_FINGER_SWIPE` /
 * `CLASSIFICATION_PINCH`.
 */
data class ExternalPointerMotionMeta(
    val isExternalPointer: Boolean = false,
    val isRawTouchpad: Boolean = false,
    val isTwoFingerSwipe: Boolean = false,
    val isPinch: Boolean = false,
    val rawButtonMask: Int = 0,
    val gestureScrollX: Float = 0f,
    val gestureScrollY: Float = 0f,
    val pinchScaleFactor: Float = 1f,
    val actionMasked: Int = 0,
    val eventTimeMs: Long = 0L,
)

class ExternalMouseState(
    private val backKeyDedupWindowMs: Long = 300L,
) {
    private val heldButtons = LinkedHashSet<Int>()
    private var lastSecondaryOrBackMotionMs: Long = Long.MIN_VALUE / 4
    private var lastForwardMotionMs: Long = Long.MIN_VALUE / 4
    private var syntheticRightKeyDown: Boolean = false
    private var syntheticForwardKeyDown: Boolean = false

    @Volatile
    var currentMotionMeta: ExternalPointerMotionMeta = ExternalPointerMotionMeta()
        private set

    fun updateMotionMeta(meta: ExternalPointerMotionMeta) {
        currentMotionMeta = meta
    }

    fun clearMotionMeta() {
        currentMotionMeta = ExternalPointerMotionMeta()
    }

    /**
     * True when the currently dispatched Compose pointer change comes from a hardware mouse or
     * external/POGO touchpad — including Android 14+ touchpads reporting `SOURCE_MOUSE` with
     * `TOOL_TYPE_FINGER` (which Compose labels `PointerType.Touch`). Never matches stylus/eraser.
     */
    fun isCurrentPointerExternal(isMouseToolType: Boolean, isStylusOrEraser: Boolean): Boolean {
        if (isStylusOrEraser) return false
        return isMouseToolType || currentMotionMeta.isExternalPointer
    }

    /**
     * Idempotently applies `MotionEvent.ACTION_BUTTON_PRESS` / `ACTION_BUTTON_RELEASE`, which
     * `AndroidComposeView.dispatchGenericMotionEvent` does not forward to `pointerInput`.
     * If `ACTION_DOWN`/`ACTION_UP` already synchronized the same button set, `syncButtons` emits
     * zero duplicate wire packets; if an OEM touchpad emits button-only right-clicks, this ensures
     * Windows receives them immediately.
     */
    fun syncActionButton(
        actionButtonMask: Int,
        pressed: Boolean,
        fullButtonMask: Int,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        val actionSet = ExternalMouseButtons.fromAndroidMask(actionButtonMask)
        val fullSet = ExternalMouseButtons.fromAndroidMask(fullButtonMask)
        if (ExternalMouseButtons.HOST_RIGHT in actionSet || ExternalMouseButtons.HOST_X1 in actionSet ||
            ExternalMouseButtons.HOST_RIGHT in fullSet || ExternalMouseButtons.HOST_X1 in fullSet
        ) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in actionSet || ExternalMouseButtons.HOST_X2 in fullSet) {
            lastForwardMotionMs = nowMs
        }
        if (pressed) {
            val target = if (fullSet.isNotEmpty()) fullSet + actionSet else heldButtons + actionSet
            if (target.isNotEmpty()) {
                syncButtons(target, sendMouseButton)
            }
        } else {
            val target = if (fullButtonMask == 0) emptySet() else fullSet - actionSet
            syncButtons(target, sendMouseButton)
        }
    }

    fun currentHeldButtons(): Set<Int> = heldButtons.toSet()

    fun recordSecondaryOrBackMotion(nowMs: Long) {
        lastSecondaryOrBackMotionMs = nowMs
    }

    fun recordForwardMotion(nowMs: Long) {
        lastForwardMotionMs = nowMs
    }

    private fun syncButtons(
        target: Set<Int>,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        val toRelease = heldButtons.filter { it !in target }.sorted()
        for (b in toRelease) {
            sendMouseButton(b, false)
        }
        val toPress = target.filter { it !in heldButtons }.sorted()
        for (b in toPress) {
            sendMouseButton(b, true)
        }
        heldButtons.clear()
        heldButtons.addAll(target)
    }

    fun onPress(
        buttons: Set<Int>,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        if (ExternalMouseButtons.HOST_RIGHT in buttons || ExternalMouseButtons.HOST_X1 in buttons) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in buttons) {
            lastForwardMotionMs = nowMs
        }
        val effective = if (buttons.isEmpty()) setOf(ExternalMouseButtons.HOST_LEFT) else buttons
        syncButtons(effective, sendMouseButton)
    }

    fun onMove(
        pressed: Boolean,
        buttons: Set<Int>,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        if (ExternalMouseButtons.HOST_RIGHT in buttons || ExternalMouseButtons.HOST_X1 in buttons) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in buttons) {
            lastForwardMotionMs = nowMs
        }
        if (pressed) {
            if (buttons.isNotEmpty() && buttons != heldButtons) {
                syncButtons(buttons, sendMouseButton)
            }
        } else if (heldButtons.isNotEmpty()) {
            syncButtons(emptySet(), sendMouseButton)
        }
    }

    fun onRelease(
        stillPressed: Boolean,
        buttons: Set<Int>,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ) {
        if (
            ExternalMouseButtons.HOST_RIGHT in heldButtons ||
            ExternalMouseButtons.HOST_X1 in heldButtons ||
            ExternalMouseButtons.HOST_RIGHT in buttons ||
            ExternalMouseButtons.HOST_X1 in buttons
        ) {
            lastSecondaryOrBackMotionMs = nowMs
        }
        if (ExternalMouseButtons.HOST_X2 in heldButtons || ExternalMouseButtons.HOST_X2 in buttons) {
            lastForwardMotionMs = nowMs
        }
        val target = if (!stillPressed) emptySet() else buttons
        syncButtons(target, sendMouseButton)
    }

    /**
     * Handles `KeyEvent.KEYCODE_BACK` originating from `InputDevice.SOURCE_MOUSE` while in
     * Fullscreen. Always returns `true` so a mouse button never kicks the user back to Hub.
     *
     * - If a real `BUTTON_SECONDARY` / `BUTTON_BACK` MotionEvent was recently handled, this
     *   system-synthesized Back key is swallowed to avoid double-clicking.
     * - Otherwise (ROMs/mice that map right-click exclusively to `KEYCODE_BACK`), translates
     *   the key press/release into Windows right-click (`button = 1`).
     */
    fun handleMouseBackKey(
        isDown: Boolean,
        isRepeat: Boolean,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ): Boolean {
        if (isDown) {
            if (isRepeat) return true
            val recentMotion = (nowMs - lastSecondaryOrBackMotionMs) in 0L..backKeyDedupWindowMs
            val alreadyHeld =
                ExternalMouseButtons.HOST_RIGHT in heldButtons ||
                    ExternalMouseButtons.HOST_X1 in heldButtons
            if (recentMotion || alreadyHeld) {
                return true
            }
            if (!syntheticRightKeyDown) {
                syntheticRightKeyDown = true
                sendMouseButton(ExternalMouseButtons.HOST_RIGHT, true)
            }
            return true
        } else {
            if (syntheticRightKeyDown) {
                syntheticRightKeyDown = false
                sendMouseButton(ExternalMouseButtons.HOST_RIGHT, false)
            }
            return true
        }
    }

    fun handleMouseForwardKey(
        isDown: Boolean,
        isRepeat: Boolean,
        nowMs: Long,
        sendMouseButton: (Int, Boolean) -> Unit,
    ): Boolean {
        if (isDown) {
            if (isRepeat) return true
            val recentMotion = (nowMs - lastForwardMotionMs) in 0L..backKeyDedupWindowMs
            val alreadyHeld = ExternalMouseButtons.HOST_X2 in heldButtons
            if (recentMotion || alreadyHeld) {
                return true
            }
            if (!syntheticForwardKeyDown) {
                syntheticForwardKeyDown = true
                sendMouseButton(ExternalMouseButtons.HOST_X2, true)
            }
            return true
        } else {
            if (syntheticForwardKeyDown) {
                syntheticForwardKeyDown = false
                sendMouseButton(ExternalMouseButtons.HOST_X2, false)
            }
            return true
        }
    }

    fun releaseAll(sendMouseButton: (Int, Boolean) -> Unit) {
        clearMotionMeta()
        if (heldButtons.isNotEmpty()) {
            syncButtons(emptySet(), sendMouseButton)
        }
        if (syntheticRightKeyDown) {
            syntheticRightKeyDown = false
            sendMouseButton(ExternalMouseButtons.HOST_RIGHT, false)
        }
        if (syntheticForwardKeyDown) {
            syntheticForwardKeyDown = false
            sendMouseButton(ExternalMouseButtons.HOST_X2, false)
        }
    }
}
