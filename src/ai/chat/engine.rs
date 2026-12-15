//! HTTP and CLI chat turn execution with SSE framing, backpressure, and cancellation.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::ai::providers::{ChatProvider, ChatWire, ProviderConfig};
use crate::core::domain::{Message, Role};

const ERROR_BODY_LIMIT: usize = 16 * 1024;
const BATCH_BODY_LIMIT: usize = 16 * 1024 * 1024;
const SSE_LINE_LIMIT: usize = 256 * 1024;
const ANSWER_BYTE_LIMIT: usize = 2 * 1024 * 1024;
const ANTHROPIC_API_VERSION: &str = "2026-10-21";
const ANTHROPIC_MAX_TOKENS: u32 = 4096;

/// Failure modes produced while preparing or streaming a chat turn.
#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error("chat provider is not configured")]
    NotConfigured,
    #[error("API key is required for this chat provider")]
    MissingKey,
    #[error("network request failed: {0}")]
    Request(reqwest::Error),
    #[error("provider returned HTTP {status}: {message}")]
    Status { status: u16, message: String },
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("{0}")]
    Cli(String),
}

/// Whether a failed turn can move on to the next provider before streaming.
pub fn moves_on(err: &ChatError) -> bool {
    matches!(
        err,
        ChatError::Request(_)
            | ChatError::Cli(_)
            | ChatError::Status {
                status: 402 | 408 | 429 | 500..=599,
                ..
            }
    )
}

/// Per-turn prompt and image attachments supplied alongside the conversation history.
#[derive(Debug, Clone, Default)]
pub struct TurnContext {
    pub system: Option<String>,
    pub images: Vec<String>,
    /// Research tools for this turn (#180): the user's allowed `(server, tool)` MCP tools.
    /// Only the Claude Code CLI acts on it; None keeps every tool off.
    pub research: Option<Vec<(String, String)>>,
}

pub fn loading_http_client() -> reqwest::Client {
    crate::core::network::loading_chat_client()
}

/// Returns the shared HTTP client configured for standard chat turns.
pub fn http_client() -> reqwest::Client {
    crate::core::network::chat_client()
}

/// Anthropic's native API takes `x-api-key`; everything else takes a bearer token.
fn with_key(
    request: reqwest::RequestBuilder,
    wire: ChatWire,
    key: &str,
) -> reqwest::RequestBuilder {
    if wire == ChatWire::Anthropic {
        request.header("x-api-key", key)
    } else {
        request.bearer_auth(key)
    }
}

