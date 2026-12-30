package com.soyeht.next.android.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.soyeht.next.android.AppModel
import com.soyeht.next.android.ink.Handwriting
import com.soyeht.next.android.ink.ModelState
import com.soyeht.next.android.theme.*
import androidx.compose.ui.unit.*

/**
 * The settings: the display mode, and, once paired, the way to another computer and to forget this one. It is a raised
 * card over the page and draws in one frame, so it does not fade on a panel that refreshes slowly.
 */
@Composable
fun SettingsSheet(model: AppModel) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val startScan = rememberStartScan(model)
    val paste = rememberPasteLink(model::offer)
    val hasCamera = rememberHasCamera()
    Dialog(
        onDismissRequest = model::closeSettings,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Column(
            Modifier
                .widthIn(max = SheetWidth.dp)
                .fillMaxWidth()
                .padding(PaneLayout.screenPadding.dp)
                .panel(roles.face, RoundedCornerShape(Radius.card.dp))
                .padding(PaneInterior.phoneInset.dp),
            verticalArrangement = Arrangement.spacedBy(PaneInterior.stackSpacing.dp),
        ) {
            Text(
                "Settings",
                color = roles.ink,
                fontFamily = Faces.chrome,
                fontWeight = FontWeight.Bold,
                fontSize = metrics.subheading.sp,
                modifier = Modifier.semantics { heading() },
            )
            Column(
                Modifier
                    .weight(1f, fill = false)
                    .fillMaxWidth()
                    .scrollsDown(),
                verticalArrangement = Arrangement.spacedBy(PaneInterior.stackSpacing.dp),
            ) {
                SettingRow(
                    "E-ink display",
                    "The palette and sizes of a Boox's screen, with no animation.",
                ) {
                    Pill(
                        if (model.eink) "On" else "Off",
                        model::toggleEink,
                        tone = if (model.eink) Tone.Primary else Tone.Neutral,
                        description = "Switch the e-ink display",
                    )
                }
                if (!model.handwriting.platformHandles) HandwritingRow(model.handwriting)
                if (model.paired) {
                    val pasteLink = { model.closeSettings(); paste() }
                    SettingRow(
                        "Another computer",
                        "Pairing replaces the computer this device controls.",
                    ) {
                        if (hasCamera) {
                            Pill("Pair another", startScan)
                        } else {
                            Pill("Paste a link", pasteLink)
                        }
                    }
                    model.cameraProblem?.let { problem ->
                        CameraNotice(problem)
                        if (hasCamera) {
                            // A device with a camera still needs Paste when the camera fails.
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                                Pill("Paste a link", pasteLink)
                            }
                        }
                    }
                    SettingRow("This computer", "This device stops controlling it.") {
                        Pill(
                            "Forget",
                            { model.closeSettings(); model.askToForget() },
                            tone = Tone.Danger,
                            description = "Forget this computer",
                        )
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                Pill("Close", model::closeSettings, tone = Tone.Primary)
            }
        }
    }
}

private const val SheetWidth = 520f

/**
 * Handwriting with the pen (below Android 14, where the keyboard does it). It is off until the person turns it on, and
 * only then Install can download the language model; nothing is downloaded before. The row says what it uses and what
 * ML Kit sends to Google, and the state says where the model is.
 */
@Composable
private fun HandwritingRow(handwriting: Handwriting) {
    LaunchedEffect(Unit) { handwriting.refresh() }
    SettingRow(
        "Handwriting on this device",
        "Write with the pen in the message field, read on this device by Google ML Kit. Turning this on starts ML Kit, " +
            "which sends diagnostics and usage metrics to Google: the device's maker, model and system version, " +
            "hardware accelerators, this app's name and version, settings used, input and output sizes, speed, events, " +
            "errors, the language, and identifiers of this installation. " +
            "Google says what you write is processed on this device and not sent to Google's servers. Installing the model contacts Google's " +
            "servers, which see this device's IP address, and once on ML Kit may contact them from time to time for fixes and " +
            "model updates. Off, the pen works as a finger, ML Kit is not started and no new data is collected; metrics queued " +
            "earlier may still be sent.",
    ) { Pill(if (handwriting.enabled) "On" else "Off", { handwriting.enable(!handwriting.enabled) }, tone = if (handwriting.enabled) Tone.Primary else Tone.Neutral, description = "Switch handwriting on this device") }
    if (!handwriting.enabled) return
    val language = handwriting.language
    val (detail, action) = when (val state = handwriting.state) {
        ModelState.Checking -> "Looking for the $language model…" to null
        ModelState.NotInstalled -> "The $language model downloads once, when you press Install." to ("Install" to handwriting::install)
        ModelState.Downloading -> "Installing the $language model…" to ("Installing…" to null)
        ModelState.Removing -> "Removing the $language model…" to null
        ModelState.Installed -> "The $language model is installed." to ("Remove" to handwriting::remove)
        is ModelState.Failed -> "Could not ${state.step.verb} the $language model. Try again." to ("Retry" to handwriting::retry)
        ModelState.NoModel -> "There is no handwriting model for $language." to null
    }
    SettingRow("Language model", detail) {
        action?.let { (label, run) ->
            Pill(label, run ?: {}, tone = if (label == "Install") Tone.Primary else Tone.Neutral, enabled = run != null)
        }
    }
}

@Composable
private fun SettingRow(title: String, detail: String, control: @Composable () -> Unit) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val text: @Composable (Modifier) -> Unit = { modifier ->
        Column(modifier) {
            Text(title, color = roles.ink, fontWeight = FontWeight.Bold, fontSize = metrics.paneBody.sp)
            Text(detail, color = roles.secondary, fontSize = metrics.paneCaption.sp)
        }
    }
    if (LocalDensity.current.fontScale >= STACKED_FONT_SCALE) {
        Column(verticalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp)) {
            text(Modifier)
            control()
        }
    } else {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(PaneInterior.rowSpacing.dp),
        ) {
            text(Modifier.weight(1f))
            control()
        }
    }
}

/** The text size of the system from which a control beside its text leaves the text no room. */
private const val STACKED_FONT_SCALE = 1.5f
