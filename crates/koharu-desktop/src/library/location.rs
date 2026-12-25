//! One projects folder: the `.khr` files in it and in the folders under it, the
//! tags the user gave both, and the folders' glossaries. A folder or project
//! goes by its path there, with `/` between its parts on every platform and
//! without a project's extension.

use std::{
    collections::BTreeMap,
    io::{self, ErrorKind, Write as _},
    iter,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use fs_err::{File, OpenOptions};
use ignore::{DirEntry, Walk, WalkBuilder};
use koharu_pipeline::{Glossary, Term};
use koharu_scene::{EXTENSION, Error, Meta, Session};
use parking_lot::Mutex;
use sanitize_filename::OptionsForCheck;
use serde::{Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

use super::{EntryKind, LibraryEntry, Moved};

/// The file at a location's root that holds its tags.
const TAGS: &str = "tags.json";

/// The file in a folder that holds its glossary, so it goes wherever the folder
/// does, in Koharu or outside it, as Komga and Mylar keep a `series.json` in a
/// series' folder.
const GLOSSARY: &str = "koharu-glossary.json";

/// The folder at a location's root that a move from another drive copies into,
/// which is hidden, so nothing in it is ever listed. One left by a move the
/// app closed on goes when the next begins.
const STAGING: &str = ".koharu-moving";

/// What follows a project file's name in each file a project may have: its
/// own, and the journals SQLite leaves beside it, `koharu-scene`'s `JOURNALS`.
const FILES: [&str; 3] = ["", "-wal", "-journal"];

/// The tags file: each folder's and project's tags, by its name.
type Tags = BTreeMap<EntryKind, BTreeMap<String, Vec<String>>>;

/// A file as it was when a move copied it: its length, and when it changed.
type Stamp = (u64, SystemTime);

/// A file a move copied, and where it goes; with no stamp, one that wasn't
/// there to copy.
struct Copied {
    source: PathBuf,
    target: PathBuf,
    stamp: Option<Stamp>,
}

/// A folder or project a walk came by.
struct Found {
    kind: EntryKind,
    name: String,
    changed: Option<SystemTime>,
}

/// A folder a walk is in: where it is in what was found, and what's under it.
struct Walking {
    found: usize,
    projects: bool,
    others: bool,
}

pub struct Location {
    pub root: PathBuf,
    /// Held while the folder and its tags are read or changed together, so
    /// no two changes cross.
    changing: Mutex<()>,
}

impl Location {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            changing: Mutex::new(()),
        }
    }

    /// The folders in name order, numbers by value, then the projects, the
    /// last changed first; two changed at once in name order.
    pub fn list(&self) -> Result<Vec<LibraryEntry>> {
        let _changing = self.changing.lock();
        let mut tags = self.tags()?;
        let entries = self.sorted()?.into_iter().map(|(kind, name)| LibraryEntry {
            tags: tags
                .get_mut(&kind)
                .and_then(|tags| tags.remove(&name))
                .unwrap_or_default(),
            kind,
            name,
        });
        Ok(entries.collect())
    }

    /// Creates the project `title` in `folder`, or at the root when that's
    /// empty, holding `meta`, and answers its name.
    pub fn create(&self, folder: &str, title: &str, meta: Meta) -> Result<(String, Session)> {
        let _changing = self.changing.lock();
        let name = join(folder, title)?;
        let path = self.path(EntryKind::Project, &name)?;
        if path.exists() {
            bail!("a project named {name:?} already exists");
        }
        let session = long(&path)
            .and_then(|path| Ok(Session::create(path, meta)?))
            .with_context(|| format!("failed to create {}", path.display()))?;
        Ok((name, session))
    }

    pub fn create_folder(&self, folder: &str, title: &str) -> Result<()> {
        let _changing = self.changing.lock();
        let name = join(folder, title)?;
        let path = self.path(EntryKind::Folder, &name)?;
        if path.exists() {
            bail!("a folder named {name:?} already exists");
        }
        Ok(fs_err::create_dir(path)?)
    }

    /// The project `title`, whichever folder the user filed it in: the one at
    /// the root, or else the last changed.
    pub fn find(&self, title: &str) -> Result<Option<String>> {
        if self.path(EntryKind::Project, title)?.try_exists()? {
            return Ok(Some(title.to_owned()));
        }
        let _changing = self.changing.lock();
        let found = self
            .sorted()?
            .into_iter()
            .find(|(kind, name)| *kind == EntryKind::Project && super::title(name) == title);
        Ok(found.map(|(_, name)| name))
    }

    /// The name of the project file at `path`, if it's here.
    pub fn name(&self, path: &Path) -> Option<String> {
        let root = fs_err::canonicalize(&self.root).ok()?;
        name(EntryKind::Project, path.strip_prefix(root).ok()?)
    }

    /// Moves a project, or a folder with everything in it, of this location
    /// into `folder` as `title`, its tags with it, and answers its new name.
    /// It replaces nothing, and one that fails leaves everything as it was.
    pub fn rename(&self, kind: EntryKind, name: &str, folder: &str, title: &str) -> Result<String> {
        let _changing = self.changing.lock();
        let to = join(folder, title)?;
        let (source, target) = (self.path(kind, name)?, self.path(kind, &to)?);
        ensure!(
            !fs_err::canonicalize(self.folder(folder)?)?
                .starts_with(fs_err::canonicalize(&source)?),
            "{name:?} can't move into itself"
        );
        for file in files(kind) {
            // A journal with no project stops it too, since SQLite would
            // replay it into this one.
            let taken = beside(&target, file);
            ensure!(
                taken.symlink_metadata().is_err() || same(&taken, &beside(&source, file)),
                "{} already exists",
                taken.display()
            );
        }
        let before = self.tags()?;
        let mut tags = before.clone();
        let moved = take(&mut tags, kind, name);
        give(&mut tags, kind, &to, moved);
        self.release(kind, name)?;
        relocate(&source, &target, kind)?;
        if let Err(error) = self.save(&before, &tags) {
            relocate(&target, &source, kind)?;
            return Err(error);
        }
        Ok(to)
    }

    /// Moves a project or folder of `from`, another location, into `folder`
    /// here as `title`, its tags with it. Within a drive that's a rename, as
    /// in one location, and across drives a copy.
    pub fn adopt(
        &self,
        from: &Self,
        kind: EntryKind,
        name: &str,
        folder: &str,
        title: &str,
    ) -> Result<Moved> {
        {
            let _changing = self.with(from);
            let to = join(folder, title)?;
            let (source, target) = (from.path(kind, name)?, self.free(kind, folder, &to)?);
            from.release(kind, name)?;
            let (before, old) = (self.tags()?, from.tags()?);
            let (mut tags, mut left) = (before.clone(), old.clone());
            give(&mut tags, kind, &to, take(&mut left, kind, name));
            match relocate(&source, &target, kind) {
                Ok(()) => {
                    if let Err(error) = self.save(&before, &tags) {
                        relocate(&target, &source, kind)?;
                        return Err(error);
                    }
                    let kept = from.save(&old, &left).err();
                    return Ok(Moved {
                        name: to,
                        kept: kept.map(|error| format!("{error:#}")),
                    });
                }
                Err(error) if error.kind() == ErrorKind::CrossesDevices => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.copy_in(from, kind, name, folder, title)
    }

    /// Moves as `adopt` does to another drive: copies the projects, and the
    /// folders that lead to them with their glossaries, aside; renames the copy
    /// into place once it's whole and the originals are still as they were; and
    /// only then deletes them, as `delete` does. Neither location is held while
    /// it copies, which can take minutes.
    fn copy_in(
        &self,
        from: &Self,
        kind: EntryKind,
        name: &str,
        folder: &str,
        title: &str,
    ) -> Result<Moved> {
        let staging = Self::new(self.root.join(STAGING));
        let clean = || match fs_err::remove_dir_all(&staging.root) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
        clean()?;
        let moved = (|| {
            fs_err::create_dir(&staging.root)?;
            let entries = from.within(kind, name)?;
            let to = join(folder, title)?;
            let mut copied = Vec::new();
            for (kind, entry) in &entries {
                let source = from.path(*kind, entry)?;
                let rest = &entry[name.len()..];
                let copy = staging.path(*kind, &format!("{title}{rest}"))?;
                let target = self.path(*kind, &format!("{to}{rest}"))?;
                let files = |path: &Path| match kind {
                    EntryKind::Folder => vec![path.join(GLOSSARY)],
                    EntryKind::Project => FILES.map(|file| beside(path, file)).to_vec(),
                };
                if *kind == EntryKind::Folder {
                    fs_err::create_dir(&copy)?;
                }
                for ((source, copy), target) in
                    iter::zip(files(&source), files(&copy)).zip(files(&target))
                {
                    let stamp = match source.try_exists()? {
                        true => Some(copy_file(&source, &copy)?),
                        false => None,
                    };
                    copied.push(Copied {
                        source,
                        target,
                        stamp,
                    });
                }
            }

            let _changing = self.with(from);
            let target = self.free(kind, folder, &to)?;
            from.release(kind, name)?;
            let unchanged = copied
                .iter()
                .all(|copied| stamp(&copied.source).ok() == copied.stamp);
            ensure!(
                unchanged && from.within(kind, name)? == entries,
                "{name:?} changed while it was copied, so it stays where it is"
            );
            let (before, old) = (self.tags()?, from.tags()?);
            let (mut tags, mut left) = (before.clone(), old.clone());
            give(&mut tags, kind, &to, take(&mut left.clone(), kind, name));
            let copy = staging.path(kind, title)?;
            relocate(&copy, &target, kind)?;
            let whole = holds(&copied);
            if let Err(error) = whole.and_then(|()| self.save(&before, &tags)) {
                relocate(&target, &copy, kind)?;
                return Err(error);
            }
            // The new names reach the disk before the old files go; Windows,
            // which opens no folder as a file, logs them itself.
            if let Some(folder) = target.parent() {
                let _ = File::open(folder).and_then(|folder| folder.sync_all());
            }
            let deleted = from.remove(entries, &mut left).and(from.save(&old, &left));
            Ok(Moved {
                name: to,
                kept: deleted.err().map(|error| format!("{error:#}")),
            })
        })();
        if let Err(error) = clean() {
            tracing::warn!("a move's copy stays: {error:#}");
        }
        moved
    }

    /// Holds both locations, always the same one first, so two moves between
    /// them never wait on each other.
    fn with<'a>(&'a self, other: &'a Self) -> impl Sized + 'a {
        let mut both = [self, other];
        both.sort_by(|a, b| a.root.cmp(&b.root));
        both.map(|location| location.changing.lock())
    }

    /// Deletes a project, or a folder with the projects in it. A file that
    /// isn't a project stays, with the folders it's in, and fails it.
    pub fn delete(&self, kind: EntryKind, name: &str) -> Result<()> {
        let _changing = self.changing.lock();
        let before = self.tags()?;
        let mut tags = before.clone();
        self.release(kind, name)?;
        let deleted = self.remove(self.within(kind, name)?, &mut tags);
        // What went before a failure takes its tags with it all the same.
        self.save(&before, &tags)?;
        deleted
    }

    /// Deletes what `within` listed and nothing else: the projects, and each
    /// folder that leaves empty but for its glossary, which goes with it. Takes
    /// the tags of what went out of `tags`.
    fn remove(&self, entries: Vec<(EntryKind, String)>, tags: &mut Tags) -> Result<()> {
        let mut kept = None;
        // What's in a folder comes after it, so the folder itself goes last.
        for (kind, name) in entries.into_iter().rev() {
            let path = self.path(kind, &name)?;
            match kind {
                EntryKind::Project => {
                    released(&path)?;
                    Session::remove(&path)
                        .with_context(|| format!("failed to delete {}", path.display()))?;
                }
                EntryKind::Folder => {
                    let mut files = fs_err::read_dir(&path)?;
                    if files.any(|file| file.map_or(true, |file| file.file_name() != GLOSSARY)) {
                        kept = Some(path);
                        continue;
                    }
                    remove_if_there(&path.join(GLOSSARY))?;
                    fs_err::remove_dir(&path)?;
                }
            }
            take(tags, kind, &name);
        }
        // Every folder around one that stays does too.
        if let Some(path) = kept {
            let mut kept = WalkBuilder::new(&path).standard_filters(false).build();
            let kept = kept
                .find_map(|entry| {
                    (entry.ok()).filter(|entry| !is_folder(entry) && entry.file_name() != GLOSSARY)
                })
                .map_or(path, DirEntry::into_path);
            bail!(
                "{} isn't a project, so it stays, with its folder",
                kept.display()
            );
        }
        Ok(())
    }

    /// Fails if a session, here or in another Koharu, holds the project, or
    /// one in the folder, so none is moved or deleted from under it.
    fn release(&self, kind: EntryKind, name: &str) -> Result<()> {
        for (kind, name) in self.within(kind, name)? {
            if kind == EntryKind::Project {
                released(&self.path(kind, &name)?)?;
            }
        }
        Ok(())
    }

    /// Gives a folder or project `given` in place of its tags.
    pub fn set_tags(&self, kind: EntryKind, name: &str, given: Vec<String>) -> Result<()> {
        let _changing = self.changing.lock();
        let path = self.path(kind, name)?;
        ensure!(path.try_exists()?, "{} doesn't exist", path.display());
        let before = self.tags()?;
        let mut tags = before.clone();
        let named = tags.entry(kind).or_default();
        if given.is_empty() {
            named.remove(name);
        } else {
            named.insert(name.to_owned(), given);
        }
        self.save(&before, &tags)
    }

    /// The glossary in the folder `name` itself, empty when it has none. A
    /// project opens with it, so it doesn't wait for a slow listing to end.
    pub fn glossary(&self, name: &str) -> Result<Glossary> {
        read(&self.path(EntryKind::Folder, name)?.join(GLOSSARY))
    }

    /// Whether the folder `name` has a glossary of its own, readable or not.
    pub fn has_glossary(&self, name: &str) -> Result<bool> {
        let path = self.path(EntryKind::Folder, name)?;
        Ok(path.join(GLOSSARY).try_exists()?)
    }

    /// Keeps `glossary`, trimmed, in the folder `name` in place of the one it
    /// has; an empty one leaves it with none.
    pub fn set_glossary(&self, name: &str, glossary: &Glossary) -> Result<()> {
        let _changing = self.changing.lock();
        let folder = self.path(EntryKind::Folder, name)?;
        ensure!(folder.is_dir(), "{} isn't there", folder.display());
        let terms = glossary.terms.iter().map(|term| Term {
            source: term.source.trim().to_owned(),
            target: term.target.trim().to_owned(),
        });
        let glossary = Glossary {
            terms: terms
                .filter(|term| !(term.source.is_empty() && term.target.is_empty()))
                .collect(),
            notes: glossary.notes.trim().to_owned(),
        };
        let path = folder.join(GLOSSARY);
        if glossary == Glossary::default() {
            return Ok(remove_if_there(&path)?);
        }
        write(&path, &glossary)
    }

    /// The project files in the folder `name`, however deep.
    pub fn projects(&self, name: &str) -> Result<Vec<PathBuf>> {
        let within = self.within(EntryKind::Folder, name)?.into_iter();
        within
            .filter(|(kind, _)| *kind == EntryKind::Project)
            .map(|(kind, name)| self.path(kind, &name))
            .collect()
    }

    /// Where a folder or project is, for a name whose every part is a file
    /// name on every platform, with no link on the way out of the library.
    pub fn path(&self, kind: EntryKind, name: &str) -> Result<PathBuf> {
        ensure!(
            kind == EntryKind::Project || !name.eq_ignore_ascii_case(TAGS),
            "{name:?} is the file that holds the tags"
        );
        ensure!(
            kind == EntryKind::Project || !super::title(name).eq_ignore_ascii_case(GLOSSARY),
            "{name:?} is the file that holds a glossary"
        );
        let mut path = self.root.clone();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            check(part)?;
            path.push(match kind {
                EntryKind::Project if parts.peek().is_none() => format!("{part}.{EXTENSION}"),
                _ => part.to_owned(),
            });
            ensure!(!path.is_symlink(), "{} is a link", path.display());
        }
        Ok(path)
    }

    /// Where the folder `name` is, or the root when that's empty.
    pub fn folder(&self, name: &str) -> Result<PathBuf> {
        match name {
            "" => Ok(self.root.clone()),
            name => self.path(EntryKind::Folder, name),
        }
    }

    /// Where `to`, in `folder`, goes, with nothing there yet.
    fn free(&self, kind: EntryKind, folder: &str, to: &str) -> Result<PathBuf> {
        let folder = self.folder(folder)?;
        ensure!(folder.is_dir(), "{} isn't there", folder.display());
        let target = self.path(kind, to)?;
        for file in files(kind) {
            let taken = beside(&target, file);
            ensure!(
                taken.symlink_metadata().is_err(),
                "{} already exists",
                taken.display()
            );
        }
        Ok(target)
    }

    /// The project itself, or the folder and what's in it, in the walk's
    /// order.
    fn within(&self, kind: EntryKind, name: &str) -> Result<Vec<(EntryKind, String)>> {
        let mut within = vec![(kind, name.to_owned())];
        if kind == EntryKind::Folder {
            let found = self.walk(&self.path(kind, name)?)?;
            within.extend(found.into_iter().map(|found| (found.kind, found.name)));
        }
        Ok(within)
    }

    /// Every folder and project here, in `list`'s order.
    fn sorted(&self) -> Result<Vec<(EntryKind, String)>> {
        let mut found = self.walk(&self.root)?;
        found.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then_with(|| b.changed.cmp(&a.changed))
                .then_with(|| alphanumeric_sort::compare_str(&a.name, &b.name))
        });
        let found = found.into_iter().map(|found| (found.kind, found.name));
        Ok(found.collect())
    }

    /// The projects under the folder at `path`, and the folders that lead to
    /// one or hold no file but glossaries, as a new one does, each before
    /// what's in it. Any other folder isn't Koharu's, as a location can be a
    /// folder of anything. What's hidden is left out, and a link is a file
    /// that's no project, so nothing outside is reached.
    fn walk(&self, path: &Path) -> Result<Vec<Found>> {
        // Says why a location can't be read, which the walk would pass over.
        fs_err::read_dir(path)?;
        let entries: Walk = WalkBuilder::new(path)
            .standard_filters(false)
            .hidden(true)
            .build();
        let mut found = Vec::new();
        let mut open: Vec<Walking> = Vec::new();
        for entry in entries.flatten() {
            leave(&mut open, &mut found, entry.depth());
            if is_folder(&entry) {
                open.push(Walking {
                    found: found.len(),
                    projects: false,
                    others: false,
                });
                if entry.depth() > 0
                    && let Some(name) = self.entry(EntryKind::Folder, &entry)
                {
                    found.push(Found {
                        kind: EntryKind::Folder,
                        name,
                        changed: None,
                    });
                }
                continue;
            }
            if entry.file_name() == GLOSSARY {
                continue;
            }
            let Some(folder) = open.last_mut() else {
                continue;
            };
            let project = entry.file_type().is_some_and(|kind| kind.is_file())
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION));
            match self.entry(EntryKind::Project, &entry).filter(|_| project) {
                Some(name) => {
                    folder.projects = true;
                    found.push(Found {
                        kind: EntryKind::Project,
                        name,
                        changed: entry.metadata().ok().and_then(|data| data.modified().ok()),
                    });
                }
                None => folder.others = true,
            }
        }
        leave(&mut open, &mut found, 1);
        Ok(found)
    }

    /// The name of what `entry` is, if one can hold it.
    fn entry(&self, kind: EntryKind, entry: &DirEntry) -> Option<String> {
        name(kind, entry.path().strip_prefix(&self.root).ok()?)
    }

    fn tags(&self) -> Result<Tags> {
        read(&self.root.join(TAGS))
    }

    /// Replaces the tags file, if `after` differs.
    fn save(&self, before: &Tags, after: &Tags) -> Result<()> {
        if before == after {
            return Ok(());
        }
        write(&self.root.join(TAGS), after)
    }
}

