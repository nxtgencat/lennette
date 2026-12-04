//! Meeting export: renders `notes.md` and writes the meeting folder (plain files, no database).

use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use crate::db::exports::TrackedExport;

const MAX_NAME: usize = 120;

pub struct Item {
    /// "action", "decision" or "question".
    pub kind: String,
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    /// "open", "done" or "dropped"; dropped items are left out.
    pub status: String,
    /// Mentioned-only actions; listed under "Mentioned" after the others.
    pub minor: bool,
}

pub struct Line {
    pub at: f64,
    pub speaker: String,
    pub text: String,
}

pub struct Shot {
    pub automatic: bool,
    pub taken_at: f64,
    pub question: String,
    pub mime: String,
    pub data: Vec<u8>,
}

pub struct Doc {
    pub name: String,
    pub data: Vec<u8>,
}

pub struct Export {
    pub meeting_id: String,
    pub title: String,
    /// `YYYY-MM-DD`, the meeting's start date; names the folder.
    pub date: String,
    pub start: String,
    pub end: String,
    pub duration: String,
    pub mode: String,
    /// Empty for interviews; the caller applies the privacy rule.
    pub attendees: Vec<String>,
    /// The series name.
    pub series: Option<String>,
    pub tags: Vec<String>,
    pub candidate: Option<String>,
    pub local_only: bool,
    pub exported: String,
    /// The recap, else the rolling notes.
    pub summary: String,
    pub items: Vec<Item>,
    pub lines: Vec<Line>,
    pub shots: Vec<Shot>,
    pub docs: Vec<Doc>,
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn shot_name(i: usize, mime: &str, automatic: bool) -> String {
    let ext = if mime.contains("jpeg") { "jpg" } else { "png" };
    format!(
        "{}-{:02}.{ext}",
        if automatic { "auto" } else { "shot" },
        i + 1
    )
}

/// Safe, unique names: a repeated name gets " (2)", " (3)" … before its extension.
fn doc_names(docs: &[Doc]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in docs {
        let name = safe_name(&d.name);
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name.as_str(), ""),
        };
        let mut n = name.clone();
        for k in 2.. {
            if !out.contains(&n) {
                break;
            }
            n = format!("{stem} ({k}){ext}");
        }
        out.push(n);
    }
    out
}

/// Percent-encode every byte but ASCII letters, digits and `-._~`.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn cut(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// A string that is safe as one file or folder name on any platform.
pub fn safe_name(s: &str) -> String {
    let swapped: String = s
        .chars()
        .map(|c| {
            if c.is_control() || "/\\<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut name = swapped.trim_start_matches('.').trim().to_string();
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit() && c != '0'));
    if reserved {
        name.push('_');
    }
    let name = cut(&name, MAX_NAME).trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "Meeting".into()
    } else {
        name.into()
    }
}

fn q(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// `meetingai`, the mode with `_` as `-`, and the series slug when it is not empty.
pub fn tags(mode: &str, series: Option<&str>) -> Vec<String> {
    let slug = series.map(|name| {
        name.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    });
    ["meetingai".into(), mode.replace('_', "-")]
        .into_iter()
        .chain(slug.filter(|s| !s.is_empty()))
        .collect()
}

fn block(key: &str, values: &[String]) -> String {
    if values.is_empty() {
        return String::new();
    }
    values
        .iter()
        .fold(format!("{key}:\n"), |o, v| o + "  - " + &q(v) + "\n")
}

pub fn render(e: &Export) -> String {
    render_with_files(e, &shot_names(&e.shots), &doc_names(&e.docs))
}

fn shot_names(shots: &[Shot]) -> Vec<String> {
    shots
        .iter()
        .scan((0, 0), |(manual, auto), s| {
            let i = if s.automatic { auto } else { manual };
            let name = shot_name(*i, &s.mime, s.automatic);
            *i += 1;
            Some(name)
        })
        .collect()
}

fn item_line(i: &Item) -> String {
    let mut o = format!("- {}", i.text);
    if let Some(w) = &i.owner {
        o += &format!(" (owner: {w})");
    }
    if let Some(d) = &i.due {
        o += &format!(" (due: {d})");
    }
    if i.status == "done" {
        o += " (done)";
    }
    o + "\n"
}

fn render_with_files(e: &Export, names: &[String], documents: &[String]) -> String {
    let mut o = format!(
        "---\ntitle: {}\ndate: {}\nstart: {}\nend: {}\nduration: {}\nmode: {}\n",
        q(&e.title),
        e.date,
        q(&e.start),
        q(&e.end),
        q(&e.duration),
        e.mode
    );
    let links: Vec<String> = e.attendees.iter().map(|a| format!("[[{a}]]")).collect();
    o += &block("attendees", &links);
    if let Some(s) = e.series.as_ref().filter(|s| !s.is_empty()) {
        o += &format!("series: {}\n", q(&format!("[[{s}]]")));
    }
    o += &block("tags", &e.tags);
    if let Some(c) = &e.candidate {
        o += &format!("candidate: {}\nlocal_only: {}\n", q(c), e.local_only);
    }
    o += &format!(
        "meeting_id: {}\nexported: {}\n---\n\n# {}\n",
        q(&e.meeting_id),
        q(&e.exported),
        e.title
    );
    // The recap usually opens with its own "## Summary" heading; keep one.
    let summary = e.summary.trim();
    let summary = summary
        .strip_prefix("## Summary")
        .map_or(summary, str::trim_start);
    if !summary.is_empty() {
        o += &format!("\n## Summary\n\n{summary}\n");
    }
    for (kind, head) in [
        ("action", "Action items"),
        ("decision", "Decisions"),
        ("question", "Open questions"),
    ] {
        let items: Vec<_> = e
            .items
            .iter()
            .filter(|i| i.kind == kind && i.status != "dropped")
            .collect();
        if items.is_empty() {
            continue;
        }
        o += &format!("\n## {head}\n\n");
        let (main, minor): (Vec<_>, Vec<_>) = if kind == "action" {
            items.into_iter().partition(|i| !i.minor)
        } else {
            (items, Vec::new())
        };
        for i in main {
            o += &item_line(i);
        }
        if !minor.is_empty() {
            o += "\n**Mentioned**\n\n";
            for i in minor {
                o += &item_line(i);
            }
        }
    }
    if !e.shots.is_empty() {
        o += "\n## Screenshots\n\n";
        for (s, name) in e.shots.iter().zip(names) {
            let t = clock(s.taken_at);
            o += &format!(
                "![{t}](screenshots/{})\n\n{t} {}\n\n",
                encode(name),
                s.question.trim()
            );
        }
    }
    if !e.docs.is_empty() {
        o += "\n## Documents\n\n";
        for n in documents {
            let label = n
                .replace('\\', "\\\\")
                .replace('[', "\\[")
                .replace(']', "\\]");
            o += &format!("- [{label}](documents/{})\n", encode(n));
        }
    }
    if !e.lines.is_empty() {
        o += "\n## Transcript\n\n";
        for l in &e.lines {
            o += &format!("[{}] {}: {}\n", clock(l.at), l.speaker, l.text);
        }
    }
    o
}

/// Write `rel` under `dir` with mode 0600; refuses anything that is not a plain relative path.
/// `create_new` (O_EXCL) never follows a symlink, so a planted one makes this fail.
#[cfg(test)]
fn put(dir: &Path, rel: &Path, data: &[u8]) -> io::Result<()> {
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path outside the meeting folder",
        ));
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(rel))?;
    f.write_all(data)
}

fn mkdir(p: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(p)
}

/// Remove the entry itself (a symlink is unlinked, never followed); a missing one is fine.
#[cfg(test)]
fn rm(p: &Path) -> io::Result<()> {
    let r = match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p),
        Ok(_) => fs::remove_file(p),
        Err(e) => Err(e),
    };
    match r {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn names(directory: &File, id: &str) -> io::Result<bool> {
    let Some(notes) = entry_at(directory, OsStr::new("notes.md"))? else {
        return Ok(false);
    };
    if !notes.metadata()?.is_file() {
        return Ok(false);
    }
    let text = match fs::read_to_string(fd_path(&notes)) {
        Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(false),
        result => result?,
    };
    let want = format!("meeting_id: {}", q(id));
    let Some(frontmatter) = text
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
    else {
        return Ok(false);
    };
    let mut ids = frontmatter
        .0
        .lines()
        .filter(|line| line.starts_with("meeting_id:"));
    Ok(ids.next() == Some(want.as_str()) && ids.next().is_none())
}

pub fn sha256(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex_digest(&Sha256::digest(data))
}

fn hex_digest(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write `files` into `folder/name`, keeping any other files already there; remove the directory
/// only when `files` is empty and nothing else is in it.
#[cfg(test)]
fn write_dir(folder: &Path, name: &str, files: &[(String, &[u8])]) -> io::Result<()> {
    let dest = folder.join(name);
    if files.is_empty() {
        let _ = fs::remove_dir(&dest);
        return Ok(());
    }
    if fs::symlink_metadata(&dest).is_ok_and(|m| !m.is_dir()) {
        fs::remove_file(&dest)?;
    }
    mkdir(&dest)?;
    for (n, d) in files {
        let tmp = format!(".{n}.tmp");
        rm(&dest.join(&tmp))?;
        put(&dest, Path::new(&tmp), d)?;
        if let Err(err) = fs::rename(dest.join(&tmp), dest.join(n)) {
            let _ = rm(&dest.join(&tmp));
            return Err(err);
        }
    }
    Ok(())
}

/// Refresh only exporter-owned screenshot files, preserving user changes and other entries.
#[cfg(test)]
fn sync_shots(folder: &Path, shots: &[Shot]) -> io::Result<Vec<String>> {
    let dir = folder.join("screenshots");
    if shots.is_empty() && !dir.exists() {
        return Ok(Vec::new());
    }
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() => fs::remove_file(&dir)?,
        Ok(meta) if !meta.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "screenshots is not a directory",
            ));
        }
        _ => {}
    }
    mkdir(&dir)?;
    let manifest = dir.join(".owned-files");
    let previous = fs::read_to_string(&manifest).unwrap_or_default();
    let owned: Vec<_> = previous
        .lines()
        .filter_map(|line| {
            let (hash, name) = line.split_once("  ")?;
            (hash.len() == 64 && !name.contains(['/', '\\']) && !name.is_empty())
                .then_some((hash, name))
        })
        .collect();
    let (mut manual, mut auto) = (0, 0);
    let mut current = Vec::new();
    for shot in shots {
        let i = if shot.automatic {
            &mut auto
        } else {
            &mut manual
        };
        let base = shot_name(*i, &shot.mime, shot.automatic);
        *i += 1;
        let hash = sha256(&shot.data);
        let (stem, ext) = base.rsplit_once('.').unwrap();
        let mut chosen = None;
        for suffix in 0..1000 {
            let name = if suffix == 0 {
                base.clone()
            } else {
                format!("{stem}-{suffix}.{ext}")
            };
            if current.iter().any(|(n, _): &(String, String)| n == &name) {
                continue;
            }
            let path = dir.join(&name);
            let ours = match fs::symlink_metadata(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => true,
                Err(error) => return Err(error),
                Ok(meta) if meta.is_file() => fs::read(&path).is_ok_and(|bytes| {
                    bytes == shot.data
                        || owned.iter().any(|(old_hash, old_name)| {
                            *old_name == name && *old_hash == sha256(&bytes)
                        })
                }),
                Ok(_) => false,
            };
            if ours {
                chosen = Some(name);
                break;
            }
        }
        let name = chosen.ok_or_else(|| {
            io::Error::new(io::ErrorKind::AlreadyExists, "no free screenshot name")
        })?;
        let tmp = format!(".{name}.tmp");
        rm(&dir.join(&tmp))?;
        put(&dir, Path::new(&tmp), &shot.data)?;
        if let Err(error) = fs::rename(dir.join(&tmp), dir.join(&name)) {
            let _ = rm(&dir.join(&tmp));
            return Err(error);
        }
        current.push((name, hash));
    }
    for (hash, name) in owned {
        if current.iter().any(|(n, _)| n == name) {
            continue;
        }
        let path = dir.join(name);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file())
            && fs::read(&path).is_ok_and(|bytes| sha256(&bytes) == hash)
        {
            fs::remove_file(path)?;
        }
    }
    let text = current
        .iter()
        .map(|(name, hash)| format!("{hash}  {name}\n"))
        .collect::<String>();
    rm(&dir.join(".owned-files.tmp"))?;
    put(&dir, Path::new(".owned-files.tmp"), text.as_bytes())?;
    fs::rename(dir.join(".owned-files.tmp"), manifest)?;
    Ok(current.into_iter().map(|(name, _)| name).collect())
}

