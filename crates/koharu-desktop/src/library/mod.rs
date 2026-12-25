//! The projects the start view lists, in one or more projects folders: Koharu's
//! own, which is always there, and those the user added. A folder or project
//! goes by its path in its location, after the location's own mark and a `:`,
//! which no file name holds; Koharu's own folder has neither. So `Done/Vol. 1`
//! is in Koharu's folder, `3f9a0c12:Done/Vol. 1` in an added one, and `` and
//! `3f9a0c12:` are the two themselves.

mod location;

use std::{
    iter,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use koharu_config::Section;
use koharu_pipeline::{Glossary, Term};
use koharu_renderer::RendererConfig;
use koharu_scene::{Hash, Meta, Project, Session};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use specta::Type;

use location::{Location, explain, long};

/// The projects folders the user added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    pub folders: Vec<PathBuf>,
    /// The one new projects go to, when it isn't Koharu's own.
    pub default: Option<PathBuf>,
}

impl Section for LibraryConfig {
    const NAME: &'static str = "library";
}

/// Which of the two a name is, as a folder and a project may share one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Folder,
    Project,
}

/// A folder or a project, as the start view lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Type)]
pub struct LibraryEntry {
    pub kind: EntryKind,
    pub name: String,
    pub tags: Vec<String>,
}

/// A projects folder, as the start view lists it.
#[derive(Clone, Debug, Serialize, Type)]
pub struct LibraryLocation {
    /// What everything in it goes under.
    pub name: String,
    pub path: PathBuf,
    /// Whether new projects go to it.
    pub default: bool,
}

/// Where a move put something.
#[derive(Clone, Debug, Serialize, Type)]
pub struct Moved {
    pub name: String,
    /// What a move to another drive left behind, and why.
    pub kept: Option<String>,
}

/// The projects folders.
pub struct Library {
    locations: RwLock<Locations>,
    /// Held through a move between locations, as each copies into one place.
    moving: Mutex<()>,
}

struct Locations {
    /// Koharu's own first, then the added ones, each with its name.
    all: Vec<(String, Arc<Location>)>,
    /// The name of the one new projects go to.
    default: String,
}

impl Library {
    /// The library of Koharu's own folder at `root`, and the ones `config`
    /// adds, which may not be there now, as on an unplugged drive.
    pub fn new(root: PathBuf, config: LibraryConfig) -> Result<Self> {
        fs_err::create_dir_all(&root)?;
        let library = Self {
            locations: RwLock::new(Locations {
                all: vec![(String::new(), Arc::new(Location::new(root)))],
                default: String::new(),
            }),
            moving: Mutex::new(()),
        };
        library.configure(config);
        Ok(library)
    }

    /// Takes `config`'s folders in place of the added ones.
    pub fn configure(&self, config: LibraryConfig) {
        let mut locations = self.locations.write();
        let own = locations.all[0].clone();
        let mut all = vec![own];
        for root in config.folders {
            let name = mark(&root);
            if all.iter().any(|(other, _)| *other == name) {
                continue;
            }
            // One that stays keeps its lock, which a change may hold.
            let kept = locations.all.iter().find(|(other, _)| *other == name);
            let location = kept.map_or_else(
                || Arc::new(Location::new(root)),
                |(_, kept)| Arc::clone(kept),
            );
            all.push((name, location));
        }
        let default = config.default.map(|root| mark(&root)).unwrap_or_default();
        locations.default = match all.iter().any(|(name, _)| *name == default) {
            true => default,
            false => String::new(),
        };
        locations.all = all;
    }

    pub fn locations(&self) -> Vec<LibraryLocation> {
        let locations = self.locations.read();
        let all = locations
            .all
            .iter()
            .map(|(name, location)| LibraryLocation {
                name: name.clone(),
                path: location.root.clone(),
                default: *name == locations.default,
            });
        all.collect()
    }

