package eu.depau.nemu

import kotlin.js.ExperimentalWasmJsInterop
import kotlin.js.JsAny
import kotlin.js.js
import kotlinx.coroutines.delay

@OptIn(ExperimentalWasmJsInterop::class)
private fun newOutput(): JsAny = js("new AudioContext()")
@OptIn(ExperimentalWasmJsInterop::class)
private fun play(output: JsAny, samples: JsAny) {
    js("""{
        const buffer = output.createBuffer(1, samples.length, 24000);
        buffer.copyToChannel(Float32Array.from(samples, (s) => s / 32768), 0);
        const sound = new AudioBufferSourceNode(output, { buffer });
        sound.connect(output.destination);
        sound.start();
    }""")
}
@OptIn(ExperimentalWasmJsInterop::class)
private fun close(output: JsAny) { js("output.close()") }

@OptIn(ExperimentalWasmJsInterop::class)
actual suspend fun playTune(notes: List<TuneNote>) {
    if (notes.isEmpty()) return
    val output = newOutput()
    try {
        val millis = notes.sumOf { it.millis }
        play(output, Native.tunePcm(notes.joinToString(" ") { "${it.hz} ${it.millis}" }, millis * 24))
        delay(millis + 50L)
    } finally {
        close(output)
    }
}
