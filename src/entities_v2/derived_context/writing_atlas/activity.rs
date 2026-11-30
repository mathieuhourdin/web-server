use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Tz;
use diesel::{
    prelude::*,
    sql_types::{Array, Timestamp, Uuid as SqlUuid},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{model::AtlasSnapshot, persist};
use crate::entities_v2::error::{ErrorType, PpdcError};

const MAX_BUCKETS: usize = 366;
const MAX_SERIES: usize = 12;
const DEFAULT_DAYS: u64 = 90;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Bucket {
    #[default]
    Day,
    Week,
    Month,
}

impl Bucket {
    pub(super) fn start(self, date: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Day => Some(date),
            Self::Week => {
                date.checked_sub_days(Days::new(date.weekday().num_days_from_monday().into()))
            }
            Self::Month => date.with_day(1),
        }
    }

    fn next(self, start: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Day => start.checked_add_days(Days::new(1)),
            Self::Week => start.checked_add_days(Days::new(7)),
            Self::Month => start.checked_add_months(Months::new(1)),
        }
    }

    pub(super) fn dates(self, from: NaiveDate, to: NaiveDate) -> Result<Vec<NaiveDate>, PpdcError> {
        if from > to {
            return Err(bad_request("`from` must be <= `to`"));
        }
        let invalid_date = || bad_request("Date range is out of bounds");
        let mut current = self.start(from).ok_or_else(invalid_date)?;
        let end = self.start(to).ok_or_else(invalid_date)?;
        let mut dates = Vec::new();
        loop {
            dates.push(current);
            if current == end {
                return Ok(dates);
            }
            if dates.len() == MAX_BUCKETS {
                return Err(bad_request("Date range exceeds 366 buckets"));
            }
            current = self.next(current).ok_or_else(invalid_date)?;
        }
    }
}

#[derive(Deserialize)]
pub struct ActivityQuery {
    snapshot: DateTime<Utc>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    timezone: Option<String>,
    #[serde(default)]
    bucket: Bucket,
    series: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SeriesKind {
    Group,
    Domain,
}

type Selection<'a> = (&'a str, SeriesKind, &'a [Uuid]);

#[derive(Serialize)]
struct Series {
    id: String,
    kind: SeriesKind,
    counts: Vec<u32>,
}

#[derive(Serialize)]
pub(super) struct Activity {
    generated_at: DateTime<Utc>,
    from: NaiveDate,
    to: NaiveDate,
    timezone: &'static str,
    bucket: Bucket,
    buckets: Vec<NaiveDate>,
    total_counts: Vec<u32>,
    series: Vec<Series>,
}

#[derive(QueryableByName)]
struct ActivityTrace {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
}

fn bad_request(message: &str) -> PpdcError {
    PpdcError::new(400, ErrorType::ApiError, message.into())
}

fn pick_series<'a>(
    snapshot: &'a AtlasSnapshot,
    query: Option<&'a str>,
) -> Result<Vec<Selection<'a>>, PpdcError> {
    let mut selected = Vec::new();
    let mut seen = HashSet::new();
    for id in query
        .filter(|s| !s.is_empty())
        .into_iter()
        .flat_map(|s| s.split(','))
    {
        if selected.len() == MAX_SERIES {
            return Err(bad_request(
                "At most 12 Atlas group or domain IDs can be compared",
            ));
        }
        let id = id.trim();
        if !seen.insert(id) {
            return Err(bad_request("Atlas series IDs must be distinct"));
        }
        if let Some(group) = snapshot
            .groups
            .iter()
            .find(|group| group.id.as_deref() == Some(id))
        {
            selected.push((id, SeriesKind::Group, group.trace_ids.as_slice()));
        } else if let Some(domain) = snapshot.domains.iter().find(|domain| domain.id == id) {
            selected.push((id, SeriesKind::Domain, domain.trace_ids.as_slice()));
        } else {
            return Err(bad_request("Unknown Atlas group or domain ID"));
        }
    }
    Ok(selected)
}

