package com.metrolist.shared.ui.theme

import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.asComposeRenderEffect
import com.metrolist.shared.ui.utils.softwareRendering
import org.jetbrains.skia.FilterTileMode
import org.jetbrains.skia.ImageFilter
import org.jetbrains.skia.RuntimeEffect
import org.jetbrains.skia.RuntimeShaderBuilder

private val lensShader by lazy {
    runCatching { RuntimeEffect.makeForShader(LIQUID_GLASS_LENS_SKSL) }.getOrNull()
}

internal actual fun liquidGlassLensEffect(spec: LiquidGlassLensSpec): RenderEffect? {
    if (softwareRendering) return null
    val shader = lensShader ?: return BlurEffect(spec.blurRadius, spec.blurRadius, TileMode.Clamp)
    // Same radius to sigma conversion as Compose's BlurEffect.
    val sigma = spec.blurRadius * 0.57735f + 0.5f
    val builder =
        RuntimeShaderBuilder(shader).apply {
            uniform("size", spec.size.width, spec.size.height)
            uniform("cornerRadius", spec.cornerRadius)
            uniform("bezel", spec.bezel)
            uniform("refraction", spec.refraction)
            uniform("dispersion", LIQUID_GLASS_DISPERSION)
            uniform("saturation", LIQUID_GLASS_SATURATION)
        }
    return ImageFilter
        .makeRuntimeShader(
            builder,
            arrayOf("content"),
            arrayOf(ImageFilter.makeBlur(sigma, sigma, FilterTileMode.CLAMP)),
        ).asComposeRenderEffect()
}