/// Remove only regular screenshot files whose contents still match this row.
#[cfg(test)]
fn remove_shot(folder: &Path, data: &[u8]) -> io::Result<()> {
    let FolderEntry::Directory(pinned) = open_folder(folder)? else {
        return Ok(());
    };
    remove_legacy_shot(folder, &pinned, &sha256(data))
}

fn remove_legacy_shot(path: &Path, folder: &PinnedFolder, digest: &str) -> io::Result<()> {
    let Some(directory) = entry_at(&folder.directory, OsStr::new("screenshots"))? else {
        return Ok(());
    };
    let meta = directory.metadata()?;
    if !meta.is_dir() {
        return Ok(());
    }
    let child = CleanupDirectory {
        name: "screenshots",
        entry: Some(directory),
        identity: Identity::of(&meta),
        files: Vec::new(),
    };
    let directory = child.entry.as_ref().unwrap();
    let manifest = match entry_at(directory, OsStr::new(".owned-files"))? {
        Some(entry) if entry.metadata()?.is_file() => Some(fs::read_to_string(fd_path(&entry))?),
        Some(_) => return Ok(()),
        None => None,
    };
    let listed = format!("{digest}  ");
    for name in directory_names(directory)? {
        let Some(name) = name.to_str() else { continue };
        let ours = match &manifest {
            Some(text) => text
                .lines()
                .any(|line| line.strip_prefix(&listed) == Some(name)),
            None => app_named(name),
        };
        if !ours || name == ".owned-files" {
            continue;
        }
        let Some(entry) = entry_at(directory, OsStr::new(name))? else {
            continue;
        };
        let owned = OwnedFile {
            name: name.to_owned(),
            identity: Identity::of(&entry.metadata()?),
            sha256: digest.to_owned(),
        };
        unlink_owned(directory, &owned, || {
            folder.check(path)?;
            child.check(&folder.directory)
        })?;
    }
    Ok(())
}

fn app_named(name: &str) -> bool {
    name.strip_prefix("auto-")
        .or_else(|| name.strip_prefix("shot-"))
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(number, _)| {
            number.starts_with(|c: char| c.is_ascii_digit())
                && number.chars().all(|c| c.is_ascii_digit() || c == '-')
        })
}

/// Choose, rename or create the meeting folder under `root`. Returns it; writes no contents.
#[cfg(test)]
fn place(root: &Path, previous: Option<&Path>, e: &Export) -> io::Result<PathBuf> {
    let previous = previous.map(|path| TrackedExport {
        dir: path.to_string_lossy().into_owned(),
        notes_sha256: None,
        write_id: None,
        ownership: None,
    });
    Ok(place_tracked(root, previous.as_ref(), e)?.path)
}

/// Hold the selected directory open across the database tracking update.
pub struct PlacedExport<'a> {
    path: PathBuf,
    pinned: PinnedFolder,
    previous: Option<&'a TrackedExport>,
    meeting_id: String,
}

impl PlacedExport<'_> {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write and return ownership for the same pinned directory selected at placement.
    pub fn fill(&self, e: &Export) -> io::Result<Ownership> {
        if e.meeting_id != self.meeting_id {
            return Err(changed_export());
        }
        fill_pinned(&self.path, &self.pinned, e, self.previous)
    }
}

