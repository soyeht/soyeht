#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_protocol::{
    Actor, BeatCard, BeatCategory, FileAuthor, Role, ScreenplayElementKind, TextPosition,
    TextRange, WritingFormatKind, WritingSection, WritingVariant, limits,
};
use soyeht_writing::{
    BeatBoard, Error, HybridBlockKind, SectionEntryInput, VariantSet, advance_after,
    format_markdown, hybrid_blocks, is_section_document, new_document_path, parse_screenplay,
    section_entries, segment_slides,
};

fn position(line: u32, column: u32) -> TextPosition {
    TextPosition { line, column }
}

fn range(start_line: u32, start_column: u32, end_line: u32, end_column: u32) -> TextRange {
    TextRange {
        start: position(start_line, start_column),
        end: position(end_line, end_column),
    }
}

fn human(name: &str) -> FileAuthor {
    FileAuthor {
        actor: Actor {
            role: Role::HumanLocal,
            client: "mac".to_owned(),
            device_id: None,
            pane_id: None,
        },
        name: name.to_owned(),
    }
}

fn agent(name: &str) -> FileAuthor {
    FileAuthor {
        actor: Actor {
            role: Role::Agent,
            client: "engine".to_owned(),
            device_id: None,
            pane_id: Some("pane-agent".to_owned()),
        },
        name: name.to_owned(),
    }
}

#[test]
fn markdown_toolbar_emits_valid_markdown_for_every_closed_format() {
    let source = "Title\nalpha\nbeta\nlabel";
    let heading = format_markdown(
        source,
        &range(0, 0, 0, 5),
        WritingFormatKind::Heading2,
        None,
    )
    .unwrap();
    assert_eq!(heading, "## Title\nalpha\nbeta\nlabel");

    let bullet = format_markdown(
        source,
        &range(1, 0, 2, 4),
        WritingFormatKind::BulletList,
        None,
    )
    .unwrap();
    assert_eq!(bullet, "Title\n- alpha\n- beta\nlabel");

    let numbered = format_markdown(
        source,
        &range(1, 0, 2, 4),
        WritingFormatKind::NumberedList,
        None,
    )
    .unwrap();
    assert_eq!(numbered, "Title\n1. alpha\n2. beta\nlabel");

    let quote =
        format_markdown(source, &range(1, 0, 1, 5), WritingFormatKind::Quote, None).unwrap();
    assert_eq!(quote, "Title\n> alpha\nbeta\nlabel");

    let bold = format_markdown(source, &range(1, 0, 1, 5), WritingFormatKind::Bold, None).unwrap();
    assert_eq!(bold, "Title\n**alpha**\nbeta\nlabel");

    let italic =
        format_markdown(source, &range(1, 0, 1, 5), WritingFormatKind::Italic, None).unwrap();
    assert_eq!(italic, "Title\n_alpha_\nbeta\nlabel");

    let link = format_markdown(
        source,
        &range(3, 0, 3, 5),
        WritingFormatKind::Link,
        Some("https://example.test"),
    )
    .unwrap();
    assert_eq!(link, "Title\nalpha\nbeta\n[label](https://example.test)");

    let image = format_markdown(
        source,
        &range(3, 0, 3, 5),
        WritingFormatKind::Image,
        Some("images/cover.png"),
    )
    .unwrap();
    assert_eq!(image, "Title\nalpha\nbeta\n![label](images/cover.png)");
}

#[test]
fn new_document_paths_are_stable_nested_and_confined_to_their_section() {
    assert_eq!(
        new_document_path(
            &WritingSection::Texts,
            "  Field Notes!  ",
            Some("Research/2026")
        )
        .unwrap(),
        "Writing/Texts/Research/2026/field-notes.md"
    );
    assert_eq!(
        new_document_path(&WritingSection::Screenplays, "Night Train", None).unwrap(),
        "Writing/Screenplays/night-train.fountain"
    );
    assert_eq!(
        new_document_path(&WritingSection::Presentations, "Review", Some("../Texts")),
        Err(Error::InvalidSectionPath)
    );
    assert_eq!(
        new_document_path(&WritingSection::Texts, "***", None),
        Err(Error::InvalidSectionPath)
    );
}

#[test]
fn markdown_positions_are_utf16_and_never_split_a_scalar() {
    let source = "A😀B";
    let result =
        format_markdown(source, &range(0, 1, 0, 3), WritingFormatKind::Bold, None).unwrap();
    assert_eq!(result, "A**😀**B");
    assert_eq!(
        format_markdown(source, &range(0, 1, 0, 2), WritingFormatKind::Bold, None,),
        Err(Error::InvalidRange)
    );
}

