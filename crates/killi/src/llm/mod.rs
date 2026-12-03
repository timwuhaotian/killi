//! Provider clients: one streaming request with retries, in each provider's wire format.
//! History is kept in OpenAI chat format and converted the same way on every request, so
//! the bytes sent for earlier messages never change.

mod anthropic;
mod commandcode;
mod error;
mod history;
mod openai;
mod pacer;
mod responses;
mod tokens;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::config::{Plan, Protocol, ResolvedModel};

use error::{
    LONGEST_WAIT, backoff, body_excerpt, classify, classify_stream_error, classify_stream_status,
    excerpt, transport_failure,
};
use history::{
    MAX_STREAMED_CALLS, arguments_object, arguments_valid, content_text, image_url, inverted_names,
    json_arguments, omitted_image, session_name, system_text, wire_id, wire_id_value, wire_name,
};
use pacer::Pacer;
use tokens::cap_output;

pub(crate) use anthropic::drops_signed_thinking;
pub(crate) use commandcode::CLI_VERSION;
pub(crate) use error::error_chain;
pub use error::{ErrorKind, ProviderError};
pub use openai::REASONING_KEYS;
pub(crate) use tokens::{IMAGE_OMITTED, IMAGE_TOKEN_RESERVE};

#[cfg(test)]
use tokens::{OUTPUT_SAFETY_TOKENS, estimated_input_tokens};

const MAX_ATTEMPTS: u32 = 10;

/// Requests that never reach a response head stop early: a refused port or an unresolvable
/// host won't heal in the time ten attempts take. Once the endpoint has answered this
/// client, the same failure is the network going away (a Mac waking from sleep resolves
/// nothing for a few seconds), so it gets the full `MAX_ATTEMPTS`, about two minutes of backoff.
const TRANSPORT_ATTEMPTS: u32 = 3;

/// Requests one `complete` may send in all, however many of its waits were shared with other
/// members of a swarm, so peers pushing the cooldown back can't keep it alive forever.
const HARD_ATTEMPTS: u32 = 2 * MAX_ATTEMPTS;

/// The longest one request may spend waiting out rate limits in all: its own 429 and
/// rate-limit cooldowns and the ones other members of a swarm set on the shared client. A
/// limit that hasn't cleared by then isn't going to, and a swarm's members share one client,
/// so their waits add up to a session that looks stopped. Other backoff (5xx, timeouts,
/// transport) is bounded by attempt counts instead.
const MAX_WAIT: Duration = Duration::from_secs(180);

/// Body bytes kept from a response, enough for an error message's excerpt.
const EXCERPT_BYTES: usize = 8_192;

/// How killi names itself to the servers it calls.
pub const USER_AGENT: &str = concat!("killi/", env!("CARGO_PKG_VERSION"));

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    pub model: ResolvedModel,
    /// Set by a 429 any clone of this client hit: subagents share one client, so a rate
    /// limit paces them together instead of each burning its own retries on the same cap.
    cooldown: Rc<Cell<Option<Instant>>>,
    /// Spaces the starts of every clone's requests out once a rate limit has been seen, so a
    /// swarm whose members slept to the same cooldown doesn't fire together again. Shared
    /// with the client's clones.
    pace: Rc<Pacer>,
    /// Whether the endpoint has sent a response head to any clone of this client; from then
    /// on a connection failure is retried like any transient one, not cut at `TRANSPORT_ATTEMPTS`.
    answered: Rc<Cell<bool>>,
    /// The signatures a provider rejected, kept so later requests leave those thinking blocks
    /// out instead of paying the same 400 and retry again. Shared with the client's clones.
    dropped: Rc<RefCell<HashSet<String>>>,
    /// How long one request may wait between attempts in all; `MAX_WAIT`, or less in a test.
    wait_budget: Duration,
}

#[derive(Debug, Default, Clone)]
pub struct Usage {
    pub prompt: u64,
    pub cached: u64,
    /// Whether the provider's usage carried a cache count at all. False means `cached` is
    /// unknown, not zero: some servers send no cache field, so the log writes `cached: null`
    /// and a reader counts no miss.
    pub cache_reported: bool,
    pub completion: u64,
    pub reasoning: u64,
}

