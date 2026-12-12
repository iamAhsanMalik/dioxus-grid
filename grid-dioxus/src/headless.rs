//! Pure headless DataGrid controller hook (`use_data_grid`) for 100% custom
//! consumer-owned layouts (Kanban boards, POS item grids, split-panes, custom
//! cards, or bespoke tables) without any `.dxg-*` DOM wrapper.
//!
//! Powered by `grid_core::ColumnDef`, `grid_state::GridState`, and
//! `grid_plugin_api::{LocalProvider, MultiSort}`.

use std::rc::Rc;

use dioxus::prelude::*;
use grid_core::ColumnDef;
use grid_plugin_api::{DataProvider, FilterModel, GridPage, GridQuery, LocalProvider, MultiSort};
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
    pub page_size: usize,
    pub initial_view: ViewMode,
}

impl<T: Clone + PartialEq + 'static> HeadlessGridConfig<T> {
    pub fn new(rows: Rc<[T]>, row_id: fn(&T) -> String) -> Self {
        Self {
            rows,
            row_id,
            search_text: None,
            sort_keys: Vec::new(),
            sort_nums: Vec::new(),
            page_size: 10,
            initial_view: ViewMode::List,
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

    pub fn page_size(mut self, size: usize) -> Self {
        self.page_size = size.max(1);
        self
    }

    pub fn initial_view(mut self, view: ViewMode) -> Self {
        self.initial_view = view;
        self
    }
}

/// Reactive headless grid controller returned by [`use_data_grid`].
///
/// Gives the caller full ownership of DOM tags and layout while delegating
/// search, sorting, pagination, selection, and view-mode state to `grid-core`
/// and `grid-state`.
#[derive(Clone, Copy)]
pub struct DataGridController<T: Clone + PartialEq + 'static> {
    state: Signal<GridState>,
    page_memo: Memo<GridPage<T>>,
}

impl<T: Clone + PartialEq + 'static> DataGridController<T> {
    /// Visible rows for the current page (after search, sort, and pagination).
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

    pub fn search(&self) -> String {
        self.state.read().search().to_string()
    }

    pub fn set_search(&mut self, query: impl Into<String>) {
        self.state.write().set_search(query);
    }

    pub fn sort_dir_for(&self, key: &str) -> Option<bool> {
        self.state.read().sort_dir_for(key)
    }

    pub fn toggle_sort(&mut self, col: &'static str) {
        self.state.write().toggle_sort(col);
    }

    pub fn set_page(&mut self, page: usize) {
        self.state.write().set_page(page);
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

    /// Direct access to the underlying [`GridState`] signal for custom integrations.
    pub fn state(&self) -> Signal<GridState> {
        self.state
    }
}

/// Mount a pure headless DataGrid controller with zero default DOM markup.
pub fn use_data_grid<T: Clone + PartialEq + 'static>(config: HeadlessGridConfig<T>) -> DataGridController<T> {
    let default_card = config.initial_view.is_card();
    let page_size = config.page_size.max(1);
    let state = use_signal(move || GridState::new(page_size, default_card));

    let rows_sig = use_signal(|| config.rows.clone());
    let mut rows_sync = rows_sig;
    if !Rc::ptr_eq(&rows_sync.peek(), &config.rows) {
        rows_sync.set(config.rows.clone());
    }

    let search_text = config.search_text;
    let sort_keys = config.sort_keys.clone();
    let sort_nums = config.sort_nums.clone();

    let page_memo = use_memo(move || {
        let current_rows = rows_sig.read().clone();
        let gs = state.read();
        let mut cols: Vec<ColumnDef<T>> = Vec::with_capacity(sort_keys.len() + sort_nums.len());
        for &(k, f) in &sort_keys {
            cols.push(ColumnDef::new(k).sortable(f));
        }
        for &(k, f) in &sort_nums {
            if let Some(existing) = cols.iter_mut().find(|c| c.key == k) {
                existing.sort_num = Some(f);
            } else {
                cols.push(ColumnDef::new(k).sortable_num(f));
            }
        }
        let mut provider = LocalProvider::new(current_rows, &cols);
        if let Some(st) = search_text {
            provider = provider.search(st);
        }
        let mut sort = MultiSort::new();
        if let Some(s) = gs.sort() {
            sort = sort.then(s);
        }
        let q = GridQuery {
            search: gs.search().to_string(),
            filters: FilterModel::default(),
            sort,
            page: gs.page(),
            page_size: gs.page_size(),
            aggregates: Vec::new(),
        };
        provider.query(&q)
    });

    DataGridController { state, page_memo }
}
