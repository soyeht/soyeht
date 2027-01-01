package com.soyeht.next.android.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import androidx.lifecycle.viewModelScope
import com.soyeht.next.android.AppModel
import com.soyeht.next.android.eink.ScreenRefresh
import com.soyeht.next.android.theme.*
import uniffi.soyeht_android.*

/**
 * Whether the conversation keeps its end in view: until the person scrolls back to read, and again
 * once they return to the end or send a message. A terminal keeps its cursor in view by the same rule.
 */
internal class TranscriptFollow : NestedScrollConnection {
    var follows by mutableStateOf(true)
        private set
    private var sent: String? = null

    /** A hand or a wheel moved the list; what the app scrolls itself does not come here. */
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (consumed.y > 0f) follows = false
        return Offset.Zero
    }

    fun atEnd() {
        follows = true
    }

    fun reachEnd(canScrollForward: Boolean, hasItems: Boolean) {
        if (!canScrollForward && hasItems) follows = true
    }

    fun paused() {
        follows = false
    }

    fun sent(message: String?) {
        if (message == null) return
        if (message != sent) follows = true
        sent = message
    }
}

/** Scroll position and follow state of an agent pane, kept across switches. */
internal class TranscriptScroll {
    val list = LazyListState()
    val follow = TranscriptFollow()
}

/**
 * The inside of an agent pane, flat as the approved interior is: the conversation (the person's
 * messages in a balloon, the agent's in plain text, tool calls as ruled rows), the question the
 * agent waits on, and the composer. What the transcript holds and what a question offers are the
 * core's; this draws them.
 */
@Composable
fun AgentBody(model: AppModel, row: PaneRow, modifier: Modifier = Modifier) {
    val data = model.data(row.paneId)
    val conversation = data.conversation
    val items = conversation?.items.orEmpty()
    val sent = remember(items) {
        items.lastOrNull { it.speaker == Speaker.PERSON && it.fromAgent == null }?.id
    }
    val transcript = model.transcript(row.paneId)
    val list = transcript.list
    val follow = transcript.follow
    // The keyboard and a question make the list shorter from below.
    val height by remember(list) { derivedStateOf { list.layoutInfo.viewportSize.height } }
    LaunchedEffect(list, follow) {
        snapshotFlow { list.canScrollForward to (list.layoutInfo.totalItemsCount > 0) }
            .collect { (more, hasItems) -> follow.reachEnd(more, hasItems) }
    }

    val question = conversation?.question
    // The question the person chose to write under.
    var writesUnder by rememberSaveable { mutableStateOf<String?>(null) }
    var composerFocused by remember { mutableStateOf(false) }
    LaunchedEffect(composerFocused, question?.requestId) {
        if (composerFocused && question != null) writesUnder = question.requestId
    }
    BoxWithConstraints(modifier) {
        val composerVisible = Board.showComposer(
            maxHeight.value,
            questionWaiting = question != null && !question.answered,
            writesAnyway = question != null && question.requestId == writesUnder,
            focused = composerFocused,
        )
        Column(Modifier.fillMaxSize()) {
            BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                val notice = conversation?.notice
                val noticeMax = maxHeight * NOTICE_MAX_SHARE
                val questionMax = if (notice != null) {
                    maxHeight * QUESTION_WITH_NOTICE_SHARE
                } else {
                    maxHeight
                }
                val detailMax = maxHeight * DETAIL_MAX_SHARE
                Column(Modifier.fillMaxSize()) {
                    if (conversation != null) {
                        LazyColumn(
                            Modifier.weight(1f).fillMaxWidth().nestedScroll(follow),
                            state = list,
                            flingBehavior = flingBehavior(),
                            contentPadding = PaddingValues(vertical = PaneInterior.rowSpacing.dp),
                            verticalArrangement = Arrangement.spacedBy(
                                PaneInterior.stackSpacing.dp,
                            ),
                        ) {
                            items(items, key = { it.id }) { item ->
                                if (item.kind == ItemKind.TOOL) ToolRow(item) else Message(item)
                            }
                        }
                    } else {
                        Spacer(Modifier.weight(1f).fillMaxWidth())
                    }
                    // Beside the list, so that it runs once the list knows its new items.
                    val last = items.lastOrNull()
                    LaunchedEffect(items.size, last?.id, last?.revision, sent, height) {
                        follow.sent(sent)
                        // The last item can be taller than the screen: past its end is its end.
                        if (last != null && follow.follows) {
                            list.scrollToItem(items.lastIndex, PAST_ANY_ITEM)
                        }
                    }
                    if (notice != null) Notice(notice, noticeMax)
                    question?.let { pending ->
                        ApprovalCard(
                            pending.requestId,
                            pending.approvalArmsMillis.toLong(),
                            pending.answered,
                        ) { onAnswer ->
                            Question(
                                pending,
                                row.name,
                                questionMax,
                                detailMax,
                                enabled = model.connected,
                            ) { option ->
                                onAnswer { model.answer(row.paneId, pending.requestId, option) }
                            }
                        }
                    }
                }
            }
            if (composerVisible) {
                Box(
                    Modifier.onFocusChanged {
                        composerFocused = it.hasFocus
                        if (it.hasFocus) writesUnder = question?.requestId
                    },
                ) {
                    MessageComposer(model, row, working = conversation?.working == true)
                }
            }
        }
    }
}

