use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub api_key: String,
    pub model: String,
    pub max_tokens: u32,
    pub system_prompt: String,
    pub port: u16,
    pub data_file: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        // The API key is required because every Gemini request needs it.
        let api_key = env::var("GEMINI_API_KEY").map_err(|_| {
            "GEMINI_API_KEY environment variable not set".to_string()
        })?;

        // Optional settings use the project's defaults when the environment is unset or invalid.
        let model = env::var("MODEL").unwrap_or_else(|_| "gemini-3.5-flash-lite".to_string());

        let max_tokens = env::var("MAX_TOKENS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1024);

        let system_prompt = env::var("SYSTEM_PROMPT")
            .unwrap_or_else(|_| "You are cody. A friendly, helpful assistant. Keep answer clear and concise".to_string());

        let port = env::var("PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3000);

        let data_file = env::var("DATA_FILE")
            .unwrap_or_else(|_| "data/conversations.json".to_string());

        Ok(
            Self {
                api_key,
                model,
                max_tokens: max_tokens as u32,
                system_prompt,
                port: port as u16,
                data_file
            }
        )
    }
}