//! Offline eval of the glossary; the caller runs the model. Output holds counts and ids only.
//! Usage: glossary_eval --prompt LINES.json --glossary G.json [--none]
//!        glossary_eval --score LINES.json --glossary G.json --replies DIR [--none]
//!        glossary_eval --consolidate DIR --reply FILE
//! LINES.json is the concatenated `lines` of `transcript.get`; G.json is
//! {"names":[],"terms":[],"fixes":[["heard","text"]]}. DIR holds slice-N.txt replies.

use nixarchy_meetingai::ai::glossary::Glossary;
use nixarchy_meetingai::ai::recap::{
    apply_consolidation, grounded, item_consolidation_prompts, parse_consolidation,
    parse_team_chunk, slice_len, spoken, team_prompts,
};
use nixarchy_meetingai::db::Database;
use nixarchy_meetingai::db::repos::items::{self, ItemRecord, NewItem, Scope};
use nixarchy_meetingai::db::repos::meetings::{self, LineRecord};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

type R<T> = Result<T, String>;

fn read_json(path: &str) -> R<Value> {
    serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{path}: {e}"))?)
        .map_err(|e| format!("{path}: {e}"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn glossary(path: &str, none: bool) -> R<Glossary> {
    if none {
        return Ok(Glossary::default());
    }
    let g = read_json(path)?;
    let fixes = g["fixes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some((p[0].as_str()?.to_owned(), p[1].as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Ok(Glossary {
        names: strings(&g["names"]),
        terms: strings(&g["terms"]),
        fixes,
    })
}

fn lines(path: &str) -> R<Vec<LineRecord>> {
    let rows = read_json(path)?;
    Ok(rows
        .as_array()
        .ok_or("LINES.json must be an array")?
        .iter()
        .map(|l| LineRecord {
            id: l["id"]
                .as_str()
                .map_or_else(|| l["id"].to_string(), str::to_owned),
            who: l["who"].as_str().unwrap_or("").to_owned(),
            speaker: None,
            text: l["text"].as_str().unwrap_or("").to_owned(),
            start_time: l["t0"].as_f64().unwrap_or(0.0),
            end_time: l["t1"].as_f64().unwrap_or(0.0),
            heard: None,
            edited: false,
        })
        .collect())
}

/// Spoken-order slices, split as `chunk_pending` does.
fn slices(all: &[LineRecord]) -> Vec<Vec<LineRecord>> {
    let mut rest = spoken(all);
    let mut out = Vec::new();
    while !rest.is_empty() {
        let n = slice_len(&rest);
        out.push(rest.drain(..n).collect());
    }
    out
}

fn prompts(slice: &[LineRecord], g: &Glossary) -> (String, String) {
    team_prompts(slice, "", "en", &BTreeMap::new(), g)
}

fn insert_dump(c: &rusqlite::Connection, meeting: &str, dump: &[ItemRecord]) -> R<()> {
    // source_line is a raw rowid with no foreign key, so it is stored as dumped.
    for i in dump {
        let draft = i.status == "open" && i.origin_item.is_none();
        c.execute(
            "INSERT INTO meeting_items (id, meeting_id, kind, text, owner, due, status, source_line, origin_item, draft, minor)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![i.id, meeting, i.kind, i.text, i.owner, i.due, i.status, i.source_line, i.origin_item, draft, i.minor],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn score(path: &str, dir: &str, none: bool, g: &Glossary) -> R<()> {
    let all = lines(path)?;
    let db = Database::in_memory().map_err(|e| e.to_string())?;
    let c = db.connection();
    let meeting = meetings::start(c, "eval", "", "en", None, Default::default())
        .map_err(|e| e.to_string())?;
    let (mut pairs, mut dropped, mut unknown, mut missing) = (Vec::new(), 0, 0, 0);
    let mut changed = String::new();
    let names: BTreeSet<String> = g.names.iter().map(|n| n.to_lowercase()).collect();
    for (k, slice) in slices(&all).iter().enumerate() {
        let Ok(reply) =
            std::fs::read_to_string(Path::new(dir).join(format!("slice-{}.txt", k + 1)))
        else {
            missing += 1;
            continue;
        };
        let (_, extracted) = parse_team_chunk(&reply);
        let spoken_text = slice
            .iter()
            .map(|l| l.text.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        for item in extracted.into_iter().filter(|i| !i.text.trim().is_empty()) {
            let line = item
                .source_line
                .and_then(|n| usize::try_from(n - 1).ok())
                .and_then(|n| slice.get(n));
            let from_me = line.is_some_and(|l| l.who == "me");
            let result = if none {
                grounded(&item.owner, &spoken_text, from_me)
            } else {
                g.canonical_owner(
                    &item.owner,
                    &spoken_text,
                    line.map(|l| l.text.as_str()),
                    from_me,
                )
            };
            let given = item
                .owner
                .as_deref()
                .map(str::trim)
                .filter(|o| !o.is_empty());
            if let Some(given) = given {
                dropped += usize::from(result.is_none());
                if result.as_deref() != Some(given) {
                    let id = line.map_or("-", |l| l.id.as_str());
                    changed.push_str(&format!(
                        "{id}\t{given}\t{}\n",
                        result.as_deref().unwrap_or("")
                    ));
                }
            }
            if let Some(r) = &result {
                let lower = r.to_lowercase();
                unknown += usize::from(
                    lower != "you" && !names.contains(&lower) && !spoken_text.contains(&lower),
                );
            }
            pairs.push((given.map(str::to_lowercase), result.clone()));
            let source_line = line.and_then(|l| l.id.parse::<i64>().ok());
            items::insert(
                c,
                &NewItem {
                    meeting_id: &meeting,
                    series_id: None,
                    kind: item.kind.as_str(),
                    text: item.text.trim(),
                    owner: result.as_deref(),
                    due: None,
                    source_line,
                    origin_item: None,
                },
            )
            .map_err(|e| e.to_string())?;
        }
    }
    let dump = items::list(c, Scope::Meeting(&meeting), None).map_err(|e| e.to_string())?;
    let (eligible, fixed): (Vec<_>, Vec<_>) = dump
        .iter()
        .cloned()
        .partition(|i| i.draft && i.status == "open" && i.origin_item.is_none());
    let (system, user) = item_consolidation_prompts("1970-01-01", &eligible, &fixed, g);
    let w = |name: &str, body: String| {
        std::fs::write(Path::new(dir).join(name), body).map_err(|e| e.to_string())
    };
    w("consolidate-prompt.txt", format!("{system}\n=====\n{user}"))?;
    w(
        "items.json",
        serde_json::to_string(&dump).map_err(|e| e.to_string())?,
    )?;
    w("changed-owners.tsv", changed)?;

    println!("items: {} missing_replies: {missing}", dump.len());
    println!(
        "distinct model owners: {}",
        pairs
            .iter()
            .filter_map(|p| p.0.as_ref())
            .collect::<BTreeSet<_>>()
            .len()
    );
    println!(
        "distinct result owners: {}",
        pairs
            .iter()
            .filter_map(|p| p.1.as_ref().map(|r| r.to_lowercase()))
            .collect::<BTreeSet<_>>()
            .len()
    );
    for (k, name) in g.names.iter().enumerate() {
        let spellings: BTreeSet<_> = pairs
            .iter()
            .filter(|(_, r)| r.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(name)))
            .filter_map(|(m, _)| m.as_ref())
            .collect();
        println!("name#{k}: {}", spellings.len());
    }
    println!("owners dropped: {dropped}");
    println!("owners neither spoken nor listed: {unknown}");
    Ok(())
}

fn consolidate(dir: &str, reply: &str) -> R<()> {
    let dump: Vec<ItemRecord> = serde_json::from_slice(
        &std::fs::read(Path::new(dir).join("items.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let db = Database::in_memory().map_err(|e| e.to_string())?;
    let c = db.connection();
    let meeting = meetings::start(c, "eval", "", "en", None, Default::default())
        .map_err(|e| e.to_string())?;
    insert_dump(c, &meeting, &dump)?;
    let before = items::list(c, Scope::Meeting(&meeting), None).map_err(|e| e.to_string())?;
    let sent: Vec<String> = before
        .iter()
        .filter(|i| i.draft && i.status == "open" && i.origin_item.is_none())
        .map(|i| i.id.clone())
        .collect();
    let groups = parse_consolidation(&std::fs::read_to_string(reply).map_err(|e| e.to_string())?)?;
    let applied = apply_consolidation(c, &meeting, &sent, groups).map_err(|e| e.to_string())?;
    let owner = |id: &str| {
        before
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.owner.as_deref())
            .map(|o| o.trim().to_lowercase())
            .filter(|o| !o.is_empty())
    };
    let conflicts = applied
        .skipped
        .iter()
        .filter(|g| {
            let owners: BTreeSet<_> = std::iter::once(&g.keep)
                .chain(&g.merge)
                .filter_map(|id| owner(id))
                .collect();
            owners.len() > 1
        })
        .count();
    let after = items::list(c, Scope::Meeting(&meeting), None).map_err(|e| e.to_string())?;
    let actions = after
        .iter()
        .filter(|i| i.kind == "action" && !i.minor)
        .count();
    println!("merged: {}", applied.merged.len());
    println!(
        "skipped: {} owner_conflict: {conflicts} other: {}",
        applied.skipped.len(),
        applied.skipped.len() - conflicts
    );
    println!("visible non-minor actions: {actions}");
    Ok(())
}

fn main() -> R<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let none = args.iter().any(|a| a == "--none");
    let usage = "usage: glossary_eval (--prompt|--score) LINES.json --glossary G.json [--replies DIR] [--none] | --consolidate DIR --reply FILE";
    if let Some(dir) = flag("--consolidate") {
        return consolidate(&dir, &flag("--reply").ok_or(usage)?);
    }
    let prompt = flag("--prompt");
    let path = prompt.clone().or_else(|| flag("--score")).ok_or(usage)?;
    let g = glossary(&flag("--glossary").ok_or(usage)?, none)?;
    if prompt.is_some() {
        for (k, slice) in slices(&lines(&path)?).iter().enumerate() {
            let (system, user) = prompts(slice, &g);
            println!("===== slice {} =====\n{system}\n-----\n{user}", k + 1);
        }
        return Ok(());
    }
    score(&path, &flag("--replies").ok_or(usage)?, none, &g)
}
