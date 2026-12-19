package com.mfalicoff.pulse

import android.app.NotificationManager
import android.content.Intent
import android.provider.Settings
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // Whether the phone lets Pulse raise notifications, and its settings page for them (settings: notifications).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "pulse/notifications")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "areEnabled" -> {
                        val manager = getSystemService(NotificationManager::class.java)
                        result.success(manager?.areNotificationsEnabled() ?: true)
                    }
                    "openSettings" -> {
                        val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            .putExtra(Settings.EXTRA_APP_PACKAGE, packageName)
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        startActivity(intent)
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
    }
}
