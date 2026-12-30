//! An agent's words with their Markdown drawn, in the approved flat interior: paragraphs,
//! headings, lists, quotes, tables and rules in the palette, and code in a mono well like the
//! one a command's output sits in. The Mac draws the same blocks (`MarkdownViews.swift`);
//! both read them from `contracts/vectors/markdown.json`'s rules.

use super::{
    copy_button::copyable,
    selectable::{Link, Selectable},
    ui::{code_well, column, row, rule},
};
use crate::{
    agent_keys::ShowMoreKeys,
    file_open::{Browser, Files},
    theme::{Palette, fonts, pane_interior},
};
use gpui::{
    AnyElement, Div, FontStyle, FontWeight, HighlightStyle, IntoElement, ParentElement,
    SharedString, StrikethroughStyle, Styled, UnderlineStyle, div, px, rgb,
};
use soyeht_client::{
    file_links::{Dialect, probes::Probes},
    markdown::{self, Block, Run, Style, Surface},
};
use soyeht_protocol::client_policy::COPY_CODE;
use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

/// The Markdown of the replies on screen, parsed once per change, and the files that the pane
/// being drawn names (`src/main.rs:12` opens in the editor when the file is in its workspace).
#[derive(Default)]
pub(crate) struct Replies {
    cache: markdown::Cache,
    pub(super) files: Option<Files>,
    /// What opens the web addresses of the pane being drawn.
    pub(super) browser: Option<Browser>,
    /// How the machine of that pane writes its paths, which is how a file reference is read.
    pub(super) dialect: Option<Dialect>,
    /// What the window knows of whether the files that replies name are there.
    pub(crate) probes: Rc<RefCell<Probes>>,
    /// The keyboard handles of the "Show more" buttons of the pane being drawn.
    pub(super) show_more: Rc<RefCell<ShowMoreKeys>>,
}

impl Replies {
    /// The first `pages` pages of the message `owner` (see `markdown::shown`).
    pub(super) fn shown(
        &mut self,
        owner: &str,
        text: &str,
        streaming: bool,
        pages: usize,
    ) -> markdown::Shown {
        self.cache
            .shown(owner, text, streaming, self.dialect, pages)
    }

    /// The blocks of the Markdown preview of the file an editor pane shows.
    pub(crate) fn preview_blocks(&mut self, pane_id: &str, source: &str) -> Arc<[Block]> {
        // A preview opens no file, so none of its text is read as a reference.
        self.cache
            .blocks(&preview_owner(pane_id), source, false, None)
    }

    /// Drops what is kept for the preview of a pane that is closed.
    pub(crate) fn forget_preview(&mut self, pane_id: &str) {
        self.cache.forget(&preview_owner(pane_id));
    }
}

/// What names the preview of an editor pane in the cache, among the messages' ids.
fn preview_owner(pane_id: &str) -> String {
    format!("preview-{pane_id}")
}

/// What a block needs to draw: the palette, the text color of the surrounding block, and a name
/// for the links' click targets.
struct Draw<'a> {
    palette: &'static Palette,
    ink: u32,
    owner: &'a str,
    opens: Opens<'a>,
    shown: Option<&'a markdown::Shown>,
    paragraphs: usize,
    codes: usize,
}

/// What a click on a link in the drawn text does.
#[derive(Clone, Copy)]
pub(super) enum Opens<'a> {
    /// Web addresses open through the pane's `Browser`, and the references of its text open in
    /// its workspace's editor when `Files` finds them there.
    Links(&'a Browser, Option<&'a Files>),
    /// Links take the accent and an underline and open nothing, and a file reference is plain
    /// text: a file's content is not trusted to open anything (the editor's preview, as the
    /// Mac's, ADR 0053 and 0087).
    Nothing,
}

impl Opens<'_> {
    /// Where the drawn text is, which decides what a click may open.
    fn surface(self) -> Surface {
        match self {
            Self::Links(..) => Surface::Reply,
            Self::Nothing => Surface::Preview,
        }
    }
}

