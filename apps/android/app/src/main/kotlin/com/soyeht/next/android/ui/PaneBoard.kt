package com.soyeht.next.android.ui

import android.content.res.Configuration
import com.soyeht.next.android.AppModel
import uniffi.soyeht_android.PaneRow
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import com.soyeht.next.android.theme.*
import androidx.compose.material3.Text

/**
 * The panes of the workspace on screen, side by side or stacked as [Board.plan] says, or as tabs when they do not
 * fit. The panes it draws are the ones the core is read for (`AppModel.present`).
 */
@Composable
fun PaneBoard(model: AppModel, panes: List<PaneRow>, modifier: Modifier = Modifier) {
    val roles = LocalRoles.current
    BoxWithConstraints(modifier.padding(PaneLayout.gridPadding.dp)) {
        val configuration = LocalConfiguration.current
        val plan = Board.plan(panes.size, maxWidth.value, configuration.screenHeightDp.toFloat(), configuration.orientation == Configuration.ORIENTATION_PORTRAIT)
        // Tabs show the focused pane, else the first.
        val shown = if (plan.tabs) listOf(panes.firstOrNull { it.paneId == model.focusedPaneId } ?: Board.defaultFocus(panes) ?: panes.first()) else panes
        PresentPanes(model, shown.map { it.paneId }.toSet())
        LaunchedEffect(panes.map { it.paneId }, model.focusedPaneId) {
            Board.focusFor(panes, model.focusedPaneId)?.let { model.autoFocus(it.paneId) }
        }
        when {
            panes.isEmpty() -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Board.emptyMessage(
                    model.overview?.link,
                    hasWorkspace = model.workspace != null,
                    hasAnyPanes = model.workspace?.panes?.isNotEmpty() == true,
                    destination = model.destination,
                )?.let { message ->
                    Text(
                        message,
                        color = roles.secondary,
                        fontSize = LocalMetrics.current.paneBody.sp,
                        modifier = Modifier.padding(PaneInterior.phoneInset.dp),
                    )
                }
            }
            plan.tabs -> Column(
                Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(PaneLayout.paneStackSpacing.dp),
            ) {
                val active = shown.first()
                PaneTabs(
                    model,
                    panes,
                    active.paneId,
                    Modifier.padding(horizontal = PaneLayout.paneStackSpacing.dp),
                )
                key(active.paneId) {
                    PaneCard(
                        model,
                        active,
                        outlined = false,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth()
                            .padding(PaneLayout.paneStackSpacing.dp),
                    )
                }
            }
            else -> Column(Modifier.fillMaxSize()) {
                panes.chunked(plan.columns).forEach { line ->
                    Row(Modifier.weight(1f).fillMaxWidth()) {
                        line.forEach { row ->
                            key(row.paneId) {
                                PaneCard(
                                    model,
                                    row,
                                    outlined = panes.size > 1,
                                    modifier = Modifier
                                        .weight(1f)
                                        .fillMaxHeight()
                                        .padding(PaneLayout.paneStackSpacing.dp),
                                )
                            }
                        }
                        // A short last line leaves its empty cells empty, so a pane keeps its size.
                        repeat(plan.columns - line.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}

private const val MAX_PANE_TAB_WIDTH = 180f

@Composable
internal fun PresentPanes(model: AppModel, paneIds: Set<String>) {
    val presenter = remember { Any() }
    DisposableEffect(presenter, paneIds) {
        model.present(paneIds, presenter)
        onDispose {}
    }
    DisposableEffect(presenter) {
        onDispose { model.present(emptySet(), presenter) }
    }
}

/** The tabs of the panes that did not fit: flat, the shown tab on the face of the palette. */
@Composable
internal fun PaneTabs(
    model: AppModel,
    panes: List<PaneRow>,
    shown: String?,
    modifier: Modifier = Modifier,
    fillWidth: Boolean = false,
) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val spacing = PaneInterior.compactSpacing.dp
        val share = if (fillWidth && panes.isNotEmpty()) {
            ((maxWidth - spacing * (panes.size - 1)) / panes.size).coerceAtLeast(0.dp)
        } else {
            0.dp
        }
        val maxTab = maxOf(share, MAX_PANE_TAB_WIDTH.dp)
        Row(
            Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState(), flingBehavior = flingBehavior()),
            horizontalArrangement = Arrangement.spacedBy(spacing),
        ) {
            panes.forEach { row ->
                val isShown = row.paneId == shown
                Row(
                    Modifier
                        .widthIn(min = share, max = maxTab)
                        .heightIn(min = metrics.controlHeight.dp)
                        .panel(
                            if (isShown) roles.face else roles.canvas,
                            RoundedCornerShape(PaneInterior.cardRadius.dp),
                        )
                        .selectable(selected = isShown, role = Role.Tab) {
                            model.focus(row.paneId)
                        }
                        .semantics {
                            if (row.stateTitle.isNotBlank()) stateDescription = row.stateTitle
                        }
                        .padding(
                            horizontal = PaneInterior.phoneInset.dp,
                            vertical = PaneInterior.tightSpacing.dp,
                        ),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(
                        PaneInterior.tightSpacing.dp,
                        if (fillWidth) Alignment.CenterHorizontally else Alignment.Start,
                    ),
                ) {
                    StateDot(row.dot)
                    Text(
                        row.name,
                        color = if (isShown) roles.ink else roles.secondary,
                        fontWeight = if (isShown) FontWeight.ExtraBold else FontWeight.Medium,
                        fontSize = metrics.paneBody.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}