#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub reasoning: String,
    /// The field an OpenAI-compatible provider used for reasoning, so it is sent back the same way.
    pub reasoning_key: Option<&'static str>,
    /// Provider-specific reasoning to replay verbatim: Anthropic thinking blocks with their
    /// signatures, OpenAI Chat reasoning details, or OpenAI Responses reasoning items.
    pub reasoning_items: Vec<Value>,
    pub tool_calls: Vec<ToolCall>,
    /// Normalized to OpenAI's values: `stop`, `length`, `tool_calls`.
    pub finish_reason: Option<String>,
    pub usage: Usage,
    /// Delta field names a provider sent that no adapter reads, sorted, deduped and capped:
    /// what the stream carried that killi doesn't keep, evidence for hidden reasoning.
    pub unread_fields: Vec<String>,
}

impl Reply {
    /// Whether anything came back to keep on either reasoning channel: the scalar text or the
    /// structured items, whichever dialect the provider spoke. The channels must be judged
    /// together — an items-only reply kept its reasoning with no scalar text at all.
    pub fn reasoning_kept(&self) -> bool {
        !self.reasoning.is_empty() || !self.reasoning_items.is_empty()
    }

    /// Notes a delta field name no adapter reads: at most 8, each cut at 40 characters.
    pub fn note_unread(&mut self, key: &str) {
        let name = key.chars().take(40).collect::<String>();
        if !self.unread_fields.contains(&name) {
            self.unread_fields.push(name);
            self.unread_fields.sort();
            self.unread_fields.dedup();
            self.unread_fields.truncate(8);
        }
    }

