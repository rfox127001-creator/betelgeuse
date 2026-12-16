//! Talks to any server with the OpenAI chat API: programs on this computer,
//! a computer on the home network, or an internet service.
use serde_json::{json, Value};
use std::io::Read;
use std::net::IpAddr;
use std::time::Duration;

pub struct Provider {
    pub name: &'static str,
    pub url: &'static str,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        name: "Ollama (this computer)",
        url: "http://127.0.0.1:11434/v1",
    },
    Provider {
        name: "LM Studio (this computer)",
        url: "http://127.0.0.1:1234/v1",
    },
    Provider {
        name: "llama.cpp (this computer)",
        url: "http://127.0.0.1:8080/v1",
    },
    Provider {
        name: "vLLM (this computer)",
        url: "http://127.0.0.1:8000/v1",
    },
    Provider {
        name: "Jan (this computer)",
        url: "http://127.0.0.1:1337/v1",
    },
    Provider {
        name: "Google Gemini",
        url: "https://generativelanguage.googleapis.com/v1beta/openai",
    },
    Provider {
        name: "OpenRouter",
        url: "https://openrouter.ai/api/v1",
    },
    Provider {
        name: "Groq",
        url: "https://api.groq.com/openai/v1",
    },
    Provider {
        name: "DeepSeek",
        url: "https://api.deepseek.com/v1",
    },
    Provider {
        name: "Mistral",
        url: "https://api.mistral.ai/v1",
    },
    Provider {
        name: "OpenAI",
        url: "https://api.openai.com/v1",
    },
    Provider {
        name: "Anthropic Claude",
        url: "https://api.anthropic.com/v1",
    },
];

const ATTEMPTS: usize = 4;

/// Accepts what people paste: no scheme, no `/v1`, or the full endpoint.
pub fn normalize_base(raw: &str) -> String {
    let mut base = raw.trim().trim_end_matches('/').to_owned();
    if base.is_empty() {
        return base;
    }
    if !base.contains("://") {
        base.insert_str(0, "http://");
    }
    for ending in [
        "/chat/completions",
        "/completions",
        "/models",
        "/embeddings",
    ] {
        if let Some(rest) = base.strip_suffix(ending) {
            base = rest.trim_end_matches('/').to_owned();
            break;
        }
    }
    let after_scheme = base.find("://").map_or(0, |i| i + 3);
    if !base[after_scheme..].contains('/') {
        base.push_str("/v1");
    }
    base
}

pub fn host(url: &str) -> &str {
    let rest = url
        .trim()
        .split_once("://")
        .map_or(url.trim(), |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(v6) = authority.strip_prefix('[') {
        return v6.split(']').next().unwrap_or("");
    }
    authority.split(':').next().unwrap_or("")
}

/// True for this computer and the home network, where book text stays private.
pub fn is_local(url: &str) -> bool {
    let host = host(url).to_ascii_lowercase();
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => !host.contains('.') || host.ends_with(".local") || host.ends_with(".lan"),
    }
}

/// Model lists also contain models that cannot write text.
fn can_chat(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    ![
        "embed",
        "rerank",
        "whisper",
        "tts",
        "dall-e",
        "moderation",
        "transcribe",
        "bge-",
        "imagen",
        "veo-",
        "sora",
        "gpt-image",
    ]
    .iter()
    .any(|word| id.contains(word))
}

#[derive(Debug)]
pub struct HttpError {
    pub status: Option<u16>,
    pub message: String,
    retry_after: Option<u64>,
    pub refused: bool,
}

impl HttpError {
    fn can_retry(&self) -> bool {
        matches!(self.status, Some(429 | 500 | 502 | 503 | 504 | 529))
    }

    fn explain(&self, url: &str) -> String {
        let hint = match self.status {
            Some(401 | 403) => "The server refused the API key. Check the key in AI Setup.",
            Some(402) => "This account has no credit left.",
            Some(404) => "The address or the model name is wrong. Use Load Models in AI Setup.",
            Some(429) => "The limit of this service is used up for now. Try again later.",
            Some(_) => "The server could not answer.",
            None if self.refused => {
                "No program is listening at this address. Is the AI server running?"
            }
            None => "The server did not answer.",
        };
        let code = self
            .status
            .map(|code| format!(" {code}"))
            .unwrap_or_default();
        format!("{hint} ({}{code}: {})", host(url), self.message)
    }
}

