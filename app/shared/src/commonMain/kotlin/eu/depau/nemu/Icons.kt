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

    val Home = lines(1.8f, "M4 11l8 -7l8 7M6 9.500V20h4.500v-5.500h3V20H18V9.500")
    val Settings = lines(1.8f, "M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1M13 7a2 2 0 1 0 4 0a2 2 0 1 0 -4 0zM7 12a2 2 0 1 0 4 0a2 2 0 1 0 -4 0zM15 17a2 2 0 1 0 4 0a2 2 0 1 0 -4 0z")
    val Add = lines(1.8f, "M12 5v14M5 12h14")
    val Back = lines(1.8f, "M20 12H4.5M11 5.500l-6.500 6.500l6.500 6.500")
    val Edit = lines(1.8f, "M4.500 19.500l0.900 -4.400L16.200 4.300a1.600 1.600 0 0 1 2.300 0l1.200 1.200a1.600 1.600 0 0 1 0 2.300L8.900 18.600zM14.200 6.300l3.500 3.500")
    val Copy = lines(1.8f, "M9 8.500h9.500a1 1 0 0 1 1 1V20a1 1 0 0 1 -1 1H9a1 1 0 0 1 -1 -1V9.500a1 1 0 0 1 1 -1zM5 16h-0.500a1 1 0 0 1 -1 -1V4.500a1 1 0 0 1 1 -1H14a1 1 0 0 1 1 1V5")
    val Warning = lines(1.8f, "M12 4L21.500 20H2.500zM12 10v4.500M12 17.300v0.100")
    val Info = lines(1.8f, "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0zM12 11v5.500M12 7.600v.1")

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
