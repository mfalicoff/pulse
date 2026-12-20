package com.mfalicoff.pulse.health

import android.app.Activity
import android.content.Context
import android.content.Intent
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.HealthConnectFeatures
import androidx.health.connect.client.PermissionController
import androidx.health.connect.client.changes.DeletionChange
import androidx.health.connect.client.changes.UpsertionChange
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.request.ChangesTokenRequest
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import java.time.Instant
import java.util.TimeZone
import kotlin.reflect.KClass
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.json.JSONObject

/**
 * The Android side of the `pulse/health` channel (see `lib/pulse_health.dart`): reads Health Connect.
 *
 * Anchors are JSON: `{"token": changes token}` once the first read is done, plus `"since"` and `"page"` while the
 * first read is still paging. The changes token is taken before the first read, so nothing written meanwhile is
 * missed. Nothing here logs values. The plugin also answers `pulse/time_zone` with the phone's IANA time zone.
 */
class PulseHealthPlugin :
    FlutterPlugin,
    MethodChannel.MethodCallHandler,
    ActivityAware,
    PluginRegistry.ActivityResultListener {
    private lateinit var channel: MethodChannel
    private lateinit var timeZoneChannel: MethodChannel
    private lateinit var context: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var activity: ActivityPluginBinding? = null
    private var pendingPermissions: MethodChannel.Result? = null

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        context = binding.applicationContext
        channel = MethodChannel(binding.binaryMessenger, "pulse/health")
        channel.setMethodCallHandler(this)
        // The phone's IANA time zone (`pulse/time_zone`, see `lib/phone_time_zone.dart`). Android updates the
        // process's default zone when the phone's changes, so this is read on every call.
        timeZoneChannel = MethodChannel(binding.binaryMessenger, "pulse/time_zone")
        timeZoneChannel.setMethodCallHandler { call, result ->
            if (call.method == "current") result.success(TimeZone.getDefault().id) else result.notImplemented()
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel.setMethodCallHandler(null)
        timeZoneChannel.setMethodCallHandler(null)
        scope.cancel()
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "status" -> result.success(
                when (HealthConnectClient.getSdkStatus(context)) {
                    HealthConnectClient.SDK_AVAILABLE -> "available"
                    HealthConnectClient.SDK_UNAVAILABLE_PROVIDER_UPDATE_REQUIRED -> "update_required"
                    else -> "unavailable"
                },
            )
            "grantedTypes" -> run(result) { grantedTypes(it) }
            "requestPermissions" -> requestPermissions(call, result)
            "read" -> run(result) { client ->
                val type = call.argument<String>("type")
                val recordType = RECORD_TYPES[type]
                    ?: throw HealthError("failed")
                read(
                    client,
                    recordType,
                    call.argument<String>("anchor"),
                    (call.argument<Number>("since_ms") ?: 0).toLong(),
                )
            }
            // Health Connect keeps no index of its own to prune (see `anchorSaved` in pulse_health.dart).
            "anchorSaved" -> result.success(null)
            else -> result.notImplemented()
        }
    }

    private fun client(): HealthConnectClient {
        if (HealthConnectClient.getSdkStatus(context) != HealthConnectClient.SDK_AVAILABLE) {
            throw HealthError("unavailable")
        }
        return HealthConnectClient.getOrCreate(context)
    }

    /** Runs [block] in a coroutine and answers with its value or an error code. */
    private fun run(result: MethodChannel.Result, block: suspend (HealthConnectClient) -> Any?) {
        scope.launch {
            try {
                result.success(block(client()))
            } catch (e: HealthError) {
                result.error(e.code, null, null)
            } catch (e: SecurityException) {
                result.error("permission_denied", null, null)
            } catch (e: Exception) {
                // The exception's message may name a record; only its class is reported.
                result.error("failed", e.javaClass.simpleName, null)
            }
        }
    }

    private suspend fun grantedTypes(client: HealthConnectClient): List<String> {
        val granted = client.permissionController.getGrantedPermissions()
        return RECORD_TYPES.filterValues { HealthPermission.getReadPermission(it) in granted }.keys.toList()
    }

    private fun requestPermissions(call: MethodCall, result: MethodChannel.Result) {
        val host = activity?.activity
        if (host == null || pendingPermissions != null) {
            result.error("failed", "no activity", null)
            return
        }
        val client = try {
            client()
        } catch (e: HealthError) {
            result.error(e.code, null, null)
            return
        }
        val permissions = call.argument<List<String>>("types").orEmpty()
            .mapNotNull { RECORD_TYPES[it] }
            .map { HealthPermission.getReadPermission(it) }
            .toMutableSet()
        if (permissions.isEmpty()) {
            run(result) { grantedTypes(it) }
            return
        }
        // Without this, Android 14 and later refuse reads from the background upload.
        if (client.features.getFeatureStatus(HealthConnectFeatures.FEATURE_READ_HEALTH_DATA_IN_BACKGROUND) ==
            HealthConnectFeatures.FEATURE_STATUS_AVAILABLE
        ) {
            permissions += HealthPermission.PERMISSION_READ_HEALTH_DATA_IN_BACKGROUND
        }
        val intent = PermissionController.createRequestPermissionResultContract()
            .createIntent(host, permissions)
        pendingPermissions = result
        host.startActivityForResult(intent, REQUEST_PERMISSIONS)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST_PERMISSIONS) return false
        val result = pendingPermissions ?: return true
        pendingPermissions = null
        // The dialog's answer is only what changed; the granted set is read again.
        run(result) { grantedTypes(it) }
        return true
    }

    private suspend fun read(
        client: HealthConnectClient,
        recordType: KClass<out Record>,
        anchor: String?,
        sinceMs: Long,
    ): Map<String, Any?> {
        val state = anchor?.let { JSONObject(it) }
        if (state == null) {
            val token = client.getChangesToken(ChangesTokenRequest(setOf(recordType)))
            return readPage(client, recordType, token, sinceMs, null)
        }
        val token = state.getString("token")
        if (state.has("since")) {
            return readPage(client, recordType, token, state.getLong("since"), state.optString("page"))
        }
        val changes = client.getChanges(token)
        if (changes.changesTokenExpired) throw HealthError("anchor_expired")
        val samples = mutableListOf<Map<String, Any?>>()
        val deleted = mutableListOf<String>()
        for (change in changes.changes) {
            when (change) {
                is UpsertionChange ->
                    if (recordType.isInstance(change.record)) change.record.toSample()?.let(samples::add)
                is DeletionChange -> deleted += change.recordId
            }
        }
        return page(samples, deleted, JSONObject().put("token", changes.nextChangesToken), changes.hasMore)
    }

    private suspend fun readPage(
        client: HealthConnectClient,
        recordType: KClass<out Record>,
        token: String,
        sinceMs: Long,
        pageToken: String?,
    ): Map<String, Any?> {
        val response = client.readRecords(
            ReadRecordsRequest(
                recordType = recordType,
                timeRangeFilter = TimeRangeFilter.after(Instant.ofEpochMilli(sinceMs)),
                pageSize = PAGE_SIZE,
                pageToken = pageToken?.takeIf { it.isNotEmpty() },
            ),
        )
        val next = response.pageToken
        val anchor = JSONObject().put("token", token)
        if (next != null) anchor.put("since", sinceMs).put("page", next)
        return page(response.records.mapNotNull { it.toSample() }, emptyList(), anchor, next != null)
    }

    private fun page(
        samples: List<Map<String, Any?>>,
        deleted: List<String>,
        anchor: JSONObject,
        hasMore: Boolean,
    ): Map<String, Any?> = mapOf(
        "samples" to samples,
        "deleted_record_ids" to deleted,
        "anchor" to anchor.toString(),
        "has_more" to hasMore,
    )

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        activity = binding
        binding.addActivityResultListener(this)
    }

    override fun onDetachedFromActivityForConfigChanges() = onDetachedFromActivity()

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) =
        onAttachedToActivity(binding)

    override fun onDetachedFromActivity() {
        activity?.removeActivityResultListener(this)
        activity = null
    }

    private class HealthError(val code: String) : Exception(code)

    private companion object {
        const val REQUEST_PERMISSIONS = 0x5045
        const val PAGE_SIZE = 500
    }
}
