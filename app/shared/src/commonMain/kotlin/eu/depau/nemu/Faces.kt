package eu.depau.nemu

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sign
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The shape of the phone's display. */

/** Over the last picture while the phone stands still. */
private val Dim = Color(0xA0000000)
private val Dimmed = ColorFilter.tint(Dim, BlendMode.SrcAtop)

/** The phone's display fills the whole of `this`. A new picture only draws it again. */
private fun DrawScope.lcd(phone: Phone) = display(phone, Rect(Offset.Zero, size))

/** What the panel shows, including a readable, dim picture when its backlight is off. */
fun DrawScope.display(phone: Phone, at: Rect) {
    val state = phone.status.state
    val still = state == PhoneState.PAUSED || state == PhoneState.CRASHED
    if (phone.status.dark) return
    phone.serial // draw again when it changes
    val left = at.left.roundToInt()
    val top = at.top.roundToInt()
    val size = IntSize(at.right.roundToInt() - left, at.bottom.roundToInt() - top)
    // Dots that are this large have edges, and so have those that are all the same.
    val edges = size.width > phone.model.width * 3 || size.width % phone.model.width == 0 && size.height % phone.model.height == 0
    drawImage(phone.picture, dstOffset = IntOffset(left, top), dstSize = size, filterQuality = if (edges) FilterQuality.None else FilterQuality.Low)
    // A TFT without its backlight is still visible in ambient light. This floor is a rendering
    // choice, not a measured reflectance of the phone's panel.
    val shade = 0.8f * (1f - phone.status.brightness / 100f)
    if (shade > 0f) drawRect(Color.Black.copy(alpha = shade), at.topLeft, at.size)
    if (still) drawRect(Dim, at.topLeft, at.size)
}

/** Each finger holds the key below it when it came down, until it leaves; `keyAt` gets pixels. */
private fun Modifier.keys(keypad: Keypad, onDown: () -> Unit, keyAt: (Offset, IntSize) -> Key?) =
    pointerInput(keypad, keyAt) {
        awaitEachGesture {
            val held = mutableMapOf<PointerId, Key>()
            try {
                do {
                    val event = awaitPointerEvent()
                    for (change in event.changes) {
                        if (change.changedToDown()) {
                            change.consume()
                            onDown()
                            val key = keyAt(change.position, size) ?: continue
                            if (key !in held.values && keypad.press(key)) held[change.id] = key
                        } else if (change.changedToUpIgnoreConsumed()) {
                            held.remove(change.id)?.let(keypad::release)
                        }
                    }
                } while (event.changes.any { it.pressed })
            } finally {
                held.values.forEach(keypad::release)
            }
        }
    }

/** A finger or the mouse moves the upper part of a slide phone. [upper] and [way] get pixels: whether that is there, and how
 *  far it goes from open to closed. */
private fun Modifier.slider(slider: Slider, upper: (Offset, IntSize) -> Boolean, way: (IntSize) -> Float) = pointerInput(slider) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        if (!upper(down.position, size)) return@awaitEachGesture
        val speed = VelocityTracker().apply { addPosition(down.uptimeMillis, down.position) }
        // Where the finger was when it got hold of the slide, and where that was.
        var from = down.position.y
        var start = slider.at
        var begun = slider.moves // a finger stops it at once
        if (begun) slider.grab()
        try {
            while (!begun || slider.held) {
                val change = awaitPointerEvent().changes.find { it.id == down.id } ?: break
                speed.addPosition(change.uptimeMillis, change.position)
                val now = speed.calculateVelocity().y / way(size)
                if (!change.pressed) {
                    // Android takes a touch away with an end that is consumed already.
                    if (begun) slider.release(if (change.isConsumed) 0f else now)
                    break
                }
                val moved = change.position.y - from
                if (!begun) {
                    if (abs(moved) <= viewConfiguration.touchSlop) continue
                    from += sign(moved) * viewConfiguration.touchSlop
                    slider.grab()
                    start = slider.at
                    begun = true
                }
                change.consume()
                slider.drag(start + (change.position.y - from) / way(size), now, change.uptimeMillis)
            }
        } finally {
            if (begun) slider.release() // if it is still held
        }
    }
}

