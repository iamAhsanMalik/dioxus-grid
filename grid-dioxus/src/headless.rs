//! Pure headless DataGrid controller hook (`use_data_grid`) for 100% custom
//! consumer-owned layouts (Kanban boards, POS item grids, split-panes, custom
//! cards, or bespoke tables) without any `.dxg-*` DOM wrapper.
//!
//! Powered by `grid_core::ColumnDef`, `grid_state::GridState`, and
//! `grid_plugin_api::{LocalProvider, FilterModel, MultiSort, Aggregate}`.

use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use grid_core::ColumnDef;
use grid_plugin_api::{
    AggValue, Aggregate, DataProvider, Filter, FilterModel, FilterOp, GridPage, GridQuery, LocalProvider, MultiSort,
    Sort,
};
use grid_state::{GridState, ViewMode};

/// String sort projection function for a column in [`HeadlessGridConfig`].
pub type SortKeyFn<T> = fn(&T) -> String;

/// Numeric sort projection function for a column in [`HeadlessGridConfig`].
pub type SortNumFn<T> = fn(&T) -> f64;

/// Configuration for [`use_data_grid`].
#[derive(Clone, PartialEq)]
pub struct HeadlessGridConfig<T: Clone + PartialEq + 'static> {
    pub rows: Rc<[T]>,
    pub row_id: fn(&T) -> String,
    pub search_text: Option<fn(&T) -> String>,
    pub sort_keys: Vec<(&'static str, SortKeyFn<T>)>,
    pub sort_nums: Vec<(&'static str, SortNumFn<T>)>,
    pub aggregates: Vec<(&'static str, Aggregate)>,
    pub page_size: usize,
    pub initial_view: ViewMode,
    /// Optional server-fetched page; when `Some`, [`DataGridController::page_rows`]
    /// and totals reflect this remote page instead of querying `rows` locally.
    pub remote_page: Option<GridPage<T>>,
}

impl<T: Clone + PartialEq + 'static> HeadlessGridConfig<T> {
    pub fn new(rows: Rc<[T]>, row_id: fn(&T) -> String) -> Self {
        Self {
            rows,
            row_id,
            search_text: None,
            sort_keys: Vec::new(),
            sort_nums: Vec::new(),
            aggregates: Vec::new(),
            page_size: 10,
            initial_view: ViewMode::List,
            remote_page: None,
        }
    }

    pub fn search_text(mut self, f: fn(&T) -> String) -> Self {
        self.search_text = Some(f);
        self
    }

    pub fn sort_key(mut self, key: &'static str, f: fn(&T) -> String) -> Self {
        self.sort_keys.push((key, f));
        self
    }

    pub fn sort_num(mut self, key: &'static str, f: fn(&T) -> f64) -> Self {
        self.sort_nums.push((key, f));
        self
    }

    pub fn aggregate(mut self, key: &'static str, agg: Aggregate) -> Self {
        self.aggregates.push((key, agg));
        self
    }

    pub fn page_size(mut self, size: usize) -> Self {
        self.page_size = size.max(1);
        self
    }

    pub fn initial_view(mut self, view: ViewMode) -> Self {
        self.initial_view = view;
        self
    }

    pub fn remote_page(mut self, page: Option<GridPage<T>>) -> Self {
        self.remote_page = page;
        self
    }
}

/// Reactive headless grid controller returned by [`use_data_grid`].
///
/// Gives the caller full ownership of DOM tags and layout while delegating
/// search, column filters, multi-sort, aggregates, grouping, pagination,
/// selection, CSV export, and view-mode state to `grid-core` and `grid-state`.
#[derive(Clone, Copy)]
pub struct DataGridController<T: Clone + PartialEq + 'static> {
    state: Signal<GridState>,
    filters: Signal<HashMap<&'static str, (FilterOp, String)>>,
    extra_sorts: Signal<Vec<(&'static str, bool)>>,
    group_by: Signal<Option<&'static str>>,
    rows_sig: Signal<Rc<[T]>>,
    search_text: Option<fn(&T) -> String>,
    sort_keys: Signal<Vec<(&'static str, SortKeyFn<T>)>>,
    sort_nums: Signal<Vec<(&'static str, SortNumFn<T>)>>,
    aggregates_cfg: Signal<Vec<(&'static str, Aggregate)>>,
    page_memo: Memo<GridPage<T>>,
}

impl<T: Clone + PartialEq + 'static> DataGridController<T> {
    /// Visible rows for the current page (after search, filters, sort, and pagination).
    pub fn page_rows(&self) -> Vec<T> {
        self.page_memo.read().rows.clone()
    }

    /// Total matching rows across all pages.
    pub fn total(&self) -> usize {
        self.page_memo.read().total
    }

    /// Zero-based current page index.
    pub fn page(&self) -> usize {
        self.state.read().page()
    }

    pub fn page_size(&self) -> usize {
        self.state.read().page_size()
    }

    pub fn page_count(&self) -> usize {
        self.page_memo.read().page_count
    }

    /// Footer aggregate results computed over the filtered dataset.
    pub fn aggregates(&self) -> Vec<(String, AggValue)> {
        self.page_memo.read().aggregates.clone()
    }

    /// Lookup a single column's aggregate result by key.
    pub fn aggregate_for(&self, key: &str) -> Option<AggValue> {
        self.page_memo.read().aggregates.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
    }

    pub fn search(&self) -> String {
        self.state.read().search().to_string()
    }

    pub fn set_search(&mut self, query: impl Into<String>) {
        self.state.write().set_search(query);
    }

    pub fn sort_dir_for(&self, key: &str) -> Option<bool> {
        self.state
            .read()
            .sort_dir_for(key)
            .or_else(|| self.extra_sorts.read().iter().find(|(k, _)| *k == key).map(|(_, asc)| *asc))
    }

    pub fn extra_sorts(&self) -> Vec<(&'static str, bool)> {
        self.extra_sorts.read().clone()
    }

    pub fn toggle_sort(&mut self, col: &'static str) {
        self.state.write().toggle_sort(col);
        self.extra_sorts.write().clear();
    }

    /// Shift-click style multi-sort: if primary sort is unset, sets primary sort;
    /// otherwise appends/cycles/removes `col` in the secondary sort chain.
    pub fn toggle_multi_sort(&mut self, col: &'static str) {
        let primary_matches = self.state.read().sort().is_some_and(|s| s.key() == col);
        if self.state.read().sort().is_none() || primary_matches {
            self.state.write().toggle_sort(col);
            return;
        }
        let mut xs = self.extra_sorts.write();
        match xs.iter().position(|(k, _)| *k == col) {
            Some(i) if xs[i].1 => xs[i].1 = false,
            Some(i) => {
                xs.remove(i);
            }
            None => xs.push((col, true)),
        }
        self.state.write().set_page(0);
    }

    pub fn clear_sorts(&mut self) {
        if let Some(s) = self.state.read().sort() {
            let k = s.key().to_string();
            let _ = k;
        }
        let page_size = self.state.read().page_size();
        let view = self.state.read().view();
        let search = self.state.read().search().to_string();
        let selected = self.state.read().selected_ids();
        let mut fresh = GridState::new(page_size, view.is_card());
        if !search.is_empty() {
            fresh.set_search(search);
        }
        for id in selected {
            fresh.toggle_row(&id);
        }
        self.state.set(fresh);
        self.extra_sorts.write().clear();
    }

    pub fn set_filter(&mut self, col: &'static str, op: FilterOp, value: impl Into<String>) {
        let val = value.into();
        let valueless = matches!(op, FilterOp::IsEmpty | FilterOp::IsNotEmpty);
        if !valueless && val.trim().is_empty() {
            self.filters.write().remove(col);
        } else {
            self.filters.write().insert(col, (op, val));
        }
        self.state.write().set_page(0);
    }

    pub fn clear_filter(&mut self, col: &'static str) {
        self.filters.write().remove(col);
        self.state.write().set_page(0);
    }

    pub fn clear_filters(&mut self) {
        self.filters.write().clear();
        self.state.write().set_page(0);
    }

    pub fn filter_for(&self, col: &str) -> Option<(FilterOp, String)> {
        self.filters.read().get(col).cloned()
    }

    pub fn active_filter_count(&self) -> usize {
        self.filters.read().len()
    }

    pub fn group_by(&self) -> Option<&'static str> {
        *self.group_by.read()
    }

    pub fn set_group_by(&mut self, col: Option<&'static str>) {
        self.group_by.set(col);
    }

    pub fn set_page(&mut self, page: usize) {
        self.state.write().set_page(page);
    }

    pub fn next_page(&mut self) {
        let count = self.page_count();
        self.state.write().next_page(count);
    }

    pub fn prev_page(&mut self) {
        self.state.write().prev_page();
    }

    pub fn set_page_size(&mut self, size: usize) {
        self.state.write().set_page_size(size.max(1));
    }

    pub fn is_selected(&self, id: &str) -> bool {
        self.state.read().is_selected(id)
    }

    pub fn selected_ids(&self) -> Vec<String> {
        self.state.read().selected_ids()
    }

    pub fn selected_count(&self) -> usize {
        self.state.read().selection_count()
    }

    pub fn toggle_row(&mut self, id: &str) {
        self.state.write().toggle_row(id);
    }

    pub fn toggle_page(&mut self, page_ids: &[String]) {
        self.state.write().toggle_page(page_ids);
    }

    pub fn clear_selection(&mut self) {
        self.state.write().clear_selection();
    }

    pub fn view_mode(&self) -> ViewMode {
        self.state.read().view()
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        self.state.write().set_view(mode);
    }

    pub fn toggle_view_mode(&mut self) {
        let next = match self.view_mode() {
            ViewMode::List => ViewMode::Card,
            ViewMode::Card => ViewMode::List,
        };
        self.state.write().set_view(next);
    }

    /// Build the transport-agnostic [`GridQuery`] reflecting current search,
    /// column filters, multi-sort, page, page size, and requested aggregates.
    /// Useful for server-side/remote custom layouts.
    pub fn current_query(&self) -> GridQuery {
        let gs = self.state.read();
        let fmap = self.filters.read();
        let xs = self.extra_sorts.read();
        let aggs = self.aggregates_cfg.read();
        build_grid_query(&gs, &fmap, &xs, &aggs)
    }

    /// Export all matching rows (after search, filters, and multi-sort across
    /// all pages) as RFC-4180 CSV using caller-provided `(header, cell_fn)` pairs.
    pub fn export_csv(&self, columns: &[(&str, SortKeyFn<T>)]) -> String {
        let current_rows = self.rows_sig.read().clone();
        let sk = self.sort_keys.read();
        let sn = self.sort_nums.read();
        let cols = build_column_defs(&sk, &sn);
        let mut provider = LocalProvider::new(current_rows, &cols);
        if let Some(st) = self.search_text {
            provider = provider.search(st);
        }
        let mut q = self.current_query();
        q.page = 0;
        q.page_size = usize::MAX;
        let all = provider.query(&q);

        let mut out = String::new();
        for (i, (hdr, _)) in columns.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            csv_push(&mut out, hdr);
        }
        out.push('\n');
        for row in &all.rows {
            for (i, (_, cell)) in columns.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                csv_push(&mut out, &cell(row));
            }
            out.push('\n');
        }
        out
    }

    /// Direct access to the underlying [`GridState`] signal for custom integrations.
    pub fn state(&self) -> Signal<GridState> {
        self.state
    }
}