/// What the JSON file at `path` holds; nothing when it isn't there.
fn read<T: Default + DeserializeOwned>(path: &Path) -> Result<T> {
    let text = match fs_err::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(T::default()),
        read => read?,
    };
    serde_json::from_slice(&text).with_context(|| format!("{} isn't valid", path.display()))
}

/// Replaces the file at `path` atomically with `value` as JSON.
fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let write = || -> Result<()> {
        let path = long(path)?;
        let mut file = NamedTempFile::new_in(path.parent().context("a file is in a folder")?)?;
        file.write_all(&serde_json::to_vec_pretty(value)?)?;
        file.as_file().sync_all()?;
        file.persist(&path)?;
        Ok(())
    };
    write().with_context(|| format!("failed to write {}", path.display()))
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs_err::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// Fails unless everything a move copied is in place whole: a move of another
/// Koharu's into this location empties the folder this one copies into.
fn holds(copied: &[Copied]) -> Result<()> {
    for Copied { target, stamp, .. } in copied {
        if let Some((length, _)) = stamp {
            ensure!(
                fs_err::metadata(target)?.len() == *length,
                "{} wasn't copied whole",
                target.display()
            );
        }
    }
    Ok(())
}

/// Ends the walk's folders down to `depth`, dropping what was found in one that
/// holds files but no project.
fn leave(open: &mut Vec<Walking>, found: &mut Vec<Found>, depth: usize) {
    while open.len() > depth
        && let Some(folder) = open.pop()
    {
        if folder.others && !folder.projects {
            found.truncate(folder.found);
        }
        if let Some(parent) = open.last_mut() {
            parent.projects |= folder.projects;
            parent.others |= folder.others;
        }
    }
}

