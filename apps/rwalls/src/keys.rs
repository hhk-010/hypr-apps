//! What each key does in rWalls: the plugin's Vim keys, gathered by the
//! viewers' key reader, so `gg` and `G` work as in rPDF and rTasks. The grid
//! and the preview read keys apart, since `h` `j` `k` `l` move the cursor in
//! one and the crop in the other.
//!
//! GPUI hands the window one `Keystroke` per key pressed, typed characters
//! included, so `input_of` sorts them into keys, text, Tab and paste first.

pub use viewer::gpui::{Input, input_of};
use viewer::keys::{Key, Motion, Pending};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Tiles on, or back when negative.
    Move(isize),
    /// Rows down, or up when negative.
    Rows(isize),
    /// Half the rows on screen, down or up.
    HalfPage(isize),
    First,
    Last,
    /// The wallpaper with this number, counted from one (`12G`).
    GoTo(usize),
    /// Tab and Shift+Tab: the next tab, or the one before when negative.
    SwitchTab(isize),
    /// `/`: a line to search Wallhaven.
    Search,
    /// Enter: set it on the focused monitor, cropped to it unless it is Wallhaven's.
    Apply,
    /// Space: the picture large, with the crop to move.
    Preview,
    /// `n` and `N`: Wallhaven's next page or the one before.
    Page(i32),
    /// `:`: a line to type the page to go to.
    JumpToPage,
    /// `c` and `C`: Wallhaven's next set of categories or the one before, or
    /// the next folder of the wallpaper folder's.
    Categories(i32),
    /// `s` and `S`: the next sorting, or the one before.
    Sorting(i32),
    /// `o`: ascending or descending.
    Order,
    /// `m`: this is the left half of a joined wallpaper, or the right one
    /// when the left is picked already.
    Join,
    /// `dd`: this picture goes to the Trash.
    Delete,
    /// `d` on Wallhaven's tab, where nothing can be deleted: save it without setting it.
    Download,
    /// `u`: the picture last deleted comes back.
    Undo,
    Reload,
    /// `Esc`: clears the message under the grid, or quits when there is none.
    Back,
    Quit,
}

/// What a key does while the preview is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewAction {
    Apply,
    /// `d`: save Wallhaven's original without setting it.
    Download,
    /// The crop on screen one step across and down.
    MoveCrop(i32, i32),
    /// Bigger by steps, or smaller when negative.
    Resize(i32),
    ResetCrop,
    /// Fit to the monitor, or the whole picture on every monitor.
    ToggleFit,
    /// The next wallpaper, or the one before.
    Step(isize),
    /// `x`: the halves of a joined wallpaper the other way round.
    Swap,
    Close,
}

/// The keys that wait for a second one: `gg` and `dd`.
const PREFIXES: &[char] = &['g', 'd'];

#[derive(Debug)]
pub struct Keys(Pending);

impl Default for Keys {
    fn default() -> Self {
        Self(Pending::new(PREFIXES))
    }
}

impl Keys {
    /// Takes in `key`. With `downloads`, on Wallhaven's tab, `d` acts at once rather than waiting for a second one.
    pub fn press(&mut self, key: Key, downloads: bool) -> Option<Action> {
        if downloads && key == Key::Char('d') && self.0.prefix().is_none() {
            self.forget();
            return Some(Action::Download);
        }
        let press = self.0.press(key)?;
        // A list's moves go by rows here, as the grid's rows are its lines.
        if let Some(motion) = press.list_motion() {
            return Some(match motion {
                Motion::Move(rows) => Action::Rows(rows as isize),
                Motion::HalfPage(times) => Action::HalfPage(times as isize),
                Motion::First => Action::First,
                Motion::Last => Action::Last,
                Motion::GoTo(wallpaper) => Action::GoTo(wallpaper),
            });
        }
        if let Some(prefix) = press.prefix {
            return (prefix == 'd' && press.key == Key::Char('d')).then_some(Action::Delete);
        }
        let times = press.times() as isize;
        let action = match press.key {
            Key::Char('l') | Key::Right => Action::Move(times),
            Key::Char('h') | Key::Left => Action::Move(-times),
            Key::Char('/') => Action::Search,
            Key::Enter => Action::Apply,
            Key::Space | Key::Char('p') => Action::Preview,
            Key::Char('n') => Action::Page(1),
            Key::Char('N') => Action::Page(-1),
            Key::Char(':') => Action::JumpToPage,
            Key::Char('c') => Action::Categories(1),
            Key::Char('C') => Action::Categories(-1),
            Key::Char('s') => Action::Sorting(1),
            Key::Char('S') => Action::Sorting(-1),
            Key::Char('o') => Action::Order,
            Key::Char('m') => Action::Join,
            Key::Char('u') => Action::Undo,
            Key::Char('r') => Action::Reload,
            Key::Escape => Action::Back,
            Key::Char('q') => Action::Quit,
            _ => return None,
        };
        Some(action)
    }

    /// What has been typed toward the next action, for the status line.
    pub fn waiting(&self) -> String {
        self.0.shown()
    }

    pub fn forget(&mut self) {
        self.0 = Pending::new(PREFIXES);
    }
}