#[test]
fn hybrid_preview_covers_rich_blocks_and_only_exposes_active_line_syntax() {
    let source = concat!(
        "# Heading\n",
        "Paragraph with **weight**.\n",
        "  - nested item\n",
        "> quoted\n",
        "| Name | Value |\n",
        "| --- | --- |\n",
        "| one | two |\n",
        "| three | four |\n",
        "```rust\n",
        "let value = 1;\n",
        "```\n",
        "![cover](cover.png)"
    );
    let blocks = hybrid_blocks(source, 2).unwrap();
    let kinds: Vec<_> = blocks.iter().map(|block| block.kind).collect();
    assert_eq!(
        kinds,
        vec![
            HybridBlockKind::Heading,
            HybridBlockKind::Paragraph,
            HybridBlockKind::ListItem,
            HybridBlockKind::Quote,
            HybridBlockKind::Table,
            HybridBlockKind::Table,
            HybridBlockKind::Table,
            HybridBlockKind::Table,
            HybridBlockKind::CodeFence,
            HybridBlockKind::Code,
            HybridBlockKind::CodeFence,
            HybridBlockKind::Image,
        ]
    );
    assert_eq!(blocks.iter().filter(|block| block.raw_syntax).count(), 1);
    assert_eq!(blocks[0].text, "Heading");
    assert_eq!(blocks[2].text, "  - nested item");
    assert_eq!(blocks[3].text, "quoted");
    assert!(blocks[8].text.is_empty());
    assert_eq!(blocks[9].text, "let value = 1;");
}

#[test]
fn slide_segmentation_accepts_rule_or_three_returns_and_separates_notes() {
    let source = concat!(
        "# First slide\n",
        "speaker note\n",
        "\n",
        "\n",
        "# Second slide\n",
        "![diagram](images/diagram.png)\n",
        "---\n",
        "# Third slide\n",
        "closing note"
    );
    let slides = segment_slides(source).unwrap();
    assert_eq!(slides.len(), 3);
    assert_eq!(slides[0].heading, "First slide");
    assert_eq!(slides[0].notes, "speaker note");
    assert_eq!(slides[1].heading, "Second slide");
    assert_eq!(slides[1].image_paths, vec!["images/diagram.png"]);
    assert_eq!(slides[2].heading, "Third slide");
    assert_eq!(slides[2].notes, "closing note");
}

#[test]
fn slide_count_is_bounded() {
    let source = (0..=limits::WRITING_SLIDES)
        .map(|index| format!("# Slide {index}"))
        .collect::<Vec<_>>()
        .join("\n---\n");
    assert_eq!(segment_slides(&source), Err(Error::SlideLimit));
}

#[test]
fn fountain_parser_builds_ordered_elements_scenes_and_advances() {
    let source = concat!(
        "INT. KITCHEN - NIGHT\n",
        "A clock ticks.\n",
        "\n",
        "ARIA (V.O.)\n",
        "(quietly)\n",
        "What time is it?\n",
        "\n",
        "CUT TO:\n",
        "\n",
        "EXT. STATION - DAY\n",
        "A train arrives.\n"
    );
    let screenplay = parse_screenplay(source).unwrap();
    let kinds: Vec<_> = screenplay
        .elements
        .iter()
        .map(|element| element.kind.clone())
        .collect();
    assert_eq!(
        kinds,
        vec![
            ScreenplayElementKind::SceneHeading,
            ScreenplayElementKind::Action,
            ScreenplayElementKind::Character,
            ScreenplayElementKind::Parenthetical,
            ScreenplayElementKind::Dialogue,
            ScreenplayElementKind::Transition,
            ScreenplayElementKind::SceneHeading,
            ScreenplayElementKind::Action,
        ]
    );
    assert_eq!(screenplay.scenes.len(), 2);
    assert_eq!(screenplay.scenes[0].heading, "INT. KITCHEN - NIGHT");
    assert_eq!(
        screenplay.elements[4].scene_id.as_deref(),
        Some(screenplay.scenes[0].scene_id.as_str())
    );
    assert_eq!(
        screenplay.elements[6].scene_id.as_deref(),
        Some(screenplay.scenes[1].scene_id.as_str())
    );
    assert_ne!(screenplay.scenes[0].scene_id, screenplay.scenes[1].scene_id);

    assert_eq!(
        advance_after(&ScreenplayElementKind::Character, false),
        ScreenplayElementKind::Dialogue
    );
    assert_eq!(
        advance_after(&ScreenplayElementKind::Dialogue, true),
        ScreenplayElementKind::Parenthetical
    );
}

