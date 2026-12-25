use crossterm::event::KeyModifiers;

use super::*;
use crate::tui::tests::{test_app, unstyled};

fn mouse(kind: MouseEventKind, row: u16, column: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn press(row: u16, column: u16) -> MouseEvent {
    mouse(MouseEventKind::Down(MouseButton::Left), row, column)
}

fn drag(row: u16, column: u16) -> MouseEvent {
    mouse(MouseEventKind::Drag(MouseButton::Left), row, column)
}

fn app_with_rows(rows: usize, view: usize) -> App {
    let mut app = test_app();
    app.fullscreen = true;
    app.view_rows = view;
    (0..rows).for_each(|n| app.history.push(Line::Row(format!("row {n}"))));
    app
}

fn app_with_prompt(text: &str) -> App {
    let mut app = app_with_rows(30, 10);
    app.editor.insert(text);
    app.editor.render("❯ ", 12, &|_| false, "");
    app.input_rows = InputRows {
        top: 12,
        first: 0,
        count: 3,
        indent: 2,
        total: 3,
    };
    app
}

#[test]
fn a_drag_in_the_prompt_selects_its_text_and_release_copies_it() {
    let mut app = app_with_prompt("fix the slug_test now");
    app.on_mouse(press(12, 6));
    app.on_mouse(drag(13, 6));
    assert_eq!(app.release().as_deref(), Some("the slug"));
    assert_eq!(
        app.editor.selected_text(),
        Some("the slug"),
        "it stays selected"
    );
    assert!(app.selection.is_none(), "the conversation has none");

    app.on_mouse(press(12, 2));
    app.on_mouse(drag(5, 40));
    assert_eq!(
        app.release().as_deref(),
        Some("fix the "),
        "a drag out of the prompt stays on its rows"
    );
}

fn layout_prompt(app: &mut App) -> Vec<String> {
    let (rows, _, _) = app.live();
    let cut = rows.len().saturating_sub(app.height);
    let above = app.height - (rows.len() - cut);
    app.view_rows = above;
    app.input_rows = app.input_rows.placed(above, cut);
    app.todo_rows = app
        .todo_rows
        .and_then(|(first, last)| Some((first.saturating_sub(cut), last.checked_sub(cut)?)))
        .map(|(first, last)| (above + first, above + last));

    let mut screen = vec![String::new(); above];
    screen.extend(rows.into_iter().skip(cut));
    screen
}

#[test]
fn double_clicking_todos_expands_and_collapses_the_list() {
    let mut app = app_with_rows(0, 0);
    app.todos = (0..12)
        .map(|n| Todo {
            content: format!("task {n}"),
            status: "pending".into(),
        })
        .collect();
    let rows = layout_prompt(&mut app);
    let more = app.todo_rows.expect("the extra tasks fold").1 as u16;
    assert!(
        text::plain(&rows[more as usize]).contains("4 more · double-click expands"),
        "the press row is the row on screen: {}",
        text::plain(&rows[more as usize])
    );

    app.on_mouse(press(more, 4));
    assert!(!app.todos_expanded, "one click does not expand");
    app.on_mouse(press(more, 4));
    assert!(app.todos_expanded);

    let rows = layout_prompt(&mut app);
    let shown = rows
        .iter()
        .map(|row| text::plain(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("task 11"), "{shown}");
    assert!(shown.contains("double-click collapses"), "{shown}");
    assert!(!shown.contains("4 more"), "{shown}");

    let (header, task) = app.todo_rows.expect("the expanded list is drawn");
    app.on_mouse(press(header as u16, 4));
    app.on_mouse(press(task as u16, 4));
    assert!(
        app.todos_expanded,
        "presses on different rows are not a double-click"
    );
    app.on_mouse(press(task as u16, 4));
    assert!(!app.todos_expanded);

    let rows = layout_prompt(&mut app);
    let shown = rows
        .iter()
        .map(|row| text::plain(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!shown.contains("task 11"), "{shown}");
    assert!(shown.contains("4 more"), "{shown}");
}

#[test]
fn a_shrunk_todo_list_keeps_its_more_row_as_the_double_click_target() {
    let mut app = app_with_rows(0, 0);
    app.height = 14;
    app.todos = (0..12)
        .map(|n| Todo {
            content: format!("task {n}"),
            status: "pending".into(),
        })
        .collect();
    let rows = layout_prompt(&mut app);
    let (header, last) = app.todo_rows.expect("the shrunk list is drawn");
    assert!(
        text::plain(&rows[last]).contains("more · double-click expands"),
        "the last row stays the more row: {}",
        text::plain(&rows[last])
    );

    app.on_mouse(press((header + 1) as u16, 4));
    app.on_mouse(press((header + 1) as u16, 4));
    assert!(!app.todos_expanded, "a task row is not the target");
    app.on_mouse(press(last as u16, 4));
    app.on_mouse(press(last as u16, 4));
    assert!(app.todos_expanded);

    let rows = layout_prompt(&mut app);
    let shown = rows
        .iter()
        .map(|row| text::plain(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("double-click collapses"), "{shown}");
    assert!(shown.contains("… "), "the cut tail is marked: {shown}");
    assert!(!shown.contains("task 11"), "{shown}");
}

#[test]
fn a_shorter_todo_list_drops_the_expanded_flag() {
    let mut app = app_with_rows(0, 0);
    let todos = |n: usize| {
        (0..n)
            .map(|i| Todo {
                content: format!("task {i}"),
                status: "pending".into(),
            })
            .collect::<Vec<_>>()
    };
    app.on_agent(Event::Todos(todos(12)));
    app.todos_expanded = true;
    app.on_agent(Event::Todos(todos(5)));
    assert!(!app.todos_expanded);
}

#[test]
fn dragging_across_a_long_prompt_keeps_the_view_and_pointer_mapping_stable() {
    let mut app = app_with_rows(30, 10);
    app.editor.insert(
        &(0..15)
            .map(|n| format!("line{n:02}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 5);
    let top = app.input_rows.top as u16;
    app.on_mouse(press(top + 5, 2));
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 5);
    app.on_mouse(drag(top + 2, 4));
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 5);
    app.on_mouse(drag(top + 7, 4));
    layout_prompt(&mut app);
    assert_eq!(app.editor.selected_text(), Some("line10\nline11\nli"));
    assert_eq!(app.input_rows.top as u16, top);
    assert_eq!(app.input_first, 5);
}

#[test]
fn prompt_drag_scrolls_at_both_edges_and_keeps_its_anchor() {
    let mut app = app_with_rows(30, 10);
    app.editor.insert(
        &(0..25)
            .map(|n| format!("line{n:02}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    layout_prompt(&mut app);
    let top = app.input_rows.top as u16;
    app.on_mouse(press(top + 5, 4));
    app.on_mouse(drag(top, 4));
    for _ in 0..15 {
        assert!(app.edge_scrolling());
        app.edge_scroll();
        layout_prompt(&mut app);
    }
    assert_eq!(app.input_first, 0);
    assert!(!app.edge_scrolling());
    assert_eq!(
        app.editor.selected_text(),
        Some(
            format!(
                "{}li",
                &(0..20).map(|n| format!("line{n:02}\n")).collect::<String>()[2..]
            )
            .as_str()
        )
    );
    app.on_mouse(drag(top + 9, 4));
    for _ in 0..15 {
        assert!(app.edge_scrolling());
        app.edge_scroll();
        layout_prompt(&mut app);
    }
    assert_eq!(app.input_first, 15);
    assert!(!app.edge_scrolling());
    assert_eq!(
        app.release().as_deref(),
        Some("ne20\nline21\nline22\nline23\nli")
    );
    assert!(!app.edge_scrolling());
}

#[test]
fn prompt_edge_scroll_stops_in_the_middle_and_when_no_rows_are_visible() {
    let mut app = app_with_rows(30, 10);
    app.editor.insert(&"row\n".repeat(20));
    layout_prompt(&mut app);
    let top = app.input_rows.top as u16;
    app.on_mouse(press(top + 4, 2));
    app.on_mouse(drag(top, 2));
    assert!(app.edge_scrolling());
    app.on_mouse(drag(top + 3, 2));
    assert!(!app.edge_scrolling());
    app.input_rows.count = 0;
    assert_eq!(app.input_rows.at(top as usize, 2), None);
    assert!(!app.edge_scrolling());
}

#[test]
fn prompt_view_follows_the_cursor_only_when_needed_and_clamps_after_edits_and_resize() {
    let mut app = app_with_rows(30, 10);
    app.editor.insert(
        &(0..15)
            .map(|n| format!("line{n:02}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    layout_prompt(&mut app);
    app.editor.press(0);
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 0);
    app.editor.press(app.editor.point(10, 0));
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 1);
    app.editor.insert("x");
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 1);
    app.resize(20, 24);
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 1);
    app.editor.press(0);
    app.editor.insert(&"long ".repeat(20));
    layout_prompt(&mut app);
    assert!(app.input_first <= app.editor.render("❯ ", 20, &|_| false, "").1);
    app.editor.select_all();
    app.editor.insert("short");
    layout_prompt(&mut app);
    assert_eq!(app.input_first, 0);
}

#[test]
fn double_and_triple_clicks_in_the_prompt_take_a_word_and_a_row() {
    let mut app = app_with_prompt("fix the slug_test now");
    (0..2).for_each(|_| app.on_mouse(press(13, 4)));
    assert_eq!(app.release().as_deref(), Some("slug_test"));
    app.on_mouse(press(13, 4));
    assert_eq!(app.release().as_deref(), Some("slug_test "));
    app.on_mouse(press(12, 3));
    assert_eq!(app.release(), None, "a press elsewhere starts over");
    assert_eq!(app.editor.before_cursor(), "f", "and puts the cursor down");
}

#[test]
fn one_selection_at_a_time() {
    let mut app = app_with_prompt("fix the slug_test now");
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(4, 3));
    app.on_mouse(press(12, 2));
    app.on_mouse(drag(12, 5));
    assert!(app.selection.is_none());
    assert_eq!(app.release().as_deref(), Some("fix"));
    app.on_mouse(press(2, 0));
    assert_eq!(app.editor.selection(), None);
}

#[test]
fn the_prompt_rows_move_with_the_rows_above_and_the_rows_cut() {
    let rows = InputRows {
        top: 3,
        first: 0,
        count: 4,
        indent: 2,
        total: 4,
    };
    let placed = rows.placed(10, 0);
    assert_eq!((placed.top, placed.first, placed.count), (13, 0, 4));
    let placed = rows.placed(10, 5);
    assert_eq!((placed.top, placed.first, placed.count), (10, 2, 2));
}

#[test]
fn highlight_reverses_exactly_the_selected_columns() {
    assert_eq!(highlight("abcdef", 2, 4), "ab\x1b[7mcde\x1b[27mf");
    assert_eq!(highlight("abc", 0, usize::MAX), "\x1b[7mabc\x1b[27m");
}

#[test]
fn highlight_keeps_the_reverse_video_across_a_reset_inside_the_range() {
    assert_eq!(
        highlight("\x1b[1mab\x1b[0mcd", 1, 2),
        "\x1b[1ma\x1b[7mb\x1b[0m\x1b[7mc\x1b[27md"
    );
}

#[test]
fn a_wide_character_is_selected_whole_by_either_of_its_columns() {
    assert_eq!(highlight("中文ab", 1, 2), "\x1b[7m中文\x1b[27mab");
    assert_eq!(columns_text("中文ab", 1, 1), "中");
    assert_eq!(columns_text("中文ab", 3, 4), "文a");
}

#[test]
fn columns_text_leaves_out_every_escape_sequence() {
    assert_eq!(columns_text("\x1b[1mhello\x1b[0m world", 0, 6), "hello w");
}

#[test]
fn the_columns_of_a_selection_run_from_its_first_point_to_its_last_either_way() {
    let forward = Selection {
        anchor: (1, 2),
        head: (3, 5),
        epoch: 0,
    };
    let backward = Selection {
        anchor: (3, 5),
        head: (1, 2),
        epoch: 0,
    };
    for selection in [forward, backward] {
        assert_eq!(selection.columns_on(0), None);
        assert_eq!(selection.columns_on(1), Some((2, usize::MAX)));
        assert_eq!(selection.columns_on(2), Some((0, usize::MAX)));
        assert_eq!(selection.columns_on(3), Some((0, 5)));
        assert_eq!(selection.columns_on(4), None);
    }
    assert!(Selection::at((1, 1), 0).is_empty());
}

#[test]
fn a_double_click_selects_the_word_under_it_and_release_copies_it() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 1));
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 2, 1));
    assert!(app.selection.is_none(), "a single press selects nothing");
    app.on_mouse(press(2, 1));
    assert_eq!(app.release().as_deref(), Some("row"));
    assert!(
        app.selection.is_some(),
        "the word stays selected after the copy"
    );
}

#[test]
fn a_second_press_too_late_or_elsewhere_starts_an_empty_selection() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 1));
    app.pressed.as_mut().unwrap().1 -= DOUBLE_CLICK + Duration::from_millis(1);
    app.on_mouse(press(2, 1));
    assert_eq!(app.release(), None);

    app.on_mouse(press(2, 1));
    app.pressed = Some((Spot::View((24, 1)), Instant::now(), 1));
    app.on_mouse(press(2, 1));
    assert_eq!(
        app.release(),
        None,
        "a press on another point is not a double-click"
    );
}

