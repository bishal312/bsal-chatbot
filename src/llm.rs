use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::{
    config::Config,
    error::AppError,
    models::{Message, Role, StreamUpdate},
};

const API_BASE: &str = "https://generativelanguage.googleapis.com/v1beta/models";
const MAX_HISTORY_MESSAGE: usize = 40;

#[derive(Clone)]
pub struct LlmClient {
    http: reqwest::Client,
    config: Config,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiRequest<'a> {
    system_instruction: ApiContent<'a>,
    contents: Vec<ApiContent<'a>>,
    generation_config: GenerationConfig,
}

#[derive(Serialize)]
struct ApiContent<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    parts: Vec<ApiPart<'a>>,
}

#[derive(Serialize)]
struct ApiPart<'a> {
    text: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GenerationConfig {
    max_output_tokens: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiResponse {
    #[serde(default)]
    candidates: Vec<Candidate>,
    prompt_feedback: Option<PromptFeedback>,
    error: Option<ApiErrorBody>,
}

#[derive(Deserialize)]
struct Candidate {
    content: Option<CandidateContent>,
}

#[derive(Deserialize)]
struct CandidateContent {
    #[serde(default)]
    parts: Vec<ResponsePart>,
}

#[derive(Deserialize)]
struct ResponsePart {
    #[serde(default)]
    text: String,
    #[serde(default)]
    thought: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptFeedback {
    block_reason: Option<String>,
}

#[derive(Deserialize)]
struct ApiErrorEnvelope {
    error: ApiErrorBody,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    message: String,
}

impl ApiResponse {
    fn text(&self) -> String {
        self.candidates
            .first()
            .and_then(|c| c.content.as_ref())
            .map(|content| {
                content
                    .parts
                    .iter()
                    .filter(|p| !p.thought)
                    .map(|p| p.text.as_str())
                    .collect::<String>()
            })
            .unwrap_or_default()
    }

    fn problm(&self) -> Option<String> {
        if let Some(error) = &self.error {
            return Some(error.message.clone());
        }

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

fn api_role(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "model",
    }
}

impl LlmClient {
    pub fn new(config: Config) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("Failed to create HTTP client");

        Self { http, config }
    }

    fn build_request(&self, history: &[Message], stream: bool) -> reqwest::RequestBuilder {
        let start = history.len().saturating_sub(MAX_HISTORY_MESSAGE);
        let mut recent = &history[start..];

        if recent.first().map(|m| m.role) == Some(Role::Assistant) {
            recent = &recent[1..];
        }

        let contents = recent
            .iter()
            .map(|m| ApiContent {
                role: Some(api_role(m.role)),
                parts: vec![ApiPart { text: &m.content }],
            })
            .collect();

        let body = ApiRequest {
            system_instruction: ApiContent {
                role: None,
                parts: vec![ApiPart {
                    text: &self.config.system_prompt,
                }],
            },
            contents,
            generation_config: GenerationConfig {
                max_output_tokens: self.config.max_tokens,
            },
        };

        let action = if stream {
            "streamGenerateContent?alt=sse"
        } else {
            "generateContent"
        };
        let url = format!("{API_BASE}/{}/{action}", self.config.model);

        self.http
            .post(url)
            .header("x-goog-api-key", &self.config.api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&body).expect("Failed to serialize API request"))
    }

    pub async fn complete(&self, history: &[Message]) -> Result<String, AppError> {
        let resp = self.build_request(history, false).send().await?;
        let resp = check_status(resp).await?;
        let data: ApiResponse = resp.json().await?;

        if let Some(problem) = data.problm() {
            return Err(AppError::Llm(problem));
        }

        let text = data.text();
        if text.is_empty() {
            return Err(AppError::Llm("empty response".to_string()));
        }
        Ok(text)
    }

    pub async fn stream(
        &self,
        history: &[Message],
        tx: &mpsc::Sender<StreamUpdate>,
    ) -> Result<String, AppError> {
        let resp = self.build_request(history, true).send().await?;
        let resp = check_status(resp).await?;

        let mut bytes = resp.bytes_stream();
        let mut buffer = Vec<u8> = Vec::new();
        let mut full_text = String::new();

        while let Some(chunk) = bytes.next().await {
            buffer.extend_from_slice(&chunk?);
        }
    }
}
