//! The open PDF, on a thread of its own. One thread holds the document and does
//! all of PDFium's work, so drawing a heavy page or searching a long book never
//! holds up the window. The window asks with a `Request`; answers come back as
//! a `Reply`, each followed by a call to `wake` so the window sees it at once.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use anyhow::{Result, anyhow};
use eframe::egui::ColorImage;
use pdfium_render::prelude::*;

use crate::layout::Rotation;

/// PDFium's file, and the script that downloads it into `pdfium` in this
/// folder, where a development build and the tests find it.
#[cfg(windows)]
const LIBRARY: &str = "pdfium.dll";
#[cfg(windows)]
const GET_PDFIUM: &str = "get-pdfium.ps1";
#[cfg(target_os = "linux")]
const LIBRARY: &str = "libpdfium.so";
#[cfg(target_os = "linux")]
const GET_PDFIUM: &str = "get-pdfium.sh";

/// A page's size in PDF points, upright.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

/// Part of a page, as fractions of the upright page from its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// One place the searched-for text was found. Text that wraps onto a second
/// line covers two areas.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub page: usize,
    pub areas: Vec<Area>,
}

/// One entry of the document's table of contents, which PDF calls its
/// outline. The outline is a tree; it is kept flat, in its own order, with each
/// heading naming its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    pub title: String,
    /// Zero for the top level.
    pub level: usize,
    pub parent: Option<usize>,
    /// `None` for a heading that leads nowhere in this document, such as one
    /// that opens a web address; it is listed but cannot be jumped to.
    pub page: Option<usize>,
    /// How far down the upright page it starts, as a fraction of the page;
    /// `None` for the top of the page.
    pub top: Option<f32>,
}

/// More headings than this is a broken outline, perhaps one that loops.
const MOST_HEADINGS: usize = 20_000;
/// Deeper than this is a broken outline too.
const DEEPEST: usize = 32;

/// One picture of a page: which page, how many pixels, which way up, and
/// whether its colours are inverted for reading in the dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Picture {
    pub page: usize,
    pub width: u32,
    pub height: u32,
    pub rotation: Rotation,
    pub dark: bool,
}

pub enum Request {
    /// Opens `path` in place of any open document. Replies about it carry
    /// `generation`, so the window can drop late ones about an older document.
    Open { path: PathBuf, generation: u64 },
    /// Replaces the pictures still to be drawn; the first is drawn first.
    Draw(Vec<Picture>),
    /// Finds every place `text` appears. Lowercase text matches either case.
    Search(String),
    /// Gives up the search under way, which would otherwise read every page
    /// of a long book for an answer nobody waits for.
    StopSearch,
}

pub enum Reply {
    Opened { generation: u64, pages: Vec<PageSize>, outline: Vec<Heading> },
    NotOpened { generation: u64, problem: String },
    Drawn { generation: u64, picture: Picture, image: ColorImage },
    Found { generation: u64, text: String, matches: Vec<Match> },
}

/// Starts the document thread. It ends once the returned sender is dropped.
pub fn spawn(wake: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Reply>) {
    let (requests, inbox) = channel();
    let (outbox, replies) = channel();
    thread::spawn(move || Worker::new(outbox, Box::new(wake)).run(&inbox));
    (requests, replies)
}

/// PDFium is loaded once per process and shared; it serialises its own calls.
fn pdfium() -> Result<&'static Pdfium, String> {
    static PDFIUM: OnceLock<Result<Pdfium, String>> = OnceLock::new();
    PDFIUM.get_or_init(load_pdfium).as_ref().map_err(Clone::clone)
}

/// Next to the program when installed, else where the download script put it.
fn load_pdfium() -> Result<Pdfium, String> {
    let beside_program = std::env::current_exe().ok().and_then(|program| Some(program.parent()?.join(LIBRARY)));
    let downloaded = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdfium").join(LIBRARY);
    let found = beside_program.into_iter().chain([downloaded]).find(|path| path.exists());
    let path = found.ok_or_else(|| format!("{LIBRARY} is missing: run {GET_PDFIUM} or the install script"))?;
    let bindings =
        Pdfium::bind_to_library(&path).map_err(|error| format!("{} did not load: {error}", path.display()))?;
    Ok(Pdfium::new(bindings))
}

