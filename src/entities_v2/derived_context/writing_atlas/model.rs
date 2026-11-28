use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(super) const MODEL_REVISION: &str = "BAAI/bge-m3@5617a9f61b028005a4858fdac845db406aefb181/v1";
pub(super) const DIMENSIONS: usize = 1024;
pub(super) const MAX_CLUSTER_TRACES: i64 = 2_000;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AtlasGroup {
    pub terms: Vec<String>,
    pub trace_ids: Vec<Uuid>,
    pub representative_trace_ids: Vec<Uuid>,
    pub title: Option<String>,
    pub summary: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AtlasDescription {
    pub title: String,
    pub summary: String,
}

impl AtlasDescription {
    pub fn normalized(self) -> Option<Self> {
        let title = self.title.trim().to_owned();
        let summary = self.summary.trim().to_owned();
        if !(1..=100).contains(&title.chars().count())
            || !(1..=500).contains(&summary.chars().count())
        {
            return None;
        }
        Some(Self { title, summary })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct AtlasSnapshot {
    pub model_revision: String,
    pub total_trace_count: i64,
    pub included_trace_count: usize,
    pub ungrouped_trace_count: usize,
    pub groups: Vec<AtlasGroup>,
}

impl AtlasSnapshot {
    pub fn reuse_descriptions(&mut self, previous: AtlasSnapshot) {
        fn key(ids: &[Uuid]) -> Vec<Uuid> {
            let mut key = ids.to_vec();
            key.sort_unstable();
            key
        }
        let descriptions: HashMap<_, _> = previous
            .groups
            .into_iter()
            .filter_map(|group| {
                Some((
                    key(&group.representative_trace_ids),
                    (group.title?, group.summary?),
                ))
            })
            .collect();
        for group in &mut self.groups {
            if let Some((title, summary)) = descriptions.get(&key(&group.representative_trace_ids))
            {
                group.title = Some(title.clone());
                group.summary = Some(summary.clone());
            }
        }
    }
}

#[derive(Serialize)]
pub struct AtlasResponse {
    pub enabled: bool,
    pub generated_at: Option<DateTime<Utc>>,
    pub(super) atlas: Option<AtlasSnapshot>,
}
