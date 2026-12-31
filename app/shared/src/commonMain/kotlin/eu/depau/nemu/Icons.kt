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
    val Stop = icon(0f, true, "M7 7h10v10H7z")
    val Restart = lines(1.8f, "M19 12a7 7 0 1 1 -2.2 -5.1M19.2 4.2v4h-4")
    val Power = lines(1.8f, "M12 3.5v8M7.3 6.8a7 7 0 1 0 9.4 0")
    val Expand = lines(1.8f, "M6 9.5l6 6l6 -6")
    val Error = lines(1.8f, "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0zM12 7.5v5.5M12 16.4v.1")
    val Check = lines(2.2f, "M5.5 12.5l4.200 4.200l9 -9.500")
    val Dot = icon(0f, true, "M4.500 12a7.500 7.500 0 1 0 15 0a7.500 7.500 0 1 0 -15 0z")
    val Record = icon(0f, true, "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z M12 5a7 7 0 1 1 0 14a7 7 0 1 1 0-14z M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8z")
    val Moon = icon(0f, true, "M19.800 15.150A8.400 8.400 0 0 1 8.850 4.200a8.400 8.400 0 1 0 10.950 10.950z")
    val Save = lines(1.8f, "M5.500 3.500h11l4 4v13a1 1 0 0 1 -1 1h-14a1 1 0 0 1 -1 -1v-14.500a1 1 0 0 1 1 -1zM8 3.500v5h7v-5zM8 13.500h8v5h-8z")
    /** A clock whose hand runs backwards, counter-clockwise like the go-back itself. */
    val BackInTime = icon(1.8f, true, "M3.500 12a8.500 8.500 0 1 0 8.500 -8.500a9.200 9.200 0 0 0 -6.300 2.600L3.500 8M3.500 3.500v4.500h4.500M12 7.500v4.500l3.500 2")

    val Home = lines(1.8f, "M4 11l8 -7l8 7M6 9.500V20h4.500v-5.500h3V20H18V9.500")
    val Settings = lines(1.8f, "M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1M13 7a2 2 0 1 0 4 0a2 2 0 1 0 -4 0zM7 12a2 2 0 1 0 4 0a2 2 0 1 0 -4 0zM15 17a2 2 0 1 0 4 0a2 2 0 1 0 -4 0z")
    val Add = lines(1.8f, "M12 5v14M5 12h14")
    val Picture = lines(1.8f, "M5.500 4.500h13a1 1 0 0 1 1 1v13a1 1 0 0 1 -1 1h-13a1 1 0 0 1 -1 -1v-13a1 1 0 0 1 1 -1zM5 17l4.500 -5l3 3l2.500 -2.500l4 4M14.500 8.500v.01")
    val Folder = lines(1.8f, "M4.500 18.500h15a1 1 0 0 0 1 -1V8.500a1 1 0 0 0 -1 -1H12l-2 -2.500H4.500a1 1 0 0 0 -1 1v11.500a1 1 0 0 0 1 1z")
    val File = lines(1.8f, "M6.500 3.500H14l4.500 4.500v12h-12a1 1 0 0 1 -1 -1v-14.500a1 1 0 0 1 1 -1zM13.500 4v4.500H18")
    val Phone = lines(1.8f, "M8 3h8a1 1 0 0 1 1 1v16a1 1 0 0 1 -1 1H8a1 1 0 0 1 -1 -1V4a1 1 0 0 1 1 -1zM10 6.500h4v5h-4zM10 15.500h.01M14 15.500h.01M10 18h.01M14 18h.01")
    val Card = lines(1.8f, "M7 3.500h7l4 4V19.500a1 1 0 0 1 -1 1H7a1 1 0 0 1 -1 -1V4.500a1 1 0 0 1 1 -1zM9.500 7v3M12.500 7v3")
    val Person = lines(1.8f, "M8.500 8a3.500 3.500 0 1 0 7 0a3.500 3.500 0 1 0 -7 0zM5 20c0 -4 3 -6 7 -6s7 2 7 6")
    val Close = lines(1.8f, "M6 6l12 12M18 6l-12 12")
    val Back = lines(1.8f, "M20 12H4.5M11 5.500l-6.500 6.500l6.500 6.500")
    val Edit = lines(1.8f, "M4.500 19.500l0.900 -4.400L16.200 4.300a1.600 1.600 0 0 1 2.300 0l1.200 1.200a1.600 1.600 0 0 1 0 2.300L8.900 18.600zM14.200 6.300l3.500 3.500")
    val Copy = lines(1.8f, "M9 8.500h9.500a1 1 0 0 1 1 1V20a1 1 0 0 1 -1 1H9a1 1 0 0 1 -1 -1V9.500a1 1 0 0 1 1 -1zM5 16h-0.500a1 1 0 0 1 -1 -1V4.500a1 1 0 0 1 1 -1H14a1 1 0 0 1 1 1V5")
    val Warning = lines(1.8f, "M12 4L21.500 20H2.500zM12 10v4.500M12 17.300v0.100")
    val Next = lines(1.8f, "M9.500 6l6 6l-6 6")
    val Gear = lines(1.8f, "M10.150 2.890L13.850 2.890L14.070 5.310L15.270 5.810L17.140 4.250L19.750 6.860L18.190 8.730L18.690 9.930L21.110 10.150L21.110 13.850L18.690 14.070L18.190 15.270L19.750 17.140L17.140 19.750L15.270 18.190L14.070 18.690L13.850 21.110L10.150 21.110L9.930 18.690L8.730 18.190L6.860 19.750L4.250 17.140L5.810 15.270L5.310 14.070L2.890 13.850L2.890 10.150L5.310 9.930L5.810 8.730L4.250 6.860L6.860 4.250L8.730 5.810L9.930 5.310zM15.200 12a3.200 3.200 0 1 1 -6.400 0a3.200 3.200 0 1 1 6.400 0z")
    val More = icon(2.6f, false, "M12 5.500v.01M12 12v.01M12 18.500v.01")
    val Chat = lines(1.8f, "M21 11.500a8.400 8.400 0 0 1 -0.900 3.800a8.500 8.500 0 0 1 -7.600 4.700a8.400 8.400 0 0 1 -3.800 -0.900L3 21l1.900 -5.700a8.400 8.400 0 0 1 -0.900 -3.800a8.500 8.500 0 0 1 4.700 -7.600a8.400 8.400 0 0 1 3.800 -0.900L12.700 3a8.500 8.500 0 0 1 8 8z")
    val Done = lines(1.8f, "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0zM8 12.500l2.800 2.800l5.400 -6")
    val Disc = lines(1.8f, "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0zM9.500 12a2.500 2.500 0 1 0 5 0a2.500 2.500 0 1 0 -5 0z")
    val Out = lines(1.8f, "M13.500 4.500H19.500V10.500M19.500 4.500L11 13M17.500 13.500V18.500a1 1 0 0 1 -1 1H5.500a1 1 0 0 1 -1 -1V7.500a1 1 0 0 1 1 -1H10.500")
    val Search = lines(1.8f, "M4 10.500a6.500 6.500 0 1 0 13 0a6.500 6.500 0 1 0 -13 0zM15.300 15.300L20 20")
    val Chip = lines(1.8f, "M7 5.500h10a1.500 1.500 0 0 1 1.500 1.500v10a1.500 1.500 0 0 1 -1.500 1.500H7a1.500 1.500 0 0 1 -1.500 -1.500V7a1.500 1.500 0 0 1 1.500 -1.500zM9.500 2.800v2.700M14.500 2.800v2.700M9.500 18.500v2.700M14.500 18.500v2.700M2.800 9.500h2.700M2.800 14.500h2.700M18.500 9.500h2.700M18.500 14.500h2.700")
    val Info = lines(1.8f, "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0zM12 11v5.500M12 7.600v.1")

    val Devices = lines(1.8f, "M3 17.500h9M5 14.500v-8a1 1 0 0 1 1 -1h13M16.500 9h3.500a1 1 0 0 1 1 1v8.500a1 1 0 0 1 -1 1h-3.500a1 1 0 0 1 -1 -1V10a1 1 0 0 1 1 -1z")
    val Bluetooth = lines(1.8f, "M7 8l10 8l-5 4V4l5 4l-10 8")
    val Note = lines(1.8f, "M9 18.5V5.5l10 -2v12.7M9 18.5a2.5 2.5 0 1 1 -5 0a2.5 2.5 0 1 1 5 0zM19 16.2a2.5 2.5 0 1 1 -5 0a2.5 2.5 0 1 1 5 0z")
    val Bin = lines(1.8f, "M5 7h14M9.500 7V4.500h5V7M7 7l0.800 12.500h8.400L17 7M10.500 10.500v5.500M13.500 10.500v5.500")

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
