//! `org-clients`: one org file per client, on lattice's org plugin.
//!
//! A client is a `.org` file in one folder. This plugin adds that folder to
//! org's agenda, a capture group whose members file into the chosen client,
//! and a dashboard (an agenda about one client). It keeps no client list and
//! no active client: org's chooser guesses the client from the buffer and the
//! running clock each time, and shows the guess.
//!
//! Everything it adds is a contribution to one of org's options, never a
//! write to the user's value, so unloading the plugin takes it all away and
//! `:describe-option` shows what came from here. The contributions are made
//! at load and made again when an option they are built from changes.
//!
//! Design: `docs/dev/architecture/org-clients.md` in the lattice repo.

// `requires` loads org first, so org's options exist by the time this plugin
// contributes to them. The write grant follows `org-clients.directory`, with
// the same default the option has; org reads the folder under its own grant.
// `version` is the crate's own, so `:plugins` shows the release that is
// installed and a bump in Cargo.toml is the only place it changes.
lattice_plugin_sdk::manifest!(concat!(
    "version = \"",
    env!("CARGO_PKG_VERSION"),
    "\"\n",
    r#"
id = "org-clients"
provides = ["config", "events", "modes", "grammar", "picker-source", "transient-source", "help"]
requires = ["org"]
capabilities = ["fs:write:{org-clients.directory|~/org/clients}"]
default_modes = ["org-clients-mode"]
min_lattice = "0.10.14"
"#
));

wit_bindgen::generate!({
    inline: r#"
        package lattice:org-clients-plugin@0.1.0;
        world org-clients-plugin {
            include lattice:plugin-host/config-plugin@0.11.0;
            include lattice:plugin-host/events-plugin@0.11.0;
            include lattice:plugin-host/modes-plugin@0.11.0;
            include lattice:plugin-host/grammar-plugin@0.11.0;
            include lattice:plugin-host/picker-source-plugin@0.11.0;
            include lattice:plugin-host/transient-source-plugin@0.11.0;
            include lattice:plugin-host/help-plugin@0.11.0;
            import lattice:plugin-host/ui@0.11.0;
        }
    "#,
    path: "wit",
    generate_all,
});

mod clients;
mod contributions;

use exports::lattice::plugin_host::grammar_callbacks::Guest as GrammarCallbacks;
use exports::lattice::plugin_host::picker_source::{CandidatePair, Guest as PickerSource};
use exports::lattice::plugin_host::transient_source::Guest as TransientSource;
use lattice::plugin_host::buffer::Document;
use lattice::plugin_host::help;
use lattice::plugin_host::modes::{BindingMode, ModeKeymapBinding};
use lattice::plugin_host::tree_sitter::TreeSnapshot;
use lattice::plugin_host::types::{
    ActionContext, ActionSpec, ArgValue, Args, CandidateData, CandidateKind, CommandRef,
    ConfirmPayload, EchoLevel, EchoPayload, Effect, ExCommandContext, FileAnchor, MotionContext,
    MotionResult, OpenBufferPayload, OpenPickerPayload, OpenPromptPayload, OpenTransientPayload,
    OperatorContext, PickerAcceptOutcome, PickerContext, PickerSourceSpec, Range, RawCandidate,
    RoutingPayload, TextObjectContext, TransientAction, TransientContext, TransientGroup,
    TransientItem, TransientItemKind, TransientSpec, WriteToFilePayload,
};
use lattice::plugin_host::{grammar, host_services, picker_registry};

use lattice::plugin_host::config::{self, OptionType};
use lattice::plugin_host::events;
use lattice::plugin_host::modes::{
    self, ActivationPolicy, ModeCapabilities, ModeDeclaration, ModeKind,
};
use lattice::plugin_host::types::{EventFilter, EventKind};
use lattice_plugin_sdk::shape::{flatten_value, Value, ValueNode};

struct Component;

/// The `<leader>e` menu.
const MENU: &str = "org-clients-menu";

/// The picker of the clients folder.
const FIND_PICKER: &str = "org-clients-find";

// Action callbacks.
const ONBOARD: u32 = 1;
const ONBOARD_SUBMIT: u32 = 2;
const FIND: u32 = 3;
const ARCHIVE: u32 = 4;
const ARCHIVE_CONFIRMED: u32 = 5;
const ARCHIVE_FINISH: u32 = 6;
const OPEN_MENU: u32 = 7;

