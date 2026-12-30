use crate::api::{DailyClose, RuleState, StockState, Trendline, WatcherState};
use crate::format::{MISSING, number, percent, time};
use eframe::egui::{self, Align, Color32, Key, Layout, Modifiers, RichText, Sense, Ui};
use egui_extras::{Column as TableColumn, TableBuilder};
use jiff::tz::TimeZone;

use crate::fetcher::Fetcher;
use crate::history_chart::{HistoryChart, swing_name};
use crate::stock_list::{self, Column, Filter, GroupFilter, Sort};

const ROW_HEIGHT: f32 = 24.0;

pub struct WatcherApp {
    fetcher: Fetcher,
    view: View,
}

impl WatcherApp {
    pub fn new(fetcher: Fetcher) -> Self {
        Self {
            fetcher,
            view: View::new(TimeZone::system()),
        }
    }
}

impl eframe::App for WatcherApp {
    /// Also runs while the window is hidden, unlike `ui`, so results never pile up.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for result in self.fetcher.results() {
            match result {
                Ok(state) => self.view.show_state(state),
                Err(error) => self.view.error = Some(format!("{error:#}")),
            }
        }
        for (symbol, history) in self.fetcher.histories() {
            let history = history.map_err(|error| format!("{error:#}"));
            self.view.history.show_history(symbol, history);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if self.view.ui(ui) {
            self.fetcher.refresh();
        }
        if let Some(symbol) = self.view.history_to_fetch() {
            self.fetcher.request_history(symbol);
        }
    }
}

/// Everything on screen, apart from how the data gets there.
struct View {
    time_zone: TimeZone,
    state: Option<WatcherState>,
    /// Why the last fetch failed; the previous state stays on screen meanwhile
    error: Option<String>,
    filter: Filter,
    sort: Option<Sort>,
    selected: Option<String>,
    history: HistoryChart,
}

impl View {
    fn new(time_zone: TimeZone) -> Self {
        Self {
            time_zone,
            state: None,
            error: None,
            filter: Filter::default(),
            sort: None,
            selected: None,
            history: HistoryChart::default(),
        }
    }

    fn show_state(&mut self, state: WatcherState) {
        self.state = Some(state);
        self.error = None;
        self.history.retry_if_failed();
    }

    /// The selected symbol, when its closes are missing or older than its price.
    fn history_to_fetch(&mut self) -> Option<String> {
        let stock = find_stock(self.state.as_ref()?, self.selected.as_ref()?)?;
        self.history
            .needs_fetch(stock)
            .then(|| stock.symbol.clone())
    }

    /// Returns true when the user asks for a refresh.
    fn ui(&mut self, ui: &mut Ui) -> bool {
        let refresh = egui::Panel::top("toolbar")
            .show(ui, |ui| self.toolbar(ui))
            .inner;
        let moved = self.move_selection(ui);
        self.details_panel(ui);
        egui::CentralPanel::default().show(ui, |ui| self.stock_table(ui, moved));
        refresh
    }