/** A button that opens a slide phone and closes it. */
internal fun Modifier.slide(phone: Phone, keypad: Keypad): Modifier {
    val what = slideLabel(phone)
    return clickable(role = Role.Button, onClickLabel = what) { keypad.slide(!phone.status.open) }.semantics { contentDescription = what }
}

internal fun slideLabel(phone: Phone) = if (phone.status.open) "Close the phone" else "Open the phone"

/** Where the upper part goes when the button is pressed: down if the phone is open. */
@Composable
internal fun SlideIcon(phone: Phone, colour: Color) = Icon(Icons.Expand, null, Modifier.rotate(if (phone.status.open) 0f else 180f), colour)

/** The wheel of a mouse over the display: Up or Down, once for each step. */
private fun Modifier.wheel(keypad: Keypad) = pointerInput(keypad) {
    awaitPointerEventScope {
        var turned = 0f
        while (true) {
            val event = awaitPointerEvent()
            if (event.type != PointerEventType.Scroll) continue
            turned += event.changes[0].scrollDelta.y // a touchpad gives parts of a step
            while (abs(turned) >= 1) {
                val key = if (turned > 0) Key.DOWN else Key.UP
                if (keypad.press(key)) keypad.release(key)
                turned -= sign(turned)
            }
        }
    }
}

/** For screen readers, which press and release in one, or hold. */
@Composable
private fun Modifier.keySemantics(key: Key, keypad: Keypad): Modifier {
    val scope = rememberCoroutineScope()
    return semantics {
        contentDescription = key.label
        role = Role.Button
        if (keypad.blocked || keypad.covers(key)) disabled()
        onClick {
            keypad.press(key).also { if (it) keypad.release(key) }
        }
        // Long enough for the end key to switch the phone off.
        onLongClick("hold the key") {
            keypad.press(key).also {
                if (it) scope.launch {
                    try {
                        delay(4000)
                    } finally {
                        keypad.release(key)
                    }
                }
            }
        }
    }
}

// ---- A skin ----

/** The phone: a skin with the live display in its window. `sign` is laid over the display. [sharp]: see [sharpDisplay].
 *  A slide phone has room for the open one, and is in the middle of it also when it is closed: see [Slide]. */
