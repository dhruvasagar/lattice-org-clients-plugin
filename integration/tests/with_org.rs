//! org-clients loaded beside org: what it contributes reaches org's agenda,
//! capture menu and dispatcher, and follows its options.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lattice_config::ConfigValue;
use lattice_core::Document as CoreDocument;
use lattice_host::editor::Editor;
use lattice_multibuffer::MultibufferRegistryHandle;
use lattice_plugin_host::{PluginHost, TrustTier};
use lattice_plugin_loader::{LoaderServices, PluginLoader};

const CLIENTS_WASM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/wasm32-wasip2/release/lattice_org_clients_plugin.wasm"
);
const ORG_WASM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../lattice-org-plugin/target/wasm32-wasip2/release/lattice_org_plugin.wasm"
);

fn component_cache() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("component-cache")
}

/// Both components, or `None` (the test skips) when either is not built.
fn components() -> Option<(Vec<u8>, Vec<u8>)> {
    let org = std::fs::read(ORG_WASM).ok()?;
    let clients = std::fs::read(CLIENTS_WASM).ok()?;
    Some((org, clients))
}

/// Org under a manifest of the test's own (its real one asks for grants on
/// the user's directories), and org-clients under its real, embedded one.
fn write_plugins(dir: &Path, org: &[u8], clients: &[u8], grant: &Path) {
    let org_dir = dir.join("org");
    std::fs::create_dir_all(&org_dir).unwrap();
    std::fs::write(
        org_dir.join("plugin.toml"),
        format!(
            "id = \"org\"\nprovides = [\"scanned-excerpt-source\", \"multibuffer-view-source\", \
             \"modes\", \"grammar\", \"language\", \"help\", \"config\", \"media\", \
             \"picker-source\", \"transient-source\", \"events\"]\n\
             default_modes = [\"org-todo-mode\", \"org-global-mode\"]\n\
             capabilities = [\"fs:read:{}\"]\n",
            grant.display()
        ),
    )
    .unwrap();
    std::fs::write(
        org_dir.join("component.wasm"),
        lattice_plugin_host::manifest::without_embedded_manifest(org),
    )
    .unwrap();
    let clients_dir = dir.join("org-clients");
    std::fs::create_dir_all(&clients_dir).unwrap();
    std::fs::write(clients_dir.join("component.wasm"), clients).unwrap();
}

fn loader_over_editor(editor: &Editor, base: &Path) -> PluginLoader {
    let host =
        Arc::new(PluginHost::with_dirs(component_cache(), base.join("data")).expect("host builds"));
    PluginLoader::with_services(
        host,
        LoaderServices {
            runtime: Some(tokio::runtime::Handle::current()),
            bus: Some(editor.event_bus.clone()),
            command_registry: Some(editor.registry.clone()),
            mode_registry: Some(editor.mode_registry.clone()),
            keymap: Some(editor.keymap.clone()),
            help_topics: Some(editor.help_topics.clone()),
            config_registry: Some(editor.config.clone()),
            media_registry: Some(Arc::new(arc_swap::ArcSwap::from_pointee(
                lattice_mode::MediaSourceRegistry::new(),
            ))),
            agenda_registry: editor
                .services
                .get::<lattice_mode::ScannedExcerptSourceRegistryHandle>()
                .map(|h| (*h).clone()),
            picker_registry: Some(editor.picker_registry.clone()),
            transient_registry: editor
                .services
                .get::<lattice_picker::TransientSourceRegistryHandle>()
                .map(|h| (*h).clone()),
            provider_view_registry: editor
                .services
                .get::<lattice_mode::ProviderViewRegistryHandle>()
                .map(|h| (*h).clone()),
            multibuffer_registry: editor
                .services
                .get::<MultibufferRegistryHandle>()
                .map(|h| (*h).clone()),
            ..Default::default()
        },
    )
}

