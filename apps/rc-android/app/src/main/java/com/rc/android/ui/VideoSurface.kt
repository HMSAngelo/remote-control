package com.rc.android.ui

import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.rc.android.model.VideoScaleMode
import com.rc.android.video.GlVideoSurfaceView
import com.rc.android.video.GlVideoTextureView
import com.rc.android.video.applySurfaceFrameRate
import kotlin.math.abs

/**
 * Tear-free GPU video canvas powered by MediaCodec -> SurfaceTexture -> GLES 2.0 -> SurfaceView
 * for SDR (supporting zoom/pan/rounded corners/sharpening), and zero-copy direct SurfaceView
 * passthrough when [hdrActive] is true and unzoomed so Android SurfaceFlinger composes native
 * 10-bit BT.2020 ST.2084 PQ HDR10 frames directly to HDR displays (e.g. Samsung Tab S8+ AMOLED).
 */
@Composable
fun VideoSurface(
    streamWidth: Int,
    streamHeight: Int,
    onSurfaceReady: (Surface) -> Unit,
    onSurfaceDestroyed: (Surface) -> Unit,
    modifier: Modifier = Modifier,
    scaleMode: VideoScaleMode = VideoScaleMode.Fit,
    zoomScale: Float = 1f,
    panX: Float = 0f,
    panY: Float = 0f,
    cornerRadius: Dp = 0.dp,
    outsideColor: Color = Color.Black,
    sampleColor: Boolean = false,
    onDominantColor: ((Float, Float, Float) -> Unit)? = null,
    hideSystemPointer: Boolean = false,
    hdrActive: Boolean = false,
    targetFps: Int = 0,
) {
    val density = LocalDensity.current
    val cornerRadiusPx = with(density) { cornerRadius.toPx() }
    val useDirectHdrSurface = hdrActive &&
        zoomScale <= 1.02f &&
        abs(panX) < 1f &&
        abs(panY) < 1f &&
        cornerRadiusPx <= 0.5f

    val latestFps by rememberUpdatedState(targetFps)
    val latestReady by rememberUpdatedState(onSurfaceReady)
    val latestDestroyed by rememberUpdatedState(onSurfaceDestroyed)

    key(useDirectHdrSurface) {
        if (useDirectHdrSurface) {
            BoxWithConstraints(
                modifier = modifier
                    .background(outsideColor)
                    .clipToBounds(),
                contentAlignment = Alignment.Center,
            ) {
                val cwPx = constraints.maxWidth.toFloat().coerceAtLeast(1f)
                val chPx = constraints.maxHeight.toFloat().coerceAtLeast(1f)
                val (vidW, vidH) = computeVideoRect(cwPx, chPx, streamWidth, streamHeight, scaleMode)
                    ?: (cwPx to chPx)
                val vidWDp = with(density) { vidW.toDp() }
                val vidHDp = with(density) { vidH.toDp() }
                val appliedRate = remember { intArrayOf(-1) }
                var activeDirectSurface by remember { mutableStateOf<Surface?>(null) }

                DisposableEffect(Unit) {
                    onDispose {
                        activeDirectSurface?.let { latestDestroyed(it) }
                        activeDirectSurface = null
                    }
                }

                AndroidView(
                    modifier = Modifier.size(vidWDp, vidHDp),
                    factory = { ctx ->
                        SurfaceView(ctx).apply {
                            if (hideSystemPointer) {
                                pointerIcon = runCatching {
                                    android.view.PointerIcon.create(
                                        android.graphics.Bitmap.createBitmap(1, 1, android.graphics.Bitmap.Config.ARGB_8888),
                                        0f,
                                        0f,
                                    )
                                }.getOrElse {
                                    android.view.PointerIcon.getSystemIcon(ctx, android.view.PointerIcon.TYPE_NULL)
                                }
                            }
                            holder.addCallback(object : SurfaceHolder.Callback {
                                override fun surfaceCreated(holder: SurfaceHolder) {
                                    val s = holder.surface
                                    if (s != null && s.isValid) {
                                        applySurfaceFrameRate(s, latestFps)
                                        appliedRate[0] = latestFps
                                        activeDirectSurface = s
                                        latestReady(s)
                                    }
                                }

                                override fun surfaceChanged(
                                    holder: SurfaceHolder,
                                    format: Int,
                                    width: Int,
                                    height: Int,
                                ) {
                                    val s = holder.surface
                                    if (s != null && s.isValid && activeDirectSurface !== s) {
                                        applySurfaceFrameRate(s, latestFps)
                                        appliedRate[0] = latestFps
                                        activeDirectSurface = s
                                        latestReady(s)
                                    }
                                }

                                override fun surfaceDestroyed(holder: SurfaceHolder) {
                                    val s = holder.surface
                                    if (activeDirectSurface === s) {
                                        activeDirectSurface = null
                                    }
                                    if (s != null) {
                                        latestDestroyed(s)
                                    }
                                }
                            })
                        }
                    },
                    update = { view ->
                        val surface = view.holder.surface
                        if (surface.isValid && appliedRate[0] != targetFps) {
                            applySurfaceFrameRate(surface, targetFps)
                            appliedRate[0] = targetFps
                        }
                    },
                )
            }
        } else {
            var glViewRef by remember { mutableStateOf<GlVideoSurfaceView?>(null) }

            DisposableEffect(Unit) {
                onDispose {
                    glViewRef?.release()
                    glViewRef = null
                }
            }

            Box(modifier = modifier.background(outsideColor)) {
                AndroidView(
                    modifier = Modifier.fillMaxSize(),
                    factory = { ctx ->
                        GlVideoSurfaceView(
                            context = ctx,
                            onDecoderSurfaceReady = { latestReady(it) },
                            onDecoderSurfaceDestroyed = { latestDestroyed(it) },
                        ).also { view ->
                            glViewRef = view
                            if (hideSystemPointer) {
                                view.pointerIcon = runCatching {
                                    android.view.PointerIcon.create(
                                        android.graphics.Bitmap.createBitmap(1, 1, android.graphics.Bitmap.Config.ARGB_8888),
                                        0f,
                                        0f,
                                    )
                                }.getOrElse {
                                    android.view.PointerIcon.getSystemIcon(ctx, android.view.PointerIcon.TYPE_NULL)
                                }
                            }
                            view.setTargetFrameRate(targetFps)
                            view.updateRenderParams(
                                streamW = streamWidth,
                                streamH = streamHeight,
                                scaleMode = scaleMode,
                                zoom = zoomScale,
                                px = panX,
                                py = panY,
                                cornerRadius = cornerRadiusPx,
                                outsideR = outsideColor.red,
                                outsideG = outsideColor.green,
                                outsideB = outsideColor.blue,
                                sampleColor = sampleColor,
                                dominantColorCallback = onDominantColor,
                            )
                        }
                    },
                    update = { view ->
                        view.setTargetFrameRate(targetFps)
                        view.updateRenderParams(
                            streamW = streamWidth,
                            streamH = streamHeight,
                            scaleMode = scaleMode,
                            zoom = zoomScale,
                            px = panX,
                            py = panY,
                            cornerRadius = cornerRadiusPx,
                            outsideR = outsideColor.red,
                            outsideG = outsideColor.green,
                            outsideB = outsideColor.blue,
                            sampleColor = sampleColor,
                            dominantColorCallback = onDominantColor,
                        )
                    },
                )
            }
        }
    }
}