@Composable
fun SkinFace(
    loaded: LoadedSkin, phone: Phone, keypad: Keypad, onDown: () -> Unit, modifier: Modifier = Modifier, sharp: Boolean = false,
    sign: @Composable BoxScope.() -> Unit,
) {
    val open = loaded.skin
    val closed = loaded.closed
    val shown = closed?.takeUnless { phone.status.open } ?: loaded
    val skin = shown.skin
    val slider = keypad.slider
    if (phone.model.slides) {
        val scope = rememberCoroutineScope()
        DisposableEffect(slider, scope) {
            slider.attach(scope)
            onDispose { slider.detach(scope) }
        }
        LaunchedEffect(slider, phone.status.open) {
            delay(150) // what the phone says can be a little behind
            slider.follow()
        }
    }
    val slide = remember(skin) { Slide(open, skin) }
    val model = phone.model.takeIf { sharp }
    val keyAt = remember(slide, model) {
        { at: Offset, area: IntSize -> slide.keyAt(Fit(open, area, model).front(at, slide, slider.at), slider.at) }
    }
    // All of the phone but its keys and its display. What is below the closed one is the lower part.
    val upper = remember(slide, model) {
        { at: Offset, area: IntSize ->
            val on = Fit(open, area, model).front(at, slide, slider.at)
            val height = (open.closed ?: open).size.height
            Rect(0f, 0f, skin.size.width, height).contains(on) && !skin.screen.contains(on) && slide.keyAt(on, slider.at) == null
        }
    }
    // A gesture goes on while the phone changes from open to closed, and these with it.
    val upperNow by rememberUpdatedState(upper)
    val modelNow by rememberUpdatedState(model)
    val order = remember(skin) { skin.keys.keys.toList() }
    Layout(
        modifier = modifier.fillMaxSize().keys(keypad, onDown, keyAt).then(
            if (phone.model.slides) Modifier.slider(slider, { at, area -> upperNow(at, area) }) { area ->
                // A skin that always looks the same is moved unseen.
                if (slide.way == 0f) area.height / 6f else Fit(open, area, modelNow).scale * slide.way / 2
            } else Modifier,
        ),
        content = {
            // Each layer is a node of its own, so that a new picture on the display draws only that.
            Spacer(Modifier.drawBehind { lower(loaded, slider.at, if (keypad.blocked) Dimmed else null) })
            Spacer(Modifier.drawBehind { closed?.let { upper(it, slider.at, slide, keypad.held, if (keypad.blocked) Dimmed else null) } })
            Spacer(Modifier.isDisplay().drawBehind { lcd(phone) })
            Spacer(Modifier.drawBehind { shown.overlay?.takeIf { !phone.status.dark }?.let { picture(it) } })
            Spacer(Modifier.drawBehind { pressed(shown, keypad.held, slide, slider) })
            Spacer(Modifier.drawBehind { if (phone.status.keyLight) light(loaded, slider.at) })
            Spacer(Modifier.drawBehind { closed?.lit?.takeIf { phone.status.keyLight && slider.at > 0 }?.let { picture(it) } })
            Box(Modifier.swipe(keypad).wheel(keypad), content = sign)
            for (key in order) Spacer(Modifier.pointerHoverIcon(PointerIcon.Hand).keySemantics(key, keypad))
        },
    ) { parts, constraints ->
        val fit = Fit(open, IntSize(constraints.maxWidth, constraints.maxHeight), model)
        val front = Rect(Offset.Zero, skin.size)
        val areas = listOf(
            open.idle.area, closed?.skin?.idle?.area ?: front, skin.screen, skin.overlay?.area ?: skin.screen, front,
            open.lit?.area ?: front, closed?.skin?.lit?.area ?: front, skin.screen,
        ) + order.map { skin.keys.getValue(it) }
        val placed = parts.mapIndexed { i, part ->
            if (i == 2 || i == 7) fit.display?.let { return@mapIndexed part.measure(Constraints.fixed(it.width, it.height)) to it.topLeft }
            val area = areas[i]
            // From edge to edge, so that neighbours meet.
            val left = (fit.corner.x + area.left * fit.scale).roundToInt()
            val top = (fit.corner.y + area.top * fit.scale).roundToInt()
            val right = (fit.corner.x + area.right * fit.scale).roundToInt()
            val bottom = (fit.corner.y + area.bottom * fit.scale).roundToInt()
            part.measure(Constraints.fixed(max(0, right - left), max(0, bottom - top))) to IntOffset(left, top)
        }
        layout(constraints.maxWidth, constraints.maxHeight) {
            // Read here, so that a movement only places the parts again.
            val now = slider.at
            val down = fit.down(slide, now)
            val keys = placed.size - order.size
            placed.forEachIndexed { i, (part, at) ->
                val lower = if (i < keys) 0f else slide.lower(order[i - keys], now)
                part.place(at + IntOffset(0, down + (lower * fit.scale).roundToInt()))
            }
        }
    }
}

/** How the parts of a slide phone move, in units of the front; [shown] is the open or the closed one. The closed one is in
 *  the middle too. So the upper part goes down by half the way, and the lower one comes up by the other half. */
private class Slide(open: Skin, private val shown: Skin) {
    private val closed = open.closed
    val way = if (closed == null) 0f else open.size.height - closed.size.height

    /** The lower end of the upper part. */
    val edge = (closed ?: open).size.height

    /** These keys are on the lower part: they are elsewhere on the closed phone, or it covers them. */
    private val lower = if (closed == null) emptySet() else open.keys.filter { (key, area) -> closed.keys[key] != area }.keys

    /** How far this key is from its place in [shown], seen from the upper part. */
    fun lower(key: Key, slid: Float) = if (key !in lower) 0f else if (shown === closed) (1 - slid) * way else -slid * way

    /** The closed phone has no such key: the upper part is over it, as far as it reaches. */
    fun covered(key: Key) = key in lower && key !in closed!!.keys

