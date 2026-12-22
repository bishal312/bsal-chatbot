<div align="center">

# ✳ bsal-chatbot

**A lightweight, self-hosted AI chat app built with Rust, Axum and Google Gemini.**

One small server, a clean web interface, and your conversation history saved on your own machine.

![Rust](https://img.shields.io/badge/Rust-2024_edition-000000?style=for-the-badge&logo=rust&logoColor=white)
![Axum](https://img.shields.io/badge/Axum-0.8-5A45FF?style=for-the-badge)
![Gemini](https://img.shields.io/badge/Google-Gemini-8E75B2?style=for-the-badge&logo=googlegemini&logoColor=white)
![JavaScript](https://img.shields.io/badge/Vanilla-JS-F7DF1E?style=for-the-badge&logo=javascript&logoColor=black)

[Features](#-features) · [Quick start](#-quick-start) · [Configuration](#%EF%B8%8F-configuration) · [API](#-api-reference) · [Structure](#-project-structure)

</div>

---

## ✨ Features

- 💬 **Multiple conversations**: create, reopen and delete chats, titled automatically from your first message
- 💾 **Local persistence**: history is stored in a JSON file, with no database to set up
- 📡 **Server-Sent Events endpoint** for replies, alongside a plain JSON endpoint
- 🧠 **Context window control**: at most the 40 most recent messages are sent to the model
- 🎨 **Responsive web UI** ("Commonplace") in plain HTML, CSS and JavaScript, with no build step
- ⚙️ **Configurable** model, system prompt, token limit and port
- 🛡️ **Input validation and error handling**: messages are capped at 8,000 characters and errors come back as JSON

## 🏗️ How it works

```mermaid
flowchart LR
    A[Browser UI] -->|HTTP / SSE| B[Axum server]
    B -->|HTTPS| C[Gemini API]
    B <-->|read / write| D[(conversations.json)]
```

## 🚀 Quick start

### Prerequisites

- [Rust](https://rustup.rs/) 1.85 or newer
- A [Gemini API key](https://aistudio.google.com/apikey)
- On Linux, OpenSSL development files (for example `sudo apt install pkg-config libssl-dev`)

### Installation

```bash
git clone https://github.com/bishal312/bsal-chatbot.git
cd bsal-chatbot
echo "GEMINI_API_KEY=your_api_key_here" > .env
cargo run
```

Then open **http://127.0.0.1:3000** 🎉

> **Note:** run the server from the project root so it can find the `static/` folder.

## ⚙️ Configuration

Set these in `.env` or as environment variables.

| Variable         | Required | Default                   | Description                     |
|------------------|:--------:|---------------------------|---------------------------------|
| `GEMINI_API_KEY` | ✅       | none                      | Your Google Gemini API key      |
| `MODEL`          |          | `gemini-3.5-flash-lite`   | Gemini model to use             |
| `MAX_TOKENS`     |          | `1024`                    | Maximum length of a reply       |
| `SYSTEM_PROMPT`  |          | A friendly helper, "cody" | Sets the assistant's behaviour  |
| `PORT`           |          | `3000`                    | Local port                      |
| `DATA_FILE`      |          | `data/conversations.json` | Where chats are saved           |
| `RUST_LOG`       |          | `info`                    | Log level                       |

## 📡 API reference

| Method   | Endpoint                                  | Description                    |
|----------|-------------------------------------------|--------------------------------|
| `GET`    | `/api/health`                             | Health check                   |
| `GET`    | `/api/conversations`                      | List conversations             |
| `POST`   | `/api/conversations`                      | Create a conversation          |
| `GET`    | `/api/conversations/{id}`                 | Get a conversation             |
| `DELETE` | `/api/conversations/{id}`                 | Delete a conversation          |
| `POST`   | `/api/conversations/{id}/messages`        | Send a message, get JSON back  |
| `POST`   | `/api/conversations/{id}/messages/stream` | Send a message, get SSE events |

**Example**

```bash
# Create a conversation and copy the returned "id"
curl -X POST http://127.0.0.1:3000/api/conversations

# Send a message
curl -X POST http://127.0.0.1:3000/api/conversations/<id>/messages \
  -H "Content-Type: application/json" \
  -d '{"content": "What is Rust?"}'
```

The streaming endpoint emits three event types: `delta` (reply text), `done` and `error`.

## 📁 Project structure

```text
bsal-chatbot/
├── src/
│   ├── main.rs      # Startup, static files, graceful shutdown
│   ├── config.rs    # Environment configuration
│   ├── routes.rs    # HTTP and SSE handlers
│   ├── llm.rs       # Gemini API client
│   ├── store.rs     # JSON-backed conversation store
│   ├── models.rs    # Data types
│   └── error.rs     # Error to HTTP response mapping
├── static/
│   ├── index.html
│   ├── styles.css
│   └── script.js
└── Cargo.toml
```

## 🧪 Running tests

```bash
cargo test
```

## ⌨️ Shortcuts

| Key             | Action           |
|-----------------|------------------|
| `Enter`         | Send message     |
| `Shift + Enter` | New line         |
| `N`             | New conversation |

## 🗺️ Roadmap

- [ ] Show replies incrementally as Gemini generates them
- [ ] Markdown and code block rendering
- [ ] Return `404` when fetching an unknown conversation
- [ ] Shareable per-conversation links

## 🔒 Security note

The server listens only on `127.0.0.1` and has no authentication. Add authentication and rate limiting before exposing it to a network. Keep your `.env` file private (it is already in `.gitignore`).

## 🤝 Contributing

Issues and pull requests are welcome.

---

<div align="center">

Made with 🦀 by [bishal312](https://github.com/bishal312)

</div>