pub(super) async fn wait_for_cancellation(cancel: &mut watch::Receiver<bool>) {
    while !*cancel.borrow_and_update() {
        if cancel.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Streams a chat turn and invokes `on_text` synchronously for each text delta.
pub async fn stream_chat(
    client: &reqwest::Client,
    config: &ProviderConfig,
    history: &[Message],
    context: &TurnContext,
    cancel: Arc<watch::Receiver<bool>>,
    mut on_text: impl FnMut(&str),
) -> Result<String, ChatError> {
    stream_chat_bounded(client, config, history, context, cancel, |delta| {
        on_text(&delta);
        std::future::ready(())
    })
    .await
}

/// Streams a chat turn and awaits `on_text` for each text delta before reading further.
pub async fn stream_chat_bounded<F: Future<Output = ()>>(
    client: &reqwest::Client,
    config: &ProviderConfig,
    history: &[Message],
    context: &TurnContext,
    cancel: Arc<watch::Receiver<bool>>,
    on_text: impl FnMut(String) -> F,
) -> Result<String, ChatError> {
    let started = Instant::now();
    let redactor = Redactor {
        key: &config.api_key,
    };
    let outcome = execute_turn(client, config, history, context, cancel, on_text)
        .await
        .map_err(|err| public_error(err, &redactor));
    tracing::debug!(
        provider = %config.id,
        elapsed_ms = started.elapsed().as_millis() as u64,
        ok = outcome.is_ok(),
        "chat turn finished"
    );
    outcome
}

/// True when `extra` more bytes still keep an answer of `current` bytes within the limit.
fn fits(current: usize, extra: usize) -> bool {
    current
        .checked_add(extra)
        .is_some_and(|total| total <= ANSWER_BYTE_LIMIT)
}

/// How a request authenticates itself.
enum Auth<'a> {
    /// The bundled providers: `with_key` picks the header for the wire.
    WireKey(ChatWire, &'a str),
    /// A custom provider: at most one header, possibly none.
    Header(Option<(String, String)>),
}

/// Everything needed to send one request, before it is tied to a client.
struct RequestParts<'a> {
    method: reqwest::Method,
    url: String,
    auth: Auth<'a>,
    anthropic: bool,
    body: Value,
}

impl<'a> RequestParts<'a> {
    fn new(
        provider: &ChatProvider,
        config: &'a ProviderConfig,
        url: String,
        body: Value,
    ) -> Result<Self, ChatError> {
        let (method, auth) = match &config.custom {
            Some(custom) => {
                let method =
                    reqwest::Method::from_bytes(custom.method.as_bytes()).map_err(|_| {
                        ChatError::Protocol(format!("unsupported HTTP method '{}'", custom.method))
                    })?;
                (method, Auth::Header(custom.header(&config.api_key)))
            }
            None => (
                reqwest::Method::POST,
                Auth::WireKey(provider.wire, &config.api_key),
            ),
        };
        Ok(Self {
            method,
            url,
            auth,
            anthropic: provider.wire == ChatWire::Anthropic,
            body,
        })
    }

    fn into_builder(self, client: &reqwest::Client) -> reqwest::RequestBuilder {
        let request = client.request(self.method, self.url);
        let mut request = match self.auth {
            Auth::WireKey(wire, key) => with_key(request, wire, key),
            Auth::Header(Some((name, value))) => request.header(name, value),
            Auth::Header(None) => request,
        };
        if self.anthropic {
            request = request.header("anthropic-version", ANTHROPIC_API_VERSION);
        }
        request.json(&self.body)
    }
}

async fn execute_turn<F: Future<Output = ()>>(
    client: &reqwest::Client,
    config: &ProviderConfig,
    history: &[Message],
    context: &TurnContext,
    cancel: Arc<watch::Receiver<bool>>,
    mut on_text: impl FnMut(String) -> F,
) -> Result<String, ChatError> {
    let provider = config.chat_definition().ok_or(ChatError::NotConfigured)?;
    let needs_key = config
        .custom
        .as_ref()
        .map_or(provider.requires_key, |c| c.auth != "none");
    if needs_key && config.api_key.trim().is_empty() {
        return Err(ChatError::MissingKey);
    }
    if provider.wire == ChatWire::Cli {
        return super::cli::stream(config, history, context, cancel, on_text).await;
    }
    let endpoint = config.endpoint().ok_or(ChatError::NotConfigured)?;
    if *cancel.borrow() {
        return Ok(String::new());
    }

    let batch = config.custom.as_ref().filter(|c| !c.streaming);
    let body = encode_request_payload(provider, config, history, context, batch.is_none());
    let request = RequestParts::new(&provider, config, endpoint, body)?.into_builder(client);

    let mut cancel_rx = (*cancel).clone();
    let response = tokio::select! {
        sent = request.send() => sent.map_err(ChatError::Request)?,
        _ = wait_for_cancellation(&mut cancel_rx) => return Ok(String::new()),
    };

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let read = tokio::select! {
            read = crate::core::network::read_body(response, ERROR_BODY_LIMIT) => read,
            _ = wait_for_cancellation(&mut cancel_rx) => return Ok(String::new()),
        };
        let message = read.map_or_else(
            |err| err.to_string(),
            |bytes| String::from_utf8_lossy(&bytes).into_owned(),
        );
        return Err(ChatError::Status { status, message });
    }

    match batch {
        Some(custom) => {
            let read = tokio::select! {
                read = crate::core::network::read_body(response, BATCH_BODY_LIMIT) => read,
                _ = wait_for_cancellation(&mut cancel_rx) => return Ok(String::new()),
            };
            let bytes = read.map_err(|err| ChatError::Protocol(err.to_string()))?;
            let raw = String::from_utf8(bytes)
                .map_err(|_| ChatError::Protocol("response body was not valid UTF-8".into()))?;
            let answer = custom.text(&raw).map_err(ChatError::Protocol)?;
            if !fits(0, answer.len()) {
                return Err(ChatError::Protocol(
                    "response text exceeded the size limit".into(),
                ));
            }
            tokio::select! {
                () = on_text(answer.clone()) => Ok(answer),
                _ = wait_for_cancellation(&mut cancel_rx) => Ok(String::new()),
            }
        }
        None => {
            let reader = StreamReader {
                wire: provider.wire,
                provider_id: &config.id,
                opened: Instant::now(),
            };
            reader.run(response, &mut cancel_rx, on_text).await
        }
    }
}

