package com.rc.android.input

import android.view.Surface
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI

class TouchpadTransformTest {

    @Test
    fun rotateDeltaHandlesAllFourQuadrants() {
        assertEquals(10f to 3f, TouchpadTransform.rotateDelta(10f, 3f, 0))
        // 90 deg CW: (+10, +3) -> (-3, +10)
        assertEquals(-3f to 10f, TouchpadTransform.rotateDelta(10f, 3f, 90))
        // 180 deg: (+10, +3) -> (-10, -3)
        assertEquals(-10f to -3f, TouchpadTransform.rotateDelta(10f, 3f, 180))
        // 270 deg CW (90 CCW): (+10, +3) -> (+3, -10)
        assertEquals(3f to -10f, TouchpadTransform.rotateDelta(10f, 3f, 270))
        // Negative / >360 wrap
        assertEquals(3f to -10f, TouchpadTransform.rotateDelta(10f, 3f, -90))
        assertEquals(-3f to 10f, TouchpadTransform.rotateDelta(10f, 3f, 450))
    }

    @Test
    fun portraitNaturalTabletDetectionAndCapturedAutoRotation() {
        // Tab S8+ landscape (2800x1752) at ROTATION_90 => portrait-natural panel.
        assertTrue(TouchpadTransform.isPortraitNaturalDisplay(Surface.ROTATION_90, 2800, 1752))
        assertTrue(TouchpadTransform.isPortraitNaturalDisplay(Surface.ROTATION_270, 2800, 1752))
        assertTrue(TouchpadTransform.isPortraitNaturalDisplay(Surface.ROTATION_0, 1752, 2800))
        // Landscape-natural tablet at ROTATION_0 (2800x1752) => not portrait-natural.
        assertFalse(TouchpadTransform.isPortraitNaturalDisplay(Surface.ROTATION_0, 2800, 1752))
        assertFalse(TouchpadTransform.isPortraitNaturalDisplay(Surface.ROTATION_90, 1752, 2800))

        // Auto mode compensates portrait-natural rotation for captured touchpad deltas.
        assertEquals(270, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Auto, Surface.ROTATION_90, true))
        assertEquals(90, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Auto, Surface.ROTATION_270, true))
        assertEquals(180, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Auto, Surface.ROTATION_180, true))
        assertEquals(0, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Auto, Surface.ROTATION_0, true))
        assertEquals(0, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Auto, Surface.ROTATION_90, false))

        // Explicit user overrides always win.
        assertEquals(90, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Deg90, Surface.ROTATION_0, false))
        assertEquals(0, TouchpadTransform.resolveCapturedRotationDegrees(TouchpadRotation.Deg0, Surface.ROTATION_90, true))
        assertEquals(270, TouchpadTransform.resolveUncapturedRotationDegrees(TouchpadRotation.Deg270))
        assertEquals(0, TouchpadTransform.resolveUncapturedRotationDegrees(TouchpadRotation.Auto))
    }

    @Test
    fun transformScrollRotatesAxesAndSupportsNaturalScroll() {
        // Standard vertical scroll up (+1) with 0 deg -> (0, +1)
        assertEquals(0f to 1f, TouchpadTransform.transformScroll(0f, 1f, 0, naturalScroll = false))
        // Natural scroll inverts both axes
        assertEquals(-0f to -1f, TouchpadTransform.transformScroll(0f, 1f, 0, naturalScroll = true))
        // 90 deg CW: scroll up (+1) becomes scroll right (+1 horizontal)
        val (h90, v90) = TouchpadTransform.transformScroll(0f, 1f, 90, naturalScroll = false)
        assertEquals(1f, h90, 1e-4f)
        assertEquals(0f, v90, 1e-4f)
        // 270 deg CW: scroll up (+1) becomes scroll left (-1 horizontal)
        val (h270, v270) = TouchpadTransform.transformScroll(0f, 1f, 270, naturalScroll = false)
        assertEquals(-1f, h270, 1e-4f)
        assertEquals(0f, v270, 1e-4f)
    }

    @Test
    fun stylusTiltDegreesMatchesWindowsConventions() {
        val tilt30 = (PI / 6.0).toFloat() // 30 degrees
        // Leaning right (+pi/2) -> tiltX = +30, tiltY = 0
        assertEquals(30 to 0, TouchpadTransform.stylusTiltDegrees(tilt30, (PI / 2.0).toFloat()))
        // Leaning left (-pi/2) -> tiltX = -30, tiltY = 0
        assertEquals(-30 to 0, TouchpadTransform.stylusTiltDegrees(tilt30, (-PI / 2.0).toFloat()))
        // Leaning up (0) -> tiltX = 0, tiltY = -30
        assertEquals(0 to -30, TouchpadTransform.stylusTiltDegrees(tilt30, 0f))
        // Leaning down (pi) -> tiltX = 0, tiltY = +30
        assertEquals(0 to 30, TouchpadTransform.stylusTiltDegrees(tilt30, PI.toFloat()))
    }

    @Test
    fun twoFingerSwipePixelsMapToExpectedWheelUnitsAndNaturalScroll() {
        // Swiping fingers DOWN (+20 px at density 2.0 = +10 dp -> 45 wheel units):
        // Classic (naturalScroll=false) -> wheel DOWN (-45)
        val (hClassic, vClassic) = TouchpadTransform.twoFingerSwipePixelsToWheelUnits(
            fingerDxPx = 0f,
            fingerDyPx = 20f,
            density = 2f,
            degrees = 0,
            naturalScroll = false,
        )
        assertEquals(0f, hClassic, 1e-4f)
        assertEquals(-45f, vClassic, 1e-4f)

        // Natural scroll (naturalScroll=true) -> content follows fingers DOWN -> wheel UP (+45)
        val (hNat, vNat) = TouchpadTransform.twoFingerSwipePixelsToWheelUnits(
            fingerDxPx = 0f,
            fingerDyPx = 20f,
            density = 2f,
            degrees = 0,
            naturalScroll = true,
        )
        assertEquals(0f, hNat, 1e-4f)
        assertEquals(45f, vNat, 1e-4f)

        // 90 deg rotation turns downward swipe into horizontal wheel scroll
        val (h90, v90) = TouchpadTransform.twoFingerSwipePixelsToWheelUnits(
            fingerDxPx = 0f,
            fingerDyPx = 20f,
            density = 2f,
            degrees = 90,
            naturalScroll = false,
        )
        assertEquals(-45f, h90, 1e-4f)
        assertEquals(0f, v90, 1e-4f)
    }
}
