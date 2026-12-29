package com.rc.android

// A locally drawn Extend pointer benefits from every vsync even for a 60fps
// desktop. Never change resolution or request more encoded frames for it.
internal fun playbackHz(rates: List<Float>, fps: Int, extend: Boolean): Float? {
    if (fps <= 0) return null
    val valid = rates.filter { it.isFinite() && it > 0f }
    val matched = valid.filter {
        val n = kotlin.math.round(it / fps)
        n >= 1f && kotlin.math.abs(it - n * fps) <= 1f
    }
    return (if (extend) matched.maxOrNull() else matched.minOrNull())
        ?: valid.filter { it >= fps - 1f }.minOrNull()
        ?: valid.maxOrNull()
}
