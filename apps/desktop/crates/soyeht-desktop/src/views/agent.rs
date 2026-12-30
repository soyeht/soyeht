//! The inside of an agent pane, in the approved flat interior: a person's message is a `canvas`
//! card headed "YOU", the agent's reply is plain text, a tool call is a plain row over a thin
//! line, and the composer sits at the bottom. Nothing in here has a shadow.

use super::{
    attachments::sent_chips,
    avatar::avatar_dock,
    cards::{Role, Windowing, button, caption},
    conflict::keyboard_button,
    copy_button::copyable,
    markdown::{Opens, Replies},
    selectable::Selectable,
    ui::{
        PaneScroll, Typeface, bounds_probe, code_well, column, disclosure_chevron, grow, icon, id,
        row,
    },
};
use crate::{
    agent_keys,
    assets::Icon,
    theme::{Palette, composer, desktop, layout, pane_interior, pane_layout, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement,
    Styled, div, px, rgb,
};
use soyeht_client::{
    agent::{action, owner_of, terminal_text},
    markdown::{EARLIER_HIDDEN, SHOW_MORE, Shown, text_weight},
    pane_header::{Dock, Needs, Place, avatar_place},
    tool_row::status_word,
    transcript_rows::{Rows, Viewport},
};
use soyeht_protocol::{
    PlanStatus, TerminalOutput, ToolCall, ToolStatus, TranscriptKind, TranscriptMessage,
    TranscriptRole,
};
use std::{cell::RefCell, path::Path, rc::Rc};

/// What a message row is drawn from: the message, whether its thought is open, and how many pages
/// of its reply are drawn.
#[derive(Clone, Copy)]
pub(super) struct MessageRow<'a> {
    pub pane_id: &'a str,
    pub message: &'a TranscriptMessage,
    pub open: bool,
    pub pages: usize,
    /// The folder of the pane's workspace, which a tool row's paths are shown relative to.
    pub root: Option<&'a Path>,
}

/// How far from the end of the transcript, in pixels, still counts as at the newest message.
const PINNED: f32 = 2.0;

impl Workbench {
    /// Tells the replica where the person is: while they read back it keeps what is drawn, and
    /// lets go of older messages only while the transcript is at its newest. A pane shown again
    /// with less than a page held reads the newest page.
    fn report_reading_back(&mut self, pane_id: &str, limit: usize, reading_back: bool) {
        let oldest = self
            .state
            .agent(pane_id)
            .and_then(|view| view.tail(limit).0.first())
            .filter(|_| reading_back)
            .map(|oldest| oldest.local_id.clone());
        self.state.view_agent_from(pane_id, oldest.as_deref());
        if let Some(command) = self.state.refill_transcript(pane_id) {
            self.send_telling(command);
        }
    }