/// What a processed stream line means for the loop reading the body.
enum Flow {
    More,
    Finished,
    Cancelled,
}

struct StreamReader<'a> {
    wire: ChatWire,
    provider_id: &'a str,
    opened: Instant,
}

impl StreamReader<'_> {
    async fn run<F: Future<Output = ()>>(
        &self,
        response: reqwest::Response,
        cancel_rx: &mut watch::Receiver<bool>,
        mut on_text: impl FnMut(String) -> F,
    ) -> Result<String, ChatError> {
        let mut chunks = response.bytes_stream();
        let mut buffer: Vec<u8> = Vec::new();
        let mut answer = String::new();

        loop {
            let next = tokio::select! {
                next = chunks.next() => next,
                _ = wait_for_cancellation(cancel_rx) => return Ok(answer),
            };
            let Some(chunk) = next else { break };
            buffer.extend_from_slice(&chunk.map_err(ChatError::Request)?);

            while let Some(end) = buffer.iter().position(|&b| b == b'\n') {
                let raw: Vec<u8> = buffer.drain(..=end).collect();
                let line = trim_eol(&raw);
                if line.len() > SSE_LINE_LIMIT {
                    return Err(ChatError::Protocol(
                        "SSE line exceeded the size limit".into(),
                    ));
                }
                match self
                    .consume(line, &mut answer, &mut on_text, cancel_rx)
                    .await?
                {
                    Flow::More => {}
                    Flow::Finished => {
                        return non_blank(answer, "stream completed without an answer");
                    }
                    Flow::Cancelled => return Ok(answer),
                }
            }
            if buffer.len() > SSE_LINE_LIMIT {
                return Err(ChatError::Protocol(
                    "unterminated SSE line exceeded the size limit".into(),
                ));
            }
        }

        let leftover = trim_eol(&buffer);
        if !leftover.is_empty() {
            match self
                .consume(leftover, &mut answer, &mut on_text, cancel_rx)
                .await?
            {
                Flow::More => {}
                Flow::Finished => return non_blank(answer, "stream completed without an answer"),
                Flow::Cancelled => return Ok(answer),
            }
        }

        if answer.trim().is_empty() {
            return Err(ChatError::Protocol(
                "stream closed without an answer".into(),
            ));
        }
        Err(ChatError::Protocol(
            "stream ended before confirming completion; the partial text was kept".into(),
        ))
    }

    /// Interprets one line and, for a text delta, hands it to the consumer.
    async fn consume<F: Future<Output = ()>>(
        &self,
        line: &[u8],
        answer: &mut String,
        on_text: &mut impl FnMut(String) -> F,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> Result<Flow, ChatError> {
        let piece = match decode_sse_line(self.wire, line)? {
            SseOutcome::Ignore => return Ok(Flow::More),
            SseOutcome::Done => return Ok(Flow::Finished),
            SseOutcome::Delta(piece) if piece.is_empty() => return Ok(Flow::More),
            SseOutcome::Delta(piece) => piece,
        };
        if !fits(answer.len(), piece.len()) {
            return Err(ChatError::Protocol(
                "streamed answer exceeded the size limit".into(),
            ));
        }
        if answer.is_empty() {
            tracing::debug!(
                provider = %self.provider_id,
                ttft_ms = self.opened.elapsed().as_millis() as u64,
                "received first chat delta"
            );
        }
        answer.push_str(&piece);
        tokio::select! {
            () = on_text(piece) => Ok(Flow::More),
            _ = wait_for_cancellation(cancel_rx) => Ok(Flow::Cancelled),
        }
    }
}