fn csv_push(out: &mut String, val: &str) {
    if val.contains([',', '"', '\n', '\r']) {
        out.push('"');
        for ch in val.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
    } else {
        out.push_str(val);
    }
}

fn build_column_defs<T>(
    sort_keys: &[(&'static str, SortKeyFn<T>)],
    sort_nums: &[(&'static str, SortNumFn<T>)],
) -> Vec<ColumnDef<T>> {
    let mut cols: Vec<ColumnDef<T>> = Vec::with_capacity(sort_keys.len() + sort_nums.len());
    for &(k, f) in sort_keys {
        cols.push(ColumnDef::new(k).sortable(f));
    }
    for &(k, f) in sort_nums {
        if let Some(existing) = cols.iter_mut().find(|c| c.key == k) {
            existing.sort_num = Some(f);
        } else {
            cols.push(ColumnDef::new(k).sortable_num(f));
        }
    }
    cols
}

fn build_grid_query(
    gs: &GridState,
    fmap: &HashMap<&'static str, (FilterOp, String)>,
    xs: &[(&'static str, bool)],
    aggs: &[(&'static str, Aggregate)],
) -> GridQuery {
    let mut filters = FilterModel::default();
    for (&k, (op, v)) in fmap {
        filters = filters.with(Filter::new(k, op.clone(), v.clone()));
    }
    let mut sort = MultiSort::new();
    if let Some(s) = gs.sort() {
        sort = sort.then(s);
    }
    for &(k, asc) in xs {
        sort = sort.then(if asc { Sort::asc(k) } else { Sort::desc(k) });
    }
    GridQuery {
        search: gs.search().to_string(),
        filters,
        sort,
        page: gs.page(),
        page_size: gs.page_size(),
        aggregates: aggs.iter().map(|&(k, a)| (k.to_string(), a)).collect(),
    }
}

/// Mount a pure headless DataGrid controller with zero default DOM markup.
pub fn use_data_grid<T: Clone + PartialEq + 'static>(config: HeadlessGridConfig<T>) -> DataGridController<T> {
    let default_card = config.initial_view.is_card();
    let page_size = config.page_size.max(1);
    let state = use_signal(move || GridState::new(page_size, default_card));
    let filters = use_signal(HashMap::<&'static str, (FilterOp, String)>::new);
    let extra_sorts = use_signal(Vec::<(&'static str, bool)>::new);
    let group_by = use_signal(|| None::<&'static str>);

    let rows_sig = use_signal(|| config.rows.clone());
    let mut rows_sync = rows_sig;
    if !Rc::ptr_eq(&rows_sync.peek(), &config.rows) {
        rows_sync.set(config.rows.clone());
    }

    let sort_keys = use_signal(|| config.sort_keys.clone());
    let sort_nums = use_signal(|| config.sort_nums.clone());
    let aggregates_cfg = use_signal(|| config.aggregates.clone());
    let remote_sig = use_signal(|| config.remote_page.clone());
    let mut remote_sync = remote_sig;
    if *remote_sync.peek() != config.remote_page {
        remote_sync.set(config.remote_page.clone());
    }

    let search_text = config.search_text;

    let page_memo = use_memo(move || {
        if let Some(rp) = remote_sig.read().clone() {
            return rp;
        }
        let current_rows = rows_sig.read().clone();
        let gs = state.read();
        let fmap = filters.read();
        let xs = extra_sorts.read();
        let sk = sort_keys.read();
        let sn = sort_nums.read();
        let aggs = aggregates_cfg.read();

        let cols = build_column_defs(&sk, &sn);
        let mut provider = LocalProvider::new(current_rows, &cols);
        if let Some(st) = search_text {
            provider = provider.search(st);
        }
        let q = build_grid_query(&gs, &fmap, &xs, &aggs);
        provider.query(&q)
    });

    DataGridController {
        state,
        filters,
        extra_sorts,
        group_by,
        rows_sig,
        search_text,
        sort_keys,
        sort_nums,
        aggregates_cfg,
        page_memo,
    }
}