/// The option-changed handler's id.
const ON_OPTION_CHANGED: u32 = 1;

/// The options the contributions are built from. A change to any of them
/// makes the contributions again.
const INPUTS: [&str; 3] = ["org-clients.directory", "org-clients.key", "org.directory"];

impl Guest for Component {
    fn register_options() {
        let _ = config::register_option(
            "directory",
            OptionType::String,
            contributions::DEFAULT_FOLDER,
            "The folder your clients live in, one `.org` file per client. \
             Files in a subfolder (`archive/`) are not clients. It must be \
             inside `org.directory`, which is what org can read; set this \
             when `org.directory` is not `~/org`. The write access onboarding \
             needs follows this option at load.",
        );
        let _ = config::register_option(
            "key",
            OptionType::String,
            "e",
            "The key of the client group in org's capture menu and agenda \
             dispatcher. Change it when your own templates already use `e`.",
        );
        contribute();
    }

    fn register_events() {
        events::subscribe(
            &EventFilter {
                kinds: Some(vec![EventKind::OptionChanged]),
                path_globs: None,
                major_modes: None,
                minor_modes: None,
            },
            ON_OPTION_CHANGED,
        );
    }

    fn on_event(handler: u32, ev: Event) {
        if handler != ON_OPTION_CHANGED {
            return;
        }
        if let Event::OptionChanged(change) = ev {
            if INPUTS.contains(&change.name.as_str()) {
                contribute();
            }
        }
    }

    fn on_wake(_id: u32) {}

    fn register_grammar() {
        let spec = || ActionSpec {
            args_schema: Vec::new(),
        };
        for (name, doc, callback) in [
            (
                "org-clients-menu",
                "Your clients: find, dashboard, capture, onboard, archive (<leader>e)",
                OPEN_MENU,
            ),
            (
                "org-clients-onboard",
                "Add a client: asks for its name, writes its file in the clients folder from \
                 the skeleton and opens it",
                ONBOARD,
            ),
            (
                "org-clients-onboard-submit",
                "Write the new client's file (fired by the onboarding prompt)",
                ONBOARD_SUBMIT,
            ),
            (
                "org-clients-find",
                "Open a client's file, picked from the clients folder",
                FIND,
            ),
            (
                "org-clients-archive",
                "Move a client's file into the folder's archive/, after asking: this \
                 buffer's client, or one picked",
                ARCHIVE,
            ),
            (
                "org-clients-archive-confirmed",
                "Archive the client file given (fired by the archive question)",
                ARCHIVE_CONFIRMED,
            ),
            (
                "org-clients-archive-finish",
                "Remove a client's file once its archived copy is on disk (fired by archiving)",
                ARCHIVE_FINISH,
            ),
        ] {
            grammar::register_action(name, doc, &spec(), callback);
        }
    }

    fn register_help_topics() {
        let _ = help::register_topic(
            "",
            "Clients: one org file per client, in org's agenda and capture.",
            include_str!("../doc/org-clients.md"),
            &["org-clients".to_string()],
        );
    }

    fn register_picker_sources() {
        picker_registry::register_picker_source(&PickerSourceSpec {
            history: None,
            id: FIND_PICKER.to_string(),
            doc: "Your clients: the .org files in org-clients.directory".to_string(),
            args_schema: Vec::new(),
            args_hint: String::new(),
            // The folder does not change while the picker is open, and a walk
            // per keystroke would be on the typing path.
            live: false,
            rooted: false,
            delete_command: None,
            // A new client needs its skeleton, which onboarding writes.
            create_label: None,
        });
    }

    fn register_modes() {
        // The unit a user turns on and off; the commands and the menu key
        // hang off it.
        modes::register_mode(&ModeDeclaration {
            id: "org-clients-mode".to_string(),
            kind: ModeKind::Minor,
            activation_policy: ActivationPolicy::Universal,
            capabilities: ModeCapabilities::empty(),
            // One key for the whole feature, so there is one key to remember.
            keymap: vec![ModeKeymapBinding {
                binding_mode: BindingMode::Normal,
                chord: "<leader>e".to_string(),
                command: "org-clients-menu".to_string(),
            }],
            target_language: None,
            options: Vec::new(),
            implies: vec![],
            form: None,
            refresh_action: None,
            fold_toggle_action: None,
        });
    }
}

