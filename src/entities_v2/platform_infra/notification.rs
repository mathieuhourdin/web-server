use chrono::{NaiveDate, NaiveDateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{Array, Nullable, Uuid as SqlUuid};
use std::collections::HashSet;
use tracing::{info, warn};
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::{
    analysis_summary::AnalysisSummary,
    error::PpdcError,
    landscape_analysis::LandscapeAnalysis,
    message::{Message, MessageReaction},
    post::{Post, PostStatus},
    relationship::Relationship,
    trace::Trace,
    user::{User, UserPrincipalType},
};
use crate::environment;

use super::{
    mailer::{self, NewOutboundEmail, OutboundEmailProvider},
    push,
};

fn enqueue_received_message_notification_email(
    message: &Message,
    pool: &DbPool,
) -> Result<Option<Uuid>, PpdcError> {
    let sender = User::find(&message.sender_user_id, pool)?;
    let recipient = User::find(&message.direct_recipient()?, pool)?;
    if sender.principal_type != UserPrincipalType::Human
        || recipient.principal_type != UserPrincipalType::Human
        || recipient.email.trim().is_empty()
        || sender.id == recipient.id
        || !recipient.allows_instant_received_message_email()
    {
        return Ok(None);
    }

    let conversation_url = if let Some(post_id) = message.post_id {
        let post = Post::find_full(post_id, pool)?;
        let source_trace = post
            .source_trace_id
            .map(|trace_id| Trace::find_full_trace(trace_id, pool))
            .transpose()?;
        let source_journal_id = source_trace.as_ref().and_then(|trace| trace.journal_id);
        let sender_is_owner = sender.id == post.user_id;

        if sender_is_owner {
            source_journal_id.map(|journal_id| {
                format!(
                    "{}/me/conversation?journal_id={}&post_id={}&view=post_chat&recipient_user_id={}",
                    environment::get_app_base_url().trim_end_matches('/'),
                    journal_id,
                    post_id,
                    sender.id
                )
            })
        } else {
            source_trace
                .and_then(|trace| {
                    trace.journal_id.map(|journal_id| {
                        format!(
                            "{}/me/conversation?journal_id={}&trace_id={}&view=trace_chat&recipient_user_id={}",
                            environment::get_app_base_url().trim_end_matches('/'),
                            journal_id,
                            trace.id,
                            sender.id
                        )
                    })
                })
                .or_else(|| {
                    source_journal_id.map(|journal_id| {
                        format!(
                            "{}/me/conversation?journal_id={}&post_id={}&view=post_chat&recipient_user_id={}",
                            environment::get_app_base_url().trim_end_matches('/'),
                            journal_id,
                            post_id,
                            sender.id
                        )
                    })
                })
        }
    } else {
        message
            .trace_id
            .as_ref()
            .map(|trace_id| {
                Trace::find_full_trace(*trace_id, pool)
                    .ok()
                    .and_then(|trace| {
                        trace.journal_id.map(|journal_id| {
                            format!(
                                "{}/me/conversation?journal_id={}&trace_id={}&view=trace_chat&recipient_user_id={}",
                                environment::get_app_base_url().trim_end_matches('/'),
                                journal_id,
                                trace_id,
                                sender.id
                            )
                        })
                    })
            })
            .flatten()
    };

    let template = mailer::message_received_email(
        &recipient.display_name(),
        &sender.display_name(),
        &message.notification_text(),
        conversation_url.as_deref(),
    );
    let email = NewOutboundEmail::new(
        Some(recipient.id),
        "USER_MESSAGE_RECEIVED".to_string(),
        Some("MESSAGE".to_string()),
        Some(message.id),
        recipient.email,
        crate::environment::get_resend_from_email(),
        template.subject,
        template.text_body,
        template.html_body,
        OutboundEmailProvider::Resend,
        Some(Utc::now().naive_utc()),
    )
    .create(pool)?;

    Ok(Some(email.id))
}

fn notification_preview(content: &str, max_chars: usize) -> String {
    let trimmed = content.trim();
    let preview = trimmed.chars().take(max_chars).collect::<String>();
    if trimmed.chars().count() > max_chars {
        format!("{}...", preview)
    } else {
        preview
    }
}

fn enqueue_weekly_recap_feedback_email(
    analysis: &LandscapeAnalysis,
    summary: &AnalysisSummary,
    feedback: &Message,
    pool: &DbPool,
) -> Result<Option<Uuid>, PpdcError> {
    let recipient = User::find(&analysis.user_id, pool)?;
    if recipient.email.trim().is_empty() || !recipient.allows_mentor_feedback_email() {
        return Ok(None);
    }
    let mentor = User::find(&feedback.sender_user_id, pool)?;
    let recap_url = format!(
        "{}/me/home?feedback=open&analysis_id={}",
        environment::get_app_base_url().trim_end_matches('/'),
        analysis.id
    );
    let template = mailer::weekly_recap_email(
        &recipient.display_name(),
        &mentor.display_name(),
        &feedback.title,
        &notification_preview(&feedback.content, 220),
        &summary.title,
        &notification_preview(&summary.short_content, 180),
        &recap_url,
    );
    let email = NewOutboundEmail::new(
        Some(recipient.id),
        "WEEKLY_RECAP_FEEDBACK_EMAIL".to_string(),
        Some("LANDSCAPE_ANALYSIS".to_string()),
        Some(analysis.id),
        recipient.email,
        crate::environment::get_resend_from_email(),
        template.subject,
        template.text_body,
        template.html_body,
        OutboundEmailProvider::Resend,
        Some(Utc::now().naive_utc()),
    )
    .create(pool)?;
    Ok(Some(email.id))
}

pub fn spawn_message_received_notification(message: Message, pool: DbPool) {
    let Some(recipient_user_id) = message.recipient_user_id else {
        crate::entities_v2::social::conversation::service::spawn_group_notification(message, pool);
        return;
    };
    if message.sender_user_id == recipient_user_id {
        return;
    }

    tokio::spawn(async move {
        if !crate::entities_v2::social::conversation::service::notification_recipients(
            &message, &pool,
        )
        .map(|ids| ids.contains(&recipient_user_id))
        .unwrap_or(false)
        {
            return;
        }
        let mut push_sent = false;
        match push::message_received_notification(&message, &pool).await {
            Ok(notification) => {
                match push::send_to_user(recipient_user_id, notification, &pool).await {
                    Ok(result) => {
                        push_sent = result.any_sent();
                        info!(
                            target: "notification",
                            message_id = %message.id,
                            recipient_user_id = %recipient_user_id,
                            push_attempted_count = result.attempted_count,
                            push_sent_count = result.sent_count,
                            "message_received_push_dispatch_completed"
                        );
                    }
                    Err(err) => {
                        warn!(
                            target: "notification",
                            message_id = %message.id,
                            recipient_user_id = %recipient_user_id,
                            error = %err.message,
                            "message_received_push_dispatch_failed"
                        );
                    }
                }
            }
            Err(err) => {
                warn!(
                    target: "notification",
                    message_id = %message.id,
                    recipient_user_id = %recipient_user_id,
                    error = %err.message,
                    "message_received_push_build_failed"
                );
            }
        }

        if push_sent {
            return;
        }

        match enqueue_received_message_notification_email(&message, &pool) {
            Ok(Some(email_id)) => {
                if let Err(err) = mailer::process_pending_emails(vec![email_id], &pool).await {
                    warn!(
                        target: "notification",
                        message_id = %message.id,
                        recipient_user_id = %recipient_user_id,
                        email_id = %email_id,
                        error = %err.message,
                        "message_received_email_processing_failed"
                    );
                }
            }
            Ok(None) => {}
            Err(err) => {
                warn!(
                    target: "notification",
                    message_id = %message.id,
                    recipient_user_id = %recipient_user_id,
                    error = %err.message,
                    "message_received_email_enqueue_failed"
                );
            }
        }
    });
}

pub fn spawn_trace_plume_received_notification(trace: Trace, actor_user_id: Uuid, pool: DbPool) {
    if trace.user_id == actor_user_id {
        return;
    }
    tokio::spawn(async move {
        let result = async {
            let recipient = User::find(&trace.user_id, &pool)?;
            if recipient.principal_type != UserPrincipalType::Human
                || crate::entities_v2::user_block::UserBlock::exists_in_either_direction(
                    actor_user_id,
                    recipient.id,
                    &pool,
                )?
            {
                return Ok::<_, PpdcError>(push::PushDispatchResult::default());
            }
            let notification =
                push::trace_plume_received_notification(&trace, actor_user_id, &pool).await?;
            push::send_to_mobile_user(recipient.id, notification, &pool).await
        }
        .await;
        match result {
            Ok(result) => info!(
                target: "notification", trace_id = %trace.id, actor_user_id = %actor_user_id,
                recipient_user_id = %trace.user_id,
                push_attempted_count = result.attempted_count, push_sent_count = result.sent_count,
                "trace_plume_push_dispatch_completed"
            ),
            Err(err) => warn!(
                target: "notification", trace_id = %trace.id, actor_user_id = %actor_user_id,
                recipient_user_id = %trace.user_id, error = %err.message,
                "trace_plume_push_dispatch_failed"
            ),
        }
    });
}

pub fn spawn_message_reaction_notification(
    message: Message,
    reaction: MessageReaction,
    pool: DbPool,
) {
    let recipient_user_id = if reaction.user_id == message.sender_user_id {
        let Some(id) = message.recipient_user_id else {
            return;
        };
        id
    } else {
        message.sender_user_id
    };
    if recipient_user_id == reaction.user_id {
        return;
    }
    if !crate::entities_v2::social::conversation::service::reaction_notification_allowed(
        &message,
        reaction.user_id,
        recipient_user_id,
        &pool,
    )
    .unwrap_or(false)
    {
        return;
    }

    tokio::spawn(async move {
        match push::message_reaction_notification(&message, &reaction, &pool).await {
            Ok(notification) => {
                if !crate::entities_v2::social::conversation::service::reaction_notification_allowed(&message,reaction.user_id,recipient_user_id,&pool).unwrap_or(false){return;}
                match push::send_to_user(recipient_user_id, notification, &pool).await {
                    Ok(result) => info!(
                        target: "notification",
                        message_id = %message.id,
                        reaction_id = %reaction.id,
                        recipient_user_id = %recipient_user_id,
                        push_attempted_count = result.attempted_count,
                        push_sent_count = result.sent_count,
                        "message_reaction_push_dispatch_completed"
                    ),
                    Err(err) => warn!(
                        target: "notification",
                        message_id = %message.id,
                        reaction_id = %reaction.id,
                        recipient_user_id = %recipient_user_id,
                        error = %err.message,
                        "message_reaction_push_dispatch_failed"
                    ),
                }
            }
            Err(err) => warn!(
                target: "notification",
                message_id = %message.id,
                reaction_id = %reaction.id,
                recipient_user_id = %recipient_user_id,
                error = %err.message,
                "message_reaction_push_build_failed"
            ),
        }
    });
}

pub fn spawn_weekly_recap_feedback_notification(
    analysis: LandscapeAnalysis,
    summary: AnalysisSummary,
    feedback: Message,
    pool: DbPool,
) {
    let Some(feedback_recipient) = feedback.recipient_user_id else {
        return;
    };
    tokio::spawn(async move {
        if !crate::entities_v2::social::conversation::service::notification_recipients(
            &feedback, &pool,
        )
        .map(|ids| ids.contains(&feedback_recipient))
        .unwrap_or(false)
        {
            return;
        }

        let push_sent = match push::message_received_notification(&feedback, &pool).await {
            Ok(notification) => {
                match push::send_to_user(feedback_recipient, notification, &pool).await {
                    Ok(result) => {
                        info!(
                            target: "notification",
                            analysis_id = %analysis.id,
                            message_id = %feedback.id,
                            recipient_user_id = ?feedback.recipient_user_id,
                            push_attempted_count = result.attempted_count,
                            push_sent_count = result.sent_count,
                            "weekly_recap_feedback_push_dispatch_completed"
                        );
                        result.any_sent()
                    }
                    Err(err) => {
                        warn!(
                            target: "notification",
                            analysis_id = %analysis.id,
                            message_id = %feedback.id,
                            recipient_user_id = ?feedback.recipient_user_id,
                            error = %err.message,
                            "weekly_recap_feedback_push_dispatch_failed"
                        );
                        false
                    }
                }
            }
            Err(err) => {
                warn!(
                    target: "notification",
                    analysis_id = %analysis.id,
                    message_id = %feedback.id,
                    error = %err.message,
                    "weekly_recap_feedback_push_build_failed"
                );
                false
            }
        };

        if push_sent {
            return;
        }

        match enqueue_weekly_recap_feedback_email(&analysis, &summary, &feedback, &pool) {
            Ok(Some(email_id)) => {
                if let Err(err) = mailer::process_pending_emails(vec![email_id], &pool).await {
                    warn!(
                        target: "notification",
                        analysis_id = %analysis.id,
                        message_id = %feedback.id,
                        email_id = %email_id,
                        error = %err.message,
                        "weekly_recap_feedback_email_processing_failed"
                    );
                }
            }
            Ok(None) => {
                info!(
                    target: "notification",
                    analysis_id = %analysis.id,
                    message_id = %feedback.id,
                    recipient_user_id = ?feedback.recipient_user_id,
                    "weekly_recap_feedback_email_skipped"
                );
            }
            Err(err) => {
                warn!(
                    target: "notification",
                    analysis_id = %analysis.id,
                    message_id = %feedback.id,
                    recipient_user_id = ?feedback.recipient_user_id,
                    error = %err.message,
                    "weekly_recap_feedback_email_enqueue_failed"
                );
            }
        }
    });
}

/// Daily recaps retain their scheduled email delivery. This sends only the immediate mobile push
/// when a mentor feedback message has been generated.
pub fn spawn_daily_recap_feedback_push_notification(
    analysis: LandscapeAnalysis,
    feedback: Message,
    pool: DbPool,
) {
    let Some(feedback_recipient) = feedback.recipient_user_id else {
        return;
    };
    tokio::spawn(async move {
        if !crate::entities_v2::social::conversation::service::notification_recipients(
            &feedback, &pool,
        )
        .map(|ids| ids.contains(&feedback_recipient))
        .unwrap_or(false)
        {
            return;
        }

        match push::message_received_notification(&feedback, &pool).await {
            Ok(notification) => {
                match push::send_to_user(feedback_recipient, notification, &pool).await {
                    Ok(result) => info!(
                        target: "notification",
                        analysis_id = %analysis.id,
                        message_id = %feedback.id,
                        recipient_user_id = ?feedback.recipient_user_id,
                        push_attempted_count = result.attempted_count,
                        push_sent_count = result.sent_count,
                        "daily_recap_feedback_push_dispatch_completed"
                    ),
                    Err(err) => warn!(
                        target: "notification",
                        analysis_id = %analysis.id,
                        message_id = %feedback.id,
                        recipient_user_id = ?feedback.recipient_user_id,
                        error = %err.message,
                        "daily_recap_feedback_push_dispatch_failed"
                    ),
                }
            }
            Err(err) => warn!(
                target: "notification",
                analysis_id = %analysis.id,
                message_id = %feedback.id,
                error = %err.message,
                "daily_recap_feedback_push_build_failed"
            ),
        }
    });
}

pub fn spawn_follow_request_received_push_notification(relationship: Relationship, pool: DbPool) {
    tokio::spawn(async move {
        let notification =
            match push::follow_request_received_notification(&relationship, &pool).await {
                Ok(notification) => notification,
                Err(err) => {
                    warn!(
                        target: "notification",
                        relationship_id = %relationship.id,
                        error = %err.message,
                        "follow_request_received_push_build_failed"
                    );
                    return;
                }
            };

        match push::send_to_user(relationship.target_user_id, notification, &pool).await {
            Ok(result) => info!(
                target: "notification",
                relationship_id = %relationship.id,
                recipient_user_id = %relationship.target_user_id,
                push_attempted_count = result.attempted_count,
                push_sent_count = result.sent_count,
                "follow_request_received_push_dispatch_completed"
            ),
            Err(err) => warn!(
                target: "notification",
                relationship_id = %relationship.id,
                recipient_user_id = %relationship.target_user_id,
                error = %err.message,
                "follow_request_received_push_dispatch_failed"
            ),
        }
    });
}

pub fn spawn_follow_request_accepted_push_notification(relationship: Relationship, pool: DbPool) {
    tokio::spawn(async move {
        let notification =
            match push::follow_request_accepted_notification(&relationship, &pool).await {
                Ok(notification) => notification,
                Err(err) => {
                    warn!(
                        target: "notification",
                        relationship_id = %relationship.id,
                        error = %err.message,
                        "follow_request_accepted_push_build_failed"
                    );
                    return;
                }
            };

        match push::send_to_user(relationship.requester_user_id, notification, &pool).await {
            Ok(result) => info!(
                target: "notification",
                relationship_id = %relationship.id,
                recipient_user_id = %relationship.requester_user_id,
                push_attempted_count = result.attempted_count,
                push_sent_count = result.sent_count,
                "follow_request_accepted_push_dispatch_completed"
            ),
            Err(err) => warn!(
                target: "notification",
                relationship_id = %relationship.id,
                recipient_user_id = %relationship.requester_user_id,
                error = %err.message,
                "follow_request_accepted_push_dispatch_failed"
            ),
        }
    });
}

pub fn record_post_distribution_push_delivery(
    post: &Post,
    recipient_user_id: Uuid,
    pool: &DbPool,
) -> Result<(), PpdcError> {
    let mut conn = pool.get()?;
    diesel::sql_query(
        "UPDATE post_distribution_recipients SET push_status='SENT',push_sent_at=NOW()
        WHERE distribution_event_id=$1 AND user_id=$2",
    )
    .bind::<Nullable<SqlUuid>, _>(post.last_distribution_event_id)
    .bind::<SqlUuid, _>(recipient_user_id)
    .execute(&mut conn)?;
    Ok(())
}

pub fn successfully_pushed_post_ids(
    recipient_user_id: Uuid,
    post_ids: &[Uuid],
    pool: &DbPool,
) -> Result<HashSet<Uuid>, PpdcError> {
    #[derive(QueryableByName)]
    struct PushedPost {
        #[diesel(sql_type = SqlUuid)]
        post_id: Uuid,
    }
    if post_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut conn = pool.get()?;
    Ok(diesel::sql_query(
        "SELECT p.id AS post_id FROM posts p JOIN post_distribution_recipients r ON r.distribution_event_id=p.last_distribution_event_id
        WHERE p.publication_channel_id IS NULL AND r.user_id=$1 AND p.id=ANY($2) AND r.push_status='SENT'",
    )
    .bind::<SqlUuid, _>(recipient_user_id)
    .bind::<Array<SqlUuid>, _>(post_ids)
    .load::<PushedPost>(&mut conn)?
    .into_iter()
    .map(|row| row.post_id)
    .collect())
}

pub fn spawn_post_published_push_notification(
    post: Post,
    excluded_recipient_ids: Vec<Uuid>,
    pool: DbPool,
) {
    if post.status != PostStatus::Published
        || post.source_ref().is_none()
        || post.notification_mode
            == crate::entities_v2::post::notifications::PostNotificationMode::None
    {
        return;
    }

    tokio::spawn(async move {
        let notification = match push::post_published_notification(&post, &pool).await {
            Ok(notification) => notification,
            Err(err) => {
                warn!(
                    target: "notification",
                    post_id = %post.id,
                    error = %err.message,
                    "post_published_push_build_failed"
                );
                None
            }
        };

        let recipient_ids =
            match crate::entities_v2::post::distribution_event::eligible_recipients(&post, &pool) {
                Ok(recipient_ids) => recipient_ids,
                Err(err) => {
                    warn!(
                        target: "notification",
                        post_id = %post.id,
                        error = %err.message,
                        "post_published_push_recipient_lookup_failed"
                    );
                    return;
                }
            };
        if recipient_ids.is_empty() {
            return;
        }

        let recipients = match User::find_many(&recipient_ids, &pool) {
            Ok(recipients) => recipients,
            Err(err) => {
                warn!(
                    target: "notification",
                    post_id = %post.id,
                    error = %err.message,
                    "post_published_push_recipient_user_lookup_failed"
                );
                return;
            }
        };

        let mut email_exclusions = excluded_recipient_ids.clone();
        for recipient in recipients.into_iter().filter(|recipient| {
            recipient.id != post.user_id
                && recipient.principal_type == UserPrincipalType::Human
                && !excluded_recipient_ids.contains(&recipient.id)
        }) {
            let Some(notification) = notification.as_ref() else {
                continue;
            };
            let Some(event_id) = post.last_distribution_event_id else {
                continue;
            };
            match crate::entities_v2::post::distribution_event::claim_push(
                event_id,
                recipient.id,
                &pool,
            ) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(err) => {
                    warn!(target:"notification",distribution_event_id=%event_id,error=%err.message,"distribution_push_claim_failed");
                    continue;
                }
            }
            match push::send_to_mobile_user(recipient.id, notification.clone(), &pool).await {
                Ok(result) => {
                    if result.any_sent() {
                        email_exclusions.push(recipient.id);
                        if let Err(err) =
                            record_post_distribution_push_delivery(&post, recipient.id, &pool)
                        {
                            warn!(target: "notification", post_id = %post.id, recipient_user_id = %recipient.id, error = %err.message, "publication_push_delivery_record_failed");
                        }
                    } else if let Err(err) =
                        crate::entities_v2::post::distribution_event::finish_push(
                            event_id,
                            recipient.id,
                            false,
                            &pool,
                        )
                    {
                        warn!(target:"notification",distribution_event_id=%event_id,error=%err.message,"distribution_push_state_failed");
                    }
                    info!(
                        target: "notification",
                        post_id = %post.id,
                        recipient_user_id = %recipient.id,
                        push_attempted_count = result.attempted_count,
                        push_sent_count = result.sent_count,
                        "post_published_push_dispatch_completed"
                    );
                }
                Err(err) => {
                    let _ = crate::entities_v2::post::distribution_event::finish_push(
                        event_id,
                        recipient.id,
                        false,
                        &pool,
                    );
                    warn!(
                        target: "notification",
                        post_id = %post.id,
                        recipient_user_id = %recipient.id,
                        error = %err.message,
                        "post_published_push_dispatch_failed"
                    );
                }
            }
        }
        crate::entities_v2::post::routes::dispatch_post_published_notification_emails(
            &post,
            &email_exclusions,
            &pool,
        );
    });
}

