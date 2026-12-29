use std::cmp::Ordering;

use stock_watcher_cli::api::StockState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Symbol,
    Name,
    Price,
    DayChange,
    FromHigh,
    VsAverage,
    Triggered,
}

impl Column {
    pub const ALL: [Self; 7] = [
        Self::Symbol,
        Self::Name,
        Self::Price,
        Self::DayChange,
        Self::FromHigh,
        Self::VsAverage,
        Self::Triggered,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Symbol => "Symbol",
            Self::Name => "Name",
            Self::Price => "Price",
            Self::DayChange => "Day",
            Self::FromHigh => "From high",
            Self::VsAverage => "Vs avg",
            Self::Triggered => "Triggered rules",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Sort {
    /// Ascending, then descending, then back to the service's own order.
    pub fn after_click(current: Option<Self>, column: Column) -> Option<Self> {
        match current {
            Some(sort) if sort.column == column && sort.descending => None,
            Some(sort) if sort.column == column => Some(Self {
                column,
                descending: true,
            }),
            _ => Some(Self {
                column,
                descending: false,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupFilter {
    #[default]
    All,
    Holdings,
    Watchlist,
}

impl GroupFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Holdings, Self::Watchlist];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Holdings => "Holdings",
            Self::Watchlist => "Watchlist",
        }
    }

    fn accepts(self, stock: &StockState) -> bool {
        let group = match self {
            Self::All => return true,
            Self::Holdings => "HOLDING",
            Self::Watchlist => "WATCHLIST",
        };
        stock.groups.iter().any(|name| name == group)
    }
}

#[derive(Debug, Default)]
pub struct Filter {
    pub text: String,
    pub group: GroupFilter,
    pub triggered_only: bool,
}

impl Filter {
    fn accepts(&self, stock: &StockState) -> bool {
        let text = self.text.trim().to_lowercase();
        let name = stock.name.as_deref().unwrap_or_default();
        self.group.accepts(stock)
            && (!self.triggered_only || triggered_count(stock) > 0)
            && (stock.symbol.to_lowercase().contains(&text) || name.to_lowercase().contains(&text))
    }
}

pub fn triggered_count(stock: &StockState) -> usize {
    stock.rules.iter().filter(|rule| rule.triggered).count()
}

pub fn visible<'a>(
    stocks: &'a [StockState],
    filter: &Filter,
    sort: Option<Sort>,
) -> Vec<&'a StockState> {
    let mut visible: Vec<&StockState> = stocks
        .iter()
        .filter(|stock| filter.accepts(stock))
        .collect();
    if let Some(sort) = sort {
        visible.sort_by(|a, b| compare(a, b, sort));
    }
    visible
}

pub fn position(stocks: &[&StockState], symbol: Option<&str>) -> Option<usize> {
    let symbol = symbol?;
    stocks.iter().position(|stock| stock.symbol == symbol)
}

/// The stock below or above the selected one, stopping at both ends. When the selected one is not
/// listed, starts from the top going down and from the bottom going up.
pub fn neighbour<'a>(
    stocks: &[&'a StockState],
    selected: Option<&str>,
    down: bool,
) -> Option<&'a StockState> {
    let last = stocks.len().checked_sub(1)?;
    let index = match (position(stocks, selected), down) {
        (Some(index), true) => (index + 1).min(last),
        (Some(index), false) => index.saturating_sub(1),
        (None, true) => 0,
        (None, false) => last,
    };
    Some(stocks[index])
}

fn compare(a: &StockState, b: &StockState, sort: Sort) -> Ordering {
    let number = |value: fn(&StockState) -> Option<f64>| {
        compare_options(value(a), value(b), sort.descending, f64::total_cmp)
    };
    match sort.column {
        Column::Symbol => directed(a.symbol.cmp(&b.symbol), sort.descending),
        Column::Name => {
            let lower = |stock: &StockState| stock.name.as_ref().map(|name| name.to_lowercase());
            compare_options(lower(a), lower(b), sort.descending, String::cmp)
        }
        Column::Price => number(|stock| stock.price),
        Column::DayChange => number(|stock| stock.day_change_pct),
        Column::FromHigh => number(|stock| stock.from_high_pct),
        Column::VsAverage => number(|stock| stock.vs_sma_pct),
        Column::Triggered => directed(triggered_count(a).cmp(&triggered_count(b)), sort.descending),
    }
}

/// Missing values go last in both directions.
fn compare_options<T>(
    a: Option<T>,
    b: Option<T>,
    descending: bool,
    compare: impl Fn(&T, &T) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => directed(compare(&a, &b), descending),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn directed(ordering: Ordering, descending: bool) -> Ordering {
    if descending {
        ordering.reverse()
    } else {
        ordering
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::sample;

    fn symbols(filter: &Filter, sort: Option<Sort>) -> Vec<String> {
        let state = sample();
        visible(&state.stocks, filter, sort)
            .iter()
            .map(|stock| stock.symbol.clone())
            .collect()
    }

    #[test]
    fn filters_by_group_text_and_trigger() {
        let holdings = Filter {
            group: GroupFilter::Holdings,
            ..Filter::default()
        };
        let by_name = Filter {
            text: " example ".to_owned(),
            ..Filter::default()
        };
        let by_symbol = Filter {
            text: "bb".to_owned(),
            ..Filter::default()
        };
        let triggered = Filter {
            triggered_only: true,
            ..Filter::default()
        };

        assert_eq!(symbols(&Filter::default(), None), ["AAA.TO", "BBB"]);
        assert_eq!(symbols(&holdings, None), ["AAA.TO"]);
        assert_eq!(symbols(&by_name, None), ["AAA.TO"]);
        assert_eq!(symbols(&by_symbol, None), ["BBB"]);
        assert_eq!(symbols(&triggered, None), ["AAA.TO"]);
    }

    #[test]
    fn missing_prices_sort_last_in_both_directions() {
        for descending in [false, true] {
            let sort = Some(Sort {
                column: Column::Price,
                descending,
            });
            assert_eq!(symbols(&Filter::default(), sort), ["AAA.TO", "BBB"]);
        }
        let by_symbol = Some(Sort {
            column: Column::Symbol,
            descending: true,
        });
        assert_eq!(symbols(&Filter::default(), by_symbol), ["BBB", "AAA.TO"]);
    }

    #[test]
    fn clicking_a_header_cycles_the_sort() {
        let first = Sort::after_click(None, Column::Price);
        let second = Sort::after_click(first, Column::Price);

        assert_eq!(
            first,
            Some(Sort {
                column: Column::Price,
                descending: false
            })
        );
        assert_eq!(
            second,
            Some(Sort {
                column: Column::Price,
                descending: true
            })
        );
        assert_eq!(Sort::after_click(second, Column::Price), None);
    }
}
