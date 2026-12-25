//! One request at a time for each session (`AC4.191`).
//!
//! `axa-web-session` 0.4 lets the requests that carry one cookie share what
//! it read of the session. In 0.4.0, requests that came together each read
//! it, the first to finish took it away from the others, and they then found
//! no session and deleted its row: the user was signed out. 0.4.1 mends that.
//! The turns stay for a sign-in beside another request of the same browser,
//! whose answer may still delete the new cookies (Axa's T-166).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, header};
use axum::middleware::Next;
use axum::response::Response;

type Turn = tokio::sync::Mutex<()>;

/// The sessions with a request running or waiting, each by its cookie.
#[derive(Clone, Default)]
pub(crate) struct Turns(Arc<Mutex<HashMap<String, Weak<Turn>>>>);

/// A request's place in its session's queue. The last to go takes the
/// queue with it, also when a client goes away while it waits.
struct Place {
    turns: Turns,
    cookie: String,
    turn: Arc<Turn>,
}

impl Turns {
    fn place(&self, cookie: String) -> Place {
        let mut sessions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let turn = sessions
            .get(&cookie)
            .and_then(Weak::upgrade)
            .unwrap_or_default();
        sessions.insert(cookie.clone(), Arc::downgrade(&turn));
        drop(sessions);
        Place {
            turns: self.clone(),
            cookie,
            turn,
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut sessions = self.turns.0.lock().unwrap_or_else(PoisonError::into_inner);
        // A place is only taken under this lock, so one holder is this one.
        if Arc::strong_count(&self.turn) == 1 {
            sessions.remove(&self.cookie);
        }
    }
}

/// Every value sent for the session cookie, as the session layer reads
/// them, or `None` when none was.
fn session_cookie(headers: &HeaderMap) -> Option<String> {
    let values: Vec<&str> = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.trim_start().split_once('='))
        .filter(|(name, _)| name.trim_end() == crate::auth::COOKIE_NAME)
        .map(|(_, value)| value)
        .collect();
    (!values.is_empty()).then(|| values.join(";"))
}

/// Wait for the session's other requests, then run this one. A request
/// with no session cookie waits for none.
pub(crate) async fn in_turn(State(turns): State<Turns>, request: Request, next: Next) -> Response {
    let Some(cookie) = session_cookie(request.headers()) else {
        return next.run(request).await;
    };
    let place = turns.place(cookie);
    let _turn = place.turn.lock().await;
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt as _;

    use super::*;

    /// How many requests run now, and the most that ever did.
    #[derive(Clone, Default)]
    struct Count(Arc<(AtomicUsize, AtomicUsize)>);

    fn app(turns: &Turns, count: &Count) -> Router {
        let count = count.clone();
        Router::new()
            .route(
                "/",
                get(move || async move {
                    let now = count.0.0.fetch_add(1, Ordering::SeqCst) + 1;
                    count.0.1.fetch_max(now, Ordering::SeqCst);
                    for _ in 0..20 {
                        tokio::task::yield_now().await;
                    }
                    count.0.0.fetch_sub(1, Ordering::SeqCst);
                }),
            )
            .layer(axum::middleware::from_fn_with_state(turns.clone(), in_turn))
    }

    fn with(cookie: &str) -> Request {
        Request::get("/")
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .expect("request")
    }

    /// The most requests that ran at once, of one with each cookie.
    async fn most(turns: &Turns, cookies: &[&str]) -> usize {
        let count = Count::default();
        let sent: Vec<_> = cookies
            .iter()
            .map(|cookie| tokio::spawn(app(turns, &count).oneshot(with(cookie))))
            .collect();
        for one in sent {
            assert!(one.await.expect("task").is_ok());
        }
        count.0.1.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn one_session_is_served_in_turn_and_others_beside_it() {
        let turns = Turns::default();
        let same = [
            "openemr_session=a",
            "x=1; openemr_session=a",
            "openemr_session=a",
        ];
        assert_eq!(most(&turns, &same).await, 1);
        let others = ["openemr_session=a", "openemr_session=b"];
        assert_eq!(most(&turns, &others).await, 2);
        assert_eq!(most(&turns, &["x=1", "x=1"]).await, 2, "no session");
        assert!(turns.0.lock().expect("lock").is_empty(), "nothing is left");
    }

    #[tokio::test]
    async fn a_client_that_goes_away_leaves_no_place() {
        let turns = Turns::default();
        let running = turns.place("a".to_owned());
        let turn = running.turn.lock().await;
        let app = app(&turns, &Count::default());
        let waiting = tokio::spawn(app.clone().oneshot(with("openemr_session=a")));
        while Arc::strong_count(&running.turn) == 1 {
            tokio::task::yield_now().await;
        }
        waiting.abort();
        assert!(waiting.await.is_err());
        assert_eq!(turns.0.lock().expect("lock").len(), 1, "one still runs");
        drop(turn);
        drop(running);
        assert!(turns.0.lock().expect("lock").is_empty());
        assert!(app.oneshot(with("openemr_session=a")).await.is_ok());
    }
}
