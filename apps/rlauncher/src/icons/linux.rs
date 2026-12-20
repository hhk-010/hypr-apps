//! Finds icons in the user's icon theme, as the freedesktop specification
//! describes: an app's icon is named in its desktop entry, and a file's is
//! named after its MIME type, which its extension gives, or for an extension
//! no type claims, its first bytes.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use image::imageops::{self, FilterType};
use resvg::{tiny_skia, usvg};

use super::IconPixels;
use crate::apps::linux::DesktopEntry;
use crate::paths;

/// Icons are drawn at this size and scaled down, so they stay sharp on a
/// high-DPI screen.
const ICON_SIDE: u32 = 64;
/// Desktop entries kept in search folders show their app's icon.
pub const OWN_ICON_EXTENSIONS: [&str; 1] = ["desktop"];
/// Asked for to get the one icon all folders share.
pub const FOLDER_NAME: &str = "inode/directory";
/// Themes most desktops have, after the user's own and before the last
/// resort the specification names.
const FALLBACK_THEMES: [&str; 3] = ["Adwaita", "breeze", "Papirus"];
const EXTENSIONS: [&str; 2] = ["svg", "png"];
/// The type of a file that is not text and that nothing else claims.
const DATA: &str = "application/octet-stream";
/// How much of a file is read to tell text from anything else.
const SNIFF_BYTES: usize = 512;

/// An app is asked for by its desktop entry, which names its icon.
pub fn app_icon_name(entry: &str) -> String {
    entry.to_owned()
}

/// Nothing to set up on Linux.
pub fn prepare_thread() {}

/// The icon for a desktop entry, a folder, or a file of the type `name` has.
pub fn load(name: &str) -> Option<IconPixels> {
    let path = Path::new(name);
    let file = if name.ends_with(".desktop") {
        let entry = DesktopEntry::read(path)?;
        find(&[entry.icon.as_str()])
    } else if name == FOLDER_NAME || path.is_dir() {
        find(&["folder", "inode-directory"])
    } else {
        let data = mime_data();
        let names = data.icon_names(&data.type_of(name));
        find(&names.iter().map(String::as_str).collect::<Vec<_>>())
    };
    render(&file?)
}

/// The first of `names` the theme has. A name may also be a full path.
fn find(names: &[&str]) -> Option<PathBuf> {
    let themes = themes();
    names.iter().filter(|name| !name.is_empty()).find_map(|name| {
        if name.starts_with('/') {
            return Some(PathBuf::from(name)).filter(|path| path.is_file());
        }
        themes.iter().find_map(|theme| theme.find(name)).or_else(|| unthemed(name))
    })
}

/// Icons that sit in a base folder or in `pixmaps`, outside any theme.
fn unthemed(name: &str) -> Option<PathBuf> {
    let folders = base_folders().iter().cloned().chain(std::iter::once(PathBuf::from("/usr/share/pixmaps")));
    folders
        .flat_map(|folder| EXTENSIONS.map(|extension| folder.join(format!("{name}.{extension}"))))
        .find(|file| file.is_file())
}

/// Draws an SVG at the icon size, or reads a PNG and scales it down, into
/// premultiplied RGBA.
fn render(file: &Path) -> Option<IconPixels> {
    let data = fs::read(file).ok()?;
    if file.extension().is_some_and(|extension| extension == "svg" || extension == "svgz") {
        return render_svg(&data);
    }
    let mut image = image::load_from_memory(&data).ok()?.into_rgba8();
    if image.width() > ICON_SIDE || image.height() > ICON_SIDE {
        let scale = f64::from(ICON_SIDE) / f64::from(image.width().max(image.height()));
        let (width, height) = (f64::from(image.width()) * scale, f64::from(image.height()) * scale);
        image = imageops::resize(
            &image,
            (width.round() as u32).max(1),
            (height.round() as u32).max(1),
            FilterType::Lanczos3,
        );
    }
    let (width, height) = (image.width() as usize, image.height() as usize);
    Some(IconPixels { width, height, rgba: premultiply(image.into_raw()) })
}