    /// Selects the stock above or below on an arrow key; returns true when it did.
    fn move_selection(&mut self, ui: &Ui) -> bool {
        // A focused widget has its own use for the arrow keys
        if ui.memory(|memory| memory.focused().is_some()) {
            return false;
        }
        let Some(state) = &self.state else {
            return false;
        };
        if state.last_poll_at.is_none() {
            return false;
        }
        let (up, down) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
            )
        });
        if up == down {
            return false;
        }
        let stocks = stock_list::visible(&state.stocks, &self.filter, self.sort);
        let Some(target) = stock_list::neighbour(&stocks, self.selected.as_deref(), down) else {
            return false;
        };
        self.selected = Some(target.symbol.clone());
        true
    }

    fn toolbar(&mut self, ui: &mut Ui) -> bool {
        ui.add_space(6.0);
        let refresh = ui
            .horizontal(|ui| {
                for group in GroupFilter::ALL {
                    ui.selectable_value(&mut self.filter.group, group, group.title());
                }
                ui.separator();
                ui.checkbox(&mut self.filter.triggered_only, "Triggered only");
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter.text)
                        .hint_text("Filter by symbol or name")
                        .desired_width(200.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.button("Refresh").clicked()
                })
                .inner
            })
            .inner;
        if let Some(state) = &self.state {
            ui.weak(summary(state, &self.time_zone));
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(4.0);
        refresh
    }

    fn details_panel(&mut self, ui: &mut Ui) {
        let (Some(state), Some(selected)) = (&self.state, &self.selected) else {
            return;
        };
        let Some(stock) = find_stock(state, selected) else {
            return;
        };
        let close = egui::Panel::right("details")
            .default_size(360.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .show(ui, |ui| {
                        stock_details(ui, stock, &mut self.history, &self.time_zone)
                    })
                    .inner
            })
            .inner;
        if close {
            self.selected = None;
        }
    }

    fn stock_table(&mut self, ui: &mut Ui, scroll_to_selected: bool) {
        let Some(state) = &self.state else {
            if self.error.is_none() {
                ui.centered_and_justified(|ui| ui.spinner());
            }
            return;
        };
        if state.last_poll_at.is_none() {
            ui.label("No poll has finished since the service started. This updates by itself.");
            return;
        }
        let stocks = stock_list::visible(&state.stocks, &self.filter, self.sort);
        if stocks.is_empty() {
            ui.label("No stock matches the filter.");
            return;
        }

        // Otherwise the text of a cell takes the click meant for its row
        ui.style_mut().interaction.selectable_labels = false;
        let mut clicked_column = None;
        let mut clicked_symbol = None;
        let mut table = TableBuilder::new(ui);
        if scroll_to_selected
            && let Some(row) = stock_list::position(&stocks, self.selected.as_deref())
        {
            table = table.scroll_to_row(row, None);
        }
        table
            .striped(true)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            .column(TableColumn::initial(90.0).resizable(true))
            .column(TableColumn::initial(170.0).resizable(true).clip(true))
            .column(TableColumn::initial(100.0))
            .columns(TableColumn::initial(80.0), 3)
            .column(TableColumn::remainder().clip(true))
            .header(ROW_HEIGHT, |mut header| {
                for column in Column::ALL {
                    header.col(|ui| {
                        let title = header_title(column, self.sort);
                        let button = egui::Button::new(RichText::new(title).strong()).frame(false);
                        if ui.add(button).clicked() {
                            clicked_column = Some(column);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, stocks.len(), |mut row| {
                    let stock = stocks[row.index()];
                    row.set_selected(self.selected.as_ref() == Some(&stock.symbol));
                    for column in Column::ALL {
                        row.col(|ui| cell(ui, stock, column));
                    }
                    if row.response().clicked() {
                        clicked_symbol = Some(stock.symbol.clone());
                    }
                });
            });

        if let Some(column) = clicked_column {
            self.sort = Sort::after_click(self.sort, column);
        }
        if clicked_symbol.is_some() {
            self.selected = clicked_symbol;
        }
    }
}

fn find_stock<'a>(state: &'a WatcherState, symbol: &str) -> Option<&'a StockState> {
    state.stocks.iter().find(|stock| stock.symbol == symbol)
}

fn summary(state: &WatcherState, time_zone: &TimeZone) -> String {
    format!(
        "Last poll {}, next {}{}  |  {} stocks, {} triggered rules, {} failed fetches",
        time(state.last_poll_at, time_zone),
        time(state.next_poll_at, time_zone),
        if state.dry_run { " (dry run)" } else { "" },
        state.stock_count,
        state.triggered_rule_count,
        state.fetch_failure_count,
    )
}

fn header_title(column: Column, sort: Option<Sort>) -> String {
    match sort {
        Some(sort) if sort.column == column => {
            format!(
                "{} {}",
                column.title(),
                if sort.descending { "v" } else { "^" }
            )
        }
        _ => column.title().to_owned(),
    }
}

fn cell(ui: &mut Ui, stock: &StockState, column: Column) {
    match column {
        Column::Symbol => {
            ui.strong(&stock.symbol);
            if stock.fetch_failed {
                ui.colored_label(ui.visuals().warn_fg_color, "*")
                    .on_hover_text("Last fetch failed; values are from an earlier poll");
            }
        }
        Column::Name => {
            ui.label(stock.name.as_deref().unwrap_or(MISSING));
        }
        Column::Price => {
            ui.label(price(stock.price, stock));
        }
        Column::DayChange => trend(ui, stock.day_change_pct),
        Column::FromHigh => {
            ui.label(percent(stock.from_high_pct));
        }
        Column::VsAverage => trend(ui, stock.vs_sma_pct),
        Column::Triggered => {
            let rules: Vec<String> = stock
                .rules
                .iter()
                .filter(|rule| rule.triggered)
                .map(|rule| rule_title(&rule.rule))
                .collect();
            ui.label(rules.join(", "));
        }
    }
}

