package com.rc.android.input

import android.view.InputDevice
import android.view.KeyEvent
import com.rc.android.ui.MacScan
import com.rc.android.ui.Scan

/**
 * Physical keyboard key remapping for the Windows (Super/Meta) key.
 * On Android / Samsung One UI tablets (e.g. Tab S8+ Book Cover Keyboard), the OS often intercepts
 * physical Meta/Search before the app sees it. Remapping Right Alt, CapsLock, or Right Ctrl to
 * Windows Left-Win (0xE05B) lets users both tap Start Menu and hold arbitrary Win+<key> chords.
 */
enum class WinKeyRemap(val prefValue: String) {
    Default("default"),
    RightAlt("ralt"),
    CapsLock("caps"),
    RightCtrl("rctrl"),
    ;

    companion object {
        fun fromPref(raw: String?): WinKeyRemap = when (raw) {
            "ralt" -> RightAlt
            "caps" -> CapsLock
            "rctrl" -> RightCtrl
            else -> Default
        }
    }
}

data class KeyboardShortcutConfig(
    val moonlightShortcuts: Boolean = true,
    val winKeyRemap: WinKeyRemap = WinKeyRemap.Default,
    val hostMac: Boolean = false,
)

sealed interface KeyMapperAction {
    data class SendKey(val scan: Int, val down: Boolean) : KeyMapperAction
    data class TapKey(val scan: Int) : KeyMapperAction
    data class TapChord(val scans: List<Int>) : KeyMapperAction
    data object ToggleStreamMenu : KeyMapperAction
}

/**
 * Pure, stateful mapper for physical keyboards (POGO Book Cover, Bluetooth, USB) in Fullscreen:
 *
 * 1. Dedicated Win-key remap ([WinKeyRemap]):
 *    - Right Alt / CapsLock / Right Ctrl -> Left Win (`0xE05B`, or Command `0x1D` on Mac)
 *    - Tracks pressed remapped keys so key-up always releases the exact scan code sent on key-down.
 *
 * 2. Moonlight keyboard shortcuts ([KeyboardShortcutConfig.moonlightShortcuts]):
 *    - Physical Home (`KEYCODE_MOVE_HOME` / `KEYCODE_HOME`) -> `Esc` (and acts as `Esc` chord prefix)
 *    - `Esc + 1..9, 0, -, =` -> `F1..F12`
 *    - `Esc + Q` -> open/close Fullscreen streaming menu (Control Center)
 *    - `Esc + W / Tab / D / E / L / R / S / X` -> Win tap / Alt+Tab / Win+D / Win+E / Win+L / Win+R / Win+Shift+S / Win+X
 *    - Standalone `Esc` tap (released without chord) -> clean `Esc` tap; holding Ctrl/Alt/Shift + Esc
 *      forwards `Esc` immediately so `Ctrl+Shift+Esc` and `Alt+Esc` have zero delay.
 *    - Android Screenshot key (`KEYCODE_SYSRQ`) -> `Win+Shift+S` (or `Cmd+Shift+4` on Mac)
 *    - Android Media Previous / Play-Pause / Next -> `F5` / `F10` / `F11`
 *
 * 3. Samsung POGO Language / IME switch key -> `Win+Space` (or `Ctrl+Space` on Mac).
 */
class PhysicalKeyboardMapper {
    private var escHeld: Boolean = false
    private var escHeldKeyCode: Int = 0
    private var escUsedAsChord: Boolean = false
    private val activeEscChordScans = HashMap<Int, Int>(4)
    private val activeEscConsumedKeys = HashSet<Int>(4)
    private val activeDirectScans = HashMap<Int, Int>(8)

    fun reset() {
        escHeld = false
        escHeldKeyCode = 0
        escUsedAsChord = false
        activeEscChordScans.clear()
        activeEscConsumedKeys.clear()
        activeDirectScans.clear()
    }