/// An editor with org and org-clients loaded, `org.directory` at `base`.
/// The clients folder stays at its default; a test that scans one sets
/// `org-clients.directory` under `base`.
/// The loader is returned too: dropping it would unload both.
async fn editor_with_both(base: &Path, org: &[u8], clients: &[u8]) -> (Editor, PluginLoader) {
    lattice_plugin_loader::disable_autoload();
    let mut editor = Editor::boot(CoreDocument::from_text("scratch\n"));
    let plugins = base.join("plugins");
    write_plugins(&plugins, org, clients, base);
    let loader = loader_over_editor(&editor, base);
    loader.discover_and_load(&plugins, TrustTier::Bundled).await;
    for id in ["org", "org-clients"] {
        assert!(
            loader.is_loaded(id),
            "`{id}` loads: {:?}",
            loader.failed_loads()
        );
    }
    set(&mut editor, &format!("org.directory={}", base.display()));
    (editor, loader)
}

fn set(editor: &mut Editor, spec: &str) {
    editor.handle_effect(lattice_grammar::Effect::SetOption {
        spec: spec.to_string(),
    });
}

/// The folder org-clients contributed to `org.agenda-files`, if any.
fn contributed_folder(editor: &Editor) -> Option<String> {
    editor
        .config
        .contributions("org.agenda-files")
        .into_iter()
        .find(|c| c.contributor == "org-clients")
        .and_then(|c| match c.value {
            ConfigValue::List(items) => match items.first() {
                Some(ConfigValue::Str(path)) => Some(path.clone()),
                _ => None,
            },
            _ => None,
        })
}

