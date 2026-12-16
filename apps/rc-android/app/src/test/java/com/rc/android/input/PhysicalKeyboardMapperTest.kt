package com.rc.android.input

import android.view.InputDevice
import android.view.KeyEvent
import com.rc.android.ui.MacScan
import com.rc.android.ui.Scan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PhysicalKeyboardMapperTest {

    private val defaultCfg = KeyboardShortcutConfig(
        moonlightShortcuts = true,
        winKeyRemap = WinKeyRemap.Default,
        hostMac = false,
    )

    @Test
    fun standaloneEscAndHomeTapEmitEsc() {
        val mapper = PhysicalKeyboardMapper()
        // Esc down buffers while waiting for chord; up emits clean TapKey(ESC)
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, true, 0, false, defaultCfg))
        assertEquals(
            listOf(KeyMapperAction.TapKey(Scan.ESC)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, false, 0, false, defaultCfg),
        )

        // Home key maps to Esc when Moonlight shortcuts are enabled
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_MOVE_HOME, true, 0, false, defaultCfg))
        assertEquals(
            listOf(KeyMapperAction.TapKey(Scan.ESC)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_MOVE_HOME, false, 0, false, defaultCfg),
        )
    }

    @Test
    fun escPlusNumberAndSymbolsMapToF1ThroughF12() {
        val mapper = PhysicalKeyboardMapper()
        val pairs = listOf(
            KeyEvent.KEYCODE_1 to Scan.f(1),
            KeyEvent.KEYCODE_2 to Scan.f(2),
            KeyEvent.KEYCODE_3 to Scan.f(3),
            KeyEvent.KEYCODE_4 to Scan.f(4),
            KeyEvent.KEYCODE_5 to Scan.f(5),
            KeyEvent.KEYCODE_6 to Scan.f(6),
            KeyEvent.KEYCODE_7 to Scan.f(7),
            KeyEvent.KEYCODE_8 to Scan.f(8),
            KeyEvent.KEYCODE_9 to Scan.f(9),
            KeyEvent.KEYCODE_0 to Scan.f(10),
            KeyEvent.KEYCODE_MINUS to Scan.f(11),
            KeyEvent.KEYCODE_EQUALS to Scan.f(12),
        )
        for ((keyCode, expectedF) in pairs) {
            assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, true, 0, false, defaultCfg))
            assertEquals(
                listOf(KeyMapperAction.SendKey(expectedF, true)),
                mapper.onKeyEvent(keyCode, true, 0, false, defaultCfg),
            )
            // Release Esc BEFORE releasing the F-key: F-key up must still release expectedF cleanly.
            assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, false, 0, false, defaultCfg))
            assertEquals(
                listOf(KeyMapperAction.SendKey(expectedF, false)),
                mapper.onKeyEvent(keyCode, false, 0, false, defaultCfg),
            )
        }
    }

    @Test
    fun escPlusQTogglesStreamMenuWithoutLeakingQ() {
        val mapper = PhysicalKeyboardMapper()
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, true, 0, false, defaultCfg))
        assertEquals(
            listOf(KeyMapperAction.ToggleStreamMenu),
            mapper.onKeyEvent(KeyEvent.KEYCODE_Q, true, 0, false, defaultCfg),
        )
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_Q, false, 0, false, defaultCfg))
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, false, 0, false, defaultCfg))
    }

    @Test
    fun escWindowsSystemChordsWorkWithoutOsIntercept() {
        val mapper = PhysicalKeyboardMapper()
        val cases = listOf(
            KeyEvent.KEYCODE_W to KeyMapperAction.TapKey(Scan.WIN),
            KeyEvent.KEYCODE_TAB to KeyMapperAction.TapChord(listOf(Scan.ALT, Scan.TAB)),
            KeyEvent.KEYCODE_D to KeyMapperAction.TapChord(listOf(Scan.WIN, 0x20)),
            KeyEvent.KEYCODE_E to KeyMapperAction.TapChord(listOf(Scan.WIN, 0x12)),
            KeyEvent.KEYCODE_L to KeyMapperAction.TapChord(listOf(Scan.WIN, 0x26)),
            KeyEvent.KEYCODE_R to KeyMapperAction.TapChord(listOf(Scan.WIN, 0x13)),
            KeyEvent.KEYCODE_S to KeyMapperAction.TapChord(listOf(Scan.WIN, Scan.SHIFT, 0x1F)),
            KeyEvent.KEYCODE_X to KeyMapperAction.TapChord(listOf(Scan.WIN, 0x2D)),
        )
        for ((keyCode, expected) in cases) {
            assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_MOVE_HOME, true, 0, false, defaultCfg))
            assertEquals(listOf(expected), mapper.onKeyEvent(keyCode, true, 0, false, defaultCfg))
            assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(keyCode, false, 0, false, defaultCfg))
            assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_MOVE_HOME, false, 0, false, defaultCfg))
        }
    }

    @Test
    fun screenshotAndMediaKeysMapPerMoonlightSpec() {
        val mapper = PhysicalKeyboardMapper()
        // Android Screenshot key -> Win+Shift+S
        assertEquals(
            listOf(KeyMapperAction.TapChord(listOf(Scan.WIN, Scan.SHIFT, 0x1F))),
            mapper.onKeyEvent(KeyEvent.KEYCODE_SYSRQ, true, 0, false, defaultCfg),
        )
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_SYSRQ, false, 0, false, defaultCfg))

        // Media Previous / Play-Pause / Next -> F5 / F10 / F11
        val mediaCases = listOf(
            KeyEvent.KEYCODE_MEDIA_PREVIOUS to Scan.f(5),
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE to Scan.f(10),
            KeyEvent.KEYCODE_MEDIA_NEXT to Scan.f(11),
        )
        for ((keyCode, fScan) in mediaCases) {
            assertEquals(
                listOf(KeyMapperAction.SendKey(fScan, true)),
                mapper.onKeyEvent(keyCode, true, 0, false, defaultCfg),
            )
            assertEquals(
                listOf(KeyMapperAction.SendKey(fScan, false)),
                mapper.onKeyEvent(keyCode, false, 0, false, defaultCfg),
            )
        }
    }

    @Test
    fun modifierPlusEscAndFastRolloverNeverDelayOrDropEsc() {
        val mapper = PhysicalKeyboardMapper()
        // Ctrl+Shift+Esc sends Esc down immediately (no prefix wait)
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.ESC, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, true, 0, hasModifierHeld = true, defaultCfg),
        )
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.ESC, false)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, false, 0, hasModifierHeld = true, defaultCfg),
        )

        // Fast rollover: Esc down -> A down -> Esc up -> A up emits TapKey(ESC) then A down/up
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, true, 0, false, defaultCfg))
        assertEquals(
            listOf(KeyMapperAction.TapKey(Scan.ESC), KeyMapperAction.SendKey(0x1E, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_A, true, 0, false, defaultCfg),
        )
        assertEquals(emptyList<KeyMapperAction>(), mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, false, 0, false, defaultCfg))
        assertEquals(
            listOf(KeyMapperAction.SendKey(0x1E, false)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_A, false, 0, false, defaultCfg),
        )
    }

    @Test
    fun winKeyRemapOptionsAndMacHostWorkAndReleaseCleanly() {
        val mapper = PhysicalKeyboardMapper()
        val rAltCfg = defaultCfg.copy(winKeyRemap = WinKeyRemap.RightAlt)
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.WIN, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_ALT_RIGHT, true, 0, false, rAltCfg),
        )
        // Even if config flips back to Default mid-press, releasing RightAlt still releases Scan.WIN!
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.WIN, false)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_ALT_RIGHT, false, 0, false, defaultCfg),
        )

        val capsCfg = defaultCfg.copy(winKeyRemap = WinKeyRemap.CapsLock)
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.WIN, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_CAPS_LOCK, true, 0, false, capsCfg),
        )
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.WIN, false)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_CAPS_LOCK, false, 0, false, capsCfg),
        )

        val rCtrlMacCfg = defaultCfg.copy(winKeyRemap = WinKeyRemap.RightCtrl, hostMac = true)
        assertEquals(
            listOf(KeyMapperAction.SendKey(MacScan.COMMAND, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_CTRL_RIGHT, true, 0, false, rCtrlMacCfg),
        )
        assertEquals(
            listOf(KeyMapperAction.SendKey(MacScan.COMMAND, false)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_CTRL_RIGHT, false, 0, false, rCtrlMacCfg),
        )
    }

    @Test
    fun disabledMoonlightShortcutsPassesHomeAndEscDirectly() {
        val mapper = PhysicalKeyboardMapper()
        val offCfg = defaultCfg.copy(moonlightShortcuts = false)
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.HOME, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_MOVE_HOME, true, 0, false, offCfg),
        )
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.HOME, false)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_MOVE_HOME, false, 0, false, offCfg),
        )
        assertEquals(
            listOf(KeyMapperAction.SendKey(Scan.ESC, true)),
            mapper.onKeyEvent(KeyEvent.KEYCODE_ESCAPE, true, 0, false, offCfg),
        )
        assertNull(mapper.onKeyEvent(KeyEvent.KEYCODE_MEDIA_NEXT, true, 0, false, offCfg))
    }

    @Test
    fun physicalKeyboardDetectionAndScrollWheelVisibilityRules() {
        assertTrue(PhysicalKeyboardMapper.isPhysicalFullKeyboard(3, isVirtual = false, InputDevice.KEYBOARD_TYPE_ALPHABETIC))
        assertFalse(PhysicalKeyboardMapper.isPhysicalFullKeyboard(-1, isVirtual = false, InputDevice.KEYBOARD_TYPE_ALPHABETIC))
        assertFalse(PhysicalKeyboardMapper.isPhysicalFullKeyboard(3, isVirtual = true, InputDevice.KEYBOARD_TYPE_ALPHABETIC))
        assertFalse(PhysicalKeyboardMapper.isPhysicalFullKeyboard(3, isVirtual = false, InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC))

        // Visible only when user enabled AND no physical keyboard AND no menu/gamepad open
        assertTrue(
            PhysicalKeyboardMapper.shouldShowVirtualScrollWheel(
                userEnabled = true,
                hasPhysicalKeyboard = false,
                menuExpanded = false,
                virtualGamepadOpen = false,
            ),
        )
        assertFalse(
            PhysicalKeyboardMapper.shouldShowVirtualScrollWheel(
                userEnabled = false,
                hasPhysicalKeyboard = false,
                menuExpanded = false,
                virtualGamepadOpen = false,
            ),
        )
        assertFalse(
            PhysicalKeyboardMapper.shouldShowVirtualScrollWheel(
                userEnabled = true,
                hasPhysicalKeyboard = true,
                menuExpanded = false,
                virtualGamepadOpen = false,
            ),
        )
        assertFalse(
            PhysicalKeyboardMapper.shouldShowVirtualScrollWheel(
                userEnabled = true,
                hasPhysicalKeyboard = false,
                menuExpanded = true,
                virtualGamepadOpen = false,
            ),
        )
        assertFalse(
            PhysicalKeyboardMapper.shouldShowVirtualScrollWheel(
                userEnabled = true,
                hasPhysicalKeyboard = false,
                menuExpanded = false,
                virtualGamepadOpen = true,
            ),
        )
    }
}
