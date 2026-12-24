//! The projects the start view lists: the `.khr` files in one folder and in
//! the folders under it, and the tags the user gave both. A folder or project
//! goes by its path in the library, with `/` between its parts on every
//! platform and without a project's extension.

use std::{
    collections::BTreeMap,
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context as _, Result, bail, ensure};
use koharu_renderer::RendererConfig;
use koharu_scene::{EXTENSION, Meta, Session};
use parking_lot::Mutex;
use sanitize_filename::OptionsForCheck;
use serde::{Deserialize, Serialize};
use specta::Type;
use tempfile::NamedTempFile;
use walkdir::{DirEntry, WalkDir};

/// The file at the library's root that holds the tags.
const TAGS: &str = "tags.json";

/// What follows a project file's name in each file a project may have: its
/// own, and the journals SQLite leaves beside it, `koharu-scene`'s `JOURNALS`.
const FILES: [&str; 3] = ["", "-wal", "-journal"];

/// Which of the two a name is, as a folder and a project may share one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Folder,
    Project,
}

/// A folder or a project, as the start view lists it.
#[derive(Clone, Debug, Serialize, Type)]
pub struct LibraryEntry {
    pub kind: EntryKind,
    pub name: String,
    pub tags: Vec<String>,
}

/// The tags file: each folder's and project's tags, by its name.
type Tags = BTreeMap<EntryKind, BTreeMap<String, Vec<String>>>;

/// The projects folder.
pub struct Library {
    root: PathBuf,
    /// Held while the folder and its tags are read or changed together, so
    /// no two changes cross.
    changing: Mutex<()>,
}

impl Library {
    pub fn new(root: PathBuf) -> Result<Self> {
        fs_err::create_dir_all(&root)?;
        Ok(Self {
            root,
            changing: Mutex::new(()),
        })
    }

