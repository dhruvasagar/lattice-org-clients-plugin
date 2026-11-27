//! What this plugin adds to org: its folder to `org.agenda-files`, one
//! capture group to `org.capture-templates`, one dashboard to
//! `org.agenda-custom-commands`.
//!
//! Each is a value in the owning option's own shape, built here as data and
//! handed to the host. Org reads them after the user's own entries, so a key
//! the user already uses keeps meaning theirs. Design:
//! `docs/dev/architecture/org-clients.md` §4–6 in the lattice repo.

use std::collections::BTreeMap;

use lattice_plugin_sdk::shape::Value;

/// The folder clients live in: `org-clients.directory` when set, else
/// `clients/` under org's directory (`~/org` when that is unset too).
pub fn folder(configured: &str, org_directory: Option<&str>) -> String {
    let configured = configured.trim();
    if !configured.is_empty() {
        return trim_slash(configured);
    }
    let org = org_directory
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or("~/org");
    format!("{}/clients", trim_slash(org))
}

fn trim_slash(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        path.to_string()
    } else {
        trimmed.to_string()
    }
}

/// The group key in org's menus: `org-clients.key`, `e` when blank.
pub fn group_key(configured: &str) -> String {
    match configured.trim() {
        "" => "e".to_string(),
        key => key.to_string(),
    }
}

/// `org.agenda-files`: the folder. A directory entry is the `.org` files
/// directly in it, so `archive/` drops out with no rule.
pub fn agenda_files(folder: &str) -> Value {
    Value::List(vec![s(folder)])
}

/// `org.capture-templates`: a group row that chooses its file from the
/// folder, and its five members. Each member files under a heading of the
/// client file and leaves the file to the group's choice.
pub fn capture_templates(folder: &str, key: &str) -> Value {
    let member = |sub: &str, description: &str, headline: &str, body: &str| {
        let mut fields = vec![
            ("key", s(&format!("{key}{sub}"))),
            ("description", s(description)),
            (
                "target",
                record(vec![
                    ("kind", s("file+headline")),
                    ("headline", s(headline)),
                ]),
            ),
            ("body", s(body)),
        ];
        if sub == "m" {
            fields.push(("clock-in", Value::Bool(true)));
        }
        record(fields)
    };
    Value::List(vec![
        record(vec![
            ("key", s(key)),
            ("description", s("Client")),
            ("choose", s(folder)),
        ]),
        member("t", "Task", "Tasks", "* TODO %?"),
        member(
            "w",
            "Waiting on…",
            "Tasks",
            "* TODO %^{What} :waiting:\n:PROPERTIES:\n:WHO: %^{Who}\n:END:\n%?",
        ),
        member("m", "Meeting notes", "Meetings", "* %^{Meeting}\n%T\n%?"),
        member(
            "d",
            "Decision",
            "Decisions",
            "* %^{Decision}\n** Context\n%?\n** Options\n** Outcome",
        ),
        member("n", "Note", "Notes", "* %^{Title}\n%?"),
    ])
}

/// `org.agenda-custom-commands`: one client's dashboard, asking which client
/// from the folder (the guess first).
pub fn agenda_command(folder: &str, key: &str) -> Value {
    let section = |title: &str, when: &str, extra: Vec<(&'static str, Value)>| {
        let mut fields = vec![("title", s(title)), ("when", s(when))];
        fields.extend(extra);
        record(fields)
    };
    Value::List(vec![record(vec![
        ("key", s(key)),
        ("description", s("Client")),
        ("choose", s(folder)),
        (
            "section",
            Value::List(vec![
                section("Overdue", "overdue", vec![("todo-only", Value::Bool(true))]),
                section("This week", "days", vec![("days", Value::Int(7))]),
                section("Waiting on others", "any", vec![("match", s("+waiting"))]),
                section("Next", "any", vec![("min-priority", s("A"))]),
                section(
                    "Everything else",
                    "undated",
                    vec![("todo-only", Value::Bool(true))],
                ),
            ]),
        ),
    ])])
}

fn s(text: &str) -> Value {
    Value::Str(text.to_string())
}

fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Record(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<BTreeMap<_, _>>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field<'a>(v: &'a Value, name: &str) -> &'a Value {
        match v {
            Value::Record(fields) => &fields[name],
            other => panic!("not a record: {other:?}"),
        }
    }

    fn items(v: &Value) -> &[Value] {
        match v {
            Value::List(items) => items,
            other => panic!("not a list: {other:?}"),
        }
    }

    #[test]
    fn the_folder_defaults_under_orgs_directory() {
        assert_eq!(folder("", Some("~/notes/")), "~/notes/clients");
        assert_eq!(folder("  ", None), "~/org/clients");
        assert_eq!(folder("", Some("")), "~/org/clients");
        assert_eq!(folder("~/work/clients/", Some("~/notes")), "~/work/clients");
    }

    #[test]
    fn the_key_defaults_to_e() {
        assert_eq!(group_key(""), "e");
        assert_eq!(group_key(" k "), "k");
    }

    #[test]
    fn the_group_chooses_from_the_folder_and_members_extend_its_key() {
        let all = capture_templates("~/org/clients", "k");
        let rows = items(&all);
        assert_eq!(rows.len(), 6);
        assert_eq!(field(&rows[0], "key"), &s("k"));
        assert_eq!(field(&rows[0], "choose"), &s("~/org/clients"));
        let keys: Vec<&Value> = rows[1..].iter().map(|r| field(r, "key")).collect();
        assert_eq!(keys, vec![&s("kt"), &s("kw"), &s("km"), &s("kd"), &s("kn")]);
        for member in &rows[1..] {
            let target = field(member, "target");
            assert!(
                !matches!(target, Value::Record(f) if f.contains_key("file")),
                "a member leaves its file to the group's choice"
            );
        }
        assert_eq!(
            field(&rows[3], "clock-in"),
            &Value::Bool(true),
            "meetings clock in"
        );
    }

    #[test]
    fn the_dashboard_chooses_from_the_folder() {
        let all = agenda_command("~/org/clients", "e");
        let command = &items(&all)[0];
        assert_eq!(field(command, "key"), &s("e"));
        assert_eq!(field(command, "choose"), &s("~/org/clients"));
        assert_eq!(items(field(command, "section")).len(), 5);
    }
}