    pub(super) fn agent_body(
        &mut self,
        pane: &soyeht_protocol::Pane,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self
            .state
            .agent(&pane.pane_id)
            .map_or(0, |view| view.messages().len());
        let (scroll, follows) = self.transcript_scroll(&pane.pane_id, count);
        let measured = self.transcript_rows(&pane.pane_id);
        // A wheel can leave the offset past the ends until the next layout clamps it.
        let from_bottom = {
            let max = f32::from(scroll.max_offset().y);
            (max + f32::from(scroll.offset().y)).clamp(0.0, max)
        };
        let pinned = follows || from_bottom < PINNED;
        let viewport = Viewport {
            // The area was laid out before this frame (zero before the first layout). The scroll
            // to the newest message lands in this frame's layout, after the rows have been
            // chosen, so a frame that follows plans for the bottom of the transcript.
            height: f32::from(scroll.bounds().size.height),
            from_bottom: if follows { 0.0 } else { from_bottom },
        };
        let limit = self.transcript_limit(&pane.pane_id);
        self.report_reading_back(&pane.pane_id, limit, !pinned);
        // The transcript is read where it lives and only the elements are built: the last
        // `limit` messages, never a copy of all of them. The Markdown cache is taken out of
        // the workbench while the rows are built, so the transcript is only read.
        let mut markdown = std::mem::take(&mut self.markdown);
        markdown.files = self.files_of(&pane.pane_id, markdown.probes.clone(), cx);
        markdown.browser = Some(self.browser(cx));
        markdown.dialect = self.machines.in_view_dialect();
        let notice = self
            .state
            .agent(&pane.pane_id)
            .and_then(|view| view.notice.clone());
        markdown.show_more = agent_keys::begin_agent_frame(self, &pane.pane_id, cx);
        let load_earlier = self.load_earlier_row(&pane.pane_id, limit, palette, cx);
        let leading = usize::from(load_earlier.is_some()) + usize::from(notice.is_some());
        let rows = match self.state.agent(&pane.pane_id) {
            Some(view) => self.transcript_entries(
                view,
                limit,
                &mut markdown,
                Windowing {
                    pane_id: &pane.pane_id,
                    rows: &measured,
                    viewport,
                    leading,
                },
                palette,
                cx,
            ),
            None => Vec::new(),
        };
        self.markdown = markdown;
        agent_keys::after_agent_body(self, &pane.pane_id, cx);
        // Rows that were never measured are measured a budget at a time, and the transcript
        // stays at the newest message while they change the height above it.
        if measured.borrow().measuring() && pinned {
            scroll.scroll_to_bottom();
        }
        if measured.borrow().catching_up() {
            cx.notify();
        }
        let dropped = pane.pane_id.clone();
        let place = self.avatar_place(&pane.pane_id);
        let avatar = avatar_dock(
            self,
            &pane.pane_id,
            (place.side, place.compact),
            palette,
            cx,
        );
        let transcript = transcript_view(
            &pane.pane_id,
            (&scroll, measured),
            (
                load_earlier,
                notice.as_deref().map(|text| notice_line(text, palette)),
            ),
            rows,
        );
        let conversation = conversation_column(
            transcript,
            self.cards_under_transcript(pane, palette, cx),
            self.composer(pane, palette, cx),
        );
        let body = with_avatar(place.dock, avatar, conversation);
        let workbench = cx.entity();
        let measured_pane = pane.pane_id.clone();
        body.relative()
            // Files dropped anywhere on the conversation attach to the composer, and the pane
            // shows it will take them with an accent border, as the Mac's does.
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.attach_paths(&dropped, paths.paths().to_vec(), cx)
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style
                    .border(px(desktop::DROP_BORDER))
                    .border_color(rgb(palette.accent))
                    .rounded(px(pane_interior::CARD_RADIUS))
            })
            // The size of the body decides the side the avatar is on: the next frame is drawn
            // with it.
            .child(bounds_probe(move |bounds, cx| {
                let body = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                workbench.update(cx, |this, cx| {
                    if this.set_body_size(&measured_pane, body) {
                        cx.notify();
                    }
                });
            }))
            .into_any_element()
    }

    /// The "Load earlier" button of an agent pane's transcript, reachable by Tab.
    fn load_earlier_row(
        &mut self,
        pane_id: &str,
        limit: usize,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        agent_keys::has_earlier(self, pane_id, limit).then(|| {
            let inner = self.load_earlier_button(pane_id, palette, cx);
            agent_keys::wrap_load_earlier(self, pane_id, inner, palette, cx)
        })
    }

    /// Where the avatar is and how big (`soyeht_client::pane_header::avatar_place`): beside the
    /// conversation or above it, with the conversation keeping the width its composer needs and
    /// the height of its transcript and composer. A pane that has not been laid out yet is taken
    /// as wide and roomy.
    fn avatar_place(&self, pane_id: &str) -> Place {
        let body = self.panes.get(pane_id).and_then(|ui| ui.body);
        let Some((width, height)) = body else {
            return Place {
                dock: Dock::Left,
                side: layout::AVATAR_DOCK_SIDE,
                compact: false,
            };
        };
        let remedy = self.panes.get(pane_id).is_some_and(|ui| {
            ui.avatar
                .as_ref()
                .is_some_and(|avatar| avatar.conversation.borrow().remedy().is_some())
        });
        avatar_place(width, height, &avatar_needs(remedy))
    }

    /// Notes the size of a pane's body, as the last frame laid it out. Whether it is not what was
    /// known.
    pub(crate) fn set_body_size(&mut self, pane_id: &str, size: (f32, f32)) -> bool {
        let Some(ui) = self.panes.get_mut(pane_id) else {
            return false;
        };
        let moved = ui.body.is_none_or(|(width, height)| {
            (width - size.0).abs() >= 1.0 || (height - size.1).abs() >= 1.0
        });
        if moved {
            ui.body = Some(size);
        }
        moved
    }
}