pub fn spawn_trace_mention_push_notification(post: Post, recipient_ids: Vec<Uuid>, pool: DbPool) {
    if post.status != PostStatus::Published
        || post.source_trace_id.is_none()
        || recipient_ids.is_empty()
    {
        return;
    }

    tokio::spawn(async move {
        let notification = match push::trace_mention_notification(&post, &pool).await {
            Ok(Some(notification)) => notification,
            Ok(None) => return,
            Err(err) => {
                warn!(
                    target: "notification",
                    post_id = %post.id,
                    error = %err.message,
                    "trace_mention_push_build_failed"
                );
                return;
            }
        };

        let recipients = match User::find_many(&recipient_ids, &pool) {
            Ok(recipients) => recipients,
            Err(err) => {
                warn!(
                    target: "notification",
                    post_id = %post.id,
                    error = %err.message,
                    "trace_mention_push_recipient_user_lookup_failed"
                );
                return;
            }
        };

        for recipient in recipients.into_iter().filter(|recipient| {
            recipient.id != post.user_id && recipient.principal_type == UserPrincipalType::Human
        }) {
            match push::send_to_mobile_user(recipient.id, notification.clone(), &pool).await {
                Ok(result) => info!(
                    target: "notification",
                    post_id = %post.id,
                    recipient_user_id = %recipient.id,
                    push_attempted_count = result.attempted_count,
                    push_sent_count = result.sent_count,
                    "trace_mention_push_dispatch_completed"
                ),
                Err(err) => warn!(
                    target: "notification",
                    post_id = %post.id,
                    recipient_user_id = %recipient.id,
                    error = %err.message,
                    "trace_mention_push_dispatch_failed"
                ),
            }
        }
    });
}

