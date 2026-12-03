//! When a request is sent again, and how long the client waits before it.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

/// The statuses that say the server did not take the request, sent again whenever a request
/// asks for tries more: `429`, too many requests, and `503`, unavailable.
const ALWAYS_TRIED_AGAIN: [u16; 2] = [429, 503];

/// The longest the first pause may be; every pause after it may be twice as long as the one
/// before, and is at least half as long as it may be.
const FIRST_PAUSE: Duration = Duration::from_millis(500);

/// The longest the client waits before a try: a server that asks, with `Retry-After`, for
/// longer gets its answer given back instead.
const LONGEST_WAIT: Duration = Duration::from_secs(10);

/// How many times more a request is sent when the server surely did not do it, given to
/// [`post_form`](crate::HttpClient::post_form) with `.retry(…)`.
///
/// It is sent again when the client could not connect (e.g. no answer of DNS, the connection
/// refused, the greeting of TLS failed), and when the answer is `429` or `503`, or of a status
/// given with [`also_statuses`](Retry::also_statuses). It is not sent again when the whole
/// request ran out of time or the connection broke after it was sent, as the server may have
/// done it. Before each try the client waits longer, twice as long each time and at random
/// within a range, so many clients do not come back at once: 0.25–0.5 s, then 0.5–1 s, then
/// 1–2 s, and never more than 10 s. A server that says, with `Retry-After`, for how many
/// seconds to wait is waited for, up to 10 s; one that asks for longer, or says it as a date,
/// gets its answer given back at once.
///
/// After the last try the caller gets what the last one gave.
///
/// ```no_run
/// # async fn example(client: zgm_http_client::HttpClient)
/// # -> Result<(), zgm_http_client::HttpClientError> {
/// use zgm_http_client::Retry;
///
/// let answer = client
///     .post_form("https://hooks.kowalski.pl/new-lead")
///     .form([("lead", "Anna, anna@kowalski.pl")])
///     // At most 4 tries in all; also on 500, 502 and 504, as Kowalski's end bears a lead
///     // that comes twice.
///     .retry(Retry::times(3).also_statuses([500, 502, 504]))
///     .call()
///     .await?;
/// # Ok(()) }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retry {
    times: u32,
    also_statuses: Vec<u16>,
}

impl Retry {
    /// At most `times` tries more, e.g. `3` for at most 4 in all.
    pub fn times(times: u32) -> Self {
        Self {
            times,
            also_statuses: Vec::new(),
        }
    }

    /// Also tries again on these statuses, e.g. `[500, 502, 504]`, for a server that bears a
    /// request done twice: with them, the server may have done it before it failed.
    pub fn also_statuses(mut self, statuses: impl IntoIterator<Item = u16>) -> Self {
        self.also_statuses.extend(statuses);
        self
    }

    /// How many tries more, at most.
    pub(crate) fn times_more(&self) -> u32 {
        self.times
    }

    /// Whether an answer of this status is tried again.
    pub(crate) fn tries_again_on(&self, status: u16) -> bool {
        ALWAYS_TRIED_AGAIN.contains(&status) || self.also_statuses.contains(&status)
    }
}

/// How long to wait before the try more of this number, 1 for the first, after an answer with
/// this `Retry-After` or none; no time when the client does not try again: the server asked
/// for longer than the client waits, or said it otherwise than in seconds, e.g. as a date.
pub(crate) fn wait_before(number: u32, retry_after: Option<&str>) -> Option<Duration> {
    let own = pause(number);
    let Some(retry_after) = retry_after else {
        return Some(own);
    };
    let asked = Duration::from_secs(retry_after.trim().parse().ok()?);
    (asked <= LONGEST_WAIT).then(|| asked.max(own))
}

/// The pause of the client's own before the try more of this number: at random between half
/// of the longest it may be and that longest, which doubles with every try, up to 10 s.
pub(crate) fn pause(number: u32) -> Duration {
    let doubled = 2_u32.saturating_pow(number.saturating_sub(1));
    let longest = FIRST_PAUSE.saturating_mul(doubled).min(LONGEST_WAIT);
    let shortest = longest / 2;
    shortest + (longest - shortest).mul_f64(random_fraction())
}

/// A number at random in `[0, 1)`; good enough to spread pauses, not for anything secret. The
/// hasher of the standard library starts from keys drawn at random, so it needs no crate of its
/// own.
fn random_fraction() -> f64 {
    let random = RandomState::new().build_hasher().finish();
    (random >> 11) as f64 / (1_u64 << 53) as f64
}