#[test]
fn a_triple_click_selects_the_whole_row() {
    let mut app = app_with_rows(30, 10);
    (0..3).for_each(|_| app.on_mouse(press(2, 1)));
    assert_eq!(app.release().as_deref(), Some("row 22"));

    app.on_mouse(press(2, 1));
    assert_eq!(
        app.release().as_deref(),
        Some("row 22"),
        "a fourth press keeps the row"
    );
    assert!(app.selection.is_some());
}

#[test]
fn a_word_is_letters_digits_and_underscores_and_any_other_character_alone() {
    assert_eq!(word_on("hello world_2!", 1), Some((0, 4)));
    assert_eq!(word_on("hello world_2!", 8), Some((6, 12)));
    assert_eq!(word_on("hello world_2!", 13), Some((13, 13)));
    assert_eq!(word_on("hello world", 5), None);
    assert_eq!(word_on("hello world", 40), None);
    assert_eq!(word_on("\x1b[1m中文\x1b[0m ab", 2), Some((0, 3)));
}

#[test]
fn a_drag_selects_the_rows_it_passes_and_release_copies_them() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(4, 3));
    assert_eq!(app.release().as_deref(), Some("row 22\nrow 23\nrow"));
    assert!(
        app.selection.is_some(),
        "the selection stays on screen after the copy"
    );
    assert!(app.drag.is_none());
}