/// Reuse a tracked directory only with verified identity or positive legacy evidence.
pub fn place_tracked<'a>(
    root: &Path,
    previous: Option<&'a TrackedExport>,
    e: &Export,
) -> io::Result<PlacedExport<'a>> {
    // Resolve the configured root once. Tracked paths below it are still opened without symlinks.
    mkdir(root)?;
    let root = fs::canonicalize(root)?;
    let FolderEntry::Directory(pinned_root) = open_folder(&root)? else {
        return Err(changed_export());
    };
    let base = cut(
        &format!("{} {}", safe_name(&e.date), safe_name(&e.title)),
        MAX_NAME,
    )
    .trim_end()
    .to_string();
    let previous_name = previous
        .map(|old| Path::new(&old.dir))
        .filter(|path| {
            path.parent().is_some_and(|parent| {
                parent == root || fs::canonicalize(parent).is_ok_and(|prior| prior == root)
            })
        })
        .and_then(Path::file_name);
    let mut prior = match (previous, previous_name) {
        (Some(old), Some(name)) => match pinned_root.child(name)? {
            FolderEntry::Directory(folder) if verified_prior(&folder, old, &e.meeting_id)? => {
                Some((name, folder, old))
            }
            _ => None,
        },
        _ => None,
    };
    let placed = |name: &OsStr, pinned: PinnedFolder, previous| {
        let path = root.join(name);
        pinned.check(&path)?;
        Ok(PlacedExport {
            path,
            pinned,
            previous,
            meeting_id: e.meeting_id.clone(),
        })
    };
    let keeps_name = |name: &str| {
        name == base
            || name
                .strip_prefix(&format!("{base} ("))
                .is_some_and(|r| r.ends_with(')'))
    };
    if prior
        .as_ref()
        .is_some_and(|(name, _, _)| name.to_str().is_some_and(keeps_name))
    {
        let (name, folder, old) = prior.take().unwrap();
        return placed(name, folder, Some(old));
    }

    for name in std::iter::once(base.clone()).chain((2..).map(|n| format!("{base} ({n})"))) {
        let name = OsStr::new(&name);
        match pinned_root.child(name)? {
            FolderEntry::Missing => {}
            FolderEntry::Directory(folder)
                if prior.is_none()
                    && previous_name != Some(name)
                    && names(&folder.directory, &e.meeting_id)? =>
            {
                return placed(name, folder, None);
            }
            _ => continue,
        }
        pinned_root.check(&root)?;
        if let Some((old_name, folder, old)) = prior.take() {
            folder.check(&root.join(old_name))?;
            // Linux can protect the destination atomically. Check source identity on both sides.
            match rename_noreplace(&pinned_root.directory, old_name, name) {
                Ok(()) => return placed(name, folder, Some(old)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    prior = Some((old_name, folder, old));
                    continue;
                }
                Err(error) if no_replace_unsupported(&error) => {
                    return placed(old_name, folder, Some(old));
                }
                Err(error) => return Err(error),
            }
        }
        match fs::DirBuilder::new()
            .mode(0o700)
            .create(fd_path(&pinned_root.directory).join(name))
        {
            Ok(()) => {
                let FolderEntry::Directory(folder) = pinned_root.child(name)? else {
                    return Err(changed_export());
                };
                return placed(name, folder, None);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

fn verified_prior(
    folder: &PinnedFolder,
    tracked: &TrackedExport,
    meeting_id: &str,
) -> io::Result<bool> {
    match &tracked.ownership {
        Some(owned) => Ok(owned.meeting_id == meeting_id && owned.ancestry == folder.ancestry),
        None if tracked.write_id.is_none() => match &tracked.notes_sha256 {
            Some(hash) => Ok(legacy_notes(&folder.directory, hash)?.is_some()),
            None => names(&folder.directory, meeting_id),
        },
        None => Ok(false),
    }
}

/// Write the meeting's files into `folder`, keeping an edited `notes.md` beside `notes (updated).md`.
/// Returns the sha256 of the notes file written.
#[cfg(test)]
fn fill_tracked(folder: &Path, e: &Export, stored: Option<&str>) -> io::Result<String> {
    for n in [
        ".notes.md.tmp",
        ".screenshots.tmp",
        ".screenshots.old",
        ".documents.tmp",
        ".documents.old",
    ] {
        rm(&folder.join(n))?; // leftovers of a crash
    }
    let docs: Vec<_> = doc_names(&e.docs)
        .into_iter()
        .zip(e.docs.iter().map(|d| d.data.as_slice()))
        .collect();
    let shot_names = sync_shots(folder, &e.shots)?;
    write_dir(folder, "documents", &docs)?;
    // The first name that is free or still holds exactly what we last wrote; never one the user changed.
    let ours = |name: &String| match fs::symlink_metadata(folder.join(name)) {
        Err(_) => true,
        Ok(_) => stored.is_some_and(|s| {
            fs::read(folder.join(name))
                .ok()
                .is_some_and(|b| sha256(&b) == s)
        }),
    };
    let target = std::iter::once("notes.md".to_owned())
        .chain(std::iter::once("notes (updated).md".to_owned()))
        .chain((2..).map(|n| format!("notes (updated {n}).md")))
        .find(ours)
        .expect("an unbounded list of names");
    let rendered = render_with_files(e, &shot_names, &doc_names(&e.docs));
    let tmp = ".notes.md.tmp";
    put(folder, Path::new(tmp), rendered.as_bytes())?;
    if let Err(err) = fs::rename(folder.join(tmp), folder.join(&target)) {
        let _ = rm(&folder.join(tmp));
        return Err(err);
    }
    Ok(sha256(rendered.as_bytes()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Identity(u64, u64, Option<std::time::Duration>);

impl Identity {
    fn of(meta: &Metadata) -> Self {
        let created = meta
            .created()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
        Self(meta.dev(), meta.ino(), created)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct OwnedFile {
    name: String,
    identity: Identity,
    sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct OwnedDirectory {
    identity: Identity,
    files: Vec<OwnedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ownership {
    meeting_id: String,
    ancestry: Vec<Identity>,
    notes: OwnedFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    older_notes: Vec<OwnedFile>,
    screenshots: Option<OwnedDirectory>,
    documents: Option<OwnedDirectory>,
}

impl Ownership {
    pub(crate) fn meeting_id(&self) -> &str {
        &self.meeting_id
    }

    pub fn notes_hash(&self) -> &str {
        &self.notes.sha256
    }
}

fn c_name(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

/// Open the entry itself, including a possible symlink, without activating devices or FIFOs.
fn entry_at(dir: &File, name: &OsStr) -> io::Result<Option<File>> {
    if name.is_empty() || matches!(name.as_bytes(), b"." | b"..") || name.as_bytes().contains(&b'/')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid export filename",
        ));
    }
    let name = c_name(name)?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd >= 0 {
        return Ok(Some(unsafe { File::from_raw_fd(fd) }));
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::NotFound {
        return Ok(None);
    }
    Err(error)
}

fn fd_path(entry: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", entry.as_raw_fd()))
}

fn directory_names(directory: &File) -> io::Result<Vec<OsString>> {
    let mut names = fs::read_dir(fd_path(directory))?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort_unstable();
    Ok(names)
}

struct PinnedFolder {
    directory: File,
    ancestry: Vec<Identity>,
}

enum FolderEntry {
    Missing,
    Other,
    Directory(PinnedFolder),
}

impl PinnedFolder {
    fn child(&self, name: &OsStr) -> io::Result<FolderEntry> {
        let Some(directory) = entry_at(&self.directory, name)? else {
            return Ok(FolderEntry::Missing);
        };
        let meta = directory.metadata()?;
        if !meta.is_dir() {
            return Ok(FolderEntry::Other);
        }
        let mut ancestry = self.ancestry.clone();
        ancestry.push(Identity::of(&meta));
        Ok(FolderEntry::Directory(Self {
            directory,
            ancestry,
        }))
    }

    fn check(&self, path: &Path) -> io::Result<()> {
        match open_folder(path)? {
            FolderEntry::Directory(current) if self.ancestry == current.ancestry => Ok(()),
            _ => Err(changed_export()),
        }
    }
}

fn open_folder(path: &Path) -> io::Result<FolderEntry> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Ok(FolderEntry::Other);
    }
    let directory = File::open("/")?;
    let mut current = PinnedFolder {
        ancestry: vec![Identity::of(&directory.metadata()?)],
        directory,
    };
    for part in path.components().skip(1) {
        let Component::Normal(name) = part else {
            return Ok(FolderEntry::Other);
        };
        match current.child(name)? {
            FolderEntry::Directory(folder) => current = folder,
            other => return Ok(other),
        }
    }
    Ok(FolderEntry::Directory(current))
}

fn rename_noreplace(directory: &File, from: &OsStr, to: &OsStr) -> io::Result<()> {
    move_noreplace(directory, from, directory, to)
}

fn move_noreplace(from_dir: &File, from: &OsStr, to_dir: &File, to: &OsStr) -> io::Result<()> {
    let from = c_name(from)?;
    let to = c_name(to)?;
    if unsafe {
        libc::renameat2(
            from_dir.as_raw_fd(),
            from.as_ptr(),
            to_dir.as_raw_fd(),
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } == 0
    {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

fn no_replace_unsupported(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
    )
}

fn supports_no_replace(directory: &File) -> io::Result<bool> {
    let path = fd_path(directory).join(format!(".meetingai-probe-{}", uuid::Uuid::new_v4()));
    DirBuilder::new().mode(0o700).create(&path)?;
    let result = (|| {
        let nested = path.join("to");
        DirBuilder::new().mode(0o700).create(&nested)?;
        let from = File::open(&path)?;
        let to = File::open(nested)?;
        File::create_new(path.join("from"))?;
        match rename_noreplace(&from, OsStr::new("from"), OsStr::new("same")) {
            Ok(()) => {}
            Err(error) if no_replace_unsupported(&error) => return Ok(false),
            Err(error) => return Err(error),
        }
        File::create_new(path.join("to/occupied"))?;
        match move_noreplace(&from, OsStr::new("same"), &to, OsStr::new("occupied")) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) if no_replace_unsupported(&error) => return Ok(false),
            Ok(()) => return Ok(false),
            Err(error) => return Err(error),
        }
        match move_noreplace(&from, OsStr::new("same"), &to, OsStr::new("file")) {
            Ok(()) => Ok(true),
            Err(error) if no_replace_unsupported(&error) => Ok(false),
            Err(error) => Err(error),
        }
    })();
    for file in ["from", "same", "to/file", "to/occupied"] {
        let _ = fs::remove_file(path.join(file));
    }
    let _ = fs::remove_dir(path.join("to"));
    let _ = fs::remove_dir(path);
    result
}

fn require_safe_cleanup(directory: &File) -> io::Result<()> {
    if supports_no_replace(directory)? {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "This export folder does not support safe file cleanup. You can still delete the meeting from the database.",
        ))
    }
}

fn same_file(before: &Metadata, after: &Metadata) -> bool {
    after.is_file()
        && Identity::of(before) == Identity::of(after)
        && (
            before.len(),
            before.mtime(),
            before.mtime_nsec(),
            before.ctime(),
            before.ctime_nsec(),
        ) == (
            after.len(),
            after.mtime(),
            after.mtime_nsec(),
            after.ctime(),
            after.ctime_nsec(),
        )
}

fn hash_entry(entry: &File) -> io::Result<Option<(Metadata, String)>> {
    use sha2::{Digest, Sha256};
    let before = entry.metadata()?;
    if !before.is_file() {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let mut file = File::open(fd_path(entry))?;
    let mut buffer = [0; 16 * 1024];
    loop {
        let count = match file.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(same_file(&before, &entry.metadata()?).then(|| (before, hex_digest(&hash.finalize()))))
}

fn matching_file(entry: &File, owned: &OwnedFile) -> io::Result<Option<Metadata>> {
    if Identity::of(&entry.metadata()?) != owned.identity {
        return Ok(None);
    }
    Ok(hash_entry(entry)?.and_then(|(meta, hash)| (hash == owned.sha256).then_some(meta)))
}

fn changed_export() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "tracked export changed on disk")
}

/// Publish complete contents under a free name without replacing an existing entry.
fn write_owned_file(directory: &File, name: String, data: &[u8]) -> io::Result<OwnedFile> {
    let dir = fd_path(directory);
    let tmp = format!(".export-{}.tmp", uuid::Uuid::new_v4());
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(&tmp))?;
    let result = (|| {
        file.write_all(data)?;
        let identity = Identity::of(&file.metadata()?);
        rename_noreplace(directory, OsStr::new(&tmp), OsStr::new(&name))?;
        Ok(OwnedFile {
            name,
            identity,
            sha256: sha256(data),
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(dir.join(tmp));
    }
    result
}

fn publish_file(
    directory: &File,
    name: String,
    data: &[u8],
    no_replace: bool,
) -> io::Result<OwnedFile> {
    if no_replace {
        return write_owned_file(directory, name, data);
    }
    // shortcut: an interrupted write can leave an unverified file on mounts without no-overwrite moves.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(fd_path(directory).join(&name))?;
    file.write_all(data)?;
    Ok(OwnedFile {
        name,
        identity: Identity::of(&file.metadata()?),
        sha256: sha256(data),
    })
}

fn choose_owned_file(
    directory: &File,
    names: impl Iterator<Item = String>,
    data: &[u8],
    previous: &[OwnedFile],
    chosen: &[OwnedFile],
    no_replace: bool,
) -> io::Result<OwnedFile> {
    let digest = sha256(data);
    for name in names {
        if chosen.iter().any(|file| file.name == name) {
            continue;
        }
        if let Some(entry) = entry_at(directory, OsStr::new(&name))? {
            if let Some(old) = previous
                .iter()
                .find(|file| file.name == name && file.sha256 == digest)
                && matching_file(&entry, old)?.is_some()
            {
                return Ok(old.clone());
            }
            continue;
        }
        match publish_file(directory, name, data, no_replace) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return result,
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free export filename",
    ))
}

fn retain_owned(
    directory: &File,
    previous: &[OwnedFile],
    owned: &mut Vec<OwnedFile>,
) -> io::Result<()> {
    for file in previous {
        if owned.iter().any(|current| current.name == file.name) {
            continue;
        }
        if let Some(entry) = entry_at(directory, OsStr::new(&file.name))?
            && matching_file(&entry, file)?.is_some()
        {
            owned.push(file.clone());
        }
    }
    Ok(())
}

fn numbered_names(base: &str, screenshots: bool) -> impl Iterator<Item = String> {
    let (stem, ext) = match base.rfind('.') {
        Some(i) if i > 0 => (&base[..i], &base[i..]),
        _ => (base, ""),
    };
    std::iter::once(base.to_owned()).chain((1..1000).map(move |n| {
        if screenshots {
            format!("{stem}-{n}{ext}")
        } else {
            format!("{stem} ({}){ext}", n + 1)
        }
    }))
}

fn owned_directory(
    folder: &File,
    name: &str,
    files: impl ExactSizeIterator<Item = (String, impl AsRef<[u8]>)>,
    previous: Option<&OwnedDirectory>,
    screenshots: bool,
) -> io::Result<(Option<OwnedDirectory>, Vec<String>)> {
    let has_new = files.len() > 0;
    if !has_new && previous.is_none() {
        return Ok((None, Vec::new()));
    }
    if has_new {
        mkdir(&fd_path(folder).join(name))?;
    }
    let Some(directory) = entry_at(folder, OsStr::new(name))? else {
        return if has_new {
            Err(changed_export())
        } else {
            Ok((None, Vec::new()))
        };
    };
    let meta = directory.metadata()?;
    if !meta.is_dir() {
        return if has_new {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "export subfolder is not a directory",
            ))
        } else {
            Ok((None, Vec::new()))
        };
    }
    let identity = Identity::of(&meta);
    let previous = previous
        .filter(|old| old.identity == identity)
        .map_or(&[][..], |old| &old.files);
    let check_location = || {
        let current = entry_at(folder, OsStr::new(name))?.ok_or_else(changed_export)?;
        if Identity::of(&current.metadata()?) != identity {
            return Err(changed_export());
        }
        Ok(())
    };
    let no_replace = supports_no_replace(&directory)?;
    if no_replace {
        restore_staged(&directory, previous, check_location)?;
    }
    let mut owned = Vec::new();
    for (base, data) in files {
        owned.push(choose_owned_file(
            &directory,
            numbered_names(&base, screenshots),
            data.as_ref(),
            previous,
            &owned,
            no_replace,
        )?);
    }
    let names = owned.iter().map(|file| file.name.clone()).collect();
    if screenshots && no_replace {
        for old in previous {
            if !owned.iter().any(|file| file.name == old.name)
                && owned.iter().any(|file| file.sha256 == old.sha256)
            {
                unlink_owned(&directory, old, check_location)?;
            }
        }
    }
    retain_owned(&directory, previous, &mut owned)?;
    check_location()?;
    Ok((
        Some(OwnedDirectory {
            identity,
            files: owned,
        }),
        names,
    ))
}

fn fill_pinned(
    path: &Path,
    pinned: &PinnedFolder,
    e: &Export,
    previous: Option<&TrackedExport>,
) -> io::Result<Ownership> {
    pinned.check(path)?;
    let owned = previous
        .and_then(|old| old.ownership.as_ref())
        .filter(|old| old.meeting_id == e.meeting_id && old.ancestry == pinned.ancestry);
    let mut previous_notes = owned.map_or_else(Vec::new, |old| {
        let mut notes = old.older_notes.clone();
        notes.push(old.notes.clone());
        notes
    });
    let no_replace = supports_no_replace(&pinned.directory)?;
    if no_replace {
        restore_staged(&pinned.directory, &previous_notes, || pinned.check(path))?;
    }
    if let Some(previous) = previous
        && previous.ownership.is_none()
        && previous.write_id.is_none()
        && let Some(hash) = &previous.notes_sha256
        && let Some(note) = legacy_notes(&pinned.directory, hash)?
    {
        previous_notes.push(note);
    }
    let (shots, shot_links) = owned_directory(
        &pinned.directory,
        "screenshots",
        shot_names(&e.shots)
            .into_iter()
            .zip(e.shots.iter().map(|shot| &shot.data)),
        owned.and_then(|old| old.screenshots.as_ref()),
        true,
    )?;
    let (docs, doc_links) = owned_directory(
        &pinned.directory,
        "documents",
        doc_names(&e.docs)
            .into_iter()
            .zip(e.docs.iter().map(|doc| &doc.data)),
        owned.and_then(|old| old.documents.as_ref()),
        false,
    )?;
    let rendered = render_with_files(e, &shot_links, &doc_links);
    let rendered = rendered.as_bytes();
    let refreshed = if let Some(old) = previous_notes.last()
        && old.sha256 != sha256(rendered)
        && no_replace
    {
        match act_on_owned(
            &pinned.directory,
            old,
            || pinned.check(path),
            || write_owned_file(&pinned.directory, old.name.clone(), rendered),
        )? {
            FileStatus::Removed(notes) => Some(notes),
            FileStatus::Absent | FileStatus::Retained => None,
        }
    } else {
        None
    };
    let notes = match refreshed {
        Some(notes) => notes,
        None => choose_owned_file(
            &pinned.directory,
            ["notes.md".to_owned(), "notes (updated).md".to_owned()]
                .into_iter()
                .chain((2..1000).map(|n| format!("notes (updated {n}).md"))),
            rendered,
            &previous_notes,
            &[],
            no_replace,
        )?,
    };
    previous_notes.retain(|old| old.name != notes.name);
    let mut older_notes = Vec::new();
    retain_owned(&pinned.directory, &previous_notes, &mut older_notes)?;
    pinned.check(path)?;
    Ok(Ownership {
        meeting_id: e.meeting_id.clone(),
        ancestry: pinned.ancestry.clone(),
        notes,
        older_notes,
        screenshots: shots,
        documents: docs,
    })
}

/// Relative paths. "." identifies the entire tracked folder when it could not be verified.
#[derive(Debug, Default)]
pub struct CleanupReport {
    pub removed: Vec<PathBuf>,
    pub absent: Vec<PathBuf>,
    pub retained: Vec<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
#[error("export cleanup at {path:?}: {source}")]
pub struct CleanupError {
    pub path: PathBuf,
    #[source]
    pub source: io::Error,
    pub report: CleanupReport,
}

struct CleanupDirectory {
    name: &'static str,
    entry: Option<File>,
    identity: Identity,
    files: Vec<OwnedFile>,
}

/// The filesystem snapshot for one confirmed export. Keep it server-side until confirmation.
pub struct ExportCleanup {
    path: PathBuf,
    folder: FolderEntry,
    notes: Vec<OwnedFile>,
    legacy_notes: bool,
    subdirectories: Vec<CleanupDirectory>,
}

/// Pin the recorded path and any known child directories before showing confirmation.
pub fn prepare_cleanup(tracked: &TrackedExport) -> io::Result<ExportCleanup> {
    let path = PathBuf::from(&tracked.dir);
    let mut folder = if path.parent().is_some() {
        open_folder(&path)?
    } else {
        FolderEntry::Other
    };
    let mut notes = Vec::new();
    let mut subdirectories = Vec::new();
    if let FolderEntry::Directory(pinned) = &folder {
        if let Some(owned) = &tracked.ownership {
            if owned.ancestry == pinned.ancestry {
                require_safe_cleanup(&pinned.directory)?;
                notes.push(owned.notes.clone());
                notes.extend(owned.older_notes.iter().cloned());
                for (name, owned) in [
                    ("screenshots", owned.screenshots.as_ref()),
                    ("documents", owned.documents.as_ref()),
                ] {
                    let Some(owned) = owned else { continue };
                    let entry = entry_at(&pinned.directory, OsStr::new(name))?;
                    if let Some(dir) = &entry {
                        let meta = dir.metadata()?;
                        if !meta.is_dir() || Identity::of(&meta) != owned.identity {
                            continue;
                        }
                        require_safe_cleanup(dir)?;
                    }
                    subdirectories.push(CleanupDirectory {
                        name,
                        entry,
                        identity: owned.identity,
                        files: owned.files.clone(),
                    });
                }
            } else {
                folder = FolderEntry::Other;
            }
        } else if tracked.write_id.is_none() {
            require_safe_cleanup(&pinned.directory)?;
            if let Some(hash) = &tracked.notes_sha256 {
                notes.extend(legacy_notes(&pinned.directory, hash)?);
            }
        } else {
            // A failed writer may have produced plaintext without publishing ownership.
            folder = FolderEntry::Other;
        }
    }
    Ok(ExportCleanup {
        path,
        folder,
        notes,
        legacy_notes: tracked.ownership.is_none(),
        subdirectories,
    })
}

/// Remove only screenshots with the recorded digest and verified on-disk ownership.
pub fn remove_tracked_shot(
    tracked: &TrackedExport,
    meeting_id: &str,
    digest: &str,
) -> io::Result<()> {
    let cleanup = prepare_cleanup(tracked)?;
    let FolderEntry::Directory(folder) = &cleanup.folder else {
        return Ok(());
    };
    if tracked.ownership.is_none() {
        if verified_prior(folder, tracked, meeting_id)? {
            return remove_legacy_shot(&cleanup.path, folder, digest);
        }
        return Ok(());
    }
    if !verified_prior(folder, tracked, meeting_id)? {
        return Ok(());
    }
    if tracked
        .ownership
        .as_ref()
        .and_then(|owned| owned.screenshots.as_ref())
        .is_some_and(|shots| shots.files.iter().any(|file| file.sha256 == digest))
        && !cleanup
            .subdirectories
            .iter()
            .any(|child| child.name == "screenshots")
    {
        return Err(changed_export());
    }
    for child in cleanup
        .subdirectories
        .iter()
        .filter(|child| child.name == "screenshots")
    {
        let Some(directory) = &child.entry else {
            continue;
        };
        restore_staged(directory, &child.files, || {
            cleanup.check_folder(folder)?;
            child.check(&folder.directory)
        })?;
        for file in &child.files {
            if file.name != ".owned-files" && file.sha256 == digest {
                unlink_owned(directory, file, || {
                    cleanup.check_folder(folder)?;
                    child.check(&folder.directory)
                })?;
            }
        }
    }
    Ok(())
}

fn legacy_notes(directory: &File, expected: &str) -> io::Result<Option<OwnedFile>> {
    let mut matched = None;
    for name in directory_names(directory)? {
        let Some(text) = name.to_str() else { continue };
        let numbered = text
            .strip_prefix("notes (updated ")
            .and_then(|tail| tail.strip_suffix(").md"));
        if !matches!(text, "notes.md" | "notes (updated).md")
            && !numbered.is_some_and(|n| n.parse::<usize>().is_ok_and(|n| n >= 2))
        {
            continue;
        }
        let Some(entry) = entry_at(directory, &name)? else {
            continue;
        };
        let Some((meta, sha256)) = hash_entry(&entry)? else {
            continue;
        };
        if sha256 == expected {
            if matched.is_some() {
                return Ok(None);
            }
            matched = Some(OwnedFile {
                name: text.to_owned(),
                identity: Identity::of(&meta),
                sha256,
            });
        }
    }
    Ok(matched)
}

impl ExportCleanup {
    fn check_folder(&self, folder: &PinnedFolder) -> io::Result<()> {
        folder.check(&self.path)
    }

    /// Run under the same-meeting reservation, after comparing the current tracking snapshot.
    /// An I/O error includes the progress so far. Keep the database tracking on that path.
    pub fn run(self) -> Result<CleanupReport, CleanupError> {
        let mut report = CleanupReport::default();
        let mut path = PathBuf::from(".");
        let result = self.remove_files(&mut path, &mut report);
        match result {
            Ok(()) => Ok(report),
            Err(source) => {
                if !report.retained.contains(&path) {
                    report.retained.push(path.clone());
                }
                Err(CleanupError {
                    path,
                    source,
                    report,
                })
            }
        }
    }

    fn remove_files(&self, path: &mut PathBuf, report: &mut CleanupReport) -> io::Result<()> {
        let folder = match &self.folder {
            FolderEntry::Missing => {
                if !matches!(open_folder(&self.path)?, FolderEntry::Missing) {
                    return Err(changed_export());
                }
                report.absent.push(path.clone());
                return Ok(());
            }
            FolderEntry::Other => {
                report.retained.push(path.clone());
                return Ok(());
            }
            FolderEntry::Directory(folder) => folder,
        };
        self.check_folder(folder)?;
        require_safe_cleanup(&folder.directory)?;
        for child in &self.subdirectories {
            child.check(&folder.directory)?;
            if let Some(directory) = &child.entry {
                require_safe_cleanup(directory)?;
            }
        }
        if !self.legacy_notes {
            restore_staged(&folder.directory, &self.notes, || self.check_folder(folder))?;
        }
        report.retained = directory_names(&folder.directory)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        for child in &self.subdirectories {
            *path = PathBuf::from(child.name);
            child.check(&folder.directory)?;
            if let Some(directory) = &child.entry {
                restore_staged(directory, &child.files, || {
                    self.check_folder(folder)?;
                    child.check(&folder.directory)
                })?;
                let names = directory_names(directory)?;
                report
                    .retained
                    .retain(|entry| entry.as_path() != path.as_path());
                report
                    .retained
                    .extend(names.into_iter().map(|name| path.join(name)));
            }
        }

        for child in &self.subdirectories {
            for file in &child.files {
                *path = Path::new(child.name).join(&file.name);
                self.check_folder(folder)?;
                child.check(&folder.directory)?;
                let status = if let Some(directory) = &child.entry {
                    unlink_owned(directory, file, || {
                        self.check_folder(folder)?;
                        child.check(&folder.directory)
                    })?
                } else {
                    FileStatus::Absent
                };
                report.record(path, status);
            }
        }
        for notes in &self.notes {
            *path = PathBuf::from(&notes.name);
            let status = if self.legacy_notes
                && entry_at(&folder.directory, OsStr::new(&notes.name))?.is_some()
                && legacy_notes(&folder.directory, &notes.sha256)?.as_ref() != Some(notes)
            {
                FileStatus::Retained
            } else {
                unlink_owned(&folder.directory, notes, || self.check_folder(folder))?
            };
            report.record(path, status);
        }
        *path = PathBuf::from(".");
        self.check_folder(folder)
    }
}

impl CleanupDirectory {
    fn check(&self, folder: &File) -> io::Result<()> {
        let now = entry_at(folder, OsStr::new(self.name))?;
        match (&self.entry, now) {
            (None, None) => Ok(()),
            (Some(_), Some(now)) => {
                let meta = now.metadata()?;
                if meta.is_dir() && Identity::of(&meta) == self.identity {
                    return Ok(());
                }
                Err(changed_export())
            }
            _ => Err(changed_export()),
        }
    }
}

enum FileStatus<T = ()> {
    Removed(T),
    Absent,
    Retained,
}

impl CleanupReport {
    fn record(&mut self, path: &Path, status: FileStatus) {
        let outcome = match status {
            FileStatus::Removed(()) => &mut self.removed,
            FileStatus::Absent => &mut self.absent,
            FileStatus::Retained => {
                if !self.retained.iter().any(|entry| entry == path) {
                    self.retained.push(path.to_path_buf());
                }
                return;
            }
        };
        self.retained.retain(|entry| entry != path);
        outcome.push(path.to_path_buf());
    }
}

const STAGE_PREFIX: &str = ".meetingai-cleanup-";

fn restore_staged(
    dir: &File,
    files: &[OwnedFile],
    check_location: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    for stage_name in directory_names(dir)? {
        if !stage_name
            .to_str()
            .and_then(|name| name.strip_prefix(STAGE_PREFIX))
            .is_some_and(|suffix| uuid::Uuid::parse_str(suffix).is_ok())
        {
            continue;
        }
        let Ok(Some(stage)) = entry_at(dir, &stage_name) else {
            continue;
        };
        let Ok(metadata) = stage.metadata() else {
            continue;
        };
        if !metadata.is_dir()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o777 != 0o700
        {
            continue;
        }
        let Ok(names) = directory_names(&stage) else {
            continue;
        };
        if let [name] = names.as_slice()
            && let Some(file) = files.iter().find(|file| OsStr::new(&file.name) == name)
            && entry_at(dir, name)?.is_none()
            && let Ok(Some(entry)) = entry_at(&stage, name)
            && matching_file(&entry, file).is_ok_and(|matched| matched.is_some())
        {
            check_location()?;
            match move_noreplace(&stage, name, dir, name) {
                Ok(()) => {
                    check_location()?;
                    let restored = entry_at(dir, name)?.ok_or_else(changed_export)?;
                    if matching_file(&restored, file)?.is_none() {
                        return Err(changed_export());
                    }
                    let _ = fs::remove_dir(fd_path(dir).join(&stage_name));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound
                    ) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

fn unlink_owned(
    dir: &File,
    owned: &OwnedFile,
    check_location: impl Fn() -> io::Result<()>,
) -> io::Result<FileStatus> {
    act_on_owned(dir, owned, check_location, || Ok(()))
}

fn act_on_owned<T>(
    dir: &File,
    owned: &OwnedFile,
    check_location: impl Fn() -> io::Result<()>,
    apply: impl FnOnce() -> io::Result<T>,
) -> io::Result<FileStatus<T>> {
    let name = OsStr::new(&owned.name);
    let Some(entry) = entry_at(dir, name)? else {
        return Ok(FileStatus::Absent);
    };
    if matching_file(&entry, owned)?.is_none() {
        return Ok(FileStatus::Retained);
    }
    check_location()?;

    // Move the current entry before checking it again, so a replacement at the public
    // pathname cannot be unlinked. Restore any entry that turns out to be somebody else's.
    let stage_name = format!("{STAGE_PREFIX}{}", uuid::Uuid::new_v4());
    let stage_path = fd_path(dir).join(&stage_name);
    DirBuilder::new().mode(0o700).create(&stage_path)?;
    let outcome = (|| {
        let stage = entry_at(dir, OsStr::new(&stage_name))?.ok_or_else(changed_export)?;
        if !stage.metadata()?.is_dir() {
            return Err(changed_export());
        }
        if let Err(error) = move_noreplace(dir, name, &stage, name) {
            if error.kind() == io::ErrorKind::NotFound && entry_at(dir, name)?.is_none() {
                check_location()?;
                return Ok(FileStatus::Absent);
            }
            return Err(error);
        }
        let verify = || {
            check_location()?;
            let entry = entry_at(&stage, name)?.ok_or_else(changed_export)?;
            if matching_file(&entry, owned)?.is_none() {
                return Ok(FileStatus::Retained);
            }
            let value = apply()?;
            check_location()?;
            let current = entry_at(&stage, name)?.ok_or_else(changed_export)?;
            if matching_file(&current, owned)?.is_none() {
                return Ok(FileStatus::Retained);
            }
            fs::remove_file(fd_path(&stage).join(name))?;
            Ok(FileStatus::Removed(value))
        };
        let result = verify();
        if !matches!(result, Ok(FileStatus::Removed(_))) {
            move_noreplace(&stage, name, dir, name).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "kept {stage_name}/{} because it could not be restored: {error}",
                        owned.name
                    ),
                )
            })?;
        }
        result
    })();
    let _ = fs::remove_dir(&stage_path);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("export-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(root: &Path, previous: Option<&Path>, e: &Export) -> io::Result<PathBuf> {
        let f = place(root, previous, e)?;
        fill_tracked(&f, e, None)?;
        Ok(f)
    }

    fn sha(data: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn fixture(title: &str) -> Export {
        Export {
            meeting_id: "m-7".into(),
            title: title.into(),
            date: "2026-10-30".into(),
            start: "2026-10-30T09:00:00".into(),
            end: "2026-10-30T09:30:00".into(),
            duration: "00:30:00".into(),
            mode: "interviewer".into(),
            attendees: Vec::new(),
            series: None,
            tags: Vec::new(),
            candidate: Some("Ada".into()),
            local_only: true,
            exported: "2026-10-30T10:00:00".into(),
            summary: "We shipped it.".into(),
            items: vec![
                Item {
                    kind: "action".into(),
                    text: "Send CV".into(),
                    owner: Some("Bo".into()),
                    due: Some("Friday".into()),
                    status: "done".into(),
                    minor: false,
                },
                Item {
                    kind: "decision".into(),
                    text: "Go".into(),
                    owner: None,
                    due: None,
                    status: "open".into(),
                    minor: false,
                },
                Item {
                    kind: "decision".into(),
                    text: "Stop".into(),
                    owner: None,
                    due: None,
                    status: "dropped".into(),
                    minor: false,
                },
            ],
            lines: vec![Line {
                at: 3725.0,
                speaker: "Ada".into(),
                text: "Hello".into(),
            }],
            shots: vec![Shot {
                automatic: false,
                taken_at: 61.0,
                question: "What is this?".into(),
                mime: "image/png".into(),
                data: vec![1, 2, 3],
            }],
            docs: vec![Doc {
                name: "cv.pdf".into(),
                data: b"%PDF".to_vec(),
            }],
        }
    }

    #[test]
    fn export_cleanup_uses_published_names_and_preserves_edits() {
        use crate::db::{Database, exports, meetings};

        let t = Tmp::new();
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let mut e = fixture("Owned");
        e.meeting_id = meetings::start(c, "Owned", "", "en", None, Default::default()).unwrap();
        e.docs.push(Doc {
            name: "offer.pdf".into(),
            data: b"%PDF offer".to_vec(),
        });
        let placed = place_tracked(&t.0, None, &e).unwrap();
        let folder = placed.path();
        let path = folder.to_str().unwrap();
        fs::write(folder.join("notes.md"), b"user notes").unwrap();
        fs::create_dir(folder.join("screenshots")).unwrap();
        fs::write(folder.join("screenshots/shot-01.png"), &e.shots[0].data).unwrap();
        let abandoned = exports::begin_write(c, &e.meeting_id, path).unwrap();
        let pending = exports::tracked(c, &e.meeting_id).unwrap().unwrap();
        let report = prepare_cleanup(&pending).unwrap().run().unwrap();
        assert_eq!(report.retained, [PathBuf::from(".")]);
        let write_id = exports::begin_write(c, &e.meeting_id, path).unwrap();
        let owned = placed.fill(&e).unwrap();
        assert!(exports::publish(c, &e.meeting_id, &abandoned, &owned).is_err());
        exports::publish(c, &e.meeting_id, &write_id, &owned).unwrap();
        let pending_retry = exports::begin_write(c, &e.meeting_id, path).unwrap();
        assert_eq!(
            exports::tracked(c, &e.meeting_id)
                .unwrap()
                .unwrap()
                .ownership,
            Some(owned.clone())
        );
        assert!(exports::publish(c, &e.meeting_id, &write_id, &owned).is_err());
        exports::publish(c, &e.meeting_id, &pending_retry, &owned).unwrap();
        let tracked = exports::tracked(c, &e.meeting_id).unwrap().unwrap();
        assert_eq!(tracked.ownership.as_ref(), Some(&owned));

        let notes = folder.join("notes (updated).md");
        let copy = folder.join("notes (updated 2).md");
        fs::copy(&notes, &copy).unwrap();
        fs::write(folder.join("documents/cv.pdf"), b"user edit").unwrap();
        let cleanup = prepare_cleanup(&tracked).unwrap();
        std::os::unix::fs::symlink(&copy, folder.join("unrelated-link")).unwrap();
        let report = cleanup.run().unwrap();
        assert!(report.removed.contains(&"notes (updated).md".into()));
        assert!(report.removed.contains(&"screenshots/shot-01-1.png".into()));
        assert!(report.removed.contains(&"documents/offer.pdf".into()));
        for file in [
            "notes.md",
            "notes (updated 2).md",
            "screenshots/shot-01.png",
            "documents/cv.pdf",
            "unrelated-link",
        ] {
            assert!(report.retained.contains(&file.into()), "{file}");
            assert!(folder.join(file).exists(), "{file}");
        }
        let report = prepare_cleanup(&tracked).unwrap().run().unwrap();
        assert!(report.absent.contains(&"notes (updated).md".into()));
        assert!(report.absent.contains(&"screenshots/shot-01-1.png".into()));
    }

    #[test]
    fn export_cleanup_retains_ambiguous_legacy_assets_and_rejects_a_replaced_root() {
        let t = Tmp::new();
        let folder = t.0.join("exports/meeting");
        fs::create_dir_all(folder.join("screenshots")).unwrap();
        let notes = render(&fixture("Legacy"));
        let shot = folder.join("screenshots/shot-01.png");
        fs::write(&shot, b"user file").unwrap();
        fs::write(
            folder.join("screenshots/.owned-files"),
            format!("{}  shot-01.png\n", sha256(b"user file")),
        )
        .unwrap();
        fs::write(folder.join("notes.md"), &notes).unwrap();
        fs::write(folder.join("notes (updated).md"), &notes).unwrap();
        let tracked = TrackedExport {
            dir: folder.to_str().unwrap().into(),
            notes_sha256: Some(sha256(notes.as_bytes())),
            write_id: None,
            ownership: None,
        };
        let report = prepare_cleanup(&tracked).unwrap().run().unwrap();
        assert!(report.removed.is_empty());
        assert!(shot.is_file());
        assert!(folder.join("notes.md").is_file());
        fs::remove_file(folder.join("notes (updated).md")).unwrap();
        let cleanup = prepare_cleanup(&tracked).unwrap();
        let parent = folder.parent().unwrap();
        let moved = t.0.join("moved");
        fs::rename(parent, &moved).unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("notes.md"), &notes).unwrap();
        let failure = cleanup.run().unwrap_err();
        assert!(failure.report.removed.is_empty());
        assert!(folder.join("notes.md").is_file());
        assert!(moved.join("meeting/notes.md").is_file());
        fs::remove_dir_all(parent).unwrap();
        fs::rename(&moved, parent).unwrap();
        let report = prepare_cleanup(&tracked).unwrap().run().unwrap();
        assert_eq!(report.removed, [PathBuf::from("notes.md")]);
        assert!(shot.is_file());
    }

    #[test]
    fn fallback_publication_never_replaces_an_existing_name() {
        let t = Tmp::new();
        let dir = File::open(&t.0).unwrap();
        let path = t.0.join("notes.md");
        fs::write(&path, b"independent edit").unwrap();

        let names = || ["notes.md".to_owned(), "notes (updated).md".to_owned()].into_iter();
        let published = choose_owned_file(&dir, names(), b"new notes", &[], &[], false).unwrap();
        assert_eq!(published.name, "notes (updated).md");
        assert_eq!(fs::read(path).unwrap(), b"independent edit");

        let reused =
            choose_owned_file(&dir, names(), b"new notes", &[published], &[], false).unwrap();
        assert_eq!(reused.name, "notes (updated).md");
    }

    #[test]
    fn recovery_restores_only_the_recorded_file_to_a_free_name() {
        let t = Tmp::new();
        let dir = File::open(&t.0).unwrap();
        let path = t.0.join("notes.md");
        let owned = write_owned_file(&dir, "notes.md".into(), b"original notes").unwrap();
        let copy = t.0.join(format!("{STAGE_PREFIX}{}", uuid::Uuid::nil()));
        let stage = t.0.join(format!("{STAGE_PREFIX}{}", uuid::Uuid::new_v4()));
        mkdir(&copy).unwrap();
        mkdir(&stage).unwrap();
        let unreadable = t.0.join(format!("{STAGE_PREFIX}{}", uuid::Uuid::new_v4()));
        mkdir(&unreadable).unwrap();
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o200)).unwrap();
        fs::copy(&path, copy.join("notes.md")).unwrap();
        fs::rename(&path, stage.join("notes.md")).unwrap();
        fs::write(&path, b"independent edit").unwrap();

        let files = std::slice::from_ref(&owned);
        restore_staged(&dir, files, || Ok(())).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"independent edit");
        assert_eq!(fs::read(stage.join("notes.md")).unwrap(), b"original notes");

        fs::remove_file(&path).unwrap();
        restore_staged(&dir, files, || Ok(())).unwrap();
        let entry = entry_at(&dir, OsStr::new("notes.md")).unwrap().unwrap();
        assert!(matching_file(&entry, &owned).unwrap().is_some());
        assert!(!stage.exists());
        assert_eq!(fs::read(copy.join("notes.md")).unwrap(), b"original notes");
        assert!(unreadable.is_dir());
    }

    #[test]
    fn recovery_leaves_a_file_replaced_after_restoration_in_place() {
        let t = Tmp::new();
        let dir = File::open(&t.0).unwrap();
        let path = t.0.join("notes.md");
        let owned = write_owned_file(&dir, "notes.md".into(), b"original notes").unwrap();
        let stage = t.0.join(format!("{STAGE_PREFIX}{}", uuid::Uuid::new_v4()));
        mkdir(&stage).unwrap();
        fs::rename(&path, stage.join("notes.md")).unwrap();

        let checks = std::cell::Cell::new(0);
        assert!(
            restore_staged(&dir, &[owned], || {
                if checks.replace(checks.get() + 1) == 1 {
                    fs::rename(&path, t.0.join("old.md"))?;
                    fs::write(&path, b"external replacement")?;
                }
                Ok(())
            })
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"external replacement");
        assert_eq!(fs::read(t.0.join("old.md")).unwrap(), b"original notes");
    }

    #[test]
    fn cleanup_restores_an_entry_replaced_before_the_move() {
        let t = Tmp::new();
        let dir = File::open(&t.0).unwrap();
        let owned = write_owned_file(&dir, "notes.md".into(), b"original notes").unwrap();
        let calls = std::cell::Cell::new(0);
        let result = unlink_owned(&dir, &owned, || {
            if calls.replace(calls.get() + 1) == 0 {
                fs::rename(t.0.join("notes.md"), t.0.join("old.md"))?;
                fs::write(t.0.join("notes.md"), b"external replacement")?;
            }
            Ok(())
        })
        .unwrap();
        assert!(matches!(result, FileStatus::Retained));
        assert_eq!(
            fs::read(t.0.join("notes.md")).unwrap(),
            b"external replacement"
        );
        assert_eq!(fs::read(t.0.join("old.md")).unwrap(), b"original notes");
        assert_eq!(directory_names(&dir).unwrap().len(), 2);
    }

    #[test]
    fn cleanup_keeps_both_files_if_restoring_would_replace_one() {
        let t = Tmp::new();
        let dir = File::open(&t.0).unwrap();
        let public = t.0.join("notes.md");
        let owned = write_owned_file(&dir, "notes.md".into(), b"original notes").unwrap();
        let calls = std::cell::Cell::new(0);
        let err = unlink_owned(&dir, &owned, || {
            if calls.replace(calls.get() + 1) == 0 {
                fs::write(&public, b"first edit")?;
            } else if calls.get() == 2 {
                fs::write(&public, b"second edit")?;
            }
            Ok(())
        })
        .err()
        .unwrap();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&public).unwrap(), b"second edit");
        let staged = directory_names(&dir)
            .unwrap()
            .into_iter()
            .find(|name| name.as_bytes().starts_with(b".meetingai-cleanup-"))
            .unwrap();
        assert_eq!(
            fs::read(t.0.join(staged).join("notes.md")).unwrap(),
            b"first edit"
        );
    }

    #[test]
    fn refreshing_notes_keeps_an_edit_made_through_an_open_file() {
        let t = Tmp::new();
        let dir = File::open(&t.0).unwrap();
        let public = t.0.join("notes.md");
        let owned = write_owned_file(&dir, "notes.md".into(), b"original notes").unwrap();
        let mut editor = OpenOptions::new().write(true).open(&public).unwrap();

        let error = act_on_owned(
            &dir,
            &owned,
            || Ok(()),
            || {
                let refreshed = write_owned_file(&dir, owned.name.clone(), b"refreshed notes")?;
                editor.set_len(0)?;
                editor.write_all(b"late user edit")?;
                Ok(refreshed)
            },
        )
        .err()
        .unwrap();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&public).unwrap(), b"refreshed notes");
        let stage = directory_names(&dir)
            .unwrap()
            .into_iter()
            .find(|name| name.as_bytes().starts_with(b".meetingai-cleanup-"))
            .unwrap();
        assert!(
            error
                .to_string()
                .contains(&stage.to_string_lossy().into_owned())
        );
        assert_eq!(
            fs::read(t.0.join(stage).join("notes.md")).unwrap(),
            b"late user edit"
        );
    }

    #[test]
    fn export_resolves_configured_symlink_without_tracking_it() {
        let t = Tmp::new();
        let physical_root = t.0.join("sync");
        let alias = t.0.join("alias");
        fs::create_dir(&physical_root).unwrap();
        std::os::unix::fs::symlink(&physical_root, &alias).unwrap();
        let e = fixture("Symlinked folder");
        let root = alias.join("exports");
        let placed = place_tracked(&root, None, &e).unwrap();
        assert_eq!(
            placed.path().parent().unwrap(),
            physical_root.join("exports")
        );
        let tracked = TrackedExport {
            dir: placed.path().to_str().unwrap().into(),
            notes_sha256: None,
            write_id: Some("published".into()),
            ownership: Some(placed.fill(&e).unwrap()),
        };
        assert_eq!(
            place_tracked(&root, Some(&tracked), &e).unwrap().path(),
            placed.path()
        );
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(t.0.join("elsewhere"), &alias).unwrap();
        let report = prepare_cleanup(&tracked).unwrap().run().unwrap();
        assert!(report.removed.contains(&PathBuf::from("notes.md")));
    }

    #[test]
    fn tracked_placement_ignores_replacements_and_pins_a_verified_move() {
        let t = Tmp::new();
        let e = fixture("Original");
        let root = t.0.join("exports");
        let first = place_tracked(&root, None, &e).unwrap();
        let mut tracked = TrackedExport {
            dir: first.path().to_str().unwrap().into(),
            notes_sha256: None,
            write_id: Some("published".into()),
            ownership: Some(first.fill(&e).unwrap()),
        };
        let old_path = first.path();
        let saved = t.0.join("saved");
        fs::rename(old_path, &saved).unwrap();
        fs::create_dir(old_path).unwrap();
        fs::write(old_path.join("foreign"), b"leave here").unwrap();

        let renamed = fixture("Renamed");
        let other = place_tracked(&root, Some(&tracked), &renamed).unwrap();
        assert_eq!(fs::read(old_path.join("foreign")).unwrap(), b"leave here");
        assert!(fs::read_dir(other.path()).unwrap().next().is_none());

        // A legacy record without notes is also insufficient evidence for relocation.
        let no_evidence = TrackedExport {
            dir: tracked.dir.clone(),
            notes_sha256: None,
            write_id: None,
            ownership: None,
        };
        let suffix = place_tracked(&root, Some(&no_evidence), &e).unwrap();
        assert_ne!(suffix.path(), old_path);
        assert!(old_path.join("foreign").is_file());

        fs::remove_dir_all(old_path).unwrap();
        fs::rename(saved, old_path).unwrap();
        fs::remove_file(old_path.join("notes.md")).unwrap();
        let moved = place_tracked(&root, Some(&tracked), &renamed).unwrap();
        assert_eq!(moved.path(), root.join("2026-10-30 Renamed (2)"));
        assert!(other.path().is_dir() && !old_path.exists());
        let ownership = moved.fill(&renamed).unwrap();
        let saved_root = t.0.join("moved-root");
        fs::rename(&root, &saved_root).unwrap();
        fs::create_dir_all(moved.path()).unwrap();
        assert!(moved.fill(&renamed).is_err());
        assert!(fs::read_dir(moved.path()).unwrap().next().is_none());
        let moved_path = moved.path().to_str().unwrap().to_owned();
        drop(moved);
        drop(other);
        tracked.dir = moved_path;
        tracked.ownership = Some(ownership);
        assert!(
            prepare_cleanup(&tracked)
                .unwrap()
                .run()
                .unwrap()
                .removed
                .is_empty()
        );
    }

    #[test]
    fn ownership_reexport_keeps_old_verified_files_and_removes_shots_by_digest() {
        let t = Tmp::new();
        let mut e = fixture("Re-export");
        let first = place_tracked(&t.0, None, &e).unwrap();
        let digest = sha256(&e.shots[0].data);
        let mut tracked = TrackedExport {
            dir: first.path().to_str().unwrap().into(),
            notes_sha256: None,
            write_id: Some("published".into()),
            ownership: Some(first.fill(&e).unwrap()),
        };
        e.shots.clear();
        e.docs.clear();
        e.summary = "New notes without attachments".into();
        let second = place_tracked(&t.0, Some(&tracked), &e).unwrap();
        let ownership = second.fill(&e).unwrap();
        assert_eq!(second.path(), first.path());
        let updated = fs::read_to_string(second.path().join("notes.md")).unwrap();
        assert!(!updated.contains("screenshots/") && !updated.contains("documents/"));
        drop(second);
        tracked.ownership = Some(ownership);
        let shots = first.path().join("screenshots");
        let target = t.0.join("outside");
        fs::rename(&shots, &target).unwrap();
        std::os::unix::fs::symlink(&target, &shots).unwrap();
        assert!(remove_tracked_shot(&tracked, &e.meeting_id, &digest).is_err());
        assert!(target.join("shot-01.png").is_file());
        fs::remove_file(&shots).unwrap();
        fs::rename(&target, &shots).unwrap();
        let shot = shots.join("shot-01.png");
        fs::rename(&shot, &target).unwrap();
        std::os::unix::fs::symlink(&target, &shot).unwrap();
        remove_tracked_shot(&tracked, &e.meeting_id, &digest).unwrap();
        assert!(fs::symlink_metadata(&shot).unwrap().is_symlink());
        assert!(target.is_file());
        fs::remove_file(&shot).unwrap();
        fs::rename(target, &shot).unwrap();
        remove_tracked_shot(&tracked, &e.meeting_id, &digest).unwrap();
        assert!(!shot.exists());
        let report = prepare_cleanup(&tracked).unwrap().run().unwrap();
        assert!(report.absent.contains(&"screenshots/shot-01.png".into()));
        assert!(report.removed.contains(&"documents/cv.pdf".into()));
        assert!(report.removed.contains(&"notes.md".into()));
        assert!(!first.path().join("notes (updated).md").exists());
    }

    #[test]
    fn publication_never_replaces_a_file_created_after_name_selection() {
        let t = Tmp::new();
        let directory = File::open(&t.0).unwrap();
        let name = "notes.md";
        let dest = t.0.join(name);
        assert!(entry_at(&directory, OsStr::new(name)).unwrap().is_none());
        fs::write(&dest, b"concurrent edit").unwrap();
        assert_eq!(
            write_owned_file(&directory, name.into(), b"new notes")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists,
        );
        assert_eq!(fs::read(&dest).unwrap(), b"concurrent edit");
        assert_eq!(directory_names(&directory).unwrap(), [OsString::from(name)]);

        fs::create_dir(t.0.join("source")).unwrap();
        fs::create_dir(t.0.join("destination")).unwrap();
        assert_eq!(
            rename_noreplace(&directory, OsStr::new("source"), OsStr::new("destination"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists,
        );
        assert!(t.0.join("source").is_dir() && t.0.join("destination").is_dir());
    }

    #[test]
    fn render_fixture() {
        let s = render(&fixture("Sync"));
        assert!(s.starts_with("---\ntitle: \"Sync\"\ndate: 2026-10-30\n"));
        assert!(s.contains("candidate: \"Ada\"\nlocal_only: true\nmeeting_id: \"m-7\"\n"));
        assert!(s.contains("# Sync\n\n## Summary\n\nWe shipped it.\n"));
        let mut headed = fixture("Sync");
        headed.summary = "## Summary\n\nWe shipped it.".into();
        let h = render(&headed);
        assert_eq!(h.matches("## Summary").count(), 1);
        assert!(h.contains("## Summary\n\nWe shipped it.\n"));
        assert!(s.contains("## Action items\n\n- Send CV (owner: Bo) (due: Friday) (done)\n"));
        assert!(s.contains("## Decisions\n\n- Go\n"));
        assert!(!s.contains("## Open questions") && !s.contains("Stop"));
        assert!(s.contains("![00:01:01](screenshots/shot-01.png)"));
        assert!(s.contains("- [cv.pdf](documents/cv.pdf)"));
        assert!(s.contains("[01:02:05] Ada: Hello\n"));
        assert!(!s.contains("![["));
        // An interview keeps its candidate and has no attendees, series or tags here.
        assert!(s.contains("mode: interviewer\ncandidate: \"Ada\"\n"));
        assert!(!s.contains("attendees:") && !s.contains("series:") && !s.contains("tags:"));
    }

    #[test]
    fn frontmatter_lists_attendees_series_and_tags_after_mode() {
        let mut e = fixture("Sync");
        e.mode = "general".into();
        e.candidate = None;
        e.attendees = vec!["Kiran Rao".into(), "Mo \"Q\" ]Lee".into()];
        e.series = Some("Platform Sync".into());
        e.tags = tags(&e.mode, e.series.as_deref());
        let s = render(&e);
        assert!(s.contains(
            "mode: general\nattendees:\n  - \"[[Kiran Rao]]\"\n  - \"[[Mo \\\"Q\\\" ]Lee]]\"\n\
             series: \"[[Platform Sync]]\"\ntags:\n  - \"meetingai\"\n  - \"general\"\n  - \"platform-sync\"\nmeeting_id:"
        ));
        // Each value is one double-quoted scalar that reads back to the link.
        let quoted = s.lines().find(|l| l.contains("Lee")).unwrap();
        let back: String = serde_json::from_str(quoted.trim_start_matches("  - ")).unwrap();
        assert_eq!(back, "[[Mo \"Q\" ]Lee]]");
        e.attendees.clear();
        e.series = Some(String::new());
        e.tags.clear();
        let s = render(&e);
        assert!(s.contains("mode: general\nmeeting_id:"));
    }

    #[test]
    fn tags_add_the_mode_and_a_series_slug() {
        assert_eq!(tags("team_meeting", None), ["meetingai", "team-meeting"]);
        assert_eq!(
            tags("general", Some("  Platform  Sync: Q3/Q4! ")),
            ["meetingai", "general", "platform-sync-q3-q4"]
        );
        assert_eq!(tags("general", Some("!!")), ["meetingai", "general"]);
    }

    #[test]
    fn minor_actions_follow_a_mentioned_line() {
        let mut e = fixture("Sync");
        e.items.push(Item {
            kind: "action".into(),
            text: "Book room".into(),
            owner: None,
            due: None,
            status: "open".into(),
            minor: true,
        });
        // Non-minor action listed after a minor one in input order: it must still come first.
        e.items.insert(
            0,
            Item {
                kind: "action".into(),
                text: "Ship".into(),
                owner: Some("Cy".into()),
                due: None,
                status: "open".into(),
                minor: false,
            },
        );
        let s = render(&e);
        let mentioned = s.find("\n**Mentioned**\n\n- Book room").expect("mentioned");
        let ship = s.find("- Ship (owner: Cy)").expect("ship");
        let send = s.find("- Send CV").expect("send");
        assert!(ship < send && send < mentioned);
        assert!(s.contains("## Action items\n\n- Ship (owner: Cy)\n- Send CV"));
        assert!(!s.contains("- Book room (") && s.contains("Decisions\n\n- Go\n"));
        assert_eq!(s.matches("**Mentioned**").count(), 1);
        assert!(!render(&fixture("Sync")).contains("**Mentioned**"));
    }

    #[test]
    fn safe_name_cases() {
        assert_eq!(safe_name("a/b\\c"), "a_b_c");
        assert_eq!(safe_name(".."), "Meeting");
        assert_eq!(safe_name("../etc"), "_etc");
        assert_eq!(safe_name("a\u{7}b"), "a_b");
        assert_eq!(safe_name("a<>:\"|?*b"), "a_______b");
        assert_eq!(safe_name("CON"), "CON_");
        assert_eq!(safe_name("nul.txt"), "nul.txt_");
        assert_eq!(safe_name("com1"), "com1_");
        assert_eq!(safe_name("com0"), "com0");
        assert_eq!(safe_name(".hidden"), "hidden");
        assert_eq!(safe_name("end. . "), "end");
        assert_eq!(safe_name(""), "Meeting");
        assert_eq!(safe_name("   "), "Meeting");
        let long = safe_name(&"é".repeat(100));
        assert!(long.len() <= MAX_NAME && long.chars().all(|c| c == 'é'));
    }

    #[test]
    fn put_refuses_outside() {
        let t = Tmp::new();
        assert!(put(&t.0, Path::new("../x"), b"x").is_err());
        assert!(put(&t.0, Path::new("/tmp/x"), b"x").is_err());
        assert!(put(&t.0, Path::new("ok"), b"x").is_ok());
    }

    #[test]
    fn rename_keeps_user_file_and_collision_suffix() {
        let t = Tmp::new();
        let root = t.0.join("out");
        let a = write(&root, None, &fixture("Old")).unwrap();
        assert_eq!(a, root.join("2026-10-30 Old"));
        fs::write(a.join("mine.txt"), "keep").unwrap();
        let b = write(&root, Some(&a), &fixture("New")).unwrap();
        assert_eq!(b, root.join("2026-10-30 New"));
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(b.join("mine.txt")).unwrap(), "keep");
        assert!(
            b.join("notes.md").is_file()
                && b.join("screenshots/shot-01.png").is_file()
                && b.join("documents/cv.pdf").is_file()
        );
        // our own folder is reused even without a record; another meeting's gets (2)
        assert_eq!(write(&root, None, &fixture("New")).unwrap(), b);
        let mut other = fixture("New");
        other.meeting_id = "m-8".into();
        let c = write(&root, None, &other).unwrap();
        assert_eq!(c, root.join("2026-10-30 New (2)"));
        assert_eq!(write(&root, Some(&c), &other).unwrap(), c);
        assert_eq!(write(&root, Some(&b), &fixture("New")).unwrap(), b);
        // a recorded folder that belongs to another meeting is not reused or renamed
        let d = write(&root, Some(&b), &other).unwrap();
        assert_eq!(d, c);
        assert!(b.join("notes.md").is_file());
        // nor is a symlink, or a folder outside the root
        let link = root.join("link");
        std::os::unix::fs::symlink(&b, &link).unwrap();
        let e = place(&root, Some(&link), &fixture("Linked")).unwrap();
        assert_eq!(e, root.join("2026-10-30 Linked"));
        assert!(link.exists() && b.exists());
    }

    #[test]
    fn links_are_encoded_and_escaped() {
        let mut e = fixture("Links");
        e.docs = ["C# CV (final) [v2].pdf", "C# CV (final) [v2].pdf"]
            .map(|n| Doc {
                name: n.into(),
                data: vec![],
            })
            .into();
        let s = render(&e);
        assert!(s.contains(
            "- [C# CV (final) \\[v2\\].pdf](documents/C%23%20CV%20%28final%29%20%5Bv2%5D.pdf)\n"
        ));
        assert!(s.contains("(documents/C%23%20CV%20%28final%29%20%5Bv2%5D%20%282%29.pdf)"));
    }

    #[test]
    fn collisions_keep_previous_and_symlinks_are_not_followed() {
        let t = Tmp::new();
        let f = write(&t.0, None, &fixture("Safe")).unwrap();
        // A directory in the way gets a numbered alternative.
        let mut bad = fixture("Safe");
        bad.shots.push(Shot {
            automatic: false,
            taken_at: 1.0,
            question: String::new(),
            mime: "image/png".into(),
            data: vec![9],
        });
        fs::create_dir_all(f.join("screenshots/shot-02.png/x")).unwrap();
        fill_tracked(&f, &bad, None).unwrap();
        assert!(f.join("screenshots/shot-02-1.png").is_file());
        assert!(f.join("screenshots/shot-01.png").is_file());
        assert_eq!(
            fs::read_dir(f.join("screenshots"))
                .unwrap()
                .filter(|e| e
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp"))
                .count(),
            0
        );
        fs::remove_dir_all(f.join("screenshots/shot-02.png")).unwrap();
        // a symlink at the destination is unlinked, its target untouched
        let target = t.0.join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep"), "k").unwrap();
        fs::remove_dir_all(f.join("screenshots")).unwrap();
        std::os::unix::fs::symlink(&target, f.join("screenshots")).unwrap();
        fill_tracked(&f, &bad, None).unwrap();
        assert!(target.join("keep").is_file() && f.join("screenshots/shot-02.png").is_file());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
        // A planted symlink at a file name is preserved and gets a numbered alternative.
        fs::remove_file(f.join("screenshots/shot-01.png")).unwrap();
        std::os::unix::fs::symlink(target.join("keep"), f.join("screenshots/shot-01.png")).unwrap();
        std::os::unix::fs::symlink(&target, f.join(".notes.md.tmp")).unwrap();
        fill_tracked(&f, &bad, None).unwrap();
        assert_eq!(fs::read_to_string(target.join("keep")).unwrap(), "k");
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
        assert!(
            fs::symlink_metadata(f.join("screenshots/shot-01.png"))
                .unwrap()
                .is_symlink()
        );
        assert!(f.join("screenshots/shot-01-1.png").is_file());
    }

    #[test]
    fn modes_and_no_wiki_embeds() {
        let t = Tmp::new();
        let root = t.0.join("out");
        let f = write(&root, None, &fixture("Modes")).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        for d in [
            root.clone(),
            f.clone(),
            f.join("screenshots"),
            f.join("documents"),
        ] {
            assert_eq!(mode(&d), 0o700, "{d:?}");
        }
        for p in [
            f.join("notes.md"),
            f.join("screenshots/shot-01.png"),
            f.join("documents/cv.pdf"),
        ] {
            assert_eq!(mode(&p), 0o600, "{p:?}");
        }
        assert!(
            !fs::read_to_string(f.join("notes.md"))
                .unwrap()
                .contains("![[")
        );
    }

    #[test]
    fn duplicate_doc_names_and_stale_dirs() {
        let docs = ["cv.pdf", "cv.pdf", "cv.pdf", "notes"].map(|n| Doc {
            name: n.into(),
            data: vec![],
        });
        assert_eq!(
            doc_names(&docs),
            ["cv.pdf", "cv (2).pdf", "cv (3).pdf", "notes"]
        );
        let t = Tmp::new();
        let first = write(&t.0, None, &fixture("Sync")).unwrap();
        assert!(first.join("screenshots").is_dir() && first.join("documents").is_dir());
        let mut bare = fixture("Sync");
        bare.shots.clear();
        bare.docs.clear();
        // Owned screenshots are removed; other files in their folder still stay.
        fs::remove_file(first.join("documents/cv.pdf")).unwrap();
        let again = write(&t.0, Some(&first), &bare).unwrap();
        assert_eq!(again, first);
        assert!(!again.join("screenshots/shot-01.png").exists());
        assert!(!again.join("documents").exists());
    }

    #[test]
    fn edited_notes_survive_beside_updated_notes() {
        let t = Tmp::new();
        let f = place(&t.0, None, &fixture("Sync")).unwrap();
        let first = fill_tracked(&f, &fixture("Sync"), None).unwrap();
        assert_eq!(first, sha(&fs::read(f.join("notes.md")).unwrap()));
        // unchanged since our write: replaced in place
        let mut later = fixture("Sync");
        later.summary = "Second pass.".into();
        let second = fill_tracked(&f, &later, Some(&first)).unwrap();
        assert!(
            fs::read_to_string(f.join("notes.md"))
                .unwrap()
                .contains("Second pass.")
        );
        assert!(!f.join("notes (updated).md").exists());
        assert_eq!(second, sha(&fs::read(f.join("notes.md")).unwrap()));
        // edited by the user: left alone, the new notes go beside it
        fs::write(f.join("notes.md"), "my edit").unwrap();
        later.summary = "Third pass.".into();
        let third = fill_tracked(&f, &later, Some(&second)).unwrap();
        assert_eq!(fs::read_to_string(f.join("notes.md")).unwrap(), "my edit");
        let updated = fs::read(f.join("notes (updated).md")).unwrap();
        assert!(String::from_utf8_lossy(&updated).contains("Third pass."));
        assert_eq!(third, sha(&updated));
        // the updated file edited too: kept, and the next notes take a new name
        fs::write(f.join("notes (updated).md"), "my second edit").unwrap();
        later.summary = "Fourth pass.".into();
        fill_tracked(&f, &later, Some(&third)).unwrap();
        assert_eq!(
            fs::read_to_string(f.join("notes (updated).md")).unwrap(),
            "my second edit"
        );
        assert!(
            fs::read_to_string(f.join("notes (updated 2).md"))
                .unwrap()
                .contains("Fourth pass.")
        );
        // no stored hash (an export from before hashes were kept): never overwritten
        let g = place(&t.0, None, &fixture("Legacy")).unwrap();
        fs::write(g.join("notes.md"), "old export").unwrap();
        fill_tracked(&g, &fixture("Legacy"), None).unwrap();
        assert_eq!(
            fs::read_to_string(g.join("notes.md")).unwrap(),
            "old export"
        );
        assert!(g.join("notes (updated).md").is_file());
    }

    #[test]
    fn user_files_in_export_folders_survive() {
        let t = Tmp::new();
        let f = write(&t.0, None, &fixture("Sync")).unwrap();
        fs::write(f.join("screenshots/mine.png"), "mine").unwrap();
        fs::write(f.join("documents/extra.txt"), "extra").unwrap();
        let mut bare = fixture("Sync");
        bare.shots.clear();
        bare.docs.clear();
        write(&t.0, Some(&f), &bare).unwrap();
        write(&t.0, Some(&f), &fixture("Sync")).unwrap();
        assert_eq!(
            fs::read_to_string(f.join("screenshots/mine.png")).unwrap(),
            "mine"
        );
        assert_eq!(
            fs::read_to_string(f.join("documents/extra.txt")).unwrap(),
            "extra"
        );
        assert_eq!(
            fs::read(f.join("screenshots/shot-01.png")).unwrap(),
            [1, 2, 3]
        );
    }
    #[test]
    fn automatic_files_are_named_and_only_owned_stale_files_are_removed() {
        let t = Tmp::new();
        let mut e = fixture("Auto");
        e.shots.push(Shot {
            automatic: true,
            taken_at: 70.0,
            question: "[auto]".into(),
            mime: "image/png".into(),
            data: vec![4, 5],
        });
        let f = write(&t.0, None, &e).unwrap();
        assert!(f.join("screenshots/auto-01.png").is_file());
        assert!(
            fs::read_to_string(f.join("notes.md"))
                .unwrap()
                .contains("screenshots/auto-01.png")
        );
        fs::write(f.join("screenshots/auto-99.png"), "user").unwrap();
        e.shots.pop();
        fill_tracked(&f, &e, None).unwrap();
        assert!(!f.join("screenshots/auto-01.png").exists());
        assert_eq!(
            fs::read(f.join("screenshots/auto-99.png")).unwrap(),
            b"user"
        );
        fs::write(f.join("screenshots/auto-01.png"), "also user").unwrap();
        e.shots.push(Shot {
            automatic: true,
            taken_at: 70.0,
            question: "[auto]".into(),
            mime: "image/png".into(),
            data: vec![9],
        });
        fill_tracked(&f, &e, None).unwrap();
        assert_eq!(
            fs::read(f.join("screenshots/auto-01.png")).unwrap(),
            b"also user"
        );
        assert_eq!(fs::read(f.join("screenshots/auto-01-1.png")).unwrap(), [9]);
    }

    #[test]
    fn screenshot_ownership_survives_edits_missing_rows_and_partial_exports() {
        let t = Tmp::new();
        let folder = t.0.join("meeting");
        fs::create_dir(&folder).unwrap();
        let shot = |automatic, data: &[u8]| Shot {
            automatic,
            taken_at: 1.0,
            question: String::new(),
            mime: "image/png".into(),
            data: data.to_vec(),
        };
        let shots = [shot(false, b"manual"), shot(true, b"auto")];
        sync_shots(&folder, &shots).unwrap();
        assert_eq!(
            fs::read_to_string(folder.join("screenshots/.owned-files"))
                .unwrap()
                .lines()
                .count(),
            2
        );
        fs::write(folder.join("screenshots/auto-01.png"), "user edit").unwrap();
        let names = sync_shots(&folder, &shots).unwrap();
        assert_eq!(names, ["shot-01.png", "auto-01-1.png"]);
        fs::remove_file(folder.join("screenshots/.owned-files")).unwrap();
        let names = sync_shots(&folder, &shots).unwrap();
        assert_eq!(names, ["shot-01.png", "auto-01-1.png"]);
        assert_eq!(
            fs::read(folder.join("screenshots/auto-01.png")).unwrap(),
            b"user edit"
        );
        sync_shots(&folder, &[]).unwrap();
        assert!(!folder.join("screenshots/shot-01.png").exists());
        assert!(!folder.join("screenshots/auto-01-1.png").exists());
        assert_eq!(
            fs::read(folder.join("screenshots/auto-01.png")).unwrap(),
            b"user edit"
        );
        fs::create_dir(folder.join("screenshots/auto-01-1.png")).unwrap();
        fs::write(folder.join("screenshots/auto-99.png"), "user").unwrap();
        let names = sync_shots(&folder, &[shot(true, b"new")]).unwrap();
        assert_eq!(names, ["auto-01-2.png"]);
        assert!(folder.join("screenshots/auto-01-1.png").is_dir());
        assert_eq!(
            fs::read(folder.join("screenshots/auto-99.png")).unwrap(),
            b"user"
        );
        let two = [shot(true, b"first"), shot(true, b"second")];
        fs::create_dir(folder.join("screenshots/auto-02.png")).unwrap();
        let names = sync_shots(&folder, &two).unwrap();
        assert_eq!(names, ["auto-01-2.png", "auto-02-1.png"]);
        assert!(folder.join("screenshots/auto-02.png").is_dir());
    }

    #[test]
    fn screenshot_name_search_is_bounded() {
        let t = Tmp::new();
        let dir = t.0.join("screenshots");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("auto-01.png"), b"user").unwrap();
        for suffix in 1..1000 {
            fs::write(dir.join(format!("auto-01-{suffix}.png")), b"user").unwrap();
        }
        let error = sync_shots(
            &t.0,
            &[Shot {
                automatic: true,
                taken_at: 0.0,
                question: String::new(),
                mime: "image/png".into(),
                data: b"capture".to_vec(),
            }],
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn an_unreadable_folder_is_an_error_not_an_endless_search() {
        use std::os::unix::fs::PermissionsExt;
        let t = Tmp::new();
        let dir = t.0.join("screenshots");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("auto-01.png"), b"user").unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o600)).unwrap();
        // root ignores the mode, so there is nothing to test.
        let denied = fs::symlink_metadata(dir.join("auto-01.png")).is_err();
        let result = sync_shots(
            &t.0,
            &[Shot {
                automatic: true,
                taken_at: 0.0,
                question: String::new(),
                mime: "image/png".into(),
                data: b"capture".to_vec(),
            }],
        );
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        if denied {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
    }

    #[test]
    fn remove_shot_takes_only_the_apps_own_file() {
        use std::os::unix::fs::symlink;
        let t = Tmp::new();
        remove_shot(&t.0, b"image").unwrap();
        let dir = t.0.join("screenshots");
        fs::create_dir(&dir).unwrap();
        let hash = sha256(b"image");
        let manifest = format!(
            "{hash}  auto-01.png\n{hash}  changed.png\n{hash}  link.png\n{hash}  nested.png\n"
        );
        fs::write(dir.join(".owned-files"), manifest).unwrap();
        fs::write(dir.join("auto-01.png"), b"image").unwrap();
        fs::write(dir.join("keep-for-legal.png"), b"image").unwrap();
        fs::write(dir.join("changed.png"), b"changed").unwrap();
        fs::write(t.0.join("target"), b"image").unwrap();
        symlink(t.0.join("target"), dir.join("link.png")).unwrap();
        fs::create_dir(dir.join("nested.png")).unwrap();
        remove_shot(&t.0, b"image").unwrap();
        assert!(!dir.join("auto-01.png").exists());
        assert!(dir.join("keep-for-legal.png").exists());
        assert_eq!(fs::read(dir.join("changed.png")).unwrap(), b"changed");
        assert!(fs::symlink_metadata(dir.join("link.png")).is_ok());
        assert!(dir.join("nested.png").is_dir());
        assert!(t.0.join("target").exists());
        // An export from before the manifest: only the app's names can be ours.
        fs::remove_file(dir.join(".owned-files")).unwrap();
        fs::write(dir.join("shot-02.png"), b"image").unwrap();
        fs::write(dir.join("shot-of-mine.png"), b"image").unwrap();
        remove_shot(&t.0, b"image").unwrap();
        assert!(!dir.join("shot-02.png").exists());
        assert!(dir.join("shot-of-mine.png").exists());
        assert!(dir.join("keep-for-legal.png").exists());
    }
}