fn error_text(raw: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(raw).ok();
    let text = parsed
        .as_ref()
        .map(|body| if body.is_array() { &body[0] } else { body })
        .and_then(|body| {
            body["error"]["message"]
                .as_str()
                .or_else(|| body["error"].as_str())
                .or_else(|| body["message"].as_str())
                .or_else(|| body["detail"].as_str())
        })
        .unwrap_or(raw);
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(220)
        .collect()
}

pub fn agent(connect: u64, read: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(connect))
        .timeout_read(Duration::from_secs(read))
        .build()
}

pub fn read_json(result: Result<ureq::Response, ureq::Error>) -> Result<Value, HttpError> {
    let plain = |message: String| HttpError {
        status: None,
        message,
        retry_after: None,
        refused: false,
    };
    match result {
        Ok(response) => response
            .into_json()
            .map_err(|err| plain(format!("invalid answer: {err}"))),
        Err(ureq::Error::Status(status, response)) => {
            let retry_after = response
                .header("retry-after")
                .and_then(|v| v.trim().parse().ok());
            let mut raw = String::new();
            let _ = response.into_reader().take(16_384).read_to_string(&mut raw);
            Err(HttpError {
                status: Some(status),
                message: error_text(&raw),
                retry_after,
                refused: false,
            })
        }
        Err(ureq::Error::Transport(err)) => Err(HttpError {
            refused: err.kind() == ureq::ErrorKind::ConnectionFailed,
            ..plain(err.to_string())
        }),
    }
}

fn with_key(mut request: ureq::Request, url: &str, key: &str) -> ureq::Request {
    let key = key.trim();
    if !key.is_empty() {
        request = request.set("Authorization", &format!("Bearer {key}"));
        if host(url) == "api.anthropic.com" {
            // Anthropic's model list uses its own headers.
            request = request.set("x-api-key", key);
        }
    }
    if host(url) == "api.anthropic.com" {
        request = request.set("anthropic-version", "2023-06-01");
    }
    request
}

fn fetch_models(agent: &ureq::Agent, base: &str, key: &str) -> Result<Vec<String>, HttpError> {
    let url = format!("{base}/models");
    let body = read_json(with_key(agent.get(&url), &url, key).call())?;
    Ok(body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model["id"].as_str())
        .filter(|id| can_chat(id))
        .map(str::to_owned)
        .collect())
}

pub fn list_models(base: &str, key: &str) -> Result<Vec<String>, String> {
    let base = normalize_base(base);
    let models = fetch_models(&agent(10, 30), &base, key).map_err(|err| err.explain(&base))?;
    if models.is_empty() {
        return Err("The server has no chat model. Type a model name.".to_owned());
    }
    Ok(models)
}

/// Looks for a running AI program on this computer.
pub fn find_on_this_computer() -> Option<(String, Vec<String>)> {
    let agent = agent(1, 3);
    PROVIDERS
        .iter()
        .filter(|provider| is_local(provider.url))
        .find_map(|provider| {
            let models = fetch_models(&agent, provider.url, "").ok()?;
            (!models.is_empty()).then(|| (provider.url.to_owned(), models))
        })
}

/// Sends one conversation and returns the answer text.
pub fn chat(base: &str, key: &str, model: &str, messages: Value) -> Result<String, String> {
    let base = normalize_base(base);
    let model = match model.trim() {
        "" => list_models(&base, key)?.remove(0),
        name => name.to_owned(),
    };
    // A model on a home computer can need minutes: first to load, then to write.
    let agent = agent(10, 900);
    let url = format!("{base}/chat/completions");
    let simple = json!({ "model": model, "messages": messages });
    let mut body = simple.clone();
    body["temperature"] = json!(0.2);
    if is_local(&base) {
        // Translation needs no long reasoning; on a home computer it only costs time.
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    }
    let mut attempt = 1;
    loop {
        let request = with_key(agent.post(&url), &url, key);
        let error = match read_json(request.send_json(&body)) {
            Ok(answer) => return answer_text(&answer),
            Err(error) => error,
        };
        if matches!(error.status, Some(400 | 422)) && body != simple {
            // Some models reject every optional setting.
            body = simple.clone();
            continue;
        }
        if !error.can_retry() || attempt == ATTEMPTS {
            return Err(error.explain(&url));
        }
        let wait = error.retry_after.unwrap_or(3 * attempt as u64).min(60);
        std::thread::sleep(Duration::from_secs(wait));
        attempt += 1;
    }
}