fn trim_eol(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Passes the answer through unless it is blank, which is reported as `blank_msg`.
fn non_blank(answer: String, blank_msg: &str) -> Result<String, ChatError> {
    if answer.trim().is_empty() {
        Err(ChatError::Protocol(blank_msg.into()))
    } else {
        Ok(answer)
    }
}

fn encode_request_payload(
    provider: ChatProvider,
    config: &ProviderConfig,
    history: &[Message],
    context: &TurnContext,
    stream: bool,
) -> Value {
    let attach_images = provider.supports_images
        && !context.images.is_empty()
        && history.last().is_some_and(|m| m.role == Role::User);
    let last_index = history.len().saturating_sub(1);

    if provider.wire == ChatWire::Anthropic {
        let mut system_parts: Vec<&str> = Vec::new();
        if let Some(sys) = context.system.as_deref().filter(|s| !s.is_empty()) {
            system_parts.push(sys);
        }
        for msg in history.iter().filter(|m| m.role == Role::System) {
            if !msg.content.is_empty() {
                system_parts.push(&msg.content);
            }
        }
        let mut messages = Vec::new();
        for (idx, msg) in history.iter().enumerate() {
            if msg.role == Role::System {
                continue;
            }
            let role_label = match msg.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => unreachable!(),
            };
            let mut blocks = vec![json!({ "type": "text", "text": msg.content })];
            if attach_images && idx == last_index {
                for img in &context.images {
                    blocks.push(json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": "image/png",
                            "data": img,
                        }
                    }));
                }
            }
            messages.push(json!({
                "role": role_label,
                "content": blocks,
            }));
        }
        let mut body = json!({
            "model": config.model,
            "max_tokens": ANTHROPIC_MAX_TOKENS,
            "messages": messages,
            "stream": stream,
        });
        if !system_parts.is_empty() {
            body["system"] = Value::String(system_parts.join("\n\n"));
        }
        body
    } else {
        let mut messages = Vec::new();
        if let Some(sys) = &context.system {
            messages.push(json!({
                "role": "system",
                "content": sys,
            }));
        }
        for (idx, msg) in history.iter().enumerate() {
            let role_label = match msg.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            };
            let content = if attach_images && idx == last_index {
                let mut parts = vec![json!({ "type": "text", "text": msg.content })];
                for img in &context.images {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:image/png;base64,{img}"),
                        }
                    }));
                }
                Value::Array(parts)
            } else {
                Value::String(msg.content.clone())
            };
            messages.push(json!({
                "role": role_label,
                "content": content,
            }));
        }
        if stream {
            json!({ "model": config.model, "messages": messages, "stream": true })
        } else {
            json!({ "model": config.model, "messages": messages, "stream": false })
        }
    }
}

/// The Anthropic stream events that matter here; any other shape is ignored.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum AnthropicEvent {
    #[serde(rename = "content_block_delta")]
    Delta { delta: DeltaBody },
    #[serde(rename = "message_stop")]
    Stop,
    #[serde(other)]
    Other,
}

/// Only visible text is kept, so thinking deltas never reach the answer.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum DeltaBody {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(other)]
    Other,
}

#[derive(Debug, PartialEq, Eq)]
enum SseOutcome {
    Ignore,
    Delta(String),
    Done,
}

fn decode_sse_line(wire: ChatWire, raw_line: &[u8]) -> Result<SseOutcome, ChatError> {
    let text_line = std::str::from_utf8(raw_line)
        .map_err(|_| ChatError::Protocol("SSE stream contained invalid UTF-8".into()))?;
    let Some(after_prefix) = text_line.strip_prefix("data:") else {
        return Ok(SseOutcome::Ignore);
    };
    let payload = after_prefix.trim();
    if payload.is_empty() {
        return Ok(SseOutcome::Ignore);
    }
    if payload == "[DONE]" {
        return Ok(SseOutcome::Done);
    }
    let parsed: Value = serde_json::from_str(payload)
        .map_err(|err| ChatError::Protocol(format!("malformed SSE JSON: {err}")))?;

    if let Some(err_field) = parsed.get("error")
        && let Some(msg) = err_field
            .as_str()
            .or_else(|| err_field.get("message").and_then(Value::as_str))
    {
        return Err(ChatError::Protocol(msg.to_owned()));
    }

    match wire {
        ChatWire::OpenAi => {
            if let Some(delta) = parsed
                .pointer("/choices/0/delta/content")
                .and_then(Value::as_str)
            {
                Ok(SseOutcome::Delta(delta.to_owned()))
            } else {
                Ok(SseOutcome::Ignore)
            }
        }
        ChatWire::Anthropic => Ok(
            match serde_json::from_value(parsed).unwrap_or(AnthropicEvent::Other) {
                AnthropicEvent::Stop => SseOutcome::Done,
                AnthropicEvent::Delta {
                    delta: DeltaBody::Text { text },
                } => SseOutcome::Delta(text),
                AnthropicEvent::Delta { .. } | AnthropicEvent::Other => SseOutcome::Ignore,
            },
        ),
        ChatWire::Cli => Ok(SseOutcome::Ignore),
    }
}