/// Returns true when the user closes the panel.
fn stock_details(
    ui: &mut Ui,
    stock: &StockState,
    history: &mut HistoryChart,
    time_zone: &TimeZone,
) -> bool {
    ui.add_space(6.0);
    let close = ui
        .horizontal(|ui| {
            ui.heading(&stock.symbol);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.button("Close").clicked()
            })
            .inner
        })
        .inner;
    if let Some(name) = &stock.name {
        ui.label(name);
    }
    if stock.fetch_failed {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Last fetch failed; values are from an earlier poll",
        );
    }
    ui.add_space(6.0);
    history.ui(ui, &stock.symbol);
    ui.add_space(6.0);

    let average = stock.sma_days.map_or_else(
        || "Average".to_owned(),
        |days| format!("{days}-day average"),
    );
    let range = format!("{} to {}", number(stock.low_52w), number(stock.high_52w));
    let trade_date = stock
        .trade_date
        .map_or_else(|| MISSING.to_owned(), |date| date.to_string());
    egui::Grid::new("prices")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            let mut field = |label: &str, value: String| {
                ui.weak(label);
                ui.label(value);
                ui.end_row();
            };
            field("Price", price(stock.price, stock));
            field("Previous close", number(stock.previous_close));
            field("Day change", percent(stock.day_change_pct));
            field("52-week range", range);
            field("From 52-week high", percent(stock.from_high_pct));
            field(
                &average,
                format!("{} ({})", number(stock.sma), percent(stock.vs_sma_pct)),
            );
            field("Trade date", trade_date);
            field("Priced at", time(stock.priced_at, time_zone));
        });

    for rule in &stock.rules {
        ui.separator();
        rule_details(ui, rule, time_zone);
        if let Some(trendline) = history.trendline(&stock.symbol, &rule.rule) {
            trendline_details(ui, trendline);
        }
    }
    close
}

fn rule_details(ui: &mut Ui, rule: &RuleState, time_zone: &TimeZone) {
    ui.horizontal(|ui| {
        ui.strong(rule_title(&rule.rule));
        if rule.triggered {
            ui.colored_label(ui.visuals().warn_fg_color, "triggered");
        }
        ui.weak(format!("alert {}", rule.alert_status.to_lowercase()));
    });
    if let Some(message) = &rule.message {
        ui.label(message);
    }
    if let Some(at) = rule.last_alert_at {
        let message = rule.last_alert_message.as_deref().unwrap_or(MISSING);
        ui.weak(format!(
            "Last alert {}: {message}",
            time(Some(at), time_zone)
        ));
    }
}

fn trendline_details(ui: &mut Ui, trendline: &Trendline) {
    let point = |close: &DailyClose| format!("{} on {}", number(Some(close.close)), close.date);
    if let (Some(start), Some(through)) = (&trendline.start, &trendline.through) {
        ui.label(format!(
            "Line from {} through {}",
            point(start),
            point(through)
        ));
    }
    let swing_points: Vec<String> = trendline.swing_points.iter().map(point).collect();
    ui.weak(format!(
        "{}s: {}",
        swing_name(&trendline.rule),
        swing_points.join(", ")
    ));
}

fn price(value: Option<f64>, stock: &StockState) -> String {
    match &stock.currency {
        Some(currency) => format!("{} {currency}", number(value)),
        None => number(value),
    }
}

fn trend(ui: &mut Ui, value: Option<f64>) {
    let text = RichText::new(percent(value));
    ui.label(match trend_color(value, ui.visuals().dark_mode) {
        Some(color) => text.color(color),
        None => text,
    });
}

pub fn trend_color(value: Option<f64>, dark_mode: bool) -> Option<Color32> {
    let value = value?;
    let (up, down) = if dark_mode {
        (
            Color32::from_rgb(90, 200, 120),
            Color32::from_rgb(255, 120, 110),
        )
    } else {
        (
            Color32::from_rgb(20, 120, 50),
            Color32::from_rgb(190, 30, 30),
        )
    };
    if value > 0.0 {
        Some(up)
    } else if value < 0.0 {
        Some(down)
    } else {
        None
    }
}

