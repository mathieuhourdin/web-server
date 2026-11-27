mod client;
mod digest;
mod outbound_email;
mod routes;
mod templates;

pub(crate) use templates::{trace_reshare_granted_email, trace_url};

pub use client::{send_email, SendEmailRequest, SentEmail};
pub use digest::{
    generate_shared_journal_daily_digests, post_generate_shared_journal_daily_digests_route,
    SharedJournalDailyDigestsGenerationResponse,
};
pub use outbound_email::{
    process_pending_email, process_pending_emails, NewOutboundEmail, OutboundEmail,
    OutboundEmailProvider, OutboundEmailStatus,
};
pub use routes::post_process_pending_emails_route;
pub use templates::{
    daily_recap_email, follow_request_received_email, journal_access_granted_email,
    message_received_email, new_user_signup_email, password_reset_email,
    shared_journal_daily_digest_email, shared_journal_weekly_digest_email,
    shared_trace_finalized_email, trace_mention_email, weekly_recap_email, EmailTemplate,
    SharedJournalDigestEmailItem,
};