/// The scrolling transcript: the button for earlier messages, the notice and the rows. The sizes
/// the rows were laid out at tell the next frame which of them it can stand a spacer in for.
pub(super) fn transcript_view(
    pane_id: &str,
    (scroll, measured): (&ScrollHandle, Rc<RefCell<Rows>>),
    (load_earlier, notice): (Option<AnyElement>, Option<AnyElement>),
    rows: Vec<AnyElement>,
) -> Stateful<Div> {
    div()
        .id(id("transcript", pane_id))
        .flex_1()
        .min_h_0()
        .pane_scroll_y()
        .track_scroll(scroll)
        .px(px(pane_interior::CARD_PADDING))
        .py(px(pane_interior::CARD_VERTICAL_PADDING))
        .child(
            column()
                .gap(px(pane_interior::STACK_SPACING))
                .on_children_prepainted(move |bounds, _, _| {
                    let sizes: Vec<(f32, f32)> = bounds
                        .iter()
                        .map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height)))
                        .collect();
                    measured.borrow_mut().absorb(&sizes);
                })
                .children(load_earlier)
                .children(notice)
                .children(rows),
        )
}

/// What the pane keeps for the conversation and what the avatar takes, as the rule that places the
/// avatar (`soyeht_client::pane_header::avatar_place`) reads them.
pub(super) fn avatar_needs(remedy: bool) -> Needs {
    // The button that fixes what the avatar's line says is a line of its own under it.
    let remedy = if remedy {
        super::avatar::remedy_height() + pane_interior::COMPACT_SPACING
    } else {
        0.0
    };
    Needs {
        conversation_width: super::composer::minimum_pane_width(),
        conversation_height: pane_layout::AGENT_TRANSCRIPT_FIXTURE_HEIGHT
            + pane_layout::AGENT_COMPOSER_FIXTURE_HEIGHT,
        // What stands under the avatar's square: its line and its buttons.
        under: composer::CONTROL_HEIGHT
            + 2.0 * pane_interior::COMPACT_SPACING
            + type_scale::CAPTION * desktop::LINE_HEIGHT_UI
            + remedy,
        under_width: super::avatar::controls_width(),
        inset_x: pane_interior::CARD_PADDING,
        inset_y: pane_interior::CARD_VERTICAL_PADDING,
        largest: layout::AVATAR_DOCK_SIDE,
        smallest: layout::AVATAR_STAGE_COLLAPSED_HEIGHT,
    }
}

/// The conversation of an agent pane: the transcript, which takes the room and scrolls, and under
/// it what waits for an answer and the composer, which keep their height.
pub(super) fn conversation_column(
    transcript: impl IntoElement,
    cards: impl IntoIterator<Item = AnyElement>,
    composer: impl IntoElement,
) -> Div {
    column()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(transcript)
        .children(cards)
        .child(composer)
}