/// Best-effort dispatch after the trace/mention transaction committed. The
/// permission is rechecked because the author may have revoked it since then.
pub(crate) fn spawn_trace_reshare_granted(trace_id: Uuid, recipient_ids: Vec<Uuid>, pool: DbPool) {
    if recipient_ids.is_empty() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        if let Err(err) = dispatch_trace_reshare_granted(trace_id, &recipient_ids, &pool).await {
            warn!(target: "notification", %trace_id, error = %err.message, "trace_reshare_granted_dispatch_failed");
        }
    });
}

async fn dispatch_trace_reshare_granted(
    trace_id: Uuid,
    recipient_ids: &[Uuid],
    pool: &DbPool,
) -> Result<(), PpdcError> {
    let trace = Trace::find_full_trace(trace_id, pool)?;
    let author = User::find(&trace.user_id, pool)?;
    let mut notification = None;
    let mut email_ids = Vec::new();
    for recipient in User::find_many(recipient_ids, pool)? {
        if recipient.id == author.id
            || recipient.principal_type != UserPrincipalType::Human
            || super::automation::demo_owner(recipient.id, pool)?.is_some()
        {
            continue;
        }
        if notification.is_none() {
            notification =
                Some(push::trace_reshare_granted_notification(&trace, &author, pool).await);
        }
        let Some(push_notification) = &notification else {
            continue;
        };
        if !Trace::find_full_trace(trace_id, pool)?.user_can_publish(recipient.id, pool)? {
            continue;
        }
        let pushed = match push::send_to_mobile_user(recipient.id, push_notification.clone(), pool)
            .await
        {
            Ok(result) => result.any_sent(),
            Err(err) => {
                warn!(target: "notification", %trace_id, recipient_user_id = %recipient.id, error = %err.message, "trace_reshare_granted_push_failed");
                false
            }
        };
        if pushed
            || recipient.email.trim().is_empty()
            || !recipient.allows_instant_shared_journal_activity_email()
        {
            continue;
        }
        // Recheck if push delivery took a while. The email contains no excerpt
        // or title, and opening its link requires normal trace authorization.
        if !Trace::find_full_trace(trace_id, pool)?.user_can_publish(recipient.id, pool)? {
            continue;
        }
        let template = mailer::trace_reshare_granted_email(&author.display_name(), trace_id);
        match NewOutboundEmail::new(
            Some(recipient.id),
            "TRACE_RESHARE_GRANTED".into(),
            Some("TRACE".into()),
            Some(trace_id),
            recipient.email,
            environment::get_resend_from_email(),
            template.subject,
            template.text_body,
            template.html_body,
            OutboundEmailProvider::Resend,
            Some(Utc::now().naive_utc()),
        )
        .create(pool)
        {
            Ok(email) => email_ids.push(email.id),
            Err(err) => {
                warn!(target: "mailer", %trace_id, recipient_user_id = %recipient.id, error = %err.message, "trace_reshare_granted_email_enqueue_failed")
            }
        }
    }
    if !email_ids.is_empty() {
        let _ = mailer::process_pending_emails(email_ids, pool).await;
    }
    Ok(())
}

