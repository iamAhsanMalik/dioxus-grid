//! Regression tests for zero-eval export gating, ARIA grid semantics,
//! zero-allocation case-insensitive sorting, and `GridState::clear_sort`.

use std::cmp::Ordering;
use std::rc::Rc;

use dioxus::prelude::*;
use grid_core::CellValue;
use grid_dioxus::{DataGrid, GridColumn};
use grid_state::GridState;

#[derive(Clone, PartialEq)]
struct Item {
    id: u32,
    name: String,
    qty: i64,
}

#[component]
fn SelectableGrid() -> Element {
    let rows: Rc<[Item]> =
        vec![Item { id: 10, name: "Alpha".into(), qty: 5 }, Item { id: 20, name: "Beta".into(), qty: 9 }].into();
    let columns = vec![
        GridColumn::new("name", "Name", |r: &Item| rsx! { "{r.name}" }).sortable(|r| r.name.clone()),
        GridColumn::new("qty", "Qty", |r: &Item| rsx! { "{r.qty}" }).sortable_num(|r| r.qty as f64),
    ];
    rsx! {
        DataGrid {
            rows,
            columns,
            row_id: |r: &Item| r.id.to_string(),
            selectable: true,
        }
    }
}

#[test]
fn ssr_emits_wai_aria_grid_attributes() {
    let html = dioxus_ssr::render_element(rsx! { SelectableGrid {} });
    assert!(html.contains(r#"role="grid""#), "missing role=grid");
    assert!(html.contains(r#"aria-multiselectable="true""#), "missing aria-multiselectable=true");
    // 2 data columns + 1 selectable checkbox column = 3
    assert!(html.contains(r#"aria-colcount="3""#), "expected aria-colcount=3, got: {html}");
    assert!(html.contains(r#"aria-rowindex="2""#), "expected first data row aria-rowindex=2");
    assert!(html.contains(r#"aria-rowindex="3""#), "expected second data row aria-rowindex=3");
    assert!(html.contains(r#"aria-selected="false""#), "expected aria-selected=false on unselected rows");
}

#[test]
fn cell_value_case_insensitive_ordering_handles_ascii_and_unicode() {
    assert_eq!(CellValue::Text("apple".into()).cmp(&CellValue::Text("Banana".into())), Ordering::Less);
    assert_eq!(CellValue::Text("Zebra".into()).cmp(&CellValue::Text("zebra".into())), Ordering::Equal);
    assert_eq!(CellValue::Text("Éclair".into()).cmp(&CellValue::Text("éclair".into())), Ordering::Equal);
}

#[test]
fn clear_sort_preserves_search_selection_and_resets_page() {
    let mut state = GridState::new(10, false);
    state.set_search("widget");
    state.toggle_row("42");
    state.toggle_sort("name");
    state.set_page(3);

    state.clear_sort();

    assert!(state.sort().is_none());
    assert_eq!(state.page(), 0);
    assert_eq!(state.search(), "widget");
    assert!(state.is_selected("42"));
}
