package com.skyphone.overlay.input

import androidx.annotation.StringRes
import com.skyphone.overlay.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.Closeable
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit

internal const val ROOT_MODE = "root_mode"

// Text travels only on the session's private pipe, never in a shell command.
internal sealed interface RootEvent {
    data class Key(val code: Int, val meta: Int = 0) : RootEvent
    data class Touch(val action: Int, val x: Float, val y: Float, val secondX: Float? = null) : RootEvent
    data class Paste(val text: String) : RootEvent {
        override fun toString() = "Paste(chars=${text.length})"
    }

    fun writeTo(out: DataOutputStream): Boolean {
        when (this) {
            is Key -> {
                out.writeByte(0)
                out.writeInt(code)
                out.writeInt(meta)
            }
            is Touch -> {
                out.writeByte(if (secondX == null) 1 else 2)
                out.writeInt(action)
                out.writeFloat(x)
                out.writeFloat(y)
                if (secondX != null) out.writeFloat(secondX)
            }
            is Paste -> {
                val bytes = text.encodeToByteArray()
                if (bytes.size > MAX_PASTE_BYTES) return false
                out.writeByte(3)
                out.writeInt(bytes.size)
                out.write(bytes)
            }
        }
        return true
    }

    companion object {
        const val READY = 0x52
        const val UNAVAILABLE = 0x55

        fun readFrom(input: DataInputStream): RootEvent? = when (input.read()) {
            -1 -> null
            0 -> Key(input.readInt(), input.readInt())
            1 -> Touch(input.readInt(), input.readFloat(), input.readFloat())
            2 -> Touch(input.readInt(), input.readFloat(), input.readFloat(), input.readFloat())
            3 -> {
                val size = input.readInt()
                if (size !in 0..MAX_PASTE_BYTES) throw IOException("Invalid paste size")
                val bytes = ByteArray(size)
                input.readFully(bytes)
                Paste(bytes.decodeToString(throwOnInvalidSequence = true))
            }
            else -> throw IOException("Invalid input event")
        }

        const val MAX_PASTE_BYTES = 256 * 1024
    }
}

internal class RootInputException(@get:StringRes val messageRes: Int) : IOException("root_input:$messageRes")

internal class RootInputConnection private constructor(
    private val process: Process,
    private val eventTimeoutMs: Long,
) : Closeable {
    private val output = DataOutputStream(process.outputStream.buffered())
    @Volatile private var closed = false
    val connected get() = !closed && process.isAlive

    // The command queue sends one event at a time. Finish reading its acknowledgement
    // before a cancellation can hand the connection to the next command.
    suspend fun send(event: RootEvent): Boolean = withContext(Dispatchers.IO + NonCancellable) {
        try {
            if (closed || !event.writeTo(output)) return@withContext false
            output.flush()
            when (response(eventTimeoutMs)) {
                1 -> true
                0 -> false
                else -> throw IOException()
            }
        } catch (e: IOException) {
            close()
            if (e is RootInputException) throw e
            throw RootInputException(R.string.error_root_disconnected)
        }
    }

    private suspend fun response(timeout: Long): Int = withTimeoutOrNull(timeout) {
        val input = process.inputStream
        while (input.available() == 0) {
            if (!connected) return@withTimeoutOrNull -1
            delay(if (timeout == AUTH_TIMEOUT) 25L else 1L)
        }
        input.read()
    } ?: throw RootInputException(R.string.root_error_timeout)

    // A cancelled gesture still needs the pipe for ACTION_CANCEL in its finally block.
    fun closeAfter(command: Job?) {
        if (command == null) close() else command.invokeOnCompletion { close() }
    }

    override fun close() {
        if (closed) return
        closed = true
        // EOF lets the helper release any remaining touch. Reap it off the main
        // thread, independently of the service scope which is being cancelled.
        runCatching { process.outputStream.close() }
        if (process.isAlive) CoroutineScope(Dispatchers.IO).launch {
            if (!process.waitFor(500, TimeUnit.MILLISECONDS)) process.destroy()
        }
    }

    companion object {
        private const val AUTH_TIMEOUT = 25_000L

        suspend fun open(
            apkPath: String,
            eventTimeoutMs: Long = 5_000L,
            start: (String) -> Process = ::startHelper,
        ): RootInputConnection {
            var connection: RootInputConnection? = null
            try {
                return withContext(Dispatchers.IO) {
                    val channel = RootInputConnection(start(apkPath), eventTimeoutMs)
                    connection = channel
                    when (channel.response(AUTH_TIMEOUT)) {
                        RootEvent.READY -> channel
                        RootEvent.UNAVAILABLE -> throw RootInputException(R.string.root_error_unsupported)
                        else -> throw RootInputException(R.string.root_error_denied)
                    }
                }
            } catch (e: Exception) {
                connection?.close()
                if (e is IOException && e !is RootInputException) {
                    throw RootInputException(R.string.root_error_no_su)
                }
                throw e
            }
        }

        private fun startHelper(apkPath: String): Process {
            val path = apkPath.replace("'", "'\\''")
            val command = "CLASSPATH='$path' exec /system/bin/app_process /system/bin ${RootInputMain::class.java.name}"
            return ProcessBuilder("su", "-c", command).redirectError(File("/dev/null")).start()
        }
    }
}
