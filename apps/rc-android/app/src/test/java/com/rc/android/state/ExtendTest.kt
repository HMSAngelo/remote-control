package com.rc.android.state

import com.rc.android.model.*
import org.junit.Assert.*
import org.junit.Test

class ExtendTest {
    private fun screen(i: Int, id: String, virtual: Boolean = false) = MonitorInfo(
        index = i, name = id, id = id, x = 1920 * i, y = 0, width = 1920, height = 1080,
        primary = i == 0, rotation = 0, isVirtual = virtual,
    )

    @Test fun twoMonitorsTabletFirstPictureCursorAndExit() {
        val original = listOf(screen(0, "left"), screen(1, "right"))
        val tablet = screen(2, "tablet", true)
        val meter = ExtendMeter()
        val starting = RcUiState(extendedDisplayMode = true, extendedDisplayPending = true,
            extendedVirtualId = tablet.id, monitors = original + tablet, currentMonitorIndex = 2, extendMeter = meter)
        assertTrue(starting.confirmExtension().extendedDisplayPending)
        assertSame(starting, starting.withDecodedFrame(3, 2, 1920, 1080))
        val live = starting.withDecodedFrame(3, 3, 1920, 1080)
        assertFalse(live.extendedDisplayPending)
        val start = meter.snapshot(0)
        repeat(200) { meter.receive() }
        repeat(120) {
            val p = HostCursor(true, it, it)
            meter.draw(p)
            meter.draw(p)
        }
        repeat(90) { meter.videoReceived() }
        repeat(75) { meter.videoDecoded() }
        assertEquals(90 to 75, meter.snapshot(1_000_000_000).videoRatesSince(start))
        assertEquals(200 to 120, meter.snapshot(1_000_000_000).ratesSince(start))
        assertTrue(live.copy(currentMonitorIndex = 0).confirmExtension().extendedDisplayPending)
        assertTrue(live.copy(monitors = original).confirmExtension().extendedDisplayPending)
        assertTrue(live.copy(monitors = original + tablet.copy(id = "another")).confirmExtension().extendedDisplayPending)
        assertTrue(live.copy(monitors = original + tablet + tablet).confirmExtension().extendedDisplayPending)
        assertNull(live.withoutSession().extendMeter)
        assertNull(live.withoutSession().extendedVirtualId)
    }

    @Test fun monitorConfirmationMayArriveAfterDecoderAndNeverAffectsOrdinaryControl() {
        val plain = RcUiState().withDecodedFrame(5, 5, 1280, 720)
        assertSame(plain, plain.confirmExtension())
        val early = plain.copy(extendedDisplayMode = true, extendedDisplayPending = true,
            extendMeter = ExtendMeter(), extendedVirtualId = "tablet")
        assertTrue(early.confirmExtension().extendedDisplayPending)
        assertFalse(early.copy(monitors = listOf(screen(0, "tablet", true)),
            currentMonitorIndex = 0).confirmExtension().extendedDisplayPending)
    }
}
