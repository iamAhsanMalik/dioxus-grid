//! Compile-check for the example in the README, so the docs cannot drift from the
//! real API.
use std::rc::Rc;

use dioxus::prelude::*;
use grid_dioxus::{use_data_grid, Aggregate, DataGrid, FilterOp, GridColumn, HeadlessGridConfig};

#[derive(Clone, PartialEq)]
struct Row {
    id: u32,
    name: String,
    qty: i64,
}

fn search_text(r: &Row) -> String {
    r.name.clone()
}

#[component]
#[allow(dead_code)]
fn Demo() -> Element {
    let rows: Rc<[Row]> = vec![Row { id: 1, name: "Widget".into(), qty: 12 }].into();
    let columns = vec![
        GridColumn::new("name", "Name", |r: &Row| rsx! { "{r.name}" }).sortable(|r| r.name.clone()),
        GridColumn::new("qty", "Qty", |r: &Row| rsx! { "{r.qty}" }).sortable_num(|r| r.qty as f64),
    ];
    rsx! {
        DataGrid {
            rows,
            columns,
            row_id: |r: &Row| r.id.to_string(),
            search_text: Some(search_text as fn(&Row) -> String),
            selectable: true,
        }
    }
}

#[component]
#[allow(dead_code)]
fn CustomLayoutAndHeadlessDemo() -> Element {
    let rows: Rc<[Row]> = vec![Row { id: 1, name: "Widget".into(), qty: 12 }].into();
    let mut ctrl = use_data_grid(
        HeadlessGridConfig::new(rows.clone(), |r: &Row| r.id.to_string())
            .search_text(search_text)
            .sort_key("name", |r: &Row| r.name.clone())
            .sort_num("qty", |r: &Row| r.qty as f64)
            .aggregate("qty", Aggregate::Sum)
            .page_size(25),
    );
    let columns = vec![
        GridColumn::new("name", "Name", |r: &Row| rsx! { "{r.name}" }).sortable(|r| r.name.clone()),
        GridColumn::new("qty", "Qty", |r: &Row| rsx! { "{r.qty}" }).sortable_num(|r| r.qty as f64),
    ];
    let visible = ctrl.page_rows();
    let _query = ctrl.current_query();
    let _csv = ctrl.export_csv(&[("Name", |r: &Row| r.name.clone())]);
    rsx! {
        div {
            button {
                onclick: move |_| {
                    ctrl.toggle_multi_sort("name");
                    ctrl.set_filter("qty", FilterOp::GreaterThan, "0");
                },
                "Sort ({visible.len()})"
            }
            DataGrid {
                class: "adoreka-custom-grid",
                rows,
                columns,
                row_id: |r: &Row| r.id.to_string(),
                empty: Some(rsx! { div { "Custom empty layout" } }),
                loading_slot: Some(rsx! { div { "Custom skeleton" } }),
                footer: Some(rsx! { div { "Custom pagination footer" } }),
            }
        }
    }
}

#[test]
fn readme_example_compiles() {}

#[test]
fn static_ssr_renders_data_grid_and_headless_layout_to_html() {
    let html_default = dioxus_ssr::render_element(rsx! { Demo {} });
    assert!(html_default.contains("dxg-root"), "expected .dxg-root in SSR HTML");
    assert!(html_default.contains("Widget"), "expected row content in SSR HTML");
    assert!(html_default.contains("12"), "expected numeric cell in SSR HTML");
    assert!(!html_default.contains("<script"), "static SSR must ship Zero-JS");

    let html_custom = dioxus_ssr::render_element(rsx! { CustomLayoutAndHeadlessDemo {} });
    assert!(html_custom.contains("adoreka-custom-grid"), "expected custom class in SSR HTML");
    assert!(html_custom.contains("Custom pagination footer"), "expected custom footer slot in SSR HTML");
    assert!(html_custom.contains("Sort (1)"), "expected headless controller row count in SSR HTML");
}