@Composable
private fun Notice(text: String, maxHeight: Dp) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    Box(
        Modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight)
            .padding(bottom = PaneInterior.rowSpacing.dp)
            .scrollsDown(),
    ) {
        Text(
            text,
            color = roles.secondary,
            fontSize = metrics.paneCaption.sp,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
    }
}

@Composable
private fun Message(item: ConversationItem) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val person = item.speaker == Speaker.PERSON
    Column(
        Modifier
            .fillMaxWidth()
            .then(if (person) Modifier.panel(roles.canvas, RoundedCornerShape(Radius.control.dp)).padding(PaneInterior.cardPadding.dp) else Modifier),
        verticalArrangement = Arrangement.spacedBy(PaneInterior.tightSpacing.dp),
    ) {
        if (person || item.fromAgent != null) {
            Text(
                (item.fromAgent?.let { "${it.uppercase()} → YOU" } ?: "YOU"),
                color = if (item.fromAgent != null) roles.accent else roles.secondary,
                fontFamily = Faces.mono,
                fontWeight = FontWeight.Medium,
                fontSize = metrics.paneMonoSmall.sp,
            )
        }
        if (item.kind == ItemKind.THOUGHT) {
            Text("Thinking", color = roles.muted, fontFamily = Faces.mono, fontSize = metrics.paneMonoSmall.sp)
        }
        val ink = if (item.kind == ItemKind.MESSAGE) roles.ink else roles.secondary
        if (item.speaker == Speaker.AGENT && (item.kind == ItemKind.MESSAGE || item.kind == ItemKind.THOUGHT)) {
            // Only an agent's replies and thoughts are Markdown (ADR 0087); what a person typed stays as typed.
            // The parse is kept until the message changes: a transcript that redraws does not parse what it has.
            val blocks = remember(item.id, item.revision, item.streaming) { markdownBlocks(item.text, item.streaming) }
            val copy = remember { codeCopy() }
            MarkdownView(blocks, copy, ink)
            if (item.streaming) Text("…", color = roles.muted, fontSize = metrics.paneBody.sp)
        } else {
            Text(item.text + if (item.streaming) " …" else "", color = ink, fontSize = metrics.paneBody.sp)
        }
    }
}

/** A tool call: its verb in bold, what it works on in the mono face, and how far it is at the end of the ruled row. */
@Composable
private fun ToolRow(item: ConversationItem) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val verb = item.text.substringBefore(' ')
    val target = item.text.substringAfter(' ', "")
    Column {
        Separator()
        Row(
            Modifier.fillMaxWidth().padding(vertical = PaneInterior.rowVerticalPadding.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(PaneInterior.rowSpacing.dp),
        ) {
            Text(verb, color = roles.ink, fontWeight = FontWeight.Bold, fontSize = metrics.paneCaption.sp, maxLines = 1)
            Text(
                target,
                color = roles.secondary,
                fontFamily = Faces.mono,
                fontSize = metrics.paneMonoSmall.sp,
                maxLines = 1,
                modifier = Modifier.weight(1f),
            )
            val (mark, word, ink) = when (item.toolState) {
                ToolState.DONE -> Triple("✓", "done", roles.success)
                ToolState.FAILED -> Triple("✕", "failed", roles.danger)
                ToolState.CANCELLED -> Triple("■", "cancelled", roles.secondary)
                ToolState.RUNNING -> Triple("●", "running", roles.accent)
                else -> Triple("●", "waiting", roles.accent)
            }
            Text("$mark $word", color = ink, fontFamily = Faces.mono, fontSize = metrics.paneMonoSmall.sp, maxLines = 1)
        }
    }
}

/**
 * What the agent asks to run: the command in a well, and the options as pills: the allowing one
 * in ink, a refusal in red.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Question(
    question: PermissionQuestion,
    agent: String,
    maxHeight: Dp,
    detailMaxHeight: Dp,
    enabled: Boolean,
    answer: (String) -> Unit,
) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight)
            .padding(bottom = PaneInterior.rowSpacing.dp)
            .panel(roles.canvas, RoundedCornerShape(Radius.control.dp))
            .scrollsDown()
            .padding(PaneInterior.cardPadding.dp),
        verticalArrangement = Arrangement.spacedBy(PaneInterior.rowSpacing.dp),
    ) {
        Text(
            question.title.ifBlank { "$agent asks" },
            color = roles.ink,
            fontWeight = FontWeight.Bold,
            fontSize = metrics.paneBody.sp,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
        )
        if (question.detail.isNotBlank()) {
            Box(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = detailMaxHeight)
                    .panel(roles.well, RoundedCornerShape(PaneInterior.wellRadius.dp))
                    .scrollsDown()
                    .padding(PaneInterior.rowSpacing.dp),
            ) {
                Text(
                    question.detail,
                    color = roles.ink,
                    fontFamily = Faces.mono,
                    fontSize = metrics.paneMono.sp,
                )
            }
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp),
            verticalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp),
        ) {
            question.options.forEach { option ->
                val tone = when (option.kind) {
                    OptionKind.ALLOW -> Tone.Primary
                    OptionKind.ALLOW_ALWAYS -> Tone.Neutral
                    OptionKind.REJECT -> Tone.Danger
                    OptionKind.OTHER -> Tone.Neutral
                }
                Pill(
                    option.name,
                    { answer(option.optionId) },
                    tone = tone,
                    enabled = enabled && !question.answered,
                )
            }
        }
    }
}

/**
 * The composer (the approved minimal one): the field, the mono line of menus under it, and the round send button in ink.
 * While a turn runs a message is queued for the agent, and the field says so.
 */