impl GrammarCallbacks for Component {
    fn apply_action(
        callback: u32,
        ctx: ActionContext,
        doc: &Document,
        _tree: Option<&TreeSnapshot>,
    ) -> Result<Vec<Effect>, String> {
        let folder = expanded_folder();
        Ok(match callback {
            // The menu is built without a buffer, so the buffer's file is
            // handed over here for its title.
            OPEN_MENU => vec![Effect::OpenTransient(OpenTransientPayload {
                source: MENU.to_string(),
                args: Args::List(doc.path().map(ArgValue::String).into_iter().collect()),
            })],
            ONBOARD => vec![Effect::OpenPrompt(OpenPromptPayload {
                prompt: "New client: ".to_string(),
                initial: String::new(),
                on_submit_action: "org-clients-onboard-submit".to_string(),
                buffer_name: None,
                // A new client's name: nothing to complete it from.
                completion: None,
            })],
            ONBOARD_SUBMIT => onboard(&folder, &first_arg(&ctx.args).unwrap_or_default()),
            FIND => vec![find_picker(doc.path(), None)],
            ARCHIVE => archive(&folder, first_arg(&ctx.args), doc.path()),
            ARCHIVE_CONFIRMED => archive_confirmed(&folder, first_arg(&ctx.args)),
            ARCHIVE_FINISH => archive_finish(&folder, &strings(&ctx.args), doc.path()),
            other => return Err(format!("org-clients: unknown action {other}")),
        })
    }

    fn apply_motion(
        _callback: u32,
        _ctx: MotionContext,
        _doc: &Document,
        _tree: Option<&TreeSnapshot>,
    ) -> Result<MotionResult, String> {
        Err("org-clients: no motions".to_string())
    }

    fn apply_operator(
        _callback: u32,
        _ctx: OperatorContext,
        _doc: &Document,
        _tree: Option<&TreeSnapshot>,
    ) -> Result<Vec<Effect>, String> {
        Err("org-clients: no operators".to_string())
    }

    fn apply_text_object(
        _callback: u32,
        _ctx: TextObjectContext,
        _doc: &Document,
        _tree: Option<&TreeSnapshot>,
    ) -> Result<Range, String> {
        Err("org-clients: no text objects".to_string())
    }

    fn parse_ex_args(_callback: u32, _rest: String, _bang: bool) -> Result<Args, String> {
        Err("org-clients: no ex-commands".to_string())
    }

    fn apply_ex_command(
        _callback: u32,
        _ctx: ExCommandContext,
        _doc: &Document,
        _tree: Option<&TreeSnapshot>,
    ) -> Result<Vec<Effect>, String> {
        Err("org-clients: no ex-commands".to_string())
    }
}

impl TransientSource for Component {
    fn id() -> String {
        MENU.to_string()
    }

    /// `ctx.args`: the buffer's file, when it has one.
    fn build(ctx: TransientContext) -> Result<TransientSpec, String> {
        let folder = expanded_folder();
        let key = contributions::group_key(&config::get_option("key").unwrap_or_default());
        let buffer = first_arg(&ctx.args).filter(|p| clients::is_client(&folder, p));
        Ok(menu(&key, buffer.as_deref(), &folder))
    }
}