    /** The closed phone has this key in the layer for the side, which shows it while the slide is on its way. */
    fun atSide(key: Key, slid: Float): Boolean {
        val area = closed?.side?.keys?.area ?: return false
        return slid > 0 && slid < 1 && key in lower && closed.keys[key]?.overlaps(area) == true
    }

    /** Between two keys there is none: that is better than the wrong one. */
    fun keyAt(at: Offset, slid: Float): Key? = shown.keys.entries.find { (key, area) ->
        area.contains(at - Offset(0f, lower(key, slid))) &&
            (slid == 0f || !covered(key) || at.y >= edge) // not through the upper part
    }?.key
}

/** The skin as large as it fits, in the middle. With a [model], a little smaller, so that its display is sharp. */
private class Fit(skin: Skin, area: IntSize, model: Model?) {
    private val largest = min(area.width / skin.size.width, area.height / skin.size.height)
    private val sharp = model?.sharpSize(skin.screen.size * largest)
    // The window in the skin may have a slightly different shape, and must not cover any of the display.
    val scale = sharp?.let { max(it.width / skin.screen.width, it.height / skin.screen.height) } ?: largest
    val corner = Offset((area.width - skin.size.width * scale) / 2, (area.height - skin.size.height * scale) / 2)

    /** How many pixels the upper part is further down than on the open phone. */
    fun down(slide: Slide, slid: Float) = (slid * slide.way / 2 * scale).roundToInt()

    /** This pixel on the front, seen from the upper part. */
    fun front(at: Offset, slide: Slide, slid: Float) = (at - corner - Offset(0f, down(slide, slid).toFloat())) / scale

    /** Where the display is, if it is sharp: in the middle of its window. */
    val display = sharp?.let {
        val middle = corner + skin.screen.center * scale
        IntRect(IntOffset((middle.x - it.width / 2f).roundToInt(), (middle.y - it.height / 2f).roundToInt()), it)
    }
}

/** As large as it fits in the shape of the display. */
private fun Modifier.displaySize(model: Model, sharp: Boolean) = layout { part, room ->
    val width = min(room.maxWidth.toFloat(), room.maxHeight * model.shape)
    val size = model.sharpSize(Size(room.maxWidth.toFloat(), room.maxHeight.toFloat())).takeIf { sharp }
        ?: IntSize(width.roundToInt(), (width / model.shape).roundToInt())
    val placed = part.measure(Constraints.fixed(size.width, size.height))
    layout(size.width, size.height) { placed.place(0, 0) }
}

private fun DrawScope.picture(image: ImageBitmap, alpha: Float = 1f, filter: ColorFilter? = null) = drawImage(
    image, dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()), alpha = alpha, colorFilter = filter,
    filterQuality = FilterQuality.Medium,
)

/** Where this height of the front is, in the picture of [layer], which `this` is. A whole pixel: two parts that meet there show no line. */
private fun DrawScope.heightIn(layer: Skin.Layer, height: Float) =
    ((height - layer.area.top) * size.height / layer.area.height).roundToInt().toFloat()

/** The open phone. Its lower half goes up behind the closed one, which [upper] draws over it. */
private fun DrawScope.lower(loaded: LoadedSkin, slid: Float, filter: ColorFilter?) {
    val closed = loaded.skin.closed
    if (closed == null || slid == 0f) return picture(loaded.idle, filter = filter)
    if (slid == 1f) return
    val idle = loaded.skin.idle
    val middle = heightIn(idle, closed.size.height / 2)
    clipRect(top = middle) { translate(top = -slid * travel(loaded.skin, closed, idle)) { picture(loaded.idle, filter = filter) } }
    // One row more: the closed one may begin a row later.
    if (closed.side == null) clipRect(bottom = middle + 1) { picture(loaded.idle, filter = filter) }
}

/** The closed phone. Keys at the side of the lower part are elsewhere in the two pictures: they move in a layer of their own,
 *  and without one they fade. */
