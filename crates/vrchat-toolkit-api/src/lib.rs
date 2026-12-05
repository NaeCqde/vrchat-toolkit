//! VRChat's defaults on top of [`reqwest_toolkit`]: the API's base URL and the `User-Agent`.
//!
//! The client itself (retries, 429 handling, the 401 hook, the request interval, the clock a
//! test replaces) lives in [`reqwest_toolkit`] and is re-exported here unchanged, so a caller
//! needs one dependency: [`Client`], [`RetryPolicy`], [`RequestInterval`], [`Error`] and the
//! rest come from `vrchat_toolkit_api` as they did before, with VRChat's values as the defaults.
//!
//! ```no_run
//! use vrchat_toolkit_api::Error;
//!
//! #[tokio::main(flavor = "current_thread")]
//! async fn main() -> Result<(), Error> {
//!     let mut client = vrchat_toolkit_api::builder().cookie("auth=...").build();
//!     let me: serde_json::Value = client.get("/users/me").send().await?.json()?;
//!     println!("{}", me["displayName"]);
//!     Ok(())
//! }
//! ```

//! The `stream` feature is on by default: `Request::send_stream()` hands the body back unread,
//! a piece at a time, which is what a file the API points at wants (it is `stream` on
//! `reqwest-toolkit`). Turn it off with `default-features = false` when every answer is held in
//! memory anyway.

pub use reqwest_toolkit::*;

pub mod api;
pub mod types;
pub mod upload;

pub use api::VrchatApi;
pub use types::*;
pub use upload::{Source, Upload, UploadError};

use std::time::Duration;

/// The VRChat API, where [`builder`] sends a client unless it is given another base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.vrchat.cloud/api/1";

/// `user_agent` of a client that was not given one: `vrchat-toolkit/<version>`.
#[must_use]
pub fn default_user_agent() -> String {
    format!("vrchat-toolkit/{}", env!("CARGO_PKG_VERSION"))
}

/// A [`ClientBuilder`] with VRChat's base URL, `User-Agent` and waits already set.
///
/// The waits are VRChat's, not [`reqwest_toolkit`]'s quieter defaults:
///
/// * one request per second (the interval)
/// * a 429 waits what `Retry-After` says (at most a day), or an hour when the answer does not
///   say, five waits in a row
/// * a 5xx or a communication error backs off from half a second up to thirty seconds, with
///   jitter, three attempts in all
///
/// All of it is for `https://*.vrchat.cloud/*`: uploads to S3 go out without waiting, and do
/// not delay the API calls that do.
#[must_use]
pub fn builder() -> ClientBuilder {
    Client::builder()
        .base_url(DEFAULT_BASE_URL)
        .user_agent(default_user_agent())
        .rules(vrchat_rules())
}

/// The waits VRChat's clients start with: a second between requests, and [`vrchat_retry`] for
/// a failure. Only `https://*.vrchat.cloud/*`; a URL no rule names is sent without waiting.
///
/// Put a narrower rule in front of it — the most specific pattern wins, whatever the order — to
/// wait differently for one endpoint:
///
/// ```
/// use std::time::Duration;
/// use vrchat_toolkit_api::{vrchat_rules, Waits};
/// use reqwest_toolkit::RequestInterval;
///
/// let rules = vrchat_rules()
///     .rule(
///         "https://api.vrchat.cloud/api/1/status",
///         Waits::waited(RequestInterval::new(Duration::from_millis(0)), Default::default()),
///     )
///     .expect("a pattern");
/// # let _ = rules;
/// ```
#[must_use]
pub fn vrchat_rules() -> Rules {
    Rules::nothing()
        .rule(
            "https://*.vrchat.cloud/*",
            Waits::waited(RequestInterval::new(Duration::from_secs(1)), vrchat_retry()),
        )
        .expect("the pattern is one of VRChat's own hosts")
}

/// The retry policy VRChat's clients start with: see [`builder`].
#[must_use]
pub fn vrchat_retry() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(500),
        max_delay: Duration::from_secs(30),
        jitter: true,
        // A 429 is waited out, so the hook may log in again after it without a pause.
        rate_limit_wait: Duration::from_secs(3600),
        rate_limit_tries: 5,
        // No hidden margin: a caller that wants one sets `retry_after_margin` itself.
        retry_after_margin: Duration::ZERO,
        retry_after_max: Duration::from_secs(86_400),
        ..RetryPolicy::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builder_starts_at_vrchats_api() {
        let client = builder().build();
        assert_eq!(client.base_url(), DEFAULT_BASE_URL);
        assert_eq!(
            client.user_agent(),
            format!("vrchat-toolkit/{}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn the_waits_are_vrchats_not_the_quiet_defaults() {
        let rules = builder().build().rules().clone();
        let waits = rules
            .waits_for("https://api.vrchat.cloud/api/1/users/me")
            .expect("the API is waited for");
        assert_eq!(waits.interval.min_interval, Duration::from_secs(1));
        assert_eq!(waits.retry.rate_limit_wait, Duration::from_secs(3600));
        assert_eq!(waits.retry.rate_limit_tries, 5);
        assert_eq!(
            waits.retry.retry_after_margin,
            Duration::ZERO,
            "no margin is added to `Retry-After` unless the caller asks for one"
        );
        assert_eq!(waits.retry.max_attempts, 3);
    }

    #[test]
    fn the_waits_are_scoped_to_vrchats_hosts() {
        let rules = vrchat_rules();
        assert!(rules
            .waits_for("https://api.vrchat.cloud/api/1/users/me")
            .is_some());
        assert!(rules.waits_for("https://files.vrchat.cloud/a").is_some());
        assert!(
            rules
                .waits_for("https://s3.us-east-1.amazonaws.com/bucket/key")
                .is_none(),
            "an upload to S3 must not be slowed down"
        );
    }

    /// `send_stream` がこのクレートから見えること（コンパイルが通れば確認できる）。
    #[cfg(feature = "stream")]
    #[test]
    fn a_streamed_request_is_part_of_the_api() {
        async fn ask(client: &Client) -> Result<(), Error> {
            let mut answer = client.get("/users/me").send_stream().await?;
            let _ = answer.chunk().await?;
            Ok(())
        }
        let _ = ask;
    }

    #[test]
    fn the_base_url_is_the_one_the_clients_docs_name() {
        assert_eq!(client_url(""), "https://api.vrchat.cloud/api/1/users/me");
    }

    fn client_url(path: &str) -> String {
        builder().build().url(&format!("/users/me{path}")).unwrap()
    }
}