struct Search {
    text: String,
    options: PdfSearchOptions,
    next_page: usize,
    matches: Vec<Match>,
}

struct Worker {
    replies: Sender<Reply>,
    wake: Box<dyn Fn() + Send>,
    document: Option<PdfDocument<'static>>,
    generation: u64,
    to_draw: VecDeque<Picture>,
    search: Option<Search>,
}

impl Worker {
    fn new(replies: Sender<Reply>, wake: Box<dyn Fn() + Send>) -> Self {
        Self { replies, wake, document: None, generation: 0, to_draw: VecDeque::new(), search: None }
    }

    /// Takes in everything that has arrived before each piece of work, so the
    /// work is never for a view the window has already left.
    fn run(mut self, inbox: &Receiver<Request>) {
        loop {
            loop {
                match inbox.try_recv() {
                    Ok(request) => self.take(request),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            if !self.work() {
                match inbox.recv() {
                    Ok(request) => self.take(request),
                    Err(_) => return,
                }
            }
        }
    }

    fn take(&mut self, request: Request) {
        match request {
            Request::Open { path, generation } => self.open(&path, generation),
            Request::Draw(pictures) => self.to_draw = pictures.into(),
            Request::Search(text) => self.start_search(text),
            Request::StopSearch => self.search = None,
        }
    }

    fn open(&mut self, path: &Path, generation: u64) {
        self.generation = generation;
        self.to_draw.clear();
        self.search = None;
        self.document = None;
        let opened = pdfium().map_err(|problem| anyhow!(problem)).and_then(|pdfium| open(pdfium, path));
        match opened {
            Ok((document, pages)) => {
                let outline = outline(&document);
                self.document = Some(document);
                self.reply(Reply::Opened { generation, pages, outline });
            }
            Err(problem) => self.reply(Reply::NotOpened { generation, problem: problem.to_string() }),
        }
    }

    fn start_search(&mut self, text: String) {
        // Like Vim's smartcase: lowercase finds either case, a capital means exactly this.
        let match_case = text.chars().any(char::is_uppercase);
        let options = PdfSearchOptions::new().match_case(match_case);
        self.search = Some(Search { text, options, next_page: 0, matches: Vec::new() });
    }

    /// Draws one picture, or searches one page. False when there is nothing to do.
    fn work(&mut self) -> bool {
        let Some(document) = &self.document else { return false };
        if let Some(picture) = self.to_draw.pop_front() {
            // A page that cannot be drawn stays blank; asking again would fail again.
            if let Ok(image) = draw(document, picture) {
                self.reply(Reply::Drawn { generation: self.generation, picture, image });
            }
            return true;
        }
        let Some(search) = &mut self.search else { return false };
        let pages = document.pages().len() as usize;
        if search.next_page < pages {
            // A page whose text cannot be read has nothing to find.
            if let Ok(found) = search_page(document, search.next_page, &search.text, &search.options) {
                search.matches.extend(found);
            }
            search.next_page += 1;
            return true;
        }
        let Search { text, matches, .. } = self.search.take().expect("checked above");
        self.reply(Reply::Found { generation: self.generation, text, matches });
        true
    }

    fn reply(&self, reply: Reply) {
        if self.replies.send(reply).is_ok() {
            (self.wake)();
        }
    }
}

fn open(pdfium: &'static Pdfium, path: &Path) -> Result<(PdfDocument<'static>, Vec<PageSize>)> {
    // Read whole into memory: PDFium reads a file only as it needs each part,
    // so one rewritten in place, as pdflatex does, would be read at the old
    // offsets and its pages left blank until a reload.
    let document = pdfium.load_pdf_from_byte_vec(std::fs::read(path)?, None)?;
    let pages = document.pages();
    let sizes = (0..pages.len())
        .map(|index| {
            let rect = pages.page_size(index)?;
            Ok(PageSize { width: rect.width().value, height: rect.height().value })
        })
        .collect::<Result<_>>()?;
    Ok((document, sizes))
}

/// The table of contents, or nothing for a document without one.
fn outline(document: &PdfDocument) -> Vec<Heading> {
    let mut headings = Vec::new();
    add_headings(document, document.bookmarks().root(), 0, None, &mut headings);
    headings
}

/// Adds `first`, its siblings after it and all their children, in order.
fn add_headings(
    document: &PdfDocument,
    first: Option<PdfBookmark>,
    level: usize,
    parent: Option<usize>,
    headings: &mut Vec<Heading>,
) {
    let mut next = first;
    while let Some(bookmark) = next {
        if headings.len() >= MOST_HEADINGS {
            return;
        }
        let index = headings.len();
        let (page, top) = place_of(document, &bookmark).unwrap_or((None, None));
        let title = tidy_title(&bookmark.title().unwrap_or_default());
        headings.push(Heading { title, level, parent, page, top });
        if level + 1 < DEEPEST {
            add_headings(document, bookmark.first_child(), level + 1, Some(index), headings);
        }
        next = bookmark.next_sibling();
    }
}

/// The page a heading leads to and how far down it. Most outlines name the
/// place directly; others through an action that goes there.
fn place_of(document: &PdfDocument, bookmark: &PdfBookmark) -> Option<(Option<usize>, Option<f32>)> {
    let action = bookmark.action();
    let destination = match bookmark.destination() {
        Some(destination) => destination,
        None => action.as_ref()?.as_local_destination_action()?.destination().ok()?,
    };
    let page = destination.page_index().ok()?;
    let top = match destination.view_settings() {
        Ok(
            PdfDestinationViewSettings::SpecificCoordinatesAndZoom(_, Some(y), _)
            | PdfDestinationViewSettings::FitPageHorizontallyToWindow(Some(y))
            | PdfDestinationViewSettings::FitBoundsHorizontallyToWindow(Some(y)),
        ) => Some(y),
        Ok(PdfDestinationViewSettings::FitPageToRectangle(rect)) => Some(rect.top()),
        _ => None,
    };
    let bounds = document.pages().page_size(page).ok()?;
    let height = bounds.height().value.max(f32::EPSILON);
    let top = top.map(|y| ((bounds.top().value - y.value) / height).clamp(0.0, 1.0));
    Some((Some(page as usize), top))
}

/// Titles often carry line breaks or tabs from the program that wrote them.
fn tidy_title(title: &str) -> String {
    let words = title.split(|character: char| character.is_whitespace() || character.is_control());
    let title = words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    if title.is_empty() { "Untitled".to_owned() } else { title }
}

fn draw(document: &PdfDocument, picture: Picture) -> Result<ColorImage> {
    let page = document.pages().get(page_index(picture.page)?)?;
    let (width, height) = (pixels(picture.width)?, pixels(picture.height)?);
    // The fixed size is the turned page's, so PDFium turns the page to fill it.
    let config = PdfRenderConfig::new().set_fixed_size(width, height).rotate(turn(picture.rotation), false);
    let mut rgba = page.render_with_config(&config)?.as_rgba_bytes();
    if picture.dark {
        invert(&mut rgba);
    }
    Ok(ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &rgba))
}

fn search_page(document: &PdfDocument, index: usize, text: &str, options: &PdfSearchOptions) -> Result<Vec<Match>> {
    let page = document.pages().get(page_index(index)?)?;
    let bounds = page.page_size();
    let page_text = page.text()?;
    let search = page_text.search(text, options)?;
    let matches = search
        .iter(PdfSearchDirection::SearchForward)
        .map(|segments| Match {
            page: index,
            areas: segments.iter().map(|segment| area(segment.bounds(), bounds)).collect(),
        })
        .collect();
    Ok(matches)
}

/// `rect`, in the page's own coordinates (from the bottom-left, upwards), as
/// fractions of the page from its top-left corner.
fn area(rect: PdfRect, page: PdfRect) -> Area {
    let (width, height) = (page.width().value.max(f32::EPSILON), page.height().value.max(f32::EPSILON));
    let across = |x: PdfPoints| ((x.value - page.left().value) / width).clamp(0.0, 1.0);
    let down = |y: PdfPoints| ((page.top().value - y.value) / height).clamp(0.0, 1.0);
    Area { left: across(rect.left()), top: down(rect.top()), right: across(rect.right()), bottom: down(rect.bottom()) }
}

/// Dark pages: every colour flipped, so white paper turns black and black
/// text turns white.
fn invert(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        for channel in &mut pixel[..3] {
            *channel = 255 - *channel;
        }
    }
}

