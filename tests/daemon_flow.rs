//! The daemon end to end over its socket, with a fake chat provider and fake
//! transcript lines. No microphone, network or API key is involved.
use nixarchy_meetingai::{
    cli,
    core::{credentials, vault::Vault},
    daemon::{Daemon, Options, server},
    speech::transcription::{LiveEvent, TranscriptLine},
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, UnixStream, unix::OwnedWriteHalf},
};

const SECRET: &str = "sk-very-secret-key-123";

/// Answers every request with one streamed completion.
async fn fake_provider() -> String {
    fake_provider_with(|_| "Mock answer.".into()).await
}

/// Like [`fake_provider`], but the reply is computed from the request text.
async fn fake_provider_with(reply: fn(&str) -> String) -> String {
    provider_with(move |request| async move { reply(&request) }).await
}

async fn provider_with<F, R>(reply: F) -> String
where
    F: Fn(String) -> R + Send + Sync + 'static,
    R: std::future::Future<Output = String> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let reply = std::sync::Arc::new(reply);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let reply = reply.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                loop {
                    let mut chunk = [0u8; 8192];
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&chunk[..n]);
                    let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                        continue;
                    };
                    let headers = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                    let length: usize = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map_or(0, |v| v.trim().parse().unwrap());
                    if bytes.len() >= end + 4 + length {
                        break;
                    }
                }
                let content = reply(String::from_utf8_lossy(&bytes).into_owned()).await;
                let body = format!(
                    "data: {}\n\ndata: [DONE]\n",
                    json!({"choices": [{"delta": {"content": content}}]})
                );
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    url
}

struct Client {
    reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: OwnedWriteHalf,
    events: Vec<Value>,
    next: u64,
}

impl Client {
    async fn connect(path: &PathBuf) -> Self {
        let (reader, writer) = UnixStream::connect(path).await.unwrap().into_split();
        Self {
            reader: BufReader::new(reader),
            writer,
            events: Vec::new(),
            next: 0,
        }
    }

    async fn line(&mut self) -> Option<Value> {
        let mut text = String::new();
        let n = tokio::time::timeout(Duration::from_secs(20), self.reader.read_line(&mut text))
            .await
            .expect("timed out waiting for the daemon")
            .unwrap_or(0);
        (n > 0).then(|| serde_json::from_str(&text).unwrap())
    }

    async fn call(&mut self, cmd: &str, args: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let request = format!("{}\n", json!({"id": id, "cmd": cmd, "args": args}));
        self.writer.write_all(request.as_bytes()).await.unwrap();
        loop {
            let value = self.line().await.expect("socket closed");
            if value["id"] == id {
                return value;
            }
            self.events.push(value);
        }
    }

    async fn call_ok(&mut self, cmd: &str, args: Value) -> Value {
        let reply = self.call(cmd, args).await;
        assert_eq!(reply["ok"], true, "{cmd}: {reply}");
        reply["data"].clone()
    }

    async fn event(&mut self, name: &str) -> Value {
        self.event_where(|e| e["event"] == name).await
    }

    async fn event_where(&mut self, matches: impl Fn(&Value) -> bool) -> Value {
        loop {
            if let Some(i) = self.events.iter().position(&matches) {
                return self.events.remove(i);
            }
            let value = self.line().await.expect("socket closed");
            self.events.push(value);
        }
    }

    async fn processing_done(&mut self, meeting: &str) {
        self.event_where(|e| {
            e["event"] == "notes.processing" && e["meeting"] == meeting && e["processing"] == false
        })
        .await;
    }

    async fn recording_id(&mut self) -> String {
        let state = self.call("state.get", json!({})).await;
        assert_eq!(state["data"]["recording"], true, "{state}");
        state["data"]["meeting"].as_str().unwrap().to_owned()
    }

    async fn ok(&mut self, cmd: &str, args: Value) -> Value {
        let response = self.call(cmd, args).await;
        assert_eq!(response["ok"], true, "{response}");
        response["data"].clone()
    }

    async fn set(&mut self, key: &str, value: &str) {
        self.ok("settings.set", json!({"key": key, "value": value}))
            .await;
    }
}