pub(crate) fn spawn_trace_reshared_push(
    post_id: Uuid,
    trace_id: Uuid,
    actor_id: Uuid,
    author_id: Uuid,
    pool: DbPool,
) {
    tokio::spawn(async move {
        let result = async {
            let author = User::find(&author_id, &pool)?;
            let actor = User::find(&actor_id, &pool)?;
            if author.principal_type != UserPrincipalType::Human
                || actor.principal_type != UserPrincipalType::Human
                || super::automation::demo_owner(author_id, &pool)?.is_some()
            {
                return Ok::<_, PpdcError>(None);
            }
            let notification =
                push::trace_reshared_notification(trace_id, post_id, &actor, &pool).await;
            if !crate::entities_v2::post::distribution_event::can_notify_trace_reshare_author(
                post_id, trace_id, actor_id, author_id, &pool,
            )? {
                return Ok(None);
            }
            push::send_to_mobile_user(author_id, notification, &pool)
                .await
                .map(Some)
        }
        .await;
        match result {
            Ok(Some(result)) => info!(
                target: "notification", %post_id, %trace_id, %actor_id, %author_id,
                push_attempted_count = result.attempted_count, push_sent_count = result.sent_count,
                "trace_reshared_push_dispatch_completed"
            ),
            Ok(None) => {}
            Err(err) => warn!(
                target: "notification", %post_id, %trace_id, %actor_id, %author_id,
                error = %err.message, "trace_reshared_push_dispatch_failed"
            ),
        }
    });
}

