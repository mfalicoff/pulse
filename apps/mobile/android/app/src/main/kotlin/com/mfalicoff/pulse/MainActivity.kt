package com.mfalicoff.pulse

import android.app.NotificationManager
import android.content.Intent
import android.provider.Settings
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    // Health Connect's "why does Pulse read this" links open the Connect screen with each type explained.
    override fun getInitialRoute(): String? =
        if (explainsHealthPermissions(intent)) CONNECT_EXPLAINED else super.getInitialRoute()

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (explainsHealthPermissions(intent)) {
            flutterEngine?.navigationChannel?.pushRouteInformation(CONNECT_EXPLAINED)
        }
    }

    private fun explainsHealthPermissions(intent: Intent?): Boolean =
        intent?.action == "androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE" ||
            intent?.action == "android.intent.action.VIEW_PERMISSION_USAGE"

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

// The app's route for the Connect screen with every health permission's explanation open (ConnectRoutes.explain).
private const val CONNECT_EXPLAINED = "/connect?explain=true"
