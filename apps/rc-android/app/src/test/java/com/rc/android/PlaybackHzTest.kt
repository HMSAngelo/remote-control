package com.rc.android

import org.junit.Assert.assertEquals
import org.junit.Test

class PlaybackHzTest {
    @Test fun pointerUsesFastestEvenCadenceOnlyInExtend() {
        val rates = listOf(60f, 90f, 119.88f, 144f)
        assertEquals(119.88f, playbackHz(rates, 60, true))
        assertEquals(60f, playbackHz(rates, 60, false))
        assertEquals(144f, playbackHz(rates, 240, true))
        assertEquals(null, playbackHz(emptyList(), 60, true))
    }
}