fn turn(rotation: Rotation) -> PdfPageRenderRotation {
    match rotation {
        Rotation::Upright => PdfPageRenderRotation::None,
        Rotation::Right => PdfPageRenderRotation::Degrees90,
        Rotation::UpsideDown => PdfPageRenderRotation::Degrees180,
        Rotation::Left => PdfPageRenderRotation::Degrees270,
    }
}

fn page_index(page: usize) -> Result<PdfPageIndex> {
    PdfPageIndex::try_from(page).map_err(|_| anyhow!("there is no page {page}"))
}

fn pixels(count: u32) -> Result<Pixels> {
    Pixels::try_from(count).map_err(|_| anyhow!("{count} pixels is too many"))
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use super::*;

    /// Writes a PDF with one line of text near the top-left corner of each
    /// page, `lines[0]` on the first page and so on, for tests to open.
    pub fn write_pdf(path: &Path, lines: &[&str]) {
        let pdfium = pdfium().unwrap_or_else(|problem| panic!("PDFium is needed for these tests: {problem}"));
        let mut document = pdfium.create_new_pdf().unwrap();
        let font = document.fonts_mut().helvetica();
        for line in lines {
            let mut page = document.pages_mut().create_page_at_end(PdfPagePaperSize::a4()).unwrap();
            let top = page.height() - PdfPoints::new(72.0);
            page.objects_mut()
                .create_text_object(PdfPoints::new(72.0), top, *line, font, PdfPoints::new(24.0))
                .unwrap();
        }
        document.save_to_file(path).unwrap();
    }

    /// Where a heading of `write_pdf_with_outline` leads.
    #[derive(Clone, Copy)]
    pub enum Target {
        Nowhere,
        /// A page and how far below its top edge, in points, named directly.
        Place(usize, f32),
        /// The same, through a GoTo action as some programs write it.
        Action(usize, f32),
        /// A page, with no place on it.
        Page(usize),
    }

    /// Writes a PDF of `pages` blank letter-sized pages with a table of
    /// contents. PDFium cannot add one, so the file is written by hand; each
    /// heading is its level, its title and where it leads.
    pub fn write_pdf_with_outline(path: &Path, pages: usize, headings: &[(usize, &str, Target)]) {
        const HEIGHT: f32 = 792.0;
        let page_object = |page: usize| 4 + page;
        let heading_object = |index: usize| 4 + pages + index;
        let parent_of = |index: usize| (0..index).rev().find(|&other| headings[other].0 < headings[index].0);
        let children =
            |parent: Option<usize>| (0..headings.len()).filter(|&index| parent_of(index) == parent).collect::<Vec<_>>();
        let first_and_last = |kids: &[usize]| match (kids.first(), kids.last()) {
            (Some(first), Some(last)) => {
                format!(
                    " /First {} 0 R /Last {} 0 R /Count {}",
                    heading_object(*first),
                    heading_object(*last),
                    kids.len()
                )
            }
            _ => String::new(),
        };
        let kids = (0..pages).map(|page| format!("{} 0 R", page_object(page))).collect::<Vec<_>>().join(" ");
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>".to_owned(),
            format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"),
            format!("<< /Type /Outlines{} >>", first_and_last(&children(None))),
        ];
        objects.extend((0..pages).map(|_| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 {HEIGHT}] >>")));
        for (index, (_, title, target)) in headings.iter().enumerate() {
            let parent = parent_of(index);
            let siblings = children(parent);
            let at = siblings.iter().position(|&other| other == index).unwrap();
            let title: String = title.encode_utf16().map(|unit| format!("{unit:04X}")).collect();
            let mut entry = format!("<< /Title <FEFF{title}> /Parent {} 0 R", parent.map_or(3, heading_object));
            if at > 0 {
                entry += &format!(" /Prev {} 0 R", heading_object(siblings[at - 1]));
            }
            if let Some(next) = siblings.get(at + 1) {
                entry += &format!(" /Next {} 0 R", heading_object(*next));
            }
            entry += &first_and_last(&children(Some(index)));
            entry += &match *target {
                Target::Nowhere => String::new(),
                Target::Place(page, down) => format!(" /Dest [{} 0 R /XYZ 0 {} 0]", page_object(page), HEIGHT - down),
                Target::Action(page, down) => {
                    format!(" /A << /S /GoTo /D [{} 0 R /XYZ 0 {} 0] >>", page_object(page), HEIGHT - down)
                }
                Target::Page(page) => format!(" /Dest [{} 0 R /Fit]", page_object(page)),
            };
            objects.push(entry + " >>");
        }
        let mut file = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(file.len());
            file.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).bytes());
        }
        let table = file.len();
        file.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            file.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        let size = objects.len() + 1;
        file.extend(format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n").bytes());
        std::fs::write(path, file).unwrap();
    }

    /// A document's pages and its table of contents, or why it did not open.
    pub type Opened = Result<(Vec<PageSize>, Vec<Heading>), String>;

    /// An open document thread and its replies.
    pub struct DocumentThread {
        pub requests: Sender<Request>,
        replies: Receiver<Reply>,
    }

    impl DocumentThread {
        pub fn new(path: &Path) -> (Self, Result<Vec<PageSize>, String>) {
            let (thread, opened) = Self::open(path);
            (thread, opened.map(|(pages, _)| pages))
        }

        /// Opens `path` and returns its pages and its table of contents.
        pub fn open(path: &Path) -> (Self, Opened) {
            let (requests, replies) = spawn(|| {});
            requests.send(Request::Open { path: path.to_owned(), generation: 1 }).unwrap();
            let thread = Self { requests, replies };
            let opened = match thread.next() {
                Reply::Opened { pages, outline, .. } => Ok((pages, outline)),
                Reply::NotOpened { problem, .. } => Err(problem),
                _ => panic!("expected an answer to opening"),
            };
            (thread, opened)
        }

        pub fn next(&self) -> Reply {
            self.replies.recv_timeout(Duration::from_secs(30)).expect("the document thread went quiet")
        }

        fn draw(&self, picture: Picture) -> ColorImage {
            self.requests.send(Request::Draw(vec![picture])).unwrap();
            match self.next() {
                Reply::Drawn { picture: drawn, image, .. } if drawn == picture => image,
                _ => panic!("expected the picture"),
            }
        }

        fn search(&self, text: &str) -> Vec<Match> {
            self.requests.send(Request::Search(text.to_owned())).unwrap();
            match self.next() {
                Reply::Found { text: found, matches, .. } if found == text => matches,
                _ => panic!("expected search results"),
            }
        }
    }

    fn sample(lines: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.pdf");
        write_pdf(&path, lines);
        (folder, path)
    }

    fn picture(page: usize, width: u32, height: u32) -> Picture {
        Picture { page, width, height, rotation: Rotation::Upright, dark: false }
    }

    /// Whether any pixel in the given share of the picture is darker than paper.
    fn has_ink(image: &ColorImage, columns: std::ops::Range<f32>, rows: std::ops::Range<f32>) -> bool {
        let [width, height] = image.size;
        let (x0, x1) = ((columns.start * width as f32) as usize, (columns.end * width as f32) as usize);
        let (y0, y1) = ((rows.start * height as f32) as usize, (rows.end * height as f32) as usize);
        (y0..y1).any(|y| (x0..x1).any(|x| image.pixels[y * width + x].r() < 128))
    }

    #[test]
    fn opening_reports_every_page_and_its_size() {
        let (_folder, path) = sample(&["one", "two", "three"]);
        let (_opened, pages) = DocumentThread::new(&path);
        let pages = pages.unwrap();
        assert_eq!(pages.len(), 3);
        let a4 = pages[0];
        assert!((a4.width - 595.0).abs() < 1.0 && (a4.height - 842.0).abs() < 1.0, "{a4:?}");
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_reported_not_opened() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.pdf");
        std::fs::write(&path, "just some text").unwrap();
        let (_opened, pages) = DocumentThread::new(&path);
        assert!(pages.is_err());
        let (_opened, missing) = DocumentThread::new(&folder.path().join("missing.pdf"));
        assert!(missing.is_err());
    }

    #[test]
    fn a_page_is_drawn_at_the_size_asked_for_with_its_text_where_it_was_put() {
        let (_folder, path) = sample(&["Hello rPDF"]);
        let (opened, _) = DocumentThread::new(&path);
        let image = opened.draw(picture(0, 300, 424));
        assert_eq!(image.size, [300, 424]);
        assert!(has_ink(&image, 0.0..0.6, 0.0..0.2), "the line sits near the top-left");
        assert!(!has_ink(&image, 0.0..1.0, 0.5..1.0), "the bottom half is blank paper");
    }

    #[test]
    fn a_turned_page_carries_its_text_round_with_it() {
        let (_folder, path) = sample(&["Hello rPDF"]);
        let (opened, _) = DocumentThread::new(&path);
        let turned = Picture { rotation: Rotation::Right, ..picture(0, 424, 300) };
        let image = opened.draw(turned);
        assert_eq!(image.size, [424, 300]);
        assert!(has_ink(&image, 0.8..1.0, 0.0..0.6), "turned right, the line runs down the right side");
        assert!(!has_ink(&image, 0.0..0.5, 0.0..1.0), "and the left half is blank");
    }

    #[test]
    fn dark_pages_are_drawn_inverted() {
        let (_folder, path) = sample(&["Hello rPDF"]);
        let (opened, _) = DocumentThread::new(&path);
        let image = opened.draw(Picture { dark: true, ..picture(0, 300, 424) });
        let corner = image.pixels[image.size[0] * image.size[1] - 1];
        assert_eq!((corner.r(), corner.g(), corner.b()), (0, 0, 0), "paper turns black");
    }

    #[test]
    fn search_finds_text_on_any_page_with_its_place() {
        let (_folder, path) = sample(&["first page", "the needle is here", "last page"]);
        let (opened, _) = DocumentThread::new(&path);
        let matches = opened.search("needle");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].page, 1);
        let area = matches[0].areas[0];
        assert!(area.left > 0.0 && area.right < 0.8 && area.left < area.right, "{area:?}");
        assert!(area.top > 0.0 && area.bottom < 0.2 && area.top < area.bottom, "near the top: {area:?}");
    }

    #[test]
    fn lowercase_search_ignores_case_and_a_capital_does_not() {
        let (_folder, path) = sample(&["Page one", "page two"]);
        let (opened, _) = DocumentThread::new(&path);
        assert_eq!(opened.search("page").len(), 2);
        assert_eq!(opened.search("Page").len(), 1);
        assert!(opened.search("absent").is_empty());
    }

    #[test]
    fn a_file_rewritten_after_opening_still_shows_what_was_opened() {
        let (_folder, path) = sample(&["first page", "second page", "the needle is here"]);
        let (opened, _) = DocumentThread::new(&path);
        // As pdflatex does: the same file cut short and written again.
        std::fs::write(&path, b"%PDF-1.7\nnot yet finished").unwrap();
        assert_eq!(opened.search("needle").len(), 1);
        assert!(has_ink(&opened.draw(picture(2, 300, 424)), 0.0..0.6, 0.0..0.2));
    }

    #[test]
    fn a_stopped_search_never_answers() {
        let lines = vec!["no match here"; 300];
        let (_folder, path) = sample(&lines);
        let (opened, _) = DocumentThread::new(&path);
        opened.requests.send(Request::Search("needle".to_owned())).unwrap();
        opened.requests.send(Request::StopSearch).unwrap();
        opened.requests.send(Request::Draw(vec![picture(0, 50, 70)])).unwrap();
        assert!(matches!(opened.next(), Reply::Drawn { .. }));
        assert!(opened.replies.recv_timeout(Duration::from_secs(2)).is_err(), "no answer to the stopped search");
    }

    #[test]
    fn a_new_open_drops_the_old_documents_work() {
        let (_folder, first) = sample(&["one"]);
        let (_other, second) = sample(&["a", "b"]);
        let (opened, _) = DocumentThread::new(&first);
        opened.requests.send(Request::Draw(vec![picture(0, 50, 70)])).unwrap();
        opened.requests.send(Request::Open { path: second, generation: 2 }).unwrap();
        // Whatever was drawn for the first document says so; then the second opens.
        loop {
            match opened.next() {
                Reply::Drawn { generation, .. } => assert_eq!(generation, 1),
                Reply::Opened { generation, pages, .. } => {
                    assert_eq!((generation, pages.len()), (2, 2));
                    break;
                }
                _ => panic!("unexpected reply"),
            }
        }
    }

    fn outline_of(pages: usize, headings: &[(usize, &str, Target)]) -> Vec<Heading> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("outline.pdf");
        write_pdf_with_outline(&path, pages, headings);
        let (_opened, opened) = DocumentThread::open(&path);
        opened.unwrap().1
    }

    fn heading(title: &str, level: usize, parent: Option<usize>, page: usize, top: Option<f32>) -> Heading {
        Heading { title: title.to_owned(), level, parent, page: Some(page), top }
    }

    #[test]
    fn the_table_of_contents_is_read_in_order_with_levels_pages_and_places() {
        let outline = outline_of(
            3,
            &[
                (0, "Introduction", Target::Place(0, 0.0)),
                (0, "Methods", Target::Place(1, 198.0)),
                (1, "Samples", Target::Action(1, 396.0)),
                (2, "Storage", Target::Page(2)),
                (1, "Analysis", Target::Place(2, 594.0)),
                (0, "Results", Target::Place(2, 792.0)),
            ],
        );
        assert_eq!(
            outline,
            [
                heading("Introduction", 0, None, 0, Some(0.0)),
                heading("Methods", 0, None, 1, Some(0.25)),
                heading("Samples", 1, Some(1), 1, Some(0.5)),
                heading("Storage", 2, Some(2), 2, None),
                heading("Analysis", 1, Some(1), 2, Some(0.75)),
                heading("Results", 0, None, 2, Some(1.0)),
            ]
        );
    }

    #[test]
    fn a_heading_that_leads_nowhere_is_still_listed() {
        let outline = outline_of(1, &[(0, "Cover", Target::Page(0)), (0, "Website", Target::Nowhere)]);
        assert_eq!(outline[1], Heading { title: "Website".to_owned(), level: 0, parent: None, page: None, top: None });
    }

    #[test]
    fn titles_keep_their_letters_and_lose_line_breaks() {
        let outline = outline_of(1, &[(0, "Chapitre\r\n 1\tDébut", Target::Page(0)), (0, "  ", Target::Page(0))]);
        assert_eq!(outline[0].title, "Chapitre 1 Début");
        assert_eq!(outline[1].title, "Untitled");
    }

    #[test]
    fn a_document_without_a_table_of_contents_has_an_empty_one() {
        let (_folder, path) = sample(&["no outline here"]);
        let (_opened, opened) = DocumentThread::open(&path);
        assert!(opened.unwrap().1.is_empty());
    }

    #[test]
    fn colours_invert_but_alpha_stays() {
        let mut rgba = vec![255, 0, 10, 255, 0, 0, 0, 128];
        invert(&mut rgba);
        assert_eq!(rgba, [0, 255, 245, 255, 255, 255, 255, 128]);
    }

    #[test]
    fn areas_are_measured_from_the_top_left_of_the_page() {
        let page = PdfRect::new_from_values(0.0, 0.0, 800.0, 600.0);
        let found = PdfRect::new_from_values(700.0, 60.0, 780.0, 300.0);
        let area = area(found, page);
        assert_eq!(area, Area { left: 0.1, top: 0.025, right: 0.5, bottom: 0.125 });
    }
}