impl Activity {
    fn count(&mut self, traces: Vec<ActivityTrace>, selected: &[Selection<'_>], timezone: Tz) {
        let mut membership = HashMap::<Uuid, Vec<usize>>::new();
        for (series, (_, _, members)) in selected.iter().enumerate() {
            for id in members.iter().copied() {
                let matches = membership.entry(id).or_default();
                if matches.last() != Some(&series) {
                    matches.push(series);
                }
            }
        }
        for trace in traces {
            let day = trace
                .finalized_at
                .and_utc()
                .with_timezone(&timezone)
                .date_naive();
            if !(self.from..=self.to).contains(&day) {
                continue;
            }
            let Some(bucket) = self.bucket.start(day) else {
                continue;
            };
            let Ok(index) = self.buckets.binary_search(&bucket) else {
                continue;
            };
            self.total_counts[index] += 1;
            if let Some(matches) = membership.get(&trace.id) {
                for &series in matches {
                    self.series[series].counts[index] += 1;
                }
            }
        }
    }
}

pub(super) fn read(
    conn: &mut PgConnection,
    user_id: Uuid,
    q: ActivityQuery,
) -> Result<Activity, PpdcError> {
    conn.build_transaction().repeatable_read().read_only().run(|conn| {
        let (snapshot, user_timezone) = persist::snapshot_for_read(conn, user_id, q.snapshot, false)?;
        let timezone = match q.timezone {
            Some(value) => value.parse::<Tz>().map_err(|_| bad_request("Invalid IANA timezone"))?,
            None => user_timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC),
        };
        let to = q.to.unwrap_or_else(|| Utc::now().with_timezone(&timezone).date_naive());
        let from = match q.from {
            Some(from) => from,
            None => to.checked_sub_days(Days::new(DEFAULT_DAYS - 1))
                .ok_or_else(|| bad_request("Date range is out of bounds"))?,
        };
        let buckets = q.bucket.dates(from, to)?;
        let selected = pick_series(&snapshot, q.series.as_deref())?;
        let ids = persist::included_trace_ids(&snapshot)?;
        let rows = diesel::sql_query(
            "SELECT id, finalized_at FROM writing_atlas_eligible_traces WHERE user_id=$1 AND id=ANY($2)",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Array<SqlUuid>, _>(&ids)
        .load::<ActivityTrace>(conn)?;
        if rows.len() != ids.len() {
            return Err(persist::snapshot_conflict("snapshot_refresh_pending", "Writing atlas must refresh before showing all traces"));
        }
        let zeros = vec![0; buckets.len()];
        let mut activity = Activity {
            generated_at: q.snapshot,
            from, to, timezone: timezone.name(), bucket: q.bucket, buckets,
            series: selected.iter().map(|(id, kind, _)| Series { id: (*id).to_owned(), kind: *kind, counts: zeros.clone() }).collect(),
            total_counts: zeros,
        };
        activity.count(rows, &selected, timezone);
        Ok(activity)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn buckets_follow_local_calendar_boundaries_and_are_bounded() {
        let from = date("2026-10-28");
        let to = date("2026-11-03");
        assert_eq!(
            Bucket::Week.dates(from, to).unwrap(),
            [date("2026-10-26"), date("2026-11-02")]
        );
        assert_eq!(
            Bucket::Month.dates(from, to).unwrap(),
            [date("2026-10-01"), date("2026-11-01")]
        );
        assert!(Bucket::Day.dates(date("2025-01-01"), to).is_err());
    }

    #[test]
    fn overlapping_series_use_one_total_per_trace_and_keep_zero_days() {
        let id = Uuid::from_u128(1);
        let snapshot: AtlasSnapshot = serde_json::from_value(json!({
            "model_revision":"test", "included_trace_count":3, "total_trace_count":3,
            "ungrouped_trace_count":2,
            "groups":[{"id":"g_01", "terms":[], "trace_ids":[id], "representative_trace_ids":[]}],
            "domains":[
                {"id":"d_01", "terms":[], "trace_ids":[id], "representative_trace_ids":[]},
                {"id":"d_02", "terms":[], "trace_ids":[id], "representative_trace_ids":[]}
            ],
        }))
        .unwrap();
        let selected = pick_series(&snapshot, Some("d_02,g_01,d_01")).unwrap();
        assert_eq!(selected[0].0, "d_02");
        assert!(pick_series(&snapshot, Some("d_02,d_02")).is_err());
        let from = date("2026-11-02");
        let to = date("2026-11-04");
        let timezone = chrono_tz::Europe::Paris;
        let mut activity = Activity {
            generated_at: Utc::now(),
            from,
            to,
            timezone: timezone.name(),
            bucket: Bucket::Day,
            buckets: Bucket::Day.dates(from, to).unwrap(),
            total_counts: vec![0; 3],
            series: selected
                .iter()
                .map(|(id, kind, _)| Series {
                    id: (*id).into(),
                    kind: *kind,
                    counts: vec![0; 3],
                })
                .collect(),
        };
        let trace = |id, day, hour| ActivityTrace {
            id,
            finalized_at: date(day).and_hms_opt(hour, 30, 0).unwrap(),
        };
        activity.count(
            vec![
                trace(id, "2026-11-01", 23),                 // Nov 2 in Paris.
                trace(Uuid::from_u128(2), "2026-11-03", 12), // Ungrouped but counted in the total.
                trace(Uuid::from_u128(3), "2026-11-04", 23), // Outside the requested local range.
            ],
            &selected,
            timezone,
        );
        assert_eq!(activity.total_counts, [1, 1, 0]);
        assert!(activity
            .series
            .iter()
            .all(|series| series.counts == [1, 0, 0]));
    }
}