/// Removes the API key from text that may be shown to the user.
struct Redactor<'a> {
    key: &'a str,
}

impl Redactor<'_> {
    fn scrub(&self, text: String) -> String {
        if self.key.is_empty() {
            return text;
        }
        let text = text.replace(self.key, "[redacted]");
        let bare = self.key.trim();
        if bare.is_empty() || bare == self.key {
            return text;
        }
        text.replace(bare, "[redacted]")
    }
}

/// Makes an error safe to show: no URL on transport errors, no key in messages.
fn public_error(err: ChatError, redactor: &Redactor) -> ChatError {
    if let ChatError::Protocol(message) = err {
        return ChatError::Protocol(redactor.scrub(message));
    }
    if let ChatError::Status { status, message } = err {
        return ChatError::Status {
            status,
            message: redactor.scrub(message),
        };
    }
    if let ChatError::Request(inner) = err {
        return ChatError::Request(inner.without_url());
    }
    err
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_on_not_configured() {
        assert!(!moves_on(&ChatError::NotConfigured));
    }

    #[test]
    fn moves_on_missing_key() {
        assert!(!moves_on(&ChatError::MissingKey));
    }

    #[test]
    fn moves_on_request() {
        let error = http_client().get("not a URL").build().unwrap_err();
        assert!(moves_on(&ChatError::Request(error)));
    }

    #[test]
    fn moves_on_status() {
        for (status, expected) in [
            (400, false),
            (402, true),
            (408, true),
            (429, true),
            (499, false),
            (500, true),
            (599, true),
            (600, false),
        ] {
            let error = ChatError::Status {
                status,
                message: String::new(),
            };
            assert_eq!(moves_on(&error), expected, "HTTP {status}");
        }
    }

    #[test]
    fn moves_on_protocol() {
        assert!(!moves_on(&ChatError::Protocol("invalid response".into())));
    }

    #[test]
    fn moves_on_cli() {
        assert!(moves_on(&ChatError::Cli("could not start".into())));
    }

    #[test]
    fn saved_sources_do_not_change_provider_request_body() {
        use crate::ai::chat::session::ChatSession;
        use crate::db::{Database, conversations};
        let body = |saved: bool| {
            let db = Database::in_memory().unwrap();
            let mut chat = ChatSession::new();
            chat.begin(Some(&db), "First question").unwrap();
            let row = chat.reply_row().unwrap().to_owned();
            chat.push_delta(Some(&db), "First answer [1]");
            chat.finish();
            if saved {
                conversations::set_message_sources(
                    db.connection(),
                    &row,
                    r#"{"sources":[{"id":"line"}],"cite_max":1,"cite_notes":0}"#,
                )
                .unwrap();
            }
            let history = chat.begin(Some(&db), "Second question").unwrap();
            encode_request_payload(
                *ChatProvider::by_id("ollama").unwrap(),
                &ProviderConfig::new("ollama", "k", "model"),
                &history,
                &TurnContext {
                    system: None,
                    images: Vec::new(),
                    research: None,
                },
                true,
            )
        };
        assert_eq!(body(false), body(true));
    }

    #[test]
    fn openai_payload_places_system_prompt_before_history_with_streaming() {
        let provider = ChatProvider::by_id("ollama").unwrap();
        let config = ProviderConfig::new("ollama", "k", "gpt-4o");
        let history = [
            Message::user("What is ownership?"),
            Message::assistant("Each value has one owner."),
        ];
        let ctx = TurnContext {
            system: Some("Reply tersely.".into()),
            images: Vec::new(),
            research: None,
        };
        let body = encode_request_payload(*provider, &config, &history, &ctx, true);
        assert_eq!(body["stream"], true);
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(
            msgs[0],
            json!({"role": "system", "content": "Reply tersely."})
        );
        assert_eq!(
            msgs[1],
            json!({"role": "user", "content": "What is ownership?"})
        );
        assert_eq!(
            msgs[2],
            json!({"role": "assistant", "content": "Each value has one owner."})
        );
    }

    #[test]
    fn openai_payload_formats_multiple_images_on_single_user_turn() {
        let provider = ChatProvider::by_id("ollama").unwrap();
        let config = ProviderConfig::new("ollama", "k", "gpt-4o");
        let history = [Message::user("Inspect these screenshots")];
        let ctx = TurnContext {
            system: None,
            images: vec!["IMG_ONE".into(), "IMG_TWO".into()],
            research: None,
        };
        let body = encode_request_payload(*provider, &config, &history, &ctx, true);
        let parts = body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[0],
            json!({"type": "text", "text": "Inspect these screenshots"})
        );
        assert_eq!(
            parts[1],
            json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,IMG_ONE"}})
        );
        assert_eq!(
            parts[2],
            json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,IMG_TWO"}})
        );
    }

    #[test]
    fn openai_payload_attaches_images_only_to_final_user_turn() {
        let provider = ChatProvider::by_id("ollama").unwrap();
        let config = ProviderConfig::new("ollama", "k", "m");
        let history = [
            Message::user("Earlier question"),
            Message::assistant("Earlier answer"),
            Message::user("Latest question with image"),
        ];
        let ctx = TurnContext {
            system: None,
            images: vec!["BASE64_PNG".into()],
            research: None,
        };
        let body = encode_request_payload(*provider, &config, &history, &ctx, true);
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["content"], "Earlier question");
        assert_eq!(msgs[1]["content"], "Earlier answer");
        assert!(msgs[2]["content"].is_array());
    }

    #[test]
    fn openai_sse_recognizes_deltas_done_and_skips_noise() {
        let openai = ChatProvider::by_id("ollama").unwrap();
        assert_eq!(
            decode_sse_line(
                openai.wire,
                br#"data: {"choices":[{"delta":{"content":"chunk"}}]}"#
            )
            .unwrap(),
            SseOutcome::Delta("chunk".into())
        );
        assert_eq!(
            decode_sse_line(openai.wire, b"data: [DONE]").unwrap(),
            SseOutcome::Done
        );
        assert_eq!(
            decode_sse_line(openai.wire, b": still alive").unwrap(),
            SseOutcome::Ignore
        );
        assert_eq!(
            decode_sse_line(openai.wire, b"").unwrap(),
            SseOutcome::Ignore
        );
    }

    #[test]
    fn sse_surfaces_error_fields_and_invalid_json_as_protocol_errors() {
        let openai = ChatProvider::by_id("ollama").unwrap();
        let err = decode_sse_line(openai.wire, br#"data: {"error":"rate limit hit"}"#).unwrap_err();
        assert!(matches!(err, ChatError::Protocol(ref s) if s.contains("rate limit hit")));

        let bad = decode_sse_line(openai.wire, b"data: {unclosed").unwrap_err();
        assert!(matches!(bad, ChatError::Protocol(_)));
    }

    #[test]
    fn anthropic_wire_sends_x_api_key_not_bearer() {
        crate::core::install_tls_provider();
        let client = reqwest::Client::new();
        let request = with_key(
            client.post("https://example.test"),
            ChatWire::Anthropic,
            "sk-a",
        )
        .build()
        .unwrap();
        assert_eq!(request.headers()["x-api-key"], "sk-a");
        assert!(request.headers().get("authorization").is_none());
        let request = with_key(
            client.post("https://example.test"),
            ChatWire::OpenAi,
            "sk-a",
        )
        .build()
        .unwrap();
        assert_eq!(request.headers()["authorization"], "Bearer sk-a");
    }

    #[tokio::test]
    async fn custom_bearer_provider_without_key_fails_before_connecting() {
        let mut config = ProviderConfig::new("custom-test", "", "gpt-4o");
        config.custom = Some(Default::default());
        config.base_url = "http://127.0.0.1:1/v1/chat/completions".into();
        let res = stream_chat(
            &http_client(),
            &config,
            &[Message::user("ping")],
            &TurnContext::default(),
            Arc::new(watch::channel(false).1),
            |_| {},
        )
        .await;
        assert!(matches!(res, Err(ChatError::MissingKey)));
    }

    #[test]
    fn anthropic_payload_merges_system_entries_and_formats_image_blocks() {
        let provider = ChatProvider {
            id: "anthropic-test",
            name: "Anthropic",
            endpoint: "https://example.test/v1/messages",
            wire: ChatWire::Anthropic,
            supports_images: true,
            requires_key: true,
        };
        let config = ProviderConfig::new("anthropic-test", "k", "claude-sonnet");
        let history = [
            Message {
                role: Role::System,
                content: "History system note.".into(),
                images: Vec::new(),
            },
            Message::user("Describe this diagram"),
        ];
        let ctx = TurnContext {
            system: Some("Context system note.".into()),
            images: vec!["RAW_PNG".into()],
            research: None,
        };
        let body = encode_request_payload(provider, &config, &history, &ctx, true);
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(
            body["system"],
            "Context system note.\n\nHistory system note."
        );
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["role"], "user");
        let blocks = msgs[0]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0],
            json!({"type": "text", "text": "Describe this diagram"})
        );
        assert_eq!(
            blocks[1],
            json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": "RAW_PNG",
                }
            })
        );
    }

    #[test]
    fn anthropic_sse_extracts_text_deltas_ignores_thinking_and_stops() {
        let text_line = br#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"visible"}}"#;
        let thinking_line = br#"data: {"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hidden"}}"#;
        let stop_line = br#"data: {"type":"message_stop"}"#;

        assert_eq!(
            decode_sse_line(ChatWire::Anthropic, text_line).unwrap(),
            SseOutcome::Delta("visible".into())
        );
        assert_eq!(
            decode_sse_line(ChatWire::Anthropic, thinking_line).unwrap(),
            SseOutcome::Ignore
        );
        assert_eq!(
            decode_sse_line(ChatWire::Anthropic, stop_line).unwrap(),
            SseOutcome::Done
        );
    }

    #[tokio::test]
    async fn empty_deltas_never_reach_the_consumer() {
        let reader = StreamReader {
            wire: ChatWire::OpenAi,
            provider_id: "test",
            opened: Instant::now(),
        };
        let (_keep_open, mut cancel) = watch::channel(false);
        let mut answer = String::new();
        let mut seen: Vec<String> = Vec::new();
        let mut on_text = |piece: String| {
            seen.push(piece);
            std::future::ready(())
        };
        for line in [
            &br#"data: {"choices":[{"delta":{"content":""}}]}"#[..],
            &br#"data: {"choices":[{"delta":{"content":"hi"}}]}"#[..],
        ] {
            reader
                .consume(line, &mut answer, &mut on_text, &mut cancel)
                .await
                .unwrap();
        }
        assert_eq!(seen, ["hi"]);
        assert_eq!(answer, "hi");
    }

    #[test]
    fn api_key_is_redacted_even_with_surrounding_whitespace() {
        let redactor = Redactor {
            key: " sk-secret\n",
        };
        let text = "bad key sk-secret and  sk-secret\n end".to_string();
        let scrubbed = redactor.scrub(text);
        assert!(!scrubbed.contains("sk-secret"));
        assert!(scrubbed.contains("[redacted]"));

        let status = public_error(
            ChatError::Status {
                status: 401,
                message: "key sk-secret rejected".into(),
            },
            &redactor,
        );
        assert!(
            matches!(status, ChatError::Status { ref message, .. } if message == "key [redacted] rejected")
        );
        let protocol = public_error(ChatError::Protocol("echo sk-secret".into()), &redactor);
        assert!(matches!(protocol, ChatError::Protocol(ref m) if m == "echo [redacted]"));

        let none = Redactor { key: "" };
        assert_eq!(none.scrub("unchanged".into()), "unchanged");
    }

    #[test]
    fn answer_limit_check_is_inclusive_and_overflow_safe() {
        assert!(fits(ANSWER_BYTE_LIMIT - 3, 3));
        assert!(!fits(ANSWER_BYTE_LIMIT - 3, 4));
        assert!(!fits(usize::MAX, 1));
    }
}