/// The conversation with the avatar at its left when the pane has the room (`Dock::Left`), above it
/// otherwise.
pub(super) fn with_avatar(dock: Dock, avatar: Option<AnyElement>, conversation: Div) -> Div {
    // A pane that is not an avatar's is its conversation, with nothing around it.
    let Some(avatar) = avatar else {
        return conversation;
    };
    let holder = div()
        .flex_none()
        .pt(px(pane_interior::CARD_VERTICAL_PADDING))
        .child(avatar);
    match dock {
        // The conversation is as tall as the body and no taller: its transcript is what scrolls.
        Dock::Left => row()
            .items_stretch()
            .flex_1()
            .min_h_0()
            .child(holder.pl(px(pane_interior::CARD_PADDING)))
            .child(conversation),
        Dock::Top => column()
            .flex_1()
            .min_h_0()
            .child(row().flex_none().justify_center().child(holder))
            .child(conversation),
    }
}

/// A flat pill: the shape of Allow, Deny and every other button inside a pane.
pub(super) fn pill(key: SharedString, fill: u32, ink: u32) -> gpui::Stateful<Div> {
    div()
        .id(key)
        .px(px(pane_interior::PILL_HORIZONTAL_PADDING))
        .py(px(pane_interior::PILL_VERTICAL_PADDING))
        .rounded_full()
        .bg(rgb(fill))
        .text_color(rgb(ink))
        .font_weight(FontWeight::BOLD)
        .text_size(px(type_scale::CONTROL))
        .cursor_pointer()
        .active(|style| style.opacity(pane_interior::PRESSED_OPACITY))
}

/// A caption with the small icon the Mac's `Label` puts before it.
pub(super) fn labelled(glyph: Icon, color: u32, text: impl Into<SharedString>) -> Div {
    marked(icon(glyph, desktop::INLINE_GLYPH, color), color, text)
}

/// A line of text behind a mark, which may move.
pub(super) fn marked(mark: impl IntoElement, color: u32, text: impl Into<SharedString>) -> Div {
    row()
        .gap(px(space::X6))
        .text_size(px(pane_interior::CAPTION_POINT_SIZE))
        .text_color(rgb(color))
        .child(mark)
        .child(div().flex_1().min_w_0().child(text.into()))
}

pub(super) fn notice_line(text: &str, palette: &Palette) -> AnyElement {
    labelled(Icon::Alert, palette.warning(), text.to_owned()).into_any_element()
}

pub(super) fn transcript_row(
    line: MessageRow,
    markdown: &mut Replies,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let MessageRow {
        pane_id,
        message,
        open,
        root,
        ..
    } = line;
    match message.kind {
        TranscriptKind::Tool => message
            .tool
            .as_ref()
            .map(|tool| tool_row(tool, root, palette)),
        TranscriptKind::Thought => {
            let body = open.then(|| markdown_body(line, markdown, palette, palette.secondary, cx));
            Some(thought_row(pane_id, message, body, palette, cx))
        }
        TranscriptKind::Plan => message.plan.as_ref().map(|plan| plan_card(plan, palette)),
        TranscriptKind::Handover => Some(
            labelled(
                Icon::Refresh,
                palette.secondary,
                format!("Conversation continued with {}", message.text),
            )
            .into_any_element(),
        ),
        TranscriptKind::Terminal => message
            .terminal
            .as_ref()
            .map(|output| terminal_block(&owner_of(pane_id, &message.local_id), output, palette)),
        // A subagent's row is drawn from its group, with the activity it owns under it.
        TranscriptKind::Usage | TranscriptKind::Subagent => None,
        // A kind a later engine adds is read as the text it carries, as the Mac and iPhone do.
        TranscriptKind::Message | TranscriptKind::System | TranscriptKind::Unknown => {
            Some(text_row(line, palette, markdown, cx))
        }
    }
}

