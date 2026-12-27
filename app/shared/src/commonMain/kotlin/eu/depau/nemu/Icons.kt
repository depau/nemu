package eu.depau.nemu

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

/** Nemu's own signs, 24 units wide. Who shows them gives the colour. */
object Icons {
    val Pause = lines(2.6f, "M9 6v12M15 6v12")
    val Play = icon(1.8f, true, "M8.5 5.5v13l10 -6.5z")
    val Restart = lines(1.8f, "M19 12a7 7 0 1 1 -2.2 -5.1M19.2 4.2v4h-4")
    val Power = lines(1.8f, "M12 3.5v8M7.3 6.8a7 7 0 1 0 9.4 0")
    val Expand = lines(1.8f, "M6 9.5l6 6l6 -6")
    val Error = lines(1.8f, "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0zM12 7.5v5.5M12 16.4v.1")
    val Check = lines(2.2f, "M5.5 12.5l4.200 4.200l9 -9.500")
    val Dot = icon(0f, true, "M4.500 12a7.500 7.500 0 1 0 15 0a7.500 7.500 0 1 0 -15 0z")
    val Moon = icon(0f, true, "M19.800 15.150A8.400 8.400 0 0 1 8.850 4.200a8.400 8.400 0 1 0 10.950 10.950z")

    private fun lines(width: Float, path: String) = icon(width, false, path)

    private fun icon(width: Float, filled: Boolean, path: String): ImageVector =
        ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
            .addPath(
                PathParser().parsePathString(path).toNodes(),
                fill = if (filled) SolidColor(Color.White) else null,
                stroke = if (width > 0) SolidColor(Color.White) else null,
                strokeLineWidth = width,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            ).build()
}
