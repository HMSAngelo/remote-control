package com.rc.android.model

import java.util.concurrent.atomic.AtomicLong
import kotlin.math.roundToInt

/** Session-owned, off the main UI state hot path. Draw counts are distinct
 * visible positions painted by Compose, not a promise of panel presentation. */
class ExtendMeter {
    private val received = AtomicLong()
    private val painted = AtomicLong()
    private val complete = AtomicLong()
    private val decoded = AtomicLong()
    @Volatile var videoP95: Pair<Int, Int>? = null
    fun videoReceived() { complete.incrementAndGet() }
    fun videoDecoded() { decoded.incrementAndGet() }
    private var lastPaint: HostCursor? = null // UI thread only
    @Volatile var hostHz = 0

    fun receive() { received.incrementAndGet() }
    fun draw(pos: HostCursor) {
        if (pos.visible && pos != lastPaint) painted.incrementAndGet()
        lastPaint = pos
    }

    data class Reading(val time: Long, val received: Long, val painted: Long, val complete: Long, val decoded: Long) {
        fun videoRatesSince(prev: Reading): Pair<Int, Int> {
            val elapsed = (time - prev.time).coerceAtLeast(1L)
            fun fps(count: Long) = (count * 1e9 / elapsed).roundToInt()
            return fps(complete - prev.complete) to fps(decoded - prev.decoded)
        }

        fun ratesSince(prev: Reading): Pair<Int, Int> {
            val elapsed = (time - prev.time).coerceAtLeast(1L)
            fun hz(count: Long) = (count * 1e9 / elapsed).roundToInt()
            return hz(received - prev.received) to hz(painted - prev.painted)
        }
    }

    fun snapshot(time: Long = System.nanoTime()) = Reading(time, received.get(), painted.get(), complete.get(), decoded.get())
}