    /// Tool-call arguments a provider never sent become `{}`. Anything else is kept as
    /// streamed, even when it isn't valid JSON: the call then fails with the raw arguments
    /// shown (and, cut off at the output limit, says so), and each adapter repairs the copy
    /// it sends, so the stored history stays replayable. Each adapter calls this as its
    /// stream finishes.
    pub fn repair_call_arguments(&mut self) {
        for call in &mut self.tool_calls {
            if call.arguments.trim().is_empty() {
                call.arguments = "{}".into();
            }
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Exactly as the model streamed it; never re-serialized.
    pub arguments: String,
    /// The provider's own data on the call, stored on it and sent back verbatim: Gemini's
    /// `{"google": {"thought_signature": …}}`, which it requires on the next request.
    pub extra_content: Option<Value>,
}

pub enum Delta<'a> {
    Text(&'a str),
    Reasoning(&'a str),
    /// A fragment of a tool call's arguments: counted toward the live output estimate,
    /// never shown.
    Tool(&'a str),
    Retry {
        attempt: u32,
        wait: Duration,
        reason: &'a str,
    },
}

/// The bytes of a chunked event stream, drained one `\n`-terminated line at a time. Bytes
/// already scanned with no newline in them are not scanned again, so a multi-megabyte line
/// arriving in many chunks costs one pass, not one per chunk.
#[derive(Default)]
pub(crate) struct SseLines {
    buffer: Vec<u8>,
    scan: usize,
}

impl SseLines {
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    /// The next complete line, without its newline, or `None` when no newline arrived yet.
    pub(crate) fn next_line(&mut self) -> Option<Vec<u8>> {
        let Some(rel) = self.buffer[self.scan..].iter().position(|&b| b == b'\n') else {
            self.scan = self.buffer.len();
            return None;
        };
        let end = self.scan + rel;
        let line: Vec<u8> = self.buffer.drain(..=end).collect();
        self.scan = 0;
        Some(line)
    }

    /// What arrived after the last newline: checked for a torn tail once the stream ends.
    pub(crate) fn rest(&mut self) -> &[u8] {
        self.scan = self.buffer.len();
        &self.buffer
    }
}

/// A request ready to send: where, what, and with which headers.
struct Prepared {
    url: String,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
}

/// The state a protocol keeps while it reads one streamed reply.
trait StreamParser {
    fn event(
        &mut self,
        event: &Value,
        reply: &mut Reply,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<(), Failure>;
    fn done(&mut self) {}
    fn finish(&mut self, reply: &mut Reply) -> Result<(), Failure>;
}

#[derive(Debug)]
struct Failure {
    kind: ErrorKind,
    status: Option<u16>,
    retryable: bool,
    retry_after: Option<Duration>,
    /// A retry budget smaller than `MAX_ATTEMPTS`, for failures that won't heal in time.
    max_attempts: Option<u32>,
    /// Whether the rejection came from a response head, before any stream bytes were read:
    /// only such a failure can be resent with a projected body (see `complete`).
    pre_stream: bool,
    message: String,
}

impl Failure {
    fn of(kind: ErrorKind, status: Option<u16>, retryable: bool, message: String) -> Self {
        Self {
            kind,
            status,
            retryable,
            retry_after: None,
            max_attempts: None,
            pre_stream: false,
            message,
        }
    }
    fn fatal(message: String) -> Self {
        Self::of(ErrorKind::Other, None, false, message)
    }
    fn transient(message: String) -> Self {
        Self::of(ErrorKind::Other, None, true, message)
    }
    fn refused(message: String) -> Self {
        Self::of(ErrorKind::Refused, None, false, message)
    }
}

impl From<crate::login::TokenError> for Failure {
    fn from(error: crate::login::TokenError) -> Self {
        match error {
            crate::login::TokenError::SignIn(message) => {
                Failure::of(ErrorKind::Auth, None, false, message)
            }
            crate::login::TokenError::Transient(message) => Failure::transient(message),
        }
    }
}

impl Client {
    pub fn new(model: ResolvedModel) -> Result<Self> {
        let mut builder = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(300));
        if let Some(ca_file) = &model.ca_file {
            let pem = std::fs::read(ca_file)
                .with_context(|| format!("could not read ca_file {ca_file}"))?;
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(&pem)
                    .with_context(|| format!("ca_file {ca_file} is not a PEM certificate"))?,
            );
        }
        let http = builder.build()?;
        Ok(Self {
            http,
            model,
            cooldown: Rc::new(Cell::new(None)),
            pace: Rc::new(Pacer::new()),
            answered: Rc::new(Cell::new(false)),
            dropped: Rc::new(RefCell::new(HashSet::new())),
            wait_budget: MAX_WAIT,
        })
    }

    /// The body each attempt sends, in the model's protocol's wire format under the session
    /// header.
    fn prepare(&self, messages: &[Value], tools: &[Value], cache_key: &str) -> Result<Prepared> {
        let mut prepared = match self.model.protocol {
            Protocol::OpenAi => openai::prepare(&self.model, messages, tools, cache_key),
            Protocol::Anthropic => {
                anthropic::prepare(&self.model, messages, tools, &self.dropped.borrow())
            }
            Protocol::Responses => responses::prepare(&self.model, messages, tools, cache_key),
            Protocol::CommandCode => commandcode::prepare(&self.model, messages, tools, cache_key),
        }?;
        if let Some(name) = &self.model.session_header {
            prepared.headers.push((name.clone(), cache_key.to_string()));
        }
        Ok(prepared)
    }

    /// Sends one request, retrying transient failures. A failed attempt's partial output is
    /// discarded, so history only ever holds complete replies. Every attempt first waits out
    /// a rate-limit cooldown shared with the other members of a swarm, then takes its turn
    /// in the pacer the swarm shares; that wait is on top of the request's own retries, which
    /// stop once the request has waited out its budget in all, however many of those waits
    /// were shared.
    pub async fn complete(
        &self,
        messages: &[Value],
        tools: &[Value],
        cache_key: &str,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<Reply> {
        if self.model.alias.is_empty() {
            bail!("no model is configured yet; type /provider to add one, then /model picks it");
        }
        if self.model.plan.is_none() && self.model.api_key.is_empty() {
            bail!(
                "model `{}` has no API key yet; type /provider to add one, or run `killi login` for a subscription",
                self.model.alias
            );
        }
        let mut prepared = self.prepare(messages, tools, cache_key)?;
        let mut attempt = 1;
        let mut renewed = false;
        let mut retried_signature = false;
        let mut retried_projection = false;
        let mut burns = 0;
        let mut mine = None;
        let mut waited = Duration::ZERO;
        loop {
            let (slept, waited_peer) = self
                .wait_cooldown(
                    mine,
                    attempt,
                    self.wait_budget.saturating_sub(waited),
                    on_delta,
                )
                .await;
            waited += slept;
            // The pacer's wait is the swarm's turn-taking, not a rate limit this request
            // hit: it spends none of the budget and burns no attempt.
            let pace = self.pace.turn();
            if !pace.is_zero() {
                on_delta(Delta::Retry {
                    attempt,
                    wait: pace,
                    reason: "pacing the provider's rate limit",
                });
                tokio::time::sleep(pace).await;
            }
            let mut failure = match self.attempt(&prepared, &mut renewed, on_delta).await {
                Ok(reply) => {
                    self.pace.relax();
                    return Ok(reply);
                }
                Err(failure) => failure,
            };
            if !retried_signature
                && attempt < HARD_ATTEMPTS
                && self.model.protocol == Protocol::Anthropic
                && failure.status == Some(400)
                && failure
                    .message
                    .contains("Invalid `signature` in `thinking` block")
                && let Some(signature) =
                    anthropic::omit_rejected_thinking(&mut prepared.body, &failure.message)
            {
                // The block is out of this request's body; remembering its signature keeps it
                // out of the next ones, so the session pays this 400 once instead of every step.
                if !signature.is_empty() {
                    self.dropped.borrow_mut().insert(signature);
                }
                retried_signature = true;
                on_delta(Delta::Retry {
                    attempt,
                    wait: Duration::ZERO,
                    reason: &failure.message,
                });
                attempt += 1;
                continue;
            }
            if !retried_projection
                && attempt < HARD_ATTEMPTS
                && failure.pre_stream
                && failure.kind == ErrorKind::Invalid
                && matches!(failure.status, Some(400 | 422))
            {
                // A structural rejection (roles must alternate, tool-result adjacency, an
                // empty text block): the provider isn't saying it can't happen, just that this
                // body broke its rules, so one attempt goes out with the history projected to
                // the strictest shape. Only the copy changes; stored history stays as sent.
                if let Ok(projected) = self.prepare(&strict_projection(messages), tools, cache_key)
                {
                    retried_projection = true;
                    prepared = projected;
                    on_delta(Delta::Retry {
                        attempt,
                        wait: Duration::ZERO,
                        reason: &failure.message,
                    });
                    attempt += 1;
                    continue;
                }
            }
            if self.answered.get() && failure.kind == ErrorKind::Transport {
                failure.max_attempts = None;
            }
            if !waited_peer {
                burns += 1;
            }
            let cap = failure.max_attempts.unwrap_or(MAX_ATTEMPTS);
            let spent = if failure.max_attempts.is_some() {
                attempt
            } else {
                burns
            };
            if !failure.retryable
                || spent >= cap
                || attempt >= HARD_ATTEMPTS
                || waited >= self.wait_budget
            {
                // Even a final rate limit paces the next call on this client for a wait worth
                // sitting out: the server just named one, and a clone starting now should
                // observe it. A wait too long to sit out sets none, so the next call fails
                // at once instead of sleeping on it.
                if failure.retryable && shares_cooldown(&failure) {
                    let wait = failure.retry_after.unwrap_or_else(|| backoff(attempt));
                    self.cooldown
                        .set(Some(Instant::now() + wait.min(LONGEST_WAIT)));
                    self.pace.bump();
                }
                let advice = if self.model.plan == Some(Plan::ChatGpt) {
                    crate::login::chatgpt::advice(&failure.message)
                } else if self.model.plan == Some(Plan::Grok) {
                    crate::login::grok::advice(&failure.message)
                } else if self.model.protocol == Protocol::CommandCode
                    && failure.kind == ErrorKind::Auth
                {
                    "run `killi login command-code` to sign in again".to_string()
                } else {
                    String::new()
                };
                return Err(anyhow::Error::new(ProviderError {
                    status: failure.status,
                    kind: failure.kind,
                    message: failure.message,
                    attempts: attempt,
                    advice,
                }));
            }
            let wait = failure.retry_after.unwrap_or_else(|| backoff(attempt));
            on_delta(Delta::Retry {
                attempt,
                wait,
                reason: &failure.message,
            });
            if shares_cooldown(&failure) {
                let deadline = Instant::now() + wait;
                self.cooldown.set(Some(deadline));
                mine = Some(deadline);
                self.pace.bump();
            } else {
                tokio::time::sleep(wait).await;
            }
            attempt += 1;
        }
    }

    /// Sleeps until the shared rate-limit cooldown passes, or for `budget` at most. Returns
    /// how long it waited, and whether this call actually waited out a deadline another
    /// member (or an earlier request) set; such an attempt doesn't burn this call's budget,
    /// and it is announced as a retry, since nothing else says why the request is waiting.
    async fn wait_cooldown(
        &self,
        mine: Option<Instant>,
        attempt: u32,
        budget: Duration,
        on_delta: &mut dyn FnMut(Delta),
    ) -> (Duration, bool) {
        let Some(shared) = self.cooldown.get() else {
            return (Duration::ZERO, false);
        };
        let deadline = mine.filter(|mine| *mine > shared).unwrap_or(shared);
        let now = Instant::now();
        if deadline <= now {
            return (Duration::ZERO, false);
        }
        let wait = (deadline - now).min(budget);
        let shared = mine.is_none_or(|mine| deadline > mine);
        if shared && !wait.is_zero() {
            on_delta(Delta::Retry {
                attempt,
                wait,
                reason: "waiting out the provider's rate limit",
            });
        }
        tokio::time::sleep(wait).await;
        (wait, shared)
    }

    /// One request. On a plan it carries the plan's current token, and the first 401 of a
    /// `complete` call refreshes that token and is retried at once (`renewed` records it).
    async fn attempt(
        &self,
        prepared: &Prepared,
        renewed: &mut bool,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<Reply, Failure> {
        let mut request = self.http.post(&prepared.url).body(prepared.body.clone());
        let token = match self.model.plan {
            Some(plan) => Some(plan_token(&self.http, plan, None).await?),
            None => None,
        };
        if let Some(token) = &token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        for (name, value) in &prepared.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        for (name, value) in &self.model.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let mut response = request.send().await.map_err(transport_failure)?;
        self.answered.set(true);
        let status = response.status();
        if !status.is_success() {
            let retry_after = retry_after(response.headers());
            let text = body_excerpt(&mut response).await;
            if let Some(token) = token
                .as_deref()
                .filter(|_| status == StatusCode::UNAUTHORIZED && !*renewed)
            {
                let plan = self.model.plan.expect("a token means a plan");
                plan_token(&self.http, plan, Some(token)).await?;
                *renewed = true;
                let message =
                    format!("HTTP {status}: the plan's token was turned away, so it was refreshed");
                return Err(Failure {
                    kind: ErrorKind::Auth,
                    status: Some(status.as_u16()),
                    retryable: true,
                    retry_after: Some(Duration::ZERO),
                    max_attempts: None,
                    pre_stream: true,
                    message,
                });
            }
            return Err(classify(status, retry_after, &text));
        }

        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .map(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or(value)
                    .trim()
                    .to_ascii_lowercase()
            });
        // Command Code answers NDJSON with its own content type, not an event stream.
        let ndjson = self.model.protocol == Protocol::CommandCode;
        if !ndjson
            && content_type
                .as_deref()
                .is_some_and(|content_type| content_type != "text/event-stream")
        {
            let body = body_excerpt(&mut response).await;
            let message = format!(
                "HTTP {status}: content-type is {ct}, not an event stream: {}",
                excerpt(&body),
                ct = content_type.as_deref().unwrap_or_default()
            );
            return Err(Failure::of(
                ErrorKind::BadResponse,
                Some(status.as_u16()),
                false,
                message,
            ));
        }

        let mut parser: Box<dyn StreamParser> = match self.model.protocol {
            Protocol::OpenAi => Box::new(openai::Parser::new(&self.model.tool_names)),
            Protocol::Anthropic => Box::new(anthropic::Parser::new(&self.model.tool_names)),
            Protocol::Responses => Box::new(responses::Parser::new(&self.model)),
            Protocol::CommandCode => Box::new(commandcode::Parser::new(&self.model.tool_names)),
        };
        let mut reply = Reply::default();
        let mut stream = response.bytes_stream();
        let mut lines = SseLines::default();
        let mut head: Vec<u8> = Vec::new();
        let mut saw_data = false;
        let mut done = false;
        'stream: while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| {
                Failure::of(
                    ErrorKind::Transport,
                    None,
                    true,
                    format!("stream interrupted: {}", error_chain(&e)),
                )
            })?;
            if head.len() < EXCERPT_BYTES {
                let take = (EXCERPT_BYTES - head.len()).min(chunk.len());
                head.extend_from_slice(&chunk[..take]);
            }
            lines.push(&chunk);
            while let Some(line) = lines.next_line() {
                let line = String::from_utf8_lossy(&line);
                if ndjson {
                    let data = line.trim();
                    if data.is_empty() {
                        continue;
                    }
                    saw_data = true;
                    let event: Value = serde_json::from_str(data).map_err(|e| {
                        Failure::of(
                            ErrorKind::BadResponse,
                            None,
                            true,
                            format!("malformed NDJSON: {e}"),
                        )
                    })?;
                    parser.event(&event, &mut reply, on_delta)?;
                    continue;
                }
                let Some(data) = line.trim().strip_prefix("data:") else {
                    continue;
                };
                saw_data = true;
                let data = data.trim();
                let Some(event) = parse_sse_data(data)? else {
                    parser.done();
                    done = true;
                    break 'stream;
                };
                parser.event(&event, &mut reply, on_delta)?;
            }
        }
        // A last line the server didn't end with a newline is still a line when it reads as
        // a whole event; a tail that doesn't is a torn one, refused below.
        let tail = String::from_utf8_lossy(lines.rest()).trim().to_string();
        let mut tail_read = false;
        if !done && !tail.is_empty() {
            let data = if ndjson {
                Some(tail.as_str())
            } else {
                tail.strip_prefix("data:").map(str::trim)
            };
            if !ndjson && data == Some("[DONE]") {
                parser.done();
                (saw_data, tail_read) = (true, true);
            } else if let Some(Ok(event)) = data.map(serde_json::from_str::<Value>) {
                parser.event(&event, &mut reply, on_delta)?;
                (saw_data, tail_read) = (true, true);
            }
        }
        if !saw_data {
            let noted = content_type.map_or(String::new(), |content_type| {
                format!(" (content-type {content_type})")
            });
            let message = format!(
                "HTTP {status}: the stream carried no events{noted}: {}",
                excerpt(&String::from_utf8_lossy(&head))
            );
            return Err(Failure::of(
                ErrorKind::BadResponse,
                Some(status.as_u16()),
                false,
                message,
            ));
        }
        if !tail_read {
            ensure_stream_consumed(lines.rest())?;
        }
        parser.finish(&mut reply)?;
        validate_reply(reply)
    }
}

/// Whether a failure paces every clone of the client: a 429, or a rate limit a stream named.
fn shares_cooldown(failure: &Failure) -> bool {
    failure.status == Some(429) || failure.kind == ErrorKind::RateLimited
}

/// The wait a response asks for: `retry-after-ms` when it names one, else `retry-after` in
/// seconds. A date or anything unreadable names none.
fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let header = |name: &str, unit: f64| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<f64>().ok())
            .and_then(|v| Duration::try_from_secs_f64(v / unit).ok())
    };
    header("retry-after-ms", 1000.0).or_else(|| header("retry-after", 1.0))
}

