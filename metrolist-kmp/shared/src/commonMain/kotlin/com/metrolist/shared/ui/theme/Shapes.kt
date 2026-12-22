/**
 * Metrolist Project (C) 2026
 * Licensed under GPL-3.0 | See git history for contributors
 */

package com.metrolist.shared.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.metrolist.shared.constants.ThumbnailCornerRadius
import com.metrolist.shared.settings.Settings

val MetrolistShapes =
    Shapes(
        extraSmall = RoundedCornerShape(12.dp),
        small = RoundedCornerShape(16.dp),
        medium = RoundedCornerShape(20.dp),
        large = RoundedCornerShape(26.dp),
        extraLarge = RoundedCornerShape(26.dp),
    )

private val LegacySmallThumbnailShape = RoundedCornerShape(6.dp)
private val EnhancedSmallThumbnailShape = RoundedCornerShape(8.dp)
private val LegacyThumbnailShape = RoundedCornerShape(8.dp)
private val EnhancedThumbnailShape = RoundedCornerShape(12.dp)
private val LegacyAlbumArtShape = RoundedCornerShape(16.dp)
private val EnhancedAlbumArtShape = RoundedCornerShape(26.dp)
private val LegacyGridCellShape = RoundedCornerShape(ThumbnailCornerRadius)

object ComponentShapes {
    val CardShape = RoundedCornerShape(16.dp)
    val BottomSheetShape = RoundedCornerShape(topStart = 26.dp, topEnd = 26.dp)
    val SmallThumbnailShape get() = uiEnhanced(LegacySmallThumbnailShape, EnhancedSmallThumbnailShape)
    val ThumbnailShape get() = uiEnhanced(LegacyThumbnailShape, EnhancedThumbnailShape)
    val AlbumArtShape get() = uiEnhanced(LegacyAlbumArtShape, EnhancedAlbumArtShape)
    val MenuExteriorShape = RoundedCornerShape(26.dp)
    val MenuGroupShape = RoundedCornerShape(16.dp)
    val MenuItemShape = RoundedCornerShape(12.dp)
    val SearchExteriorCornerRadius = 26.dp
    val SearchItemCornerRadius = 12.dp
}

fun <T> uiEnhanced(
    legacy: T,
    enhanced: T,
): T = if (Settings.shared.uiEnhancements) enhanced else legacy

fun gridCellShape(): RoundedCornerShape = uiEnhanced(LegacyGridCellShape, EnhancedThumbnailShape)

fun gridCellInset(): Dp = uiEnhanced(1.dp, 4.dp)
