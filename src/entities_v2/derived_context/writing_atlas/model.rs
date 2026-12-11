use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const MODEL_REVISION: &str = "BAAI/bge-m3@5617a9f61b028005a4858fdac845db406aefb181/v1";
pub(super) const DIMENSIONS: usize = 1024;
pub(super) const FINE_GROUPING_REVISION: &str = "hdbscan+residual-leiden/v1";
pub(super) const FINE_GROUP_LABEL_REVISION: &str = "body-support/v1";
pub(super) const MAX_CLUSTER_TRACES: i64 = 2_000;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AtlasGroup {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub terms: Vec<String>,
    pub trace_ids: Vec<Uuid>,
    pub representative_trace_ids: Vec<Uuid>,
    pub ranked_traces: Option<Vec<RankedTrace>>,
    pub title: Option<String>,
    pub fallback_title: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AtlasDomain {
    pub id: String,
    pub terms: Vec<String>,
    pub trace_ids: Vec<Uuid>,
    pub representative_trace_ids: Vec<Uuid>,
    pub title: Option<String>,
    pub summary: Option<String>,
    #[serde(default)]
    pub related_groups: Vec<DomainGroupLink>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct DomainGroupLink {
    pub group_id: String,
    pub shared_trace_count: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct RankedTrace {
    pub trace_id: Uuid,
    pub centrality: f64,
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
    #[serde(default, skip_serializing)]
    pub ungrouped_trace_ids: Vec<Uuid>,
    #[serde(default, skip_serializing)]
    pub umap: Option<Vec<UmapPoint>>,
    #[serde(default, skip_serializing)]
    pub umap_attempted: bool,
    pub groups: Vec<AtlasGroup>,
    #[serde(default)]
    pub group_display_order: Vec<String>,
    #[serde(default)]
    pub domains: Vec<AtlasDomain>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct UmapPoint {
    pub trace_id: Uuid,
    pub x: f64,
    pub y: f64,
}

impl AtlasSnapshot {
    pub fn stored_value(&self) -> serde_json::Result<serde_json::Value> {
        let mut value = serde_json::to_value(self)?;
        value["fine_grouping_revision"] = serde_json::json!(FINE_GROUPING_REVISION);
        value["fine_group_label_revision"] = serde_json::json!(FINE_GROUP_LABEL_REVISION);
        value["ungrouped_trace_ids"] = serde_json::to_value(&self.ungrouped_trace_ids)?;
        value["umap"] = serde_json::to_value(&self.umap)?;
        value["umap_attempted"] = serde_json::to_value(self.umap_attempted)?;
        Ok(value)
    }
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
        let mut reused = HashSet::new();
        for domain in &mut self.domains {
            let members: HashSet<_> = domain.trace_ids.iter().collect();
            let previous = previous.domains.iter().enumerate().find(|(index, old)| {
                if reused.contains(index) || old.title.is_none() || old.summary.is_none() {
                    return false;
                }
                let evidence = old
                    .representative_trace_ids
                    .iter()
                    .filter(|id| domain.representative_trace_ids.contains(id))
                    .count();
                let shared = old
                    .trace_ids
                    .iter()
                    .filter(|id| members.contains(id))
                    .count();
                // Don't rename a domain for small changes in membership or its representative set.
                evidence * 2
                    >= old
                        .representative_trace_ids
                        .len()
                        .max(domain.representative_trace_ids.len())
                    && shared * 5 >= 4 * (members.len() + old.trace_ids.len() - shared)
            });
            if let Some((index, previous)) = previous {
                reused.insert(index);
                domain.title.clone_from(&previous.title);
                domain.summary.clone_from(&previous.summary);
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

#[cfg(test)]
mod tests {
    use super::{AtlasGroup, AtlasSnapshot};
    use serde_json::json;

    #[test]
    fn old_groups_are_readable_without_a_ranking() {
        let group: AtlasGroup = serde_json::from_value(json!({
            "terms": [],
            "trace_ids": [],
            "representative_trace_ids": [],
            "title": "Existing title"
        }))
        .unwrap();
        assert!(group.ranked_traces.is_none());
        assert!(group.fallback_title.is_none());
        let response = serde_json::to_value(group).unwrap();
        assert_eq!(response["ranked_traces"], json!(null));
        assert_eq!(response["title"], "Existing title");
    }

    #[test]
    fn old_snapshots_default_to_no_domains_or_display_order() {
        let snapshot: AtlasSnapshot = serde_json::from_value(json!({
            "model_revision": "existing", "total_trace_count": 1, "included_trace_count": 1,
            "ungrouped_trace_count": 1, "groups": []
        }))
        .unwrap();
        let stored = snapshot.stored_value().unwrap();
        assert_eq!(stored["domains"], json!([]));
        assert_eq!(stored["group_display_order"], json!([]));
    }
}