fn is_folder(entry: &DirEntry) -> bool {
    entry.file_type().is_some_and(|kind| kind.is_dir())
}

/// The files a move takes, by what follows the name.
fn files(kind: EntryKind) -> &'static [&'static str] {
    match kind {
        EntryKind::Folder => &FILES[..1],
        EntryKind::Project => &FILES,
    }
}

/// Fails if a session holds the project at `path`, here or in another Koharu.
fn released(path: &Path) -> Result<()> {
    Session::ensure_free(long(path)?).map_err(|error| explain(error, path))
}

/// Why the project at `path` wouldn't open.
pub fn explain(error: Error, path: &Path) -> anyhow::Error {
    match error {
        Error::ProjectLocked(_) => {
            anyhow!(
                "{} is open in another Koharu; close it there first",
                path.display()
            )
        }
        error => anyhow::Error::new(error).context(format!("failed to open {}", path.display())),
    }
}

/// Copies `source` to `copy`, whole and on the disk before it answers, with
/// when it last changed, and says what it copied.
fn copy_file(source: &Path, copy: &Path) -> Result<Stamp> {
    let (length, changed) = stamp(source)?;
    let copied = fs_err::copy(source, copy)?;
    let file = OpenOptions::new().write(true).open(copy)?;
    file.file().set_modified(changed)?;
    file.sync_all()?;
    ensure!(
        copied == length && file.metadata()?.len() == length,
        "{} wasn't copied whole",
        source.display()
    );
    Ok((length, changed))
}

