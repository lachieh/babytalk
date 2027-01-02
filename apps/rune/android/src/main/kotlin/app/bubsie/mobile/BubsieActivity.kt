package app.bubsie.mobile

import android.app.Dialog
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.core.content.edit
import androidx.credentials.CreateCredentialResponse
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PendingGetCredentialRequest
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.NoCredentialException
import androidx.credentials.pendingGetCredentialRequest
import dev.rune.RuneActivity
import java.util.concurrent.Executor

internal interface VoiceHost {
    fun show(activity: BubsieActivity)
    fun nanoSettings(activity: BubsieActivity): Dialog
    fun pause(activity: BubsieActivity, stopped: Boolean)
    fun microphoneResult(activity: BubsieActivity, granted: Boolean)
    fun update(snapshot: org.json.JSONObject?, on: Boolean)
    fun locked()
}

class BubsieActivity : RuneActivity() {
    private val voice get() = application as? VoiceHost
    private var modelDialog: Dialog? = null

    @Suppress("unused")
    fun openNanoSettings() = runOnUiThread {
        if (isFinishing || isDestroyed || modelDialog?.isShowing == true) return@runOnUiThread
        modelDialog = voice?.nanoSettings(this)?.also { dialog ->
            dialog.setOnDismissListener { if (modelDialog === dialog) modelDialog = null }
            dialog.show()
        }
    }

    @Suppress("unused")
    fun openAsk() = runOnUiThread {
        if (!isFinishing && !isDestroyed) voice?.show(this)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (requestCode == 71) {
            Controls.reportPermission()
        } else if (requestCode == MICROPHONE) {
            voice?.microphoneResult(this, grantResults.singleOrNull() == android.content.pm.PackageManager.PERMISSION_GRANTED)
        } else {
            super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        }
    }

    companion object {
        const val MICROPHONE = 72
    }

    private external fun bindActivity()
    private external fun finishPicker(id: Long, value: String?)
    private external fun finishPasskey(id: Long, response: String?, error: String? = null)

    private val mainHandler = Handler(Looper.getMainLooper())
    private val executor = Executor { mainHandler.post(it) }
    private var pending: CancellationSignal? = null
    private var suggestion: Long? = null
    private var picker: Dialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        Controls.attach(this)
        super.onCreate(savedInstanceState)
        bindActivity()
    }

    fun requestNotifications(): Boolean {
        if (Build.VERSION.SDK_INT < 33 || isFinishing || isDestroyed ||
            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) ==
                android.content.pm.PackageManager.PERMISSION_GRANTED ||
            getPreferences(MODE_PRIVATE).getBoolean("asked", false)
        ) return false
        getPreferences(MODE_PRIVATE).edit { putBoolean("asked", true) }
        requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 71)
        return true
    }

    override fun onResume() {
        Controls.setResumed(this, true)
        super.onResume()
        Controls.reportPermission()
        Controls.render()
        HomeWidgets.refreshSoon(this)
    }

    override fun onPause() {
        voice?.pause(this, false)
        Controls.setResumed(this, false)
        super.onPause()
    }

    override fun onStop() {
        voice?.pause(this, true)
        super.onStop()
    }

    override fun onDestroy() {
        picker?.dismiss()
        modelDialog?.dismiss()
        voice?.pause(this, true)
        pending?.cancel()
        suggestion?.let {
            clearSuggestion(it)
            finishPasskey(it, null)
        }
        Controls.detach(this)
        super.onDestroy()
    }

    @Suppress("unused")
    fun showPicker(id: Long, label: String, value: String, max: String?) = runOnUiThread {
        if (isFinishing || isDestroyed) {
            finishPicker(id, null)
            return@runOnUiThread
        }
        picker?.dismiss()
        val dialog = dateTimePicker(label, value, max) { selected ->
            finishPicker(id, selected)
        }
        picker = dialog
        dialog.show()
    }

    private fun clearSuggestion(id: Long) {
        if (suggestion == id) {
            suggestion = null
            runeView.pendingGetCredentialRequest = null
        }
    }

    private fun suggest(id: Long, options: String) {
        if (Build.VERSION.SDK_INT < 35) {
            finishPasskey(id, null)
            return
        }
        try {
            val request = GetCredentialRequest(listOf(GetPublicKeyCredentialOption(options)))
            suggestion = id
            runeView.pendingGetCredentialRequest = PendingGetCredentialRequest(request) { result ->
                clearSuggestion(id)
                finishPasskey(id, (result.credential as? PublicKeyCredential)?.authenticationResponseJson)
            }
        } catch (_: RuntimeException) {
            clearSuggestion(id)
            finishPasskey(id, null)
        }
    }

    // Called by the Rune app. Android only shows its own prompt again after one
    // refusal, so everyone else goes to the settings screen.
    @Suppress("unused")
    fun openNotificationSettings() = runOnUiThread {
        if (requestNotifications()) return@runOnUiThread
        if (Build.VERSION.SDK_INT >= 33 &&
            shouldShowRequestPermissionRationale(android.Manifest.permission.POST_NOTIFICATIONS)
        ) {
            requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 71)
        } else {
            startActivity(
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(Settings.EXTRA_APP_PACKAGE, packageName)
            )
        }
    }

    // Called by the Rune app. Keep the Activity and the system UI on the main looper.
    @Suppress("unused")
    fun requestPasskey(id: Long, register: Boolean, conditional: Boolean, options: String?) = runOnUiThread {
        if (options == null) {
            clearSuggestion(id)
            return@runOnUiThread
        }
        if (isFinishing || isDestroyed) {
            finishPasskey(id, null)
            return@runOnUiThread
        }
        if (conditional) {
            suggest(id, options)
            return@runOnUiThread
        }
        if (Build.VERSION.SDK_INT < 28) {
            finishPasskey(id, null, "Passkeys require Android 9 or later. Use an email link on this device.")
            return@runOnUiThread
        }
        pending?.cancel()
        val signal = CancellationSignal()
        pending = signal
        fun complete(result: String?, error: String? = null) {
            if (pending === signal) pending = null
            finishPasskey(id, result, error)
        }
        signal.setOnCancelListener { complete(null) }
        try {
            val manager = CredentialManager.create(this)
            if (register) {
                manager.createCredentialAsync(
                    this, CreatePublicKeyCredentialRequest(options), signal, executor,
                    object : CredentialManagerCallback<CreateCredentialResponse, CreateCredentialException> {
                        override fun onResult(result: CreateCredentialResponse) =
                            complete((result as? CreatePublicKeyCredentialResponse)?.registrationResponseJson)
                        override fun onError(e: CreateCredentialException) = complete(null)
                    }
                )
            } else {
                val request = GetCredentialRequest(listOf(GetPublicKeyCredentialOption(options)))
                manager.getCredentialAsync(
                    this, request, signal, executor,
                    object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                        override fun onResult(result: GetCredentialResponse) =
                            complete((result.credential as? PublicKeyCredential)?.authenticationResponseJson)
                        override fun onError(e: GetCredentialException) {
                            val message = if (e is NoCredentialException) {
                                "No matching passkey. Sign in by email to add one in Settings."
                            } else null
                            complete(null, message)
                        }
                    }
                )
            }
        } catch (_: RuntimeException) {
            complete(null)
        }
    }
}