    /// The folders in name order, numbers by value, then the projects, the
    /// last changed first; two changed at once in name order.
    pub fn list(&self) -> Result<Vec<LibraryEntry>> {
        let _changing = self.changing.lock();
        let mut tags = self.tags()?;
        let entries = self.walk()?.into_iter().map(|(kind, name)| LibraryEntry {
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
    /// empty, and answers its name.
    pub fn create(&self, folder: &str, title: &str) -> Result<(String, Session)> {
        let _changing = self.changing.lock();
        let name = join(folder, title)?;
        let path = self.path(EntryKind::Project, &name)?;
        if path.exists() {
            bail!("a project named {name:?} already exists");
        }
        let session = long(&path)
            .and_then(|path| Ok(Session::create(path, preferred()?)?))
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

    pub fn open(&self, name: &str) -> Result<Session> {
        self.load(&self.path(EntryKind::Project, name)?)
    }

    /// The project file at `path`, in this folder or not.
    pub fn load(&self, path: &Path) -> Result<Session> {
        long(path)
            .and_then(|path| Ok(Session::open(path, preferred()?)?))
            .with_context(|| format!("failed to open {}", path.display()))
    }

    /// The project `title`, whichever folder the user filed it in: the one at
    /// the root, or else the last changed.
    pub fn find(&self, title: &str) -> Result<Option<String>> {
        if self.path(EntryKind::Project, title)?.try_exists()? {
            return Ok(Some(title.to_owned()));
        }
        let _changing = self.changing.lock();
        let found = self
            .walk()?
            .into_iter()
            .find(|(kind, name)| *kind == EntryKind::Project && self::title(name) == title);
        Ok(found.map(|(_, name)| name))
    }

    /// The project `title`, wherever it's filed, with its name; created at
    /// the root when there's none.
    pub fn open_or_create(&self, title: &str) -> Result<(String, Session)> {
        match self.find(title)? {
            Some(name) => {
                let session = self.open(&name)?;
                Ok((name, session))
            }
            None => self.create("", title),
        }
    }

    /// The name of the project file at `path`: its file's alone when it's
    /// outside the library.
    pub fn name(&self, path: &Path) -> String {
        let within = || {
            let root = fs_err::canonicalize(&self.root).ok()?;
            let path = fs_err::canonicalize(path).ok()?;
            name(EntryKind::Project, path.strip_prefix(root).ok()?)
        };
        within().unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
    }

    /// Moves a project, or a folder with everything in it, into `folder` as
    /// `title`, its tags with it, and answers its new name. It replaces
    /// nothing, and one that fails leaves everything as it was.
    pub fn rename(&self, kind: EntryKind, name: &str, folder: &str, title: &str) -> Result<String> {
        let _changing = self.changing.lock();
        let to = join(folder, title)?;
        let (source, target) = (self.path(kind, name)?, self.path(kind, &to)?);
        let into = match folder {
            "" => self.root.clone(),
            folder => self.path(EntryKind::Folder, folder)?,
        };
        ensure!(
            !fs_err::canonicalize(into)?.starts_with(fs_err::canonicalize(&source)?),
            "{name:?} can't move into itself"
        );
        let files = match kind {
            EntryKind::Folder => &FILES[..1],
            EntryKind::Project => &FILES,
        };
        for file in files {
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
        // Tags left there are of something removed outside Koharu.
        take(&mut tags, kind, &to);
        for (kind, moved) in moved {
            let moved = moved
                .into_iter()
                .map(|(rest, given)| (format!("{to}{rest}"), given));
            tags.entry(kind).or_default().extend(moved);
        }
        relocate(&source, &target, files)?;
        if let Err(error) = self.save(&before, &tags) {
            relocate(&target, &source, files)?;
            return Err(error);
        }
        Ok(to)
    }

    /// Deletes a project, or a folder with the projects in it. A file that
    /// isn't a project stays, with the folders it's in, and fails it.
    pub fn delete(&self, kind: EntryKind, name: &str) -> Result<()> {
        let _changing = self.changing.lock();
        let path = self.path(kind, name)?;
        let before = self.tags()?;
        let mut tags = before.clone();
        let deleted = match kind {
            EntryKind::Project => Session::remove(&path)
                .map(|()| drop(take(&mut tags, kind, name)))
                .with_context(|| format!("failed to delete {}", path.display())),
            EntryKind::Folder => self.clear(&path, &mut tags),
        };
        // What went before a failure takes its tags with it all the same.
        self.save(&before, &tags)?;
        deleted
    }

    /// Deletes the projects under the folder at `path` and each folder that
    /// leaves empty, and takes the tags of what went out of `tags`.
    fn clear(&self, path: &Path, tags: &mut Tags) -> Result<()> {
        let entries: Vec<_> = WalkDir::new(path)
            .contents_first(true)
            .into_iter()
            .collect::<Result<_, _>>()?;
        for entry in &entries {
            let path = entry.path();
            let Some((kind, name)) = self.entry(entry) else {
                continue;
            };
            match kind {
                EntryKind::Project => Session::remove(path)
                    .with_context(|| format!("failed to delete {}", path.display()))?,
                EntryKind::Folder => match fs_err::remove_dir(path) {
                    Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => continue,
                    removed => removed?,
                },
            }
            take(tags, kind, &name);
        }
        let kept = entries
            .iter()
            .find(|entry| !entry.file_type().is_dir() && entry.path().symlink_metadata().is_ok());
        if let Some(kept) = kept {
            bail!(
                "{} isn't a project, so it stays, with its folder",
                kept.path().display()
            );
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

    /// Where a folder or project is, for a name whose every part is a file
    /// name on every platform, with no link on the way out of the library.
    pub fn path(&self, kind: EntryKind, name: &str) -> Result<PathBuf> {
        ensure!(
            kind == EntryKind::Project || !name.eq_ignore_ascii_case(TAGS),
            "{name:?} is the file that holds the tags"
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

    /// Every folder and project in the library, in `list`'s order. A link is
    /// neither, so nothing outside is reached.
    fn walk(&self) -> Result<Vec<(EntryKind, String)>> {
        let mut entries: Vec<(EntryKind, Option<SystemTime>, String)> = Vec::new();
        for entry in WalkDir::new(&self.root).min_depth(1) {
            let entry = match entry {
                Err(error) if error.depth() == 0 => return Err(error.into()),
                Err(_) => continue,
                Ok(entry) => entry,
            };
            let Some((kind, name)) = self.entry(&entry) else {
                continue;
            };
            let changed = match kind {
                EntryKind::Folder => None,
                EntryKind::Project => entry.metadata().ok().and_then(|data| data.modified().ok()),
            };
            entries.push((kind, changed, name));
        }
        entries.sort_by(|(a_kind, a_changed, a), (b_kind, b_changed, b)| {
            a_kind
                .cmp(b_kind)
                .then_with(|| b_changed.cmp(a_changed))
                .then_with(|| alphanumeric_sort::compare_str(a, b))
        });
        let entries = entries.into_iter().map(|(kind, _, name)| (kind, name));
        Ok(entries.collect())
    }

    /// The folder or project `entry` is, if it's one.
    fn entry(&self, entry: &DirEntry) -> Option<(EntryKind, String)> {
        let path = entry.path();
        let project = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION));
        let kind = match entry.file_type() {
            file if file.is_dir() => EntryKind::Folder,
            file if file.is_file() && project => EntryKind::Project,
            _ => return None,
        };
        Some((kind, name(kind, path.strip_prefix(&self.root).ok()?)?))
    }

    fn tags(&self) -> Result<Tags> {
        let path = self.root.join(TAGS);
        let text = match fs_err::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Tags::new()),
            read => read?,
        };
        serde_json::from_slice(&text)
            .with_context(|| format!("{} doesn't hold valid tags", path.display()))
    }

    /// Replaces the tags file atomically, if `after` differs.
    fn save(&self, before: &Tags, after: &Tags) -> Result<()> {
        if before == after {
            return Ok(());
        }
        let path = self.root.join(TAGS);
        let write = || -> Result<()> {
            let mut file = NamedTempFile::new_in(&self.root)?;
            file.write_all(&serde_json::to_vec_pretty(after)?)?;
            file.as_file().sync_all()?;
            file.persist(&path)?;
            Ok(())
        };
        write().with_context(|| format!("failed to write {}", path.display()))
    }
}

/// A name's last part, which is its file's.
pub fn title(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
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

/// The name of what's at `path` in the library, if it's Unicode.
fn name(kind: EntryKind, path: &Path) -> Option<String> {
    let path = match kind {
        EntryKind::Folder => path.to_owned(),
        EntryKind::Project => path.with_extension(""),
    };
    let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/"))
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

/// The canonical path of a file in an existing folder, which on Windows is one
/// SQLite opens past 260 characters, as folders in folders can take it.
fn long(path: &Path) -> Result<PathBuf> {
    let folder = path.parent().context("a project file is in a folder")?;
    let file = path.file_name().context("a project file has a name")?;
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

/// Renames what's at `from`, with those of `files` beside it that exist, or
/// nothing when one fails.
fn relocate(from: &Path, to: &Path, files: &[&str]) -> Result<()> {
    for (index, file) in files.iter().enumerate() {
        match fs_err::rename(beside(from, file), beside(to, file)) {
            Err(error) if index > 0 && error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                for file in &files[..index] {
                    // What can't go back doesn't change what failed.
                    let _ = fs_err::rename(beside(to, file), beside(from, file));
                }
                return Err(error.into());
            }
            Ok(()) => {}
        }
    }
    Ok(())
}

/// What a new project holds, and a file from before projects held their own
/// styles takes: Preferences' styles, as a new InDesign document takes the
/// styles made with none open.
fn preferred() -> Result<Meta> {
    let config: RendererConfig = koharu_config::get()?;
    let mut meta = Meta::default();
    for (kernel, faces) in config.styles {
        meta.styles.insert(kernel, faces.into_iter().collect());
    }
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::{
        EntryKind::{Folder, Project},
        *,
    };

    /// A library of `files`, each empty, in the folders their paths name.
    fn library(files: &[&str]) -> (TempDir, Library) {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            let path = root.path().join(file);
            fs_err::create_dir_all(path.parent().unwrap()).unwrap();
            fs_err::write(path, "").unwrap();
        }
        let library = Library::new(root.path().to_owned()).unwrap();
        (root, library)
    }

    fn names(library: &Library) -> Vec<String> {
        let entries = library.list().unwrap().into_iter();
        let mut names: Vec<_> = entries.map(|entry| entry.name).collect();
        names.sort();
        names
    }

    /// Every tag given, with what it's on.
    fn tagged(library: &Library) -> Vec<(String, String)> {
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
        assert_eq!(library.name(&library.path(Project, &found).unwrap()), found);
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
        assert_eq!(names(&library), ["in", "in/scans"]);
        assert!(root.path().join("in/scans/note.txt").exists());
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
        let path = library
            .path(Project, &format!("{}/{part}", moved.unwrap()))
            .unwrap();
        Session::open(long(&path).unwrap(), Meta::default()).unwrap();
        library.delete(Folder, &part).unwrap();
        assert_eq!(names(&library), [""; 0]);
    }
}
