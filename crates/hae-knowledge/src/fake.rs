//! [`FakeTier`]: the model tier's test double (KC0b, FROZEN during the wave).

use crate::model::ModelTier;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

/// Replies with canned results in order (the last one repeats), records every call, and can wait
/// before answering so a test can abort it (F9).
#[derive(Default)]
pub struct FakeTier {
    replies: Mutex<VecDeque<Result<String, String>>>,
    calls: Mutex<Vec<(String, String, u32)>>,
    delay: Option<Duration>,
}

impl FakeTier {
    pub fn new(replies: impl IntoIterator<Item = Result<String, String>>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            ..Self::default()
        }
    }

    /// Every call waits `delay` (on a tokio timer) before it answers.
    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    /// `(system, user, max_output_tokens)` of every call so far.
    pub fn calls(&self) -> Vec<(String, String, u32)> {
        self.calls.lock().unwrap().clone()
    }
}

impl ModelTier for FakeTier {
    fn complete(
        &self,
        system: &str,
        user: &str,
        max_output_tokens: u32,
    ) -> futures::future::BoxFuture<'_, Result<String, String>> {
        self.calls
            .lock()
            .unwrap()
            .push((system.to_owned(), user.to_owned(), max_output_tokens));
        let reply = {
            let mut replies = self.replies.lock().unwrap();
            if replies.len() > 1 {
                replies.pop_front()
            } else {
                replies.front().cloned()
            }
        }
        .unwrap_or_else(|| Err("FakeTier: no reply".to_owned()));
        let delay = self.delay;
        Box::pin(async move {
            if let Some(delay) = delay {
                futures_timer(delay).await;
            }
            reply
        })
    }
}

/// A timer without a runtime dependency: a thread sleeps and wakes the future.
async fn futures_timer(delay: Duration) {
    let (tx, rx) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        let _ = tx.send(());
    });
    let _ = rx.await;
}
