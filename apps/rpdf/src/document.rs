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
}

pub enum Reply {
    Opened { generation: u64, pages: Vec<PageSize> },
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
                self.document = Some(document);
                self.reply(Reply::Opened { generation, pages });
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
    let document = pdfium.load_pdf_from_file(path, None)?;
    let pages = document.pages();
    let sizes = (0..pages.len())
        .map(|index| {
            let rect = pages.page_size(index)?;
            Ok(PageSize { width: rect.width().value, height: rect.height().value })
        })
        .collect::<Result<_>>()?;
    Ok((document, sizes))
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

    /// An open document thread and its replies.
    pub struct DocumentThread {
        pub requests: Sender<Request>,
        replies: Receiver<Reply>,
    }

    impl DocumentThread {
        pub fn new(path: &Path) -> (Self, Result<Vec<PageSize>, String>) {
            let (requests, replies) = spawn(|| {});
            requests.send(Request::Open { path: path.to_owned(), generation: 1 }).unwrap();
            let thread = Self { requests, replies };
            let pages = match thread.next() {
                Reply::Opened { pages, .. } => Ok(pages),
                Reply::NotOpened { problem, .. } => Err(problem),
                _ => panic!("expected an answer to opening"),
            };
            (thread, pages)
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
                Reply::Opened { generation, pages } => {
                    assert_eq!((generation, pages.len()), (2, 2));
                    break;
                }
                _ => panic!("unexpected reply"),
            }
        }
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