#[test]
fn dictated_character_cues_and_action_labels_project_as_screenplay_elements() {
    let source = concat!(
        "FADE IN:\n",
        "INT. COFFEE SHOP - MORNING\n",
        "Rain taps the windows.\n",
        "BOB:\n\n",
        "Morning.\n\n",
        "ANA (quietly):\n\n",
        "Nothing good.\n\n",
        "[action] Bob sits.\n",
        "CUT TO:\n",
    );
    let screenplay = soyeht_writing::parse_screenplay(source).expect("dictated screenplay");
    let kinds: Vec<_> = screenplay
        .elements
        .iter()
        .map(|element| element.kind.clone())
        .collect();
    assert_eq!(
        kinds,
        [
            ScreenplayElementKind::Transition,
            ScreenplayElementKind::SceneHeading,
            ScreenplayElementKind::Action,
            ScreenplayElementKind::Character,
            ScreenplayElementKind::Dialogue,
            ScreenplayElementKind::Character,
            ScreenplayElementKind::Dialogue,
            ScreenplayElementKind::Action,
            ScreenplayElementKind::Transition,
        ]
    );
    assert_eq!(screenplay.elements[3].text, "BOB");
    assert_eq!(screenplay.elements[5].text, "ANA (quietly)");
    assert_eq!(screenplay.elements[7].text, "Bob sits.");
}

#[test]
fn forced_character_at_end_of_file_stays_a_character() {
    let screenplay = parse_screenplay(".INT. COFFEE SHOP - DAY\n\n@BOB").unwrap();
    assert_eq!(screenplay.scenes.len(), 1);
    assert_eq!(screenplay.scenes[0].heading, "INT. COFFEE SHOP - DAY");
    assert_eq!(
        screenplay
            .elements
            .iter()
            .map(|element| element.kind.clone())
            .collect::<Vec<_>>(),
        vec![
            ScreenplayElementKind::SceneHeading,
            ScreenplayElementKind::Character,
        ]
    );
}

#[test]
fn line_variants_keep_one_canonical_choice_and_survive_restore() {
    let mut variants = VariantSet::new(
        "line-4".to_owned(),
        4,
        "What time is it?".to_owned(),
        human("Writer"),
        "variant-1".to_owned(),
    )
    .unwrap();
    variants
        .add(WritingVariant {
            variant_id: "variant-2".to_owned(),
            text: "Do you know the time?".to_owned(),
            author: agent("Aria"),
        })
        .unwrap();
    assert_eq!(
        variants.select("variant-2").unwrap(),
        "Do you know the time?"
    );
    let stored = variants.public();
    assert_eq!(stored.selected_index, 1);
    assert_eq!(
        VariantSet::restore(stored).unwrap().selected(),
        "Do you know the time?"
    );
    assert_eq!(variants.remove("variant-2").unwrap(), "What time is it?");
    assert_eq!(
        variants.remove("variant-1"),
        Err(Error::CannotRemoveOnlyVariant)
    );
}

#[test]
fn line_variant_count_and_payload_are_bounded() {
    let mut variants = VariantSet::new(
        "line-1".to_owned(),
        1,
        "one".to_owned(),
        human("Writer"),
        "v0".to_owned(),
    )
    .unwrap();
    for index in 1..limits::WRITING_VARIANTS_PER_LINE {
        variants
            .add(WritingVariant {
                variant_id: format!("v{index}"),
                text: format!("take {index}"),
                author: agent("Aria"),
            })
            .unwrap();
    }
    assert_eq!(
        variants.add(WritingVariant {
            variant_id: "overflow".to_owned(),
            text: "one more".to_owned(),
            author: agent("Aria"),
        }),
        Err(Error::VariantLimit)
    );
    assert_eq!(
        VariantSet::new(
            "line-2".to_owned(),
            2,
            "x".repeat(limits::WRITING_VARIANT_BYTES + 1),
            human("Writer"),
            "large".to_owned(),
        ),
        Err(Error::VariantTooLarge)
    );
}

fn beat(id: &str, order: u32, scene: Option<&str>) -> BeatCard {
    BeatCard {
        beat_id: id.to_owned(),
        title: format!("Beat {id}"),
        body: "A bounded idea".to_owned(),
        category: BeatCategory::Story,
        order,
        scene_id: scene.map(str::to_owned),
    }
}