fn render_svg(data: &[u8]) -> Option<IconPixels> {
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let size = tree.size();
    let scale = ICON_SIDE as f32 / size.width().max(size.height());
    let mut pixmap = tiny_skia::Pixmap::new(ICON_SIDE, ICON_SIDE)?;
    let (left, top) =
        ((ICON_SIDE as f32 - size.width() * scale) / 2.0, (ICON_SIDE as f32 - size.height() * scale) / 2.0);
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(left, top);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let side = ICON_SIDE as usize;
    Some(IconPixels { width: side, height: side, rgba: pixmap.take() })
}

fn premultiply(mut rgba: Vec<u8>) -> Vec<u8> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    rgba
}

/// Where icon themes live: `~/.icons` for old programs' sake, then `icons`
/// in each XDG data folder.
fn base_folders() -> &'static [PathBuf] {
    static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        let user = paths::xdg_folder("XDG_DATA_HOME", ".local/share");
        let system = env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
        let system = system.unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        let data = std::iter::once(user).chain(system.split(':').filter(|dir| dir.starts_with('/')).map(PathBuf::from));
        let home_icons = PathBuf::from(paths::user_folder()).join(".icons");
        std::iter::once(home_icons).chain(data.map(|dir| dir.join("icons"))).filter(|dir| dir.is_dir()).collect()
    })
}

/// The user's themes, the themes they inherit from, a few common ones, and
/// `hicolor`, which every app installs into. Read once per run.
fn themes() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        let mut wanted = user_themes();
        wanted.extend(FALLBACK_THEMES.map(str::to_owned));
        wanted.push("hicolor".to_owned());
        let mut themes: Vec<Theme> = Vec::new();
        while let Some(name) = (!wanted.is_empty()).then(|| wanted.remove(0)) {
            if themes.iter().any(|theme| theme.name == name) {
                continue;
            }
            let Some(theme) = Theme::read(&name) else { continue };
            // A theme's parents come straight after it, before the fallbacks.
            for (index, parent) in theme.inherits.iter().enumerate() {
                wanted.insert(index, parent.clone());
            }
            themes.push(theme);
        }
        themes
    })
}

/// The themes the user chose, asked of the places desktops keep them.
fn user_themes() -> Vec<String> {
    let from_gsettings = || {
        let output =
            Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "icon-theme"]).output().ok()?;
        let name = String::from_utf8(output.stdout).ok()?.trim().trim_matches('\'').to_owned();
        Some(name).filter(|name| output.status.success() && !name.is_empty())
    };
    named_themes(from_gsettings(), &paths::xdg_folder("XDG_CONFIG_HOME", ".config"))
}

/// Every theme named by GNOME's settings, then GTK's own files, then KDE's
/// and qt6ct's, in that order and each once. All are kept rather than the
/// first: off GNOME its setting often names a theme that is not installed,
/// and then the next one named is what the user picked.
fn named_themes(gsettings: Option<String>, config: &Path) -> Vec<String> {
    let files = [
        ("gtk-4.0/settings.ini", "gtk-icon-theme-name"),
        ("gtk-3.0/settings.ini", "gtk-icon-theme-name"),
        ("kdeglobals", "Theme"),
        ("qt6ct/qt6ct.conf", "icon_theme"),
        ("qt5ct/qt5ct.conf", "icon_theme"),
    ];
    let from_files =
        files.iter().filter_map(|(file, key)| ini_value(&fs::read_to_string(config.join(file)).ok()?, key));
    let mut names: Vec<String> = Vec::new();
    for name in gsettings.into_iter().chain(from_files) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The first `key=value` in an INI-style file, quotes taken off.
fn ini_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        let value = value.trim().trim_matches('"');
        (name.trim() == key && !value.is_empty()).then(|| value.to_owned())
    })
}