pub fn answer_text(body: &Value) -> Result<String, String> {
    let choice = &body["choices"][0];
    if choice["finish_reason"] == "length" {
        return Err(
            "The model stopped at its token limit and returned an incomplete response.".into(),
        );
    }
    let content = &choice["message"]["content"];
    let text = match content {
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect(),
        other => other.as_str().unwrap_or_default().to_owned(),
    };
    let text = without_reasoning(&text).trim();
    if text.is_empty() {
        return Err("The model returned no text.".to_owned());
    }
    Ok(text.to_owned())
}

/// Some servers leave the model's private reasoning at the start of the answer.
fn without_reasoning(text: &str) -> &str {
    let start = text.trim_start();
    for (open, close) in [("<think>", "</think>"), ("<thinking>", "</thinking>")] {
        if start.starts_with(open) {
            return start.split_once(close).map_or("", |(_, answer)| answer);
        }
    }
    text
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Serves one prepared answer per request and reports what arrived.
    pub fn fake_server(answers: Vec<(u16, String)>) -> (String, mpsc::Receiver<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, answer) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut size) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
                tx.send((head, String::from_utf8(body).unwrap())).unwrap();
            }
        });
        (base, rx)
    }

    fn answer(text: &str) -> String {
        json!({"choices":[{"finish_reason":"stop","message":{"content":text}}]}).to_string()
    }

    #[test]
    fn addresses_are_completed_and_private_networks_are_recognized() {
        for (raw, full) in [
            ("localhost:11434", "http://localhost:11434/v1"),
            ("http://10.0.0.5:8080/", "http://10.0.0.5:8080/v1"),
            ("http://a:1/v1/chat/completions", "http://a:1/v1"),
            (
                "https://openrouter.ai/api/v1/",
                "https://openrouter.ai/api/v1",
            ),
            ("", ""),
        ] {
            assert_eq!(normalize_base(raw), full);
        }
        for local in [
            "http://127.0.0.1:5000",
            "http://192.168.1.9:80/v1",
            "http://[::1]:80",
            "http://pc:1",
        ] {
            assert!(is_local(local), "{local}");
        }
        for public in [
            "https://api.openai.com/v1",
            "http://8.8.8.8/v1",
            "http://127.0.0.1@evil.example/v1",
        ] {
            assert!(!is_local(public), "{public}");
        }
    }

    #[test]
    fn optional_settings_are_dropped_when_the_model_rejects_them() {
        let (base, seen) = fake_server(vec![
            (
                400,
                r#"{"error":{"message":"temperature is not supported"}}"#.into(),
            ),
            (200, answer("<think>hidden</think>\nسلام")),
        ]);
        assert_eq!(chat(&base, "k", "m", json!([])).unwrap(), "سلام");
        let (head, first) = seen.recv().unwrap();
        assert!(head.starts_with("POST /v1/chat/completions"));
        assert!(head.contains("Bearer k"));
        assert!(first.contains("temperature"));
        assert_eq!(seen.recv().unwrap().1, r#"{"messages":[],"model":"m"}"#);
    }

    #[test]
    fn busy_servers_are_retried_and_a_wrong_key_is_explained() {
        let (base, _seen) = fake_server(vec![
            (429, "{}".into()),
            (503, "{}".into()),
            (200, answer("خوب")),
        ]);
        assert_eq!(chat(&base, "", "m", json!([])).unwrap(), "خوب");
        let (base, _seen) = fake_server(vec![(401, r#"[{"error":{"message":"bad key"}}]"#.into())]);
        let error = chat(&base, "x", "m", json!([])).unwrap_err();
        assert!(
            error.contains("API key") && error.contains("bad key"),
            "{error}"
        );
    }

    #[test]
    fn automatic_choice_skips_models_that_cannot_write() {
        let list = r#"{"data":[{"id":"embed"},{"id":"bge-reranker"},{"id":"qwen"}]}"#;
        let (base, seen) = fake_server(vec![(200, list.into()), (200, answer("خوب"))]);
        chat(&base, "", "", json!([])).unwrap();
        seen.recv().unwrap();
        assert!(seen.recv().unwrap().1.contains(r#""model":"qwen""#));
    }

    #[test]
    fn token_limit_and_missing_content_are_errors() {
        for (reason, content) in [("length", "ناتمام"), ("stop", " "), ("stop", "<think>only")]
        {
            let body = json!({"choices":[{"finish_reason":reason,"message":{"content":content}}]});
            assert!(answer_text(&body).is_err());
        }
        let body =
            json!({"choices":[{"message":{"content":[{"type":"text","text":"ترجمهٔ کامل"}]}}]});
        assert_eq!(answer_text(&body).unwrap(), "ترجمهٔ کامل");
    }
}
