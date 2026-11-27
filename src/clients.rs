//! The client files themselves: which files are clients, what a new one
//! holds, and where an archived one goes. Pure, so every rule is unit-tested
//! without a host.

/// The file a new client gets: its name as the title, `:client:` as the file
/// tag (every heading inherits it, so `-client` keeps client tasks out of a
/// planning section), and a heading per kind of note.
///
/// No `#+TODO:`: the file uses your own TODO keywords. No `#+CATEGORY:`: the
/// file's name is the category, so renaming the file renames the client.
pub fn skeleton(name: &str) -> String {
    format!(
        "#+TITLE: {}\n#+FILETAGS: :client:\n\n* Context\n* Meetings\n* Tasks\n* Decisions\n* Notes\n",
        name.trim()
    )
}

/// The file name a client's name becomes: lowercase, letters and digits
/// kept, every run of anything else one `-`. `None` when nothing is left.
pub fn slug(name: &str) -> Option<String> {
    let mut out = String::new();
    let mut gap = false;
    for c in name.trim().chars() {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The path a client called `slug` lives at.
pub fn path_for(folder: &str, slug: &str) -> String {
    format!("{}/{slug}.org", folder.trim_end_matches('/'))
}

/// Whether `path` is a client: an `.org` file directly in `folder`, not a
/// dotfile. A file in `archive/` (or any subfolder) is not.
pub fn is_client(folder: &str, path: &str) -> bool {
    let Some(name) = path
        .strip_prefix(folder.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return false;
    };
    !name.is_empty() && !name.contains('/') && name.ends_with(".org") && !name.starts_with('.')
}

/// The clients among `walked` (every file under the folder), sorted, with
/// `first` moved to the front when it is one of them.
pub fn clients(folder: &str, walked: Vec<String>, first: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = walked
        .into_iter()
        .filter(|p| is_client(folder, p))
        .collect();
    out.sort();
    if let Some(at) = first.and_then(|f| out.iter().position(|p| p == f)) {
        let guess = out.remove(at);
        out.insert(0, guess);
    }
    out
}

/// Where `path` goes when its client is archived: `archive/` beside it.
pub fn archive_path(folder: &str, path: &str) -> Option<String> {
    is_client(folder, path).then(|| {
        let name = path.rsplit('/').next().unwrap_or(path);
        format!("{}/archive/{name}", folder.trim_end_matches('/'))
    })
}

/// A client as you know it: the file's name without `.org`.
pub fn label(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".org").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "/home/u/org/clients";

    #[test]
    fn a_name_becomes_a_file_name() {
        assert_eq!(slug("Acme Corp").as_deref(), Some("acme-corp"));
        assert_eq!(slug("  Globex, Inc. ").as_deref(), Some("globex-inc"));
        assert_eq!(slug("Müller & Söhne").as_deref(), Some("müller-söhne"));
        assert_eq!(slug("42 Labs").as_deref(), Some("42-labs"));
        assert_eq!(slug("../etc"), Some("etc".to_string()), "no path escapes");
        assert_eq!(slug(" -- "), None);
        assert_eq!(slug(""), None);
    }

    #[test]
    fn the_skeleton_tags_the_file_and_has_a_heading_per_kind() {
        let text = skeleton(" Acme Corp ");
        assert!(text.starts_with("#+TITLE: Acme Corp\n#+FILETAGS: :client:\n"));
        for heading in ["Context", "Meetings", "Tasks", "Decisions", "Notes"] {
            assert!(text.contains(&format!("\n* {heading}\n")), "{heading}");
        }
        assert!(!text.contains("#+TODO"), "your own keywords");
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn only_org_files_directly_in_the_folder_are_clients() {
        assert!(is_client(DIR, "/home/u/org/clients/acme.org"));
        assert!(is_client(
            &format!("{DIR}/"),
            "/home/u/org/clients/acme.org"
        ));
        assert!(!is_client(DIR, "/home/u/org/clients/archive/old.org"));
        assert!(!is_client(DIR, "/home/u/org/clients/.draft.org"));
        assert!(!is_client(DIR, "/home/u/org/clients/notes.md"));
        assert!(!is_client(DIR, "/home/u/org/clientsx/acme.org"));
    }

    #[test]
    fn the_list_is_sorted_with_the_guess_first() {
        let walked = vec![
            format!("{DIR}/globex.org"),
            format!("{DIR}/archive/initech.org"),
            format!("{DIR}/acme.org"),
            format!("{DIR}/zeta.org"),
        ];
        let globex = format!("{DIR}/globex.org");
        assert_eq!(
            clients(DIR, walked.clone(), Some(&globex)),
            vec![
                globex.clone(),
                format!("{DIR}/acme.org"),
                format!("{DIR}/zeta.org")
            ]
        );
        assert_eq!(
            clients(DIR, walked, Some("/elsewhere.org"))[0],
            format!("{DIR}/acme.org")
        );
    }

    #[test]
    fn an_archived_client_goes_to_archive_beside_it() {
        assert_eq!(
            archive_path(DIR, "/home/u/org/clients/acme.org").as_deref(),
            Some("/home/u/org/clients/archive/acme.org")
        );
        assert_eq!(
            archive_path(DIR, "/home/u/org/clients/archive/acme.org"),
            None
        );
        assert_eq!(archive_path(DIR, "/home/u/src/app/main.rs"), None);
        assert_eq!(label("/home/u/org/clients/acme-corp.org"), "acme-corp");
    }
}