/// The token a request on `plan` carries: the saved one while it has time left, else a
/// refreshed one. `rejected` is a token the API just turned away.
async fn plan_token(
    http: &reqwest::Client,
    plan: Plan,
    rejected: Option<&str>,
) -> Result<String, crate::login::TokenError> {
    match plan {
        Plan::ChatGpt => crate::login::chatgpt::access_token(http, rejected).await,
        Plan::Grok => crate::login::grok::access_token(http, rejected).await,
    }
}

fn parse_sse_data(data: &str) -> Result<Option<Value>, Failure> {
    if data == "[DONE]" {
        return Ok(None);
    }
    serde_json::from_str(data).map(Some).map_err(|e| {
        Failure::of(
            ErrorKind::BadResponse,
            None,
            true,
            format!("malformed SSE JSON: {e}"),
        )
    })
}

fn ensure_stream_consumed(buffer: &[u8]) -> Result<(), Failure> {
    if buffer.iter().all(|b| b.is_ascii_whitespace()) {
        Ok(())
    } else {
        Err(Failure::of(
            ErrorKind::BadResponse,
            None,
            true,
            "stream ended with unconsumed data".into(),
        ))
    }
}

/// Only normal termination and an output-limit reply are usable; in particular, a content
/// filter must not turn a partial or reasoning-only attempt into a committed assistant turn.
/// A reply cut off at the context window is an output-limit reply, or an overflow when
/// nothing came back; a provider short of capacity is asked again. A reply with nothing to
/// commit — no text and no tool call — is asked again too, unless it stopped at the output
/// limit, which the agent answers with a reminder to think less.
fn validate_reply(mut reply: Reply) -> Result<Reply, Failure> {
    if let Some(reason) = reply.finish_reason.as_deref()
        && !matches!(reason, "stop" | "length" | "tool_calls")
    {
        let message = format!("response terminated abnormally: {reason}");
        match reason {
            "model_length" | "model_context_window_exceeded" => {
                if reply.text.trim().is_empty() && reply.tool_calls.is_empty() {
                    return Err(Failure::of(ErrorKind::Overflow, None, false, message));
                }
                reply.finish_reason = Some("length".into());
            }
            "insufficient_system_resource" | "error" | "overloaded" => {
                return Err(Failure::transient(message));
            }
            "refusal" | "content_filter" | "content-filter" | "safety" | "sensitive" => {
                return Err(Failure::refused(message));
            }
            _ => return Err(Failure::fatal(message)),
        }
    }
    if reply.text.trim().is_empty()
        && reply.tool_calls.is_empty()
        && reply.finish_reason.as_deref() != Some("length")
    {
        let what = match reply.reasoning_kept() {
            true => "reasoning-only response",
            false => "empty response",
        };
        let ended = match reply.finish_reason.as_deref() {
            Some(reason) => format!(" with finish reason `{reason}`"),
            None => " without a termination reason".into(),
        };
        // What the discarded reply cost, so a session log shows a reasoning-only stop that
        // quietly billed tokens.
        let cost = format!(
            " ({} output tokens, {} reasoning)",
            reply.usage.completion, reply.usage.reasoning
        );
        return Err(Failure::transient(format!("{what}{ended}{cost}")));
    }
    Ok(reply)
}