    /**
     * Handles a single Android physical key event.
     * Returns `null` if the key is unmapped and should fall through to Android default handling,
     * or a (possibly empty) list of [KeyMapperAction]s when the event is consumed.
     */
    fun onKeyEvent(
        keyCode: Int,
        isDown: Boolean,
        repeatCount: Int,
        hasModifierHeld: Boolean,
        config: KeyboardShortcutConfig,
    ): List<KeyMapperAction>? {
        val actions = ArrayList<KeyMapperAction>(4)

        // 1. Samsung POGO / hardware Language switch key -> Win+Space (Ctrl+Space on Mac)
        if (keyCode == KeyEvent.KEYCODE_LANGUAGE_SWITCH || keyCode == KeyEvent.KEYCODE_SWITCH_CHARSET) {
            if (isDown && repeatCount == 0) {
                val mod = if (config.hostMac) MacScan.CONTROL else Scan.WIN
                actions.add(KeyMapperAction.TapChord(listOf(mod, Scan.SPACE)))
            }
            return actions
        }

        // 2. Release any previously remapped/consumed Esc-chord key cleanly even if Esc was released first.
        if (!isDown) {
            val chordScan = activeEscChordScans.remove(keyCode)
            if (chordScan != null) {
                actions.add(KeyMapperAction.SendKey(chordScan, false))
                return actions
            }
            if (activeEscConsumedKeys.remove(keyCode)) {
                return actions
            }
        }

        // 3. Moonlight Esc / Home prefix handling
        val isEscOrMappedHome = keyCode == KeyEvent.KEYCODE_ESCAPE ||
            (config.moonlightShortcuts && (keyCode == KeyEvent.KEYCODE_MOVE_HOME || keyCode == KeyEvent.KEYCODE_HOME))

        if (config.moonlightShortcuts && isEscOrMappedHome) {
            if (isDown) {
                // Already active as Esc prefix (auto-repeat while holding Esc waiting for chord)
                if (escHeld && escHeldKeyCode == keyCode) {
                    return actions
                }
                // Ctrl+Shift+Esc / Alt+Esc: send Esc immediately without prefix buffering
                if (hasModifierHeld && !escHeld) {
                    activeDirectScans[keyCode] = Scan.ESC
                    actions.add(KeyMapperAction.SendKey(Scan.ESC, true))
                    return actions
                }
                if (!escHeld) {
                    escHeld = true
                    escHeldKeyCode = keyCode
                    escUsedAsChord = false
                    return actions
                }
            } else {
                if (escHeld && escHeldKeyCode == keyCode) {
                    val used = escUsedAsChord
                    escHeld = false
                    escHeldKeyCode = 0
                    escUsedAsChord = false
                    if (!used) {
                        actions.add(KeyMapperAction.TapKey(Scan.ESC))
                    }
                    return actions
                }
                // Key-up for an immediate Esc sent while a modifier was held
                val prevScan = activeDirectScans.remove(keyCode)
                if (prevScan != null) {
                    actions.add(KeyMapperAction.SendKey(prevScan, false))
                    return actions
                }
            }
        }

        // 4. While Esc (or Home-as-Esc) is held, check Moonlight & Windows chord table
        if (config.moonlightShortcuts && escHeld) {
            val fScan = escChordFunctionScan(keyCode)
            if (fScan != null) {
                escUsedAsChord = true
                if (isDown) {
                    activeEscChordScans[keyCode] = fScan
                    actions.add(KeyMapperAction.SendKey(fScan, true))
                }
                return actions
            }
            if (keyCode == KeyEvent.KEYCODE_Q) {
                escUsedAsChord = true
                if (isDown && repeatCount == 0) {
                    activeEscConsumedKeys.add(keyCode)
                    actions.add(KeyMapperAction.ToggleStreamMenu)
                }
                return actions
            }
            val winChord = escChordSystemAction(keyCode, config.hostMac)
            if (winChord != null) {
                escUsedAsChord = true
                if (isDown && repeatCount == 0) {
                    activeEscConsumedKeys.add(keyCode)
                    actions.add(winChord)
                }
                return actions
            }
            // Fast key rollover (e.g. Vim/gaming Esc -> letter before Esc lifts): flush standalone Esc first
            if (isDown && !escUsedAsChord) {
                escUsedAsChord = true
                actions.add(KeyMapperAction.TapKey(Scan.ESC))
            }
        }

        // 5. Moonlight Screenshot key (SYSRQ -> Win+Shift+S / Mac Cmd+Shift+4) and Media keys (-> F5/F10/F11)
        if (config.moonlightShortcuts) {
            if (keyCode == KeyEvent.KEYCODE_SYSRQ) {
                if (isDown && repeatCount == 0) {
                    if (config.hostMac) {
                        actions.add(KeyMapperAction.TapChord(listOf(MacScan.COMMAND, Scan.SHIFT, 0x05))) // Cmd+Shift+4
                    } else {
                        actions.add(KeyMapperAction.TapChord(listOf(Scan.WIN, Scan.SHIFT, 0x1F))) // Win+Shift+S
                    }
                }
                return actions
            }
            val mediaScan = moonlightMediaScan(keyCode)
            if (mediaScan != null) {
                if (isDown) {
                    activeDirectScans[keyCode] = mediaScan
                    actions.add(KeyMapperAction.SendKey(mediaScan, true))
                } else {
                    val prev = activeDirectScans.remove(keyCode) ?: mediaScan
                    actions.add(KeyMapperAction.SendKey(prev, false))
                }
                return actions
            }
        }

        // 6. Standard key + Win-key remapping
        if (!isDown) {
            val prev = activeDirectScans.remove(keyCode)
            if (prev != null) {
                actions.add(KeyMapperAction.SendKey(prev, false))
                return actions
            }
        }

        val scan = resolveRemappedScan(keyCode, config)
        if (scan == 0) {
            return if (actions.isEmpty()) null else actions
        }
        if (isDown) {
            activeDirectScans[keyCode] = scan
            actions.add(KeyMapperAction.SendKey(scan, true))
        } else {
            actions.add(KeyMapperAction.SendKey(scan, false))
        }
        return actions
    }

