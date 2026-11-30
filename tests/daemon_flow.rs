//! Daemon socket tests with loopback providers, injected turns and opt-in audio replay.
use nixarchy_meetingai::{
    cli,
    core::{credentials, vault::Vault},
    daemon::{Daemon, Options, server},
    db::{Database, meetings, repos::candidates},
    speech::transcription::{LiveEvent, TranscriptLine},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    os::unix::{fs::DirBuilderExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    net::{TcpListener, UnixStream, unix::OwnedWriteHalf},
    process::{Child, Command},
    time::{Instant, timeout, timeout_at},
};

const SECRET: &str = "sk-very-secret-key-123";

/// Answers every request with one streamed completion.
async fn fake_provider() -> String {
    fake_provider_with(|_| "Mock answer.".into()).await
}

/// Like [`fake_provider`], but the reply is computed from the request text.
async fn fake_provider_with(
    reply: impl Fn(&str) -> String + Clone + Send + Sync + 'static,
) -> String {
    provider_with(move |request| {
        let reply = reply.clone();
        async move { reply(&request) }
    })
    .await
}

async fn provider_with<F, R>(reply: F) -> String
where
    F: Fn(String) -> R + Send + Sync + 'static,
    R: std::future::Future<Output = String> + Send + 'static,
{
    fake_http(move |request| {
        let response = reply(request);
        async move {
            let content = response.await;
            let body = format!(
                "data: {}\n\ndata: [DONE]\n",
                json!({"choices": [{"delta": {"content": content}}]})
            );
            ("text/event-stream", body)
        }
    })
    .await
}

async fn fake_http<F, R>(reply: F) -> String
where
    F: Fn(String) -> R + Send + Sync + 'static,
    R: std::future::Future<Output = (&'static str, String)> + Send + 'static,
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
                let (content_type, body) =
                    reply(String::from_utf8_lossy(&bytes).into_owned()).await;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    url
}

struct Client {
    reader: Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
    writer: OwnedWriteHalf,
    events: Vec<Value>,
    next: u64,
}

impl Client {
    async fn connect(path: &PathBuf) -> Self {
        Self::from_stream(UnixStream::connect(path).await.unwrap())
    }

    fn from_stream(stream: UnixStream) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            reader: BufReader::new(reader).lines(),
            writer,
            events: Vec::new(),
            next: 0,
        }
    }

    async fn line(&mut self) -> Option<Value> {
        timeout(Duration::from_secs(20), self.reader.next_line())
            .await
            .expect("timed out waiting for the daemon")
            .expect("failed to read daemon socket")
            .map(|text| serde_json::from_str(&text).unwrap())
    }

    async fn call(&mut self, cmd: &str, args: Value) -> Value {
        self.call_from(cmd, args, None).await
    }

    async fn call_from(&mut self, cmd: &str, args: Value, origin: Option<&str>) -> Value {
        self.next += 1;
        let id = self.next;
        let request = format!(
            "{}\n",
            json!({"id": id, "cmd": cmd, "args": args, "origin": origin})
        );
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

async fn questions_session(
    capture: bool,
) -> (
    PathBuf,
    std::sync::Arc<Daemon>,
    Client,
    tokio::task::JoinHandle<()>,
) {
    let root = std::env::temp_dir().join(format!("m87-{}", uuid::Uuid::new_v4()));
    let vault_dir = root.join("data");
    let vault = Vault::open(&vault_dir).unwrap();
    let mut credential = credentials::Credential::chat("ollama", SECRET);
    credential.model = "mock".into();
    credential.base_url = fake_provider().await;
    credentials::save(&vault, &credential).unwrap();
    let daemon = Daemon::new(Options {
        db_path: vault_dir.join("test.db"),
        vault_dir,
        capture,
    })
    .unwrap();
    let socket = cli::socket_path_in(&root.join("run"));
    let server = {
        let (socket, daemon) = (socket.clone(), daemon.clone());
        tokio::spawn(async move { server::serve(&socket, daemon).await.unwrap() })
    };
    let mut client = timeout(Duration::from_secs(5), async {
        while !socket.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Client::connect(&socket).await
    })
    .await
    .expect("daemon socket did not appear");
    for (key, value) in [
        ("chat_provider", "ollama"),
        ("chat_model", ""),
        ("live_provider", "ollama"),
        ("auto_response", "questions"),
        ("response_pace", "Fast"),
        ("meeting_mode", "general"),
    ] {
        client.set(key, value).await;
    }
    client.ok("session.new", json!({})).await;
    (root, daemon, client, server)
}

async fn finish_questions_session(
    root: PathBuf,
    mut client: Client,
    server: tokio::task::JoinHandle<()>,
) {
    client.ok("record.stop", json!({})).await;
    client.ok("quit", json!({})).await;
    timeout(Duration::from_secs(20), server)
        .await
        .unwrap()
        .unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

// Observe one completed turn through the socket before injecting the next, including negatives.
// shortcut: a 1 s observation window assumes an idle guest and the 400 ms Fast pace.
async fn measure_turn(
    daemon: &std::sync::Arc<Daemon>,
    client: &mut Client,
    channel: u8,
    text: &str,
    start: f64,
) -> Option<(Duration, Duration)> {
    let began = Instant::now();
    daemon.inject_live(final_line(channel, text, start));
    let mut transcript = 0;
    let (mut turn, mut first_delta, mut done) = (None, None, false);
    let deadline = began + Duration::from_secs(1);
    while let Ok(event) = timeout_at(deadline, client.line()).await {
        let event = event.expect("daemon socket closed during a turn");
        let elapsed = began.elapsed();
        match event["event"].as_str() {
            Some("transcript.final") => {
                assert_eq!(event["text"], text);
                assert_eq!(event["who"], if channel == 1 { "system" } else { "mic" });
                transcript += 1;
            }
            Some("answer.started") => {
                assert_eq!(event["automatic"], true, "{event}");
                assert_eq!(event["question"], text, "{event}");
                assert!(elapsed >= Duration::from_millis(400), "{elapsed:?}");
                assert!(
                    turn.replace((event["turn"].as_u64().unwrap(), elapsed))
                        .is_none()
                );
            }
            Some("answer.delta") => {
                assert_eq!(event["turn"].as_u64().unwrap(), turn.unwrap().0);
                first_delta.get_or_insert(elapsed);
            }
            Some("answer.done") => {
                assert_eq!(event["turn"].as_u64().unwrap(), turn.unwrap().0);
                assert!(!done, "{event}");
                done = true;
            }
            Some("answer.error" | "error") => panic!("daemon error during measured turn: {event}"),
            _ => {}
        }
    }
    assert_eq!(transcript, 1, "{text}");
    turn.map(|(_, started)| {
        assert!(
            done,
            "automatic answer missed its completion deadline: {text}"
        );
        (
            started,
            first_delta.expect("automatic answer had no streamed delta"),
        )
    })
}

#[tokio::test]
async fn questions_socket_mode_controls() {
    let (root, daemon, mut client, server) = questions_session(false).await;
    assert_eq!(
        client.ok("state.get", json!({})).await["meeting_language"],
        Value::Null
    );
    client.ok("record.start", json!({})).await;
    for (index, (mode, auto, channel, text, expected)) in [
        ("general", "questions", 1, "How do we test this?", true),
        ("general", "questions", 0, "When can we test this?", false),
        ("general", "questions", 1, "The tests passed.", false),
        ("general", "off", 1, "Where can we test this?", false),
        (
            "team_meeting",
            "questions",
            1,
            "What should we test next?",
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        client.set("meeting_mode", mode).await;
        client.set("auto_response", auto).await;
        let result = measure_turn(&daemon, &mut client, channel, text, index as f64 * 3.0).await;
        assert_eq!(result.is_some(), expected, "{mode}/{auto}: {text}");
    }
    finish_questions_session(root, client, server).await;
}

#[tokio::test]
async fn polish_question_negative_controls() {
    let (root, daemon, mut client, server) = questions_session(false).await;
    client
        .ok("meeting.language.set", json!({"language": "pl"}))
        .await;
    client.ok("record.start", json!({})).await;
    let mut triggered = Vec::new();
    for (index, text) in [
        "Czy to, czy tamto — wybór należy do was.",
        "Dlaczego nie, od razu to wdrożymy.",
        "Ile razy już to omawialiśmy, szkoda dalej tracić czas.",
        "Powiedz mi, jak skończysz, że już można zaczynać.",
        "Mógłbyś to zrobić jutro, ale wolę to dziś skończyć sam.",
        "Opisz ryzyko jutro w swoim raporcie.",
    ]
    .into_iter()
    .enumerate()
    {
        if measure_turn(&daemon, &mut client, 1, text, index as f64 * 3.0)
            .await
            .is_some()
        {
            triggered.push(text);
        }
    }
    finish_questions_session(root, client, server).await;
    assert!(
        triggered.is_empty(),
        "Automatic answers to negative controls: {triggered:?}"
    );
}

#[derive(serde::Deserialize)]
struct LabeledTurn {
    id: String,
    split: String,
    locale: String,
    should_trigger: bool,
    text: String,
}

#[derive(Default)]
struct QuestionResults {
    questions: usize,
    negatives: usize,
    true_answers: usize,
    false_answers: usize,
    starts: Vec<Duration>,
    first_deltas: Vec<Duration>,
}

fn latency_ms(samples: &mut [Duration]) -> Option<[f64; 2]> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable();
    let ms = |sample: Duration| sample.as_secs_f64() * 1000.0;
    let n = samples.len();
    let median = (ms(samples[(n - 1) / 2]) + ms(samples[n / 2])) / 2.0;
    Some([median, ms(samples[(n * 95).div_ceil(100) - 1])])
}

#[tokio::test]
#[ignore = "guest benchmark with a real pacing window per labeled turn"]
async fn multilingual_questions_socket_baseline() {
    #[derive(serde::Deserialize)]
    struct Fixture {
        cases: Vec<LabeledTurn>,
    }
    let fixture: Fixture =
        serde_json::from_str(include_str!("fixtures/multilingual-questions.json")).unwrap();
    assert!(!fixture.cases.is_empty());
    let (root, daemon, mut client, server) = questions_session(false).await;
    let locale = std::env::var("MEETINGAI_QUESTIONS_LOCALE").ok();
    if let Some(locale) = &locale {
        client
            .ok("meeting.language.set", json!({ "language": locale }))
            .await;
    }
    client.ok("record.start", json!({})).await;
    let mut groups = BTreeMap::<_, QuestionResults>::new();
    for (index, case) in fixture
        .cases
        .iter()
        .filter(|case| locale.as_ref().is_none_or(|locale| &case.locale == locale))
        .enumerate()
    {
        let result = measure_turn(&daemon, &mut client, 1, &case.text, index as f64 * 3.0).await;
        let group = groups.entry((&case.split, &case.locale)).or_default();
        if case.should_trigger {
            group.questions += 1;
            group.true_answers += usize::from(result.is_some());
        } else {
            group.negatives += 1;
            group.false_answers += usize::from(result.is_some());
        }
        if let Some((started, first_delta)) = result {
            group.starts.push(started);
            group.first_deltas.push(first_delta);
        }
        println!(
            "{}",
            json!({
                "id": case.id, "expected": case.should_trigger, "answered": result.is_some(),
                "start_ms": result.map(|(start, _)| start.as_secs_f64() * 1000.0),
                "first_delta_ms": result.map(|(_, delta)| delta.as_secs_f64() * 1000.0),
            })
        );
    }
    for ((split, locale), mut group) in groups {
        assert!(
            group.questions > 0 && group.negatives > 0,
            "{split}/{locale}"
        );
        let answers = group.true_answers + group.false_answers;
        println!(
            "{}",
            json!({
                "split": split, "locale": locale,
                "questions": group.questions, "negatives": group.negatives,
                "true_answers": group.true_answers, "false_answers": group.false_answers,
                "recall": group.true_answers as f64 / group.questions as f64,
                "precision": (answers > 0).then(|| group.true_answers as f64 / answers as f64),
                "start_median_p95_ms": latency_ms(&mut group.starts),
                "first_delta_median_p95_ms": latency_ms(&mut group.first_deltas),
            })
        );
    }
    finish_questions_session(root, client, server).await;
}

// In the guest, use a null sink for playback and remap a second, silent sink's
// monitor to meetingai87_mic. The WAV should contain the scripted question below.
#[tokio::test]
#[ignore = "needs guest PipeWire devices meetingai87 and meetingai87_mic and MEETINGAI_REPLAY_WAV"]
async fn questions_pipewire_replay() {
    const QUESTION: &str = "Czy możemy przesunąć jutrzejsze spotkanie na dziesiątą?";
    const SINK: &str = "meetingai87";
    let wav = std::env::var_os("MEETINGAI_REPLAY_WAV").expect("path to scripted Polish WAV");
    let (root, _, mut client, server) = questions_session(true).await;
    let parakeet =
        std::env::var_os("NIXARCHY_MEETINGAI_PARAKEET_DIR").is_some_and(|dir| !dir.is_empty());
    if parakeet {
        client.set("speech_provider", "parakeet-local").await;
    } else {
        let speech = fake_http(|request| async move {
            assert!(request.starts_with("POST /v1/audio/transcriptions "));
            assert!(request.contains("name=\"language\"\r\n\r\npl\r\n"));
            assert!(request.contains("RIFF") && request.contains("WAVE"));
            ("application/json", json!({"text": QUESTION}).to_string())
        })
        .await;
        client.set("speech_base_url", &speech).await;
        client.set("speech_model", "fake").await;
        client.set("speech_provider", "openai-compatible-stt").await;
    }
    client.set("output_device", SINK).await;
    client.set("input_device", "meetingai87_mic").await;
    client
        .ok("meeting.language.set", json!({"language": "pl"}))
        .await;
    client.ok("record.start", json!({})).await;
    let began = Instant::now();
    let mut playback = tokio::process::Command::new("paplay")
        .arg(format!("--device={SINK}"))
        .arg(wav)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let transcript = timeout(Duration::from_secs(20), client.event("transcript.final"))
        .await
        .unwrap_or_else(|_| panic!("no captured transcript: {:?}", client.events));
    let transcript_ms = began.elapsed().as_millis();
    assert_eq!(transcript["who"], "system", "{transcript}");
    let text = transcript["text"].as_str().unwrap();
    assert!(!text.trim().is_empty(), "{transcript}");
    if !parakeet {
        assert_eq!(text, QUESTION);
    }
    assert!(
        timeout(Duration::from_secs(10), playback.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    let answer = timeout(Duration::from_secs(3), client.event("answer.started"))
        .await
        .ok();
    if let Some(event) = &answer {
        assert_eq!(event["automatic"], true, "{event}");
        assert_eq!(event["question"], text, "{event}");
        let done = timeout(Duration::from_secs(5), client.event("answer.done"))
            .await
            .unwrap_or_else(|_| panic!("replay answer did not complete: {:?}", client.events));
        assert_eq!(done["turn"], event["turn"]);
    }
    assert!(
        parakeet || answer.is_some(),
        "the scripted transcript should trigger an answer"
    );
    println!(
        "{}",
        json!({
            "provider": if parakeet { "parakeet-local" } else { "fake compatible STT" },
            "text": text, "automatic_answers": usize::from(answer.is_some()),
            "playback_to_transcript_ms": transcript_ms,
        })
    );
    finish_questions_session(root, client, server).await;
}

const RECOVERY_LINES: [&str; 2] = [
    "The budget is due Friday.",
    "Finance needs the draft first.",
];

#[test]
#[ignore = "subprocess fixture for interrupted_capture_recovers_saved_history"]
fn interrupted_capture_fixture() {
    let Some(mode) = std::env::var_os("MEETINGAI_CAPTURE_FIXTURE") else {
        return;
    };
    let socket = cli::socket_path().unwrap();
    let _runtime_lock = cli::InstanceLock::acquire().unwrap();
    let mut options = Options::from_env().unwrap();
    let _database_lock = cli::InstanceLock::acquire_database(&options.db_path).unwrap();
    options.capture = false;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let daemon = Daemon::new(options).unwrap();
        if mode == "saved" {
            for (key, value) in [
                ("chat_provider", "ollama"),
                ("chat_model", ""),
                ("auto_response", "off"),
            ] {
                daemon
                    .handle("settings.set", json!({"key": key, "value": value}), None)
                    .await
                    .unwrap();
            }
            daemon
                .handle("record.start", json!({}), None)
                .await
                .unwrap();
            daemon.inject_live(final_line(1, RECOVERY_LINES[0], 6.0));
            daemon.inject_live(final_line(1, RECOVERY_LINES[1], 4.0));
        }
        server::serve(&socket, daemon).await.unwrap();
    });
}

fn recovery_command(program: impl AsRef<OsStr>, root: &Path, run: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("HOME", root)
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_RUNTIME_DIR", root.join(run))
        .kill_on_drop(true);
    if let Some(libs) = std::env::var_os("LD_LIBRARY_PATH") {
        command.env("LD_LIBRARY_PATH", libs);
    }
    command
}

async fn recovery_client(child: &mut Child, socket: &Path) -> Client {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            assert!(
                child.try_wait().unwrap().is_none(),
                "daemon exited at startup"
            );
            if let Ok(stream) = UnixStream::connect(socket).await {
                return Client::from_stream(stream);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("daemon did not bind {}", socket.display()))
}

async fn quit_recovery_daemon(client: &mut Client, child: &mut Child) {
    // The daemon can exit before the socket writer flushes its quit reply.
    client
        .writer
        .write_all(b"{\"id\":\"quit\",\"cmd\":\"quit\"}\n")
        .await
        .unwrap();
    let status = tokio::time::timeout(Duration::from_secs(20), child.wait())
        .await
        .expect("daemon did not exit on quit")
        .unwrap();
    assert!(status.success(), "{status}");
}

async fn kill_capture_fixture(child: &mut Child) {
    child.start_kill().unwrap();
    let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}

#[tokio::test]
async fn interrupted_capture_recovers_saved_history() {
    let root = Path::new("/tmp").join(format!("nm-{}", uuid::Uuid::new_v4().simple()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .unwrap();
    let data = root.join("data/nixarchy-meetingai");
    let db_path = data.join("nixarchy-meetingai.db");
    let socket = cli::socket_path_in(&root.join("run"));
    let other_socket = cli::socket_path_in(&root.join("other-run"));
    let (requests, mut provider_requests) = tokio::sync::mpsc::unbounded_channel();
    let stalled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let provider_stalled = stalled.clone();
    let provider = provider_with(move |request| {
        let requests = requests.clone();
        let stalled = provider_stalled.clone();
        async move {
            requests.send(request).unwrap();
            if stalled.load(std::sync::atomic::Ordering::Relaxed) {
                std::future::pending::<()>().await;
            }
            "Recovered recap.".into()
        }
    })
    .await;
    std::fs::create_dir_all(&data).unwrap();
    let vault = Vault::open(&data).unwrap();
    let mut credential = credentials::Credential::chat("ollama", SECRET);
    credential.model = "mock".into();
    credential.base_url = provider;
    credentials::save(&vault, &credential).unwrap();
    drop(vault);

    let test_bin = std::env::current_exe().unwrap();
    let daemon_bin = std::env::var_os("MEETINGAI_TEST_DAEMON")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_nixarchy-meetingai").into());
    let fixture = |mode| {
        recovery_command(&test_bin, &root, "run")
            .args(["--ignored", "--exact", "interrupted_capture_fixture"])
            .env("MEETINGAI_CAPTURE_FIXTURE", mode)
            .spawn()
            .unwrap()
    };
    let restart = |run| recovery_command(&daemon_bin, &root, run).spawn().unwrap();
    let read_meeting = |id: &str| {
        let db = Database::open_existing(&db_path).unwrap();
        meetings::get(db.connection(), id).unwrap().unwrap()
    };

    let mut owner = fixture("saved");
    let mut client = recovery_client(&mut owner, &socket).await;
    let state = client.call("state.get", json!({})).await;
    assert_eq!(state["data"]["recording"], true, "{state}");
    let saved = state["data"]["meeting"].as_str().unwrap();
    let saved_args = json!({"meeting": saved});
    let transcript = client.call("transcript.get", saved_args.clone()).await["data"].clone();
    let lines = transcript["lines"].as_array().unwrap();
    assert_eq!(lines.len(), RECOVERY_LINES.len());
    for text in RECOVERY_LINES {
        assert!(
            lines
                .iter()
                .any(|line| line["text"] == text && line["id"].is_string())
        );
    }
    let active = read_meeting(saved);
    assert!(!active.capture_interrupted);
    assert_eq!(active.ended_at, None);

    for (run, message) in [
        ("run", "another instance is already running"),
        (
            "other-run",
            "another daemon already owns the meeting database",
        ),
    ] {
        let contender = recovery_command(&daemon_bin, &root, run)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = tokio::time::timeout(Duration::from_secs(10), contender.wait_with_output())
            .await
            .expect("contending daemon did not exit")
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains(message),
            "{error}"
        );
        assert_eq!(read_meeting(saved), active);
        assert_eq!(
            client.call("state.get", json!({})).await["data"]["recording"],
            true
        );
    }
    assert!(!other_socket.exists());
    kill_capture_fixture(&mut owner).await;

    let mut owner = fixture("idle");
    let mut client = recovery_client(&mut owner, &socket).await;
    assert_eq!(client.call("record.start", json!({})).await["ok"], true);
    let state = client.call("state.get", json!({})).await;
    let empty = state["data"]["meeting"].as_str().unwrap();
    assert_ne!(empty, saved);
    assert_eq!(read_meeting(empty).line_count, 0);
    kill_capture_fixture(&mut owner).await;

    {
        let db = Database::open_existing(&db_path).unwrap();
        let c = db.connection();
        let candidate = candidates::create(c, "Synthetic interview").unwrap();
        candidates::link_meeting(c, &candidate.id, saved).unwrap();
        candidates::set_local_only(c, &candidate.id, true).unwrap();
        let cutoff = meetings::begin_recap(c, saved).unwrap();
        meetings::finish_recap(c, saved, Ok(("Original zephyrcodex notes.", &cutoff))).unwrap();
    }

    let mut daemon = restart("run");
    let mut client = recovery_client(&mut daemon, &socket).await;
    assert_eq!(
        client.call("state.get", json!({})).await["data"]["recording"],
        false
    );
    let saved_record = read_meeting(saved);
    let empty_record = read_meeting(empty);
    for (record, count, duration) in [(&saved_record, 2, 8), (&empty_record, 0, 0)] {
        assert!(record.capture_interrupted, "{record:?}");
        assert_eq!(record.ended_at, None);
        assert_eq!(record.line_count, count);
        assert_eq!(record.duration_seconds, duration);
    }
    let history = client.call("session.list", json!({})).await;
    let rows = history["data"].as_array().unwrap();
    for (id, count) in [(saved, 2), (empty, 0)] {
        let row = rows.iter().find(|row| row["id"] == id).unwrap();
        assert_eq!(row["capture_interrupted"], true, "{row}");
        assert_eq!(row["line_count"], count, "{row}");
    }
    let empty_lines = client
        .call("transcript.get", json!({"meeting": empty}))
        .await;
    assert_eq!(empty_lines["data"]["lines"], json!([]), "{empty_lines}");
    let agent_history = client
        .call_from("session.list", json!({}), Some("mcp"))
        .await;
    let agent_rows = agent_history["data"].as_array().unwrap();
    assert!(agent_rows.iter().any(|row| row["id"] == empty));
    assert!(agent_rows.iter().all(|row| row["id"] != saved));
    let refused = client
        .call_from("transcript.get", saved_args.clone(), Some("mcp"))
        .await;
    assert!(
        refused["error"].as_str().unwrap().contains("local-only"),
        "{refused}"
    );
    assert_eq!(
        client.call("transcript.get", saved_args.clone()).await["data"],
        transcript
    );
    assert!(provider_requests.try_recv().is_err());
    stalled.store(true, std::sync::atomic::Ordering::Relaxed);
    let retry = client.call("notes.regenerate", saved_args.clone()).await;
    assert_eq!(retry["ok"], true, "{retry}");
    tokio::time::timeout(Duration::from_secs(20), provider_requests.recv())
        .await
        .expect("recap did not reach the stalled provider")
        .unwrap();
    let notes = client.call("notes.get", saved_args.clone()).await;
    assert_eq!(notes["data"]["status"], "pending", "{notes}");
    assert_eq!(notes["data"]["text"], "Original zephyrcodex notes.");
    kill_capture_fixture(&mut daemon).await;
    stalled.store(false, std::sync::atomic::Ordering::Relaxed);

    let mut control = fixture("idle");
    let mut client = recovery_client(&mut control, &socket).await;
    assert_eq!(client.call("record.start", json!({})).await["ok"], true);
    let state = client.call("state.get", json!({})).await;
    assert_eq!(state["data"]["recording"], true);
    let fresh = state["data"]["meeting"].as_str().unwrap();
    assert_ne!(fresh, saved);
    assert_ne!(fresh, empty);
    assert_eq!(client.call("record.stop", json!({})).await["ok"], true);
    quit_recovery_daemon(&mut client, &mut control).await;
    let stopped = read_meeting(fresh);
    assert!(stopped.ended_at.is_some());
    assert!(!stopped.capture_interrupted);

    let mut daemon = restart("other-run");
    let mut client = recovery_client(&mut daemon, &other_socket).await;
    assert_eq!(read_meeting(saved), saved_record);
    assert_eq!(read_meeting(empty), empty_record);
    assert_eq!(read_meeting(fresh), stopped);
    assert_eq!(
        client.call("transcript.get", saved_args.clone()).await["data"],
        transcript
    );
    let notes = client.call("notes.get", saved_args.clone()).await;
    assert_eq!(notes["data"]["status"], "interrupted", "{notes}");
    assert_eq!(notes["data"]["processing"], false, "{notes}");
    assert_eq!(notes["data"]["text"], "Original zephyrcodex notes.");
    {
        let db = Database::open_existing(&db_path).unwrap();
        let matches = meetings::search(db.connection(), "zephyrcodex", 5).unwrap();
        assert!(matches.iter().any(|record| record.id == saved));
    }
    let unexpected =
        tokio::time::timeout(Duration::from_millis(250), provider_requests.recv()).await;
    assert!(
        unexpected.is_err(),
        "provider traffic before explicit recap request: {unexpected:?}"
    );

    let retry = client.call("notes.regenerate", saved_args.clone()).await;
    assert_eq!(retry["ok"], true, "{retry}");
    let request = tokio::time::timeout(Duration::from_secs(20), provider_requests.recv())
        .await
        .expect("explicit recap never reached the provider")
        .unwrap();
    for text in RECOVERY_LINES {
        assert!(request.contains(text), "missing committed line: {text}");
    }
    assert_eq!(client.event("notes.updated").await["meeting"], saved);
    let notes = client.call("notes.get", saved_args).await;
    assert_eq!(notes["data"]["capture_interrupted"], true, "{notes}");
    assert!(
        notes["data"]["text"]
            .as_str()
            .unwrap()
            .contains("Recovered recap."),
        "{notes}"
    );
    assert_eq!(
        client.call("session.delete", json!({"id": empty})).await["ok"],
        true
    );
    let history = client.call("session.list", json!({})).await;
    assert!(
        history["data"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != empty)
    );
    quit_recovery_daemon(&mut client, &mut daemon).await;
    std::fs::remove_dir_all(root).unwrap();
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
