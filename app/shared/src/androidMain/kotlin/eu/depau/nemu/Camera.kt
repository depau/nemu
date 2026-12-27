package eu.depau.nemu

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.hardware.display.DisplayManager
import android.media.Image
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.util.Size
import android.view.Display
import kotlin.math.abs
import kotlinx.coroutines.CompletableDeferred

/** The photos of the phone. Its viewfinder takes the same pictures. */
private val WANTED = Size(1600, 1200)

/** The phone looks 15 times a second. */
private const val PICTURES = 15

/** Show this phone what the camera of this device sees, until the caller is cancelled. Returns only if the
 *  camera cannot be used, or not any more. Needs the permission. */
@SuppressLint("MissingPermission")
suspend fun film(context: Context, phone: NativePhone) {
    val manager = context.getSystemService(CameraManager::class.java)
    val thread = HandlerThread("nemu-camera").apply { start() }
    val handler = Handler(thread.looper)
    val failed = CompletableDeferred<String>()
    var reader: ImageReader? = null
    var camera: CameraDevice? = null
    var over = false
    try {
        val about = manager.cameraIdList.associateWith(manager::getCameraCharacteristics)
        fun looksBack(id: String) = about.getValue(id)[CameraCharacteristics.LENS_FACING] == CameraMetadata.LENS_FACING_BACK
        val id = about.keys.find(::looksBack) ?: about.keys.firstOrNull() ?: return
        val sizes = about.getValue(id)[CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP]?.getOutputSizes(ImageFormat.YUV_420_888)
        val size = sizes?.minByOrNull { abs(it.width - WANTED.width) + abs(it.height - WANTED.height) } ?: return
        val sensor = about.getValue(id)[CameraCharacteristics.SENSOR_ORIENTATION] ?: 0
        val display = context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
        // Of those that are fast enough, the slowest; it leaves more light for each picture.
        val rate = about.getValue(id)[CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES]
            ?.filter { it.upper >= PICTURES }?.minWithOrNull(compareBy({ it.upper }, { it.lower }))
        Log.i("nemu", "camera $id with $size, $rate pictures a second")

        val images = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2).also { reader = it }
        var last = 0L
        images.setOnImageAvailableListener({
            it.acquireLatestImage()?.use { image ->
                val now = System.nanoTime()
                if (now - last < 1_000_000_000L / PICTURES * 3 / 4) return@use
                last = now
                val turned = display.rotation * 90
                show(phone, image, (sensor + (if (looksBack(id)) 360 - turned else turned)) % 360)
            }
        }, handler)
        manager.openCamera(id, object : CameraDevice.StateCallback() {
            override fun onOpened(device: CameraDevice) {
                camera = device
                if (over) return device.close()
                val session = object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(session: CameraCaptureSession) {
                        val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                        request.addTarget(images.surface)
                        request.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                        rate?.let { request.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
                        try {
                            session.setRepeatingRequest(request.build(), null, handler)
                        } catch (e: IllegalStateException) { // it was closed just now
                            Log.i("nemu", "camera: $e")
                        } catch (e: CameraAccessException) {
                            failed.complete("$e")
                        }
                    }

                    override fun onConfigureFailed(session: CameraCaptureSession) {
                        failed.complete("no session")
                    }
                }
                try {
                    val outputs = listOf(OutputConfiguration(images.surface))
                    device.createCaptureSession(SessionConfiguration(SessionConfiguration.SESSION_REGULAR, outputs, handler::post, session))
                } catch (e: CameraAccessException) {
                    failed.complete("$e")
                }
            }

            override fun onDisconnected(device: CameraDevice) {
                failed.complete("another app has taken it")
            }

            override fun onError(device: CameraDevice, error: Int) {
                failed.complete("error $error")
            }
        }, handler)
        Log.w("nemu", "camera: ${failed.await()}")
    } catch (e: CameraAccessException) {
        Log.w("nemu", "camera", e)
    } finally {
        // In its own thread, where it may be opening just now.
        handler.post {
            over = true
            camera?.close()
            reader?.close()
            thread.quitSafely()
        }
    }
}

private fun show(phone: NativePhone, image: Image, rotation: Int) {
    val (y, u, v) = image.planes
    phone.cameraFrame(y.buffer, u.buffer, v.buffer, image.width, image.height, y.rowStride, u.rowStride, u.pixelStride, rotation)
}
