use std::time::Duration; // Used to configure connection timeouts on the HTTP client

use futures_util::StreamExt; // Provides `.next()` for asynchronously reading stream chunks
use serde::{Deserialize, Serialize}; // Macros for converting between Rust structs and JSON
use tokio::sync::mpsc;

use crate::{
    config::Config, // Application configuration (API key, model, system prompt, token limit)
    error::AppError, // Custom error type for the application
    models::{Message, Role, StreamUpdate}, // Domain types for chat history, roles, and streaming events
};

// Base endpoint URL for the Gemini REST API
const API_BASE: &str = "https://generativelanguage.googleapis.com/v1beta/models";
// Cap how many recent messages are sent per request to control context size and cost
const MAX_HISTORY_MESSAGE: usize = 40;

/// Client wrapper for sending chat completion and streaming requests to Gemini.
#[derive(Clone)]
pub struct LlmClient {
    http: reqwest::Client, // Reusable async HTTP client with connection pooling
    config: Config,        // Model, credentials, and generation settings
}

/// Top-level JSON payload sent to Gemini's content generation endpoints.
/// `rename_all = "camelCase"` converts snake_case field names (like `system_instruction`) to camelCase JSON keys.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiRequest<'a> {
    system_instruction: ApiContent<'a>, // System-level instructions guiding model behavior
    contents: Vec<ApiContent<'a>>,      // Ordered conversation turns (user and model messages)
    generation_config: GenerationConfig, // Output controls such as max token count
}

/// Represents a message or system instruction block in the Gemini API format.
#[derive(Serialize)]
struct ApiContent<'a> {
    /// Optional role (`"user"` or `"model"`). Omitted in JSON when `None` (e.g., for `system_instruction`).
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    /// One or more content parts making up this turn/instruction.
    parts: Vec<ApiPart<'a>>,
}

/// A single text part within an `ApiContent` payload.
#[derive(Serialize)]
struct ApiPart<'a> {
    text: &'a str, // Borrowed string slice avoids extra allocation during serialization
}

/// Generation parameters passed under `generationConfig` in the request body.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GenerationConfig {
    max_output_tokens: u32, // Upper limit on tokens generated in the response
}

/// Top-level JSON response structure returned by Gemini.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiResponse {
    /// Generated response candidates (usually one unless multiple candidates are requested).
    #[serde(default)]
    candidates: Vec<Candidate>,
    /// Safety/content-filtering metadata if the prompt or response was affected.
    prompt_feedback: Option<PromptFeedback>,
    /// Optional error object if an error payload is decoded inside this struct.
    error: Option<ApiErrorBody>,
}

/// A single response candidate from the model.
#[derive(Deserialize)]
struct Candidate {
    content: Option<CandidateContent>, // May be `None` if blocked or empty
}

/// Container for the parts inside a candidate's reply.
#[derive(Deserialize)]
struct CandidateContent {
    #[serde(default)]
    parts: Vec<ResponsePart>, // Individual segments (text, thoughts, etc.)
}

/// A single part returned inside a candidate response.
#[derive(Deserialize)]
struct ResponsePart {
    #[serde(default)]
    text: String, // Actual text content of this part
    /// Marks internal "thought" / reasoning parts so callers can filter them out if desired.
    #[serde(default)]
    thought: bool,
}

/// Feedback details related to prompt evaluation and safety blocks.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptFeedback {
    block_reason: Option<String>, // Reason why the prompt was blocked, if any
}

/// Wrapper for JSON error envelopes (`{ "error": { "message": "..." } }`).
#[derive(Deserialize)]
#[allow(dead_code)] // Currently unused in the snippet below, kept for error deserialization
struct ApiErrorEnvelope {
    error: ApiErrorBody,
}

/// Inner error object containing a human-readable message from the API.
#[derive(Deserialize)]
struct ApiErrorBody {
    message: String,
}

