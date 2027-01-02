//! The two threads that do everything slow, so the window never waits: one
//! asks Hyprland, Noctalia and Wallhaven and lists the wallpaper folder; the
//! other fetches full pictures, decodes them for a preview, and crops and sets
//! the wallpaper. A search waiting in its queue is never stuck behind a
//! picture being cropped. Finding pairs reads every picture's thumbnail, so it
//! gets a thread of its own each time. All answer through one `Reply` channel
//! and wake the window after each.
//!
//! As rPDF's document thread does, searches and previews carry a generation,
//! and the window drops a reply older than what it last asked for; a preview
//! asked for while others still wait replaces them.

use std::cell::RefCell;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use image::DynamicImage;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;

use crate::crop::{self, Crop, Size};
use crate::local::{self, Picture};
use crate::monitor::Monitor;
use crate::noctalia::{self, Noctalia};
use crate::pairs::{self, Suggestion};
use crate::thumbs::{self, Thumbnail, to_bgra};
use crate::trash::{self, Trashed};
use crate::wallhaven::{self, Page, Search, Wallpaper};

/// A preview is shrunk to fit in this, enough for a large window on a scaled screen.
const PREVIEW_LARGEST: (u32, u32) = (3200, 2000);
/// ImageMagick's own quality for a JPEG whose quality it cannot read.
const JPEG_QUALITY: u8 = 92;

pub type ReadMonitors = Box<dyn Fn() -> Result<Vec<Monitor>, String> + Send>;

pub struct Setup {
    pub address: String,
    pub api_key: String,
    /// The wallpaper folder, listed under Local.
    pub folder: PathBuf,
    /// Where those picked from Wallhaven are saved, a folder in it.
    pub wallhaven: PathBuf,
    /// Where two joined into one are saved, another folder in it.
    pub joined: PathBuf,
    /// Where full pictures wait while previewed.
    pub full: PathBuf,
    /// The thumbnails' cache, whose small copies pairs are found with.
    pub thumbnails: PathBuf,
    /// Where deleted pictures go.
    pub trash: PathBuf,
    pub noctalia: Noctalia,
    pub monitors: ReadMonitors,
}

/// For the first thread.
pub enum Request {
    /// The monitors again, and what the focused one shows.
    Screens,
    ListLocal,
    Search {
        generation: u64,
        search: Search,
    },
    /// Which of these pictures go together on a monitor of this size.
    Pairs {
        generation: u64,
        pictures: Vec<Picture>,
        size: Size,
    },
}

/// What a job is about: a picture in the folder, one on Wallhaven, or two of
/// either to join into one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    File(PathBuf),
    Wallhaven(Wallpaper),
    Pair(Box<Pair>),
}

impl Picked {
    /// The Wallhaven wallpapers it needs fetched.
    pub fn wallhavens(&self) -> Vec<&Wallpaper> {
        match self {
            Picked::File(_) => Vec::new(),
            Picked::Wallhaven(wallpaper) => vec![wallpaper],
            Picked::Pair(pair) => [&pair.left, &pair.right].into_iter().flat_map(Picked::wallhavens).collect(),
        }
    }

    /// Its file's name without the extension, which its fitted copy and its pairs are named after.
    pub fn stem(&self) -> String {
        match self {
            Picked::File(path) => path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default(),
            Picked::Wallhaven(wallpaper) => wallpaper.file_stem(),
            Picked::Pair(pair) => pairs::stem_of(&pair.left.stem(), &pair.right.stem()),
        }
    }
}

/// Two pictures, neither a pair itself, to join for a monitor of `size`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub left: Picked,
    pub right: Picked,
    pub size: Size,
}

/// How a picture goes on the screen, and where.
#[derive(Debug, Clone)]
pub enum Fit {
    /// Cut to the monitor's shape and size, and set there.
    Crop(Crop, Monitor),
    /// As it is, on this monitor: Noctalia scales it.
    Whole(Monitor),
    /// As it is, on every monitor, as the plugin did with Fit off.
    Everywhere,
}

/// For the second thread.
pub enum Job {
    Preview {
        generation: u64,
        picked: Picked,
    },
    Apply {
        picked: Picked,
        fit: Fit,
        /// Every monitor's name, so a fitted copy another still shows is kept.
        monitors: Vec<String>,
    },
    /// Saves this Wallhaven wallpaper's original, and sets nothing.
    Download(Wallpaper),
    /// The preview of this Wallhaven wallpaper closed: its full picture goes.
    Discard(String),
    /// Moves this picture to the Trash, unless one of the monitors shows it.
    Delete {
        path: PathBuf,
        monitors: Vec<String>,
    },
    /// Puts the picture last deleted back.
    Undelete,
}

pub struct Preview {
    /// The picture's own size, which the crop is worked out in.
    pub size: (u32, u32),
    pub picture: Thumbnail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub path: PathBuf,
    /// The monitor it was set on, or every one.
    pub on: Option<String>,
}

pub enum Reply {
    Screens {
        monitors: Result<Vec<Monitor>, String>,
        showing: Option<PathBuf>,
    },
    Local(Result<Vec<Picture>, String>),
    Found {
        generation: u64,
        page: Result<Page, String>,
    },
    Pairs {
        generation: u64,
        size: Size,
        suggestions: Vec<Suggestion>,
    },
    /// How much of a Wallhaven picture has come, by its id.
    Progress {
        id: String,
        share: f32,
    },
    Previewed {
        generation: u64,
        preview: Result<Preview, String>,
    },
    Applied(Result<Applied, String>),
    /// The Wallhaven wallpaper with this id is saved here.
    Downloaded {
        id: String,
        saved: Result<PathBuf, String>,
    },
    /// The picture that went to the Trash.
    Deleted(Result<PathBuf, String>),
    /// The picture that came back from it.
    Undeleted(Result<PathBuf, String>),
}

pub struct Worker {
    pub requests: Sender<Request>,
    pub jobs: Sender<Job>,
    pub replies: Receiver<Reply>,
}

