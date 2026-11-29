use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::dsl::sql;
use diesel::prelude::*;
use diesel::sql_types::{Nullable, Text, Timestamptz};
use serde_json::Value;
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::error::PpdcError;
use crate::entities_v2::records::trace_source_asset::TraceSourceAsset;
use crate::entities_v2::trace_mention::TraceMention;
use crate::schema::traces;

use super::model::{
    Trace, TraceComplementAudienceMode, TraceSharingSensitivity, TraceStatus, TraceType,
};

type TraceTuple = (
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
    String,
    String,
    NaiveDateTime,
    String,
    bool,
    Option<String>,
    Option<Uuid>,
    String,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<Uuid>,
    Uuid,
    String,
    String,
    i32,
    bool,
    Option<NaiveDateTime>,
    Option<NaiveDateTime>,
    NaiveDateTime,
    NaiveDateTime,
    Option<String>,
    Option<Uuid>,
);

fn tuple_to_trace(row: TraceTuple) -> Trace {
    let (
        id,
        derived_from_trace_id,
        continues_trace_id,
        parent_trace_id,
        complement_audience_mode,
        title,
        subtitle,
        interaction_date,
        content,
        is_encrypted,
        encryption_metadata_json,
        content_image_asset_id,
        sharing_sensitivity_raw,
        timeout_start_at,
        timeout_at,
        journal_id,
        user_id,
        trace_type_raw,
        status_raw,
        version_integer,
        is_blank,
        start_writing_at,
        finalized_at,
        created_at,
        updated_at,
        language_code,
        writing_template_id,
    ) = row;

    Trace {
        source_message_ids: None,
        id,
        derived_from_trace_id,
        continues_trace_id,
        continues_from: None,
        translation_message: None,
        parent_trace_id,
        complement_audience_mode: complement_audience_mode
            .as_deref()
            .map(TraceComplementAudienceMode::from_db),
        title,
        subtitle,
        interaction_date,
        content,
        is_encrypted,
        encryption_metadata: encryption_metadata_json
            .and_then(|json| serde_json::from_str::<Value>(&json).ok()),
        content_image_asset_id,
        sharing_sensitivity: TraceSharingSensitivity::from_db(&sharing_sensitivity_raw),
        timeout_start_at,
        timeout_at,
        journal_id,
        user_id,
        trace_type: TraceType::from_db(&trace_type_raw),
        status: TraceStatus::from_db(&status_raw),
        version_integer,
        is_blank,
        start_writing_at,
        finalized_at,
        created_at,
        updated_at,
        language_code,
        writing_template_id,
        plume: Default::default(),
        mentions: vec![],
        source_assets: vec![],
    }
}

impl Trace {
    pub fn find_full_traces_by_ids(ids: &[Uuid], pool: &DbPool) -> Result<Vec<Trace>, PpdcError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = pool.get()?;
        let rows = traces::table
            .filter(traces::id.eq_any(ids))
            .select((
                traces::id,
                traces::derived_from_trace_id,
                traces::continues_trace_id,
                traces::parent_trace_id,
                traces::complement_audience_mode,
                traces::title,
                traces::subtitle,
                traces::interaction_date,
                traces::content,
                traces::is_encrypted,
                sql::<Nullable<Text>>("encryption_metadata::text"),
                traces::content_image_asset_id,
                traces::sharing_sensitivity,
                sql::<Nullable<Timestamptz>>("timeout_start_at"),
                sql::<Nullable<Timestamptz>>("timeout_at"),
                traces::journal_id.nullable(),
                traces::user_id,
                traces::trace_type,
                traces::status,
                traces::version_integer,
                traces::is_blank,
                traces::start_writing_at,
                traces::finalized_at,
                traces::created_at,
                traces::updated_at,
                traces::language_code,
                traces::writing_template_id,
            ))
            .load::<TraceTuple>(&mut conn)?;
        drop(conn);

        let trace_ids = rows.iter().map(|row| row.0).collect::<Vec<_>>();
        let mut mentions_by_trace_id =
            TraceMention::find_active_users_by_trace_ids(&trace_ids, pool)?;
        let mut source_assets_by_trace_id =
            TraceSourceAsset::find_readable_by_trace_ids(&trace_ids, pool)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let mut trace = tuple_to_trace(row);
                trace.mentions = mentions_by_trace_id.remove(&trace.id).unwrap_or_default();
                trace.source_assets = source_assets_by_trace_id
                    .remove(&trace.id)
                    .unwrap_or_default();
                trace
            })
            .collect())
    }

    pub fn find_full_trace(id: Uuid, pool: &DbPool) -> Result<Trace, PpdcError> {
        let mut conn = pool.get()?;

        let row = traces::table
            .filter(traces::id.eq(id))
            .select((
                traces::id,
                traces::derived_from_trace_id,
                traces::continues_trace_id,
                traces::parent_trace_id,
                traces::complement_audience_mode,
                traces::title,
                traces::subtitle,
                traces::interaction_date,
                traces::content,
                traces::is_encrypted,
                sql::<Nullable<Text>>("encryption_metadata::text"),
                traces::content_image_asset_id,
                traces::sharing_sensitivity,
                sql::<Nullable<Timestamptz>>("timeout_start_at"),
                sql::<Nullable<Timestamptz>>("timeout_at"),
                traces::journal_id.nullable(),
                traces::user_id,
                traces::trace_type,
                traces::status,
                traces::version_integer,
                traces::is_blank,
                traces::start_writing_at,
                traces::finalized_at,
                traces::created_at,
                traces::updated_at,
                traces::language_code,
                traces::writing_template_id,
            ))
            .first::<TraceTuple>(&mut conn)?;

        let mut trace = tuple_to_trace(row);
        drop(conn);
        trace.mentions = TraceMention::find_active_users_for_trace(trace.id, pool)?;
        trace.source_assets = TraceSourceAsset::find_readable_for_trace(trace.id, pool)?;
        Ok(trace)
    }
}
