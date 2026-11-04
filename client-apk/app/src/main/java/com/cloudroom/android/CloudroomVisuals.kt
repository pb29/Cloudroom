package com.cloudroom.android

import android.graphics.RectF
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.*
import com.caverock.androidsvg.SVG

// Exact create-cloud / settings-cloud geometry from client/src/main.js, not a stock icon.
private const val CLOUD_PATH = "M388.527 317.44H101.915C54.679 317.44 16.386 279.073 16.386 231.744c0-42.356 30.678-77.512 70.979-84.436-.747-4.387-1.158-8.888-1.158-13.489 0-44 35.6-79.669 79.513-79.669 14.343 0 27.786 3.824 39.404 10.482C226.646 30.651 264.524 8.095 307.663 8.095c63.092 0 114.932 48.241 120.801 109.916 37.233 15.702 63.375 52.597 63.375 95.613 0 57.208-46.238 103.593-103.312 103.69Z"
private val originalCloud = PathParser().parsePathString(CLOUD_PATH).toPath()

data class CloudPalette(
    val accent: Color, val sky: Color = accent, val text: Color = accent,
    val surface: Color = Color.White, val top: Color = Color.White,
    val foot: Color = Color(0xFFE0EEFB), val entry: Color = Color(0xFFBBE1FD),
    val onAccent: Color = Color.White, val dark: Boolean = false,
) {
    val soft get() = lerp(accent, Color.White, .3f)
    val pale get() = if (dark) Color(0xFF293A50) else lerp(Color.White, accent, .14f)
    val mid get() = if (dark) Color(0xFF3C536E) else lerp(Color.White, accent, .55f)
    val subtle get() = if (dark) Color(0xFFA0B4C9) else lerp(text, Color.White, .35f)
    val panel get() = if (dark) surface else Color(0xFFF7FCFF)
}
val LocalCloudPalette = staticCompositionLocalOf { paletteFor("cloudroom") }
fun paletteFor(theme: String) = when (theme) {
    "darkcloud" -> CloudPalette(Color(0xFF4D7FAB), sky = Color(0xFF101925), text = Color(0xFFD0DFED),
        surface = Color(0xFF233145), top = Color(0xFF27374C), foot = Color(0xFF27374C), entry = Color(0xFF344A63), dark = true)
    "pastel" -> CloudPalette(Color(0xFFB1DAFD))
    else -> CloudPalette(Color(0xFF66CCFF))
}

object OriginalCloudShape : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val path = Path().apply { addPath(originalCloud); transform(Matrix().apply { scale(size.width / 500f, size.height / 330f) }) }
        return Outline.Generic(path)
    }
}

@Composable
fun SkyBackdrop(modifier: Modifier = Modifier, session: Boolean = false) {
    val p = LocalCloudPalette.current
    Canvas(modifier.fillMaxSize()) {
        drawRect(p.sky)
        if (session) {
            // Keep the desktop circles round. Crop the sides and extend only the flat cloud body
            // so portrait text stays inside the cloud instead of crossing the sky-colored lobes.
            val wide = size.width >= 600.dp.toPx()
            val cloudScale = size.width / if (wide) 700f else 550f
            val top = (if (wide) 32.dp else 110.dp).toPx()
            val bodyBottom = ((size.height - top) / cloudScale).coerceAtLeast(585f)
            withTransform({ translate(-(if (wide) 169f else 225f) * cloudScale, top); scale(cloudScale, cloudScale, Offset.Zero) }) {
                val fill = Brush.verticalGradient(listOf(p.top, if (p.dark) p.top else Color(0xFFF3F8FE), p.foot), endY = bodyBottom)
                drawCircle(fill, 169f, Offset(292f, 190f)); drawCircle(fill, 250f, Offset(610f, 160f))
                drawCircle(fill, 185f, Offset(860f, 400f)); drawCircle(fill, 180f, Offset(150f, 405f))
                drawRect(fill, Offset(150f, 300f), Size(710f, bodyBottom - 300f))
            }
        } else {
            val wide = size.width >= 600.dp.toPx()
            val cloudScale = size.width / if (wide) 684f else 330f
            withTransform({ translate(size.width * if (wide) .32f else -.14f, size.height * if (wide) .43f else .61f); scale(cloudScale, cloudScale, Offset.Zero) }) {
                drawPath(originalCloud, Brush.verticalGradient(listOf(p.top, p.foot), startY = 8f, endY = 318f))
            }
        }
    }
}

