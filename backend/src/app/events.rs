//! Server-Sent Events stream for signed-in browsers.
//!
//! Opening `GET /api/events` keeps one HTTP connection alive and pushes a
//! small event whenever the user's state changes (`state`) or one of
//! their sessions is revoked (`session`). The client reacts by refetching
//! `/api/state` (or signing out), which replaces the old fixed-interval
//! polling loop.

use crate::app::settings;
use crate::app::state::AppState;
use crate::common::util::now_ms;
use crate::infrastructure::db::{NoticeKind, UserNotice};
use crate::middleware::auth::{read_session_token, token_hash, AuthUser};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use std::convert::Infallible;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

/// Per-connection state carried through `stream::unfold`.
struct OpenStream {
    rx: tokio::sync::broadcast::Receiver<UserNotice>,
    state: AppState,
    user_id: String,
    token_hash: String,
    next_check: Instant,
    check_interval: Duration,
    done: bool,
}

fn state_event() -> Event {
    Event::default().event("state").data("changed")
}

fn session_event() -> Event {
    Event::default().event("session").data("ended")
}

/// `GET /api/events`: pushes `state` / `session` events for the caller.
pub(crate) async fn events_stream(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
) -> Sse<impl Stream<Item = Result<Event, Infallible>> + Send + 'static> {
    let token_hash = read_session_token(&headers)
        .map(|token| token_hash(&token))
        .unwrap_or_default();
    // Admin-tunable intervals; they apply to streams opened after a change.
    let current = settings::load_or_default(&state).await;
    let heartbeat = Duration::from_secs(current.sse_heartbeat_secs.max(1));
    let check_interval = Duration::from_secs(current.sse_session_check_secs.max(1));
    let open = OpenStream {
        rx: state.db.subscribe_notices(),
        state,
        user_id: user.id,
        token_hash,
        next_check: Instant::now() + check_interval,
        check_interval,
        done: false,
    };

    let stream = stream::unfold(open, |mut open| async move {
        if open.done {
            return None;
        }
        loop {
            tokio::select! {
                notice = open.rx.recv() => match notice {
                    Ok(UserNotice { user_id, kind }) if user_id == open.user_id => {
                        let event = match kind {
                            NoticeKind::State => state_event(),
                            NoticeKind::Session => session_event(),
                        };
                        return Some((Ok(event), open));
                    }
                    // Notices for other users are none of this stream's business.
                    Ok(_) => continue,
                    // This stream fell behind the fan-out; at least one change
                    // was dropped, so tell the client to refetch once.
                    Err(RecvError::Lagged(_)) => {
                        return Some((Ok(state_event()), open));
                    }
                    Err(RecvError::Closed) => {
                        return None;
                    }
                },
                _ = tokio::time::sleep_until(open.next_check) => {
                    open.next_check = Instant::now() + open.check_interval;
                    let still_valid = matches!(
                        open
                            .state
                            .db
                            .user_id_for_session(&open.token_hash, now_ms())
                            .await,
                        Ok(Some(user_id)) if user_id == open.user_id
                    );
                    if still_valid {
                        continue;
                    }
                    // The session expired or was revoked: notify, then close
                    // the stream on the next poll.
                    return Some((
                        Ok(session_event()),
                        OpenStream {
                            done: true,
                            ..open
                        },
                    ));
                }
            }
        }
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(heartbeat)
            .text("keep-alive"),
    )
}