/// What laying out `message` costs, in the weight of `markdown::weight_of`: the reply as far as
/// its pages go, the text of anything else.
pub(super) fn row_weight(line: MessageRow, markdown: &mut Replies) -> usize {
    let message = line.message;
    match message.kind {
        TranscriptKind::Thought if line.open => shown_reply(line, markdown).weight(),
        TranscriptKind::Message | TranscriptKind::System | TranscriptKind::Unknown
            if message.role == TranscriptRole::Assistant && message.agent_message.is_none() =>
        {
            shown_reply(line, markdown).weight()
        }
        TranscriptKind::Message | TranscriptKind::System | TranscriptKind::Unknown => {
            text_weight(message.text.len())
        }
        TranscriptKind::Terminal => message
            .terminal
            .as_ref()
            .map_or(1, |output| text_weight(output.bytes.len() / 4 * 3)),
        TranscriptKind::Plan => message.plan.as_ref().map_or(1, |plan| 1 + plan.len()),
        TranscriptKind::Usage | TranscriptKind::Subagent => 0,
        TranscriptKind::Tool | TranscriptKind::Thought | TranscriptKind::Handover => 1,
    }
}

/// The pages of a message's reply that are drawn, named by the message (`owner_of`).
fn shown_reply(line: MessageRow, markdown: &mut Replies) -> Shown {
    let owner = owner_of(line.pane_id, &line.message.local_id);
    markdown.shown(
        &owner,
        &line.message.text,
        !line.message.complete,
        line.pages,
    )
}

/// The agent's words with their Markdown drawn, in `ink`; a reply that is still arriving has its
/// open spans closed. Its blocks are named by the message (`owner_of`), so a selection or a copy
/// button of one reply is not another's. A long reply shows `pages` pages and a row that asks
/// for the next one (`markdown::shown`).
fn markdown_body(
    line: MessageRow,
    markdown: &mut Replies,
    palette: &'static Palette,
    ink: u32,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let owner = owner_of(line.pane_id, &line.message.local_id);
    let shown = shown_reply(line, markdown);
    let opens = markdown.browser.as_ref().map_or(Opens::Nothing, |browser| {
        Opens::Links(browser, markdown.files.as_ref())
    });
    let reply = super::markdown::reply(&shown.blocks, Some(&shown), &owner, palette, ink, opens);
    if !shown.more {
        return reply;
    }
    if shown.tail {
        // The end of a reply that is arriving: no row to ask for more, the beginning comes with
        // the whole reply.
        return column()
            .gap(px(pane_interior::COMPACT_SPACING))
            .child(caption(palette.secondary, EARLIER_HIDDEN))
            .child(reply)
            .into_any_element();
    }
    let (pane_id, message_id) = (line.pane_id.to_owned(), line.message.local_id.clone());
    let more = id("show-more", &message_id);
    let handle = agent_keys::show_more_handle(&markdown.show_more, &message_id, cx);
    let ask = cx.listener(move |this, _: &ClickEvent, _, cx| {
        this.show_more_of_reply((&pane_id, &message_id), cx)
    });
    let more_button = keyboard_button(
        button(more, Role::Secondary, SHOW_MORE, palette),
        (&handle, "show-more"),
        palette,
    )
    .on_click(ask);
    column()
        .gap(px(pane_interior::COMPACT_SPACING))
        .child(reply)
        .child(row().child(more_button))
        .into_any_element()
}