@Composable
fun SettingsCloud(modifier: Modifier = Modifier) {
    val p = LocalCloudPalette.current
    Canvas(modifier.fillMaxSize()) {
        drawRect(Color.Black.copy(alpha = .255f))
        withTransform({
            translate(size.width * 1.5f, -size.height * .17f)
            scale(-size.width * 2f / 500f, size.height * 1.3f / 330f, Offset.Zero)
        }) { drawPath(originalCloud, p.panel) }
    }
}

/** Reuses the exact desktop SVG assets, including its default water droplet and mute emoji. */
@Composable
fun OriginalEmoji(code: String, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val picture = remember(code) {
        val valid = code.lowercase().takeIf { it.matches(Regex("[a-f0-9-]{1,40}")) } ?: "1f4a7"
        val candidates = listOf("emoji_profile/$valid.svg", "emoji_system/$valid.svg", "emoji_profile_custom/$valid.svg", "emoji_profile/1f4a7.svg")
        candidates.firstNotNullOfOrNull { path -> runCatching { SVG.getFromAsset(context.assets, path).renderToPicture() }.getOrNull() }
    }
    Canvas(modifier) {
        if (picture != null) drawIntoCanvas { it.nativeCanvas.drawPicture(picture, RectF(0f, 0f, size.width, size.height)) }
    }
}

enum class CloudGlyph { Arrow, Leave, Search, Speaker, Muted, More, Close, Droplet }

/** Paths follow the desktop's inline SVG controls. */
@Composable
fun OriginalGlyph(glyph: CloudGlyph, modifier: Modifier = Modifier, color: Color = LocalCloudPalette.current.text) {
    Canvas(modifier) {
        if (glyph == CloudGlyph.Droplet) {
            val path = PathParser().parsePathString("M18 1C13 10 2 20 2 31a16 16 0 0 0 32 0C34 20 23 10 18 1Z").toPath()
            withTransform({ scale(size.width / 36f, size.height / 49f, Offset.Zero) }) { drawPath(path, color) }
            return@Canvas
        }
        val stroke = Stroke(width = 2.2f, cap = StrokeCap.Round, join = StrokeJoin.Round)
        withTransform({ scale(size.width / 24f, size.height / 24f, Offset.Zero) }) {
            fun path(data: String) = drawPath(PathParser().parsePathString(data).toPath(), color, style = stroke)
            when (glyph) {
                CloudGlyph.Arrow -> path("M5 12h14M13 6l6 6-6 6")
                CloudGlyph.Leave -> path("M19 12H5M11 6l-6 6 6 6")
                CloudGlyph.Search -> { drawCircle(color, 7f, Offset(10f, 10f), style = stroke); path("M15.5 15.5L22 22") }
                CloudGlyph.Speaker, CloudGlyph.Muted -> {
                    path("M4 9.5h3.5L12 5.5v13l-4.5-4H4z")
                    path(if (glyph == CloudGlyph.Muted) "M16 9.5l5 5M21 9.5l-5 5" else "M15.5 9a4 4 0 0 1 0 6M18.5 6.5a7.5 7.5 0 0 1 0 11")
                }
                CloudGlyph.More -> listOf(5f, 12f, 19f).forEach { drawCircle(color, 2f, Offset(it, 12f)) }
                CloudGlyph.Close -> path("M6 6L18 18M18 6L6 18")
                else -> Unit
            }
        }
    }
}