fn settle_budget(base: usize) -> usize {
    let scale: usize = std::env::var("LATTICE_TEST_SETTLE_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(10);
    base.saturating_mul(scale)
}

async fn invoke(editor: &mut Editor, command: &str, args: lattice_grammar::Args) {
    let id = editor
        .registry
        .load()
        .id_by_name(command)
        .unwrap_or_else(|| panic!("`{command}` is registered"));
    let mut out = lattice_host::dispatch::DispatchOutcome::default();
    editor.dispatch_invocation(
        lattice_grammar::CommandInvocation::of(id).with_args(args),
        &mut out,
    );
    apply(editor, out).await;
}

/// Press a key in the open menu, as the renderer does.
async fn press_menu_key(editor: &mut Editor, key: &str) {
    let mut out = lattice_host::dispatch::DispatchOutcome::default();
    editor.do_transient_trigger(key.to_string(), &mut out);
    apply(editor, out).await;
}

/// Apply what a dispatch produced, the renderer-side effects included, and
/// wait for a menu whose build is still in flight to seat.
async fn apply(editor: &mut Editor, out: lattice_host::dispatch::DispatchOutcome) {
    for effect in out.effects {
        match effect {
            lattice_grammar::Effect::OpenTransient { source, args } => {
                editor.open_named_transient(source, args);
            }
            other => {
                editor.handle_effect(other);
            }
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while editor.pending_transient_build.is_some() && std::time::Instant::now() < deadline {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            editor.async_landed.notified(),
        )
        .await;
        editor.drain_pending_transient_build();
    }
    editor.run_tick_pending();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_three_contributions_are_made_at_load() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    for option in [
        "org.agenda-files",
        "org.capture-templates",
        "org.agenda-custom-commands",
    ] {
        assert!(
            editor
                .config
                .contributions(option)
                .iter()
                .any(|c| c.contributor == "org-clients"),
            "org-clients contributes to `{option}`"
        );
    }
    assert_eq!(
        contributed_folder(&editor).as_deref(),
        Some("~/org/clients"),
        "the default folder"
    );
}

/// The folder follows `org-clients.directory`: a change remakes every
/// contribution, with no reload.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_the_directory_moves_the_contributions() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    let elsewhere = base.path().join("work");
    set(
        &mut editor,
        &format!("org-clients.directory={}", elsewhere.display()),
    );
    let want = elsewhere.display().to_string();
    let mut seen = None;
    for _ in 0..settle_budget(200) {
        seen = contributed_folder(&editor);
        if seen.as_deref() == Some(want.as_str()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(seen.as_deref(), Some(want.as_str()));
}

/// A client file is in the ordinary agenda beside your own files.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_file_is_in_the_ordinary_agenda() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let notes = base.path().join("notes");
    let folder = base.path().join("clients");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::create_dir_all(folder.join("archive")).unwrap();
    std::fs::write(notes.join("mine.org"), "* TODO Mine\n").unwrap();
    std::fs::write(folder.join("acme.org"), "* TODO For Acme\n").unwrap();
    std::fs::write(folder.join("archive/initech.org"), "* TODO Finished\n").unwrap();
    let (mut editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    set(
        &mut editor,
        &format!("org.agenda-files={}", notes.display()),
    );
    set(
        &mut editor,
        &format!("org-clients.directory={}", folder.display()),
    );
    let want = folder.display().to_string();
    for _ in 0..settle_budget(200) {
        if contributed_folder(&editor).as_deref() == Some(want.as_str()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(contributed_folder(&editor).as_deref(), Some(want.as_str()));

    invoke(
        &mut editor,
        "org-agenda-command",
        lattice_grammar::Args::String(String::new()),
    )
    .await;
    let mb = editor
        .services
        .get::<MultibufferRegistryHandle>()
        .map(|h| (*h).clone())
        .unwrap();
    let view = editor
        .buffers
        .by_name("*agenda*")
        .expect("the agenda opened");
    let mut rows = usize::MAX;
    for _ in 0..settle_budget(600) {
        if let Some(h) = mb.handle(view) {
            rows = h.excerpts().len();
            if rows == 2 {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        rows, 2,
        "your task and Acme's; the archived client is not scanned"
    );
}

/// Org's capture menu shows the client group, and it opens the five
/// templates.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_capture_menu_has_a_client_group() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    invoke(&mut editor, "org-capture-menu", lattice_grammar::Args::None).await;
    let rows = menu_rows(&editor);
    assert!(
        rows.1
            .iter()
            .any(|(k, l)| k == "e" && l.starts_with("Client")),
        "the client group is in your capture menu: {rows:?}"
    );

    press_menu_key(&mut editor, "e").await;
    let (title, rows) = menu_rows(&editor);
    assert!(title.starts_with("Capture · Client"), "{title}");
    let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
    for key in ["t", "w", "m", "d", "n"] {
        assert!(keys.contains(&key), "`{key}` is in the group: {keys:?}");
    }
}

fn menu_rows(editor: &Editor) -> (String, Vec<(String, String)>) {
    let picker = editor.picker.as_ref().unwrap_or_else(|| {
        panic!(
            "a menu is open; editor said: {:?}",
            editor.last_message.as_ref().map(|m| m.text.clone())
        )
    });
    let spec = picker.transient.as_ref().expect("in transient mode");
    let rows = spec.groups[0]
        .items
        .iter()
        .map(|i| (i.key.concat(), i.label.clone()))
        .collect();
    (spec.title.clone(), rows)
}

/// Without org there is nothing to extend, so org-clients does not load,
/// and `:plugins` says what it is waiting for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_org_it_does_not_load_and_says_why() {
    let Some((_, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    lattice_plugin_loader::disable_autoload();
    let editor = Editor::boot(CoreDocument::from_text("scratch\n"));
    let plugins = base.path().join("plugins");
    let dir = plugins.join("org-clients");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("component.wasm"), &clients).unwrap();
    let loader = loader_over_editor(&editor, base.path());
    loader.discover_and_load(&plugins, TrustTier::Bundled).await;
    assert!(!loader.is_loaded("org-clients"));
    let failed = loader.failed_loads();
    assert!(
        failed
            .iter()
            .any(|f| f.name == "org-clients" && f.error.contains("waiting for `org`")),
        "{failed:?}"
    );
    assert!(
        editor.config.contributions("org.agenda-files").is_empty(),
        "nothing was contributed"
    );
}