/// One icon theme: the folders it spreads over in each base folder, each
/// with the sizes its icons are drawn for.
struct Theme {
    name: String,
    inherits: Vec<String>,
    folders: Vec<(PathBuf, Sizes)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sizes {
    size: u32,
    min: u32,
    max: u32,
    scale: u32,
}

impl Sizes {
    /// How far the folder's icons are from the wanted size: 0 when they can
    /// be drawn at it. Icons for doubled screens count at their real size.
    fn distance(&self) -> u32 {
        let (min, max) = (self.min * self.scale, self.max * self.scale);
        min.saturating_sub(ICON_SIDE) + ICON_SIDE.saturating_sub(max)
    }
}

impl Theme {
    fn read(name: &str) -> Option<Self> {
        let roots: Vec<PathBuf> =
            base_folders().iter().map(|base| base.join(name)).filter(|root| root.is_dir()).collect();
        let index = roots.iter().find_map(|root| fs::read_to_string(root.join("index.theme")).ok())?;
        let (inherits, subfolders) = parse_index(&index);
        let mut folders: Vec<(PathBuf, Sizes)> = roots
            .iter()
            .flat_map(|root| subfolders.iter().map(|(subfolder, sizes)| (root.join(subfolder), *sizes)))
            .collect();
        folders.retain(|(folder, _)| folder.is_dir());
        folders.sort_by_key(|(_, sizes)| sizes.distance());
        Some(Self { name: name.to_owned(), inherits, folders })
    }

    /// The closest in size of the theme's files for `name`.
    fn find(&self, name: &str) -> Option<PathBuf> {
        let candidates = self
            .folders
            .iter()
            .flat_map(|(folder, _)| EXTENSIONS.map(|extension| folder.join(format!("{name}.{extension}"))));
        candidates.into_iter().find(|file| file.is_file())
    }
}

/// Reads `index.theme`: the themes it inherits and the sizes of each folder
/// it lists.
fn parse_index(text: &str) -> (Vec<String>, Vec<(String, Sizes)>) {
    let mut groups: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut group = String::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            group = name.to_owned();
        } else if let Some((key, value)) = line.split_once('=') {
            groups.entry(group.clone()).or_default().insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    let main = groups.get("Icon Theme").cloned().unwrap_or_default();
    let list = |key: &str| {
        main.get(key)
            .map(|value| value.split(',').map(|item| item.trim().to_owned()).filter(|item| !item.is_empty()).collect())
            .unwrap_or_else(Vec::new)
    };
    let inherits = list("Inherits");
    let mut folders = list("Directories");
    for scaled in list("ScaledDirectories") {
        if !folders.contains(&scaled) {
            folders.push(scaled);
        }
    }
    let sized = folders.into_iter().filter_map(|folder| {
        let keys = groups.get(&folder)?;
        let number = |key: &str| keys.get(key).and_then(|value| value.parse::<u32>().ok());
        let size = number("Size")?;
        let threshold = number("Threshold").unwrap_or(2);
        let (min, max) = match keys.get("Type").map(String::as_str) {
            Some("Fixed") => (size, size),
            Some("Scalable") => (number("MinSize").unwrap_or(size), number("MaxSize").unwrap_or(size)),
            _ => (size.saturating_sub(threshold), size + threshold),
        };
        Some((folder, Sizes { size, min, max, scale: number("Scale").unwrap_or(1).max(1) }))
    });
    (inherits, sized.collect())
}

/// The parts of the shared MIME database rLauncher reads: which extension
/// is which type, the icons some types name, and which types are kinds of
/// others.
#[derive(Default)]
struct MimeData {
    /// By lowercase extension, the type with the highest weight.
    extensions: HashMap<String, (u32, String)>,
    icons: HashMap<String, String>,
    generic_icons: HashMap<String, String>,
    /// By type, the types it is a kind of: Markdown is a kind of plain text.
    parents: HashMap<String, Vec<String>>,
}

impl MimeData {
    /// The type the file's extension gives. A file whose extension no type
    /// claims, or that has none, is read: it is text or it is data.
    fn type_of(&self, file: &str) -> String {
        let name = Path::new(file).file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
        // `.tar.gz` is matched before `.gz`.
        let suffixes = name.match_indices('.').map(|(index, _)| &name[index + 1..]);
        let found = suffixes.into_iter().find_map(|suffix| self.extensions.get(suffix));
        found.map_or_else(|| sniff(Path::new(file)).to_owned(), |(_, mime)| mime.clone())
    }