#[test]
fn a_press_and_release_without_a_move_select_and_copy_nothing() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    assert_eq!(app.release(), None);
    assert!(app.selection.is_none());
}

#[test]
fn a_press_in_the_live_area_only_ends_the_selection() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(4, 3));
    app.on_mouse(press(12, 0));
    assert!(app.selection.is_none() && app.drag.is_none());
}

#[test]
fn the_wheel_scrolls_and_the_drag_follows_the_pointer_into_the_rows_it_now_shows() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(4, 3));
    app.on_mouse(mouse(MouseEventKind::ScrollUp, 4, 3));
    assert_eq!(app.history.span(10), (17, 27));
    assert_eq!(app.selection.as_ref().map(|s| s.head), Some((21, 3)));
    assert_eq!(
        app.selection.as_ref().map(|s| s.anchor),
        Some((22, 0)),
        "the press stays on its row"
    );
}

#[test]
fn a_drag_held_at_an_edge_scrolls_the_view_on_its_own() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(0, 5));
    assert!(app.edge_scrolling());
    app.edge_scroll();
    assert_eq!(app.history.span(10), (19, 29));
    assert_eq!(app.selection.as_ref().map(|s| s.head), Some((19, 5)));

    app.on_mouse(drag(9, 0));
    assert_eq!(app.edge_rows(), 1, "the last row scrolls down");
    app.on_mouse(drag(5, 0));
    assert!(!app.edge_scrolling(), "the middle does not");
    app.on_mouse(drag(12, 0));
    assert_eq!(app.edge_rows(), 1, "below the view scrolls down too");
}

