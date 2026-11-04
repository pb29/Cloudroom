package com.cloudroom.android

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.accessibilityservice.TouchInteractionController
import android.content.Context
import android.os.Build
import android.view.Display
import android.view.MotionEvent
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import androidx.annotation.RequiresApi
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map

/** Delegates original gestures immediately. Inspects only IME control labels, never editor text. */
class TouchSoundService : AccessibilityService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var controller: TouchObserver? = null
    private var active = false
    private var keyboardBounds: List<android.graphics.Rect> = emptyList()
    private data class ControlKey(val bounds: android.graphics.Rect, val kind: Int)
    private var controlKeys: List<ControlKey> = emptyList()
    private var rearm: Job? = null
    private val hardwarePresses = mutableMapOf<Pair<Int, Int>, HeldPress>()
    private fun emit(kind: Int): Boolean = RoomStore.service?.sendInput(KeyboardKeys.output(kind)) == true
    private inner class HeldPress(private val sounds: KeyboardKeys.Press, downAt: Long) {
        private var held = false
        private val job = scope.launch {
            delay((150L - (android.os.SystemClock.uptimeMillis() - downAt)).coerceAtLeast(0L))
            if (active) held = emit(sounds.hold)
        }
        fun cancel() { job.cancel() }
        fun release(cancelled: Boolean = false) {
            job.cancel()
            if (active && (!cancelled || held)) emit(if (held) sounds.release else sounds.click)
        }
    }
    private fun cancelHardware() { hardwarePresses.values.forEach { it.cancel() }; hardwarePresses.clear() }
    override fun onKeyEvent(event: android.view.KeyEvent): Boolean {
        // Real USB/Bluetooth keyboard only. Never consume keys or duplicate soft-keyboard touches.
        val device = event.device
        if (!active || device == null || device.isVirtual || !event.isFromSource(android.view.InputDevice.SOURCE_KEYBOARD) ||
            event.flags and android.view.KeyEvent.FLAG_SOFT_KEYBOARD != 0) return false
        val kind = HardwareKeys.kind(event.keyCode) ?: return false
        val id = event.deviceId to event.keyCode
        when (event.action) {
            android.view.KeyEvent.ACTION_DOWN -> {
                if (event.repeatCount == 0) RoomStore.update { it.copy(detectedTouches = it.detectedTouches + 1) }
                val sounds = KeyboardKeys.press(kind)
                if (sounds == null) emit(kind)
                else if (id !in hardwarePresses) hardwarePresses[id] = HeldPress(sounds, event.downTime)
            }
            android.view.KeyEvent.ACTION_UP -> hardwarePresses.remove(id)?.release(event.isCanceled)
        }
        return false
    }
    private val inputListener = object : android.hardware.input.InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(id: Int) = rearmObserver()
        override fun onInputDeviceRemoved(id: Int) {
            hardwarePresses.keys.filter { it.first == id }.forEach { hardwarePresses.remove(it)?.release(cancelled = true) }
            rearmObserver()
        }
        override fun onInputDeviceChanged(id: Int) = rearmObserver()
    }
    private fun rearmObserver() {
        if (Build.VERSION.SDK_INT < 33 || controller == null) return
        // Android 13 rebuilds TouchExplorer when devices/configuration change and loses this flag.
        rearm?.cancel()
        rearm = scope.launch {
            delay(300)
            controller?.stop(); controller?.start()
        }
    }
    override fun onConfigurationChanged(config: android.content.res.Configuration) {
        super.onConfigurationChanged(config); rearmObserver()
    }
    override fun onServiceConnected() {
        RoomStore.initialize(this)
        RoomStore.update { it.copy(touchServiceEnabled = true) }
        if (Build.VERSION.SDK_INT >= 33) {
            val others = getSystemService(AccessibilityManager::class.java).getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_ALL_MASK)
                .any { it.resolveInfo.serviceInfo.packageName != packageName && it.flags and AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE != 0 }
            if (others) {
                RoomStore.update { it.copy(error = "다른 화면 읽기 서비스가 켜져 있어 터치 감지를 시작하지 않았습니다. 함께 사용하면 일반 터치 조작이 충돌할 수 있습니다.") }
                disableSelf(); return
            }
            controller = TouchObserver(this).also { it.start() }
            getSystemService(android.hardware.input.InputManager::class.java).registerInputDeviceListener(inputListener, android.os.Handler(mainLooper))
        }
        scope.launch {
            RoomStore.state.map { it.connected && it.preferences.inputEnabled }.distinctUntilChanged().collect { enabled ->
                active = enabled
                if (enabled && Build.VERSION.SDK_INT >= 33) refreshKeyboardBounds() else {
                    keyboardBounds = emptyList(); controlKeys = emptyList(); cancelHardware()
                    if (Build.VERSION.SDK_INT >= 33) controller?.cancelPress()
                }
                RoomStore.update { it.copy(touchCaptureActive = enabled && (Build.VERSION.SDK_INT < 33 || controller?.ready == true)) }
            }
        }
    }
    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (!active || event == null) return
        if (Build.VERSION.SDK_INT >= 33) {
            if (event.eventType == AccessibilityEvent.TYPE_WINDOWS_CHANGED || event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED ||
                (event.eventType == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED && event.packageName?.toString() in keyboardPackages)) refreshKeyboardBounds()
        } else if (event.eventType in LEGACY_EVENTS) {
            sendActivity(keyboard = event.eventType == AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED)
        }
    }
    private var keyboardPackages: Set<String> = emptySet()
    @RequiresApi(33)
    private fun refreshKeyboardBounds() {
        // Only IME windows; never query application roots or the user's editor.
        val nextBounds = mutableListOf<android.graphics.Rect>()
        val nextKeys = mutableListOf<ControlKey>()
        val packages = mutableSetOf<String>()
        runCatching {
            windows.filter { it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD }.forEach { window ->
                val area = android.graphics.Rect().also { window.getBoundsInScreen(it) }
                if (area.isEmpty) return@forEach
                nextBounds += area
                val root = window.root ?: return@forEach
                root.packageName?.toString()?.let { packages += it }
                var budget = 256
                fun visit(node: android.view.accessibility.AccessibilityNodeInfo) {
                    if (--budget < 0) return
                    val bounds = android.graphics.Rect().also { node.getBoundsInScreen(it) }
                    // Samsung exposes key labels without clickable/textEntry flags. Use only exact
                    // key labels and visible key-sized IME bounds, excluding fields/toolbars.
                    if (!node.isEditable && node.isVisibleToUser && !bounds.isEmpty &&
                        bounds.centerY() >= area.top + area.height() / 10 && bounds.height() <= area.height() * 0.35f && bounds.width() <= area.width() * 0.95f) {
                        val kind = KeyboardKeys.kind(node.contentDescription) ?: KeyboardKeys.kind(node.text)
                        if (kind != null) nextKeys += ControlKey(bounds, kind)
                    }
                    for (index in 0 until node.childCount.coerceAtMost(64)) {
                        val child = node.getChild(index) ?: continue
                        try { visit(child) } finally { @Suppress("DEPRECATION") child.recycle() }
                        if (budget <= 0) break
                    }
                }
                try { visit(root) } finally { @Suppress("DEPRECATION") root.recycle() }
            }
        }
        keyboardBounds = nextBounds; controlKeys = nextKeys; keyboardPackages = packages
    }
    private fun keyboardKind(x: Float, y: Float): Int {
        val known = controlKeys.filter { it.bounds.contains(x.toInt(), y.toInt()) }
            .minByOrNull { it.bounds.width().toLong() * it.bounds.height() }
        return known?.kind ?: 49
    }
    private fun sendActivity(keyboard: Boolean) {
        RoomStore.update { it.copy(detectedTouches = it.detectedTouches + 1) }
        emit(if (keyboard) 49 else 0)
    }
    override fun onInterrupt() { cancelHardware(); if (Build.VERSION.SDK_INT >= 33) controller?.cancelPress() }
    override fun onUnbind(intent: android.content.Intent?): Boolean {
        shutdown(); return super.onUnbind(intent)
    }
    override fun onDestroy() { shutdown(); super.onDestroy() }
    private fun shutdown() {
        active = false
        cancelHardware(); scope.cancel()
        if (Build.VERSION.SDK_INT >= 33) {
            getSystemService(android.hardware.input.InputManager::class.java).unregisterInputDeviceListener(inputListener)
            controller?.stop()
        }
        RoomStore.update { it.copy(touchServiceEnabled = false, touchCaptureActive = false) }
    }
    @RequiresApi(33)
    private inner class TouchObserver(service: AccessibilityService) : TouchInteractionController.Callback {
        private val touch = service.getTouchInteractionController(Display.DEFAULT_DISPLAY)
        var ready = false; private set
        private var pending: HeldPress? = null
        fun cancelPress() { pending?.cancel(); pending = null }
        private fun beginPress(kind: Int, downAt: Long) {
            cancelPress()
            val sounds = KeyboardKeys.press(kind)
            if (sounds != null) pending = HeldPress(sounds, downAt) else emit(kind)
        }
        private fun endPress() { pending?.release(); pending = null }
        fun start() {
            if (ready) return
            try { touch.registerCallback(mainExecutor, this); ready = true }
            catch (_: RuntimeException) { disableSelf(); RoomStore.update { it.copy(error = "이 기기에서 전체 터치 감지를 시작하지 못했습니다. 접근성 설정에서 다시 켜 주세요.") } }
        }
        fun stop() { cancelPress(); if (ready) { touch.unregisterCallback(this); ready = false } }
        override fun onMotionEvent(event: MotionEvent) {
            if (event.actionMasked != MotionEvent.ACTION_DOWN) return
            // Geometry is used only for this classification, never retained with the touch.
            val keyboard = keyboardBounds.any { it.contains(event.x.toInt(), event.y.toInt()) }
            // Forward before audio/network work. No dispatchGesture or synthesized touch events.
            try { touch.requestDelegating() }
            catch (_: IllegalStateException) {
                active = false
                serviceInfo = serviceInfo.apply { flags = flags and AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE.inv() }
                RoomStore.update { it.copy(touchCaptureActive = false, error = "터치 전달을 시작하지 못해 감지를 중지했습니다. 접근성 설정에서 다시 켜 주세요.") }
                return
            }
            if (active) {
                RoomStore.update { it.copy(detectedTouches = it.detectedTouches + 1) }
                beginPress(if (keyboard) keyboardKind(event.x, event.y) else 0, event.downTime)
            }
        }
        override fun onStateChanged(state: Int) {
            // Delegating stops raw events, but the controller still reports all fingers released.
            if (state == TouchInteractionController.STATE_CLEAR) endPress()
        }
    }
    companion object {
        private val LEGACY_EVENTS = setOf(AccessibilityEvent.TYPE_VIEW_CLICKED, AccessibilityEvent.TYPE_VIEW_LONG_CLICKED,
            AccessibilityEvent.TYPE_VIEW_SCROLLED, AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED)
        fun enabled(context: Context): Boolean = context.getSystemService(AccessibilityManager::class.java)
            .getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_ALL_MASK)
            .any { it.resolveInfo.serviceInfo.let { service -> service.packageName == context.packageName && service.name == TouchSoundService::class.java.name } }
    }
}