    /// The theme's names for a type's icon, from the most exact: the type's
    /// own icon and the generic one it names, then the same for each type it
    /// is a kind of, so that a type the theme has no icon for borrows its
    /// parent's (Quarto shows Markdown's), and last the generic icon for its
    /// kind (`image-x-generic`).
    fn icon_names(&self, mime: &str) -> Vec<String> {
        let media = mime.split_once('/').map_or(mime, |(media, _)| media);
        let mut names = Vec::new();
        for kind in self.lineage(mime) {
            names.extend(self.icons.get(&kind).cloned());
            names.push(kind.replace('/', "-"));
            names.extend(self.generic_icons.get(&kind).cloned());
        }
        names.push(format!("{media}-x-generic"));
        names.push("text-x-generic".to_owned());
        names.push("unknown".to_owned());
        names
    }

    /// `mime`, then the types it is a kind of, the nearest first, each once.
    fn lineage(&self, mime: &str) -> Vec<String> {
        let mut kinds = vec![mime.to_owned()];
        let mut next = 0;
        while next < kinds.len() {
            for parent in self.parents.get(&kinds[next]).cloned().unwrap_or_default() {
                if !kinds.contains(&parent) {
                    kinds.push(parent);
                }
            }
            next += 1;
        }
        kinds
    }

    /// Reads `subclasses`, a type and one of its parents on each line.
    fn read_subclasses(&mut self, text: &str) {
        for (child, parent) in text.lines().filter_map(|line| line.split_once(' ')) {
            let parents = self.parents.entry(child.to_owned()).or_default();
            if !parents.iter().any(|known| known == parent) {
                parents.push(parent.to_owned());
            }
        }
    }

    fn read_globs(&mut self, text: &str) {
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split(':');
            let (Some(weight), Some(mime), Some(glob)) = (fields.next(), fields.next(), fields.next()) else {
                continue;
            };
            let Some(extension) = glob.strip_prefix("*.").filter(|extension| !extension.contains(['*', '?', '[']))
            else {
                continue;
            };
            let weight = weight.parse().unwrap_or(50);
            let entry = self.extensions.entry(extension.to_lowercase()).or_insert((0, String::new()));
            if entry.1.is_empty() || weight > entry.0 {
                *entry = (weight, mime.to_owned());
            }
        }
    }
}

/// Whether a file is text, from its first bytes. The specification falls
/// back on this when neither a name nor a magic rule gives the type; magic
/// rules are left out, since their types are almost all ones whose extension
/// already says what they are. A file that cannot be read counts as data.
fn sniff(file: &Path) -> &'static str {
    let mut head = [0; SNIFF_BYTES];
    let read = fs::File::open(file).and_then(|mut opened| opened.read(&mut head));
    match read {
        Ok(read) if looks_like_text(&head[..read]) => "text/plain",
        _ => DATA,
    }
}

/// UTF-8 with no control characters but line breaks, tabs and form feeds.
fn looks_like_text(head: &[u8]) -> bool {
    let text = match std::str::from_utf8(head) {
        Ok(text) => text,
        // The read can stop part way through a character.
        Err(error) if error.error_len().is_none() => std::str::from_utf8(&head[..error.valid_up_to()]).unwrap_or(""),
        Err(_) => return false,
    };
    !text.chars().any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t' | '\x0c'))
}

