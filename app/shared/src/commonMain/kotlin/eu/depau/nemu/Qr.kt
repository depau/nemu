package eu.depau.nemu

/*
 * Follows the QR Code generator library of Project Nayuki (MIT License):
 * https://github.com/nayuki/QR-Code-generator
 *
 * Copyright (c) Project Nayuki. (MIT License)
 * https://www.nayuki.io/page/qr-code-generator-library
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy of
 * this software and associated documentation files (the "Software"), to deal in
 * the Software without restriction, including without limitation the rights to
 * use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
 * the Software, and to permit persons to whom the Software is furnished to do so,
 * subject to the following conditions:
 * - The above copyright notice and this permission notice shall be included in
 *   all copies or substantial portions of the Software.
 * - The Software is provided "as is", without warranty of any kind, express or
 *   implied, including but not limited to the warranties of merchantability,
 *   fitness for a particular purpose and noninfringement. In no event shall the
 *   authors or copyright holders be liable for any claim, damages or other
 *   liability, whether in an action of contract, tort or otherwise, arising from,
 *   out of or in connection with the Software or the use or other dealings in the
 *   Software.
 *
 * A QR code, byte mode only, error level L, versions 1 to 5 (21 to 29 modules wide). That is
 * enough for a link of a hundred letters, and needs no library: level L has one block in all
 * of them. The standard puts the modules where this does, so every reader finds them.
 */

private val DATA = intArrayOf(19, 34, 55, 80, 108)
private val CHECK = intArrayOf(7, 10, 15, 20, 26)
private val ALIGN = intArrayOf(0, 18, 22, 26, 30)

/** The whole message with its protection, as bytes. */
internal fun codewords(data: BooleanArray, version: Int): IntArray {
    fun times(a: Int, b: Int): Int {
        var (x, y, z) = Triple(a, b, 0)
        while (y != 0) {
            if (y and 1 == 1) z = z xor x
            y = y shr 1
            if (y != 0) { x = x shl 1; if (x and 0x100 != 0) x = x xor 0x11D }
        }
        return z
    }

    fun divisor(degree: Int): IntArray {
        val of = IntArray(degree)
        of[degree - 1] = 1
        var root = 1
        for (i in 0 until degree) {
            for (j in 0 until degree) {
                of[j] = times(of[j], root)
                if (j + 1 < degree) of[j] = of[j] xor of[j + 1]
            }
            root = times(root, 2)
        }
        return of
    }

    val given = IntArray(DATA[version])
    data.forEachIndexed { i, bit -> if (bit) given[i / 8] = given[i / 8] or (1 shl 7 - i % 8) }
    val of = divisor(CHECK[version])
    val rest = IntArray(of.size)
    for (byte in given) {
        val factor = byte xor rest[0]
        for (i in 1 until rest.size) rest[i - 1] = rest[i]
        rest[rest.size - 1] = 0
        for (i in rest.indices) rest[i] = rest[i] xor times(of[i], factor)
    }
    return given + rest
}

/** The bits of the message: that it is bytes, how many, the bytes, the end, and filled up. */
internal fun message(bytes: ByteArray, version: Int): BooleanArray {
    val data = BooleanArray(DATA[version] * 8)
    fun bits(of: Int, count: Int, at: Int) {
        for (i in 0 until count) data[at + i] = of shr count - 1 - i and 1 == 1
    }
    bits(4, 4, 0)
    bits(bytes.size, 8, 4)
    bytes.forEachIndexed { place, byte -> bits(byte.toInt() and 0xFF, 8, 12 + place * 8) }
    var at = 12 + bytes.size * 8
    // The end fills the rest of its byte, so that the next one begins whole.
    if (at < data.size) at += minOf(4, data.size - at, 8 - at % 8)
    at = (at + 7) / 8 * 8
    while (at < data.size) { bits(0xEC, 8, at); at += 8; if (at < data.size) { bits(0x11, 8, at); at += 8 } }
    return data
}