impl ApiResponse {
    /// Extracts and concatenates all non-thought text parts from the first candidate.
    /// Returns an empty string if there are no candidates, no content, or only thought parts.
    fn text(&self) -> String {
        self.candidates
            .first()
            .and_then(|c| c.content.as_ref())
            .map(|content| {
                content
                    .parts
                    .iter()
                    .filter(|p| !p.thought) // Skip internal reasoning/thought parts
                    .map(|p| p.text.as_str())
                    .collect::<String>()
            })
            .unwrap_or_default()
    }

    /// Checks whether the response contains an API error or a safety block reason.
    /// Returns `Some(message)` if there is an issue, or `None` if everything looks clear.
    fn problem(&self) -> Option<String> {
        // Prioritize explicit error messages if present
        if let Some(error) = &self.error {
            return Some(error.message.clone());
        }

        // Otherwise check if Gemini blocked the prompt due to safety/policy rules
        self.prompt_feedback
            .as_ref()
            .and_then(|feedback| feedback.block_reason.clone())
            .map(|reason| {
                format!(
                    "Gemini blocked this message ({}) try rephrasing the content",
                    reason
                )
            })
    }
}

/// Maps internal application roles to the string values expected by Gemini (`"user"` / `"model"`).
fn api_role(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "model",
    }
}

impl LlmClient {
    /// Constructs a new `LlmClient` with a 10-second TCP connection timeout.
    pub fn new(config: Config) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10)) // Fail fast if establishing a connection takes >10s
            .build()
            .expect("Failed to create HTTP client");

        Self { http, config }
    }

    /// Prepares a `reqwest::RequestBuilder` for either non-streaming (`stream = false`)
    /// or Server-Sent Events streaming (`stream = true`).
    fn build_request(&self, history: &[Message], stream: bool) -> reqwest::RequestBuilder {
        // Slice only the last `MAX_HISTORY_MESSAGE` items so unbounded histories don't bloat requests
        let start = history.len().saturating_sub(MAX_HISTORY_MESSAGE);
        let mut recent = &history[start..];

        // If slicing started on an Assistant turn, drop it so the conversation starts cleanly on a User turn
        if recent.first().map(|m| m.role) == Some(Role::Assistant) {
            recent = &recent[1..];
        }

        // Convert internal `Message` items into Gemini `ApiContent` blocks
        let contents = recent
            .iter()
            .map(|m| ApiContent {
                role: Some(api_role(m.role)),
                parts: vec![ApiPart { text: &m.content }],
            })
            .collect();

        // Assemble the complete request body with system prompt, history, and token cap
        let body = ApiRequest {
            system_instruction: ApiContent {
                role: None, // System instructions do not use a `role` field in Gemini's schema
                parts: vec![ApiPart {
                    text: &self.config.system_prompt,
                }],
            },
            contents,
            generation_config: GenerationConfig {
                max_output_tokens: self.config.max_tokens,
            },
        };

        // Choose endpoint action based on whether streaming SSE is requested
        let action = if stream {
            "streamGenerateContent?alt=sse"
        } else {
            "generateContent"
        };
        let url = format!("{API_BASE}/{}/{action}", self.config.model);

        // Build POST request with API key header, JSON content type, and serialized JSON bytes
        self.http
            .post(url)
            .header("x-goog-api-key", &self.config.api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&body).expect("Failed to serialize API request"))
    }

    /// Sends a standard (non-streaming) request and returns the full response text.
    pub async fn complete(&self, history: &[Message]) -> Result<String, AppError> {
        let resp = self.build_request(history, false).send().await?; // Send HTTP POST request
        let resp = check_status(resp).await?; // Verify HTTP status is successful (e.g., 2xx)
        let data: ApiResponse = resp.json().await?; // Parse JSON body into `ApiResponse`

        // Surface any API error or prompt block reason as an `AppError::Llm`
        if let Some(problem) = data.problem() {
            return Err(AppError::Llm(problem));
        }

        // Extract response text and reject empty replies
        let text = data.text();
        if text.is_empty() {
            return Err(AppError::Llm("empty response".to_string()));
        }
        Ok(text)
    }

    /// Initiates a streaming request and reads raw byte chunks from the response stream.
    /// (Note: SSE event parsing, sending over `tx`, and returning `full_text` are still incomplete here.)
    pub async fn stream(
        &self,
        history: &[Message],
        tx: &mpsc::Sender<StreamUpdate>, // Channel sender intended for pushing incremental updates
    ) -> Result<String, AppError> {
        let _ = tx; // Avoids unused-variable warning while streaming send logic isn't wired up yet
        let resp = self.build_request(history, true).send().await?; // Send streaming POST request
        let resp = check_status(resp).await?; // Ensure HTTP status is valid before reading stream

        let mut bytes = resp.bytes_stream(); // Async byte stream from the HTTP response
        let mut buffer: Vec<u8> = Vec::new(); // Buffer to accumulate incoming chunks across network boundaries
        let mut full_text = String::new(); // Accumulator for the full assembled response text
        let _ = &mut full_text; // Placeholder until chunk parsing appends to `full_text`

        // Read chunks as they arrive over the network
        while let Some(chunk) = bytes.next().await {
            buffer.extend_from_slice(&chunk?); // Append chunk bytes (propagating stream errors via `?`)
        }

        while let Some((end, spe_len)) = find_event_end(&buffer) {
            let raw: Vec<u8> = buffer.drain(..end + spe_len).collect();
            if !handle_event(&raw, &mut full_text, tx).await? {
                return Ok(full_text);
            }
        }

        if !buffer.is_empty() {
            handle_event(&buffer, &mut full_text, tx).await?;
        }

        if full_text.is_empty() {
            return Err(AppError::Llm("empty response".to_string()));
        }
        Ok(full_text)
    }
}

