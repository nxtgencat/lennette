//! Offline eval of end-of-meeting item consolidation; the caller runs the model.
//! Usage: items_eval --prompt ITEMS.json --date YYYY-MM-DD
//!        items_eval --apply ITEMS.json --date YYYY-MM-DD --reply REPLY.txt
//! ITEMS.json is the `.data` array of `ctl --agent items.list`. The report holds ids and counts only.

use nixarchy_meetingai::ai::glossary::Glossary;
use nixarchy_meetingai::ai::recap::{
    apply_consolidation, item_consolidation_prompts, parse_consolidation,
};
use nixarchy_meetingai::db::Database;
use nixarchy_meetingai::db::repos::items::{self, ItemRecord, Scope};
use nixarchy_meetingai::db::repos::meetings;
use std::collections::BTreeMap;

fn owner(item: &ItemRecord) -> String {
    item.owner.as_deref().unwrap_or("").trim().to_lowercase()
}

fn counts(list: &[ItemRecord]) -> String {
    ["action", "decision", "question"]
        .iter()
        .map(|kind| {
            let of_kind = list.iter().filter(|i| i.kind == *kind);
            let total = of_kind.clone().count();
            let owned = of_kind.clone().filter(|i| !owner(i).is_empty()).count();
            let minor = of_kind.filter(|i| i.minor).count();
            format!("{kind}: total={total} owned={owned} minor={minor}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let apply = args.iter().any(|a| a == "--apply");
    let path = flag(if apply { "--apply" } else { "--prompt" }).ok_or(
        "usage: items_eval (--prompt|--apply) ITEMS.json --date YYYY-MM-DD [--reply FILE]",
    )?;
    let date = flag("--date").ok_or("--date is required")?;
    let dump: Vec<ItemRecord> =
        serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;

    let db = Database::in_memory().map_err(|e| e.to_string())?;
    let c = db.connection();
    let meeting = meetings::start(c, "eval", "", "en", None, Default::default())
        .map_err(|e| e.to_string())?;
    // source_line is a raw rowid with no foreign key, so it is stored as dumped.
    for i in &dump {
        let draft = i.status == "open" && i.origin_item.is_none();
        c.execute(
            "INSERT INTO meeting_items (id, meeting_id, kind, text, owner, due, status, source_line, origin_item, draft, minor)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![i.id, meeting, i.kind, i.text, i.owner, i.due, i.status, i.source_line, i.origin_item, draft, i.minor],
        )
        .map_err(|e| e.to_string())?;
    }
    let before = items::list(c, Scope::Meeting(&meeting), None).map_err(|e| e.to_string())?;
    let (eligible, fixed): (Vec<ItemRecord>, Vec<ItemRecord>) = before
        .iter()
        .cloned()
        .partition(|i| i.draft && i.status == "open" && i.origin_item.is_none());
    println!(
        "reconstruction: {} eligible of {} items",
        eligible.len(),
        before.len()
    );

    if !apply {
        let (system, user) =
            item_consolidation_prompts(&date, &eligible, &fixed, &Glossary::default());
        println!("{system}\n=====\n{user}");
        return Ok(());
    }

    let reply = std::fs::read_to_string(flag("--reply").ok_or("--reply is required")?)
        .map_err(|e| e.to_string())?;
    let groups = parse_consolidation(&reply)?;
    let sent: Vec<String> = eligible.iter().map(|i| i.id.clone()).collect();
    let applied = apply_consolidation(c, &meeting, &sent, groups).map_err(|e| e.to_string())?;
    let after = items::list(c, Scope::Meeting(&meeting), None).map_err(|e| e.to_string())?;
    let by_id: BTreeMap<&str, &ItemRecord> = after.iter().map(|i| (i.id.as_str(), i)).collect();

    println!("before\n{}\nafter\n{}", counts(&before), counts(&after));
    println!("skipped groups: {}", applied.skipped.len());

    let mut owner_loss = 0;
    for original in before
        .iter()
        .filter(|i| i.kind == "action" && !owner(i).is_empty())
    {
        let mut id = original.id.as_str();
        // The step cap guards against a cyclic mapping.
        for _ in 0..=applied.merged.len() {
            match applied.merged.get(id) {
                Some(next) => id = next,
                None => break,
            }
        }
        let ok = by_id.get(id).is_some_and(|s| {
            !s.minor && (s.kind == "action" || s.kind == "decision") && owner(s) == owner(original)
        });
        owner_loss += usize::from(!ok);
        println!(
            "owned {} -> {} {}",
            original.id,
            id,
            if ok { "PASS" } else { "FAIL" }
        );
    }
    let actions = after
        .iter()
        .filter(|i| i.kind == "action" && !i.minor)
        .count();
    let verdict = |ok: bool| if ok { "PASS" } else { "FAIL" };
    println!(
        "targets: non_minor_actions={actions} (<=20: {}) owner_loss={owner_loss} (0: {})",
        verdict(actions <= 20),
        verdict(owner_loss == 0)
    );
    Ok(())
}