pub fn spawn(setup: Setup, wake: impl Fn() + Send + Sync + 'static) -> Worker {
    let (requests, inbox) = channel();
    let (jobs, job_inbox) = channel();
    let (outbox, replies) = channel();
    let wake = Arc::new(wake);
    let Setup { address, api_key, folder, wallhaven, joined, full, thumbnails, trash, noctalia, monitors } = setup;
    let pictures = Pictures {
        agent: wallhaven::picture_agent(),
        folder: folder.clone(),
        wallhaven,
        joined,
        full,
        trash,
        noctalia: noctalia.clone(),
    };
    let first =
        Asker { agent: wallhaven::agent(), address, api_key, folder, thumbnails, noctalia, monitors, known: None };
    let answer = {
        let (outbox, wake) = (outbox.clone(), wake.clone());
        move |reply| {
            let sent = outbox.send(reply).is_ok();
            wake();
            sent
        }
    };
    thread::spawn(move || first.serve(&inbox, answer));
    let answer = move |reply| {
        let sent = outbox.send(reply).is_ok();
        wake();
        sent
    };
    thread::spawn(move || pictures.serve(&job_inbox, answer));
    Worker { requests, jobs, replies }
}

/// The first thread's state.
struct Asker {
    agent: ureq::Agent,
    address: String,
    api_key: String,
    folder: PathBuf,
    thumbnails: PathBuf,
    noctalia: Noctalia,
    monitors: ReadMonitors,
    /// The focused monitor last read, for a search by the monitor's size.
    known: Option<Monitor>,
}

impl Asker {
    fn serve(mut self, inbox: &Receiver<Request>, answer: impl Fn(Reply) -> bool + Clone + Send + 'static) {
        let mut waiting = Vec::new();
        loop {
            if waiting.is_empty() {
                match inbox.recv() {
                    Ok(request) => waiting.push(request),
                    Err(_) => return,
                }
            }
            waiting.extend(inbox.try_iter());
            collapse(&mut waiting);
            let reply = match waiting.remove(0) {
                Request::Screens => {
                    let monitors = (self.monitors)();
                    self.known = monitors.as_ref().ok().and_then(|monitors| monitors.first().cloned());
                    let showing = self.known.as_ref().and_then(|monitor| self.noctalia.current(&monitor.name));
                    Reply::Screens { monitors, showing }
                }
                Request::ListLocal => Reply::Local(local::list(&self.folder)),
                Request::Search { generation, search } => {
                    if self.known.is_none() && (search.ratio == "monitor" || search.at_least == "monitor") {
                        self.known = (self.monitors)().ok().and_then(|monitors| monitors.into_iter().next());
                    }
                    let page =
                        wallhaven::fetch(&self.agent, &self.address, &self.api_key, &search, self.known.as_ref());
                    Reply::Found { generation, page }
                }
                Request::Pairs { generation, pictures, size } => {
                    let (agent, cache, answer) = (self.agent.clone(), self.thumbnails.clone(), answer.clone());
                    thread::spawn(move || {
                        let small =
                            |picture: &Picture| thumbs::small_file(&agent, &cache, &picture.path, picture.version());
                        answer(Reply::Pairs { generation, size, suggestions: pairs::suggest(&pictures, size, &small) });
                    });
                    continue;
                }
            };
            if !answer(reply) {
                return;
            }
        }
    }
}

/// Leaves out what a request waiting behind it makes pointless: every search
/// but the newest, whose answer the window would drop, and a second asking for
/// the screens or the folder. Each search costs a call against Wallhaven's
/// 45 a minute, and cycling through `c` or `s` queues one per press.
fn collapse(waiting: &mut Vec<Request>) {
    let last_search = waiting.iter().rposition(|request| matches!(request, Request::Search { .. }));
    let (mut screens, mut listing) = (false, false);
    let mut at = 0;
    waiting.retain(|request| {
        at += 1;
        match request {
            Request::Search { .. } => Some(at - 1) == last_search,
            Request::Screens => !std::mem::replace(&mut screens, true),
            Request::ListLocal => !std::mem::replace(&mut listing, true),
            Request::Pairs { .. } => true,
        }
    });
}

/// The second thread's state.
pub struct Pictures {
    agent: ureq::Agent,
    folder: PathBuf,
    wallhaven: PathBuf,
    joined: PathBuf,
    full: PathBuf,
    trash: PathBuf,
    noctalia: Noctalia,
}

impl Pictures {
    fn serve(self, inbox: &Receiver<Job>, answer: impl Fn(Reply) -> bool) {
        // What was deleted since the start, the last one first to come back.
        let mut deleted: Vec<Trashed> = Vec::new();
        let mut waiting = Vec::new();
        loop {
            if waiting.is_empty() {
                match inbox.recv() {
                    Ok(job) => waiting.push(job),
                    Err(_) => return,
                }
            }
            waiting.extend(inbox.try_iter());
            // Only the newest preview is still wanted.
            if let Some(last) = waiting.iter().rposition(|job| matches!(job, Job::Preview { .. })) {
                let mut at = 0;
                waiting.retain(|job| {
                    at += 1;
                    !matches!(job, Job::Preview { .. }) || at - 1 == last
                });
            }
            // Several can be downloading while the grid is browsed: what the window waits for goes first.
            let next = waiting.iter().position(|job| !matches!(job, Job::Download(_))).unwrap_or(0);
            let job = waiting.remove(next);
            let progress = |id: &str, share| _ = answer(Reply::Progress { id: id.to_owned(), share });
            let reply = match job {
                Job::Preview { generation, picked } => {
                    // A preview's download stops once another preview is asked
                    // for or this one closes: only the one on screen is wanted.
                    let later = RefCell::new(Vec::new());
                    let stop = || {
                        let mut later = later.borrow_mut();
                        later.extend(inbox.try_iter());
                        later.iter().any(|job| matches!(job, Job::Preview { .. } | Job::Discard(_)))
                    };
                    let preview = self.preview(&picked, &progress, &stop);
                    waiting.extend(later.into_inner());
                    Reply::Previewed { generation, preview }
                }
                Job::Apply { picked, fit, monitors } => Reply::Applied(self.apply(&picked, fit, &monitors, &progress)),
                Job::Download(wallpaper) => {
                    let saved = self.save(&wallpaper, &progress);
                    Reply::Downloaded { id: wallpaper.id, saved }
                }
                Job::Discard(id) => {
                    self.discard(&id);
                    continue;
                }
                Job::Delete { path, monitors } => Reply::Deleted(self.delete(&path, &monitors).map(|trashed| {
                    deleted.push(trashed);
                    path
                })),
                Job::Undelete => Reply::Undeleted(match deleted.pop() {
                    None => Err("Nothing was deleted since rWalls started".to_owned()),
                    Some(trashed) => match trash::restore(&trashed) {
                        Ok(()) => Ok(trashed.from),
                        Err(problem) => {
                            deleted.push(trashed);
                            Err(problem)
                        }
                    },
                }),
            };
            if !answer(reply) {
                return;
            }
        }
    }