/// Notifies the original trace owner when someone they actively mentioned adds a complement.
/// Parent owners can also create complements themselves, but those deliberately produce no
/// self-notification.
pub fn spawn_trace_complement_created_push_notification(
    parent_trace_id: Uuid,
    complement_trace_id: Uuid,
    pool: DbPool,
) {
    tokio::spawn(async move {
        let parent_trace = match Trace::find_full_trace(parent_trace_id, &pool) {
            Ok(trace) => trace,
            Err(err) => {
                warn!(
                    target: "notification",
                    parent_trace_id = %parent_trace_id,
                    complement_trace_id = %complement_trace_id,
                    error = %err.message,
                    "trace_complement_push_parent_lookup_failed"
                );
                return;
            }
        };
        let complement_trace = match Trace::find_full_trace(complement_trace_id, &pool) {
            Ok(trace) => trace,
            Err(err) => {
                warn!(
                    target: "notification",
                    parent_trace_id = %parent_trace_id,
                    complement_trace_id = %complement_trace_id,
                    error = %err.message,
                    "trace_complement_push_lookup_failed"
                );
                return;
            }
        };
        if parent_trace.user_id == complement_trace.user_id {
            return;
        }

        let recipient = match User::find(&parent_trace.user_id, &pool) {
            Ok(user) if user.principal_type == UserPrincipalType::Human => user,
            Ok(_) => return,
            Err(err) => {
                warn!(
                    target: "notification",
                    parent_trace_id = %parent_trace_id,
                    complement_trace_id = %complement_trace_id,
                    error = %err.message,
                    "trace_complement_push_recipient_lookup_failed"
                );
                return;
            }
        };
        let notification = match push::trace_complement_created_notification(
            &parent_trace,
            &complement_trace,
            &pool,
        )
        .await
        {
            Ok(notification) => notification,
            Err(err) => {
                warn!(
                    target: "notification",
                    parent_trace_id = %parent_trace_id,
                    complement_trace_id = %complement_trace_id,
                    error = %err.message,
                    "trace_complement_push_build_failed"
                );
                return;
            }
        };

        match push::send_to_mobile_user(recipient.id, notification, &pool).await {
            Ok(result) => info!(
                target: "notification",
                parent_trace_id = %parent_trace_id,
                complement_trace_id = %complement_trace_id,
                recipient_user_id = %recipient.id,
                push_attempted_count = result.attempted_count,
                push_sent_count = result.sent_count,
                "trace_complement_push_dispatch_completed"
            ),
            Err(err) => warn!(
                target: "notification",
                parent_trace_id = %parent_trace_id,
                complement_trace_id = %complement_trace_id,
                recipient_user_id = %recipient.id,
                error = %err.message,
                "trace_complement_push_dispatch_failed"
            ),
        }
    });
}