#[test]
fn beat_board_links_both_directions_reorders_and_survives_reload() {
    let scenes = vec!["scene-a".to_owned(), "scene-b".to_owned()];
    let mut board = BeatBoard::restore(Vec::new()).unwrap();
    board.put(beat("a", 0, Some("scene-a")), &scenes).unwrap();
    board.put(beat("b", 1, None), &scenes).unwrap();
    assert_eq!(board.cards()[0].scene_id.as_deref(), Some("scene-a"));
    board.move_to("b", 0).unwrap();
    assert_eq!(board.cards()[0].beat_id, "b");
    assert_eq!(board.cards()[1].order, 1);

    let restored = BeatBoard::restore(board.cards().to_vec()).unwrap();
    assert_eq!(restored.cards(), board.cards());
    assert_eq!(
        board.put(beat("outside", 2, Some("scene-missing")), &scenes),
        Err(Error::SceneNotFound)
    );
}

fn entry(path: &str, title: &str, modified_at: &str) -> SectionEntryInput {
    SectionEntryInput {
        path: path.to_owned(),
        title: title.to_owned(),
        file_id: None,
        modified_at: modified_at.to_owned(),
        byte_count: 42,
    }
}

#[test]
fn writing_sections_are_bounded_nested_and_never_mix_types() {
    let texts = section_entries(
        WritingSection::Texts,
        vec![
            entry(
                "Writing/Texts/notes/second.md",
                "Second",
                "2026-09-13T12:00:00Z",
            ),
            entry("Writing/Texts/first.md", "First", "2026-09-14T12:00:00Z"),
        ],
    )
    .unwrap();
    assert_eq!(texts[0].title, "First");
    assert_eq!(texts[1].path, "Writing/Texts/notes/second.md");
    assert_eq!(texts[0].byte_count, "42");

    assert_eq!(
        section_entries(
            WritingSection::Texts,
            vec![entry(
                "Writing/Presentations/deck.md",
                "Wrong section",
                "2026-09-14T12:00:00Z",
            )],
        ),
        Err(Error::InvalidSectionPath)
    );
    assert_eq!(
        section_entries(
            WritingSection::Screenplays,
            vec![entry(
                "Writing/Screenplays/../Texts/escape.fountain",
                "Escape",
                "2026-09-14T12:00:00Z",
            )],
        ),
        Err(Error::InvalidSectionPath)
    );
    let doc = |p| is_section_document(&WritingSection::Texts, p);
    assert!(doc("Writing/Texts/---.md"));
    assert!(!doc("Writing/Texts/assets/pic.png"));
    assert!(!doc("Writing/Texts/.DS_Store"));
}

#[test]
fn block_formats_handle_empty_blank_trailing_crlf_image_and_dot_prefix() {
    use WritingFormatKind as K;
    let f = |s, r, k, v| format_markdown(s, &r, k, v);
    let ok = |s, r, k, v| f(s, r, k, v).unwrap();
    assert_eq!(ok("", range(0, 0, 0, 0), K::Heading1, None), "# ");
    assert_eq!(ok("hi\n", range(1, 0, 1, 0), K::BulletList, None), "hi\n- ");
    assert_eq!(ok("a\n\nb", range(1, 0, 1, 0), K::Quote, None), "a\n> \nb");
    assert_eq!(
        ok("", range(0, 0, 0, 0), K::Image, Some("a.png")),
        "![](a.png)"
    );
    assert_eq!(
        f("a", range(0, 0, 0, 0), K::Bold, None),
        Err(Error::EmptySelection)
    );
    assert_eq!(
        ok("a\r\nb\nc\r\n", range(0, 0, 2, 1), K::BulletList, None),
        "- a\r\n- b\n- c\r\n"
    );
    assert_eq!(
        ok("a\r\n\r\nb\r\n", range(1, 0, 1, 0), K::Heading2, None),
        "a\r\n## \r\nb\r\n"
    );
    assert_eq!(
        ok("hi\r\n", range(0, 2, 0, 2), K::Image, Some("a.png")),
        "hi![](a.png)\r\n"
    );
    assert_eq!(
        hybrid_blocks(". foo", 9).unwrap()[0].kind,
        HybridBlockKind::Paragraph
    );
    assert_eq!(
        ok(". foo", range(0, 0, 0, 5), K::BulletList, None),
        "- . foo"
    );
    assert_eq!(
        ok("Hello\n", range(0, 0, 1, 0), K::NumberedList, None),
        "1. Hello\n"
    );
    assert_eq!(
        ok("Hello\n", range(0, 0, 1, 0), K::Heading1, None),
        "# Hello\n"
    );
    assert_eq!(
        ok("Hello\nWorld\n", range(0, 0, 1, 0), K::BulletList, None),
        "- Hello\nWorld\n"
    );
    assert_eq!(
        ok(
            "First\n\nSecond\n",
            range(0, 0, 3, 0),
            K::NumberedList,
            None
        ),
        "1. First\n\n2. Second\n"
    );
    assert_eq!(
        ok("First\n\nSecond", range(0, 0, 2, 6), K::Quote, None),
        "> First\n\n> Second"
    );
}