private fun DrawScope.upper(closed: LoadedSkin, slid: Float, slide: Slide, held: Set<Key>, filter: ColorFilter?) {
    if (slid == 0f) return
    if (slid == 1f) return picture(closed.idle, filter = filter)
    closed.side?.let { return upper(closed, it, (1 - slid) * slide.way, held.filter { key -> slide.atSide(key, slid) }, filter) }
    val middle = heightIn(closed.skin.idle, closed.skin.size.height / 2)
    clipRect(bottom = middle) { picture(closed.idle, slid, filter) }
    clipRect(top = middle) { picture(closed.idle, filter = filter) }
}

/** The closed phone without its keys at the side, and then those, [down] units of the front below their place. */
private fun DrawScope.upper(closed: LoadedSkin, side: SidePart<ImageBitmap>, down: Float, held: List<Key>, filter: ColorFilter?) {
    val idle = closed.skin.idle.area
    val layers = closed.skin.side!!
    val x = size.width / idle.width
    val y = size.height / idle.height
    fun Rect.here() = Rect((left - idle.left) * x, (top - idle.top) * y, (right - idle.left) * x, (bottom - idle.top) * y)
    fun part(image: ImageBitmap, area: Rect) = withTransform({
        translate(area.left, area.top)
        scale(area.width / image.width, area.height / image.height, Offset.Zero)
    }) { drawImage(image, dstSize = IntSize(image.width, image.height), colorFilter = filter, filterQuality = FilterQuality.Medium) }

    // Only the pixels that it fills, so that the two pictures meet without a line. A hair more or less is none.
    val behind = layers.behind.area.here()
    fun inside(how: ClipOp, draw: DrawScope.() -> Unit) =
        clipRect(ceil(behind.left - 0.01f), ceil(behind.top - 0.01f), floor(behind.right + 0.01f), floor(behind.bottom + 0.01f), how, draw)
    inside(ClipOp.Difference) { picture(closed.idle, filter = filter) }
    inside(ClipOp.Intersect) { part(side.behind, behind) }
    translate(top = down * y) {
        val pressed = Path().apply { for (key in held) addRect(closed.skin.keys.getValue(key).here()) }
        clipPath(pressed, ClipOp.Difference) { part(side.keys, layers.keys.area.here()) }
        if (held.isNotEmpty()) clipPath(pressed) { part(side.pressed, layers.pressed.area.here()) }
    }
}

/** The light of the keys of the open phone, as far as they look out. */
private fun DrawScope.light(loaded: LoadedSkin, slid: Float) {
    val image = loaded.lit ?: return
    val closed = loaded.skin.closed
    if (closed == null || slid == 0f) return picture(image)
    val lit = loaded.skin.lit!!
    clipRect(top = heightIn(lit, closed.size.height), bottom = Float.MAX_VALUE) {
        translate(top = -slid * travel(loaded.skin, closed, lit)) { picture(image) }
    }
}

private fun DrawScope.travel(open: Skin, closed: Skin, layer: Skin.Layer) =
    (open.size.height - closed.size.height) * size.height / layer.area.height

/** `this` is the whole front. */
private fun DrawScope.pressed(loaded: LoadedSkin, held: Set<Key>, slide: Slide, slider: Slider) {
    val image = loaded.pressed ?: return
    val scale = size.width / loaded.skin.size.width
    val area = loaded.skin.pressed!!.area
    for (key in held) {
        if (slide.atSide(key, slider.at)) continue // [upper] draws it
        val down = slide.lower(key, slider.at)
        val r = (loaded.skin.keys[key] ?: continue).translate(0f, down)
        // What the upper part covers is not seen.
        val top = if (down != 0f && slide.covered(key)) max(r.top, slide.edge) else r.top
        if (top < r.bottom) clipRect(r.left * scale, top * scale, r.right * scale, r.bottom * scale) {
            drawImage(
                image,
                dstOffset = IntOffset((area.left * scale).roundToInt(), ((area.top + down) * scale).roundToInt()),
                dstSize = IntSize((area.width * scale).roundToInt(), (area.height * scale).roundToInt()),
                filterQuality = FilterQuality.Medium,
            )
        }
    }
}

// ---- The large keys ----

private val Silver = Color(0xFFB8B8BC)
private val KeyText = Color(0xFFE8E8EA)