/// The `<leader>e` menu. The dashboard and capture rows hand over to org's
/// own chooser, which guesses the client from the buffer and the running
/// clock, so the guess behaves the same wherever you start.
fn menu(key: &str, buffer: Option<&str>, folder: &str) -> TransientSpec {
    let row = |k: &str, label: &str, description: &str, command: &str, args: Args| TransientItem {
        key: vec![k.to_string()],
        label: label.to_string(),
        description: description.to_string(),
        kind: TransientItemKind::Action(TransientAction {
            command: command.to_string(),
            args,
        }),
    };
    let title = match buffer {
        Some(path) => format!("Clients · {} (this buffer)", clients::label(path)),
        None => "Clients".to_string(),
    };
    TransientSpec {
        title,
        groups: vec![
            TransientGroup {
                label: "Client".to_string(),
                items: vec![
                    row(
                        "f",
                        "find client",
                        "Open a client's file",
                        "org-clients-find",
                        Args::None,
                    ),
                    row(
                        "a",
                        "dashboard",
                        "One client's agenda: overdue, this week, waiting, next",
                        "org-agenda-command",
                        Args::String(key.to_string()),
                    ),
                    row(
                        "c",
                        "capture…",
                        "Capture into a client: task, waiting, meeting, decision, note",
                        "org-capture-menu",
                        Args::List(vec![ArgValue::String(key.to_string())]),
                    ),
                ],
            },
            TransientGroup {
                label: "Manage".to_string(),
                items: vec![
                    row(
                        "o",
                        "onboard a client",
                        "Add a client and open its file",
                        "org-clients-onboard",
                        Args::None,
                    ),
                    row(
                        "A",
                        // Without a client buffer, archiving asks which.
                        if buffer.is_some() {
                            "archive this client"
                        } else {
                            "archive a client…"
                        },
                        "Move a client's file into archive/, after asking",
                        "org-clients-archive",
                        Args::None,
                    ),
                ],
            },
        ],
        footer: Some(format!("in {folder}")),
    }
}

impl PickerSource for Component {
    /// `args`: the guess to put first, then the command to run with the
    /// picked path (none: open the file).
    fn init(
        _source: String,
        _ctx: PickerContext,
        args: Vec<String>,
    ) -> Result<Vec<CandidatePair>, String> {
        let folder = expanded_folder();
        let walked = host_services::walk(&folder)
            .map_err(|e| format!("org-clients: cannot list {folder}: {e}"))?;
        let guess = args.first().filter(|g| !g.is_empty()).map(String::as_str);
        let files = clients::clients(&folder, walked, guess);
        if files.is_empty() {
            return Err(format!(
                "org-clients: no clients in {folder} yet; `:org-clients-onboard` adds one"
            ));
        }
        let command = args.get(1).filter(|c| !c.is_empty()).cloned();
        Ok(files
            .into_iter()
            .map(|path| {
                let label = clients::label(&path).to_string();
                let routing = match &command {
                    Some(id) => RoutingPayload::InvokeCommand(CommandRef {
                        id: id.clone(),
                        args: Args::List(vec![ArgValue::String(path.clone())]),
                    }),
                    None => RoutingPayload::OpenFile(path.clone()),
                };
                CandidatePair {
                    candidate: RawCandidate {
                        insert_text: None,
                        text: label.clone(),
                        display: label,
                        source: Some(FIND_PICKER.to_string()),
                        kind: CandidateKind::Plain,
                        data: CandidateData::Plain,
                        annotations: Vec::new(),
                        display_spans: Vec::new(),
                    },
                    routing,
                }
            })
            .collect())
    }

    fn accept(
        _source: String,
        _ctx: PickerContext,
        routing: RoutingPayload,
    ) -> Result<PickerAcceptOutcome, String> {
        match routing {
            RoutingPayload::OpenFile(path) => Ok(PickerAcceptOutcome::OpenFile(path)),
            RoutingPayload::InvokeCommand(cmd) => Ok(PickerAcceptOutcome::InvokeCommand(cmd)),
            _ => Err("org-clients: the picker got a row it did not make".to_string()),
        }
    }
}

/// The picker of the clients folder, with `buffer`'s file first when it is
/// a client; picking runs `command` with the path, or opens it.
fn find_picker(buffer: Option<String>, command: Option<&str>) -> Effect {
    Effect::OpenPicker(OpenPickerPayload {
        source: FIND_PICKER.to_string(),
        args: vec![
            buffer.unwrap_or_default(),
            command.unwrap_or_default().to_string(),
        ],
        root: None,
        fill_action: None,
        query: None,
    })
}

/// Write the client called `name` from the skeleton and open it. An existing
/// file is never overwritten: the refusal names it.
fn onboard(folder: &str, name: &str) -> Vec<Effect> {
    let Some(slug) = clients::slug(name) else {
        return echo(EchoLevel::Warn, "org-clients: a client needs a name");
    };
    let path = clients::path_for(folder, &slug);
    if host_services::read_file(&path).is_ok() {
        return echo(
            EchoLevel::Warn,
            &format!("org-clients: `{slug}.org` already exists in {folder}; `:org-clients-find` opens it"),
        );
    }
    vec![
        Effect::WriteToFile(WriteToFilePayload {
            path: path.clone(),
            anchor: FileAnchor::End,
            text: clients::skeleton(name),
            cut: None,
            // The folder is this plugin's layout, so its first client may
            // create it.
            create_parents: true,
            save: true,
        }),
        Effect::OpenBuffer(OpenBufferPayload {
            path: Some(path),
            force: false,
        }),
    ]
}

