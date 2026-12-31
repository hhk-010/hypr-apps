//! Which key hints the row under the status line shows: the keys that matter
//! for the selected row, most useful first. The row itself, and how it drops
//! hints that do not fit, is `viewer::bars`.

use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// A row of the download stack, which media-stack runs.
    Stack,
    /// Moonshine's row, whose system unit the keys run.
    Moonshine,
    /// Tailscale or Jellyfin: system services, opened but not run from here.
    Other,
    /// Typing after `/`.
    Searching,
    /// A search found nothing.
    Empty,
}

/// `page` says whether the selected row has a page for Enter to open:
/// Gluetun's has none. `running` says a command runs, which Ctrl+c stops.
pub fn hints(context: Context, page: bool, running: bool) -> Vec<Hint> {
    let cancel = running.then_some(("Ctrl+c", "stop the command"));
    let moving = [("j k", "move")].into_iter().chain(page.then_some(("Enter", "open page")));
    let after = [
        ("c", "check the VPN"),
        ("r", "refresh"),
        ("/", "search"),
        ("J K", "servers"),
        ("gg G", "first, last"),
        ("q", "close"),
    ];
    let commands: &[Hint] = match context {
        Context::Stack => &[("s S R", "start, stop, restart the stack")],
        Context::Moonshine => &[("s S R", "start, stop, restart Moonshine")],
        Context::Other => &[],
        Context::Searching => {
            return vec![("Enter", "keep the results"), ("Ctrl+j k", "move"), ("Ctrl+u", "clear"), ("Esc", "cancel")];
        }
        Context::Empty => {
            return vec![("Esc", "clear the search"), ("/", "search again"), ("r", "refresh"), ("q", "close")];
        }
    };
    cancel.into_iter().chain(moving).chain(commands.iter().copied()).chain(after).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(context: Context) -> Vec<&'static str> {
        hints(context, true, false).into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn moving_and_opening_come_first() {
        for context in [Context::Stack, Context::Moonshine, Context::Other] {
            assert_eq!(keys(context)[..2], ["j k", "Enter"], "{context:?}");
        }
    }

    #[test]
    fn enter_is_hinted_only_on_a_row_with_a_page() {
        let keys: Vec<&str> = hints(Context::Stack, false, false).into_iter().map(|(key, _)| key).collect();
        assert_eq!(keys[..2], ["j k", "s S R"]);
    }

    #[test]
    fn the_unit_keys_show_only_where_they_do_something() {
        assert!(keys(Context::Stack).contains(&"s S R"));
        assert!(keys(Context::Moonshine).contains(&"s S R"));
        assert!(!keys(Context::Other).contains(&"s S R"));
    }

    #[test]
    fn ctrl_c_is_hinted_first_while_a_command_runs() {
        assert_eq!(hints(Context::Other, true, true).first(), Some(&("Ctrl+c", "stop the command")));
        assert!(!keys(Context::Other).contains(&"Ctrl+c"));
    }

    #[test]
    fn a_search_says_how_to_finish_and_leave_it() {
        assert_eq!(keys(Context::Searching).first(), Some(&"Enter"));
        assert!(keys(Context::Searching).contains(&"Esc"));
    }
}