/// The preview's keys, the plugin's Fit keys among them. A key held down
/// repeats, so the crop glides; nothing here waits for a second key.
pub fn preview_press(key: Key) -> Option<PreviewAction> {
    let action = match key {
        Key::Enter => PreviewAction::Apply,
        Key::Char('d') => PreviewAction::Download,
        Key::Char('h') | Key::Left => PreviewAction::MoveCrop(-1, 0),
        Key::Char('l') | Key::Right => PreviewAction::MoveCrop(1, 0),
        Key::Char('k') | Key::Up => PreviewAction::MoveCrop(0, -1),
        Key::Char('j') | Key::Down => PreviewAction::MoveCrop(0, 1),
        Key::Char('+' | '=') => PreviewAction::Resize(1),
        Key::Char('-') => PreviewAction::Resize(-1),
        Key::Char('r') => PreviewAction::ResetCrop,
        Key::Char('f') => PreviewAction::ToggleFit,
        Key::Char('x') => PreviewAction::Swap,
        Key::Char('n') | Key::Char(']') => PreviewAction::Step(1),
        Key::Char('N') | Key::Char('[') => PreviewAction::Step(-1),
        Key::Char('q') | Key::Escape | Key::Space | Key::Backspace => PreviewAction::Close,
        _ => return None,
    };
    Some(action)
}

#[cfg(test)]
mod tests {

    use super::*;

    fn actions(text: &str) -> Vec<Action> {
        let mut keys = Keys::default();
        text.chars().filter_map(|character| keys.press(Key::Char(character), false)).collect()
    }

    #[test]
    fn hjkl_move_in_the_grid_with_counts_and_gg_and_g_go_to_the_ends() {
        assert_eq!(actions("hjkl"), [Action::Move(-1), Action::Rows(1), Action::Rows(-1), Action::Move(1)]);
        assert_eq!(actions("3lggG"), [Action::Move(3), Action::First, Action::Last]);
        assert_eq!(actions("12G3gg"), [Action::GoTo(12), Action::GoTo(3)]);
    }

    #[test]
    fn the_plugins_other_keys_still_work() {
        assert_eq!(
            actions("/nN:cCsSomrpq"),
            [
                Action::Search,
                Action::Page(1),
                Action::Page(-1),
                Action::JumpToPage,
                Action::Categories(1),
                Action::Categories(-1),
                Action::Sorting(1),
                Action::Sorting(-1),
                Action::Order,
                Action::Join,
                Action::Reload,
                Action::Preview,
                Action::Quit,
            ]
        );
        let mut keys = Keys::default();
        assert_eq!(keys.press(Key::Enter, false), Some(Action::Apply));
        assert_eq!(keys.press(Key::Ctrl('d'), false), Some(Action::HalfPage(1)));
        assert_eq!(keys.press(Key::Ctrl('u'), false), Some(Action::HalfPage(-1)));
    }

    #[test]
    fn only_d_twice_deletes_and_u_undoes_it() {
        assert_eq!(actions("ddu"), [Action::Delete, Action::Undo]);
        assert_eq!(actions("djdgd"), [], "d and another key does nothing");
        let mut keys = Keys::default();
        assert_eq!((keys.press(Key::Char('d'), false), keys.waiting()), (None, "d".to_owned()));
        assert_eq!((keys.press(Key::Escape, false), keys.waiting()), (None, String::new()));
        assert_eq!(keys.press(Key::Ctrl('u'), false), Some(Action::HalfPage(-1)));
    }

    #[test]
    fn on_wallhavens_tab_one_d_downloads_and_g_still_waits() {
        let mut keys = Keys::default();
        let mut press = |letter| keys.press(Key::Char(letter), true);
        assert_eq!((press('d'), press('d')), (Some(Action::Download), Some(Action::Download)));
        assert_eq!((press('3'), press('d'), press('l')), (None, Some(Action::Download), Some(Action::Move(1))));
        assert_eq!((press('g'), press('d')), (None, None), "g and another key does nothing");
        assert_eq!((press('g'), press('g')), (None, Some(Action::First)));
        assert_eq!(preview_press(Key::Char('d')), Some(PreviewAction::Download));
    }

    #[test]
    fn escape_goes_back_and_q_quits() {
        let mut keys = Keys::default();
        assert_eq!(keys.press(Key::Escape, false), Some(Action::Back));
        assert_eq!(keys.press(Key::Char('q'), false), Some(Action::Quit));
    }

    #[test]
    fn in_the_preview_hjkl_move_the_crop_and_plus_and_minus_size_it() {
        assert_eq!(preview_press(Key::Char('h')), Some(PreviewAction::MoveCrop(-1, 0)));
        assert_eq!(preview_press(Key::Char('j')), Some(PreviewAction::MoveCrop(0, 1)));
        assert_eq!(preview_press(Key::Char('+')), Some(PreviewAction::Resize(1)));
        assert_eq!(preview_press(Key::Char('=')), Some(PreviewAction::Resize(1)));
        assert_eq!(preview_press(Key::Char('-')), Some(PreviewAction::Resize(-1)));
        assert_eq!(preview_press(Key::Char('f')), Some(PreviewAction::ToggleFit));
        assert_eq!(preview_press(Key::Char('x')), Some(PreviewAction::Swap));
        assert_eq!(preview_press(Key::Escape), Some(PreviewAction::Close));
        assert_eq!(preview_press(Key::Enter), Some(PreviewAction::Apply));
    }
}