fn read_pairs(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|line| line.split_once(':')).map(|(mime, icon)| (mime.to_owned(), icon.to_owned()))
}

/// Every `mime` folder in the XDG data folders, the user's own last so that
/// it wins.
fn mime_data() -> &'static MimeData {
    static DATA: OnceLock<MimeData> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data = MimeData::default();
        let user = paths::xdg_folder("XDG_DATA_HOME", ".local/share");
        let system = env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
        let system = system.unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        let mut folders: Vec<PathBuf> =
            system.split(':').filter(|dir| dir.starts_with('/')).map(PathBuf::from).collect();
        folders.reverse();
        folders.push(user);
        for folder in folders.iter().map(|dir| dir.join("mime")) {
            data.read_globs(&fs::read_to_string(folder.join("globs2")).unwrap_or_default());
            data.icons.extend(read_pairs(&fs::read_to_string(folder.join("icons")).unwrap_or_default()));
            data.generic_icons
                .extend(read_pairs(&fs::read_to_string(folder.join("generic-icons")).unwrap_or_default()));
            data.read_subclasses(&fs::read_to_string(folder.join("subclasses")).unwrap_or_default());
        }
        data
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = "\
[Icon Theme]
Name=Test
Inherits=Adwaita,hicolor
Directories=16x16/apps,scalable/apps,48x48@2/apps
ScaledDirectories=48x48@2/apps

[16x16/apps]
Size=16
Type=Fixed

[scalable/apps]
Size=64
MinSize=8
MaxSize=512
Type=Scalable