/** The face that fills the display, after photos of the real phone: the screen; the function keys,
 *  with the square scroll key between them; a silver line; the number keys. It is there when a skin
 *  cannot be loaded. The keys keep the typeface of the system. */
@Composable
fun LargeKeys(
    phone: Phone, keypad: Keypad, onDown: () -> Unit, modifier: Modifier = Modifier, sharp: Boolean = false, sign: @Composable BoxScope.() -> Unit,
) {
    val menu = Key.MENU in phone.model.keys // as on a 3310
    Column(modifier.fillMaxSize().background(Color.Black)) {
        // The key is on the top edge of the phone.
        if (menu) FlatKey(Key.END, keypad, onDown, Modifier.align(Alignment.End).fillMaxWidth(1 / 3f).height(48.dp)) {
            Icon(Icons.Power, null, tint = KeyText)
        }
        // So are these, and the volume keys at its side.
        if (Key.VOLUME_UP in phone.model.keys) Row(Modifier.fillMaxWidth().height(48.dp)) {
            FlatKey(Key.VOLUME_DOWN, keypad, onDown, Modifier.weight(1f)) { KeyLabel("Vol −") }
            FlatKey(Key.VOLUME_UP, keypad, onDown, Modifier.weight(1f)) { KeyLabel("Vol +") }
            if (Key.CAMERA in phone.model.keys) FlatKey(Key.CAMERA, keypad, onDown, Modifier.weight(1f)) { KeyLabel("Photo") }
            if (phone.model.slides) Box(Modifier.weight(1f).fillMaxHeight().slide(phone, keypad), Alignment.Center) { SlideIcon(phone, KeyText) }
            if (Key.POWER in phone.model.keys) FlatKey(Key.POWER, keypad, onDown, Modifier.weight(1f)) { Icon(Icons.Power, null, tint = KeyText) }
        }
        if (Key.PLAY in phone.model.keys) Row(Modifier.fillMaxWidth().height(48.dp)) {
            FlatKey(Key.REWIND, keypad, onDown, Modifier.weight(1f)) { KeyLabel("«") }
            FlatKey(Key.PLAY, keypad, onDown, Modifier.weight(1f)) { KeyLabel("Play") }
            FlatKey(Key.FORWARD, keypad, onDown, Modifier.weight(1f)) { KeyLabel("»") }
        }
        Box(Modifier.weight(1f).fillMaxWidth(), if (menu) Alignment.Center else Alignment.TopCenter) {
            Box(
                Modifier.displaySize(phone.model, sharp).isDisplay()
                    .drawBehind {
                        drawRect(Unlit)
                        lcd(phone)
                    }.swipe(keypad).wheel(keypad),
                content = sign,
            )
        }
        Row(Modifier.fillMaxWidth().height(152.dp), verticalAlignment = Alignment.CenterVertically) {
            @Composable
            fun Side(soft: Key, below: Key, colour: Color) = Column(Modifier.weight(1f).fillMaxHeight()) {
                FlatKey(soft, keypad, onDown, Modifier.weight(1f)) { KeyLabel("—") }
                FlatKey(below, keypad, onDown, Modifier.weight(1f)) { Handset(colour, below == Key.END) }
            }
            if (menu) {
                FlatKey(Key.CLEAR, keypad, onDown, Modifier.weight(1f)) { KeyLabel("C") }
                FlatKey(Key.MENU, keypad, onDown, Modifier.weight(1f)) {
                    Spacer(Modifier.size(64.dp, 8.dp).background(Silver, RoundedCornerShape(4.dp)))
                }
                Column(Modifier.weight(1f)) {
                    FlatKey(Key.UP, keypad, onDown, Modifier.weight(1f)) { KeyLabel("▴") }
                    FlatKey(Key.DOWN, keypad, onDown, Modifier.weight(1f)) { KeyLabel("▾") }
                }
            } else {
                Side(Key.SOFT_LEFT, Key.CALL, Color(0xFF35C04A))
                ScrollKey(keypad, onDown)
                Side(Key.SOFT_RIGHT, Key.END, Color(0xFFE53040))
            }
        }
        Spacer(Modifier.fillMaxWidth().height(3.dp).background(Silver))
        // Like on the phone, the digit is on the outer side in the right column.
        val rows = listOf(
            listOf(Key.N1 to "1 ∞", Key.N2 to "2 abc", Key.N3 to "def 3"),
            listOf(Key.N4 to "4 ghi", Key.N5 to "5 jkl", Key.N6 to "mno 6"),
            listOf(Key.N7 to "7 pqrs", Key.N8 to "8 tuv", Key.N9 to "wxyz 9"),
            listOf(Key.STAR to "* +", Key.N0 to "0", Key.HASH to "⇧ #"),
        )
        rows.forEachIndexed { i, row ->
            if (i > 0) Spacer(Modifier.fillMaxWidth().padding(horizontal = 40.dp).height(1.dp).background(Color(0xFF3A3A3E)))
            Row(Modifier.fillMaxWidth().height(60.dp)) {
                for ((key, label) in row) FlatKey(key, keypad, onDown, Modifier.weight(1f)) { KeyLabel(label) }
            }
        }
    }
}