/// The blocks of one message, in `ink`. `owner` names the message, for its links. `shown` is the
/// part of the message the blocks are, which knows the whole text of a code block it cuts.
pub(super) fn reply(
    blocks: &[Block],
    shown: Option<&markdown::Shown>,
    owner: &str,
    palette: &'static Palette,
    ink: u32,
    opens: Opens,
) -> AnyElement {
    let mut draw = Draw {
        palette,
        ink,
        owner,
        opens,
        shown,
        paragraphs: 0,
        codes: 0,
    };
    stack(blocks, &mut draw).into_any_element()
}

fn stack(blocks: &[Block], draw: &mut Draw) -> Div {
    column()
        .w_full()
        .min_w_0()
        .gap(px(pane_interior::COMPACT_SPACING))
        .children(
            blocks
                .iter()
                .map(|block| self::block(block, draw))
                .collect::<Vec<_>>(),
        )
}

fn block(block: &Block, draw: &mut Draw) -> AnyElement {
    let palette = draw.palette;
    match block {
        Block::Paragraph(runs) => text(runs, false, draw).w_full().into_any_element(),
        Block::Heading { runs, .. } => text(runs, true, draw).w_full().into_any_element(),
        Block::Code { text, .. } => {
            let index = draw.codes;
            let key = markdown::code_key(draw.owner, index);
            draw.codes += 1;
            let selectable = Selectable::plain(key.clone(), text.clone(), palette);
            let copy_text = draw
                .shown
                .and_then(|shown| shown.full_code(index))
                .map_or_else(
                    || SharedString::from(text.clone()),
                    |full| SharedString::from(Arc::clone(full)),
                );
            copyable(
                code_well(selectable, palette).text_color(rgb(draw.ink)),
                &key,
                copy_text,
                COPY_CODE,
                pane_interior::CARD_PADDING,
                palette,
            )
            .into_any_element()
        }
        Block::Quote(blocks) => {
            let outer = std::mem::replace(&mut draw.ink, palette.secondary);
            let content = stack(blocks, draw);
            draw.ink = outer;
            row()
                .items_stretch()
                .gap(px(pane_interior::ROW_SPACING))
                .child(
                    div()
                        .flex_none()
                        .w(px(pane_interior::TIGHT_SPACING))
                        .bg(rgb(palette.well)),
                )
                .child(content.flex_1())
                .into_any_element()
        }
        Block::List { start, items } => column()
            .gap(px(pane_interior::TIGHT_SPACING))
            .children(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let marker = start.map_or_else(
                            || "\u{2022}".to_owned(),
                            |first| format!("{}.", first + index as u64),
                        );
                        row()
                            .items_start()
                            .gap(px(pane_interior::ROW_SPACING))
                            .child(
                                div()
                                    .flex_none()
                                    .min_w(px(pane_interior::CARD_PADDING))
                                    .flex()
                                    .justify_end()
                                    .text_color(rgb(palette.secondary))
                                    .child(SharedString::from(marker)),
                            )
                            .child(item_content(item, draw))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>(),
            )
            .into_any_element(),
        Block::Table { header, rows } => table(header, rows, draw),
        Block::Rule => rule(palette.well, pane_interior::SEPARATOR_WIDTH),
    }
}

/// What stands beside the marker of a list item: the text itself when the item is one paragraph
/// (the usual item, and every other element of the item would add a level to lay out), else the
/// item's blocks stacked.
fn item_content(item: &[Block], draw: &mut Draw) -> AnyElement {
    match item {
        [Block::Paragraph(runs)] => text(runs, false, draw)
            .flex_1()
            .min_w_0()
            .into_any_element(),
        _ => stack(item, draw).flex_1().into_any_element(),
    }
}

/// A table: columns of equal width, the header in bold over a thin line.
fn table(header: &[Vec<Run>], rows: &[Vec<Vec<Run>>], draw: &mut Draw) -> AnyElement {
    let well = draw.palette.well;
    let mut line = |cells: &[Vec<Run>], bold: bool| {
        row()
            .items_start()
            .gap(px(pane_interior::ROW_SPACING))
            .children(
                cells
                    .iter()
                    .map(|cell| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text(cell, bold, draw).w_full())
                    })
                    .collect::<Vec<_>>(),
            )
            .into_any_element()
    };
    let mut lines = vec![
        line(header, true),
        rule(well, pane_interior::SEPARATOR_WIDTH),
    ];
    lines.extend(rows.iter().map(|cells| line(cells, false)));
    column()
        .gap(px(pane_interior::TIGHT_SPACING))
        .children(lines)
        .into_any_element()
}