pub fn spawn_journal_history_shared_push_notification(
    journal_id: Uuid,
    owner_user_id: Uuid,
    recipient_user_id: Uuid,
    shared_trace_count: usize,
    pool: DbPool,
) {
    if shared_trace_count == 0 || owner_user_id == recipient_user_id {
        return;
    }

    tokio::spawn(async move {
        let recipient = match User::find(&recipient_user_id, &pool) {
            Ok(recipient) if recipient.principal_type == UserPrincipalType::Human => recipient,
            Ok(_) => return,
            Err(err) => {
                warn!(
                    target: "notification",
                    journal_id = %journal_id,
                    recipient_user_id = %recipient_user_id,
                    error = %err.message,
                    "journal_history_shared_push_recipient_lookup_failed"
                );
                return;
            }
        };
        let journal = match crate::entities_v2::journal::Journal::find_full(journal_id, &pool) {
            Ok(journal) => journal,
            Err(err) => {
                warn!(
                    target: "notification",
                    journal_id = %journal_id,
                    error = %err.message,
                    "journal_history_shared_push_journal_lookup_failed"
                );
                return;
            }
        };
        let owner = match User::find(&owner_user_id, &pool) {
            Ok(owner) => owner,
            Err(err) => {
                warn!(
                    target: "notification",
                    journal_id = %journal_id,
                    owner_user_id = %owner_user_id,
                    error = %err.message,
                    "journal_history_shared_push_owner_lookup_failed"
                );
                return;
            }
        };
        let notification =
            push::journal_history_shared_notification(&journal, &owner, shared_trace_count, &pool)
                .await;

        match push::send_to_mobile_user(recipient.id, notification, &pool).await {
            Ok(result) => info!(
                target: "notification",
                journal_id = %journal_id,
                recipient_user_id = %recipient.id,
                shared_trace_count,
                push_attempted_count = result.attempted_count,
                push_sent_count = result.sent_count,
                "journal_history_shared_push_dispatch_completed"
            ),
            Err(err) => warn!(
                target: "notification",
                journal_id = %journal_id,
                recipient_user_id = %recipient.id,
                shared_trace_count,
                error = %err.message,
                "journal_history_shared_push_dispatch_failed"
            ),
        }
    });
}