/// Ask before archiving: the client named in `arg`, else this buffer's,
/// else one picked.
fn archive(folder: &str, arg: Option<String>, buffer: Option<String>) -> Vec<Effect> {
    let target = arg
        .filter(|p| !p.is_empty())
        .or_else(|| buffer.clone().filter(|p| clients::is_client(folder, p)));
    let Some(path) = target else {
        return vec![find_picker(buffer, Some("org-clients-archive"))];
    };
    if !clients::is_client(folder, &path) {
        return echo(
            EchoLevel::Warn,
            &format!("org-clients: `{path}` is not a client in {folder}"),
        );
    }
    let name = clients::label(&path).to_string();
    vec![Effect::Confirm(ConfirmPayload {
        prompt: format!(
            "Archive client `{name}`? Its file moves to archive/ and its tasks leave the agenda"
        ),
        yes_action: "org-clients-archive-confirmed".to_string(),
        no_action: None,
        args: Args::List(vec![ArgValue::String(path)]),
    })]
}

/// Copy the client's file into `archive/`, then remove the original once
/// the copy is on disk. Never overwrites an archived file of the same name.
fn archive_confirmed(folder: &str, path: Option<String>) -> Vec<Effect> {
    let Some(path) = path else {
        return echo(EchoLevel::Warn, "org-clients: archive which client?");
    };
    let Some(dest) = clients::archive_path(folder, &path) else {
        return echo(
            EchoLevel::Warn,
            &format!("org-clients: `{path}` is not a client in {folder}"),
        );
    };
    if host_services::read_file(&dest).is_ok() {
        return echo(
            EchoLevel::Warn,
            &format!("org-clients: `{dest}` already exists; rename one of them first"),
        );
    }
    let text = match host_services::read_file(&path) {
        Ok(text) => text,
        Err(e) => {
            return echo(
                EchoLevel::Error,
                &format!("org-clients: cannot read `{path}`: {e}"),
            )
        }
    };
    // Rewriting the file's own bytes is refused while it is open with unsaved
    // changes, naming the buffer. Archiving from disk would otherwise leave
    // those edits in a buffer whose file is gone, and saving it would bring
    // the client back.
    if let Err(e) = host_services::write_file(&path, &text) {
        return echo(
            EchoLevel::Warn,
            &format!("org-clients: not archived, save it first: {e}"),
        );
    }
    vec![
        Effect::WriteToFile(WriteToFilePayload {
            path: dest.clone(),
            anchor: FileAnchor::End,
            text,
            cut: None,
            create_parents: true,
            save: true,
        }),
        // Runs only once the copy has landed: a failed write stops the rest
        // of the action's effects.
        Effect::InvokeCommand(CommandRef {
            id: "org-clients-archive-finish".to_string(),
            args: Args::List(vec![ArgValue::String(path), ArgValue::String(dest)]),
        }),
    ]
}

/// Remove the original, but only when the archived copy holds the same
/// text, so nothing is lost if the copy did not land whole.
fn archive_finish(folder: &str, args: &[String], buffer: Option<String>) -> Vec<Effect> {
    let [path, dest] = args else {
        return echo(
            EchoLevel::Warn,
            "org-clients: archive-finish takes the file and its copy",
        );
    };
    if clients::archive_path(folder, path).as_deref() != Some(dest.as_str()) {
        return echo(
            EchoLevel::Warn,
            &format!("org-clients: `{dest}` is not where `{path}` archives to"),
        );
    }
    match (
        host_services::read_file(path),
        host_services::read_file(dest),
    ) {
        (Ok(original), Ok(copy)) if original.trim_end() == copy.trim_end() => {}
        _ => {
            return echo(
                EchoLevel::Error,
                &format!("org-clients: `{dest}` does not match `{path}`, so both are kept"),
            )
        }
    }
    if let Err(e) = host_services::delete_file(path) {
        return echo(
            EchoLevel::Error,
            &format!("org-clients: archived to `{dest}`, but `{path}` stays: {e}"),
        );
    }
    let mut effects = Vec::new();
    // The buffer you archived from would otherwise point at a file that is
    // gone.
    if buffer.as_deref() == Some(path.as_str()) {
        effects.push(Effect::BufferDelete(false));
    }
    effects.extend(echo(
        EchoLevel::Info,
        &format!("org-clients: archived `{}`", clients::label(path)),
    ));
    effects
}

