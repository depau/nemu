package eu.depau.nemu

import androidx.compose.ui.Modifier

/** A drag that begins here at the edge of the screen must not go Back. */
expect fun Modifier.excludeSystemGestures(): Modifier
