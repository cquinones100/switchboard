//! The Usage view as the protocol gives it: the limits, today's tabs and,
//! for a frontend on the computer, what each tab, session and service used
//! through today and the week, for it to chart. All of it comes from the
//! model the board in a terminal draws (src/usage/charts.rs), worked out off
//! the server's task.

use indexmap::IndexMap;
use jiff::ToSpan;
use switchboard_protocol as wire;
use switchboard_protocol::state as is;

use super::limits::Audience;
use crate::mission::views::View;
use crate::remote::views;
use crate::requests::Tally;
use crate::usage::charts::{self, Limit, Model, SessionSpend, SpanSpend};
use crate::util;

fn limit_of(limit: &Limit) -> is::Limit {
    is::Limit {
        key: limit.key.clone(),
        name: limit.name.clone(),
        used: limit.used,
        resets_at: (limit.resets_at > 0).then_some(limit.resets_at * 1000),
        pace: limit.pace,
        state: if limit.used >= 100.0 {
            is::LimitState::Reached
        } else if views::limit_needs(limit) {
            is::LimitState::Near
        } else {
            is::LimitState::Fine
        },
    }
}

fn number_of(index: usize) -> Option<u32> {
    u32::try_from(index).ok().filter(|n| *n > 0)
}

fn counted(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub(crate) fn usage_of(audience: Audience, view: &View) -> Option<is::Usage> {
    let model = charts::model_of(&view.data.items)?;
    let spenders = model.today.tabs.iter().filter(|t| t.spent > 0.0);
    Some(is::Usage {
        limits: model.limits.iter().map(limit_of).collect(),
        spent_today: model.today.total,
        spent_this_week: model.week.total,
        tabs: spenders
            .map(|t| is::Spender {
                tab: t.tab.map(wire::TabId),
                number: number_of(t.index),
                name: t.name.clone(),
                spent: t.spent,
            })
            .collect(),
        charts: (audience == Audience::Full).then(|| {
            let read_at = view.data.at.unwrap_or_else(util::now_ms);
            charts_of(&model, read_at)
        }),
    })
}

/// The Usage view's line: the fullest limit and what was spent today.
pub(super) fn line_of(usage: &is::Usage) -> String {
    let spent = format!("${:.2} today", usage.spent_today);
    let fullest = usage.limits.iter().max_by(|a, b| a.used.total_cmp(&b.used));
    match fullest {
        Some(l) => format!("{} {}% · {spent}", l.name, l.used.round() as i64),
        None => spent,
    }
}

fn charts_of(model: &Model, now_ms: i64) -> is::UsageCharts {
    let quarters = (0_i64..).map(|i| model.today.start_ms + i * model.today.bin_ms);
    let quarters = quarters.take(model.today.bins.len()).collect();
    let days = days_to(now_ms);
    let requests = model.requests.as_ref();
    let by_day = requests.map(|(_, week)| requests_of(week, days.clone()));
    let by_hour = requests.zip(by_day.as_ref()).map(|((today, _), week)| {
        let whole_day = named_as(week, requests_of(today, hours_to(now_ms)));
        since_the_first(whole_day, model.today.start_ms)
    });
    is::UsageCharts {
        today: span_of(&model.today, quarters, by_hour),
        week: span_of(&model.week, days, by_day),
    }
}

/// When each of the last seven days started, the oldest first, by the
/// calendar as the model counts them.
fn days_to(now_ms: i64) -> Vec<i64> {
    let now = util::local_at_ms(now_ms);
    let days = (0_i64..7).rev().filter_map(|back| {
        let date = now.date().checked_sub(back.days()).ok()?;
        let start = date.to_zoned(now.time_zone().clone()).ok()?;
        Some(start.timestamp().as_millisecond())
    });
    days.collect()
}

/// When each hour of the day has started so far, by the clock as the
/// requests are counted.
fn hours_to(now_ms: i64) -> Vec<i64> {
    let now = util::local_at_ms(now_ms);
    let hours = (0..=now.hour()).filter_map(|hour| {
        let start = now.date().at(hour, 0, 0, 0);
        let start = start.to_zoned(now.time_zone().clone()).ok()?;
        Some(start.timestamp().as_millisecond())
    });
    hours.collect()
}

fn span_of(span: &SpanSpend, steps: Vec<i64>, requests: Option<is::Requests>) -> is::UsageSpan {
    let tabs = span.tabs.iter().filter(|t| t.spent > 0.0);
    is::UsageSpan {
        spent: span.total,
        steps,
        tabs: tabs
            .map(|t| is::TabUse {
                id: tab_item(&t.key),
                tab: t.tab.map(wire::TabId),
                number: number_of(t.index),
                name: t.name.clone(),
                spent: t.spent,
                since: t.first_ms,
                rate: t.rate,
            })
            .collect(),
        sessions: span.sessions.iter().map(session_of).collect(),
        requests,
    }
}

fn tab_item(key: &str) -> wire::ItemId {
    wire::ItemId(format!("tab:{key}"))
}

fn session_of(session: &SessionSpend) -> is::SessionUse {
    let title = session.title.as_ref().unwrap_or(&session.tab_name);
    is::SessionUse {
        id: wire::ItemId(format!("session:{}", session.id)),
        title: title.clone(),
        ran_in: tab_item(&session.tab_key),
        tab: session.tab.map(wire::TabId),
        tab_name: session.tab_name.clone(),
        spent: session.spent,
        since: session.first_ms,
        rate: session.rate,
        turns: session.turns.map(counted),
        models: session
            .models
            .iter()
            .map(|(name, spent)| is::ModelUse {
                name: name.clone(),
                spent: *spent,
            })
            .collect(),
        context: session.context,
        steps: session
            .bins
            .iter()
            .map(|(bin, spent)| is::StepSpent {
                step: counted(*bin),
                spent: *spent,
            })
            .collect(),
    }
}

fn requests_of(tally: &Tally, steps: Vec<i64>) -> is::Requests {
    let services = tally.services.iter().map(|s| is::ServiceUse {
        id: wire::ItemId(format!("requests:{}", s.service)),
        name: s.service.clone(),
        count: counted(s.total),
        protocols: by_count(&s.protocols),
        sources: by_count(&s.sources),
        steps: (0..steps.len())
            .map(|at| s.by_time.get(at).map_or(0, |n| counted(*n)))
            .collect(),
    });
    let services = services.collect();
    is::Requests { steps, services }
}

/// Today's requests by the week's names, since a day's tally may write a
/// service in another case.
fn named_as(week: &is::Requests, mut today: is::Requests) -> is::Requests {
    for service in &mut today.services {
        let mut of_week = week.services.iter();
        if let Some(same) = of_week.find(|s| s.name.eq_ignore_ascii_case(&service.name)) {
            (service.id, service.name) = (same.id.clone(), same.name.clone());
        }
    }
    today
}

fn by_count(counts: &IndexMap<String, usize>) -> Vec<is::Counted> {
    let mut all: Vec<is::Counted> = counts
        .iter()
        .map(|(name, n)| is::Counted {
            name: name.clone(),
            count: counted(*n),
        })
        .collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.count));
    all
}

