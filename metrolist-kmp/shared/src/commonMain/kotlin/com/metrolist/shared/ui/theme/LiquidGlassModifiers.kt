package com.metrolist.shared.ui.theme

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

fun Modifier.liquidGlassContainer(): Modifier =
    graphicsLayer {
        compositingStrategy = CompositingStrategy.Offscreen
    }

@Composable
fun liquidGlassBorderStroke(
    width: Dp = 1.dp,
    isInteractiveControl: Boolean = false,
): BorderStroke {
    val pal = LocalLiquidGlassPalette.current
    val lowerRim = if (isInteractiveControl) pal.controlBorder else pal.rimBorder
    return BorderStroke(
        width = width,
        brush =
            Brush.linearGradient(
                colors = listOf(pal.specularTop, lowerRim),
                start = Offset.Zero,
                end = Offset(320f, 320f),
            ),
    )
}

@Composable
fun Modifier.liquidGlassSurface(
    shape: Shape = LiquidGlassShapes.CardShape,
    isPrimaryShell: Boolean = false,
    interactive: Boolean = false,
    ambientTint: Color = Color.Transparent,
): Modifier {
    val pal = LocalLiquidGlassPalette.current
    val fill = if (isPrimaryShell) pal.shellScrim else pal.childBg
    val stroke = liquidGlassBorderStroke(isInteractiveControl = interactive)
    val tintAlpha = if (pal.isDark) 0.12f else 0.07f
    val sheenTop = pal.specularTop.copy(alpha = if (pal.isDark) 0.16f else 0.36f)

    return this
        .clip(shape)
        .background(fill, shape)
        .drawWithContent {
            if (isPrimaryShell && ambientTint.alpha > 0.01f) {
                drawRect(
                    brush =
                        Brush.radialGradient(
                            colors = listOf(ambientTint.copy(alpha = tintAlpha), Color.Transparent),
                            center = Offset(size.width * 0.18f, size.height * 0.15f),
                            radius = size.maxDimension * 0.85f,
                        ),
                )
            }
            drawRect(
                brush =
                    Brush.linearGradient(
                        colors = listOf(sheenTop, Color.Transparent),
                        start = Offset.Zero,
                        end = Offset(size.width * 0.45f, size.height * 0.6f),
                    ),
            )
            drawContent()
        }.border(stroke, shape)
}