/// DROP_SHARP_DAY becomes "Drop sharp day".
pub fn rule_title(code: &str) -> String {
    let words = code.replace('_', " ").to_lowercase();
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

#[cfg(test)]
pub mod tests {
    use anyhow::anyhow;
    use eframe::App;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::fetcher::tests::fed_by_hand;

    pub fn sample() -> WatcherState {
        serde_json::from_str(include_str!("../tests/state.json")).unwrap()
    }

    fn harness(view: View) -> Harness<'static, View> {
        Harness::builder()
            .with_size([1150.0, 720.0])
            .build_ui_state(
                |ui, view: &mut View| {
                    view.ui(ui);
                },
                view,
            )
    }

    fn loaded_view() -> View {
        let mut view = View::new(TimeZone::UTC);
        view.show_state(sample());
        view
    }

    #[test]
    fn clicking_a_row_opens_its_details() {
        let mut harness = harness(loaded_view());
        assert!(harness.query_by_label("Previous close").is_none());

        harness.get_by_label("Example A").click();
        harness.run();

        assert_eq!(harness.state().selected.as_deref(), Some("AAA.TO"));
        harness.get_by_label("Previous close");
        harness.get_by_label("Last alert 2026-10-09 13:45: Down 4.7% today");

        harness.get_by_label("Close").click();
        harness.run();
        assert_eq!(harness.state().selected, None);
    }

    #[test]
    fn arrow_keys_move_through_the_stocks_as_sorted() {
        let mut view = loaded_view();
        view.sort = Some(Sort {
            column: Column::Symbol,
            descending: true,
        });
        let mut harness = harness(view);

        for (key, expected) in [
            (Key::ArrowDown, "BBB"),
            (Key::ArrowDown, "AAA.TO"),
            (Key::ArrowDown, "AAA.TO"),
            (Key::ArrowUp, "BBB"),
            (Key::ArrowUp, "BBB"),
        ] {
            harness.key_press(key);
            harness.run();
            assert_eq!(harness.state().selected.as_deref(), Some(expected));
        }
    }

    #[test]
    fn arrow_keys_scroll_to_the_selected_stock() {
        let mut state = sample();
        state.stocks = (0..60)
            .map(|index| {
                let mut stock = sample().stocks.remove(0);
                stock.symbol = format!("S{index:02}");
                stock
            })
            .collect();
        let mut view = View::new(TimeZone::UTC);
        view.show_state(state);
        let mut harness = harness(view);
        assert!(harness.query_by_label("S59").is_none());

        harness.key_press(Key::ArrowUp);
        harness.run();

        assert_eq!(harness.state().selected.as_deref(), Some("S59"));
        // Once in its row, once as the title of the details
        assert_eq!(harness.query_all_by_label("S59").count(), 2);
    }

    #[test]
    fn arrow_keys_are_left_to_the_focused_filter() {
        let mut harness = harness(loaded_view());
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .focus();
        harness.run();

        harness.key_press(Key::ArrowDown);
        harness.run();

        assert_eq!(harness.state().selected, None);
    }

    #[test]
    fn selected_stock_shows_its_history_for_each_period() {
        let mut view = loaded_view();
        view.selected = Some("AAA.TO".to_owned());
        assert_eq!(view.history_to_fetch().as_deref(), Some("AAA.TO"));
        assert_eq!(view.history_to_fetch(), None);
        let history = serde_json::from_str(
            r#"{"symbol":"AAA.TO","currency":"CAD","closes":[
                {"date":"2026-01-09","close":10},
                {"date":"2026-10-02","close":16},
                {"date":"2026-10-09","close":20}]}"#,
        );
        view.history
            .show_history("AAA.TO".to_owned(), Ok(history.unwrap()));
        let mut harness = harness(view);

        harness.get_by_label("1W").click();
        harness.run();
        harness.get_by_label(&percent(Some(25.0)));

        harness.get_by_label("1Y").click();
        harness.run();
        harness.get_by_label(&percent(Some(100.0)));
    }

    #[test]
    fn trendline_rule_lists_its_line_and_swing_points() {
        let mut state = sample();
        state.stocks[0].rules[1].rule = "TRENDLINE_BREAK_UP".to_owned();
        let mut view = View::new(TimeZone::UTC);
        view.show_state(state);
        view.selected = Some("AAA.TO".to_owned());
        view.history_to_fetch();
        let history = serde_json::from_str(
            r#"{"symbol":"AAA.TO","currency":"CAD","closes":[
                {"date":"2026-10-02","close":25},
                {"date":"2026-10-05","close":22},
                {"date":"2026-10-06","close":23},
                {"date":"2026-10-09","close":20}],
                "trendlines":[{"rule":"TRENDLINE_BREAK_UP",
                "start":{"date":"2026-10-02","close":25},"through":{"date":"2026-10-06","close":23},
                "swingPoints":[{"date":"2026-10-02","close":25},{"date":"2026-10-06","close":23}]}]}"#,
        );
        view.history
            .show_history("AAA.TO".to_owned(), Ok(history.unwrap()));
        let mut harness = harness(view);

        harness.get_by_label("Line from 25.00 on 2026-10-02 through 23.00 on 2026-10-06");
        harness.get_by_label("Swing highs: 25.00 on 2026-10-02, 23.00 on 2026-10-06");

        // Hides it on the chart only
        harness.get_by_label("Trendline").click();
        harness.run();
        harness.get_by_label("Line from 25.00 on 2026-10-02 through 23.00 on 2026-10-06");
    }

    #[test]
    fn failed_history_is_shown_and_fetched_again_after_the_next_refresh() {
        let mut view = loaded_view();
        view.selected = Some("AAA.TO".to_owned());
        view.history_to_fetch();
        view.history
            .show_history("AAA.TO".to_owned(), Err("no history".to_owned()));
        assert_eq!(view.history_to_fetch(), None);

        view.show_state(sample());
        assert_eq!(view.history_to_fetch().as_deref(), Some("AAA.TO"));

        harness(view).get_by_label("no history");
    }

    #[test]
    fn failed_history_refresh_keeps_the_chart() {
        let mut view = loaded_view();
        view.selected = Some("AAA.TO".to_owned());
        view.history_to_fetch();
        let history = serde_json::from_str(
            r#"{"symbol":"AAA.TO","currency":"CAD","closes":[
                {"date":"2026-10-02","close":16},
                {"date":"2026-10-09","close":20}]}"#,
        );
        view.history
            .show_history("AAA.TO".to_owned(), Ok(history.unwrap()));
        view.history
            .show_history("AAA.TO".to_owned(), Err("timed out".to_owned()));

        view.show_state(sample());
        assert_eq!(view.history_to_fetch().as_deref(), Some("AAA.TO"));

        let harness = harness(view);
        harness.get_by_label("timed out");
        harness.get_by_label("1W");
        harness.get_by_label(&percent(Some(25.0)));
    }

    #[test]
    fn state_received_while_hidden_survives_a_later_failure() {
        let (fetcher, results, _histories) = fed_by_hand();
        let mut app = WatcherApp::new(fetcher);
        results.send(Ok(sample())).unwrap();
        results.send(Err(anyhow!("service is down"))).unwrap();

        app.logic(
            &egui::Context::default(),
            &mut eframe::Frame::_new_kittest(),
        );

        assert!(app.view.state.is_some());
        assert_eq!(app.view.error.as_deref(), Some("service is down"));
    }

    #[test]
    fn details_width_is_restored_from_the_saved_memory() {
        let details_left =
            |harness: &Harness<'static, View>| harness.get_by_label("Previous close").rect().left();
        let mut view = loaded_view();
        view.selected = Some("AAA.TO".to_owned());
        let mut first = harness(view);
        first.run();
        let default_left = details_left(&first);

        // The panel's margin separates its text from the edge that resizes it
        let edge = egui::pos2(default_left - 9.0, 400.0);
        let target = edge - egui::vec2(120.0, 0.0);
        first.hover_at(edge);
        first.run();
        first.drag_at(edge);
        first.run();
        first.hover_at(target);
        first.run();
        first.drop_at(target);
        first.run();
        let dragged_left = details_left(&first);
        assert!(dragged_left < default_left - 60.0);
        let saved = first.ctx.memory(|memory| ron::to_string(memory).unwrap());

        let mut second = harness(loaded_view());
        let memory = ron::from_str(&saved).unwrap();
        second.ctx.memory_mut(|current| *current = memory);
        second.state_mut().selected = Some("AAA.TO".to_owned());
        second.run();

        assert!((details_left(&second) - dragged_left).abs() < 1.0);
    }

    #[test]
    fn group_filter_hides_other_stocks() {
        let mut harness = harness(loaded_view());
        harness.get_by_label("BBB");

        harness.get_by_label("Holdings").click();
        harness.run();

        harness.get_by_label("AAA.TO");
        assert!(harness.query_by_label("BBB").is_none());
    }

    #[test]
    fn failed_fetch_keeps_previous_stocks_on_screen() {
        let mut view = loaded_view();
        view.error = Some("service is down".to_owned());

        let harness = harness(view);

        harness.get_by_label("service is down");
        harness.get_by_label("AAA.TO");
    }

    #[test]
    fn clicking_a_header_sorts_the_table() {
        let mut harness = harness(loaded_view());

        harness.get_by_label("Symbol").click();
        harness.run();
        harness.get_by_label("Symbol ^").click();
        harness.run();

        harness.get_by_label("Symbol v");
    }

    #[test]
    fn rule_title_is_readable() {
        assert_eq!(rule_title("DROP_SHARP_DAY"), "Drop sharp day");
    }
}