    /// The folder of the location named `name`, which the user added.
    pub fn added(&self, name: &str) -> Result<PathBuf> {
        let (mark, location, _) = self.at(name)?;
        ensure!(!mark.is_empty(), "Koharu's own projects folder stays");
        Ok(location.root.clone())
    }

    /// The name of the location new projects go to.
    pub fn default(&self) -> String {
        self.locations.read().default.clone()
    }

    /// Fails for a folder that can't be a location: one that is, or is in one,
    /// or has one in it, however its path is written.
    pub fn check(&self, folder: &Path) -> Result<()> {
        // `config.toml` holds text.
        ensure!(
            folder.to_str().is_some(),
            "{}'s path isn't Unicode",
            folder.display()
        );
        ensure!(folder.is_dir(), "{} isn't a folder", folder.display());
        for location in self.locations() {
            let (path, other) = match fs_err::canonicalize(&location.path) {
                Ok(other) => (fs_err::canonicalize(folder)?, other),
                // One that isn't there now is known by its path as it was
                // added, which a canonical one never matches on Windows.
                Err(_) => (folder.to_owned(), location.path.clone()),
            };
            let (folder, location) = (folder.display(), location.path.display());
            ensure!(path != other, "{folder} is already a projects folder");
            ensure!(
                !path.starts_with(&other),
                "{folder} is already in the projects folder {location}"
            );
            ensure!(
                !other.starts_with(&path),
                "{folder} holds the projects folder {location}, so its projects would show twice"
            );
        }
        Ok(())
    }

    /// Everything in the location named `location`.
    pub fn list(&self, location: &str) -> Result<Vec<LibraryEntry>> {
        let (mark, location, _) = self.at(location)?;
        let mut entries = location.list()?;
        for entry in &mut entries {
            entry.name.insert_str(0, &mark);
        }
        Ok(entries)
    }

    /// Creates the project `title` in `folder`, and answers its name.
    pub fn create(&self, folder: &str, title: &str) -> Result<(String, Session)> {
        let (mark, location, folder) = self.at(folder)?;
        let (name, session) = location.create(folder, title, preferred()?)?;
        Ok((mark + &name, session))
    }

    pub fn create_folder(&self, folder: &str, title: &str) -> Result<()> {
        let (_, location, folder) = self.at(folder)?;
        location.create_folder(folder, title)
    }

    pub fn open(&self, name: &str) -> Result<Session> {
        self.load(&self.path(EntryKind::Project, name)?)
    }

    /// The project file at `path`, in a location or not.
    pub fn load(&self, path: &Path) -> Result<Session> {
        Session::open(long(path)?, preferred()?).map_err(|error| explain(error, path))
    }

    /// What the project file at `path` holds, without opening it.
    pub fn read(&self, path: &Path) -> Result<Project> {
        Session::read(long(path)?).map_err(|error| explain(error, path))
    }

    /// The project `title`, wherever the user filed it: in the location new
    /// projects go to, or else in the first that has it. One that can't be
    /// read has none.
    pub fn find(&self, title: &str) -> Result<Option<String>> {
        let default = self.default();
        let locations = self.locations.read().all.clone();
        let (first, rest): (Vec<_>, Vec<_>) = locations
            .into_iter()
            .partition(|(mark, _)| *mark == default);
        for (mark, location) in iter::chain(first, rest) {
            match location.find(title) {
                Ok(Some(name)) => return Ok(Some(mark + &name)),
                Ok(None) => {}
                Err(error) => tracing::warn!("a projects folder wasn't searched: {error:#}"),
            }
        }
        Ok(None)
    }

    /// The project `title`, wherever it's filed, with its name; created where
    /// new projects go when there's none.
    pub fn open_or_create(&self, title: &str) -> Result<(String, Session)> {
        match self.find(title)? {
            Some(name) => {
                let session = self.open(&name)?;
                Ok((name, session))
            }
            None => self.create(&self.default(), title),
        }
    }

