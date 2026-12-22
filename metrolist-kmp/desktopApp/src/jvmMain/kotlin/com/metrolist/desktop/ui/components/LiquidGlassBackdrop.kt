package com.metrolist.desktop.ui.components

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.unit.dp
import com.metrolist.desktop.state.playback.PlayerState
import com.metrolist.shared.ui.theme.LocalLiquidGlassPalette
import com.metrolist.shared.ui.utils.ArtworkBlurStyle

/** What the glass panels sit on: the current artwork, or the brand colours while nothing plays. */
@Composable
internal fun LiquidGlassBackdrop(modifier: Modifier = Modifier) {
    val pal = LocalLiquidGlassPalette.current
    val scrim = pal.backdropScrim
    Box(
        modifier
            .drawBehind {
                drawRect(pal.shellSolid)
                val strength = if (pal.isDark) 0.80f else 0.34f
                drawGlow(pal.ctaProminent.copy(alpha = strength), Offset(0.08f, 0.10f), 0.55f)
                drawGlow(pal.brandSlate.copy(alpha = strength), Offset(0.88f, 0.22f), 0.60f)
                drawGlow(pal.accent.copy(alpha = strength * 0.42f), Offset(0.70f, 1.02f), 0.50f)
                drawGlow(pal.brandSlate.copy(alpha = strength * 0.8f), Offset(0.15f, 0.95f), 0.45f)
            }.drawWithContent {
                drawContent()
                // The title bar has no panel of its own, so its text needs a little more help.
                drawRect(
                    Brush.verticalGradient(
                        listOf(scrim.copy(alpha = scrim.alpha * 0.75f), Color.Transparent),
                        endY = 96.dp.toPx(),
                    ),
                )
            },
    ) {
        Crossfade(
            targetState = PlayerState.currentArtworkUrl.orEmpty(),
            animationSpec = tween(durationMillis = 700),
            label = "glassBackdrop",
        ) { url ->
            if (url.isNotBlank()) {
                AsyncImage(
                    url = url,
                    modifier = Modifier.fillMaxSize(),
                    shape = RectangleShape,
                    maxDecodeWidth = 256,
                    saturation = 1.35f,
                    blur =
                        ArtworkBlurStyle(
                            radius = 48.dp,
                            backgroundColor = pal.shellSolid,
                            scale = 1.25f,
                            scrimColor = scrim,
                        ),
                )
            }
        }
    }
}

private fun DrawScope.drawGlow(
    color: Color,
    center: Offset,
    radius: Float,
) {
    val point = Offset(size.width * center.x, size.height * center.y)
    val reach = size.maxDimension * radius
    drawRect(Brush.radialGradient(listOf(color, color.copy(alpha = 0f)), center = point, radius = reach))
}