/// Today's requests without the hours before both the first of them and the
/// day's first spend.
fn since_the_first(mut requests: is::Requests, spend_starts: i64) -> is::Requests {
    let is_used = |at: &usize| requests.services.iter().any(|s| s.steps[*at] > 0);
    let used = (0..requests.steps.len()).find(is_used);
    let spent = requests.steps.iter().position(|at| *at >= spend_starts);
    let first = used.into_iter().chain(spent).min().unwrap_or(0);
    requests.steps.drain(..first);
    for service in &mut requests.services {
        service.steps.drain(..first);
    }
    requests
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::requests::ServiceCount;

    fn tally(service: &str, by_time: Vec<usize>) -> Tally {
        Tally {
            total: by_time.iter().sum(),
            services: vec![ServiceCount {
                service: service.into(),
                total: by_time.iter().sum(),
                protocols: [("REST".to_string(), 2), ("GraphQL".to_string(), 3)].into(),
                by_time,
                sources: IndexMap::new(),
            }],
            protocols: IndexMap::new(),
        }
    }

    #[test]
    fn a_service_is_one_whatever_case_each_tally_writes_it_in() {
        let week = requests_of(&tally("GitHub", vec![4]), vec![0]);
        let today = named_as(&week, requests_of(&tally("github", vec![1]), vec![0]));
        assert_eq!(today.services[0].id, week.services[0].id);
        assert_eq!(today.services[0].name, "GitHub");
    }

    #[test]
    fn todays_requests_start_at_the_first_or_at_the_first_spend() {
        let now = util::local_now().date().at(14, 5, 0, 0);
        let now = now.to_zoned(jiff::tz::TimeZone::system()).unwrap();
        let hours = hours_to(now.timestamp().as_millisecond());
        assert_eq!(hours.len(), 15);
        let mut by_time = vec![0; 24];
        by_time[10] = 3;
        by_time[14] = 2;
        let tally = tally("GitHub", by_time);
        let first_at = |start: i64| since_the_first(requests_of(&tally, hours.clone()), start);
        let requests = first_at(hours[12]);
        assert_eq!(requests.steps, hours[10..]);
        let service = &requests.services[0];
        assert_eq!(service.steps, [3, 0, 0, 0, 2]);
        assert_eq!(service.protocols[0].name, "GraphQL");
        assert_eq!(first_at(hours[9]).services[0].steps, [0, 3, 0, 0, 0, 2]);
    }
}