    /// Where a Wallhaven picture waits while it is previewed.
    fn full_path(&self, wallpaper: &Wallpaper) -> PathBuf {
        self.full.join(format!("{}.{}", wallpaper.id, wallpaper.extension()))
    }

    /// Where a Wallhaven picture's original is saved.
    fn saved_path(&self, wallpaper: &Wallpaper) -> PathBuf {
        self.wallhaven.join(format!("{}.{}", wallpaper.file_stem(), wallpaper.extension()))
    }

    /// The file of one picture, fetched first if it is on Wallhaven and not saved yet.
    fn file_of(
        &self,
        picked: &Picked,
        progress: &dyn Fn(&str, f32),
        stop: &dyn Fn() -> bool,
    ) -> Result<PathBuf, String> {
        match picked {
            Picked::File(path) => Ok(path.clone()),
            Picked::Wallhaven(wallpaper) => {
                let saved = self.saved_path(wallpaper);
                if saved.exists() {
                    return Ok(saved);
                }
                let path = self.full_path(wallpaper);
                if !path.exists() {
                    let told = |share| progress(&wallpaper.id, share);
                    download(&self.agent, &wallpaper.path, &path, wallpaper.file_size, &told, stop)?;
                }
                Ok(path)
            }
            Picked::Pair(_) => Err("A joined pair has no file before it is saved".to_owned()),
        }
    }

    /// The two joined into one of `size`, each fetched first if it is on Wallhaven.
    fn join(
        &self,
        pair: &Pair,
        size: Size,
        progress: &dyn Fn(&str, f32),
        stop: &dyn Fn() -> bool,
    ) -> Result<DynamicImage, String> {
        let left = self.file_of(&pair.left, progress, stop)?;
        let right = self.file_of(&pair.right, progress, stop)?;
        let (left, right) = thread::scope(|scope| {
            let left = scope.spawn(|| decode(&left));
            let right = decode(&right);
            (left.join().expect("the left half's thread panicked"), right)
        });
        Ok(DynamicImage::ImageRgb8(pairs::join(&left?, &right?, size)))
    }

    /// Saves the two as one picture of the monitor's size in the joined ones'
    /// folder, unless that is there from before, and sets it on `monitor`.
    fn apply_pair(
        &self,
        picked: &Picked,
        pair: &Pair,
        monitor: &Monitor,
        monitors: &[String],
        progress: &dyn Fn(&str, f32),
    ) -> Result<Applied, String> {
        let stem = picked.stem();
        let saved = local::EXTENSIONS
            .iter()
            .map(|extension| self.joined.join(format!("{stem}.{extension}")))
            .find(|path| image::image_dimensions(path).is_ok_and(|size| size == pair.size));
        let path = match saved {
            Some(path) => path,
            None => {
                let joined = self.join(pair, pair.size, progress, &|| false)?;
                let path = self.joined.join(format!("{stem}.jpg"));
                save_whole(&joined, &path, "jpg")?;
                path
            }
        };
        self.show(&monitor.name, &path, monitors)?;
        Ok(Applied { path, on: Some(monitor.name.clone()) })
    }

    pub fn preview(
        &self,
        picked: &Picked,
        progress: &dyn Fn(&str, f32),
        stop: &dyn Fn() -> bool,
    ) -> Result<Preview, String> {
        let (largest_width, largest_height) = PREVIEW_LARGEST;
        if let Picked::Pair(pair) = picked {
            // Joined at the size it is shown, which is much quicker than at the monitor's.
            let shrink = (f64::from(largest_width) / f64::from(pair.size.0)).min(1.0);
            let shown = (pair.size.0.min(largest_width), (f64::from(pair.size.1) * shrink).round().max(1.0) as u32);
            return Ok(Preview { size: pair.size, picture: to_bgra(self.join(pair, shown, progress, stop)?) });
        }
        let file = self.file_of(picked, progress, stop)?;
        let picture = decode(&file)?;
        let size = (picture.width(), picture.height());
        let picture = if size.0 > largest_width || size.1 > largest_height {
            picture.resize(largest_width, largest_height, FilterType::Triangle)
        } else {
            picture
        };
        Ok(Preview { size, picture: to_bgra(picture) })
    }