/**
 * Transparent RGBA [TextureView] video stage for the Hub preview card.
 * Stays fixed at `fillMaxSize()` of the outer TV box while the GPU shader smoothly morphs
 * the floating rounded video card, drop shadow, glass rim, and cross-dissolves across monitor
 * switches without SurfaceFlinger layer wobble or hiding the Liquid Glass backdrop behind it.
 */
@Composable
fun HubStageVideoSurface(
    streamWidth: Int,
    streamHeight: Int,
    outerCornerRadius: Dp,
    darkTheme: Boolean,
    switchToken: Int,
    onSurfaceReady: (Surface) -> Unit,
    onSurfaceDestroyed: (Surface) -> Unit,
    modifier: Modifier = Modifier,
    sampleColor: Boolean = false,
    onDominantColor: ((Float, Float, Float) -> Unit)? = null,
) {
    val density = LocalDensity.current.density
    var glViewRef by remember { mutableStateOf<GlVideoTextureView?>(null) }

    DisposableEffect(Unit) {
        onDispose {
            glViewRef?.release()
            glViewRef = null
        }
    }

    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            GlVideoTextureView(
                context = ctx,
                onDecoderSurfaceReady = onSurfaceReady,
                onDecoderSurfaceDestroyed = onSurfaceDestroyed,
            ).also { view ->
                glViewRef = view
                view.updateRenderParams(
                    streamW = streamWidth,
                    streamH = streamHeight,
                    outerRadiusDp = outerCornerRadius.value,
                    screenDensity = density,
                    isDarkTheme = darkTheme,
                    switchToken = switchToken,
                    sampleColor = sampleColor,
                    dominantColorCallback = onDominantColor,
                )
            }
        },
        update = { view ->
            view.updateRenderParams(
                streamW = streamWidth,
                streamH = streamHeight,
                outerRadiusDp = outerCornerRadius.value,
                screenDensity = density,
                isDarkTheme = darkTheme,
                switchToken = switchToken,
                sampleColor = sampleColor,
                dominantColorCallback = onDominantColor,
            )
        },
    )
}