/// A message: a card for the person or a peer agent, plain text for what they typed, and the
/// agent's own words with their Markdown drawn.
fn text_row(
    line: MessageRow,
    palette: &'static Palette,
    markdown: &mut Replies,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let (pane_id, message) = (line.pane_id, line.message);
    let owner = owner_of(pane_id, &message.local_id);
    let copyable = |card: Div| {
        copyable(
            card,
            &format!("message-{owner}"),
            message.text.clone(),
            "Copy",
            pane_interior::TIGHT_SPACING,
            palette,
        )
    };
    if message.role == TranscriptRole::Assistant && message.agent_message.is_none() {
        let reply = div()
            .w_full()
            .text_size(px(pane_interior::BODY_POINT_SIZE))
            .child(markdown_body(line, markdown, palette, palette.ink, cx));
        return copyable(reply).into_any_element();
    }
    let body = div()
        .text_size(px(pane_interior::BODY_POINT_SIZE))
        .child(Selectable::plain(
            format!("message-{owner}"),
            message.text.clone(),
            palette,
        ));
    if message.role == TranscriptRole::User || message.agent_message.is_some() {
        let sender = message
            .agent_message
            .as_ref()
            .map(|peer| {
                if peer.name.trim().is_empty() {
                    peer.harness.clone()
                } else {
                    peer.name.clone()
                }
            })
            .unwrap_or_else(|| "You".to_owned());
        let card = column()
            .gap(px(pane_interior::COMPACT_SPACING))
            .px(px(pane_interior::CARD_PADDING))
            .py(px(pane_interior::CARD_VERTICAL_PADDING))
            .rounded(px(pane_interior::CARD_RADIUS))
            .bg(rgb(palette.canvas))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(pane_interior::CAPTION_POINT_SIZE))
                    .text_color(rgb(if message.agent_message.is_some() {
                        palette.accent
                    } else {
                        palette.secondary
                    }))
                    .child(SharedString::from(sender.to_uppercase())),
            )
            .child(body)
            .children(
                message
                    .attachments
                    .iter()
                    .filter(|attachments| !attachments.is_empty())
                    .map(|attachments| sent_chips(attachments, palette)),
            );
        return copyable(card).into_any_element();
    }
    body.text_color(rgb(palette.secondary)).into_any_element()
}

/// The color of the word at the end of a tool call's row (`tool_row::status_word`).
fn status_color(status: &ToolStatus, palette: &'static Palette) -> u32 {
    match status {
        ToolStatus::InProgress => palette.accent,
        ToolStatus::Completed => palette.success(),
        ToolStatus::Failed => palette.danger(),
        ToolStatus::Pending | ToolStatus::Cancelled | ToolStatus::Unknown => palette.secondary,
    }
}

/// A tool call as a plain row between two thin lines: the kind in bold, then what it works on
/// and the lines its diff added and removed in mono ("Edit calc.py . +3 -0"), the status at the
/// trailing edge. What it works on is named once and, for a command, shortened to the workspace
/// folder (`action::line`).
fn tool_row(tool: &ToolCall, root: Option<&Path>, palette: &'static Palette) -> AnyElement {
    let (status, color) = (
        status_word(&tool.status),
        status_color(&tool.status, palette),
    );
    let told = action::line(tool, root);
    row()
        .items_start()
        .gap(px(pane_interior::ROW_SPACING))
        .py(px(pane_interior::ROW_VERTICAL_PADDING))
        .border_y_1()
        .border_color(rgb(palette.well))
        .mono()
        .text_size(px(pane_interior::MONO_POINT_SIZE))
        .children(told.kind.as_deref().map(|kind| {
            div()
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(palette.ink))
                .child(SharedString::from(capitalized(kind)))
        }))
        .child(
            grow()
                .line_clamp(2)
                .text_color(rgb(palette.secondary))
                .child(SharedString::from(told.detail())),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(pane_interior::MONO_SMALL_POINT_SIZE))
                .text_color(rgb(color))
                .child(status),
        )
        .into_any_element()
}

/// A thought: collapsed to its name until the person opens it, as on the Mac. `body` is what an
/// open thought shows.
fn thought_row(
    pane_id: &str,
    message: &TranscriptMessage,
    body: Option<AnyElement>,
    palette: &Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let open = body.is_some();
    let (pane_id, message_id) = (pane_id.to_owned(), message.local_id.clone());
    column()
        .gap(px(pane_interior::COMPACT_SPACING))
        .text_size(px(pane_interior::BODY_POINT_SIZE))
        .text_color(rgb(palette.secondary))
        .child(
            row()
                .id(id("thought", &message.local_id))
                .gap(px(space::X6))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.toggle_thought(&pane_id, &message_id, cx)
                }))
                .child(disclosure_chevron(open, palette.secondary))
                .child("Thought"),
        )
        .children(body)
        .into_any_element()
}

