package com.soyeht.next.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import androidx.core.os.ConfigurationCompat
import com.soyeht.next.android.AppModel
import com.soyeht.next.android.ComposerDrafts
import com.soyeht.next.android.theme.LocalMetrics
import com.soyeht.next.android.theme.LocalRoles

/** The places the person can be: pairing, the camera, and the paired computer's workspaces and panes. */
@Composable
fun SoyehtApp(model: AppModel) {
    // Keep unsent drafts across process death; a rotation reuses the model, so restore runs once.
    rememberSaveable(
        saver = listSaver<ComposerDrafts, String>(
            save = { it.save() },
            restore = { saved ->
                model.restoreDrafts(saved)
                model.drafts
            },
        ),
    ) {
        model.markDraftsLoaded()
        model.drafts
    }
    // Re-check the handwriting model when the system language changes while the app lives.
    val locales = ConfigurationCompat.getLocales(LocalConfiguration.current).toLanguageTags()
    LaunchedEffect(locales) { model.handwriting.refresh() }
    val roles = LocalRoles.current
    val column = LocalMetrics.current.readingColumn
    Box(Modifier.fillMaxSize().background(roles.window).safeDrawingPadding()) {
        BackHandler(enabled = model.scanning) { model.stopScanning() }
        when {
            model.scanning -> Column(Modifier.fillMaxSize()) { ScanScreen(model) }
            !model.paired -> {
                // The form stays a readable width on a large screen.
                val width = if (column != null) Modifier.widthIn(max = column.dp) else Modifier
                Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                    Column(width.fillMaxWidth().weight(1f)) { PairScreen(model) }
                }
            }
            else -> Workspaces(model)
        }
        PairingDialogs(model)
        if (model.showingSettings && !model.scanning) SettingsSheet(model)
    }
}