/** The dark modules of the smallest QR code that says [text], row by row. */
internal fun qr(text: String): BooleanArray {
    val bytes = ByteArray(text.length) { if (text[it].code < 256) text[it].code.toByte() else '?'.code.toByte() }
    val version = (0..4).firstOrNull { 12 + bytes.size <= DATA[it] } ?: return qr(text.take(96))
    val side = 21 + 4 * version
    val dark = BooleanArray(side * side)
    val used = BooleanArray(side * side)

    fun mark(x: Int, y: Int, on: Boolean) {
        dark[y * side + x] = on
        used[y * side + x] = true
    }

    // What is there before the data: the three corners with their separating edges, the lines
    // that give the distances, one module that is always dark, and the small square of larger versions.
    for ((left, top) in listOf(0 to 0, side - 7 to 0, 0 to side - 7)) {
        for (y in -1..7) for (x in -1..7) {
            val dark = x in 0..6 && y in 0..6 && (x == 0 || x == 6 || y == 0 || y == 6 || x in 2..4 && y in 2..4)
            if (left + x in 0 until side && top + y in 0 until side) mark(left + x, top + y, dark)
        }
    }
    for (i in 8 until side - 8) { mark(6, i, i % 2 == 0); mark(i, 6, i % 2 == 0) }
    mark(8, side - 8, true)
    val centre = ALIGN[version]
    // Versions 2 to 5 have one small square in the middle; the other places for it lie under the corners.
    if (centre > 0) for (dy in -2..2) for (dx in -2..2) mark(centre + dx, centre + dy, maxOf(kotlin.math.abs(dx), kotlin.math.abs(dy)) != 1)

    // What is left of the place for data says the mask, twice; its last bits say the level.
    fun placeFormats(mask: Int) {
        val of = (1 shl 3) or mask // error level L
        var rest = of
        for (i in 0..9) rest = (rest shl 1) xor (if (rest shr 9 and 1 == 1) 0x537 else 0)
        val bits = (of shl 10 or (rest and 0x3FF)) xor 0x5412
        fun bit(i: Int) = bits shr i and 1 == 1
        for (i in 0..5) mark(8, i, bit(i))
        mark(8, 7, bit(6))
        mark(8, 8, bit(7))
        mark(7, 8, bit(8))
        for (i in 9..14) mark(14 - i, 8, bit(i))
        for (i in 0..7) mark(side - 1 - i, 8, bit(i))
        for (i in 8..14) mark(8, side - 15 + i, bit(i))
    }

    val sent = codewords(message(bytes, version), version)

    // The mask that keeps the large squares out of the data.
    fun shade(kind: Int, x: Int, y: Int) = when (kind) {
        0 -> x + y and 1 == 0
        1 -> y and 1 == 0
        2 -> x % 3 == 0
        3 -> x + y and 3 == 0
        4 -> x / 3 + y / 2 and 1 == 0
        5 -> (x * y and 1) + (x * y % 3) == 0
        6 -> ((x * y and 1) + (x * y % 3)) and 1 == 0
        else -> ((x + y and 1) + (x * y % 3)) and 1 == 0
    }

    fun place(kind: Int) {
        var i = 0
        var right = side - 1
        while (right >= 1) {
            if (right == 6) right = 5
            for (step in 0 until side) for (dx in 0..1) {
                val x = right - dx
                val up = right + 1 and 2 == 0
                val y = if (up) side - 1 - step else step
                if (!used[y * side + x] && i < sent.size * 8) {
                    val bit = sent[i ushr 3] shr (7 - i and 7) and 1 == 1
                    dark[y * side + x] = if (shade(kind, x, y)) !bit else bit
                    i++
                }
            }
            right -= 2
        }
    }

    // The mask with the fewest large squares and even edges.
    fun penalty(): Int {
        var score = 0
        fun runs(at: (Int) -> Boolean, length: Int) {
            var run = 0
            var darkBefore = false
            for (i in 0 until length) {
                if (at(i) == darkBefore) {
                    run++
                    if (run == 5) score += 3 else if (run > 5) score++
                } else { run = 1; darkBefore = at(i) }
            }
        }
        for (y in 0 until side) runs({ dark[y * side + it] }, side)
        for (x in 0 until side) runs({ dark[it * side + x] }, side)
        for (y in 0 until side - 1) for (x in 0 until side - 1) {
            val a = dark[y * side + x]
            if (a == dark[y * side + x + 1] && a == dark[(y + 1) * side + x] && a == dark[(y + 1) * side + x + 1]) score += 3
        }
        fun looksLikeACorner(x: Int, y: Int, across: Boolean): Boolean {
            fun at(i: Int, j: Int) = if (across) dark[j * side + i] else dark[i * side + j]
            val run = at(x, y) && !at(x + 1, y) && at(x + 2, y) && at(x + 3, y) && at(x + 4, y) && !at(x + 5, y) && at(x + 6, y)
            return run && (x + 10 < side && !at(x + 7, y) && !at(x + 8, y) && !at(x + 9, y) && !at(x + 10, y) ||
                x - 4 >= 0 && !at(x - 1, y) && !at(x - 2, y) && !at(x - 3, y) && !at(x - 4, y))
        }
        for (y in 0 until side) for (x in 0 until side - 6) {
            if (looksLikeACorner(x, y, false)) score += 40
            if (looksLikeACorner(x, y, true)) score += 40
        }
        val count = dark.count { it }
        score += kotlin.math.abs(count * 200 / dark.size - 100) / 5 * 10
        return score
    }

    var best = 0
    var bestScore = Int.MAX_VALUE
    for (kind in 0..7) {
        placeFormats(kind)
        place(kind)
        val score = penalty()
        if (score < bestScore) { bestScore = score; best = kind }
        for (i in dark.indices) if (!used[i]) dark[i] = false
    }
    placeFormats(best)
    place(best)
    return dark
}
