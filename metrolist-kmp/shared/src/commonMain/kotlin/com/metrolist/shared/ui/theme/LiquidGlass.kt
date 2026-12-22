package com.metrolist.shared.ui.theme

import androidx.compose.foundation.border
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** A recording of whatever sits behind glass, so panels can blur and bend it. */
@Stable
class LiquidGlassState internal constructor(
    internal val layer: GraphicsLayer,
) {
    internal var position by mutableStateOf(Offset.Zero)
    internal var recorded by mutableStateOf(false)
}

@Composable
fun rememberLiquidGlassState(): LiquidGlassState {
    val layer = rememberGraphicsLayer()
    return remember(layer) { LiquidGlassState(layer) }
}

/** The glass source for the current window region. Null keeps the regular opaque surfaces. */
val LocalLiquidGlassState = staticCompositionLocalOf<LiquidGlassState?> { null }

/** Height covered by a floating glass player, which scrolling screens add to their bottom padding. */
val LocalLiquidGlassBottomInset = staticCompositionLocalOf { 0.dp }

/** Records this content. Glass drawn from [state] must be a later sibling, never a child. */
fun Modifier.liquidGlassSource(state: LiquidGlassState): Modifier =
    onGloballyPositioned { state.position = it.positionInRoot() }
        .drawWithContent {
            state.layer.record { this@drawWithContent.drawContent() }
            drawLayer(state.layer)
            if (!state.recorded) state.recorded = true
        }

/** Flat glass for large panels: the backdrop is already soft, so this only tints it and lights the rim. */
@Composable
fun Modifier.liquidGlassPanel(
    cornerRadius: Dp = LiquidGlassShapes.PanelCorner,
    tint: Color = LocalLiquidGlassPalette.current.panelTint,
): Modifier {
    val shape = RoundedCornerShape(cornerRadius)
    val pal = LocalLiquidGlassPalette.current
    return clip(shape)
        .drawBehind {
            drawRect(tint)
            drawGlassSheen(pal)
        }.border(liquidGlassBorderStroke(), shape)
}

/** Floating glass: blurs what is behind it and refracts it along the rim. */
@Composable
fun Modifier.liquidGlassLens(
    state: LiquidGlassState?,
    cornerRadius: Dp,
    tint: Color = LocalLiquidGlassPalette.current.lensTint,
    blurRadius: Dp = 22.dp,
    bezel: Dp = 22.dp,
    refraction: Dp = 34.dp,
): Modifier {
    val shape = RoundedCornerShape(cornerRadius)
    val pal = LocalLiquidGlassPalette.current
    val lens = rememberGraphicsLayer()
    val effects = remember { LiquidGlassEffectCache() }
    var position by remember { mutableStateOf(Offset.Zero) }
    return onGloballyPositioned { position = it.positionInRoot() }
        .clip(shape)
        .drawBehind {
            val effect =
                if (state?.recorded == true) {
                    effects.get(
                        LiquidGlassLensSpec(
                            size = size,
                            cornerRadius = cornerRadius.toPx(),
                            blurRadius = blurRadius.toPx(),
                            bezel = bezel.toPx(),
                            refraction = refraction.toPx(),
                        ),
                    )
                } else {
                    null
                }
            if (state != null && effect != null) {
                val offset = position - state.position
                lens.renderEffect = effect
                // Clip inside the recording: GraphicsLayer.clip makes Compose Desktop drop the render effect.
                lens.record { clipRect { translate(-offset.x, -offset.y) { drawLayer(state.layer) } } }
                drawLayer(lens)
                drawRect(tint)
            } else {
                // Without blur, text would compete with sharp content behind it.
                drawRect(pal.shellSolid.copy(alpha = 0.96f))
            }
            drawGlassSheen(pal)
        }.border(liquidGlassBorderStroke(isInteractiveControl = true), shape)
}

private fun DrawScope.drawGlassSheen(pal: LiquidGlassPalette) {
    drawRect(
        brush =
            Brush.linearGradient(
                colors = listOf(pal.specularTop.copy(alpha = if (pal.isDark) 0.10f else 0.34f), Color.Transparent),
                start = Offset.Zero,
                end = Offset(size.width * 0.35f, size.height * 0.7f),
            ),
    )
}

internal data class LiquidGlassLensSpec(
    val size: Size,
    val cornerRadius: Float,
    val blurRadius: Float,
    val bezel: Float,
    val refraction: Float,
)

private class LiquidGlassEffectCache {
    private var spec: LiquidGlassLensSpec? = null
    private var effect: RenderEffect? = null

    fun get(next: LiquidGlassLensSpec): RenderEffect? {
        if (next.size.width < 1f || next.size.height < 1f) return null
        if (next != spec) {
            spec = next
            effect = liquidGlassLensEffect(next)
        }
        return effect
    }
}

/** Null when the platform cannot blur, or renders in software where the lens would be too slow. */
internal expect fun liquidGlassLensEffect(spec: LiquidGlassLensSpec): RenderEffect?

internal const val LIQUID_GLASS_DISPERSION = 0.10f
internal const val LIQUID_GLASS_SATURATION = 1.55f

/** Samples inward along a rounded bevel, splitting colour slightly at the rim. Valid as both SkSL and AGSL. */
internal const val LIQUID_GLASS_LENS_SKSL = """
uniform shader content;
uniform float2 size;
uniform float cornerRadius;
uniform float bezel;
uniform float refraction;
uniform float dispersion;
uniform float saturation;

float boxDistance(float2 p, float2 halfSize, float r) {
    float2 q = abs(p) - halfSize + float2(r, r);
    return min(max(q.x, q.y), 0.0) + length(max(q, float2(0.0, 0.0))) - r;
}

float2 inside(float2 coord) {
    return clamp(coord, float2(0.5, 0.5), size - float2(0.5, 0.5));
}

half4 main(float2 coord) {
    float2 halfSize = size * 0.5;
    float2 p = coord - halfSize;
    float r = min(cornerRadius, min(halfSize.x, halfSize.y));
    float depth = clamp(1.0 + boxDistance(p, halfSize, r) / max(bezel, 1.0), 0.0, 1.0);
    float2 shift = float2(0.0, 0.0);
    if (depth > 0.0) {
        float2 slope = float2(
            boxDistance(p + float2(1.0, 0.0), halfSize, r) - boxDistance(p - float2(1.0, 0.0), halfSize, r),
            boxDistance(p + float2(0.0, 1.0), halfSize, r) - boxDistance(p - float2(0.0, 1.0), halfSize, r)
        );
        float2 normal = slope / max(length(slope), 0.001);
        float bend = 1.0 - sqrt(max(1.0 - depth * depth, 0.0));
        shift = -normal * bend * refraction;
    }
    float4 middle = float4(content.eval(inside(coord + shift)));
    float red = float4(content.eval(inside(coord + shift * (1.0 + dispersion)))).r;
    float blue = float4(content.eval(inside(coord + shift * (1.0 - dispersion)))).b;
    float3 color = float3(red, middle.g, blue);
    float luma = dot(color, float3(0.2126, 0.7152, 0.0722));
    color = clamp(mix(float3(luma, luma, luma), color, saturation), float3(0.0, 0.0, 0.0), float3(middle.a, middle.a, middle.a));
    return half4(float4(color, middle.a));
}
"""
