//! Wire types for the newline-delimited JSON socket.
//!
//! A request is `{"id":n,"cmd":"…","args":{…}}`; its reply is
//! `{"id":n,"ok":true,"data":…}` or `{"id":n,"ok":false,"error":"…"}`. Events go
//! to every client as `{"event":"…",…}`. The shapes follow what `shell/Client.qml`
//! sends and expects.

use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

/// A request line longer than this closes the client.
pub const MAX_LINE: usize = 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Value,
    pub cmd: String,
    #[serde(default)]
    pub args: Value,
    /// Who sent it; `"mcp"` for the MCP server.
    #[serde(default)]
    pub origin: Option<String>,
}

pub fn reply(id: &Value, result: Result<Value, String>) -> String {
    reply_for(id, result, None)
}

/// Like [`reply`], echoing the request's `provider` so a client can drop a stale reply.
pub fn reply_for(id: &Value, result: Result<Value, String>, provider: Option<Value>) -> String {
    let mut value = match result {
        Ok(data) => json!({"id": id, "ok": true, "data": data}),
        Err(error) => json!({"id": id, "ok": false, "error": error}),
    };
    if let (Some(provider), Some(map)) = (provider, value.as_object_mut()) {
        map.insert("provider".into(), provider);
    }
    format!("{value}\n")
}

pub fn event(name: &str, fields: Value) -> Value {
    let mut value = fields;
    if let Some(map) = value.as_object_mut() {
        map.insert("event".into(), name.into());
    }
    value
}

pub fn parse<T: for<'de> Deserialize<'de>>(args: Value) -> Result<T, String> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|error| format!("bad arguments: {error}"))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ChatSend {
    pub text: String,
    pub line: Option<String>,
    pub attachments: Vec<String>,
    pub screenshot: bool,
    pub no_context: bool,
    #[serde(default)]
    pub app_request: bool,
    /// Daemon-built questions only: the meeting and cancel epoch the question
    /// came from. Never read from a request.
    #[serde(skip)]
    pub bound: Option<(String, u64)>,
    /// With `bound`: a restored (not recording) meeting also counts as the bound meeting. Recipes only.
    #[serde(skip)]
    pub bound_resumed: bool,
    /// Daemon-built only (recipes): untrusted meeting data added to this turn's system text.
    #[serde(skip)]
    pub context: Option<String>,
    /// Daemon-built only (recipes): the builtin recipe this turn runs, e.g. `follow_up_email`.
    #[serde(skip)]
    pub recipe: Option<String>,
}

/// `gmail.draft` (#154): the finished follow-up email turn to save as a Gmail draft.
#[derive(Debug, Deserialize)]
pub struct GmailDraft {
    pub turn: u64,
}

#[derive(Debug, Deserialize)]
pub struct IdArg {
    pub id: String,
}