#[test]
fn a_relayout_drops_the_selection_it_was_made_on() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(4, 3));
    app.history.set_width(40);
    app.on_mouse(drag(5, 3));
    assert!(app.selection.is_none() && app.drag.is_none());
}

#[test]
fn the_selected_rows_are_painted_in_reverse_video() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 1));
    app.on_mouse(drag(3, 2));
    let lines = app.view_lines(10);
    assert_eq!(lines.len(), 10);
    assert!(!lines[1].contains(REVERSE));
    assert_eq!(lines[2], "r\x1b[7mow 22\x1b[27m");
    assert_eq!(lines[3], "\x1b[7mrow\x1b[27m 23");
    assert!(!lines[4].contains(REVERSE));
}

#[test]
fn a_key_press_ends_the_selection() {
    let mut app = app_with_rows(30, 10);
    app.on_mouse(press(2, 0));
    app.on_mouse(drag(4, 3));
    app.clear_selection();
    assert!(app.selection.is_none() && app.drag.is_none());
}

fn plain_rows(app: &App) -> Vec<String> {
    app.history
        .all_rows()
        .iter()
        .map(|row| unstyled(row))
        .collect()
}

fn bottom_of(app: &App) -> usize {
    plain_rows(app)
        .iter()
        .position(|row| row.contains('╰'))
        .expect("the block has a bottom row")
}

fn footer(app: &App) -> String {
    plain_rows(app)[bottom_of(app)].clone()
}

fn body_rows(app: &App) -> usize {
    plain_rows(app)
        .iter()
        .filter(|row| row.starts_with('│'))
        .count()
}

