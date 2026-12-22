package com.metrolist.shared.ui.theme

import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.asComposeRenderEffect
import android.graphics.RenderEffect as PlatformRenderEffect

internal actual fun liquidGlassLensEffect(spec: LiquidGlassLensSpec): RenderEffect? =
    when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> {
            runCatching { lensEffect(spec) }
                .getOrElse { BlurEffect(spec.blurRadius, spec.blurRadius, TileMode.Clamp) }
        }

        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            BlurEffect(spec.blurRadius, spec.blurRadius, TileMode.Clamp)
        }

        else -> {
            null
        }
    }

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private fun lensEffect(spec: LiquidGlassLensSpec): RenderEffect {
    val shader =
        RuntimeShader(LIQUID_GLASS_LENS_SKSL).apply {
            setFloatUniform("size", spec.size.width, spec.size.height)
            setFloatUniform("cornerRadius", spec.cornerRadius)
            setFloatUniform("bezel", spec.bezel)
            setFloatUniform("refraction", spec.refraction)
            setFloatUniform("dispersion", LIQUID_GLASS_DISPERSION)
            setFloatUniform("saturation", LIQUID_GLASS_SATURATION)
        }
    return PlatformRenderEffect
        .createChainEffect(
            PlatformRenderEffect.createRuntimeShaderEffect(shader, "content"),
            PlatformRenderEffect.createBlurEffect(spec.blurRadius, spec.blurRadius, Shader.TileMode.CLAMP),
        ).asComposeRenderEffect()
}