    /// The name of the project file at `path`: its file's alone when it's in
    /// no location.
    pub fn name(&self, path: &Path) -> String {
        let locations = self.locations.read().all.clone();
        let named = fs_err::canonicalize(path).ok().and_then(|path| {
            locations
                .into_iter()
                .find_map(|(mark, location)| Some(mark + &location.name(&path)?))
        });
        named.unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
    }

    /// Moves a project, or a folder with the projects in it, into `folder` as
    /// `title`, its tags with it. It replaces nothing, and one that fails
    /// leaves everything as it was.
    pub fn rename(&self, kind: EntryKind, name: &str, folder: &str, title: &str) -> Result<Moved> {
        let (_, from, name) = self.at(name)?;
        let (mark, into, folder) = self.at(folder)?;
        let mut moved = if Arc::ptr_eq(&from, &into) {
            Moved {
                name: into.rename(kind, name, folder, title)?,
                kept: None,
            }
        } else {
            let _moving = self.moving.lock();
            into.adopt(&from, kind, name, folder, title)?
        };
        moved.name.insert_str(0, &mark);
        Ok(moved)
    }

    /// Deletes a project, or a folder with the projects in it. A file that
    /// isn't a project stays, with the folders it's in, and fails it.
    pub fn delete(&self, kind: EntryKind, name: &str) -> Result<()> {
        let (_, location, name) = self.at(name)?;
        location.delete(kind, name)
    }

    /// Gives a folder or project `given` in place of its tags.
    pub fn set_tags(&self, kind: EntryKind, name: &str, given: Vec<String>) -> Result<()> {
        let (_, location, name) = self.at(name)?;
        location.set_tags(kind, name, given)
    }

    /// The glossary kept in `folder` itself, empty when it has none.
    pub fn glossary(&self, folder: &str) -> Result<Glossary> {
        let (_, location, folder) = self.at(folder)?;
        location.glossary(folder)
    }

    /// Keeps `glossary` in `folder` in place of the one it has.
    pub fn set_glossary(&self, folder: &str, glossary: &Glossary) -> Result<()> {
        let (_, location, folder) = self.at(folder)?;
        location.set_glossary(folder, glossary)
    }

    /// What the project `name` is translated with: the glossaries of every
    /// folder around it as one, a term as the nearest that gives it writes it,
    /// and the notes one after another, the outermost first.
    pub fn glossary_of(&self, name: &str) -> Result<Glossary> {
        let mut whole = Glossary::default();
        let mut notes = Vec::new();
        for folder in around(name) {
            let mut near = self.glossary(folder)?;
            near.terms.retain(|term| !term.target.is_empty());
            let given = |term: &Term| near.terms.iter().any(|near| near.source == term.source);
            whole.terms.retain(|term| !given(term));
            whole.terms.append(&mut near.terms);
            notes.extend(Some(near.notes).filter(|notes| !notes.is_empty()));
        }
        whole.notes = notes.join("\n");
        Ok(whole)
    }

    /// The folder nearest around the project `name` that has a glossary, or
    /// else the one it's in; `None` when it's in no folder.
    pub fn glossary_folder(&self, name: &str) -> Result<Option<String>> {
        let folders: Vec<&str> = around(name).collect();
        for folder in folders.iter().rev() {
            let (_, location, rest) = self.at(folder)?;
            if location.has_glossary(rest)? {
                return Ok(Some((*folder).to_owned()));
            }
        }
        Ok(folders.last().map(|folder| (*folder).to_owned()))
    }

    /// The project files in `folder`, however deep.
    pub fn projects(&self, folder: &str) -> Result<Vec<PathBuf>> {
        let (_, location, folder) = self.at(folder)?;
        location.projects(folder)
    }

    /// Where a folder, or a location itself, is on disk.
    pub fn folder(&self, name: &str) -> Result<PathBuf> {
        let (_, location, name) = self.at(name)?;
        location.folder(name)
    }

