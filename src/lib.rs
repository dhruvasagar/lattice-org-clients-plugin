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
lattice_plugin_sdk::manifest!(
    r#"
id = "org-clients"
provides = ["config", "events", "modes"]
requires = ["org"]
capabilities = ["fs:write:{org-clients.directory|~/org/clients}"]
default_modes = ["org-clients-mode"]
min_lattice = "0.10.3"
"#
);

wit_bindgen::generate!({
    inline: r#"
        package lattice:org-clients-plugin@0.1.0;
        world org-clients-plugin {
            include lattice:plugin-host/config-plugin@0.7.0;
            include lattice:plugin-host/events-plugin@0.7.0;
            include lattice:plugin-host/modes-plugin@0.7.0;
        }
    "#,
    path: "wit",
    generate_all,
});

mod contributions;

use lattice::plugin_host::config::{self, OptionType};
use lattice::plugin_host::events;
use lattice::plugin_host::logging;
use lattice::plugin_host::modes::{
    self, ActivationPolicy, ModeCapabilities, ModeDeclaration, ModeKind,
};
use lattice::plugin_host::types::{EventFilter, EventKind};
use lattice_plugin_sdk::shape::{flatten_value, Value, ValueNode};

struct Component;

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

    fn register_modes() {
        // The unit a user turns on and off; the commands and the menu key
        // hang off it.
        modes::register_mode(&ModeDeclaration {
            id: "org-clients-mode".to_string(),
            kind: ModeKind::Minor,
            activation_policy: ActivationPolicy::Universal,
            capabilities: ModeCapabilities::empty(),
            keymap: Vec::new(),
            target_language: None,
            options: Vec::new(),
        });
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
        logging::log(logging::Level::Warn, "org-clients", &why);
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
            logging::log(
                logging::Level::Warn,
                "org-clients",
                &format!("org refused the contribution to `{option}`"),
            );
        }
    }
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