fn long_advice() -> String {
    (1..=9)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn roomy(app: &mut App) {
    app.view_rows = plain_rows(app).len() + 4;
}

#[test]
fn a_long_advice_block_folds_and_a_press_on_its_last_row_expands_and_folds_it() {
    let mut app = test_app();
    app.fullscreen = true;
    app.advice_block(
        "strong",
        "Review",
        &long_advice(),
        Some(Duration::from_secs(11)),
    );
    let folded = plain_rows(&app);
    assert!(
        folded[1].contains("◆ Advisor · strong") && folded[1].contains("── Review"),
        "{folded:?}"
    );
    assert!(footer(&app).contains("▸ 展开剩余 4 行"), "{folded:?}");
    assert!(footer(&app).contains("11.0s"), "{folded:?}");
    assert_eq!(body_rows(&app), 5, "{folded:?}");
    assert!(
        !folded.iter().any(|row| row.contains("line 9")),
        "{folded:?}"
    );
    roomy(&mut app);
    app.on_mouse(press(bottom_of(&app) as u16, 4));
    assert!(plain_rows(&app).iter().any(|row| row.contains("line 9")));
    assert!(footer(&app).contains("▾ 收起"));
    roomy(&mut app);
    app.on_mouse(press(bottom_of(&app) as u16, 4));
    assert!(footer(&app).contains("▸ 展开剩余 4 行"));
    assert_eq!(body_rows(&app), 5);
}

#[test]
fn one_long_line_folds_by_the_rows_it_takes_on_screen() {
    let mut app = test_app();
    app.fullscreen = true;
    app.history.set_width(60);
    app.advice_block("strong", "Review", &"word ".repeat(80), None);
    assert_eq!(body_rows(&app), 5, "{:?}", plain_rows(&app));
    assert!(
        footer(&app).contains("▸ 展开剩余"),
        "{:?}",
        plain_rows(&app)
    );
    roomy(&mut app);
    app.on_mouse(press(bottom_of(&app) as u16, 4));
    assert!(body_rows(&app) > 5, "{:?}", plain_rows(&app));
}

#[test]
fn a_short_advice_shows_whole_and_no_row_of_it_toggles() {
    let mut app = test_app();
    app.fullscreen = true;
    app.advice_block("strong", "Plan", "one\ntwo", None);
    let rows = plain_rows(&app);
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert!(
        rows[2].contains("one") && rows[3].contains("two"),
        "{rows:?}"
    );
    assert!(!footer(&app).contains("展开"), "{rows:?}");
    roomy(&mut app);
    for row in [2, 4] {
        app.on_mouse(press(row, 4));
        assert_eq!(
            plain_rows(&app).len(),
            5,
            "a press on row {row} changes nothing"
        );
    }
}

#[test]
fn a_press_after_scrolling_back_hits_the_block_under_it() {
    let mut app = test_app();
    app.fullscreen = true;
    app.advice_block("strong", "Review", &long_advice(), None);
    (0..10).for_each(|n| app.history.push(Line::Row(format!("row {n}"))));
    app.view_rows = 8;
    app.history.scroll_up(4, 8);
    let (first, _) = app.history.span(8);
    let row = bottom_of(&app) - first;
    app.on_mouse(press(row as u16, 4));
    assert!(footer(&app).contains("▾ 收起"), "{:?}", plain_rows(&app));
}

#[test]
fn a_press_on_a_row_past_the_conversation_toggles_nothing() {
    let mut app = test_app();
    app.fullscreen = true;
    app.advice_block("strong", "Review", &long_advice(), None);
    let rows = plain_rows(&app).len();
    app.view_rows = rows + 6;
    app.on_mouse(press((rows + 3) as u16, 4));
    assert!(footer(&app).contains("▸ 展开剩余 4 行"));
}

#[test]
fn resizing_keeps_the_fold_and_measures_the_block_again() {
    let mut app = test_app();
    app.fullscreen = true;
    app.advice_block("strong", "Review", &"word ".repeat(80), None);
    roomy(&mut app);
    app.on_mouse(press(bottom_of(&app) as u16, 4));
    let wide = body_rows(&app);
    assert!(footer(&app).contains("▾ 收起"));
    app.history.set_width(40);
    assert!(footer(&app).contains("▾ 收起"), "{:?}", plain_rows(&app));
    assert!(body_rows(&app) > wide, "{:?}", plain_rows(&app));
    assert!(
        plain_rows(&app)
            .iter()
            .all(|row| crate::tui::text::width(row) <= 40),
        "{:?}",
        plain_rows(&app)
    );
    roomy(&mut app);
    app.on_mouse(press(bottom_of(&app) as u16, 4));
    assert!(footer(&app).contains("▸ 展开剩余"));
}