    pub fn apply(
        &self,
        picked: &Picked,
        fit: Fit,
        monitors: &[String],
        progress: &dyn Fn(&str, f32),
    ) -> Result<Applied, String> {
        if let Picked::Pair(pair) = picked {
            let Fit::Crop(_, monitor) = &fit else { return Err("A joined pair is for one monitor".to_owned()) };
            return self.apply_pair(picked, pair, monitor, monitors, progress);
        }
        // A wallpaper being set is never given up on.
        let file = self.file_of(picked, progress, &|| false)?;
        let (mut crop, monitor) = match fit {
            Fit::Crop(crop, monitor) => (crop, monitor),
            Fit::Whole(_) | Fit::Everywhere => {
                let on = if let Fit::Whole(monitor) = fit { Some(monitor.name) } else { None };
                let path = match picked {
                    Picked::Wallhaven(wallpaper) => self.keep(&file, wallpaper)?,
                    _ => file,
                };
                match &on {
                    Some(monitor) => self.show(monitor, &path, monitors)?,
                    None => self.noctalia.set(None, &path)?,
                }
                return Ok(Applied { path, on });
            }
        };
        let picture = decode(&file)?;
        let size = (picture.width(), picture.height());
        let screen = (monitor.width, monitor.height);
        crop.clamp(size, screen);
        let rect = crop.rect(size, screen);
        let whole = rect == crop::Rect { x: 0, y: 0, width: size.0, height: size.1 };
        // A picture already the monitor's size and shape, such as one fitted before, is set as it is.
        let path = if whole && size == screen {
            match picked {
                Picked::Wallhaven(wallpaper) => self.keep(&file, wallpaper)?,
                _ => file,
            }
        } else {
            let stem = picked.stem();
            let extension = match picked {
                Picked::Wallhaven(wallpaper) => wallpaper.extension(),
                _ => {
                    let extension = file.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase());
                    match extension.as_deref() {
                        Some("png" | "webp") => "png",
                        Some("jpeg") => "jpeg",
                        _ => "jpg",
                    }
                }
            };
            let fitted = crop::fitted(&picture, rect, screen);
            let folder = self.fitted_folder(picked);
            let path = folder.join(crop::fitted_name(&stem, rect, screen, extension));
            save_whole(&fitted, &path, extension)?;
            self.show(&monitor.name, &path, monitors)?;
            // Only the cache's copy: an original that was saved stays.
            if file.starts_with(&self.full) {
                let _ = fs::remove_file(&file);
            }
            let mut keep = vec![path.clone()];
            keep.extend(monitors.iter().filter_map(|name| self.noctalia.current(name)));
            noctalia::sweep_fitted(folder, &stem, &keep);
            return Ok(Applied { path, on: Some(monitor.name) });
        };
        self.show(&monitor.name, &path, monitors)?;
        Ok(Applied { path, on: Some(monitor.name) })
    }

    /// Shows `path` on `monitor`. The only one there is gets it as every
    /// monitor's: that also makes it Noctalia's default wallpaper, which its
    /// timed rotation goes on from.
    fn show(&self, monitor: &str, path: &Path, monitors: &[String]) -> Result<(), String> {
        let only = matches!(monitors, [only] if only == monitor);
        self.noctalia.set((!only).then_some(monitor), path)
    }

    /// Where a picture's fitted copy goes: beside a picture in the wallpaper
    /// folder or a folder in it, and into the wallpaper folder for one from
    /// elsewhere (`--set`), whose own folder is not rWalls' to write in.
    fn fitted_folder<'a>(&'a self, picked: &'a Picked) -> &'a Path {
        match picked {
            Picked::Wallhaven(_) => &self.wallhaven,
            Picked::Pair(_) => &self.joined,
            Picked::File(path) => {
                // `--set` gives the real path, and the wallpaper folder may be a link.
                let real = fs::canonicalize(&self.folder).unwrap_or_else(|_| self.folder.clone());
                path.parent()
                    .filter(|parent| parent.starts_with(&self.folder) || parent.starts_with(&real))
                    .unwrap_or(&self.folder)
            }
        }
    }

    /// Fetches a Wallhaven picture's original into its wallpaper folder, unless it is there already.
    pub fn save(&self, wallpaper: &Wallpaper, progress: &dyn Fn(&str, f32)) -> Result<PathBuf, String> {
        let file = self.file_of(&Picked::Wallhaven(wallpaper.clone()), progress, &|| false)?;
        self.keep(&file, wallpaper)
    }

    /// Moves a Wallhaven picture from the cache into its wallpaper folder, whole.
    fn keep(&self, file: &Path, wallpaper: &Wallpaper) -> Result<PathBuf, String> {
        let path = self.saved_path(wallpaper);
        if file == path {
            return Ok(path);
        }
        fs::create_dir_all(&self.wallhaven).map_err(|error| format!("Could not make the folder: {error}"))?;
        move_file(file, &path)?;
        Ok(path)
    }

    /// Noctalia would have nothing to show at its next start without the
    /// wallpaper on screen, so that one stays.
    fn delete(&self, path: &Path, monitors: &[String]) -> Result<Trashed, String> {
        let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let shows = |monitor: &&String| self.noctalia.current(monitor).is_some_and(|shown| real(&shown) == real(path));
        if let Some(monitor) = monitors.iter().find(shows) {
            return Err(format!("{monitor} shows this picture: set another one before deleting it"));
        }
        trash::put(&self.trash, path)
    }

    fn discard(&self, id: &str) {
        let Ok(entries) = fs::read_dir(&self.full) else { return };
        for entry in entries.filter_map(Result::ok) {
            if entry.path().file_stem().is_some_and(|stem| stem == id) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn decode(path: &Path) -> Result<DynamicImage, String> {
    image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?
        .decode()
        .map_err(|error| format!("Could not decode {}: {error}", path.display()))
}

/// Writes a picture to `path`, whose folder is made first. It is written beside
/// it and renamed into place, so neither a failed write nor Noctalia's picker
/// watching the folder ever sees half a file; the name is this process's, so
/// `--set` and an open window cropping the same picture never write into one file.
fn save_whole(picture: &DynamicImage, path: &Path, extension: &str) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("Could not make the folder: {error}"))?;
    }
    let beside = part_beside(path);
    write_picture(picture, &beside, extension)?;
    fs::rename(&beside, path).map_err(|error| {
        let _ = fs::remove_file(&beside);
        format!("Could not save {}: {error}", path.display())
    })
}

fn write_picture(picture: &DynamicImage, path: &Path, extension: &str) -> Result<(), String> {
    let written = if extension == "png" {
        picture.save_with_format(path, image::ImageFormat::Png).map_err(|error| error.to_string())
    } else {
        fs::File::create(path).map_err(|error| error.to_string()).map(std::io::BufWriter::new).and_then(|mut file| {
            JpegEncoder::new_with_quality(&mut file, JPEG_QUALITY)
                .encode_image(&picture.to_rgb8())
                .map_err(|error| error.to_string())?;
            file.flush().map_err(|error| error.to_string())
        })
    };
    written.map_err(|error| {
        let _ = fs::remove_file(path);
        format!("Could not write the wallpaper: {error}")
    })
}

/// Where a file on its way to `path` is written first: beside it, so the last
/// step is a rename, under a `.part` name the folder's listing leaves out.
fn part_beside(path: &Path) -> PathBuf {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{name}.{}.part", std::process::id()))
}

/// A rename, or where the two are on different filesystems a copy beside
/// `to` renamed into place, so `to` never holds half a file.
pub fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let beside = part_beside(to);
    if let Err(error) = fs::copy(from, &beside).and_then(|_| fs::rename(&beside, to)) {
        let _ = fs::remove_file(&beside);
        return Err(format!("Could not save {}: {error}", to.display()));
    }
    let _ = fs::remove_file(from);
    Ok(())
}