async fn handle_event(
    raw: &[u8],
    full_text: &mut String,
    tx: &mpsc::Sender<StreamUpdate>,
) -> Result<bool, AppError> {
    let raw = String::from_utf8_lossy(raw);

    for line in raw.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };

        let chunk: ApiResponse = match serde_json::from_str(data.trim()) {
            Ok(chunk) => chunk,
            Err(err) => {
                tracing::warn!("Skipping unreadable event: {err}");
                continue;
            }
        };

        if let Some(problem) = chunk.problem() {
            return Err(AppError::Llm(problem));
        }

        let text = chunk.text();
        if text.is_empty() {
            continue;
        }
        full_text.push_str(&text);

        if tx.send(StreamUpdate::Delta(text)).await.is_err() {
            tracing::info!("Client disconnected stopping stream");
            return Ok(false);
        }
    }
    Ok(true)
}

async fn check_status(resp: reqwest::Response) -> Result<reqwest::Response, AppError> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }

    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(AppError::Llm("rate limit".to_string()));
    }

    let body = resp.text().await.unwrap_or_default();
    let message = serde_json::from_str::<ApiErrorEnvelope>(&body)
        .map(|e| e.error.message)
        .unwrap_or(body);

    Err(AppError::Llm(format!("{status}: {message}")))
}

fn find_event_end(buf: &[u8]) -> Option<(usize, usize)> {
    let lf = buf.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2));

    let crlf = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|p| (p, 4));

    match (lf, crlf) {
        (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_lf_and_crlf_boundaries() {
        assert_eq!(find_event_end(b"data: x\n\nrest"), Some((7, 2)));
        assert_eq!(find_event_end(b"data: x\r\n\r\nrest"), Some((7, 4)));
        assert_eq!(find_event_end(b"partial"), None);
    }

    #[test]
    #[test]
    fn reads_text_and_skips_thoughts() {
        let json = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"thinking...","thought":true},{"text":"Hi"},{"text":" there"}]}}]}"#;
        let resp: ApiResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.text(), "Hi there");
        assert!(resp.problem().is_none());
    }

    #[test]
    fn reports_blocked_prompts() {
        let json = r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#;
        let resp: ApiResponse = serde_json::from_str(json).unwrap();
        assert!(resp.problem().unwrap().contains("SAFETY"));
    }

    #[test]
    fn assistant_becomes_model_role() {
        assert_eq!(api_role(Role::User), "user");
        assert_eq!(api_role(Role::Assistant), "model");
    }
}