fn echo(level: EchoLevel, text: &str) -> Vec<Effect> {
    vec![Effect::Echo(EchoPayload {
        level,
        text: text.to_string(),
    })]
}

/// An action's string arguments.
fn strings(args: &Args) -> Vec<String> {
    match args {
        Args::String(s) => vec![s.clone()],
        Args::List(items) => items
            .iter()
            .filter_map(|v| match v {
                ArgValue::String(s) | ArgValue::Raw(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn first_arg(args: &Args) -> Option<String> {
    strings(args).into_iter().next()
}

/// The clients folder with `~` expanded, for comparing against and writing
/// to real paths.
fn expanded_folder() -> String {
    let folder = contributions::folder(&config::get_option("directory").unwrap_or_default());
    match (folder.strip_prefix('~'), home()) {
        (Some(rest), Some(home)) => format!("{}{rest}", home.trim_end_matches('/')),
        _ => folder,
    }
}

/// Make (or remake, in place) the three contributions from the current
/// options. A refusal is logged and the rest still made: one option org
/// does not accept must not cost the other two.
fn contribute() {
    let folder = contributions::folder(&config::get_option("directory").unwrap_or_default());
    if let Some(why) = contributions::outside_org(
        &folder,
        &config::get_option("org.directory").unwrap_or_else(|| "~/org".to_string()),
        home().as_deref(),
    ) {
        notify(EchoLevel::Warn, format!("org-clients: {why}"));
    }
    let key = contributions::group_key(&config::get_option("key").unwrap_or_default());
    for (option, value) in [
        ("org.agenda-files", contributions::agenda_files(&folder)),
        (
            "org.capture-templates",
            contributions::capture_templates(&folder, &key),
        ),
        (
            "org.agenda-custom-commands",
            contributions::agenda_command(&folder, &key),
        ),
    ] {
        if !config::contribute_option(option, Some(&to_wit(&value))) {
            notify(
                EchoLevel::Warn,
                format!("org-clients: org refused the contribution to `{option}`"),
            );
        }
    }
}

/// Tell the user about something that happened away from any command.
///
/// `ui::notify`, not `logging`: the component is also instantiated for the
/// grammar seam, whose linker has no `logging` (it keeps logging off the
/// keystroke path), and an import that is called must be on every linker.
fn notify(level: EchoLevel, message: String) {
    lattice::plugin_host::ui::notify(&lattice::plugin_host::types::UiNotification {
        level,
        message,
    });
}

/// The home directory, for comparing `~` paths.
fn home() -> Option<String> {
    std::env::var("HOME").ok().filter(|h| !h.is_empty())
}

fn to_wit(value: &Value) -> config::ConfigValue {
    let (nodes, root) = flatten_value(value);
    config::ConfigValue {
        nodes: nodes
            .into_iter()
            .map(|node| match node {
                ValueNode::Bool(b) => config::ValueNode::Bool(b),
                ValueNode::Int(i) => config::ValueNode::Int(i),
                ValueNode::Str(s) => config::ValueNode::String(s),
                ValueNode::List(children) => config::ValueNode::List(children),
                ValueNode::Record(fields) => config::ValueNode::Record(fields),
            })
            .collect(),
        root,
    }
}

export!(Component);

#[cfg(test)]
mod manifest_version {
    /// `:plugins` reads the installed release from the manifest, so the
    /// embedded text must carry the crate's version, as its first line.
    #[test]
    fn the_manifest_names_the_crates_version() {
        let text = std::str::from_utf8(&crate::LATTICE_MANIFEST).expect("the manifest is UTF-8");
        let want = format!("version = \"{}\"\n", env!("CARGO_PKG_VERSION"));
        assert!(text.starts_with(&want), "{text}");
    }
}