@Composable
private fun FlatKey(key: Key, keypad: Keypad, onDown: () -> Unit, modifier: Modifier, content: @Composable BoxScope.() -> Unit) {
    val keyAt = remember(key) { { _: Offset, _: IntSize -> key } }
    Box(
        modifier.fillMaxSize().alpha(if (keypad.blocked || keypad.covers(key)) 0.38f else 1f).pointerHoverIcon(PointerIcon.Hand).keySemantics(key, keypad).keys(keypad, onDown, keyAt)
            .drawBehind { if (key in keypad.held) drawRect(Color.White.copy(alpha = 0.24f)) },
        Alignment.Center,
        content = content,
    )
}

/** The digit or sign is larger than the rest. */
@Composable
private fun KeyLabel(label: String) {
    val text = remember(label) {
        buildAnnotatedString {
            for (c in label)
                if (c in "0123456789*#—C") withStyle(SpanStyle(fontSize = 22.4.sp)) { append(c) } else append(c)
        }
    }
    Text(text, color = KeyText, fontSize = 14.sp, fontFamily = FontFamily.Default, maxLines = 1)
}

@Composable
private fun ScrollKey(keypad: Keypad, onDown: () -> Unit) {
    val outer = RoundedCornerShape(22.dp)
    val inner = RoundedCornerShape(12.dp)
    Column(Modifier.size(136.dp).clip(outer).background(Color(0xFF202022)).border(6.dp, Silver, outer)) {
        FlatKey(Key.UP, keypad, onDown, Modifier.weight(2f)) { KeyLabel("▴") }
        Row(Modifier.weight(5f)) {
            FlatKey(Key.LEFT, keypad, onDown, Modifier.weight(2f)) { KeyLabel("◂") }
            FlatKey(Key.CENTRE, keypad, onDown, Modifier.weight(5f).clip(inner).background(Color(0xFF0A0A0B))
                .border(1.dp, Color(0xFF606064), inner)) {}
            FlatKey(Key.RIGHT, keypad, onDown, Modifier.weight(2f)) { KeyLabel("▸") }
        }
        FlatKey(Key.DOWN, keypad, onDown, Modifier.weight(2f)) { KeyLabel("▾") }
    }
}

/** A handset lying on its ears; the end key has the power sign below it. */
@Composable
private fun Handset(colour: Color, power: Boolean) = Spacer(
    Modifier.size(32.dp, 20.dp).drawBehind {
        val path = Path().apply {
            moveTo(2f, 12f)
            lineTo(2f, 8f)
            quadraticTo(2f, 2f, 8f, 2f)
            lineTo(24f, 2f)
            quadraticTo(30f, 2f, 30f, 8f)
            lineTo(30f, 12f)
        }
        scale(size.width / 32, Offset.Zero) {
            drawPath(path, colour, style = Stroke(2.5f))
            if (power) {
                drawCircle(colour, 5f, Offset(16f, 12f), style = Stroke(2.5f))
                drawLine(colour, Offset(16f, 10f), Offset(16f, 14f), 2.5f)
            }
        }
    },
)