fn stamp(path: &Path) -> io::Result<Stamp> {
    let data = fs_err::metadata(path)?;
    Ok((data.len(), data.modified()?))
}

/// The name of `title` in `folder`, or at the root when that's empty.
fn join(folder: &str, title: &str) -> Result<String> {
    // A `/` in a title would file it in another folder.
    check(title)?;
    Ok(match folder {
        "" => title.to_owned(),
        folder => format!("{folder}/{title}"),
    })
}

/// Fails for what isn't a file name on every platform.
fn check(part: &str) -> Result<()> {
    ensure!(!part.trim().is_empty(), "a name can't be empty");
    let options = OptionsForCheck {
        windows: true,
        truncate: true,
    };
    ensure!(
        sanitize_filename::is_sanitized_with_options(part, options),
        "{part:?} can't be a file name"
    );
    Ok(())
}

/// The name of what's at `path` in a location, if it's Unicode, and has no `:`,
/// which sets a location's name apart.
fn name(kind: EntryKind, path: &Path) -> Option<String> {
    let path = match kind {
        EntryKind::Folder => path.to_owned(),
        EntryKind::Project => path.with_extension(""),
    };
    let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/")).filter(|name| !name.contains(':'))
}

/// Takes the tags of `name`, and of everything in it when it's a folder, out
/// of `tags`, each by what follows `name` in its own.
fn take(tags: &mut Tags, kind: EntryKind, name: &str) -> Tags {
    tags.iter_mut()
        .map(|(&of, names)| {
            let taken = names.extract_if(.., |key, _| match key.strip_prefix(name) {
                Some("") => of == kind,
                Some(rest) => kind == EntryKind::Folder && rest.starts_with('/'),
                None => false,
            });
            let taken = taken.map(|(key, given)| (key[name.len()..].to_owned(), given));
            (of, taken.collect())
        })
        .collect()
}