    /// Where a folder or project is on disk.
    pub fn path(&self, kind: EntryKind, name: &str) -> Result<PathBuf> {
        let (_, location, name) = self.at(name)?;
        location.path(kind, name)
    }

    /// The location `name` is in, with that location's own name, and the rest
    /// of `name`, which is where it is there.
    fn at<'a>(&self, name: &'a str) -> Result<(String, Arc<Location>, &'a str)> {
        let (mark, rest) = name.split_at(name.find(':').map_or(0, |colon| colon + 1));
        let locations = self.locations.read();
        let location = locations.all.iter().find(|(other, _)| other == mark);
        let (mark, location) =
            location.context("its projects folder isn't in the library any more")?;
        Ok((mark.clone(), Arc::clone(location), rest))
    }
}

/// The name of the location at `root`, the same for one added again.
fn mark(root: &Path) -> String {
    let hash = Hash::of(root.as_os_str().as_encoded_bytes()).to_string();
    format!("{}:", &hash[..8])
}

/// The folders around what `name` names, the outermost first.
fn around(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('/').map(|(at, _)| &name[..at])
}

/// A name's last part, which is its file's.
pub fn title(name: &str) -> &str {
    name.rsplit(['/', ':']).next().unwrap_or(name)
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
    use tempfile::{TempDir, tempdir};

    use super::{
        EntryKind::{Folder, Project},
        *,
    };

    /// A library of Koharu's own folder and `added`.
    fn library(added: &[&Path]) -> (TempDir, Library) {
        let own = tempdir().unwrap();
        let config = LibraryConfig {
            folders: added.iter().map(|&folder| folder.to_owned()).collect(),
            default: None,
        };
        let library = Library::new(own.path().to_owned(), config).unwrap();
        (own, library)
    }

    fn names(library: &Library, location: &str) -> Vec<String> {
        let entries = library.list(location).unwrap().into_iter();
        entries.map(|entry| entry.name).collect()
    }

    #[test]
    fn a_location_is_added_once_and_holds_no_other() {
        let added = tempdir().unwrap();
        let elsewhere = tempdir().unwrap();
        let gone = elsewhere.path().join("gone").join("projects");
        let (own, library) = library(&[added.path(), &gone]);
        fs_err::create_dir(added.path().join("in")).unwrap();
        for refused in [
            own.path().to_owned(),
            added.path().join("in").join(".."),
            added.path().join("in"),
            added.path().parent().unwrap().to_owned(),
            added.path().join("missing"),
            elsewhere.path().to_owned(),
        ] {
            library.check(&refused).unwrap_err();
        }
        library.check(tempdir().unwrap().path()).unwrap();
    }

    #[test]
    fn locations_hold_the_same_name_apart() {
        let added = tempdir().unwrap();
        let (own, library) = library(&[added.path()]);
        for root in [own.path(), added.path()] {
            fs_err::write(root.join("a.khr"), "").unwrap();
        }
        let mark = library.locations()[1].name.clone();
        let there = format!("{mark}a");
        library
            .set_tags(Project, &there, vec!["tag".to_owned()])
            .unwrap();
        assert_eq!(names(&library, ""), ["a"]);
        assert_eq!(names(&library, &mark), [there.clone()]);
        assert_eq!(library.list(&mark).unwrap()[0].tags, ["tag"]);
        assert!(library.list("").unwrap()[0].tags.is_empty());
        assert_eq!(library.name(&added.path().join("a.khr")), there);

        library.rename(Project, &there, "", "a").unwrap_err();
        let moved = library.rename(Project, &there, "", "b").unwrap();
        assert_eq!(moved.name, "b");
        assert_eq!(
            library
                .list("")
                .unwrap()
                .iter()
                .find(|e| e.name == "b")
                .unwrap()
                .tags,
            ["tag"]
        );
        assert_eq!(names(&library, &mark), [""; 0]);

        // Forgotten, its name reaches nothing, whatever it's followed by.
        library.configure(LibraryConfig::default());
        assert!(library.path(Project, &there).is_err());
    }

    #[test]
    fn a_project_takes_the_glossaries_around_it() {
        let added = tempdir().unwrap();
        let (_own, library) = library(&[added.path()]);
        fs_err::create_dir_all(added.path().join("Shelf/Series")).unwrap();
        let mark = library.locations()[1].name.clone();
        let glossary = |terms: &[(&str, &str)], notes: &str| Glossary {
            terms: (terms.iter())
                .map(|&(source, target)| Term {
                    source: source.to_owned(),
                    target: target.to_owned(),
                })
                .collect(),
            notes: notes.to_owned(),
        };
        let (shelf, series) = (format!("{mark}Shelf"), format!("{mark}Shelf/Series"));
        let volume = format!("{series}/Vol. 1");
        let to_open = || library.glossary_folder(&volume).unwrap().unwrap();
        assert_eq!(to_open(), series);

        let outer = glossary(&[("猫", "Neko"), ("犬", "Inu"), ("鳥", "Tori")], "outer");
        library.set_glossary(&shelf, &outer).unwrap();
        assert_eq!(to_open(), shelf);
        // It's trimmed, and a term with no translation yet hides no other's.
        let given = glossary(&[(" 猫", "Cat "), (" ", ""), ("犬", "")], " inner\n");
        library.set_glossary(&series, &given).unwrap();
        assert_eq!(
            library.glossary(&series).unwrap(),
            glossary(&[("猫", "Cat"), ("犬", "")], "inner")
        );
        let whole = [("犬", "Inu"), ("鳥", "Tori"), ("猫", "Cat")];
        assert_eq!(
            library.glossary_of(&volume).unwrap(),
            glossary(&whole, "outer\ninner")
        );
        // Neither a location nor what's opened from outside the library has one.
        library.set_glossary(&mark, &outer).unwrap_err();
        for outside in ["Vol. 1", &format!("{mark}Vol. 1")] {
            assert_eq!(library.glossary_of(outside).unwrap(), Glossary::default());
            assert_eq!(library.glossary_folder(outside).unwrap(), None);
        }

        let moved = library.rename(Folder, &series, "", "Moved").unwrap();
        assert_eq!(library.glossary(&moved.name).unwrap().notes, "inner");
        let file = added.path().join("Shelf/koharu-glossary.json");
        library.set_glossary(&shelf, &Glossary::default()).unwrap();
        assert!(!file.exists());
        // One that doesn't parse is still the one to open.
        fs_err::write(&file, "{").unwrap();
        let error = library.glossary_of(&volume).unwrap_err();
        assert!(error.to_string().contains("koharu-glossary"), "{error}");
        assert_eq!(to_open(), shelf);
    }

    #[test]
    fn new_projects_go_to_the_default_location() {
        let (added, gone) = (tempdir().unwrap(), tempdir().unwrap());
        let folders = vec![gone.path().to_owned(), added.path().to_owned()];
        let (_own, library) = library(&[]);
        library.configure(LibraryConfig {
            folders,
            default: Some(added.path().to_owned()),
        });
        let missing = gone.path().to_owned();
        drop(gone);
        let mark = library.default();
        fs_err::write(added.path().join("a.khr"), "").unwrap();
        // The one that isn't there says so, isn't made, and stops no other.
        let gone = library.locations()[1].name.clone();
        assert!(library.list(&gone).is_err());
        assert!(library.create_folder(&gone, "new").is_err());
        assert!(!missing.exists());
        assert_eq!(library.find("a").unwrap(), Some(format!("{mark}a")));
        assert_eq!(library.find("b").unwrap(), None);
        assert_eq!(names(&library, &mark), [format!("{mark}a")]);
    }
}
