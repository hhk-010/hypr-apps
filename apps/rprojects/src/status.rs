//! `rProjects --status`: the JSON repos.py printed, to the byte, so the bar's
//! repos.luau reads it unchanged. Python's `json.dumps` writes `", "` and
//! `": "` between items and escapes every character outside printable ASCII,
//! so this writes it by hand rather than through serde_json, whose output is
//! compact and keeps UTF-8 as it is.

use crate::git::GitState;
use crate::projects::Project;

/// One repository's line in the JSON: its folder's name, its branch, and its
/// counts. Repositories git could not read are left out, as repos.py left them.
pub fn json(read: &[(Project, Result<GitState, String>)]) -> String {
    let repos: Vec<String> = read
        .iter()
        .filter_map(|(project, state)| {
            let state = state.as_ref().ok()?;
            Some(format!(
                "{{\"name\": {}, \"branch\": {}, \"changed\": {}, \"unpushed\": {}}}",
                string(&project.name),
                string(&state.branch),
                state.changed,
                state.unpushed
            ))
        })
        .collect();
    format!("{{\"repos\": [{}]}}", repos.join(", "))
}

/// A JSON string as Python's `json.dumps` writes one with `ensure_ascii`.
fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(character),
            _ => {
                let mut units = [0; 2];
                for unit in character.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn read(name: &str, branch: &str, changed: usize, unpushed: usize) -> (Project, Result<GitState, String>) {
        let state = GitState { branch: branch.to_owned(), changed, unpushed, ..GitState::default() };
        (Project::of(PathBuf::from(format!("/p/{name}"))), Ok(state))
    }

    #[test]
    fn the_shape_is_repos_pys_to_the_byte() {
        let failed = (Project::of(PathBuf::from("/p/broken")), Err("not a git repository".to_owned()));
        let all = [read("linux-dotfiles", "main", 3, 0), failed, read("personal-apps", "(detached)", 0, 2)];
        assert_eq!(
            json(&all),
            r#"{"repos": [{"name": "linux-dotfiles", "branch": "main", "changed": 3, "unpushed": 0}, {"name": "personal-apps", "branch": "(detached)", "changed": 0, "unpushed": 2}]}"#
        );
        assert_eq!(json(&[]), r#"{"repos": []}"#);
    }

    #[test]
    fn strings_are_escaped_as_python_escapes_them() {
        assert_eq!(string("a\"b\\c\td"), r#""a\"b\\c\td""#);
        assert_eq!(string("café"), r#""caf\u00e9""#);
        assert_eq!(string("🦀\u{7f}\u{1}"), r#""\ud83e\udd80\u007f\u0001""#);
    }

    #[test]
    fn what_it_prints_reads_as_json_with_the_fields_repos_luau_uses() {
        let value: serde_json::Value = serde_json::from_str(&json(&[read("app", "feat/ü", 1, 4)])).unwrap();
        let repo = &value["repos"][0];
        assert_eq!((repo["name"].as_str(), repo["branch"].as_str()), (Some("app"), Some("feat/ü")));
        assert_eq!((repo["changed"].as_u64(), repo["unpushed"].as_u64()), (Some(1), Some(4)));
    }
}