/// Whether a run is drawn as a link, and what a click on it opens. A written link opens its
/// address; a file reference opens its file when it is in the workspace; with `Opens::Nothing`
/// a link is only drawn and a reference is plain text.
fn link_of(style: &Style, opens: Opens) -> (bool, Option<Link>) {
    let surface = opens.surface();
    let (browser, files) = match opens {
        Opens::Links(browser, files) => (Some(browser), files),
        Opens::Nothing => (None, None),
    };
    let file = style
        .file
        .as_ref()
        .filter(|_| surface.opens_files())
        .and_then(|reference| files?.resolve(reference));
    let linked = style.link.is_some() || file.is_some();
    let target = if surface.opens_addresses() {
        style
            .link
            .clone()
            .zip(browser)
            .map(|(address, browser)| Link::Web(browser.clone(), address))
            .or_else(|| file.map(Link::File))
    } else {
        None
    };
    (linked, target)
}

/// Runs of text as one block of text: bold, italic, struck, code and linked looks as highlights
/// of one string, so that it wraps as a whole. A link opens in the system browser as the pane's
/// machine allows, unless the text is inert.
fn text(runs: &[Run], bold: bool, draw: &mut Draw) -> Div {
    let palette = draw.palette;
    let mut content = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut mono: Vec<(Range<usize>, SharedString)> = Vec::new();
    let mut links: Vec<(Range<usize>, Link)> = Vec::new();
    for run in runs {
        let start = content.len();
        content.push_str(&run.text);
        let range = start..content.len();
        let style = &run.style;
        let (linked, target) = link_of(style, draw.opens);
        let highlight = HighlightStyle {
            color: linked.then(|| rgb(palette.accent).into()),
            font_weight: (bold || style.bold).then_some(FontWeight::BOLD),
            font_style: style.italic.then_some(FontStyle::Italic),
            background_color: style.code.then(|| rgb(palette.well).into()),
            underline: linked.then(|| UnderlineStyle {
                thickness: px(pane_interior::SEPARATOR_WIDTH),
                color: None,
                wavy: false,
            }),
            strikethrough: style.strike.then(|| StrikethroughStyle {
                thickness: px(pane_interior::SEPARATOR_WIDTH),
                color: None,
            }),
            ..HighlightStyle::default()
        };
        if highlight != HighlightStyle::default() {
            highlights.push((range.clone(), highlight));
        }
        if style.code {
            mono.push((range.clone(), SharedString::from(fonts::MONO)));
        }
        if let Some(target) = target {
            links.push((range, target));
        }
    }
    let key = markdown::text_key(draw.owner, draw.paragraphs);
    draw.paragraphs += 1;
    let element = Selectable {
        key: key.into(),
        content: content.into(),
        highlights,
        mono,
        links,
        palette,
    };
    div().text_color(rgb(draw.ink)).child(element)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{file_open::Files, workbench::machines::testing};
    use gpui::{Context, Modifiers, Render, TestAppContext, Window, point};
    use soyeht_client::file_links::Reference;
    use soyeht_protocol::client_policy::MACHINE_LOCAL_ADDRESS;

    fn linked_to(address: &str) -> Style {
        Style {
            link: Some(address.to_owned()),
            ..Style::default()
        }
    }

    #[gpui::test]
    fn a_link_in_a_reply_opens_its_address(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        let browser = workbench.update(cx, |this, cx| this.browser(cx));
        let opens = Opens::Links(&browser, None);
        let (looks_linked, target) = link_of(&linked_to("https://example.com"), opens);
        assert!(looks_linked);
        assert!(matches!(target, Some(Link::Web(_, address)) if address == "https://example.com"));
    }

    /// A reply that is one link, at the window's corner.
    struct OneLink {
        browser: Browser,
        address: &'static str,
    }

    impl Render for OneLink {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let blocks = [Block::Paragraph(vec![Run {
                text: "a link that is long enough to be under the pointer".to_owned(),
                style: linked_to(self.address),
            }])];
            let palette = crate::theme::ThemeName::DEFAULT.palette();
            let opens = Opens::Links(&self.browser, None);
            reply(&blocks, None, "m", palette, palette.ink, opens)
        }
    }

    /// Clicks the link of a reply in a pane of this computer or of a remote machine, and answers
    /// what was opened and what the window says.
    fn click_reply_link(
        cx: &mut TestAppContext,
        remote: bool,
        address: &'static str,
    ) -> (Option<String>, Option<String>) {
        let workbench = testing::window(cx, remote);
        let browser = workbench.update(cx, |this, cx| this.browser(cx));
        let (_, window) = cx.add_window_view(|_, _| OneLink { browser, address });
        window.simulate_click(point(px(20.0), px(5.0)), Modifiers::default());
        let problem = window.read(|cx| workbench.read(cx).state.problem().map(str::to_owned));
        (window.opened_url(), problem)
    }

    #[gpui::test]
    fn a_remote_replys_link_to_its_own_address_opens_nothing_and_says_why(cx: &mut TestAppContext) {
        let (opened, problem) = click_reply_link(cx, true, "http://localhost:3000/");
        assert_eq!(opened, None);
        assert_eq!(problem.as_deref(), Some(MACHINE_LOCAL_ADDRESS));
    }

    #[gpui::test]
    fn a_reply_of_this_computer_opens_its_own_address(cx: &mut TestAppContext) {
        let (opened, problem) = click_reply_link(cx, false, "http://localhost:3000/");
        assert_eq!(opened.as_deref(), Some("http://localhost:3000/"));
        assert_eq!(problem, None);
    }

    #[test]
    fn a_link_in_a_preview_looks_like_one_and_opens_nothing() {
        let (looks_linked, target) = link_of(&linked_to("https://example.com"), Opens::Nothing);
        assert!(looks_linked);
        assert!(target.is_none());
    }

    #[gpui::test]
    fn a_file_reference_is_plain_text_in_a_preview_and_without_a_workspace(
        cx: &mut TestAppContext,
    ) {
        let style = Style {
            file: Some(Reference {
                path: "src/main.rs".to_owned(),
                line: 11,
                column: None,
            }),
            ..Style::default()
        };
        let workbench = testing::window(cx, false);
        let browser = workbench.update(cx, |this, cx| this.browser(cx));
        let files: Option<&Files> = None;
        for opens in [Opens::Nothing, Opens::Links(&browser, files)] {
            let (looks_linked, target) = link_of(&style, opens);
            assert!(!looks_linked && target.is_none());
        }
    }

    #[test]
    fn a_reply_of_any_length_is_drawn_a_page_at_a_time() {
        let mut replies = Replies::default();
        let text: String = (0..5_000).map(|at| format!("- item {at}\n")).collect();
        let first = replies.shown("m", &text, false, 1);
        assert!(first.more);
        assert_eq!(markdown::weight_of(&first.blocks), markdown::PAGE_WEIGHT);
        let second = replies.shown("m", &text, false, 2);
        assert_eq!(
            markdown::weight_of(&second.blocks),
            2 * markdown::PAGE_WEIGHT
        );
        let short = replies.shown("short", "one **line**", false, 1);
        assert!(!short.more);
    }

    #[test]
    fn a_reply_still_arriving_shows_its_end_and_a_finished_one_its_beginning() {
        let mut replies = Replies::default();
        let text: String = (0..300).map(|at| format!("- item {at}\n")).collect();
        let arriving = replies.shown("m", &text, true, 1);
        assert!(arriving.tail && arriving.more);
        let Some(markdown::Block::List { items, .. }) = arriving.blocks.last() else {
            panic!("a list expected");
        };
        assert_eq!(items.len(), markdown::PAGE_WEIGHT);
        let done = replies.shown("m", &text, false, 1);
        assert!(!done.tail && done.more);
    }

    #[test]
    fn a_closed_panes_preview_is_parsed_again_and_the_others_are_kept() {
        let mut replies = Replies::default();
        let closed = replies.preview_blocks("e1", "# one");
        let kept = replies.preview_blocks("e2", "# two");
        replies.forget_preview("e1");
        assert!(!Arc::ptr_eq(
            &closed,
            &replies.preview_blocks("e1", "# one")
        ));
        assert!(Arc::ptr_eq(&kept, &replies.preview_blocks("e2", "# two")));
    }
}
