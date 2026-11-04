package com.cloudroom.android

import android.content.Context
import android.media.AudioAttributes
import android.media.SoundPool
import android.os.Handler
import android.os.Looper

object SoundNames {
    fun category(kind: Int) = when { kind < 16 -> "Device_Mouse"; kind in 32..33 -> "Device_Pen"; else -> "Device_Keyboard" }
    fun name(kind: Int): String? = when (kind) {
        0 -> "left"; 1 -> "middle"; 2 -> "wheel"; 3 -> "right"; 4 -> "side_back"; 5 -> "side_forward"
        8 -> "left_release"; 9 -> "middle_release"; 10 -> "right_release"
        11 -> "left_hold"; 12 -> "middle_hold"; 13 -> "right_hold"
        16 -> "alpha_R1"; 49 -> "alpha_fallback"; 17 -> "mod_tab"; 18 -> "mod_caps"
        19 -> "mod_shift_hold"; 20 -> "mod_ctrl_hold"; 21 -> "mod_alt_hold"
        22 -> "mod_enter"; 23 -> "mod_esc"; 24 -> "mod_shift"; 25 -> "mod_ctrl"; 26 -> "mod_alt"
        32 -> "pen_tap"; 33 -> "pen_stroke"
        40 -> "alpha_R1"; 41 -> "alpha_R2"; 42 -> "alpha_R3"; 43 -> "alpha_R4"
        44 -> "mod_space"; 45 -> "mod_backspace"
        46 -> "mod_shift_release"; 47 -> "mod_ctrl_release"; 48 -> "mod_alt_release"
        else -> null
    }
    fun matches(filename: String, stem: String): Boolean =
        Regex("^${Regex.escape(stem)}(?:_\\d+)?\\.wav$", RegexOption.IGNORE_CASE).matches(filename)
}

/** Short, overlapping samples. Source WAV files are copied by Gradle, never duplicated by hand. */
class SoundBank(context: Context, onReady: (Boolean) -> Unit) {
    private data class Sample(val filename: String, val id: Int, val spatialIds: List<Int>)
    private val pool = SoundPool.Builder().setMaxStreams(24).setAudioAttributes(
        AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()
    ).build()
    private val packs = mutableMapOf<String, List<Sample>>()
    private val loaded = mutableSetOf<Int>()
    private val notifications = mutableMapOf<String, Int>()
    private val handler = Handler(Looper.getMainLooper())
    private var pending = 0
    private var failures = 0
    init {
        pool.setOnLoadCompleteListener { _, id, status ->
            if (status == 0) loaded += id else failures++
            pending--
            if (pending == 0) onReady(failures == 0)
        }
        for (category in listOf("Device_Keyboard", "Device_Mouse", "Device_Pen")) {
            val base = "sounds/$category"
            for (folder in context.assets.list(base).orEmpty()) {
                val packId = folder.replace(Regex("^\\d+_"), "").lowercase()
                val samples = context.assets.list("$base/$folder").orEmpty().filter { it.endsWith(".wav") }.mapNotNull { file ->
                    runCatching {
                        context.assets.openFd("$base/$folder/$file").use { fd ->
                            val id = pool.load(fd, 1)
                            if (id == 0) { failures++; null } else { pending++; Sample(file, id, (0..3).map { row ->
                                context.assets.openFd("spatial/$row/$category/$folder/$file").use { spatial ->
                                    val filtered = pool.load(spatial, 1)
                                    if (filtered == 0) failures++ else pending++
                                    filtered
                                }
                            }) }
                        }
                    }.getOrElse { failures++; null }
                }
                packs["$category/$packId"] = samples
            }
        }
        for (file in context.assets.list("sounds/Notifications").orEmpty().filter { it.endsWith(".wav") }) {
            runCatching { context.assets.openFd("sounds/Notifications/$file").use { fd ->
                val id = pool.load(fd, 1)
                if (id != 0) { pending++; notifications[file.removeSuffix(".wav").replace(Regex("^\\d+_"), "")] = id }
            } }
        }
        if (pending == 0) onReady(false)
    }
    fun play(event: SoundEvent, member: Member, volume: Float, pan: Float = 0f, echo: Boolean = false, depth: Float = 0f): Boolean {
        val category = SoundNames.category(event.kind)
        val requested = when (category) { "Device_Mouse" -> member.mouse; "Device_Pen" -> member.pen; else -> member.key }.lowercase()
        val fallback = if (category == "Device_Pen") "paper" else "plastic"
        val pack = if (packs.containsKey("$category/$requested")) requested else fallback
        val samples = packs["$category/$pack"].orEmpty()
        val name = SoundNames.name(event.kind) ?: return false
        fun find(suffix: String) = samples.filter { it.id in loaded && SoundNames.matches(it.filename, "${pack}_$suffix") }
        var matches = find(name)
        if (name.endsWith("_hold") || name.endsWith("_release")) {
            val base = name.removeSuffix("_hold").removeSuffix("_release")
            if (find("${base}_hold").isEmpty() || find("${base}_release").isEmpty()) {
                if (name.endsWith("_release")) return false
                matches = find(base)
            }
        }
        if (matches.isEmpty() && name.startsWith("alpha_")) {
            matches = (1..4).flatMap { find("alpha_R$it") }
        }
        val sample = matches.randomOrNull() ?: return false
        val gain = (volume * event.velocity / 255f).coerceIn(0f, 1f)
        val left = gain * (1f - pan.coerceAtLeast(0f))
        val right = gain * (1f + pan.coerceAtMost(0f))
        val spatialId = sample.spatialIds[(depth.coerceIn(0f, 1f) * 3).toInt()]
        val selectedId = if (echo && spatialId in loaded) spatialId else sample.id
        val played = pool.play(selectedId, left, right, 1, 0, 1f) != 0
        if (played && echo) handler.postDelayed({ pool.play(selectedId, right * .1f, left * .1f, 0, 0, 1f) }, 38)
        return played
    }
    fun notification(name: String, volume: Float) {
        val id = notifications[name]?.takeIf { it in loaded } ?: return
        pool.play(id, volume, volume, 1, 0, 1f)
    }
    fun silence() { handler.removeCallbacksAndMessages(null); pool.autoPause() }
    fun close() { handler.removeCallbacksAndMessages(null); pool.release() }
}