#[test]
fn slides_keep_fenced_code_blocks_intact() {
    let source = concat!(
        "# Real\n```md\n# Fake\n---\n\n\n![fake](fake.png)\n~~~\n```\n",
        "~~~~\n```\n~~~\n---\n~~~~\n![real](real.png)\n"
    );
    let slides = segment_slides(source).unwrap();
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].heading, "Real");
    assert_eq!(slides[0].image_paths, vec!["real.png"]);
}

#[test]
fn screenplay_ids_are_stable_and_character_centered_rules_hold() {
    let base = parse_screenplay("INT. HALL - DAY\n\nINT. HALL - DAY\n").unwrap();
    let shifted = parse_screenplay("\n\nINT. HALL - DAY\n\nINT. HALL - DAY\n").unwrap();
    assert_eq!(base.scenes[0].scene_id, shifted.scenes[0].scene_id);
    assert_eq!(base.scenes[1].scene_id, shifted.scenes[1].scene_id);
    assert_ne!(base.scenes[0].scene_id, base.scenes[1].scene_id);

    let src = "An action.\nJOHN\n123\n\n---\nnext\n@McCLANE\nYippee.\n\n>THE END<\nEnd.\n";
    let parsed = parse_screenplay(src).unwrap();
    let kinds: Vec<_> = parsed
        .elements
        .iter()
        .map(|el| (&el.text[..], el.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("An action.", ScreenplayElementKind::Action),
            ("JOHN", ScreenplayElementKind::Action),
            ("123", ScreenplayElementKind::Action),
            ("---", ScreenplayElementKind::Action),
            ("next", ScreenplayElementKind::Action),
            ("McCLANE", ScreenplayElementKind::Character),
            ("Yippee.", ScreenplayElementKind::Dialogue),
            (">THE END<", ScreenplayElementKind::Action),
            ("End.", ScreenplayElementKind::Action),
        ]
    );
    let unicode =
        parse_screenplay("Она выходит.\nСледом.\n\nÉé:\nNext.\n\nОНА\nДа.\n\nJOSÉ Nº 2\nOi.\n")
            .unwrap();
    let unicode_kinds: Vec<_> = unicode
        .elements
        .iter()
        .map(|el| (&el.text[..], el.kind.clone()))
        .collect();
    assert_eq!(
        unicode_kinds,
        vec![
            ("Она выходит.", ScreenplayElementKind::Action),
            ("Следом.", ScreenplayElementKind::Action),
            ("Éé:", ScreenplayElementKind::Action),
            ("Next.", ScreenplayElementKind::Action),
            ("ОНА", ScreenplayElementKind::Character),
            ("Да.", ScreenplayElementKind::Dialogue),
            ("JOSÉ Nº 2", ScreenplayElementKind::Character),
            ("Oi.", ScreenplayElementKind::Dialogue),
        ]
    );
}

#[test]
fn beat_board_keeps_orphaned_cards_and_variants_reject_cr() {
    let scenes = vec!["scene-a".to_owned()];
    let mut board = BeatBoard::restore(vec![beat("b1", 0, Some("scene-gone"))]).unwrap();
    assert_eq!(board.cards()[0].scene_id.as_deref(), Some("scene-gone"));
    assert_eq!(board.visible_cards(&scenes)[0].scene_id, None);
    board
        .put(beat("b1", 0, Some("scene-gone")), &scenes)
        .unwrap();
    assert_eq!(
        board.put(beat("b1", 0, Some("scene-other")), &scenes),
        Err(Error::SceneNotFound)
    );
    board.put(beat("b1", 0, None), &scenes).unwrap();
    board.delete("b1").unwrap();
    assert_eq!(
        VariantSet::new("line-1".into(), 1, "hi\r".into(), human("W"), "v1".into()),
        Err(Error::VariantTooLarge)
    );
    assert_eq!(
        VariantSet::new("line-1".into(), 1, " \t ".into(), human("W"), "v2".into()),
        Err(Error::VariantTooLarge)
    );
    let mut stored = VariantSet::new("line-1".into(), 1, "hi".into(), human("W"), "v1".into())
        .unwrap()
        .public();
    stored.alternates[0].text = " ".into();
    let mut opened = VariantSet::restore(stored.clone()).unwrap();
    stored.alternates[0].variant_id = "v2".into();
    assert_eq!(
        opened.add(stored.alternates.remove(0)),
        Err(Error::VariantTooLarge)
    );
}