pub fn spawn_wal_compilation_ready_silent_push(
    user_id: Uuid,
    wal_day_id: Uuid,
    local_date: NaiveDate,
    source_revision: i64,
    generated_at: NaiveDateTime,
    pool: DbPool,
) {
    tokio::spawn(async move {
        let mut data = std::collections::HashMap::new();
        data.insert(
            "event_type".to_string(),
            "wal_compilation_ready".to_string(),
        );
        data.insert("wal_day_id".to_string(), wal_day_id.to_string());
        data.insert("wal_date".to_string(), local_date.to_string());
        data.insert("source_revision".to_string(), source_revision.to_string());
        data.insert(
            "generated_at".to_string(),
            generated_at.and_utc().timestamp_millis().to_string(),
        );
        let notification = push::SilentPush {
            data,
            collapse_key: format!("wal-compilation-{wal_day_id}"),
        };

        match push::send_silent_to_mobile_user(user_id, notification, &pool).await {
            Ok(result) => info!(
                target: "notification",
                wal_day_id = %wal_day_id,
                user_id = %user_id,
                source_revision,
                push_attempted_count = result.attempted_count,
                push_sent_count = result.sent_count,
                "wal_compilation_ready_silent_push_dispatch_completed"
            ),
            Err(error) => warn!(
                target: "notification",
                wal_day_id = %wal_day_id,
                user_id = %user_id,
                source_revision,
                error = %error.message,
                "wal_compilation_ready_silent_push_dispatch_failed"
            ),
        }
    });
}