/// A copy of `messages` shaped as strictly as a provider can ask: it opens on the user
/// turn, no two turns share a role (same-role neighbours merge), no text block is empty,
/// no tool-call id appears twice, no tool result is left without its call and no call without
/// its result. Built for the
/// one resend after a structural 400/422; stored history keeps its own shape.
fn strict_projection(messages: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    let mut started = false;
    let mut calls: BTreeSet<String> = BTreeSet::new();
    let mut answered: BTreeSet<String> = BTreeSet::new();
    // The calls a later result answers. A call no result follows is dropped below, as
    // providers refuse it the same way they refuse a result without its call.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut resolved: BTreeSet<&str> = BTreeSet::new();
    for message in messages {
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            seen.extend(call["id"].as_str());
        }
        if message["role"] == "tool"
            && let Some(id) = message["tool_call_id"].as_str()
            && seen.contains(id)
        {
            resolved.insert(id);
        }
    }
    for message in messages {
        let role = message["role"].as_str().unwrap_or_default();
        if role == "system" {
            if !started && out.is_empty() {
                out.push(message.clone());
            }
            continue;
        }
        if !started {
            if role != "user" {
                continue;
            }
            started = true;
        }
        match role {
            "tool" => {
                let id = message["tool_call_id"].as_str().unwrap_or_default();
                if id.is_empty() || !calls.contains(id) || !answered.insert(id.to_string()) {
                    continue;
                }
                let mut tool = message.clone();
                tool["tool_call_id"] = id.into();
                out.push(tool);
            }
            "assistant" => {
                let mut kept: Vec<Value> = Vec::new();
                for call in message["tool_calls"].as_array().into_iter().flatten() {
                    let id = call["id"].as_str().unwrap_or_default();
                    if resolved.contains(id) && calls.insert(id.to_string()) {
                        kept.push(call.clone());
                    }
                }
                let parts = nonempty_parts(message);
                if parts.is_empty() && kept.is_empty() {
                    continue;
                }
                match out.last_mut().filter(|last| last["role"] == "assistant") {
                    Some(last) => {
                        let mut merged = nonempty_parts(last);
                        merged.extend(parts);
                        last["content"] = parts_content(merged);
                        let mut tool_calls =
                            last["tool_calls"].as_array().cloned().unwrap_or_default();
                        tool_calls.extend(kept);
                        if !tool_calls.is_empty() {
                            last["tool_calls"] = Value::Array(tool_calls);
                        }
                        for (key, value) in extra_fields(message) {
                            match last.get_mut(key.as_str()) {
                                Some(Value::Array(existing)) => {
                                    if let Value::Array(more) = value {
                                        existing.extend(more);
                                    }
                                }
                                Some(_) => {}
                                None => last[key.as_str()] = value,
                            }
                        }
                    }
                    None => {
                        let mut assistant = message.clone();
                        assistant["content"] = parts_content(parts);
                        if let Some(object) = assistant.as_object_mut() {
                            object.remove("tool_calls");
                        }
                        if !kept.is_empty() {
                            assistant["tool_calls"] = Value::Array(kept);
                        }
                        out.push(assistant);
                    }
                }
            }
            role => {
                let parts = nonempty_parts(message);
                if parts.is_empty() {
                    continue;
                }
                match out.last_mut().filter(|last| last["role"] == role) {
                    Some(last) => {
                        let mut merged = nonempty_parts(last);
                        merged.extend(parts);
                        last["content"] = parts_content(merged);
                    }
                    None => {
                        let mut turn = message.clone();
                        turn["content"] = parts_content(parts);
                        out.push(turn);
                    }
                }
            }
        }
    }
    out
}