/// A command's output: the text in a mono well, as the Mac shows it.
fn terminal_block(owner: &str, output: &TerminalOutput, palette: &'static Palette) -> AnyElement {
    let text = terminal_text(output);
    copyable(
        code_well(
            Selectable::plain(format!("terminal-{owner}"), text.clone(), palette),
            palette,
        )
        .w_full(),
        &format!("terminal-{owner}"),
        text,
        "Copy",
        pane_interior::CARD_PADDING,
        palette,
    )
    .into_any_element()
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect()
    })
}

/// The plan: its name with the clipboard icon, then each step with a filled mark when done and an
/// empty circle while it is not.
fn plan_card(plan: &[soyeht_protocol::PlanEntry], palette: &Palette) -> AnyElement {
    column()
        .gap(px(pane_interior::COMPACT_SPACING))
        .text_size(px(pane_interior::CAPTION_POINT_SIZE))
        .child(
            row()
                .gap(px(space::X6))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(
                    Icon::ClipboardList,
                    desktop::INLINE_GLYPH,
                    palette.ink,
                ))
                .child("Plan"),
        )
        .children(plan.iter().map(|entry| {
            let mark = if entry.status == PlanStatus::Completed {
                div()
                    .size(px(desktop::INLINE_GLYPH))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(palette.ink))
                    .child(icon(Icon::Check, desktop::CHECK_GLYPH, palette.face))
                    .into_any_element()
            } else {
                icon(Icon::Circle, desktop::INLINE_GLYPH, palette.ink).into_any_element()
            };
            row()
                .gap(px(space::X6))
                .child(mark)
                .child(div().child(SharedString::from(entry.content.clone())))
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::machines::testing;
    use soyeht_client::{Event, file_links::Dialect};

    fn message(kind: &str) -> TranscriptMessage {
        let wire = format!(
            r#"{{"localId":"m","generation":1,"seq":"1","role":"assistant","kind":"{kind}","text":"hello","complete":true}}"#
        );
        serde_json::from_str(&wire).unwrap()
    }

    #[test]
    fn tool_kinds_are_capitalized_as_on_the_mac() {
        assert_eq!(capitalized("execute"), "Execute");
        assert_eq!(capitalized("READ"), "Read");
        assert_eq!(capitalized(""), "");
    }

    #[test]
    fn a_cancelled_call_is_not_drawn_as_a_finished_one() {
        let palette = crate::theme::ThemeName::NeoMilk.palette();
        let color = status_color(&ToolStatus::Cancelled, palette);
        assert_eq!(color, palette.secondary);
        assert_ne!(color, status_color(&ToolStatus::Completed, palette));
    }

    #[test]
    fn a_transcript_item_this_build_does_not_know_is_drawn_as_its_text() {
        let known = message("message");
        let future = message("future_kind");
        assert_eq!(future.kind, TranscriptKind::Unknown);
        let mut markdown = Replies::default();
        let mut weight = |message: &TranscriptMessage| {
            row_weight(
                MessageRow {
                    pane_id: "p",
                    message,
                    open: false,
                    pages: 1,
                    root: None,
                },
                &mut markdown,
            )
        };
        let known_weight = weight(&known);
        assert!(known_weight > 0);
        assert_eq!(weight(&future), known_weight);
        assert_eq!(weight(&message("usage")), 0);
    }

    #[gpui::test]
    fn an_agent_panes_replies_are_read_as_its_machine_writes_paths(cx: &mut gpui::TestAppContext) {
        let workbench = testing::window(cx, true);
        workbench.update(cx, |this, cx| {
            let told = vec![
                Event::Connected(testing::snapshot("agent")),
                testing::runs("windows"),
            ];
            testing::tell(this, told, cx);
        });
        testing::draw(cx, &workbench);
        let read = cx.read(|cx| workbench.read(cx).markdown.dialect);
        assert_eq!(read, Some(Dialect::Windows));
    }
}
