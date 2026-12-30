package com.soyeht.next.android.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.*
import com.soyeht.next.android.*
import com.soyeht.next.android.theme.*
import androidx.compose.ui.window.DialogProperties
import uniffi.soyeht_android.ApprovalCode

/**
 * What the pairing screens tell the person about the computer. The Mac's button is “Pair iPhone or
 * iPad” and the desktop client has no pairing yet, so the text names no label a computer lacks.
 */
internal const val PAIRING_ON_COMPUTER =
    "On the computer, open Soyeht and choose the pairing button to show the code."

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PairScreen(model: AppModel) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    // Not saved with the state of the screen: the link is the pairing code.
    var link by remember { mutableStateOf(TextFieldValue()) }
    val startScan = rememberStartScan(model)
    val hasCamera = rememberHasCamera()
    val paste = rememberPasteLink { pasted ->
        if (pasted.isEmpty()) {
            model.offer(pasted)
        } else {
            link = TextFieldValue(pasted, TextRange(pasted.length))
        }
    }
    Column(
        Modifier
            .fillMaxSize()
            .scrollsDown()
            .padding(PaneLayout.screenPadding.dp),
        verticalArrangement = PairCardArrangement,
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            SquareButton(Icon.Settings, model::openSettings, "Settings")
        }
        // The pairing form is one raised card, as a pane is.
        Column(
            Modifier
                .fillMaxWidth()
                .paneShell()
                .padding(PaneInterior.phoneInset.dp),
            verticalArrangement = Arrangement.spacedBy(PaneInterior.stackSpacing.dp),
        ) {
            Text(
                "Soyeht",
                color = roles.ink,
                fontFamily = Faces.chrome,
                fontWeight = FontWeight.Bold,
                fontSize = metrics.title.sp,
            )
            Text(
                "Pair with the computer where Soyeht runs. $PAIRING_ON_COMPUTER Then scan the " +
                    "code, paste the link here or open it on this device. Both must be on the " +
                    "same tailnet.",
                color = roles.secondary,
                fontSize = metrics.paneBody.sp,
            )
            Box(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = COMPOSER_MAX_HEIGHT.dp)
                    .panel(roles.canvas, RoundedCornerShape(PaneInterior.composerRadius.dp))
                    .scrollsDown()
                    .padding(PaneInterior.cardPadding.dp),
            ) {
                TextField(
                    value = link,
                    onValueChange = { link = it },
                    textStyle = TextStyle(color = roles.ink, fontSize = metrics.paneBody.sp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        "soyeht-next://pair?…",
                        color = roles.muted,
                        fontFamily = Faces.mono,
                        fontSize = metrics.paneBody.sp,
                    )
                }
            }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp),
                verticalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp),
            ) {
                Pill("Pair", { model.pair(link.text) }, tone = Tone.Primary)
                if (hasCamera) {
                    Pill("Scan QR code", startScan)
                } else {
                    Pill("Paste the pairing link", paste)
                }
            }
            if (model.accessUnreadable) {
                Text(
                    "The saved access could not be read right now.",
                    color = roles.secondary,
                    fontSize = metrics.paneBody.sp,
                )
                Row { Pill("Try again", model::retrySavedAccess) }
            }
            model.cameraProblem?.let { CameraNotice(it) }
        }
    }
}

/** Places the card a third down the free height when it fits, and stacks it when scrolling. */
private object PairCardArrangement : Arrangement.Vertical {
    override val spacing = PaneInterior.stackSpacing.dp

    override fun Density.arrange(totalSize: Int, sizes: IntArray, outPositions: IntArray) {
        if (sizes.isEmpty()) return
        outPositions[0] = 0
        if (sizes.size < 2) return
        val extra = (totalSize - sizes[0] - sizes[1]).coerceAtLeast(0)
        outPositions[1] = sizes[0] + maxOf(spacing.roundToPx(), extra / 3)
    }
}

/** What a pairing asks and tells: the confirmation of a tapped link, the fingerprint, a failure. */
@Composable
fun PairingDialogs(model: AppModel) {
    val roles = LocalRoles.current
    val dialog = dialogModifier()
    if (model.confirmingForget) {
        AlertDialog(
            onDismissRequest = model::keepComputer,
            containerColor = roles.face,
            modifier = dialog,
            shape = dialogShape,
            title = { Text("Forget this computer?", color = roles.ink) },
            text = {
                DialogText {
                    Text(
                        "This phone stops controlling it. To use it again, pair again with a new " +
                            "link from the computer.",
                        color = roles.secondary,
                    )
                }
            },
            confirmButton = { TextButton(model::forget) { Text("Forget", color = roles.accent) } },
            dismissButton = { TextButton(model::keepComputer) { Text("Cancel", color = roles.secondary) } },
        )
    }
    when (val state = model.pairing) {
        Pairing.Idle -> Unit
        is Pairing.Confirm -> AlertDialog(
            onDismissRequest = model::dismissPairing,
            containerColor = roles.face,
            modifier = dialog,
            shape = dialogShape,
            title = { Text("Pair with the computer at ${state.address}?", color = roles.ink) },
            text = {
                DialogText {
                    Text(
                        (if (state.replaces) {
                            "This phone will stop controlling the computer it is paired with now. "
                        } else {
                            ""
                        }) +
                            "A paired phone controls that computer: it types in terminals and " +
                            "drives agents. Only continue if you opened this link on purpose.",
                        color = roles.secondary,
                    )
                }
            },
            confirmButton = { TextButton({ model.pair(state.link) }) { Text("Pair", color = roles.accent) } },
            dismissButton = { TextButton(model::dismissPairing) { Text("Cancel", color = roles.secondary) } },
        )
        is Pairing.Working -> AlertDialog(
            onDismissRequest = model::cancelPairing,
            properties = DialogProperties(dismissOnBackPress = true, dismissOnClickOutside = false),
            containerColor = roles.face,
            modifier = dialog,
            shape = dialogShape,
            title = {
                val title = state.code?.title ?: if (state.waiting) "Allow access on the computer" else "Connecting…"
                Text(title, color = roles.ink)
            },
            text = {
                DialogText {
                    val code = state.code
                    if (code != null) {
                        TypedCode(code, state.fingerprint.orEmpty())
                    } else {
                        Text(
                            if (state.fingerprint != null) {
                                "Check that the computer shows this code, then allow it there. " +
                                    "If it shows another code or none, tap Cancel.\n\n" +
                                    state.fingerprint
                            } else {
                                "Reaching the computer."
                            },
                            color = roles.secondary,
                        )
                    }
                }
            },
            confirmButton = { TextButton(model::cancelPairing) { Text("Cancel", color = roles.accent) } },
        )
        is Pairing.Failed -> AlertDialog(
            onDismissRequest = model::dismissPairing,
            containerColor = roles.face,
            modifier = dialog,
            shape = dialogShape,
            title = { Text("Could not pair", color = roles.ink) },
            text = { DialogText { Text(state.message, color = roles.secondary) } },
            confirmButton = { TextButton(model::dismissPairing) { Text("OK", color = roles.accent) } },
        )
    }
}

/** The code to type on the computer, and the one to compare with what it shows. */
@Composable
private fun ColumnScope.TypedCode(code: ApprovalCode, comparison: String) {
    val roles = LocalRoles.current
    Text(
        code.code,
        color = roles.ink,
        fontFamily = Faces.mono,
        fontSize = LocalMetrics.current.title.sp,
    )
    Text("${code.instruction}\n\n$comparison\n\n${code.mismatch}", color = roles.secondary)
}