/// Fetches `address` into `path`, through a `.part` file beside it, telling
/// how much has come when the size is known, and giving up once `stop` says so.
fn download(
    agent: &ureq::Agent,
    address: &str,
    path: &Path,
    size: u64,
    progress: &dyn Fn(f32),
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut response = agent.get(address).call().map_err(|error| format!("Could not fetch the wallpaper: {error}"))?;
    if response.status() != 200 {
        return Err(format!("Wallhaven answered {} for the wallpaper", response.status().as_u16()));
    }
    let size = response.body().content_length().filter(|length| *length > 0).unwrap_or(size);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("Could not make the cache folder: {error}"))?;
    }
    let part = path.with_extension("part");
    let fetched = (|| {
        let mut file = fs::File::create(&part)?;
        let mut reader = response.body_mut().with_config().limit(256 * 1024 * 1024).reader();
        let mut buffer = vec![0; 64 * 1024];
        let (mut have, mut told) = (0u64, 0.0f32);
        loop {
            if stop() {
                return Err(std::io::Error::other("no longer wanted"));
            }
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            have += read as u64;
            if size > 0 {
                let share = (have as f32 / size as f32).min(1.0);
                if share - told >= 0.02 {
                    told = share;
                    progress(share);
                }
            }
        }
        // The last steps can fall short of a whole, and the window shows
        // "Downloading" until it is told the picture is all here.
        if told < 1.0 {
            progress(1.0);
        }
        file.flush()
    })();
    if let Err(error) = fetched {
        let _ = fs::remove_file(&part);
        return Err(format!("Could not fetch the wallpaper: {error}"));
    }
    fs::rename(&part, path).map_err(|error| format!("Could not keep the wallpaper: {error}"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::Duration;

    use image::{Rgb, RgbImage};
    use serde_json::json;

    use super::*;
    use crate::config::Config;
    use crate::noctalia::tests::stand_in;
    use crate::testing::PictureServer;
    use crate::wallhaven::Thumbs;
    use std::sync::Mutex;

    type Shares = Arc<Mutex<Vec<f32>>>;

    /// A progress that keeps the shares told.
    fn recorder() -> (Shares, impl Fn(&str, f32)) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        (seen, move |_: &str, share| log.lock().unwrap().push(share))
    }

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([20, 120, 200])))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .unwrap();
        bytes
    }

    fn screen(width: u32, height: u32) -> Monitor {
        Monitor { name: "DP-1".to_owned(), width, height }
    }

    fn wallpaper(address: &str) -> Wallpaper {
        Wallpaper {
            id: "94x38z".to_owned(),
            path: format!("{address}/full/94/wallhaven-94x38z.jpg"),
            resolution: "64x48".to_owned(),
            file_type: "image/jpeg".to_owned(),
            file_size: 0,
            purity: "sfw".to_owned(),
            thumbs: Thumbs::default(),
        }
    }

    struct Place {
        _folder: tempfile::TempDir,
        root: PathBuf,
        pictures: Pictures,
        log: PathBuf,
    }

    fn place(showing: &str) -> Place {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_owned();
        let (noctalia, log) = stand_in(&root, showing);
        let pictures = Pictures {
            agent: wallhaven::agent(),
            folder: root.join("Wallpapers"),
            wallhaven: root.join("Wallpapers/wallhaven"),
            joined: root.join("Wallpapers/ultrawide"),
            full: root.join("cache/full"),
            trash: root.join("Trash"),
            noctalia,
        };
        Place { _folder: folder, root, pictures, log }
    }

    fn files_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .map(|entries| entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn a_wallhaven_pick_is_fetched_cropped_set_on_the_focused_monitor_and_the_full_one_dropped() {
        let place = place("");
        let server = PictureServer::start(jpeg(64, 48));
        let (shares, progress) = recorder();
        let picked = Picked::Wallhaven(wallpaper(&server.address));
        let applied = place
            .pictures
            .apply(
                &picked,
                Fit::Crop(Crop::default(), screen(32, 18)),
                &["DP-1".to_owned(), "eDP-1".to_owned()],
                &progress,
            )
            .unwrap();
        let name = "wallhaven-94x38z-fit-32x18-16-15-32x18.jpg";
        assert_eq!(
            applied,
            Applied { path: place.root.join("Wallpapers/wallhaven").join(name), on: Some("DP-1".to_owned()) }
        );
        assert_eq!(image::image_dimensions(&applied.path).unwrap(), (32, 18));
        assert_eq!(files_in(&place.root.join("Wallpapers/wallhaven")), [name]);
        assert!(files_in(&place.root.join("cache/full")).is_empty(), "the full picture is not kept");
        let log = fs::read_to_string(&place.log).unwrap();
        assert!(log.starts_with(&format!("msg wallpaper-set DP-1 {}\n", applied.path.display())), "{log}");
        assert_eq!(*shares.lock().unwrap().last().unwrap(), 1.0);
    }

    #[test]
    fn the_only_monitors_wallpaper_is_set_for_all_so_noctalias_rotation_goes_on_from_it() {
        let place = place("");
        let path = place.root.join("same.png");
        DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([1, 2, 3]))).save(&path).unwrap();
        let (_, progress) = recorder();
        let set_with = |monitors: &[&str]| {
            let _ = fs::remove_file(&place.log);
            let monitors: Vec<String> = monitors.iter().map(|name| (*name).to_owned()).collect();
            let fit = Fit::Crop(Crop::default(), screen(32, 18));
            let applied = place.pictures.apply(&Picked::File(path.clone()), fit, &monitors, &progress).unwrap();
            assert_eq!(applied.on.as_deref(), Some("DP-1"));
            fs::read_to_string(&place.log).unwrap()
        };
        let shown = path.display();
        assert_eq!(set_with(&["DP-1"]), format!("msg wallpaper-set {shown}\n"));
        for monitors in [&["DP-1", "eDP-1"][..], &["eDP-1"], &[]] {
            assert_eq!(set_with(monitors), format!("msg wallpaper-set DP-1 {shown}\n"), "{monitors:?}");
        }
    }

    #[test]
    fn a_smaller_picture_is_scaled_up_to_the_monitor() {
        let place = place("");
        let path = place.root.join("small.png");
        DynamicImage::ImageRgb8(RgbImage::from_pixel(16, 9, Rgb([1, 2, 3]))).save(&path).unwrap();
        let (_, progress) = recorder();
        let applied = place
            .pictures
            .apply(&Picked::File(path), Fit::Crop(Crop::default(), screen(64, 36)), &[], &progress)
            .unwrap();
        assert_eq!(applied.path.file_name().unwrap(), "small-fit-16x9-0-0-64x36.png");
        assert_eq!(image::image_dimensions(&applied.path).unwrap(), (64, 36));
        assert_eq!(files_in(&place.root.join("Wallpapers")), ["small-fit-16x9-0-0-64x36.png"]);
        assert!(!place.root.join("cache").exists(), "written beside the wallpaper, not in the cache");
    }

    #[test]
    fn a_picture_in_a_folder_of_the_wallpaper_folder_is_fitted_beside_it() {
        let place = place("");
        let folder = place.root.join("Wallpapers/omarchy");
        fs::create_dir_all(&folder).unwrap();
        for name in ["a.jpg", "a-fit-1x1-0-0-1x1.jpg"] {
            fs::write(folder.join(name), jpeg(64, 48)).unwrap();
        }
        let (_, progress) = recorder();
        let picked = Picked::File(folder.join("a.jpg"));
        let applied =
            place.pictures.apply(&picked, Fit::Crop(Crop::default(), screen(32, 18)), &[], &progress).unwrap();
        assert_eq!(applied.path, folder.join("a-fit-32x18-16-15-32x18.jpg"));
        assert_eq!(files_in(&folder), ["a-fit-32x18-16-15-32x18.jpg", "a.jpg"], "the older copy there is gone");
        assert_eq!(files_in(&place.root.join("Wallpapers")), ["omarchy"]);
    }

    #[test]
    fn a_preview_no_longer_wanted_stops_its_download_and_leaves_nothing() {
        let place = place("");
        let server = PictureServer::start(jpeg(64, 48));
        let (_, progress) = recorder();
        let wallpaper = wallpaper(&server.address);
        let problem = place.pictures.preview(&Picked::Wallhaven(wallpaper), &progress, &|| true).err().unwrap();
        assert!(problem.starts_with("Could not fetch the wallpaper"), "{problem}");
        assert!(files_in(&place.root.join("cache/full")).is_empty());
    }

    #[test]
    fn only_the_newest_search_and_one_of_each_other_request_wait() {
        let search = |generation| Request::Search { generation, search: Search::new(&Config::default().wallhaven) };
        let mut waiting = vec![
            Request::Screens,
            search(1),
            Request::ListLocal,
            search(2),
            Request::Screens,
            search(3),
            Request::ListLocal,
        ];
        collapse(&mut waiting);
        let left: Vec<String> = waiting
            .iter()
            .map(|request| match request {
                Request::Screens => "screens".to_owned(),
                Request::ListLocal => "folder".to_owned(),
                Request::Search { generation, .. } => format!("search {generation}"),
                Request::Pairs { .. } => "pairs".to_owned(),
            })
            .collect();
        assert_eq!(left, ["screens", "folder", "search 3"]);
    }

    #[test]
    fn a_picture_already_the_monitors_size_is_set_as_it_is() {
        let place = place("");
        let path = place.root.join("exact.jpg");
        fs::write(&path, jpeg(32, 18)).unwrap();
        let (_, progress) = recorder();
        let applied = place
            .pictures
            .apply(&Picked::File(path.clone()), Fit::Crop(Crop::default(), screen(32, 18)), &[], &progress)
            .unwrap();
        assert_eq!(applied.path, path);
        assert!(!place.root.join("Wallpapers").exists(), "nothing new was written");
    }

    #[test]
    fn a_wallhaven_picture_of_the_monitors_size_is_kept_whole() {
        let place = place("");
        let server = PictureServer::start(jpeg(32, 18));
        let (_, progress) = recorder();
        let mut wallpaper = wallpaper(&server.address);
        wallpaper.resolution = "32x18".to_owned();
        let picked = Picked::Wallhaven(wallpaper);
        let applied =
            place.pictures.apply(&picked, Fit::Crop(Crop::default(), screen(32, 18)), &[], &progress).unwrap();
        assert_eq!(applied.path, place.root.join("Wallpapers/wallhaven/wallhaven-94x38z.jpg"));
        assert_eq!(fs::read(&applied.path).unwrap(), jpeg(32, 18), "not written again");
    }

    #[test]
    fn without_fit_the_whole_picture_is_saved_and_set_on_every_monitor() {
        let place = place("");
        let server = PictureServer::start(jpeg(64, 48));
        let (_, progress) = recorder();
        let applied = place
            .pictures
            .apply(&Picked::Wallhaven(wallpaper(&server.address)), Fit::Everywhere, &[], &progress)
            .unwrap();
        assert_eq!(applied, Applied { path: place.root.join("Wallpapers/wallhaven/wallhaven-94x38z.jpg"), on: None });
        assert_eq!(fs::read(&applied.path).unwrap(), jpeg(64, 48));
        assert_eq!(fs::read_to_string(&place.log).unwrap(), format!("msg wallpaper-set {}\n", applied.path.display()));
    }

    #[test]
    fn a_wallhaven_picture_set_whole_on_one_monitor_is_saved_as_it_came() {
        let place = place("");
        let server = PictureServer::start(jpeg(64, 48));
        let (_, progress) = recorder();
        let picked = Picked::Wallhaven(wallpaper(&server.address));
        let applied = place.pictures.apply(&picked, Fit::Whole(screen(32, 18)), &[], &progress).unwrap();
        let folder = place.root.join("Wallpapers/wallhaven");
        assert_eq!(applied, Applied { path: folder.join("wallhaven-94x38z.jpg"), on: Some("DP-1".to_owned()) });
        assert_eq!(fs::read(&applied.path).unwrap(), jpeg(64, 48), "the original, not cut or scaled");
        assert_eq!(files_in(&folder), ["wallhaven-94x38z.jpg"]);
        let log = fs::read_to_string(&place.log).unwrap();
        assert_eq!(log, format!("msg wallpaper-set DP-1 {}\n", applied.path.display()));
    }

    #[test]
    fn a_download_saves_the_original_sets_nothing_and_is_used_from_then_on() {
        let place = place("");
        let folder = place.root.join("Wallpapers/wallhaven");
        let (_, progress) = recorder();
        let server = PictureServer::start(jpeg(64, 48));
        let wallpaper = wallpaper(&server.address);
        let saved = place.pictures.save(&wallpaper, &progress).unwrap();
        assert_eq!(saved, folder.join("wallhaven-94x38z.jpg"));
        assert_eq!(fs::read(&saved).unwrap(), jpeg(64, 48));
        assert!(files_in(&place.root.join("cache/full")).is_empty());
        assert!(!place.log.exists(), "Noctalia was not asked to show it");

        // Nothing answers any more, so these only work from the saved original.
        drop(server);
        let gone = Wallpaper { path: "http://127.0.0.1:1/wallhaven-94x38z.jpg".to_owned(), ..wallpaper };
        assert_eq!(place.pictures.save(&gone, &progress).unwrap(), saved);
        let picked = Picked::Wallhaven(gone);
        let fit = Fit::Crop(Crop::default(), screen(32, 18));
        place.pictures.apply(&picked, fit, &["DP-1".to_owned()], &progress).unwrap();
        let fitted = "wallhaven-94x38z-fit-32x18-16-15-32x18.jpg";
        assert_eq!(files_in(&folder), [fitted, "wallhaven-94x38z.jpg"], "cropping it leaves the original");
        let whole = place.pictures.apply(&picked, Fit::Whole(screen(32, 18)), &["DP-1".to_owned()], &progress);
        assert_eq!(whole.unwrap().path, saved);
    }

    fn pair(left: Picked, right: Picked, size: Size) -> Picked {
        Picked::Pair(Box::new(Pair { left, right, size }))
    }

    #[test]
    fn two_pictures_are_joined_saved_in_their_folder_and_set_on_the_focused_monitor() {
        let place = place("");
        let (left, right) = (place.root.join("nord-1-a.png"), place.root.join("nord-2-b.jpg"));
        DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([250, 0, 0]))).save(&left).unwrap();
        fs::write(&right, jpeg(64, 36)).unwrap();
        let picked = pair(Picked::File(left), Picked::File(right), (64, 18));
        let (_, progress) = recorder();
        let fit = || Fit::Crop(Crop::default(), screen(64, 18));
        let applied = place.pictures.apply(&picked, fit(), &[], &progress).unwrap();
        let folder = place.root.join("Wallpapers/ultrawide");
        assert_eq!(applied, Applied { path: folder.join("pair-nord-1-a+nord-2-b.jpg"), on: Some("DP-1".to_owned()) });
        assert_eq!(image::image_dimensions(&applied.path).unwrap(), (64, 18));
        let joined = image::open(&applied.path).unwrap().to_rgb8();
        assert!(joined.get_pixel(2, 9)[0] > 200 && joined.get_pixel(61, 9)[2] > 150, "red left, blue right");
        assert_eq!(files_in(&folder), ["pair-nord-1-a+nord-2-b.jpg"], "nothing half written is left");
        // Set again, the one saved is used.
        let when = fs::metadata(&applied.path).unwrap().modified().unwrap();
        assert_eq!(place.pictures.apply(&picked, fit(), &[], &progress).unwrap().path, applied.path);
        assert_eq!(fs::metadata(&applied.path).unwrap().modified().unwrap(), when);
        assert!(place.pictures.apply(&picked, Fit::Everywhere, &[], &progress).is_err(), "never on every monitor");
    }

    #[test]
    fn a_pair_wall_pair_saved_is_set_as_it_is_unless_it_was_for_another_monitor() {
        let place = place("");
        let paths = ["a.jpg", "b.jpg"].map(|name| place.root.join(name));
        for path in &paths {
            fs::write(path, jpeg(32, 18)).unwrap();
        }
        let folder = place.root.join("Wallpapers/ultrawide");
        fs::create_dir_all(&folder).unwrap();
        let old = folder.join("pair-a+b.webp");
        RgbImage::from_pixel(64, 18, Rgb([1, 2, 3])).save(&old).unwrap();
        let [left, right] = paths.map(Picked::File);
        let (_, progress) = recorder();
        let set = |size: Size| {
            let picked = pair(left.clone(), right.clone(), size);
            place
                .pictures
                .apply(&picked, Fit::Crop(Crop::default(), screen(size.0, size.1)), &[], &progress)
                .unwrap()
                .path
        };
        assert_eq!(set((64, 18)), old);
        assert_eq!(set((48, 18)), folder.join("pair-a+b.jpg"));
    }

    #[test]
    fn a_pair_is_previewed_smaller_than_the_monitor_and_fetches_what_is_on_wallhaven() {
        let place = place("");
        let server = PictureServer::start(jpeg(64, 36));
        let path = place.root.join("a.jpg");
        fs::write(&path, jpeg(64, 36)).unwrap();
        let picked = pair(Picked::File(path), Picked::Wallhaven(wallpaper(&server.address)), (7680, 2160));
        assert_eq!(picked.stem(), "pair-a+wallhaven-94x38z");
        assert_eq!(picked.wallhavens().len(), 1);
        let (shares, progress) = recorder();
        let preview = place.pictures.preview(&picked, &progress, &|| false).unwrap();
        assert_eq!((preview.size, preview.picture.size), ((7680, 2160), (3200, 900)));
        assert_eq!((server.served(), shares.lock().unwrap().last().copied()), (1, Some(1.0)));
        assert_eq!(files_in(&place.root.join("Wallpapers")), Vec::<String>::new(), "a preview saves nothing");
    }

    #[test]
    fn an_older_crop_goes_unless_another_monitor_shows_it() {
        let shown_elsewhere = "wallhaven-94x38z-fit-1x1-0-0-1x1.jpg";
        let place = place(&format!("{}/Wallpapers/wallhaven/{shown_elsewhere}", "ROOT"));
        let folder = place.root.join("Wallpapers/wallhaven");
        fs::create_dir_all(&folder).unwrap();
        let old = "wallhaven-94x38z-fit-2x2-0-0-2x2.jpg";
        for name in [shown_elsewhere, old] {
            fs::write(folder.join(name), b"x").unwrap();
        }
        // The stand-in answers with a path under ROOT; point it at this folder.
        let script =
            fs::read_to_string(place.root.join("noctalia")).unwrap().replace("ROOT", &place.root.to_string_lossy());
        fs::write(place.root.join("noctalia"), script).unwrap();
        let server = PictureServer::start(jpeg(64, 48));
        let (_, progress) = recorder();
        let picked = Picked::Wallhaven(wallpaper(&server.address));
        let applied = place.pictures.apply(
            &picked,
            Fit::Crop(Crop::default(), screen(32, 18)),
            &["HDMI-A-1".to_owned()],
            &progress,
        );
        let new = applied.unwrap().path.file_name().unwrap().to_string_lossy().into_owned();
        let mut wanted = vec![new, shown_elsewhere.to_owned()];
        wanted.sort();
        assert_eq!(files_in(&folder), wanted);
    }

    #[test]
    fn a_preview_tells_the_pictures_own_size_and_closing_it_drops_the_download() {
        let place = place("");
        let server = PictureServer::start(jpeg(64, 48));
        let (_, progress) = recorder();
        let wallpaper = wallpaper(&server.address);
        let preview = place.pictures.preview(&Picked::Wallhaven(wallpaper.clone()), &progress, &|| false).unwrap();
        assert_eq!((preview.size, preview.picture.size), ((64, 48), (64, 48)));
        // Applied from the preview, it is not fetched again.
        place.pictures.preview(&Picked::Wallhaven(wallpaper.clone()), &progress, &|| false).unwrap();
        assert_eq!(server.served(), 1);
        place.pictures.discard(&wallpaper.id);
        assert!(files_in(&place.root.join("cache/full")).is_empty());
    }

    #[test]
    fn a_download_ends_told_as_whole_even_when_its_size_was_wrong() {
        let place = place("");
        let bytes = jpeg(640, 480);
        let server = PictureServer::start_unsized(bytes.clone());
        let mut wallpaper = wallpaper(&server.address);
        // Wallhaven's size for it is twice what comes, so the steps stop near half.
        wallpaper.file_size = 2 * bytes.len() as u64;
        let (shares, progress) = recorder();
        place.pictures.preview(&Picked::Wallhaven(wallpaper), &progress, &|| false).unwrap();
        let shares = shares.lock().unwrap();
        assert!(shares[..shares.len() - 1].iter().all(|share| *share <= 0.5 + 0.01), "{shares:?}");
        assert_eq!(shares.last(), Some(&1.0));
    }

    #[test]
    fn a_picture_that_cannot_be_fetched_or_read_says_so() {
        let place = place("");
        let (_, progress) = recorder();
        let mut missing = wallpaper(&fake_server::FakeServer::closed_address());
        missing.id = "gone12".to_owned();
        let problem = place.pictures.preview(&Picked::Wallhaven(missing), &progress, &|| false).err().unwrap();
        assert!(problem.starts_with("Could not fetch the wallpaper"), "{problem}");
        let broken = place.root.join("broken.jpg");
        fs::write(&broken, b"no").unwrap();
        let problem =
            place.pictures.apply(&Picked::File(broken), Fit::Crop(Crop::default(), screen(4, 4)), &[], &progress);
        assert!(problem.unwrap_err().starts_with("Could not decode"));
    }

    #[test]
    fn pictures_are_deleted_and_put_back_last_first_but_never_the_one_on_screen() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_owned();
        let [a, b, shown] = ["a.jpg", "b.jpg", "shown.jpg"].map(|name| root.join(name));
        for path in [&a, &b, &shown] {
            fs::write(path, jpeg(8, 8)).unwrap();
        }
        let Place { pictures, _folder, .. } = place(&shown.to_string_lossy());
        let trash = pictures.trash.clone();
        let (jobs, inbox) = channel();
        for path in [&a, &b, &shown] {
            jobs.send(Job::Delete { path: path.clone(), monitors: vec!["DP-1".to_owned()] }).unwrap();
        }
        for _ in 0..3 {
            jobs.send(Job::Undelete).unwrap();
        }
        drop(jobs);
        let said = RefCell::new(Vec::new());
        pictures.serve(&inbox, |reply| {
            said.borrow_mut().push(match reply {
                Reply::Deleted(Ok(path)) => {
                    assert!(!path.exists());
                    format!("deleted {}", path.file_name().unwrap().display())
                }
                Reply::Undeleted(Ok(path)) => {
                    assert!(path.exists());
                    format!("back {}", path.file_name().unwrap().display())
                }
                Reply::Deleted(Err(problem)) | Reply::Undeleted(Err(problem)) => problem,
                _ => panic!("another answer"),
            });
            true
        });
        assert_eq!(
            said.into_inner(),
            [
                "deleted a.jpg",
                "deleted b.jpg",
                "DP-1 shows this picture: set another one before deleting it",
                "back b.jpg",
                "back a.jpg",
                "Nothing was deleted since rWalls started",
            ]
        );
        assert_eq!(files_in(&trash.join("files")), Vec::<String>::new());
    }

    #[test]
    fn the_threads_answer_searches_listings_and_screens() {
        let folder = tempfile::tempdir().unwrap();
        let (noctalia, _) = stand_in(folder.path(), "/walls/now.jpg");
        let server = fake_server::FakeServer::start(vec![fake_server::Reply::json(
            200,
            json!({ "data": [], "meta": { "last_page": 3 } }),
        )]);
        let wallpapers = folder.path().join("Wallpapers");
        fs::create_dir_all(&wallpapers).unwrap();
        fs::write(wallpapers.join("a.jpg"), jpeg(8, 8)).unwrap();
        let named = |name: &str| {
            fs::write(folder.path().join(name), jpeg(64, 36)).unwrap();
            Picture {
                path: folder.path().join(name),
                name: name.to_owned(),
                folder: String::new(),
                modified: std::time::SystemTime::UNIX_EPOCH,
                bytes: 1,
            }
        };
        let two = vec![named("nord-1-a.jpg"), named("nord-2-b.jpg")];
        let setup = Setup {
            address: server.address(),
            api_key: String::new(),
            wallhaven: wallpapers.join("wallhaven"),
            joined: wallpapers.join("ultrawide"),
            folder: wallpapers,
            full: folder.path().join("full"),
            thumbnails: folder.path().join("thumbnails"),
            trash: folder.path().join("Trash"),
            noctalia,
            monitors: Box::new(|| Ok(vec![Monitor { name: "DP-1".to_owned(), width: 2560, height: 1440 }])),
        };
        let worker = spawn(setup, || {});
        worker.requests.send(Request::Screens).unwrap();
        worker.requests.send(Request::ListLocal).unwrap();
        let mut search = Search::new(&Config::default().wallhaven);
        search.ratio = "monitor".to_owned();
        worker.requests.send(Request::Search { generation: 7, search }).unwrap();
        let wait = || worker.replies.recv_timeout(Duration::from_secs(20)).unwrap();
        let Reply::Screens { monitors, showing } = wait() else { panic!("not the screens") };
        assert_eq!((monitors.unwrap()[0].width, showing), (2560, Some(PathBuf::from("/walls/now.jpg"))));
        let Reply::Local(pictures) = wait() else { panic!("not the folder") };
        assert_eq!(pictures.unwrap()[0].name, "a.jpg");
        let Reply::Found { generation, page } = wait() else { panic!("not the search") };
        assert_eq!((generation, page.unwrap().pages), (7, 3));
        assert!(server.requests()[0].target.ends_with("&ratios=16x9"), "the focused monitor's ratio");
        worker.requests.send(Request::Pairs { generation: 3, pictures: two, size: (320, 90) }).unwrap();
        let Reply::Pairs { generation, suggestions, .. } = wait() else { panic!("not the pairs") };
        assert_eq!((generation, suggestions.len()), (3, 1));
        assert_eq!(files_in(&folder.path().join("thumbnails")).len(), 2, "compared by the thumbnails the grid keeps");
    }
}