fn final_line(channel: u8, text: &str, start: f64) -> LiveEvent {
    LiveEvent::Transcript(TranscriptLine {
        channel,
        speaker: None,
        text: text.into(),
        is_final: true,
        speech_final: true,
        start,
        end: start + 2.0,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn daemon_flow_scripted_session() {
    let root = std::env::temp_dir().join(format!("nixarchy-daemon-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let vault_dir = root.join("data");
    let provider = fake_provider().await;
    {
        let vault = Vault::open(&vault_dir).unwrap();
        let mut credential = credentials::Credential::chat("ollama", SECRET);
        credential.model = "mock".into();
        credential.base_url = provider;
        credentials::save(&vault, &credential).unwrap();
    }
    let daemon = Daemon::new(Options {
        db_path: vault_dir.join("test.db"),
        vault_dir,
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    let server = {
        let (socket, daemon) = (socket.clone(), daemon.clone());
        tokio::spawn(async move { server::serve(&socket, daemon).await })
    };
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mode = std::fs::metadata(socket.parent().unwrap()).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
        0o700
    );

    let mut client = Client::connect(&socket).await;
    assert_eq!(client.call("bogus.command", json!({})).await["ok"], false);
    for (key, value) in [
        ("chat_provider", json!("ollama")),
        ("chat_model", json!("")),
        ("auto_response", json!("off")),
    ] {
        let reply = client
            .call("settings.set", json!({"key": key, "value": value}))
            .await;
        assert_eq!(reply["ok"], true, "{reply}");
    }
    assert_eq!(client.call("session.new", json!({})).await["ok"], true);
    client.event("session.reset").await;
    assert_eq!(client.call("record.start", json!({})).await["ok"], true);
    let state = client.call("state.get", json!({})).await;
    assert_eq!(state["data"]["recording"], true);

    daemon.inject_live(final_line(1, "We should ship on Friday.", 0.0));
    daemon.inject_live(final_line(0, "Agreed, Friday works.", 2.0));
    let line = client.event("transcript.final").await;
    assert_eq!(line["who"], "system");
    assert_eq!(client.event("transcript.final").await["who"], "mic");

    let sent = client
        .call("chat.send", json!({"text": "Summarise the plan."}))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    let started = client.event("answer.started").await;
    assert_eq!(started["question"], "Summarise the plan.");
    assert_eq!(started["automatic"], false);
    assert_eq!(started["provider"], "ollama");
    let delta = client.event("answer.delta").await;
    assert_eq!(delta["text"], "Mock answer.");
    assert_eq!(delta["provider"], "ollama");
    assert_eq!(delta["model"], "mock");
    let found = client
        .call("settings.search", json!({"query": "provider"}))
        .await;
    assert!(!found.to_string().contains("chat_provider"), "{found}");
    assert!(!found.to_string().contains("live_provider"), "{found}");
    assert_eq!(client.event("answer.done").await["turn"], delta["turn"]);

    // Round 5 protocol over the socket: profiles, prompt reset, overlay geometry.
    let saved = client
        .call(
            "profiles.save",
            json!({"name": "Role", "personal_context": "Rust"}),
        )
        .await;
    assert_eq!(saved["ok"], true, "{saved}");
    let listed = client.call("profiles.list", json!({})).await;
    assert_eq!(listed["data"][0]["documents"], json!([]), "{listed}");
    assert_eq!(listed["data"][0]["personal_context"], "Rust");
    let reset = client
        .call(
            "prompts.reset",
            json!({"mode": "interview", "kind": "live_answer"}),
        )
        .await;
    assert!(
        reset["data"]["text"].as_str().unwrap().contains("bold"),
        "{reset}"
    );
    let geometry = client
        .call("settings.set", json!({"key": "overlay_h", "value": 480}))
        .await;
    assert_eq!(geometry["ok"], true, "{geometry}");
    assert_eq!(
        client.call("settings.get", json!({})).await["data"]["overlay_h"],
        480
    );

    // A second client sees events too, and the secret never crosses the socket.
    let mut other = Client::connect(&socket).await;
    let settings = other.call("settings.get", json!({})).await;
    assert_eq!(settings["data"]["auto_response"], "off");
    assert!(!settings.to_string().contains(SECRET));
    let providers = other.call("providers.list", json!({})).await;
    assert!(providers.to_string().contains("\"has_key\":true"));
    assert!(!providers.to_string().contains(SECRET));
    // A settings change reaches the other clients too.
    let set = client
        .call(
            "settings.set",
            json!({"key": "auto_response", "value": "off"}),
        )
        .await;
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(
        other.event("settings").await["settings"]["auto_response"],
        "off"
    );
    // A key is removed only on null, never on an empty string.
    let empty = client
        .call(
            "settings.set",
            json!({"key": "api_key", "provider": "ollama", "value": ""}),
        )
        .await;
    assert_eq!(empty["ok"], false, "{empty}");

    // An oversize line closes the client.
    let mut raw = UnixStream::connect(&socket).await.unwrap();
    let _ = raw.write_all(&vec![b'a'; 1024 * 1024 + 2]).await;
    let mut rest = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(10), raw.read_to_end(&mut rest)).await;
    assert!(closed.is_ok(), "the daemon kept an oversize client open");

    assert_eq!(client.call("record.stop", json!({})).await["ok"], true);
    // Quit waits for the final transcript and notes.
    assert_eq!(client.call("quit", json!({})).await["ok"], true);
    let notes = client.event("notes.updated").await;
    let meeting = notes["meeting"].as_str().unwrap().to_owned();
    let text = client.call("notes.get", json!({"meeting": meeting})).await;
    assert!(
        text["data"]["text"]
            .as_str()
            .unwrap()
            .contains("Mock answer"),
        "{text}"
    );
    let list = client.call("session.list", json!({})).await;
    assert!(
        list["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == meeting.as_str())
    );

    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(!socket.exists());
}

/// Chunk calls list one action; when earlier open items are offered, it continues the first.
fn team_reply(request: &str) -> String {
    if !request.contains("Summarise this slice") {
        return "Team recap.".into();
    }
    let continues = request
        .split("id=")
        .nth(1)
        .map(|rest| rest[..36].to_owned());
    let items = json!([{"kind": "action", "text": "Send the budget to finance", "owner": null,
        "due": null, "source_line": 1, "continues_item": continues}]);
    format!("Notes.\n```json\n{items}\n```")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn team_series_carries_an_action_into_the_next_meeting() {
    let root = std::env::temp_dir().join(format!("nixarchy-team-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let vault_dir = root.join("data");
    {
        let vault = Vault::open(&vault_dir).unwrap();
        let mut credential = credentials::Credential::chat("ollama", SECRET);
        credential.model = "mock".into();
        credential.base_url = fake_provider_with(team_reply).await;
        credentials::save(&vault, &credential).unwrap();
    }
    let daemon = Daemon::new(Options {
        db_path: vault_dir.join("test.db"),
        vault_dir,
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    {
        let (socket, daemon) = (socket.clone(), daemon.clone());
        tokio::spawn(async move { server::serve(&socket, daemon).await });
    }
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut client = Client::connect(&socket).await;
    for (key, value) in [
        ("chat_provider", json!("ollama")),
        ("chat_model", json!("")),
        ("auto_response", json!("off")),
        ("meeting_mode", json!("team_meeting")),
    ] {
        let set = client
            .call("settings.set", json!({"key": key, "value": value}))
            .await;
        assert_eq!(set["ok"], true, "{set}");
    }
    let series = client
        .call("series.create", json!({"name": "Weekly"}))
        .await["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Meeting 1: a chunk is due after 5 minutes of speech and yields one action.
    let new = client.call("session.new", json!({"series": series})).await;
    assert_eq!(new["ok"], true, "{new}");
    assert_eq!(
        client.call("state.get", json!({})).await["data"]["series"],
        series
    );
    assert_eq!(client.call("record.start", json!({})).await["ok"], true);
    daemon.inject_live(final_line(
        1,
        "Someone should send the budget to finance.",
        0.0,
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    daemon.inject_live(final_line(1, "Yes, by Friday.", 400.0));
    let first = client.event("items.updated").await["meeting"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(client.call("record.stop", json!({})).await["ok"], true);
    client.processing_done(&first).await;
    let listed = client.call("items.list", json!({"meeting": first})).await["data"].clone();
    let item = &listed[0];
    assert_eq!(
        (listed.as_array().unwrap().len(), &item["kind"]),
        (1, &json!("action"))
    );
    assert_eq!(
        (&item["owner"], &item["status"], &item["series_id"]),
        (&Value::Null, &json!("open"), &json!(series))
    );
    assert_eq!(item["source_line"], 1);
    let id = item["id"].as_str().unwrap().to_owned();

    // Meeting 2 sees it as last time's open item and is offered it as an earlier task.
    let mut started = false;
    for _ in 0..100 {
        if client.call("session.new", json!({"series": series})).await["ok"] == true {
            started = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(started, "the first meeting never finished");
    let last = client
        .call("last_time.get", json!({"series": series}))
        .await["data"]
        .clone();
    assert_eq!(
        (&last["meeting"], &last["items"][0]["id"]),
        (&json!(first), &json!(id))
    );
    assert_eq!(client.call("record.start", json!({})).await["ok"], true);
    daemon.inject_live(final_line(1, "About that budget for finance.", 0.0));
    tokio::time::sleep(Duration::from_millis(300)).await;
    daemon.inject_live(final_line(1, "Still pending.", 400.0));
    let earlier = client.event("earlier_item").await;
    assert_eq!(earlier["item"]["id"], id);
    assert_eq!(earlier["quote"], "About that budget for finance.");
    assert!(earlier["meeting"].is_string());
    let done = client
        .call("items.update", json!({"id": id, "status": "done"}))
        .await;
    assert_eq!(done["ok"], true, "{done}");
    let done = client
        .call("items.list", json!({"series": series, "status": "done"}))
        .await;
    assert_eq!(done["data"][0]["id"], id, "{done}");
    assert_eq!(client.call("record.stop", json!({})).await["ok"], true);
    assert_eq!(client.call("quit", json!({})).await["ok"], true);
}

/// Interviewer replies: questions with one real and one invented quote, probes, and a recap
/// that first passes judgement and then, after the reminder, reports evidence.
fn interviewer_reply(request: &str) -> String {
    if request.contains("Rate the candidate") {
        "Score 7/10.".into()
    } else if request.contains("previous answer contained an assessment") {
        "Evidence recap.".into()
    } else if request.contains("Question bank") {
        "Strong candidate, 7/10.".into()
    } else if request.contains("interview questions") {
        json!([
            {"text": "What was your part in the Rust migration?", "source": "Led the Rust migration", "competency": "ownership"},
            {"text": "Tell me about your Go years.", "source": "Ten years of Go", "competency": "depth"}
        ])
        .to_string()
    } else {
        "Probe: what was your part in the migration?".into()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interviewer_session_then_delete_leaves_nothing() {
    let root = std::env::temp_dir().join(format!("nixarchy-iv-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let vault_dir = root.join("data");
    {
        let vault = Vault::open(&vault_dir).unwrap();
        let mut credential = credentials::Credential::chat("ollama", SECRET);
        credential.model = "mock".into();
        credential.base_url = fake_provider_with(interviewer_reply).await;
        credentials::save(&vault, &credential).unwrap();
    }
    let db_path = vault_dir.join("test.db");
    let daemon = Daemon::new(Options {
        db_path: db_path.clone(),
        vault_dir,
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    {
        let (socket, daemon) = (socket.clone(), daemon.clone());
        tokio::spawn(async move { server::serve(&socket, daemon).await });
    }
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut client = Client::connect(&socket).await;
    for (key, value) in [
        ("chat_provider", json!("ollama")),
        ("chat_model", json!("")),
        ("live_provider", json!("ollama")),
        ("auto_response", json!("off")),
        ("response_pace", json!("Fast")),
        ("meeting_mode", json!("interviewer")),
    ] {
        let set = client
            .call("settings.set", json!({"key": key, "value": value}))
            .await;
        assert_eq!(set["ok"], true, "{set}");
    }

    // Prepare: a candidate, two documents and a question bank with the invented quote dropped.
    let id = client
        .call("candidate.create", json!({"name": "Ada"}))
        .await["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (kind, name, text) in [
        ("cv", "cv.txt", "Ada. Led the Rust migration of billing."),
        ("job", "job.txt", "Senior engineer."),
    ] {
        let path = root.join(name);
        std::fs::write(&path, text).unwrap();
        let attached = client
            .call(
                "candidate.attach",
                json!({"id": id, "kind": kind, "path": path}),
            )
            .await;
        assert_eq!(attached["ok"], true, "{attached}");
    }
    let generated = client
        .call("questions.generate", json!({"candidate": id}))
        .await;
    assert_eq!(generated["ok"], true, "{generated}");
    assert_eq!(generated["data"]["dropped"], 1);
    assert_eq!(generated["data"]["questions"].as_array().unwrap().len(), 1);
    client.event("questions.updated").await;
    let got = client.call("candidate.get", json!({"id": id})).await["data"].clone();
    assert_eq!(got["documents"].as_array().unwrap().len(), 2);
    let question = got["questions"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(got["questions"][0]["status"], "planned");

    // Consent is required once; then a mic line that matches the question marks it asked.
    assert_eq!(
        client.call("session.new", json!({"candidate": id})).await["ok"],
        true
    );
    let refused = client.call("record.start", json!({})).await;
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .starts_with("consent_required: "),
        "{refused}"
    );
    let started = client.call("record.start", json!({"consent": true})).await;
    assert_eq!(started["ok"], true, "{started}");
    let state = client.call("state.get", json!({})).await["data"].clone();
    assert_eq!(
        (&state["candidate"], &state["consent"]),
        (&json!(id), &json!(true))
    );
    daemon.inject_live(final_line(
        0,
        "What was your part in the Rust migration?",
        0.0,
    ));
    assert_eq!(client.event("questions.updated").await["candidate"], id);
    let got = client.call("candidate.get", json!({"id": id})).await["data"].clone();
    assert_eq!(got["questions"][0]["status"], "asked");
    let noted = client
        .call(
            "questions.update",
            json!({"id": question, "note": "Owned the cutover"}),
        )
        .await;
    assert_eq!(noted["data"]["note"], "Owned the cutover", "{noted}");

    // A candidate turn gets a probe even with automatic answers off.
    daemon.inject_live(final_line(
        1,
        "I led the migration of the billing system last year.",
        3.0,
    ));
    let probe = client.event("answer.started").await;
    assert_eq!(probe["automatic"], true);
    assert!(
        client.event("answer.delta").await["text"]
            .as_str()
            .unwrap()
            .starts_with("Probe:")
    );
    client.event("answer.done").await;

    // A verdict never reaches the overlay.
    let sent = client
        .call("chat.send", json!({"text": "Rate the candidate."}))
        .await;
    assert_eq!(sent["ok"], true, "{sent}");
    assert_eq!(
        client.event("answer.error").await["message"],
        "The answer contained an assessment and was withheld."
    );

    // The recap retries once with the reminder and reports evidence only.
    assert_eq!(client.call("record.stop", json!({})).await["ok"], true);
    let meeting = client.event("notes.updated").await["meeting"]
        .as_str()
        .unwrap()
        .to_owned();
    let notes = client.call("notes.get", json!({"meeting": meeting})).await;
    assert_eq!(notes["data"]["text"], "Evidence recap.", "{notes}");

    // Deleting the candidate removes everything.
    let mut deleted = json!({});
    for _ in 0..100 {
        deleted = client.call("candidates.delete", json!({"id": id})).await;
        if deleted["ok"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(deleted["ok"], true, "{deleted}");
    let db = nixarchy_meetingai::db::Database::open(&db_path).unwrap();
    for table in [
        "candidates",
        "candidate_documents",
        "interview_questions",
        "meetings",
        "meeting_lines",
        "meeting_note_chunks",
        "meeting_recaps",
        "meeting_items",
        "notes_fts",
        "conversations",
    ] {
        let rows: i64 = db
            .connection()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table} still has rows");
    }
    assert_eq!(client.call("quit", json!({})).await["ok"], true);
}

#[tokio::test]
async fn local_delete_requires_a_current_export_preview() {
    use nixarchy_meetingai::{
        core::models::settings::MeetingMode,
        db::{Database, exports, meetings, repos::candidates},
    };
    use std::fs;

    let root = std::env::temp_dir().join(format!("delete-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let db_path = root.join("test.db");
    let db = Database::open(&db_path).unwrap();
    let c = db.connection();
    let plain = meetings::start(c, "Plain", "", "en", None, MeetingMode::default()).unwrap();
    let meeting =
        meetings::start(c, "Interview", "", "en", None, MeetingMode::Interviewer).unwrap();
    for id in [&plain, &meeting] {
        meetings::finish(c, id, 10).unwrap();
    }
    let candidate = candidates::create(c, "Ada").unwrap().id;
    candidates::link_meeting(c, &candidate, &meeting).unwrap();
    candidates::add_document(c, &candidate, "cv", "cv.txt", "Synthetic CV", None, "").unwrap();

    let daemon = Daemon::new(Options {
        db_path,
        vault_dir: root.join("data"),
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    let server = tokio::spawn({
        let socket = socket.clone();
        async move { server::serve(&socket, daemon).await }
    });
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut client = Client::connect(&socket).await;
    client
        .call_ok(
            "settings.set",
            json!({"key": "export_folder", "value": root.join("exports")}),
        )
        .await;
    let exported = client
        .call_ok("meetings.export", json!({"meeting": plain}))
        .await;
    let notes = PathBuf::from(exported["path"].as_str().unwrap()).join("notes.md");
    let original = fs::read(&notes).unwrap();
    client.call_ok("session.delete", json!({"id": plain})).await;
    assert!(meetings::get(c, &plain).unwrap().is_none());
    assert!(exports::tracked(c, &plain).unwrap().is_none());
    assert_eq!(fs::read(notes).unwrap(), original);

    let export_args = json!({"meeting": meeting});
    let exported = client.call_ok("meetings.export", export_args.clone()).await;
    let folder = PathBuf::from(exported["path"].as_str().unwrap());
    let args = json!({"id": candidate});
    let confirm =
        |preview: &Value| json!({"id": candidate, "token": preview["token"].as_str().unwrap()});
    let preview = client
        .call_ok("candidates.delete.preview", args.clone())
        .await;
    assert_eq!(preview["path"], exported["path"]);
    let exported_again = client.call_ok("meetings.export", export_args).await;
    assert_eq!(exported_again["path"], exported["path"]);
    let stale = client.call("candidates.delete", confirm(&preview)).await;
    assert_eq!(stale["ok"], false, "{stale}");
    assert!(
        stale["error"].as_str().unwrap().contains("stale"),
        "{stale}"
    );

    let tracked = exports::tracked(c, &meeting).unwrap().unwrap();
    let preview = client
        .call_ok("candidates.delete.preview", args.clone())
        .await;
    let moved = root.join("moved");
    fs::rename(&folder, &moved).unwrap();
    let failed = client.call_ok("candidates.delete", confirm(&preview)).await;
    assert_eq!(failed["deleted"], false, "{failed}");
    assert!(failed["cleanup_error"].is_string(), "{failed}");
    assert_eq!(failed["cleanup"]["retained"], json!(["."]));
    assert!(meetings::get(c, &meeting).unwrap().is_some());
    assert_eq!(exports::tracked(c, &meeting).unwrap(), Some(tracked));
    assert!(candidates::get(c, &candidate).unwrap().is_some());
    assert!(moved.join("notes.md").is_file());
    fs::rename(moved, &folder).unwrap();

    let preview = client.call_ok("candidates.delete.preview", args).await;
    let document = folder.join("documents/cv.txt.md");
    assert_eq!(fs::read(&document).unwrap(), b"Synthetic CV");
    fs::write(&document, b"Edited CV").unwrap();
    let unrelated = folder.join("personal.txt");
    fs::write(&unrelated, b"Personal notes").unwrap();
    let deleted = client.call_ok("candidates.delete", confirm(&preview)).await;
    assert_eq!(deleted["deleted"], true, "{deleted}");
    let cleanup = &deleted["cleanup"];
    let removed = cleanup["removed"].as_array().unwrap();
    let retained = cleanup["retained"].as_array().unwrap();
    assert!(removed.contains(&json!("notes.md")), "{cleanup}");
    for path in ["documents/cv.txt.md", "personal.txt"] {
        assert!(retained.contains(&json!(path)), "{cleanup}");
    }
    assert!(!folder.join("notes.md").exists());
    assert_eq!(fs::read(document).unwrap(), b"Edited CV");
    assert_eq!(fs::read(unrelated).unwrap(), b"Personal notes");
    assert!(meetings::get(c, &meeting).unwrap().is_none());
    assert!(exports::tracked(c, &meeting).unwrap().is_none());
    assert!(candidates::get(c, &candidate).unwrap().is_none());

    assert_eq!(client.call("quit", json!({})).await["ok"], true);
    server.await.unwrap().unwrap();
    drop(db);
    fs::remove_dir_all(root).unwrap();
}

static CLOUD_HITS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts every request and answers with questions: a soft-hyphenated real quote, a 3-word quote
/// (too short), and 11 more good ones so the bank overflows 12.
fn counting_reply(_request: &str) -> String {
    CLOUD_HITS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let mut questions = vec![
        json!({"text": "Q hyphen?", "source": "led the  infrastructure team", "competency": null}),
        json!({"text": "Q short?", "source": "Ten years", "competency": null}),
    ];
    questions.extend((0..11).map(|i| json!({"text": format!("Q{i}?"), "source": "Led the infrastructure team", "competency": null})));
    json!(questions).to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn local_only_data_never_reaches_a_cloud_model_even_without_the_session_flag() {
    use std::sync::atomic::Ordering::SeqCst;
    let root = std::env::temp_dir().join(format!("nixarchy-lo-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let vault_dir = root.join("data");
    {
        let vault = Vault::open(&vault_dir).unwrap();
        let mut credential = credentials::Credential::chat("ollama", SECRET);
        credential.model = "mock-cloud".into();
        credential.base_url = fake_provider_with(counting_reply).await;
        credentials::save(&vault, &credential).unwrap();
    }
    let db_path = vault_dir.join("test.db");
    let daemon = Daemon::new(Options {
        db_path: db_path.clone(),
        vault_dir,
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    {
        let (socket, daemon) = (socket.clone(), daemon.clone());
        tokio::spawn(async move { server::serve(&socket, daemon).await });
    }
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut client = Client::connect(&socket).await;
    for (key, value) in [
        ("chat_provider", json!("ollama")),
        ("chat_model", json!("")),
    ] {
        client
            .call("settings.set", json!({"key": key, "value": value}))
            .await;
    }
    let candidate = async |client: &mut Client, local: bool| -> String {
        let id = client
            .call("candidate.create", json!({"name": "Ada"}))
            .await["data"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let path = root.join(format!("cv-{id}.txt"));
        std::fs::write(&path, "Ada. Led the infra\u{ad}\nstructure team at Acme.").unwrap();
        client
            .call(
                "candidate.attach",
                json!({"id": id, "kind": "cv", "path": path}),
            )
            .await;
        client
            .call("candidate.local_only", json!({"id": id, "on": local}))
            .await;
        id
    };

    // C3: the session has no candidate, but the target is local-only: nothing goes to a cloud model (a -cloud ollama model).
    let local = candidate(&mut client, true).await;
    let refused = client
        .call("questions.generate", json!({"candidate": local}))
        .await;
    assert_ne!(refused["ok"], true, "{refused}");
    assert_eq!(
        CLOUD_HITS.load(SeqCst),
        0,
        "a local-only CV reached the cloud"
    );

    // C1: regenerating the notes of a local-only interview does not call the cloud either.
    {
        let db = nixarchy_meetingai::db::Database::open(&db_path).unwrap();
        let c = db.connection();
        let m = nixarchy_meetingai::db::meetings::start(c, "T", "", "en", None, Default::default())
            .unwrap();
        nixarchy_meetingai::db::meetings::add_line(c, &m, "them", None, "I led it", 0.0, 1.0)
            .unwrap();
        nixarchy_meetingai::db::repos::candidates::link_meeting(c, &local, &m).unwrap();
        client.call("notes.regenerate", json!({"meeting": m})).await;
        // Ollama is not running here, so the local attempt fails; that is the point.
        client.event("error").await;
    }
    assert_eq!(
        CLOUD_HITS.load(SeqCst),
        0,
        "local-only notes reached the cloud"
    );

    // M2: a quote broken by a soft hyphen and extra spaces is found; a 3-word quote is not;
    // 13 questions keep 12 at most and count the overflow as dropped.
    let open = candidate(&mut client, false).await;
    let generated = client
        .call("questions.generate", json!({"candidate": open}))
        .await;
    assert_eq!(generated["ok"], true, "{generated}");
    assert_eq!(generated["data"]["questions"].as_array().unwrap().len(), 11);
    // 1 short quote + 1 beyond the first 12.
    assert_eq!(generated["data"]["dropped"], 2);
    assert_eq!(CLOUD_HITS.load(SeqCst), 1);
    assert_eq!(client.call("quit", json!({})).await["ok"], true);
}

/// Accepts every connection and holds it for three seconds without answering.
async fn slow_provider() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                drop(socket);
            });
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_request_does_not_hold_up_the_next_one_on_the_socket() {
    let root = std::env::temp_dir().join(format!("nixarchy-slow-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let vault_dir = root.join("data");
    {
        let vault = Vault::open(&vault_dir).unwrap();
        let mut credential = credentials::Credential::chat("ollama", SECRET);
        credential.model = "mock".into();
        credential.base_url = slow_provider().await;
        credentials::save(&vault, &credential).unwrap();
    }
    let daemon = Daemon::new(Options {
        db_path: vault_dir.join("test.db"),
        vault_dir,
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    {
        let (socket, daemon) = (socket.clone(), daemon.clone());
        tokio::spawn(async move { server::serve(&socket, daemon).await });
    }
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut client = Client::connect(&socket).await;
    assert_eq!(client.call("record.start", json!({})).await["ok"], true);
    // Both requests go out before either reply is read.
    let requests = format!(
        "{}\n{}\n",
        json!({"id": "slow", "cmd": "models.list", "args": {"provider": "ollama"}}),
        json!({"id": "stop", "cmd": "record.stop", "args": {}}),
    );
    client.writer.write_all(requests.as_bytes()).await.unwrap();
    let mut order = Vec::new();
    while order.len() < 2 {
        let value = client.line().await.expect("socket closed");
        if let Some(id) = value["id"].as_str() {
            order.push(id.to_owned());
        }
    }
    assert_eq!(order, ["stop", "slow"]);
    assert_eq!(client.call("quit", json!({})).await["ok"], true);
}

async fn handoff_daemon(
    providers: &[(&str, &str)],
) -> (
    std::sync::Arc<Daemon>,
    Client,
    nixarchy_meetingai::db::Database,
) {
    let root = std::env::temp_dir().join(format!("nm-handoff-{}", uuid::Uuid::new_v4()));
    let vault_dir = root.join("data");
    let vault = Vault::open(&vault_dir).unwrap();
    for &(id, url) in providers {
        let mut credential = credentials::Credential::chat(id, SECRET);
        credential.model = if id == "ollama-cloud" {
            "gpt-oss:120b"
        } else {
            "mock"
        }
        .into();
        credential.base_url = url.into();
        credentials::save(&vault, &credential).unwrap();
    }
    let db_path = vault_dir.join("test.db");
    let daemon = Daemon::new(Options {
        db_path: db_path.clone(),
        vault_dir,
        capture: false,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    let (server_socket, server_daemon) = (socket.clone(), daemon.clone());
    tokio::spawn(async move { server::serve(&server_socket, server_daemon).await.unwrap() });
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut client = Client::connect(&socket).await;
    client.set("auto_response", "off").await;
    client.set("live_provider", "ollama").await;
    (
        daemon,
        client,
        nixarchy_meetingai::db::Database::open(&db_path).unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn handoff_keeps_capture_and_privacy_scoped_to_each_meeting() {
    use nixarchy_meetingai::db::meetings;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::sync::{Semaphore, mpsc};

    for local in [true, false] {
        let gate = Arc::new(Semaphore::new(0));
        let held = Arc::new(AtomicBool::new(false));
        let (requests, mut observed) = mpsc::unbounded_channel();
        let provider = |id: &'static str| {
            let (gate, held, requests) = (gate.clone(), held.clone(), requests.clone());
            provider_with(move |request| {
                let (gate, held, requests) = (gate.clone(), held.clone(), requests.clone());
                async move {
                    let from_a = request.contains("Private handoff sample");
                    let recap = request.contains("Recap this finished meeting");
                    if !recap && !request.contains("Give this conversation a title") {
                        return "Unrequested automatic reply.".into();
                    }
                    requests.send((id, request)).unwrap();
                    if recap && from_a && !held.swap(true, Ordering::AcqRel) {
                        gate.acquire().await.unwrap().forget();
                        if !local {
                            // An interview assessment would normally trigger a second provider request.
                            return "I would hire her. 8/10.".into();
                        }
                    }
                    "Saved recap.".into()
                }
            })
        };
        let (ollama, cloud) = tokio::join!(provider("ollama"), provider("ollama-cloud"));
        let (daemon, mut client, db) =
            handoff_daemon(&[("ollama", &ollama), ("ollama-cloud", &cloud)]).await;
        client.set("chat_provider", "ollama-cloud").await;
        client.set("speech_base_url", &ollama).await;
        client.set("speech_model", "fixture").await;
        client.set("speech_provider", "openai-compatible-stt").await;
        let candidate = client
            .ok("candidate.create", json!({"name": "Candidate A"}))
            .await["id"]
            .as_str()
            .unwrap()
            .to_owned();
        client
            .ok(
                "candidate.local_only",
                json!({"id": candidate, "on": local}),
            )
            .await;
        client
            .ok("session.new", json!({"candidate": candidate}))
            .await;
        client
            .ok("meeting.language.set", json!({"language": "pl"}))
            .await;
        client
            .ok("record.start", json!({"consent": true, "title": "Named A"}))
            .await;
        let a = client.recording_id().await;
        // The mic line avoids the interviewer's automatic probe.
        daemon.inject_live(final_line(0, "Private handoff sample.", 0.0));
        client.ok("record.stop", json!({})).await;
        let (id, request) = tokio::time::timeout(Duration::from_secs(5), observed.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(id, if local { "ollama" } else { "ollama-cloud" });
        assert!(
            request.contains("Private handoff sample") && request.contains("Polish"),
            "{request}"
        );
        assert!(
            meetings::get(db.connection(), &a)
                .unwrap()
                .unwrap()
                .ended_at
                .is_some()
        );
        let state = client.call("state.get", json!({})).await;
        assert_eq!(state["data"]["finishing"], false);
        assert_eq!(state["data"]["resume_blocked"], true);
        assert_eq!(
            client.ok("notes.get", json!({"meeting": a})).await["processing"],
            true
        );
        assert_eq!(client.call("record.start", json!({})).await["ok"], false);
        assert_eq!(
            client.call("session.restore", json!({"id": a})).await["ok"],
            false
        );
        assert_eq!(
            client.call("session.delete", json!({"id": a})).await["ok"],
            false
        );

        // B may start with cloud speech settings and without A's candidate or consent.
        client.set("speech_provider", "deepgram-stt").await;
        client
            .ok("record.start", json!({"new": true, "title": "Named B"}))
            .await;
        let b = client.recording_id().await;
        assert_ne!(a, b);
        daemon.inject_live(final_line(1, "Ordinary handoff sample.", 0.0));
        let lines = meetings::lines(db.connection(), &b).unwrap();
        assert_eq!(
            lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["Ordinary handoff sample."]
        );
        assert_eq!(
            meetings::lines(db.connection(), &a).unwrap()[0].text,
            "Private handoff sample."
        );
        assert_eq!(
            client.ok("notes.get", json!({"meeting": a})).await["processing"],
            true
        );
        if !local {
            for on in [true, false] {
                client
                    .ok("candidate.local_only", json!({"id": candidate, "on": on}))
                    .await;
            }
        }
        gate.add_permits(1);
        client.processing_done(&a).await;
        if !local {
            let error = client
                .event_where(|e| e["event"] == "error" && e["meeting"] == a)
                .await;
            assert!(
                error["message"].as_str().unwrap().contains("local-only"),
                "{error}"
            );
        }
        assert!(
            observed.try_recv().is_err(),
            "A made a second recap request"
        );
        assert_eq!(client.recording_id().await, b);
        client.ok("record.stop", json!({})).await;
        let (id, request) = tokio::time::timeout(Duration::from_secs(5), observed.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(id, "ollama-cloud");
        assert!(
            request.contains("Ordinary handoff sample")
                && !request.contains("Private handoff sample")
        );
        client.processing_done(&b).await;
        assert_eq!(
            meetings::get(db.connection(), &a).unwrap().unwrap().title,
            "Named A"
        );
        assert_eq!(
            meetings::get(db.connection(), &b).unwrap().unwrap().title,
            "Named B"
        );
        client.ok("session.restore", json!({"id": a})).await;
        client.ok("quit", json!({})).await;
    }
}

#[tokio::test]
async fn handoff_recovers_when_the_end_write_fails() {
    use nixarchy_meetingai::db::meetings;
    let (daemon, mut client, db) = handoff_daemon(&[]).await;
    client.ok("record.start", json!({})).await;
    let a = client.recording_id().await;
    daemon.inject_live(final_line(1, "Keep the saved line.", 0.0));
    db.connection()
        .execute_batch(
            "CREATE TRIGGER fail_end BEFORE UPDATE OF ended_at ON meetings
         WHEN NEW.ended_at IS NOT NULL BEGIN SELECT RAISE(ABORT, 'test end failure'); END;",
        )
        .unwrap();
    client.ok("record.stop", json!({})).await;
    let error = client.event("error").await;
    assert_eq!(error["meeting"], a);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("test end failure")
    );
    db.connection()
        .execute_batch("DROP TRIGGER fail_end")
        .unwrap();
    let state = client.call("state.get", json!({})).await;
    assert_eq!(state["data"]["finishing"], false);
    assert_eq!(state["data"]["resume_blocked"], false);
    client.ok("record.start", json!({"new": true})).await;
    assert_ne!(a, client.recording_id().await);
    assert_eq!(
        meetings::lines(db.connection(), &a).unwrap()[0].text,
        "Keep the saved line."
    );
    assert!(
        meetings::get(db.connection(), &a)
            .unwrap()
            .unwrap()
            .ended_at
            .is_none()
    );
    client.ok("quit", json!({})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn handoff_preserves_b_first_earlier_item_while_a_continuation_is_held() {
    use nixarchy_meetingai::{
        core::settings::MeetingMode,
        db::{items, meetings},
    };
    use std::sync::Arc;
    use tokio::sync::{Notify, Semaphore};

    let entered = Arc::new(Notify::new());
    let gate = Arc::new(Semaphore::new(0));
    let provider = {
        let (entered, gate) = (entered.clone(), gate.clone());
        provider_with(move |request| {
            let (entered, gate) = (entered.clone(), gate.clone());
            async move {
                if request.contains("Summarise this slice")
                    && request.contains("A resumes the budget")
                {
                    entered.notify_one();
                    gate.acquire().await.unwrap().forget();
                }
                team_reply(&request)
            }
        })
        .await
    };
    let (daemon, mut client, db) = handoff_daemon(&[("ollama", &provider)]).await;
    client.set("chat_provider", "ollama").await;
    client.set("meeting_mode", "team_meeting").await;
    let series = items::series_create(db.connection(), "Budget meetings").unwrap();
    let old = meetings::start(
        db.connection(),
        "Old",
        "",
        "en",
        Some(&series),
        MeetingMode::TeamMeeting,
    )
    .unwrap();
    let earlier = items::insert(
        db.connection(),
        &items::NewItem {
            meeting_id: &old,
            series_id: Some(&series),
            kind: "action",
            text: "Send the budget to finance",
            ..Default::default()
        },
    )
    .unwrap();
    items::finalize(db.connection(), &old).unwrap();
    meetings::finish(db.connection(), &old, 60).unwrap();

    let mut meetings = Vec::new();
    for label in ["A", "B"] {
        client.ok("session.new", json!({"series": series})).await;
        client.ok("record.start", json!({"title": label})).await;
        meetings.push(client.recording_id().await);
        // A single synthetic line spans enough speech time to trigger a rolling chunk.
        let mut line = final_line(1, &format!("{label} resumes the budget."), 0.0);
        if let LiveEvent::Transcript(line) = &mut line {
            line.end = 400.0;
        }
        daemon.inject_live(line);
        if label == "A" {
            tokio::time::timeout(Duration::from_secs(5), entered.notified())
                .await
                .unwrap();
            client.ok("record.stop", json!({})).await;
            client
                .event_where(|e| e["event"] == "state" && e["resume_blocked"] == true)
                .await;
        }
    }
    assert_eq!(
        nixarchy_meetingai::db::meetings::lines(db.connection(), &meetings[1]).unwrap()[0].text,
        "B resumes the budget."
    );
    gate.add_permits(1);
    let event = client.event("earlier_item").await;
    assert_eq!(event["meeting"], meetings[1]);
    assert_eq!(event["quote"], "B resumes the budget.");
    assert_eq!(event["item"]["id"], earlier);
    client.processing_done(&meetings[0]).await;
    let a_items = items::list(db.connection(), items::Scope::Meeting(&meetings[0]), None).unwrap();
    assert_eq!(a_items[0].origin_item.as_deref(), Some(earlier.as_str()));
    client.ok("record.stop", json!({})).await;
    client.ok("quit", json!({})).await;
}
