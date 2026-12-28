use eframe::egui::{RichText, Ui};
use egui_plot::{GridInput, GridMark, HoverPosition, Line, MarkerShape, Plot, PlotPoints, Points};
use jiff::civil::Date;
use jiff::{Span, Timestamp, ToSpan};
use stock_watcher_cli::api::{DailyClose, RuleEvent, StockHistory, StockState};
use stock_watcher_cli::format::{number, percent};

use crate::app::{rule_title, trend_color};

const CHART_HEIGHT: f32 = 180.0;
const DATE_LABELS: i32 = 4;
const PRICE_LABELS: f64 = 6.0;
const EVENT_RADIUS: f32 = 6.0;
/// How close the pointer must be to an event to pick it, as a part of the chart's width
const EVENT_REACH: f64 = 0.02;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Period {
    Week,
    #[default]
    Month,
    SixMonths,
    Year,
}

impl Period {
    const ALL: [Self; 4] = [Self::Week, Self::Month, Self::SixMonths, Self::Year];

    fn title(self) -> &'static str {
        match self {
            Self::Week => "1W",
            Self::Month => "1M",
            Self::SixMonths => "6M",
            Self::Year => "1Y",
        }
    }

    fn span(self) -> Span {
        match self {
            Self::Week => 7.days(),
            Self::Month => 1.month(),
            Self::SixMonths => 6.months(),
            Self::Year => 1.year(),
        }
    }

    /// The closes of this period, counted back from the latest one.
    fn of(self, closes: &[DailyClose]) -> &[DailyClose] {
        let Some(last) = closes.last() else {
            return closes;
        };
        let start = last.date.saturating_sub(self.span());
        &closes[closes.partition_point(|close| close.date < start)..]
    }
}

/// The closes of the selected stock, and the period of them on screen.
#[derive(Default)]
pub struct HistoryChart {
    period: Period,
    /// Symbol and pricing time last asked for, so each poll of a stock is fetched once
    requested: Option<(String, Option<Timestamp>)>,
    loaded: Option<(String, StockHistory)>,
    /// Symbol and reason of the last failed fetch; closes loaded before it stay on screen
    error: Option<(String, String)>,
}

impl HistoryChart {
    /// Returns true when the closes of this stock must be fetched.
    pub fn needs_fetch(&mut self, stock: &StockState) -> bool {
        let wanted = Some((stock.symbol.clone(), stock.priced_at));
        if self.requested == wanted {
            return false;
        }
        self.requested = wanted;
        true
    }

    pub fn show_history(&mut self, symbol: String, history: Result<StockHistory, String>) {
        match history {
            Ok(history) => {
                self.loaded = Some((symbol, history));
                self.error = None;
            }
            Err(error) => self.error = Some((symbol, error)),
        }
    }