/// Puts tags `take` took on `name`, in place of what was left there by
/// something removed outside Koharu.
fn give(tags: &mut Tags, kind: EntryKind, name: &str, taken: Tags) {
    take(tags, kind, name);
    for (kind, taken) in taken {
        let taken = taken
            .into_iter()
            .map(|(rest, given)| (format!("{name}{rest}"), given));
        tags.entry(kind).or_default().extend(taken);
    }
}

/// The canonical path of a file in an existing folder, which on Windows is one
/// SQLite and `tempfile` open past 260 characters, as folders in folders can
/// take it.
pub fn long(path: &Path) -> Result<PathBuf> {
    let folder = path.parent().context("a file is in a folder")?;
    let file = path.file_name().context("a file has a name")?;
    Ok(fs_err::canonicalize(folder)?.join(file))
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

/// Whether both are one file, as two names that differ only in case are where
/// the file system ignores it.
fn same(a: &Path, b: &Path) -> bool {
    matches!((fs_err::canonicalize(a), fs_err::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Renames what's at `from`, with those of its `files` that exist, or nothing
/// when one fails.
fn relocate(from: &Path, to: &Path, kind: EntryKind) -> io::Result<()> {
    let files = files(kind);
    for (index, file) in files.iter().enumerate() {
        match fs_err::rename(beside(from, file), beside(to, file)) {
            Err(error) if index > 0 && error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                for file in &files[..index] {
                    // What can't go back doesn't change what failed.
                    let _ = fs_err::rename(beside(to, file), beside(from, file));
                }
                return Err(error);
            }
            Ok(()) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::{
        EntryKind::{Folder, Project},
        *,
    };

    /// A location of `files`, each empty, in the folders their paths name.
    fn library(files: &[&str]) -> (TempDir, Location) {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            let path = root.path().join(file);
            fs_err::create_dir_all(path.parent().unwrap()).unwrap();
            fs_err::write(path, "").unwrap();
        }
        let library = Location::new(root.path().to_owned());
        (root, library)
    }

    fn names(library: &Location) -> Vec<String> {
        let entries = library.list().unwrap().into_iter();
        let mut names: Vec<_> = entries.map(|entry| entry.name).collect();
        names.sort();
        names
    }

    /// Every tag given, with what it's on.
    fn tagged(library: &Location) -> Vec<(String, String)> {
        let entries = library.list().unwrap().into_iter();
        entries
            .flat_map(|LibraryEntry { name, tags, .. }| {
                tags.into_iter().map(move |tag| (tag, name.clone()))
            })
            .collect()
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        let pairs = expected.iter();
        pairs
            .map(|&(tag, name)| (tag.to_owned(), name.to_owned()))
            .collect()
    }

    #[test]
    fn lists_folders_then_projects_by_path() {
        let (_root, library) = library(&["Done/Manga 10/Vol. 1.khr", "Done/note.txt"]);
        library.create_folder("Done", "Manga 2").unwrap();
        library.create_folder("Done/Manga 10", "Vol. 1").unwrap();
        let entries = library.list().unwrap();
        let entries: Vec<_> = entries
            .iter()
            .map(|entry| (entry.kind, entry.name.as_str()))
            .collect();
        assert_eq!(
            entries,
            [
                (Folder, "Done"),
                (Folder, "Done/Manga 2"),
                (Folder, "Done/Manga 10"),
                (Folder, "Done/Manga 10/Vol. 1"),
                (Project, "Done/Manga 10/Vol. 1"),
            ]
        );
        let found = library.find("Vol. 1").unwrap().unwrap();
        assert_eq!(found, "Done/Manga 10/Vol. 1");
        let path = long(&library.path(Project, &found).unwrap()).unwrap();
        assert_eq!(library.name(&path).unwrap(), found);
    }

    #[test]
    fn refuses_names_that_leave_the_library() {
        let (_root, library) = library(&["a.khr", "in/b.khr"]);
        for name in [
            "", "..", "../a", "in/../a", "/a", "a/", "C:/a", "C:", r"in\b",
        ] {
            assert!(library.path(Folder, name).is_err(), "{name:?}");
            assert!(library.path(Project, name).is_err(), "{name:?}");
        }
        // Nor does a slash in a title file it in a folder.
        assert!(library.create_folder("", "in/c").is_err());
        assert!(library.rename(Project, "a", "", "in/a").is_err());
    }

    #[test]
    fn tags_follow_a_move_and_a_delete() {
        let (root, library) = library(&["Manga 1/a.khr", "Manga 1/a.khr-wal", "Manga 10/a.khr"]);
        library.create_folder("", "Done").unwrap();
        for (kind, name, tag) in [
            (Folder, "Manga 1", "folder"),
            (Project, "Manga 1/a", "project"),
            (Project, "Manga 10/a", "other"),
        ] {
            library.set_tags(kind, name, vec![tag.to_owned()]).unwrap();
        }

        let moved = library.rename(Folder, "Manga 1", "Done", "manga").unwrap();
        assert_eq!(moved, "Done/manga");
        // Its case alone changes, where Windows and macOS find it taken.
        library.rename(Folder, &moved, "Done", "Manga").unwrap();
        let mut found = tagged(&library);
        found.sort();
        let expected = [
            ("folder", "Done/Manga"),
            ("other", "Manga 10/a"),
            ("project", "Done/Manga/a"),
        ];
        assert_eq!(found, pairs(&expected));

        library.rename(Project, "Done/Manga/a", "", "b").unwrap();
        assert!(root.path().join("b.khr-wal").exists());
        library.delete(Folder, "Done").unwrap();
        assert_eq!(names(&library), ["Manga 10", "Manga 10/a", "b"]);
        library.delete(Project, "b").unwrap();
        // Read from the file, so tags of what's gone would show.
        let kept: usize = library.tags().unwrap().values().map(BTreeMap::len).sum();
        assert_eq!(kept, 1);
        assert_eq!(tagged(&library), pairs(&[("other", "Manga 10/a")]));
    }

    #[test]
    fn a_move_replaces_nothing() {
        let (root, library) = library(&["a.khr", "in/a.khr", "c.khr-wal", "in/deep/d.khr"]);
        let before = names(&library);
        for (kind, name, folder, title) in [
            (Project, "a", "in", "a"),
            (Project, "a", "", "c"),
            (Folder, "in/deep", "", "in"),
            (Folder, "in", "in/deep", "in"),
            (Folder, "in", "in", "new"),
        ] {
            let moved = library.rename(kind, name, folder, title);
            assert!(moved.is_err(), "{name} to {folder}/{title}");
        }
        assert_eq!(names(&library), before);

        let tags = root.path().join(TAGS);
        fs_err::write(&tags, "{").unwrap();
        for error in [
            library.rename(Project, "a", "", "b").unwrap_err(),
            library.list().unwrap_err(),
        ] {
            assert!(error.to_string().contains(TAGS), "{error}");
        }
        assert!(root.path().join("a.khr").exists());
        assert_eq!(fs_err::read(tags).unwrap(), b"{");
    }

    #[test]
    fn deleting_a_folder_keeps_a_foreign_file() {
        let (root, library) = library(&["in/a.khr", "in/scans/b.khr", "in/scans/note.txt"]);
        library.create_folder("in", "empty").unwrap();
        let error = library.delete(Folder, "in").unwrap_err();
        assert!(error.to_string().contains("note.txt"), "{error}");
        // It leads to no project any more, so it isn't listed either.
        assert_eq!(names(&library), [""; 0]);
        assert!(root.path().join("in/scans/note.txt").exists());
    }

    /// A glossary of `notes` alone.
    fn noted(notes: &str) -> Glossary {
        Glossary {
            terms: Vec::new(),
            notes: notes.to_owned(),
        }
    }

    #[test]
    fn a_folder_goes_with_its_glossary_unless_another_file_stays() {
        let (root, library) = library(&["in/a.khr", "in/new/koharu-glossary.json", "in/note.txt"]);
        library.set_glossary("in", &noted("kept")).unwrap();
        assert_eq!(names(&library), ["in", "in/a", "in/new"]);
        let error = library.delete(Folder, "in").unwrap_err();
        assert!(error.to_string().contains("note.txt"), "{error}");
        assert!(!root.path().join("in/new").exists());
        assert_eq!(library.glossary("in").unwrap(), noted("kept"));

        fs_err::remove_file(root.path().join("in/note.txt")).unwrap();
        assert_eq!(names(&library), ["in"]);
        library.delete(Folder, "in").unwrap();
        assert!(!root.path().join("in").exists());
    }

    #[test]
    fn a_project_opens_past_260_characters() {
        let (_root, library) = library(&[]);
        let part = "x".repeat(150);
        library.create_folder("", &part).unwrap();
        library.create_folder(&part, &part).unwrap();
        let path = library
            .path(Project, &format!("{part}/{part}/{part}"))
            .unwrap();
        drop(Session::create(long(&path).unwrap(), Meta::default()).unwrap());
        let moved = library.rename(Folder, &format!("{part}/{part}"), &part, "y");
        let folder = moved.unwrap();
        let path = library.path(Project, &format!("{folder}/{part}")).unwrap();
        Session::open(long(&path).unwrap(), Meta::default()).unwrap();
        let inner = format!("{folder}/{part}");
        library.create_folder(&folder, &part).unwrap();
        library.set_glossary(&inner, &noted("deep")).unwrap();
        assert_eq!(library.glossary(&inner).unwrap(), noted("deep"));
        library.delete(Folder, &part).unwrap();
        assert_eq!(names(&library), [""; 0]);
    }

    /// A project file holding something, which stays open while it's kept.
    fn project(library: &Location, folder: &str, title: &str) -> Session {
        library
            .create(folder, title, Meta::default())
            .unwrap_or_else(|error| panic!("{title}: {error:#}"))
            .1
    }

    #[test]
    fn lists_only_folders_that_are_koharus() {
        let (root, library) = library(&[
            "deep/er/a.khr",
            "deep/er/scans/1.png",
            "scans/1.png",
            "note.txt",
            ".hidden/b.khr",
        ]);
        for folder in ["scans/empty", "new/empty"] {
            fs_err::create_dir_all(root.path().join(folder)).unwrap();
        }
        assert_eq!(
            names(&library),
            ["deep", "deep/er", "deep/er/a", "new", "new/empty"]
        );
    }

    #[test]
    fn a_held_project_neither_moves_nor_goes() {
        let ((_a, from), (_b, into)) = (library(&["in/b.khr"]), library(&[]));
        let session = project(&from, "in", "a");
        let before = names(&from);
        for (kind, name) in [(Project, "in/a"), (Folder, "in")] {
            for refused in [
                from.rename(kind, name, "", "to").map(drop),
                from.delete(kind, name),
                into.adopt(&from, kind, name, "", "to").map(drop),
                into.copy_in(&from, kind, name, "", "to").map(drop),
            ] {
                let error = refused.unwrap_err();
                assert!(error.to_string().contains("open in another"), "{error:#}");
            }
        }
        assert_eq!(names(&from), before);
        assert_eq!(names(&into), [""; 0]);
        drop(session);
        from.delete(Folder, "in").unwrap();
    }

    #[test]
    fn a_move_to_another_drive_copies_and_then_deletes() {
        let ((a, from), (b, into)) = (library(&["in/note.txt", "in/scans/1.png"]), library(&[]));
        from.create_folder("in", "new").unwrap();
        drop(project(&from, "in", "a"));
        drop(project(&from, "", "b"));
        for folder in ["in", "in/new"] {
            from.set_glossary(folder, &noted(folder)).unwrap();
        }
        let made = fs_err::read(a.path().join("in/a.khr")).unwrap();
        let changed = stamp(&a.path().join("in/a.khr")).unwrap();
        for (kind, name, tag) in [(Folder, "in", "folder"), (Project, "in/a", "project")] {
            from.set_tags(kind, name, vec![tag.to_owned()]).unwrap();
        }

        let moved = into.copy_in(&from, Folder, "in", "", "moved").unwrap();
        assert_eq!(moved.name, "moved");
        let kept = moved.kept.unwrap();
        assert!(
            kept.contains("note.txt") || kept.contains("1.png"),
            "{kept}"
        );
        assert_eq!(names(&into), ["moved", "moved/a", "moved/new"]);
        let mut found = tagged(&into);
        found.sort();
        let expected = [("folder", "moved"), ("project", "moved/a")];
        assert_eq!(found, pairs(&expected));
        assert_eq!(fs_err::read(b.path().join("moved/a.khr")).unwrap(), made);
        assert_eq!(stamp(&b.path().join("moved/a.khr")).unwrap(), changed);
        assert!(a.path().join("in/note.txt").exists());
        assert!(!a.path().join("in/a.khr").exists());
        assert!(!a.path().join("in/new").exists());
        for (location, folder, notes) in [
            (&into, "moved", "in"),
            (&into, "moved/new", "in/new"),
            (&from, "in", "in"),
        ] {
            assert_eq!(location.glossary(folder).unwrap(), noted(notes), "{folder}");
        }

        let moved = into.copy_in(&from, Project, "b", "moved", "c").unwrap();
        assert_eq!((moved.name.as_str(), moved.kept), ("moved/c", None));
        assert_eq!(names(&from), [""; 0]);
        assert!(!b.path().join(STAGING).exists());
    }

    #[test]
    fn a_copy_that_fails_midway_moves_nothing() {
        let ((a, from), (b, into)) = (library(&[]), library(&["taken.khr"]));
        from.create_folder("", "in").unwrap();
        drop(project(&from, "in", "a"));
        drop(project(&from, "in", "b"));
        from.set_tags(Project, "in/a", vec!["tag".to_owned()])
            .unwrap();
        // A folder there can't be copied as the journal it's named as.
        fs_err::create_dir(a.path().join("in/b.khr-journal")).unwrap();
        // What a move the app closed on left.
        fs_err::create_dir_all(b.path().join(STAGING).join("old")).unwrap();
        assert_eq!(names(&into), ["taken"]);

        let before = names(&from);
        into.copy_in(&from, Folder, "in", "", "in").unwrap_err();
        into.copy_in(&from, Project, "in/a", "", "taken")
            .unwrap_err();
        // As when another Koharu's move took the copy away.
        let copied = |name: &str, length| Copied {
            source: PathBuf::new(),
            target: into.path(Project, name).unwrap(),
            stamp: Some((length, SystemTime::UNIX_EPOCH)),
        };
        holds(&[copied("taken", 0)]).unwrap();
        holds(&[copied("taken", 1)]).unwrap_err();
        holds(&[copied("gone", 0)]).unwrap_err();
        assert_eq!(names(&from), before);
        assert_eq!(tagged(&from), pairs(&[("tag", "in/a")]));
        assert_eq!(names(&into), ["taken"]);
        assert!(!b.path().join(STAGING).exists());
        assert!(!b.path().join(TAGS).exists());
    }
}