#[derive(Debug, Deserialize)]
pub struct DeleteArg {
    pub id: String,
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DiscardArg {
    pub id: String,
    /// After the export confirmation: "keep" the export files, or "delete" them with the preview token.
    pub exports: Option<String>,
    pub token: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SessionNew {
    pub series: Option<String>,
    pub candidate: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RecordStart {
    pub consent: bool,
    /// Names the session (the call window or the calendar event); empty uses the default.
    pub title: String,
    /// A call starts a fresh meeting instead of resuming the last one.
    pub new: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MeetingLanguageSet {
    pub language: String,
}

#[derive(Debug, Deserialize)]
pub struct CandidateAttach {
    pub id: String,
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct LocalOnly {
    pub id: String,
    pub on: bool,
}

#[derive(Debug, Deserialize)]
pub struct CandidateArg {
    pub candidate: String,
}

#[derive(Debug, Deserialize)]
pub struct QuestionAdd {
    pub candidate: String,
    pub text: String,
    pub source: Option<String>,
    pub competency: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct QuestionUpdate {
    pub id: String,
    #[serde(flatten)]
    pub patch: crate::db::repos::candidates::QuestionPatch,
}

#[derive(Debug, Deserialize)]
pub struct QuestionReorder {
    pub candidate: String,
    pub ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SeriesAccept {
    pub meeting: String,
    pub name: Option<String>,
    pub series: Option<String>,
    pub backfill: bool,
}

#[derive(Debug, Deserialize)]
pub struct SetSeries {
    pub meeting: String,
    // Leaving a series requires an explicit null.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub series: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SeriesArg {
    pub series: String,
}

#[derive(Debug, Deserialize)]
pub struct MeetingsSearch {
    pub query: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct MeetingsAsk {
    pub question: String,
    pub series: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ItemsList {
    pub meeting: Option<String>,
    pub series: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ItemsUpdate {
    pub id: String,
    #[serde(flatten)]
    pub patch: crate::db::items::ItemPatch,
}

#[derive(Debug, Deserialize)]
pub struct ItemsCreate {
    pub meeting: String,
    pub kind: String,
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ScreenshotsList {
    pub meeting: String,
}

#[derive(Debug, Deserialize)]
pub struct ScreenshotDelete {
    pub id: i64,
}

#[derive(Debug, Deserialize)]
pub struct BriefGet {
    pub key: String,
}

#[derive(Debug, Deserialize)]
pub struct RecipeSave {
    pub id: Option<i64>,
    pub name: String,
    pub prompt: String,
}

#[derive(Debug, Deserialize)]
pub struct RecipeId {
    pub id: i64,
}

#[derive(Debug, Deserialize)]
pub struct RecipeRun {
    pub id: i64,
    /// The meeting the Library restored; it must still be the session's meeting.
    pub meeting: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TypedNoteAdd {
    #[serde(default)]
    pub meeting: Option<String>,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct TypedNoteEdit {
    pub id: i64,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct TypedNoteId {
    pub id: i64,
}

#[derive(Debug, Deserialize)]
pub struct MeetingArg {
    pub meeting: String,
}

/// `notes.regenerate`; edited notes need `replace_edits` (#151).
#[derive(Debug, Deserialize)]
pub struct NotesRegenerate {
    pub meeting: String,
    #[serde(default)]
    pub replace_edits: bool,
}

#[derive(Debug, Deserialize)]
pub struct NotesEdit {
    pub meeting: String,
    pub text: String,
}

/// `meetings.retranscribe {meeting, engine?, language?}` (#131).
#[derive(Debug, Deserialize)]
pub struct Retranscribe {
    pub meeting: String,
    pub engine: Option<String>,
    pub language: Option<String>,
}

/// `audio.delete {meeting}`: delete a meeting's kept audio (#131).
#[derive(Debug, Deserialize)]
pub struct AudioDelete {
    pub meeting: String,
}

#[derive(Debug, Deserialize)]
pub struct NotesRestore {
    pub meeting: String,
    /// "generated" (Revert) or "edit" (Undo).
    pub to: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CatchUp {
    pub minutes: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct RecordPause {
    pub on: bool,
}

#[derive(Debug, Deserialize)]
pub struct BookmarkSet {
    pub line: String,
    pub on: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RegionArg {
    pub region: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TranscriptGet {
    pub meeting: Option<String>,
    pub after_line: Option<i64>,
    pub limit: Option<usize>,
    pub around: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TranscriptEdit {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TranscriptSearch {
    pub query: String,
    pub meeting: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SpeakersRename {
    pub meeting: Option<String>,
    pub key: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct PathArg {
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct ProviderArg {
    pub provider: String,
}

#[derive(Debug, Deserialize)]
pub struct ProviderAdd {
    pub preset: String,
    pub name: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub endpoint: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProviderUpdate {
    pub id: String,
    pub name: Option<String>,
    #[serde(default, deserialize_with = "present_value")]
    pub api_key: Option<Value>,
    pub model: Option<String>,
    pub endpoint: Option<String>,
}

fn present_value<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct ProviderTest {
    pub preset: Option<String>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub endpoint: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct QueryArg {
    pub query: String,
}

#[derive(Debug, Deserialize)]
pub struct NameArg {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct ProfileSave {
    pub name: String,
    pub personal_context: Option<String>,
    pub meeting_context: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProfileRename {
    pub name: String,
    pub new_name: String,
}

#[derive(Debug, Deserialize)]
pub struct ProfileAttach {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct ProfileFolder {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct ProjectSearch {
    pub query: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectRead {
    pub path: String,
    #[serde(default)]
    pub from_line: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ProfileDetach {
    pub name: String,
    pub id: i64,
}

#[derive(Debug, Deserialize)]
pub struct SettingSet {
    pub key: String,
    pub value: Value,
    #[serde(default)]
    pub provider: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PromptArg {
    pub mode: String,
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PromptsPreview {
    pub kind: String,
    #[serde(default)]
    pub recipe: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_list_replies_echo_the_provider_even_on_error() {
        for result in [Ok(json!(["a"])), Err("down".to_owned())] {
            let line = reply_for(&json!(1), result, Some(json!("ollama")));
            let value: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(value["provider"], "ollama");
        }
    }

    #[test]
    fn replies_carry_the_request_id() {
        let ok = reply(&json!(7), Ok(json!({"a": 1})));
        assert!(ok.ends_with('\n'));
        let ok: Value = serde_json::from_str(&ok).unwrap();
        assert_eq!(ok, json!({"id": 7, "ok": true, "data": {"a": 1}}));
        let err = reply(&json!(8), Err("nope".into()));
        assert!(err.contains("\"ok\":false") && err.contains("nope"));
    }

    #[test]
    fn events_are_tagged() {
        assert_eq!(event("state", json!({"recording": true}))["event"], "state");
    }

    #[test]
    fn missing_args_parse_as_defaults() {
        let args: ChatSend = parse(Value::Null).unwrap();
        assert!(args.text.is_empty() && !args.no_context && !args.app_request);
        assert!(args.line.is_none());
        let args: ChatSend = parse(json!({"text":"why", "line":"line-id"})).unwrap();
        assert_eq!(args.line.as_deref(), Some("line-id"));
        assert!(!args.app_request);
        let args: ChatSend =
            parse(json!({"text":"What should I say?", "app_request":true})).unwrap();
        assert!(args.app_request);
    }
}