    pub fn retry_if_failed(&mut self) {
        if self.error.is_some() {
            self.requested = None;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, symbol: &str) {
        let error = self.error.as_ref().filter(|(failed, _)| failed == symbol);
        if let Some((_, error)) = error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let loaded = self.loaded.as_ref().filter(|(loaded, _)| loaded == symbol);
        let Some((_, history)) = loaded else {
            if error.is_none() {
                ui.weak("Loading price history...");
            }
            return;
        };
        if history.closes.is_empty() {
            ui.weak("No price history yet");
            return;
        }

        ui.horizontal(|ui| {
            for period in Period::ALL {
                ui.selectable_value(&mut self.period, period, period.title());
            }
            let change = change_pct(self.period.of(&history.closes));
            let text = RichText::new(percent(change));
            ui.label(match trend_color(change, ui.visuals().dark_mode) {
                Some(color) => text.color(color),
                None => text,
            });
        });
        plot(ui, self.period, history);
    }
}

fn plot(ui: &mut Ui, period: Period, history: &StockHistory) {
    let closes = period.of(&history.closes);
    let currency = history.currency.as_deref().unwrap_or_default();
    let events = place_events(closes, &history.events);
    let first_date = closes[0].date;
    let last_day = days_between(first_date, closes[closes.len() - 1].date);
    let points: Vec<[f64; 2]> = closes
        .iter()
        .map(|close| [f64::from(days_between(first_date, close.date)), close.close])
        .collect();
    let color = trend_color(change_pct(closes), ui.visuals().dark_mode)
        .unwrap_or_else(|| ui.visuals().text_color());
    let event_color = ui.visuals().warn_fg_color;
    let markers = [MarkerShape::Down, MarkerShape::Up, MarkerShape::Diamond].map(|shape| {
        let points: Vec<[f64; 2]> = events
            .iter()
            .filter(|(_, event)| event_shape(&event.group) == shape)
            .map(|(close, _)| [f64::from(days_between(first_date, close.date)), close.close])
            .collect();
        Points::new(format!("{shape:?}"), points)
            .shape(shape)
            .radius(EVENT_RADIUS)
            .color(event_color)
            .allow_hover(false)
    });
    let date_format = if period == Period::Year {
        "%b %Y"
    } else {
        "%b %-d"
    };

    Plot::new("history")
        .height(CHART_HEIGHT)
        // The chart sits in a scroll area and always shows the whole period
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .allow_axis_zoom_drag(false)
        .allow_double_click_reset(false)
        .x_grid_spacer(move |_: GridInput| date_marks(last_day))
        .y_grid_spacer(|input| price_marks(input.bounds))
        .y_axis_formatter(|mark, _| price_label(mark))
        .x_axis_formatter(move |mark, _| {
            date_at(first_date, mark.value)
                .strftime(date_format)
                .to_string()
        })
        .label_formatter(move |hover| {
            let (HoverPosition::NearDataPoint { position, .. }
            | HoverPosition::Elsewhere { position }) = hover;
            let reach = f64::from(last_day) * EVENT_REACH;
            let close = nearest(
                events.iter().map(|(close, _)| *close),
                first_date,
                position.x,
            )
            .filter(|close| distance(close, first_date, position.x) <= reach)
            .or_else(|| nearest(closes, first_date, position.x))?;
            let rules: String = events
                .iter()
                .filter(|(event_close, _)| event_close.date == close.date)
                .map(|(_, event)| format!("\n{}", rule_title(&event.rule)))
                .collect();
            Some(format!(
                "{}\n{} {currency}{rules}",
                close.date,
                number(Some(close.close))
            ))
        })
        .show(ui, |plot| {
            plot.line(
                Line::new("Close", PlotPoints::from(points))
                    .color(color)
                    .width(2.0)
                    // Dense periods would otherwise be drawn as filled bands
                    .allow_band(false),
            );
            for points in markers {
                plot.points(points);
            }
        });
}

/// Groups are free text, so one added to the service still gets a marker.
fn event_shape(group: &str) -> MarkerShape {
    match group {
        "HOLDING" => MarkerShape::Down,
        "WATCHLIST" => MarkerShape::Up,
        _ => MarkerShape::Diamond,
    }
}

/// The events of the period, each with the close it is drawn on.
fn place_events<'a>(
    closes: &'a [DailyClose],
    events: &'a [RuleEvent],
) -> Vec<(&'a DailyClose, &'a RuleEvent)> {
    let Some(first) = closes.first() else {
        return Vec::new();
    };
    events
        .iter()
        .filter(|event| event.date >= first.date)
        .filter_map(|event| {
            let day = f64::from(days_between(first.date, event.date));
            Some((nearest(closes, first.date, day)?, event))
        })
        .collect()
}

fn change_pct(closes: &[DailyClose]) -> Option<f64> {
    let (first, last) = (closes.first()?.close, closes.last()?.close);
    (first > 0.0).then(|| (last / first - 1.0) * 100.0)
}

fn days_between(start: Date, end: Date) -> i32 {
    (end - start).get_days()
}

fn date_at(first_date: Date, day: f64) -> Date {
    first_date.saturating_add((day.round() as i64).days())
}

/// No mark on the last day: its label would be cut off at the edge of the panel.
fn date_marks(last_day: i32) -> Vec<GridMark> {
    let step = (f64::from(last_day) / f64::from(DATE_LABELS))
        .ceil()
        .max(1.0) as i32;
    (0..last_day)
        .step_by(step as usize)
        .map(|day| GridMark {
            value: f64::from(day),
            step_size: f64::from(step),
        })
        .collect()
}

/// Steps of 1, 2 or 5 times a power of ten, whichever gives about as many labels as wanted.
fn price_marks((min, max): (f64, f64)) -> Vec<GridMark> {
    let smallest_step = (max - min) / PRICE_LABELS;
    if !smallest_step.is_normal() || smallest_step < 0.0 {
        return Vec::new();
    }
    let power = 10_f64.powf(smallest_step.log10().floor());
    let step_size = [1.0, 2.0, 5.0, 10.0]
        .map(|factor| factor * power)
        .into_iter()
        .find(|step| *step >= smallest_step)
        .unwrap_or(10.0 * power);
    let first = (min / step_size).ceil() as i64;
    let last = (max / step_size).floor() as i64;
    (first..=last)
        .map(|index| GridMark {
            value: index as f64 * step_size,
            step_size,
        })
        .collect()
}