/// A message's fields other than the role, content and tool calls, sorted: a merged turn
/// keeps them, so a provider's reasoning channel survives the resend.
fn extra_fields(message: &Value) -> Vec<(String, Value)> {
    let mut fields: Vec<(String, Value)> = message
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| !matches!(key.as_str(), "role" | "content" | "tool_calls"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    fields
}

/// A message's content as parts, its empty text blocks dropped: a string is one text part,
/// a list keeps everything but text that is whitespace-only.
fn nonempty_parts(message: &Value) -> Vec<Value> {
    match &message["content"] {
        Value::String(text) if !text.trim().is_empty() => {
            vec![json!({"type": "text", "text": text})]
        }
        Value::String(_) | Value::Null => Vec::new(),
        Value::Array(parts) => parts
            .iter()
            .filter(|part| match part["type"].as_str() {
                Some("text") => part["text"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty()),
                _ => true,
            })
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

/// Content built back from parts: one string when they are all text, the list otherwise, so
/// image parts survive the resend.
fn parts_content(parts: Vec<Value>) -> Value {
    if parts.iter().any(|part| part["type"] != "text") {
        return Value::Array(parts);
    }
    let joined = parts
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Value::String(joined)
}

pub fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod projection {
    use super::*;

    fn messages(value: Value) -> Vec<Value> {
        value.as_array().cloned().unwrap()
    }

    #[test]
    fn the_projection_opens_on_the_user_turn_and_drops_empty_blocks() {
        let history = messages(json!([
            {"role": "system", "content": "sys"},
            {"role": "assistant", "content": "stray"},
            {"role": "user", "content": "  "},
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": ""},
        ]));
        assert_eq!(
            strict_projection(&history),
            messages(json!([
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "hi"},
            ]))
        );
    }

    #[test]
    fn the_projection_merges_same_role_turns_and_keeps_tool_exchanges_unique() {
        let call = |id: &str, name: &str| json!({"id": id, "type": "function", "function": {"name": name, "arguments": "{}"}});
        let history = messages(json!([
            {"role": "user", "content": "one"},
            {"role": "user", "content": "two"},
            {"role": "assistant", "content": "a", "tool_calls": [call("x", "read"), call("x", "read")]},
            {
                "role": "assistant",
                "content": "b",
                "tool_calls": [call("x", "read"), call("y", "grep")],
                "reasoning_items": [{"type": "thinking", "thinking": "t"}],
            },
            {"role": "tool", "tool_call_id": "x", "content": "first"},
            {"role": "tool", "tool_call_id": "x", "content": "second"},
            {"role": "tool", "tool_call_id": "y", "content": "ok"},
            {"role": "tool", "tool_call_id": "z", "content": "orphan"},
        ]));
        let projected = strict_projection(&history);
        assert_eq!(projected.len(), 4, "{projected:?}");
        assert_eq!(projected[0], json!({"role": "user", "content": "one\ntwo"}));
        assert_eq!(projected[1]["role"], "assistant");
        assert_eq!(projected[1]["content"], "a\nb");
        let ids: Vec<&str> = projected[1]["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|call| call["id"].as_str())
            .collect();
        assert_eq!(ids, ["x", "y"]);
        assert_eq!(
            projected[1]["reasoning_items"],
            json!([{"type": "thinking", "thinking": "t"}])
        );
        assert_eq!(
            projected[2],
            json!({"role": "tool", "tool_call_id": "x", "content": "first"})
        );
        assert_eq!(
            projected[3],
            json!({"role": "tool", "tool_call_id": "y", "content": "ok"})
        );
    }

    #[test]
    fn the_projection_drops_a_call_no_result_answers() {
        let call = |id: &str| json!({"id": id, "type": "function", "function": {"name": "read", "arguments": "{}"}});
        let history = messages(json!([
            {"role": "user", "content": "go"},
            {"role": "assistant", "content": "reading", "tool_calls": [call("a"), call("lost")]},
            {"role": "tool", "tool_call_id": "a", "content": "ok"},
            {"role": "assistant", "content": "", "tool_calls": [call("gone")]},
            {"role": "user", "content": "next"},
        ]));
        assert_eq!(
            strict_projection(&history),
            messages(json!([
                {"role": "user", "content": "go"},
                {"role": "assistant", "content": "reading", "tool_calls": [call("a")]},
                {"role": "tool", "tool_call_id": "a", "content": "ok"},
                {"role": "user", "content": "next"},
            ]))
        );
    }

    #[test]
    fn the_projection_keeps_image_parts_and_drops_empty_text_before_them() {
        let history = messages(json!([
            {"role": "user", "content": [
                {"type": "text", "text": "  "},
                {"type": "text", "text": "look"},
                {"type": "image_url", "image_url": {"url": "data:x"}},
            ]},
        ]));
        assert_eq!(
            strict_projection(&history),
            messages(json!([
                {"role": "user", "content": [
                    {"type": "text", "text": "look"},
                    {"type": "image_url", "image_url": {"url": "data:x"}},
                ]},
            ]))
        );
    }
}
