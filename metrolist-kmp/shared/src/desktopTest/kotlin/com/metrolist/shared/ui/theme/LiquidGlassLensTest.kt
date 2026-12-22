package com.metrolist.shared.ui.theme

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toComposeImageBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.use
import kotlin.test.Test
import kotlin.test.assertTrue

class LiquidGlassLensTest {
    @Test
    fun lensBlursTheContentBehindIt() {
        val pixels =
            ImageComposeScene(400, 200, Density(1f)) {
                val glass = rememberLiquidGlassState()
                Box(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxSize().liquidGlassSource(glass)) {
                        repeat(50) { index ->
                            Box(Modifier.width(8.dp).fillMaxHeight().background(if (index % 2 == 0) Color.White else Color.Black))
                        }
                    }
                    Box(
                        Modifier
                            .padding(50.dp)
                            .fillMaxWidth()
                            .height(100.dp)
                            .liquidGlassLens(glass, cornerRadius = 20.dp, tint = Color.Transparent),
                    )
                }
            }.use { scene ->
                scene.render()
                // The first frame only records the source.
                scene.render(16_000_000).toComposeImageBitmap().toPixelMap()
            }

        fun contrast(
            y: Int,
            xs: IntRange,
        ): Float = xs.map { pixels[it, y].green }.let { it.max() - it.min() }

        assertTrue(contrast(20, 160..240) > 0.9f, "The stripes outside the lens must stay sharp")
        assertTrue(contrast(100, 160..240) < 0.2f, "The stripes behind the lens must be blurred")
    }
}