/// As many decimals as the step needs, so neighbouring labels never look the same.
fn price_label(mark: GridMark) -> String {
    let decimals = (-mark.step_size.log10().floor()).max(0.0) as usize;
    format!("{:.decimals$}", mark.value)
}

/// Weekends and holidays have no close, so the pointer is often between two.
fn nearest<'a>(
    closes: impl IntoIterator<Item = &'a DailyClose>,
    first_date: Date,
    day: f64,
) -> Option<&'a DailyClose> {
    closes
        .into_iter()
        .min_by(|a, b| distance(a, first_date, day).total_cmp(&distance(b, first_date, day)))
}

fn distance(close: &DailyClose, first_date: Date, day: f64) -> f64 {
    (f64::from(days_between(first_date, close.date)) - day).abs()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    /// One close a day for 400 days up to 2026-10-09, rising by 1 from 1.
    fn closes() -> Vec<DailyClose> {
        let first = date(2026, 10, 9).saturating_sub(399.days());
        (0..400)
            .map(|day| DailyClose {
                date: first.saturating_add(day.days()),
                close: (day + 1) as f64,
            })
            .collect()
    }

    #[test]
    fn periods_count_back_from_the_latest_close() {
        let closes = closes();
        let start = |period: Period| period.of(&closes)[0].date;

        assert_eq!(start(Period::Week), date(2026, 10, 2));
        assert_eq!(start(Period::Month), date(2026, 9, 9));
        assert_eq!(start(Period::SixMonths), date(2026, 4, 9));
        assert_eq!(start(Period::Year), date(2025, 10, 9));
        assert!(Period::Year.of(&[]).is_empty());
    }

    #[test]
    fn period_keeps_what_a_recent_listing_has() {
        let closes = &closes()[395..];

        assert_eq!(Period::Year.of(closes).len(), 5);
    }

    #[test]
    fn change_compares_the_ends_of_the_period() {
        let closes = closes();

        assert_eq!(change_pct(&closes[199..]), Some(100.0));
        assert_eq!(change_pct(&[]), None);
    }

    #[test]
    fn days_between_does_not_split_into_months() {
        assert_eq!(days_between(date(2025, 10, 9), date(2026, 10, 9)), 365);
    }

    #[test]
    fn axis_marks_are_evenly_spaced_round_values() {
        let values =
            |marks: Vec<GridMark>| -> Vec<f64> { marks.iter().map(|mark| mark.value).collect() };

        assert_eq!(values(date_marks(7)), [0.0, 2.0, 4.0, 6.0]);
        assert_eq!(values(date_marks(365)), [0.0, 92.0, 184.0, 276.0]);
        assert!(date_marks(0).is_empty());
        assert_eq!(values(price_marks((17.6, 25.4))), [18.0, 20.0, 22.0, 24.0]);
        assert!(price_marks((20.0, 20.0)).is_empty());
    }

    #[test]
    fn close_prices_get_distinct_labels() {
        let labels =
            |bounds| -> Vec<String> { price_marks(bounds).into_iter().map(price_label).collect() };

        assert_eq!(labels((39.3, 40.7)), ["39.5", "40.0", "40.5"]);
        assert_eq!(labels((395.0, 445.0)), ["400", "410", "420", "430", "440"]);
    }

    #[test]
    fn events_sit_on_their_close_and_older_ones_are_left_out() {
        let closes = closes();
        let event = |date: Date| RuleEvent {
            date,
            rule: "RECOVERY".to_owned(),
            group: "WATCHLIST".to_owned(),
        };
        let events = [event(date(2026, 9, 1)), event(date(2026, 10, 5))];

        let placed = place_events(Period::Week.of(&closes), &events);

        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].0.date, date(2026, 10, 5));
        assert_eq!(place_events(Period::Year.of(&closes), &events).len(), 2);
        assert!(place_events(&[], &events).is_empty());
    }

    #[test]
    fn events_of_an_unknown_group_get_their_own_marker() {
        assert_eq!(event_shape("HOLDING"), MarkerShape::Down);
        assert_eq!(event_shape("WATCHLIST"), MarkerShape::Up);
        assert_eq!(event_shape("SOMETHING_NEW"), MarkerShape::Diamond);
    }

    #[test]
    fn hovering_a_weekend_picks_the_nearest_close() {
        let friday = DailyClose {
            date: date(2026, 10, 9),
            close: 20.5,
        };
        let monday = DailyClose {
            date: date(2026, 10, 12),
            close: 21.0,
        };
        let closes = [friday, monday];

        assert_eq!(nearest(&closes, friday.date, 1.0), Some(&friday));
        assert_eq!(nearest(&closes, friday.date, 2.2), Some(&monday));
    }
}