@Composable
private fun MessageComposer(model: AppModel, row: PaneRow, working: Boolean) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val paneId = row.paneId
    val field = model.drafts[paneId]
    val data = model.data(paneId)
    val controls = data.composer
    val agent = controls?.harness?.title ?: "the agent"
    val focus = remember { FocusRequester() }
    val view = LocalView.current
    val refresh = remember(view) { ScreenRefresh.forView(view) }
    val density = LocalDensity.current.density
    val generation = model.drafts.generation
    val writing = remember(paneId, refresh, generation) {
        Writing(
            model.handwriting,
            refresh,
            // What is written as the person leaves the pane is read after the composer is gone.
            model.viewModelScope,
            density,
            read = { model.drafts[paneId] },
            write = { if (model.drafts.generation == generation) model.drafts.set(paneId, it) },
            focus = { focus.requestFocus() },
            showNotice = { model.setWritingNotice(paneId, it) },
        )
    }
    DisposableEffect(writing) {
        onDispose { writing.close() }
    }
    Column(
        Modifier
            .fillMaxWidth()
            .panel(roles.canvas, RoundedCornerShape(PaneInterior.composerRadius.dp))
            .padding(horizontal = PaneInterior.cardPadding.dp, vertical = PaneInterior.cardVerticalPadding.dp),
        verticalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp),
    ) {
        // The pen writes on the field: an open ink area gives it room, and the strokes draw over it.
        val room = if (writing.active) (PaneInterior.touchTarget * INK_ROWS).dp else PaneInterior.sendButtonSize.dp
        Box(
            Modifier
                .fillMaxWidth()
                .weight(1f, fill = false)
                .heightIn(min = room, max = COMPOSER_MAX_HEIGHT.dp)
                .onSizeChanged { writing.area = it }
                .onGloballyPositioned { writing.origin = it.positionInRoot() }
                .stylusWriting(writing)
                .inkStrokes(writing, roles.ink, PaneInterior.separatorWidth * 2 * density),
        ) {
            // Scrolled here, not inside the field: the still caret of e-ink moves with its text.
            Box(Modifier.scrollsDown()) {
                TextField(
                    value = field,
                    onValueChange = {
                        if (it.text != field.text) model.setWritingNotice(paneId, null)
                        model.drafts.set(paneId, it)
                    },
                    textStyle = TextStyle(color = roles.ink, fontSize = metrics.paneBody.sp),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                ) {
                    Text(
                        if (working) "Queue a message for $agent…" else "Message $agent…",
                        color = roles.muted,
                        fontSize = metrics.paneBody.sp,
                    )
                }
            }
        }
        data.writingNotice?.let {
            Text(
                it,
                color = roles.secondary,
                fontSize = metrics.paneCaption.sp,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (controls != null) {
                // A line longer than the room scrolls under the finger; the send button keeps its place.
                ComposerControlsLine(
                    model,
                    paneId,
                    controls,
                    Modifier.weight(1f).horizontalScroll(rememberScrollState(), flingBehavior = flingBehavior()),
                )
            } else {
                Spacer(Modifier.weight(1f))
            }
            SendButton(enabled = model.connected && field.text.isNotBlank()) {
                model.prompt(paneId)
            }
        }
    }
}

/** The rows of touch targets the field has while the pen writes on it. */
private const val INK_ROWS = 3

/** Greatest height of the composer field in dp before it scrolls inside itself. */
internal const val COMPOSER_MAX_HEIGHT = 160

/** Pixels: the list stops at its end. */
private const val PAST_ANY_ITEM = 1_000_000

private const val NOTICE_MAX_SHARE = 0.25f
private const val QUESTION_WITH_NOTICE_SHARE = 0.75f
private const val DETAIL_MAX_SHARE = 0.35f

@Composable
private fun SendButton(enabled: Boolean, onClick: () -> Unit) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val diameter = maxOf(PaneInterior.sendButtonSize, metrics.controlHeight * PaneInterior.sendButtonSize / Layout.topBarControlHeight)
    val fill = if (enabled) roles.ink else roles.well
    val ink = if (enabled) roles.face else roles.muted
    Box(
        Modifier
            .size(diameter.dp)
            .panel(fill, CircleShape)
            .iconButton("Send", enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        IconView(Icon.Up, ink, diameter * (com.soyeht.next.android.theme.Composer.iconSize / PaneInterior.sendButtonSize))
    }
}