[48x48@2/apps]
Size=48
Scale=2
Type=Threshold
";

    #[test]
    fn a_theme_index_gives_its_parents_and_folder_sizes() {
        let (inherits, folders) = parse_index(INDEX);
        assert_eq!(inherits, ["Adwaita", "hicolor"]);
        let sizes: HashMap<String, Sizes> = folders.into_iter().collect();
        assert_eq!(sizes["16x16/apps"], Sizes { size: 16, min: 16, max: 16, scale: 1 });
        assert_eq!(sizes["scalable/apps"].distance(), 0);
        assert_eq!(sizes["16x16/apps"].distance(), 48);
        assert_eq!(sizes["48x48@2/apps"].distance(), 28, "48 at twice the scale is drawn 92 to 100 pixels wide");
    }

    #[test]
    fn extensions_give_the_type_with_the_highest_weight() {
        let mut data = MimeData::default();
        data.read_globs("# comment\n50:application/pdf:*.pdf\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n10:text/x-low:*.pdf\n80:text/x-readme:README\n");
        assert_eq!(data.type_of("/a/Report.PDF"), "application/pdf");
        assert_eq!(data.type_of("/a/backup.tar.gz"), "application/x-compressed-tar");
        assert_eq!(data.type_of("/a/LICENSE"), "application/octet-stream");
    }

    #[test]
    fn a_file_type_falls_back_to_generic_icons() {
        let names = MimeData::default().icon_names("image/x-rlauncher-test");
        assert_eq!(names[0], "image-x-rlauncher-test");
        assert!(names.contains(&"image-x-generic".to_owned()));
        assert_eq!(names.last().map(String::as_str), Some("unknown"));
    }

    #[test]
    fn a_type_borrows_the_icons_of_the_types_it_is_a_kind_of() {
        let mut data = MimeData::default();
        data.read_subclasses("text/x-quarto text/markdown\ntext/markdown text/plain\ntext/x-quarto text/plain\n");
        data.generic_icons.insert("text/markdown".to_owned(), "text-x-generic".to_owned());
        let names = data.icon_names("text/x-quarto");
        assert_eq!(names[..4], ["text-x-quarto", "text-markdown", "text-x-generic", "text-plain"]);
        assert_eq!(names.iter().filter(|name| *name == "text-plain").count(), 1, "text/plain is reached twice");
    }

    #[test]
    fn text_is_told_from_data_by_its_first_bytes() {
        assert!(looks_like_text(b"---\ntitle: \"Method\"\n---\n\tTable 1\r\n"));
        assert!(looks_like_text("Méthode".as_bytes()));
        assert!(looks_like_text(&"é".as_bytes()[..1]), "the read stopped inside a character");
        assert!(looks_like_text(b""));
        assert!(!looks_like_text(b"\x7fELF\x02\x01\x01\0\0"));
        assert!(!looks_like_text(&[0xff, 0xfe, b'a', 0]));
    }

    #[test]
    fn a_file_whose_extension_no_type_claims_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let (text, data) = (folder.path().join("report.qmd"), folder.path().join("blob.qmd"));
        fs::write(&text, "## Method\n").unwrap();
        fs::write(&data, [0, 159, 146, 150]).unwrap();
        let mime = MimeData::default();
        assert_eq!(mime.type_of(&text.to_string_lossy()), "text/plain");
        assert_eq!(mime.type_of(&data.to_string_lossy()), DATA);
    }

    #[test]
    fn every_theme_the_desktops_name_is_kept_in_order() {
        let config = tempfile::tempdir().unwrap();
        fs::create_dir_all(config.path().join("qt6ct")).unwrap();
        fs::write(config.path().join("qt6ct/qt6ct.conf"), "[Appearance]\nicon_theme=breeze-dark\n").unwrap();
        fs::create_dir_all(config.path().join("gtk-3.0")).unwrap();
        fs::write(config.path().join("gtk-3.0/settings.ini"), "[Settings]\ngtk-icon-theme-name=breeze-dark\n").unwrap();
        assert_eq!(named_themes(Some("Papirus-Dark".to_owned()), config.path()), ["Papirus-Dark", "breeze-dark"]);
        assert_eq!(named_themes(None, config.path()), ["breeze-dark"]);
    }

    #[test]
    fn settings_files_name_the_theme() {
        assert_eq!(
            ini_value("[Settings]\ngtk-icon-theme-name=Papirus-Dark\n", "gtk-icon-theme-name").as_deref(),
            Some("Papirus-Dark")
        );
        assert_eq!(ini_value("[Appearance]\nicon_theme=\"breeze\"\n", "icon_theme").as_deref(), Some("breeze"));
        assert_eq!(ini_value("gtk-icon-theme-name=\n", "gtk-icon-theme-name"), None);
    }

    #[test]
    fn colours_are_multiplied_by_alpha() {
        assert_eq!(
            premultiply(vec![200, 100, 50, 128, 9, 9, 9, 255, 9, 9, 9, 0]),
            [100, 50, 25, 128, 9, 9, 9, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn an_svg_is_drawn_at_icon_size_and_a_png_is_scaled_down() {
        let folder = tempfile::tempdir().unwrap();
        let svg = folder.path().join("a.svg");
        fs::write(&svg, r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#f00"/></svg>"##).unwrap();
        let icon = render(&svg).unwrap();
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(&icon.rgba[..4], [255, 0, 0, 255]);
        let png = folder.path().join("b.png");
        image::RgbaImage::from_pixel(128, 64, image::Rgba([0, 255, 0, 255])).save(&png).unwrap();
        let icon = render(&png).unwrap();
        assert_eq!((icon.width, icon.height), (64, 32));
    }

    #[test]
    fn an_app_icon_is_found_by_the_name_in_its_entry() {
        let folder = tempfile::tempdir().unwrap();
        let icon = folder.path().join("app.svg");
        fs::write(
            &icon,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="4"/></svg>"#,
        )
        .unwrap();
        let entry = folder.path().join("app.desktop");
        fs::write(&entry, format!("[Desktop Entry]\nType=Application\nName=App\nExec=app\nIcon={}\n", icon.display()))
            .unwrap();
        assert!(load(&entry.to_string_lossy()).is_some());
    }
}
