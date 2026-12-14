package com.rc.android.input

import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * Rotation correction for external POGO / Bluetooth / USB touchpads (e.g. Samsung Galaxy Tab S8+
 * Book Cover Keyboard Touchpad, whose raw hardware axes can be 90° offset from landscape display).
 */
enum class TouchpadRotation(val prefValue: String, val degrees: Int?) {
    Auto("auto", null),
    Deg0("0", 0),
    Deg90("90", 90),
    Deg180("180", 180),
    Deg270("270", 270),
    ;

    companion object {
        fun fromPref(raw: String?): TouchpadRotation = when (raw) {
            "0" -> Deg0
            "90" -> Deg90
            "180" -> Deg180
            "270" -> Deg270
            else -> Auto
        }
    }
}

object TouchpadTransform {
    /**
     * Infers whether the panel's natural (ROTATION_0) orientation is portrait from the current
     * display rotation and window dimensions.
     */
    fun isPortraitNaturalDisplay(displayRotation: Int, widthPx: Int, heightPx: Int): Boolean {
        if (widthPx <= 0 || heightPx <= 0) return false
        return when (displayRotation) {
            Surface.ROTATION_90, Surface.ROTATION_270 -> widthPx > heightPx
            else -> heightPx > widthPx
        }
    }

    /**
     * Effective clockwise rotation angle (in degrees: 0, 90, 180, 270) to transform raw
     * captured pointer / touchpad deltas into the current display's coordinate frame.
     *
     * On portrait-natural tablets (such as Samsung Galaxy Tab S8+ when held in landscape):
     * - `ROTATION_90` (device turned 90° CCW): raw hardware +X points UP (-screen Y) and +Y points
     *   RIGHT (+screen X) -> screen delta is `(+rawY, -rawX)` = 270° CW.
     * - `ROTATION_270` (device turned 90° CW): raw hardware +X points DOWN (+screen Y) and +Y
     *   points LEFT (-screen X) -> screen delta is `(-rawY, +rawX)` = 90° CW.
     */
    fun resolveCapturedRotationDegrees(
        pref: TouchpadRotation,
        displayRotation: Int,
        portraitNatural: Boolean,
    ): Int {
        pref.degrees?.let { return it }
        if (!portraitNatural) return 0
        return when (displayRotation) {
            Surface.ROTATION_90 -> 270
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 90
            else -> 0
        }
    }

    /**
     * Effective clockwise rotation angle for uncaptured pointer movement and scroll events.
     * In `Auto` mode Android's InputReader normally rotates pointer coordinates already (0°);
     * selecting an explicit angle immediately overrides OEM touchpad axis mismatches (e.g. 90°/270°).
     */
    fun resolveUncapturedRotationDegrees(pref: TouchpadRotation): Int = pref.degrees ?: 0

    /**
     * Rotates a 2D screen-space delta `(dx, dy)` clockwise by `degrees` (0 / 90 / 180 / 270).
     * Screen axes: +X right, +Y down.
     */
    fun rotateDelta(dx: Float, dy: Float, degrees: Int): Pair<Float, Float> = when (((degrees % 360) + 360) % 360) {
        90 -> -dy to dx
        180 -> -dx to -dy
        270 -> dy to -dx
        else -> dx to dy
    }

    /**
     * Transforms Android wheel/touchpad scroll axes `(hScroll, vScroll)` where `+hScroll` is right
     * and `+vScroll` is up (wheel forward), applying clockwise rotation and optional natural scroll.
     */
    fun transformScroll(
        hScroll: Float,
        vScroll: Float,
        degrees: Int,
        naturalScroll: Boolean,
    ): Pair<Float, Float> {
        val (rx, ry) = rotateDelta(hScroll, -vScroll, degrees)
        var outH = rx
        var outV = -ry
        if (naturalScroll) {
            outH = -outH
            outV = -outV
        }
        return outH to outV
    }

    /**
     * Converts Android `AXIS_TILT` (radians, `0..pi/2`) and `AXIS_ORIENTATION` (radians, `0` = up,
     * `+pi/2` = right, `±pi` = down) into Windows `POINTER_PEN_INFO` `(tiltX, tiltY)` in `-90..90`.
     */
    fun stylusTiltDegrees(tiltRad: Float, orientationRad: Float): Pair<Int, Int> {
        if (!tiltRad.isFinite() || !orientationRad.isFinite() || tiltRad <= 0f) return 0 to 0
        val tiltDeg = Math.toDegrees(tiltRad.toDouble()).coerceIn(0.0, 90.0)
        val tx = (tiltDeg * sin(orientationRad.toDouble())).roundToInt().coerceIn(-90, 90)
        val ty = (-tiltDeg * cos(orientationRad.toDouble())).roundToInt().coerceIn(-90, 90)
        return tx to ty
    }

    /**
     * True for physical mice and POGO/Bluetooth/USB touchpads. Intentionally checks `!isVirtual`
     * instead of `isExternal`, because magnetic POGO Book Cover touchpads on Samsung tablets can
     * report `isExternal == false`.
     */
    fun isExternalPointerDevice(dev: InputDevice?): Boolean {
        if (dev == null || dev.isVirtual || dev.id <= 0) return false
        return dev.supportsSource(InputDevice.SOURCE_MOUSE) ||
            dev.supportsSource(InputDevice.SOURCE_MOUSE_RELATIVE) ||
            dev.supportsSource(InputDevice.SOURCE_TOUCHPAD)
    }

    fun isExternalPointerEvent(ev: MotionEvent): Boolean =
        ev.isFromSource(InputDevice.SOURCE_MOUSE) ||
            ev.isFromSource(InputDevice.SOURCE_MOUSE_RELATIVE) ||
            ev.isFromSource(InputDevice.SOURCE_TOUCHPAD)

    fun isExternalPointerKeyEvent(ev: KeyEvent): Boolean =
        ev.isFromSource(InputDevice.SOURCE_MOUSE) ||
            ev.isFromSource(InputDevice.SOURCE_MOUSE_RELATIVE) ||
            ev.isFromSource(InputDevice.SOURCE_TOUCHPAD)
}