    private fun resolveRemappedScan(keyCode: Int, config: KeyboardShortcutConfig): Int {
        val winScan = if (config.hostMac) MacScan.COMMAND else Scan.WIN
        when (config.winKeyRemap) {
            WinKeyRemap.RightAlt -> if (keyCode == KeyEvent.KEYCODE_ALT_RIGHT) return winScan
            WinKeyRemap.CapsLock -> if (keyCode == KeyEvent.KEYCODE_CAPS_LOCK) return winScan
            WinKeyRemap.RightCtrl -> if (keyCode == KeyEvent.KEYCODE_CTRL_RIGHT) return winScan
            WinKeyRemap.Default -> Unit
        }
        return androidKeyToWindowsScan(keyCode)
    }

    companion object {
        fun isPhysicalFullKeyboard(deviceId: Int, isVirtual: Boolean, keyboardType: Int): Boolean =
            deviceId > 0 && !isVirtual && keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC

        fun hasConnectedPhysicalKeyboard(): Boolean =
            InputDevice.getDeviceIds().any { id ->
                val dev = InputDevice.getDevice(id)
                dev != null && isPhysicalFullKeyboard(dev.id, dev.isVirtual, dev.keyboardType)
            }

        fun shouldShowVirtualScrollWheel(
            userEnabled: Boolean,
            hasPhysicalKeyboard: Boolean,
            menuExpanded: Boolean,
            virtualGamepadOpen: Boolean,
        ): Boolean = userEnabled && !hasPhysicalKeyboard && !menuExpanded && !virtualGamepadOpen

        internal fun escChordFunctionScan(keyCode: Int): Int? = when (keyCode) {
            KeyEvent.KEYCODE_1 -> Scan.f(1)
            KeyEvent.KEYCODE_2 -> Scan.f(2)
            KeyEvent.KEYCODE_3 -> Scan.f(3)
            KeyEvent.KEYCODE_4 -> Scan.f(4)
            KeyEvent.KEYCODE_5 -> Scan.f(5)
            KeyEvent.KEYCODE_6 -> Scan.f(6)
            KeyEvent.KEYCODE_7 -> Scan.f(7)
            KeyEvent.KEYCODE_8 -> Scan.f(8)
            KeyEvent.KEYCODE_9 -> Scan.f(9)
            KeyEvent.KEYCODE_0 -> Scan.f(10)
            KeyEvent.KEYCODE_MINUS -> Scan.f(11)
            KeyEvent.KEYCODE_EQUALS -> Scan.f(12)
            else -> null
        }

        internal fun escChordSystemAction(keyCode: Int, hostMac: Boolean): KeyMapperAction? {
            val superScan = if (hostMac) MacScan.COMMAND else Scan.WIN
            return when (keyCode) {
                KeyEvent.KEYCODE_W -> KeyMapperAction.TapKey(superScan)
                KeyEvent.KEYCODE_TAB -> KeyMapperAction.TapChord(
                    listOf(if (hostMac) MacScan.COMMAND else Scan.ALT, Scan.TAB),
                )
                KeyEvent.KEYCODE_D -> KeyMapperAction.TapChord(listOf(superScan, 0x20)) // Win+D
                KeyEvent.KEYCODE_E -> KeyMapperAction.TapChord(listOf(superScan, 0x12)) // Win+E
                KeyEvent.KEYCODE_L -> KeyMapperAction.TapChord(listOf(superScan, 0x26)) // Win+L
                KeyEvent.KEYCODE_R -> KeyMapperAction.TapChord(listOf(superScan, 0x13)) // Win+R
                KeyEvent.KEYCODE_S -> if (hostMac) {
                    KeyMapperAction.TapChord(listOf(MacScan.COMMAND, Scan.SHIFT, 0x05))
                } else {
                    KeyMapperAction.TapChord(listOf(Scan.WIN, Scan.SHIFT, 0x1F)) // Win+Shift+S
                }
                KeyEvent.KEYCODE_X -> KeyMapperAction.TapChord(listOf(superScan, 0x2D)) // Win+X
                else -> null
            }
        }

        internal fun moonlightMediaScan(keyCode: Int): Int? = when (keyCode) {
            KeyEvent.KEYCODE_MEDIA_PREVIOUS -> Scan.f(5) // F5
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
            KeyEvent.KEYCODE_MEDIA_PLAY,
            KeyEvent.KEYCODE_MEDIA_PAUSE,
            -> Scan.f(10) // F10
            KeyEvent.KEYCODE_MEDIA_NEXT -> Scan.f(11) // F11
            else -> null
        }

        fun androidKeyToWindowsScan(keyCode: Int): Int = when (keyCode) {
            KeyEvent.KEYCODE_ESCAPE -> 0x01
            KeyEvent.KEYCODE_1 -> 0x02
            KeyEvent.KEYCODE_2 -> 0x03
            KeyEvent.KEYCODE_3 -> 0x04
            KeyEvent.KEYCODE_4 -> 0x05
            KeyEvent.KEYCODE_5 -> 0x06
            KeyEvent.KEYCODE_6 -> 0x07
            KeyEvent.KEYCODE_7 -> 0x08
            KeyEvent.KEYCODE_8 -> 0x09
            KeyEvent.KEYCODE_9 -> 0x0A
            KeyEvent.KEYCODE_0 -> 0x0B
            KeyEvent.KEYCODE_MINUS -> 0x0C
            KeyEvent.KEYCODE_EQUALS -> 0x0D
            KeyEvent.KEYCODE_DEL -> 0x0E
            KeyEvent.KEYCODE_TAB -> 0x0F
            KeyEvent.KEYCODE_Q -> 0x10
            KeyEvent.KEYCODE_W -> 0x11
            KeyEvent.KEYCODE_E -> 0x12
            KeyEvent.KEYCODE_R -> 0x13
            KeyEvent.KEYCODE_T -> 0x14
            KeyEvent.KEYCODE_Y -> 0x15
            KeyEvent.KEYCODE_U -> 0x16
            KeyEvent.KEYCODE_I -> 0x17
            KeyEvent.KEYCODE_O -> 0x18
            KeyEvent.KEYCODE_P -> 0x19
            KeyEvent.KEYCODE_LEFT_BRACKET -> 0x1A
            KeyEvent.KEYCODE_RIGHT_BRACKET -> 0x1B
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> 0x1C
            KeyEvent.KEYCODE_CTRL_LEFT -> 0x1D
            KeyEvent.KEYCODE_A -> 0x1E
            KeyEvent.KEYCODE_S -> 0x1F
            KeyEvent.KEYCODE_D -> 0x20
            KeyEvent.KEYCODE_F -> 0x21
            KeyEvent.KEYCODE_G -> 0x22
            KeyEvent.KEYCODE_H -> 0x23
            KeyEvent.KEYCODE_J -> 0x24
            KeyEvent.KEYCODE_K -> 0x25
            KeyEvent.KEYCODE_L -> 0x26
            KeyEvent.KEYCODE_SEMICOLON -> 0x27
            KeyEvent.KEYCODE_APOSTROPHE -> 0x28
            KeyEvent.KEYCODE_GRAVE -> 0x29
            KeyEvent.KEYCODE_SHIFT_LEFT -> 0x2A
            KeyEvent.KEYCODE_BACKSLASH -> 0x2B
            KeyEvent.KEYCODE_Z -> 0x2C
            KeyEvent.KEYCODE_X -> 0x2D
            KeyEvent.KEYCODE_C -> 0x2E
            KeyEvent.KEYCODE_V -> 0x2F
            KeyEvent.KEYCODE_B -> 0x30
            KeyEvent.KEYCODE_N -> 0x31
            KeyEvent.KEYCODE_M -> 0x32
            KeyEvent.KEYCODE_COMMA -> 0x33
            KeyEvent.KEYCODE_PERIOD -> 0x34
            KeyEvent.KEYCODE_SLASH -> 0x35
            KeyEvent.KEYCODE_SHIFT_RIGHT -> 0x36
            KeyEvent.KEYCODE_ALT_LEFT -> 0x38
            KeyEvent.KEYCODE_SPACE -> 0x39
            KeyEvent.KEYCODE_CAPS_LOCK -> 0x3A
            KeyEvent.KEYCODE_F1 -> 0x3B
            KeyEvent.KEYCODE_F2 -> 0x3C
            KeyEvent.KEYCODE_F3 -> 0x3D
            KeyEvent.KEYCODE_F4 -> 0x3E
            KeyEvent.KEYCODE_F5 -> 0x3F
            KeyEvent.KEYCODE_F6 -> 0x40
            KeyEvent.KEYCODE_F7 -> 0x41
            KeyEvent.KEYCODE_F8 -> 0x42
            KeyEvent.KEYCODE_F9 -> 0x43
            KeyEvent.KEYCODE_F10 -> 0x44
            KeyEvent.KEYCODE_F11 -> 0x57
            KeyEvent.KEYCODE_F12 -> 0x58
            KeyEvent.KEYCODE_CTRL_RIGHT -> 0xE01D
            KeyEvent.KEYCODE_ALT_RIGHT -> 0xE038
            KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_SEARCH -> 0xE05B
            KeyEvent.KEYCODE_META_RIGHT -> 0xE05C
            KeyEvent.KEYCODE_MENU -> 0xE05D
            KeyEvent.KEYCODE_SYSRQ -> 0xE037
            KeyEvent.KEYCODE_SCROLL_LOCK -> 0x46
            KeyEvent.KEYCODE_BREAK -> 0x45
            KeyEvent.KEYCODE_NUM_LOCK -> 0xE045
            KeyEvent.KEYCODE_NUMPAD_0 -> 0x52
            KeyEvent.KEYCODE_NUMPAD_1 -> 0x4F
            KeyEvent.KEYCODE_NUMPAD_2 -> 0x50
            KeyEvent.KEYCODE_NUMPAD_3 -> 0x51
            KeyEvent.KEYCODE_NUMPAD_4 -> 0x4B
            KeyEvent.KEYCODE_NUMPAD_5 -> 0x4C
            KeyEvent.KEYCODE_NUMPAD_6 -> 0x4D
            KeyEvent.KEYCODE_NUMPAD_7 -> 0x47
            KeyEvent.KEYCODE_NUMPAD_8 -> 0x48
            KeyEvent.KEYCODE_NUMPAD_9 -> 0x49
            KeyEvent.KEYCODE_NUMPAD_ADD -> 0x4E
            KeyEvent.KEYCODE_NUMPAD_SUBTRACT -> 0x4A
            KeyEvent.KEYCODE_NUMPAD_MULTIPLY -> 0x37
            KeyEvent.KEYCODE_NUMPAD_DIVIDE -> 0xE035
            KeyEvent.KEYCODE_NUMPAD_DOT -> 0x53
            KeyEvent.KEYCODE_NUMPAD_EQUALS -> 0x0D
            KeyEvent.KEYCODE_DPAD_UP -> 0xE048
            KeyEvent.KEYCODE_DPAD_DOWN -> 0xE050
            KeyEvent.KEYCODE_DPAD_LEFT -> 0xE04B
            KeyEvent.KEYCODE_DPAD_RIGHT -> 0xE04D
            KeyEvent.KEYCODE_MOVE_HOME -> 0xE047
            KeyEvent.KEYCODE_MOVE_END -> 0xE04F
            KeyEvent.KEYCODE_PAGE_UP -> 0xE049
            KeyEvent.KEYCODE_PAGE_DOWN -> 0xE051
            KeyEvent.KEYCODE_INSERT -> 0xE052
            KeyEvent.KEYCODE_FORWARD_DEL -> 0xE053
            else -> 0
        }
    }
}
